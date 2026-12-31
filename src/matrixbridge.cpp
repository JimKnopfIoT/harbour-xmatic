#include "matrixbridge.h"
#include "secretpayload.h"
#include "pushwake.h"

#include "emojistore.h"

#include "appsettings.h"
#include "secretskeeper.h"

#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImageReader>

#include "imagefacts.h"
#include "outgoingimage.h"
#include "videostill.h"

#include <QProcess>
#include <QRegularExpression>
#include <QProcessEnvironment>


#include <QJSValue>
#include <QJsonArray>
#include <QJsonValue>
#include <QJsonDocument>
#include <QLoggingCategory>
#include <QMetaObject>
#include <QMimeDatabase>
#include <QTime>
#include <QMimeType>
#include <QSettings>
#include <QStandardPaths>
#include <QStringList>
#include <QUrl>

namespace {
/// What a profile picture may weigh: past any thumbnail, below what one
/// allocation costs. Weighed before the request and after the bytes arrive.
/// The number itself lives in `core/src/media.rs` and reaches here through
/// cbindgen - a second copy beside it is a second number to forget.
const qint64 MaximumAvatarBytes = MAX_AVATAR_BYTES;
const qint64 MaximumReactionPictureBytes = MAX_REACTION_PICTURE_BYTES;


/// Takes ownership of a string handed out by the core and releases it again.
QString takeCoreString(char *owned)
{
    if (!owned) {
        return QString();
    }
    const QString value = QString::fromUtf8(owned);
    xm_string_free(owned);
    return value;
}

QString jsonToCompactString(const QJsonObject &object)
{
    return QString::fromUtf8(QJsonDocument(object).toJson(QJsonDocument::Compact));
}

} // namespace

MatrixBridge::MatrixBridge(const QString &dataDirectory,
                           const QString &cacheDirectory,
                           const StoreKeyResult &storeKey,
                           AppSettings *settings,
                           QObject *parent)
    : QObject(parent)
    , m_dataDirectory(dataDirectory)
    , m_storeKeyState(storeKey.state)
    , m_storeKeyReason(storeKey.errorMessage)
    // `::` deliberately: unqualified lookup finds the member of the same name,
    // so this read itself instead of the filesystem.
    , m_secretsDaemonPresent(::secretsDaemonPresent())
    , m_cacheDirectory(cacheDirectory)
    , m_settings(settings)
{
    // The read status is fixed when a timeline is built, so the open one is
    // rebuilt here - the switch acts on the room the user came from.
    if (m_settings) {
        connect(m_settings, &AppSettings::showReadStatusChanged, this, [this]() {
            if (!m_openRoomId.isEmpty()) {
                openRoom(m_openRoomId, m_timelineFocus);
            }
        });
    }

    // The call rules travel to the core, where a refused call is dropped
    // before it can ring, and follow every change of the privacy page.
    if (m_settings) {
        connect(m_settings, &AppSettings::callPolicyChanged, this,
                &MatrixBridge::pushCallPolicy);
    }

    // A banner that waited in vain for its text goes out as a count. Otherwise
    // an event the preview has no words for announces nothing at all.
    m_bannerTimeout.setSingleShot(true);
    m_bannerTimeout.setInterval(900);
    connect(&m_bannerTimeout, &QTimer::timeout, this, [this]() {
        const auto pending = m_pendingBanners;
        m_pendingBanners.clear();
        for (auto it = pending.constBegin(); it != pending.constEnd(); ++it) {
            publishBanner(it.key(), it.value(), QJsonObject());
        }
    });

    // A "still finishing" that never ends is a lie of its own. Generous for a
    // slow device against a rate-limiting server, but bounded.
    m_recoverySettleTimeout.setSingleShot(true);
    m_recoverySettleTimeout.setInterval(90000);
    connect(&m_recoverySettleTimeout, &QTimer::timeout, this, [this]() {
        if (m_recoverySettling) {
            m_recoverySettling = false;
            qWarning("xmatic: recovery did not settle within 90 s");
            emit encryptionChanged();
        }
    });

    // Started before anything can be sent: every pending command is stamped
    // against this clock, and reading an unstarted QElapsedTimer is undefined.
    m_uptime.start();

    m_coreVersion = takeCoreString(xm_version());

    QJsonObject config;
    config.insert(QStringLiteral("dataDir"), dataDirectory);
    config.insert(QStringLiteral("cacheDir"), cacheDirectory);
    if (!storeKey.key.isEmpty()) {
        config.insert(QStringLiteral("storeKey"), storeKey.key);
    }
    // Not const: the buffer holds the store key and is wiped once the core
    // has taken its copy. Same rule as the password command's payload.
    QByteArray configJson = jsonToCompactString(config).toUtf8();
    m_core = xm_core_new(configJson.constData());
    configJson.fill('\0');

    if (!m_core) {
        setLastError(tr("The protocol core could not be started."));
        return;
    }

    xm_core_set_callback(m_core, &MatrixBridge::deliver, this);

    // Signing out takes the decrypted media, unless the setting says never.
    // The lists that name people go in every case - they belong to the account.
    connect(this, &MatrixBridge::sessionChanged, this, [this]() {
        if (m_sessionState == QLatin1String("signed-in") && !m_privateListsReadable) {
            // A key that arrived late - the collection was locked at start.
            send(QStringLiteral("private.get"));
            return;
        }
        if (m_sessionState != QLatin1String("none") || !m_settings) {
            return;
        }
        m_privateLists.clear();
        m_privateListsReadable = false;
        m_spaceMarkers->setEditable(false);
        // Plain digests from the settings file would mark the next account's spaces.
        m_spaceMarkers->dropLegacy();
        emit privateListsChanged();
        // Another account's previews must not answer for this one, whatever
        // the media setting says about the files.
        m_linkPreviews->clear();
        m_mentions->clear();
        m_locations->clear();
        m_locations->forgetLive();
        if (m_settings->mediaWipe() != QLatin1String("never")) {
            clearMediaCache();
        }
    });

    // Leftovers from a run that was killed rather than closed.
    if (m_settings) {
        const QString when = m_settings->mediaWipe();
        if (when == QLatin1String("exit") || when == QLatin1String("background")) {
            clearMediaCache();
        }
    }

    // The strict stage: gone as soon as the app is not in front any more.
    connect(qGuiApp, &QGuiApplication::applicationStateChanged, this,
            [this](Qt::ApplicationState state) {
                if (state == Qt::ApplicationActive || !m_settings) {
                    return;
                }
                if (m_settings->mediaWipe() == QLatin1String("background")) {
                    clearMediaCache();
                }
            });

    // The encrypted lists, and with them the callers the policy allows.
    send(QStringLiteral("private.get"));

    // Before any sync can deliver a call: the core refuses what the privacy
    // page refuses, and it has to know the rules from the first event on.
    pushCallPolicy();

    // Push in its own object: status, switch, banners. See src/pushactions.cpp.
    m_push = new PushActions(m_dataDirectory, m_settings, this);
    connect(m_push, &PushActions::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                m_push->sent(send(command, arguments), command, arguments);
            });
    connect(m_push, &PushActions::announce, this, &MatrixBridge::announcePush);
    connect(m_push, &PushActions::failed, this, [this](const QString &message) {
        noteError(QStringLiteral("push"), message);
    });
    connect(m_push, &PushActions::refused, this, &MatrixBridge::setLastError);
    // Gateway pick first; its reply asks for the status.
    m_push->start();

    // Asked once at start: whether the files are encrypted is a property of the
    // disk, not of a session, and the UI must say so while signed out.
    refreshStorageStatus();

    // Runs only while commands are outstanding, so an idle app does not wake
    // up for this.
    m_stallWatch = new QTimer(this);
    m_stallWatch->setInterval(5000);
    connect(m_stallWatch, &QTimer::timeout, this, &MatrixBridge::checkStalledCommands);

    // Its own object, its own file: the bridge routes, it does not know what a
    // poll is. See src/pollactions.cpp.
    m_polls = new PollActions(this);
    connect(m_polls, &PollActions::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                send(command, arguments);
            });

    // Linking devices by QR code. src/qrlink.cpp.
    m_qrLink = new QrLink(this);
    connect(m_qrLink, &QrLink::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                send(command, arguments);
            });

    // What the open room's send queue parked. src/sendqueueactions.cpp.
    m_sendQueue = new SendQueueActions(this);
    connect(m_sendQueue, &SendQueueActions::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                send(command, arguments);
            });
    connect(m_sendQueue, &SendQueueActions::reloadRequested, this, [this]() {
        if (m_openRoomId.isEmpty() || !m_timelineFocus.isEmpty()) {
            return;
        }
        rebuildOpenTimeline(false);
    });

    // Position source, live shares, maps and both privacy gates. src/locationactions.cpp.
    m_locations = new LocationActions(m_settings, this);
    connect(m_locations, &LocationActions::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                m_locations->sent(send(command, arguments), command, arguments);
            });

    // Which space a room hangs in, as one letter over its picture. Fed from the
    // same payload as the badges, otherwise its own. See src/spacemarkers.cpp.
    m_spaceMarkers = new SpaceMarkers(this);
    connect(m_spaceMarkers, &SpaceMarkers::coloursEdited, this, [this]() {
        sendPrivateList(QStringLiteral("spaceColours"), m_spaceMarkers->storedEntries());
    });
    connect(m_spaceMarkers, &SpaceMarkers::editRefused, this, [this]() {
        setLastError(tr("The stored lists cannot be read right now."));
    });

    // Same shape: asks through the bridge, remembers on its own. src/linkpreviews.cpp.
    m_linkPreviews = new LinkPreviews(this);
    connect(m_linkPreviews, &LinkPreviews::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                send(command, arguments);
            });

    // Needs the command's id. src/roomsettings.cpp.
    m_roomSettings = new RoomSettings(this);
    connect(m_roomSettings, &RoomSettings::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                m_roomSettings->sent(send(command, arguments), command, arguments);
            });
    // src/crosssigning.cpp: a password, so the payload is wiped like the sign-in's.
    m_crossSigning = new CrossSigning(this);
    connect(m_crossSigning, &CrossSigning::commandReady, this,
            [this](const QString &command, const QString &password) {
                setLastError(QString());
                sendSecret(command, QJsonObject(), "password", password);
            });
    connect(m_crossSigning, &CrossSigning::refused, this, &MatrixBridge::setLastError);
    // src/identityresetactions.cpp: the new identity, password apart from QJson.
    m_identityReset = new IdentityResetActions(this);
    connect(m_identityReset, &IdentityResetActions::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                send(command, arguments);
            });
    connect(m_identityReset, &IdentityResetActions::secretCommandReady, this,
            [this](const QString &command, const QJsonObject &arguments, const QString &password) {
                sendSecret(command, arguments, "password", password);
            });
    // src/roomadminactions.cpp: join rule, addresses, access, upgrade, knocks.
    m_roomAdmin = new RoomAdminActions(this);
    connect(m_roomAdmin, &RoomAdminActions::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                send(command, arguments);
            });
    // src/reportactions.cpp: reports to the own homeserver; an invitation is
    // reported and declined in one command, so an open one is closed first.
    m_reports = new ReportActions(this);
    connect(m_reports, &ReportActions::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                if (command == QLatin1String("report.invite")) {
                    closeBeforeLeaving(arguments.value(QStringLiteral("roomId")).toString());
                }
                send(command, arguments);
            });
    // src/joinactions.cpp: by command id, because a failure names no room.
    m_joins = new JoinActions(this);
    connect(m_joins, &JoinActions::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                m_joins->sent(send(command, arguments), command, arguments);
            });
    // src/invitations.cpp: who sent an invitation.
    m_invitations = new Invitations(this);
    connect(m_invitations, &Invitations::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                m_invitations->sent(send(command, arguments), command, arguments);
            });
    // src/inviteblock.cpp: the homeserver refuses every invitation.
    m_inviteBlock = new InviteBlock(this);
    connect(m_inviteBlock, &InviteBlock::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                send(command, arguments);
            });
    // src/serverblock.cpp: invitations from these servers are declined unseen.
    m_blockedServers = new ServerBlock(this);
    connect(m_blockedServers, &ServerBlock::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                send(command, arguments);
            });
    // src/draftstore.cpp: unsent text, written only into an encrypted store.
    m_drafts = new DraftStore(this);
    connect(m_drafts, &DraftStore::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                send(command, arguments);
            });
    connect(m_drafts, &DraftStore::secretCommandReady, this,
            [this](const QString &command, const QJsonObject &arguments, const QString &text) {
                sendSecret(command, arguments, "text", text);
            });
    // src/deviceactions.cpp: the account's devices; a password goes apart from QJson.
    m_devices = new DeviceActions(this);
    connect(m_devices, &DeviceActions::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                send(command, arguments);
            });
    connect(m_devices, &DeviceActions::secretCommandReady, this,
            [this](const QString &command, const QJsonObject &arguments, const QString &password) {
                sendSecret(command, arguments, "password", password);
            });
    // src/roomkeyactions.cpp: export and import, the passphrase apart from QJson.
    m_roomKeys = new RoomKeyActions(this);
    connect(m_roomKeys, &RoomKeyActions::secretCommandReady, this,
            [this](const QString &command, const QJsonObject &arguments, const QString &passphrase) {
                sendSecret(command, arguments, "passphrase", passphrase);
            });
    connect(m_crossSigning, &CrossSigning::alreadyThere, this, [this]() {
        setLastError(tr("Another app has set up cross-signing for this account meanwhile. Verify this device from there."));
    });

    // src/leftrooms.cpp, also by command id.
    m_leftRooms = new LeftRooms(this);
    connect(m_leftRooms, &LeftRooms::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                m_leftRooms->sent(send(command, arguments), command, arguments);
            });
    // src/banlist.cpp: a room's ban list. A ban drops the row from the member
    // list here, since no diff brings it.
    m_bans = new BanList(this);
    connect(m_bans, &BanList::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                m_bans->sent(send(command, arguments), command, arguments);
            });
    connect(m_bans, &BanList::banned, this,
            [this](const QString &roomId, const QString &userId) {
                if (roomId == m_membersRoomId) {
                    m_members.removeUser(userId);
                }
                emit memberChanged(userId);
            });
    connect(m_bans, &BanList::unbanned, this,
            [this](const QString &, const QString &userId) { emit memberChanged(userId); });
    // src/pushrules.cpp: the account's levels per kind of message.
    m_pushRules = new PushRules(this);
    connect(m_pushRules, &PushRules::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                m_pushRules->sent(send(command, arguments), command);
            });
    connect(m_roomSettings, &RoomSettings::rowChanged, this,
            [this](const QString &roomId, const QJsonObject &fields) {
                m_rooms.setFields(roomId, fields);
                m_spaceRooms.setFields(roomId, fields);
            });

    // Third of the same shape: the bridge routes, mention rules live in the
    // core and the picker's state in src/mentions.cpp.
    m_mentions = new Mentions(this);
    connect(m_mentions, &Mentions::commandReady, this,
            [this](const QString &command, const QJsonObject &arguments) {
                send(command, arguments);
            });

    // Voice messages to text, on request: fetched through the page's own
    // download path, nothing for the core. See src/voicetranscripts.cpp.
    // Crash leftover: plaintext of an encrypted room.
    if (!m_cacheDirectory.isEmpty()) {
        QDir(m_cacheDirectory + QStringLiteral("/transcribe")).removeRecursively();
    }
    m_transcripts = new VoiceTranscripts(m_cacheDirectory + QStringLiteral("/transcribe"), this);
    connect(m_transcripts, &VoiceTranscripts::mediaWanted, this,
            [this](const QString &key, const QVariant &source, qint64 declaredSize) {
                requestMedia(key, source, false, declaredSize);
            });
    connect(this, &MatrixBridge::mediaReady, m_transcripts, &VoiceTranscripts::mediaArrived);

    m_calls = new CallEngine(this);
    if (m_settings) {
        m_calls->setClassicCalls(m_settings->classicCalls());
    }
    // Decoded frames of a native call: remote and self, tight I420 (frames.rs).
    if (m_core) {
        xm_core_set_frame_callback(m_core, &CallEngine::nativeFrameArrived, m_calls);
    }

    // The engine produces what has to be signalled and is fed what arrives;
    // neither half knows about the other.
    connect(m_calls, &CallEngine::relayRefreshNeeded, this, [this]() {
        if (m_sessionState == QLatin1String("signed-in") && m_calls->classicCalls()) {
            send(QStringLiteral("call.turnServers"));
        } else {
            m_calls->relayUnavailable();
        }
    });
    // MatrixRTC: the core runs the call, the engine keeps page, ring and router.
    connect(m_calls, &CallEngine::nativePickNeeded, this, [this](const QString &room) {
        QJsonObject arguments;
        arguments.insert(QStringLiteral("roomId"), room);
        send(QStringLiteral("rtc.pick"), arguments);
    });
    connect(m_calls, &CallEngine::nativeStartReady, this,
            [this](const QString &room, bool answer, bool video, bool muted) {
                QJsonObject arguments;
                arguments.insert(QStringLiteral("roomId"), room);
                arguments.insert(QStringLiteral("answer"), answer);
                arguments.insert(QStringLiteral("video"), video);
                arguments.insert(QStringLiteral("muted"), muted);
                // Its id names the call in every event and in its hang up.
                m_calls->setNativeCall(send(QStringLiteral("rtc.start"), arguments));
            });
    // The one raw channel beside the JSON (core/src/frames.rs): camera in.
    connect(m_calls, &CallEngine::nativeCameraFrame, this,
            [this](const QByteArray &data, int width, int height, int format, int rotation) {
                if (m_core) {
                    xm_core_push_frame(m_core, 0, reinterpret_cast<const uint8_t *>(data.constData()),
                                       size_t(data.size()), uint32_t(width), uint32_t(height),
                                       uint32_t(format), uint32_t(rotation));
                }
            });
    connect(m_calls, &CallEngine::nativeHangupReady, this, [this](quint64 call) {
        if (call == 0) {
            return;
        }
        QJsonObject arguments;
        arguments.insert(QStringLiteral("call"), static_cast<double>(call));
        send(QStringLiteral("rtc.hangup"), arguments);
    });
    connect(m_calls, &CallEngine::nativeDeclineReady, this,
            [this](const QString &room, const QString &eventId) {
                QJsonObject arguments;
                arguments.insert(QStringLiteral("roomId"), room);
                arguments.insert(QStringLiteral("eventId"), eventId);
                send(QStringLiteral("rtc.decline"), arguments);
            });
    connect(m_calls, &CallEngine::nativeVideoReady, this, [this](bool on) {
        QJsonObject arguments;
        arguments.insert(QStringLiteral("on"), on);
        send(QStringLiteral("rtc.video"), arguments);
    });
    connect(m_calls, &CallEngine::nativeMuteReady, this, [this](bool muted) {
        QJsonObject arguments;
        arguments.insert(QStringLiteral("muted"), muted);
        send(QStringLiteral("rtc.mute"), arguments);
    });
    connect(m_calls, &CallEngine::inviteReady, this,
            [this](const QString &room, const QString &call, const QString &party,
                   const QString &sdp) {
                QJsonObject arguments;
                arguments.insert(QStringLiteral("roomId"), room);
                arguments.insert(QStringLiteral("callId"), call);
                arguments.insert(QStringLiteral("partyId"), party);
                arguments.insert(QStringLiteral("sdp"), sdp);
                send(QStringLiteral("call.invite"), arguments);
            });
    connect(m_calls, &CallEngine::answerReady, this,
            [this](const QString &room, const QString &call, const QString &party,
                   const QString &sdp) {
                QJsonObject arguments;
                arguments.insert(QStringLiteral("roomId"), room);
                arguments.insert(QStringLiteral("callId"), call);
                arguments.insert(QStringLiteral("partyId"), party);
                arguments.insert(QStringLiteral("sdp"), sdp);
                send(QStringLiteral("call.answer"), arguments);
            });
    connect(m_calls, &CallEngine::candidatesReady, this,
            [this](const QString &room, const QString &call, const QString &party,
                   const QVariantList &candidates) {
                QJsonObject arguments;
                arguments.insert(QStringLiteral("roomId"), room);
                arguments.insert(QStringLiteral("callId"), call);
                arguments.insert(QStringLiteral("partyId"), party);
                arguments.insert(QStringLiteral("candidates"),
                                 QJsonArray::fromVariantList(candidates));
                send(QStringLiteral("call.candidates"), arguments);
            });
    connect(m_calls, &CallEngine::hangupReady, this,
            [this](const QString &room, const QString &call, const QString &party) {
                QJsonObject arguments;
                arguments.insert(QStringLiteral("roomId"), room);
                arguments.insert(QStringLiteral("callId"), call);
                arguments.insert(QStringLiteral("partyId"), party);
                send(QStringLiteral("call.hangup"), arguments);
            });
    connect(m_calls, &CallEngine::rejectReady, this,
            [this](const QString &room, const QString &call, const QString &party) {
                QJsonObject arguments;
                arguments.insert(QStringLiteral("roomId"), room);
                arguments.insert(QStringLiteral("callId"), call);
                arguments.insert(QStringLiteral("partyId"), party);
                send(QStringLiteral("call.reject"), arguments);
            });
    connect(m_calls, &CallEngine::selectAnswerReady, this,
            [this](const QString &room, const QString &call, const QString &party,
                   const QString &selected) {
                QJsonObject arguments;
                arguments.insert(QStringLiteral("roomId"), room);
                arguments.insert(QStringLiteral("callId"), call);
                arguments.insert(QStringLiteral("partyId"), party);
                arguments.insert(QStringLiteral("selectedPartyId"), selected);
                send(QStringLiteral("call.selectAnswer"), arguments);
            });

    // Recordings are throwaway files; they live in the cache next to the
    // downloaded attachments.
    m_voiceDirectory = cacheDirectory + QStringLiteral("/voice");
    m_recorder = new VoiceRecorder(m_voiceDirectory, this);
    m_textDirectory = cacheDirectory + QStringLiteral("/text");
    // Crash or failed-send leftovers: plaintext.
    if (!cacheDirectory.isEmpty()) {
        QDir(m_textDirectory).removeRecursively();
    }
    // Photos taken in the picker. src/camerashots.cpp.
    m_cameraShots = new CameraShots(cacheDirectory + QStringLiteral("/camera"), this);
    connect(m_recorder, &VoiceRecorder::finished, this, [this](const QString &path,
                                                               const QString &mimeType,
                                                               qint64 duration) {
        sendMedia(path, mimeType, QString(), QString(), duration);
    });
    connect(m_recorder, &VoiceRecorder::failed, this, [this](const QString &message) {
        setLastError(message);
    });

    // The UI reads the grouped proxy; the core keeps filling the flat source.
    m_roomsSorted.setSourceModel(&m_rooms);
    m_spacesSorted.setSourceModel(&m_spaces);

    connect(&m_rooms, &RoomListModel::unreadTotalsChanged,
            this, &MatrixBridge::unreadTotalsChanged);

    // Diagnostics only, and only the number of rooms — never their names or
    // identifiers.
    connect(&m_rooms, &RoomListModel::countChanged, this, [this]() {
        qInfo("xmatic: room list holds %d rooms", m_rooms.count());
    });

    // A dropped diff leaves every later index off: the core sends the view anew.
    connect(&m_timeline, &DiffListModel::outOfStep, this, [this]() { requestResync(false); });
    connect(&m_threadTimeline, &DiffListModel::outOfStep, this, [this]() { requestResync(true); });
    // Setting the filter again answers with a reset of the list.
    connect(&m_rooms, &DiffListModel::outOfStep, this, [this]() { setRoomFilter(m_roomFilter); });
}

void MatrixBridge::requestResync(bool thread)
{
    if (m_openRoomId.isEmpty()) {
        return;
    }
    qWarning("xmatic: asking the core for the %s anew", thread ? "thread" : "timeline");
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), m_openRoomId);
    arguments.insert(QStringLiteral("token"),
                     QString::number(thread ? m_threadGeneration : m_timelineGeneration));
    arguments.insert(QStringLiteral("thread"), thread);
    const quint64 id = send(QStringLiteral("timeline.resync"), arguments);
    if (id != 0) {
        m_resyncs.insert(id, qMakePair(thread, thread ? m_threadGeneration : m_timelineGeneration));
    }
}

void MatrixBridge::reopenOutOfStep(bool thread, quint64 generation)
{
    if (thread) {
        if (generation != m_threadGeneration || m_openThreadRoot.isEmpty() || m_openRoomId.isEmpty()) {
            return;
        }
        qWarning("xmatic: the thread could not be sent anew, opening it again");
        openThread(m_openRoomId, m_openThreadRoot);
        return;
    }
    if (generation != m_timelineGeneration || m_openRoomId.isEmpty()) {
        return;
    }
    qWarning("xmatic: the timeline could not be sent anew, opening the room again");
    rebuildOpenTimeline(true);
}

/// The open room built anew, in its current view. `clear`: the rows are known
/// wrong and go now, not with the reset the rebuild sends.
void MatrixBridge::rebuildOpenTimeline(bool clear)
{
    if (clear) {
        m_timeline.clear();
    }
    // A rebuild closes the thread: deferred until it is closed anyway.
    if (!m_openThreadRoot.isEmpty()) {
        m_rebuildAfterThread = m_openRoomId;
        return;
    }
    m_rebuildTimeline = true;
    openRoom(m_openRoomId, m_timelineFocus);
}

MatrixBridge::~MatrixBridge()
{
    if (m_core) {
        // Clears the callback before tearing the runtime down, so no message
        // can arrive while this object is being destroyed.
        xm_core_set_callback(m_core, nullptr, nullptr);
        xm_core_free(m_core);
        m_core = nullptr;
    }
}

void MatrixBridge::deliver(void *userData, const char *json)
{
    if (!userData || !json) {
        return;
    }

    // Called from a core worker thread: copy the message and hand it to the Qt
    // event loop. Nothing else may touch this object from here.
    auto *bridge = static_cast<MatrixBridge *>(userData);
    QMetaObject::invokeMethod(bridge,
                              "handleMessage",
                              Qt::QueuedConnection,
                              Q_ARG(QString, QString::fromUtf8(json)));
}

quint64 MatrixBridge::send(const QString &command, const QJsonObject &arguments, bool wipePayload)
{
    if (!m_core) {
        setLastError(tr("The protocol core is not available."));
        return 0;
    }

    const quint64 id = m_nextId++;
    QJsonObject message = arguments;
    message.insert(QStringLiteral("id"), static_cast<double>(id));
    message.insert(QStringLiteral("cmd"), command);

    PendingCommand entry;
    entry.command = command;
    entry.sentAt = m_uptime.elapsed();
    m_pending.insert(id, entry);
    emit busyChanged();
    updateStallWatch();

    // Named variable, not chained: the pointer belongs to the temporary, whose
    // lifetime past the statement depends on the callee copying it.
    QByteArray payload = jsonToCompactString(message).toUtf8();
    xm_core_send(m_core, payload.constData());
    if (wipePayload) {
        // The buffer held a password and the core has its own copy.
        payload.fill('\0');
    }
    return id;
}

quint64 MatrixBridge::sendSecret(const QString &command, const QJsonObject &arguments,
                                 const char *field, const QString &secret)
{
    if (!m_core) {
        setLastError(tr("The protocol core is not available."));
        return 0;
    }

    const quint64 id = m_nextId++;
    QJsonObject message = arguments;
    message.insert(QStringLiteral("id"), static_cast<double>(id));
    message.insert(QStringLiteral("cmd"), command);

    PendingCommand entry;
    entry.command = command;
    entry.sentAt = m_uptime.elapsed();
    m_pending.insert(id, entry);
    emit busyChanged();
    updateStallWatch();

    // src/secretpayload.cpp: one buffer holds the secret, and it is wiped here.
    QByteArray payload = SecretPayload::build(message, field, secret);
    xm_core_send(m_core, payload.constData());
    SecretPayload::wipe(payload);
    return id;
}

void MatrixBridge::updateStallWatch()
{
    if (!m_stallWatch) {
        return;
    }
    if (m_pending.isEmpty()) {
        m_stallWatch->stop();
    } else if (!m_stallWatch->isActive()) {
        m_stallWatch->start();
    }
}

void MatrixBridge::checkStalledCommands()
{
    // Past anything a healthy homeserver takes, short of the SDK's retry budget:
    // a rate-limited request is named while it is still being retried.
    static const qint64 threshold = 10000;

    const qint64 now = m_uptime.elapsed();
    for (auto it = m_pending.begin(); it != m_pending.end(); ++it) {
        const qint64 waited = now - it->sentAt;
        if (it->reported || waited < threshold) {
            continue;
        }
        it->reported = true;
        qWarning("xmatic: %s has been waiting %d s for an answer",
                 qPrintable(it->command),
                 static_cast<int>(waited / 1000));
    }

    // A command that never came back used to sit here for good, and `busy` sits
    // on this list - one lost answer froze the sign-in page until a restart.
    static const qint64 giveUp = 120000;
    QStringList abandoned;
    bool lostDirectChat = false;
    QList<quint64> lostLocations;
    QList<quint64> lostPushes;
    QList<quint64> lostJoins;
    QList<quint64> lostInvitations;
    bool lostQueue = false;
    for (auto it = m_pending.begin(); it != m_pending.end();) {
        if (now - it->sentAt < giveUp || endsInCore(it->command)) {
            ++it;
            continue;
        }
        abandoned.append(it->command);
        // The two states that gate a page are not in this list: a lost login reply
        // froze the sign-in page, a lost pagination killed "load older messages".
        if (it.key() == m_paginateId) {
            m_paginateId = 0;
            emit paginatingChanged();
        }
        if (it.key() == m_directChatId) {
            m_directChatId = 0;
            lostDirectChat = true;
            emit startingDirectChatChanged();
        }
        // Same reason as the error path: an open whose answer never comes would
        // otherwise leave the room on its spinner, and the id filter drops every
        // older answer that could still have set it.
        if (it.key() == m_openTimelineId) {
            m_openTimelineId = 0;
            setTimelineReady(true);
            // A thread that waited for this room would wait for good.
            if (!m_threadAfterRoom.isEmpty()) {
                const QString root = m_threadAfterRoom.value(QStringLiteral("rootEventId")).toString();
                forgetOpenThread();
                emit threadFailed(root, QStringLiteral("the room did not open in time"), QString());
            }
        }
        if (it->command.startsWith(QLatin1String("login."))) {
            setLoginRunning(false);
        }
        // Flags only an answer clears.
        if (it.key() == m_searchRequest) {
            m_searchRequest = 0;
            emit searchingChanged();
        }
        if (it.key() == m_indexRequest) {
            m_indexRequest = 0;
            emit indexingChanged();
        }
        // Both send: after the loop, a send inserts into m_pending.
        if (it->command.startsWith(QLatin1String("location."))) {
            lostLocations.append(it.key());
        }
        if (it->command.startsWith(QLatin1String("queue."))) {
            lostQueue = true;
        }
        if (it->command.startsWith(QLatin1String("push."))) {
            lostPushes.append(it.key());
        }
        if (JoinActions::handles(it->command)) {
            lostJoins.append(it.key());
        }
        if (Invitations::handles(it->command)) {
            lostInvitations.append(it.key());
        }
        if (it->command.startsWith(QLatin1String("report."))) {
            m_reports->abandon(it->command);
        }
        if (it->command.startsWith(QLatin1String("servers.blocked"))) {
            m_blockedServers->abandon();
        }
        if (it->command.startsWith(QLatin1String("invites.block"))) {
            m_inviteBlock->abandon();
        }
        // The recording stays on disk: the reply that would have deleted it looks
        // the command up in `m_pending`, which this loop has just erased.
        forgetRequest(it.key());
        it = m_pending.erase(it);
    }
    // Outside the loop, for the reason given inside it.
    if (lostDirectChat) {
        const QString reason = Invitations::describe(QStringLiteral("no-answer"));
        if (m_directChatMessage.isEmpty()) {
            setLastError(reason);
        } else {
            emit directChatFailed(m_directChatUser, m_directChatMessage, reason);
        }
    }
    for (quint64 id : lostLocations) {
        m_locations->abandon(id);
    }
    for (quint64 id : lostPushes) {
        m_push->abandon(id);
    }
    for (quint64 id : lostJoins) {
        m_joins->abandon(id);
    }
    for (quint64 id : lostInvitations) {
        m_invitations->abandon(id);
    }
    // Lifts the banner's buttons.
    if (lostQueue) {
        m_sendQueue->reportUnanswered();
    }
    // A send that never answered still ends: the wipe it held up may go ahead.
    if (m_wipeDeferred && !sendInFlight()) {
        wipeOutgoingCopies();
    }
    if (!abandoned.isEmpty()) {
        qWarning("xmatic: gave up waiting for %d command(s): %s",
                 int(abandoned.count()), qPrintable(abandoned.join(QStringLiteral(", "))));
        emit busyChanged();
        updateStallWatch();
    }
}

void MatrixBridge::restoreSession()
{
    send(QStringLiteral("session.restore"));
}

void MatrixBridge::rebuildLocalData()
{
    setLastError(QString());
    // The core clears its latch with the rebuild; a row it meets again latches anew.
    m_repairTried = false;
    if (m_storageDamaged) {
        m_storageDamaged = false;
        emit storageDamagedChanged();
    }
    m_rooms.clear();
    m_spaces.clear();
    m_spaceRooms.clear();
    m_restartListsAfterRebuild = true;
    send(QStringLiteral("session.rebuildStore"));
}

/// Sailfish 4's Gecko cannot render the MAS sign-in pages - measured on 4.6,
/// and the reason the device-code grant exists. Unreadable release: assume it works.
bool MatrixBridge::browserLoginReliable() const
{
    QFile release(QStringLiteral("/etc/sailfish-release"));
    if (!release.open(QIODevice::ReadOnly | QIODevice::Text)) {
        return true;
    }
    while (!release.atEnd()) {
        const QByteArray line = release.readLine().trimmed();
        if (!line.startsWith("VERSION_ID=")) {
            continue;
        }
        const QString value = QString::fromLatin1(line.mid(11)).remove(QChar('"'));
        bool ok = false;
        const int major = value.section(QChar('.'), 0, 0).toInt(&ok);
        return !ok || major >= 5;
    }
    return true;
}

/// Only this app's own encryption half counts. On the global `busy` a picture
/// stuck in a retry made the verify buttons dead for as long as it took.
bool MatrixBridge::encryptionBusy() const
{
    for (auto it = m_pending.constBegin(); it != m_pending.constEnd(); ++it) {
        if (it.value().command.startsWith(QLatin1String("encryption."))
            || it.value().command.startsWith(QLatin1String("verification."))) {
            return true;
        }
    }
    return false;
}

/// True while a store must not be created. See the property's documentation.
bool MatrixBridge::storageBlocked() const
{
    if (m_storeKeyState == StoreKeyState::Available) {
        return false;
    }
    // Deliberately not `encryptedDataPresent`: an install predating the store key
    // has plaintext data and no key, and blocking it would strand its keys.
    if (localDataPresent(m_dataDirectory)) {
        return false;
    }
    // No way past this. The "continue without encryption" of 0.26.0 was for the
    // image without the daemon, which the package's `Requires` already keeps out.
    return true;
}

QVariantMap MatrixBridge::secretsDiagnosis() const
{
    const SecretsDiagnosis diagnosis = ::inspectSecrets();
    QVariantMap map;
    map.insert(QStringLiteral("lockStatus"), diagnosis.lockStatus);
    map.insert(QStringLiteral("masterlockHealth"), diagnosis.masterlockHealth);
    map.insert(QStringLiteral("saltDataHealth"), diagnosis.saltDataHealth);
    map.insert(QStringLiteral("collection"), diagnosis.collection);
    map.insert(QStringLiteral("errorCode"), diagnosis.errorCode);
    map.insert(QStringLiteral("errorMessage"), diagnosis.errorMessage);
    return map;
}

void MatrixBridge::retryStoreKey()
{
    StoreKeyResult result = obtainStoreKey(m_dataDirectory);
    m_storeKeyState = result.state;
    m_storeKeyReason = result.errorMessage;
    m_secretsDaemonPresent = ::secretsDaemonPresent();
    if (result.state == StoreKeyState::Available) {
        QJsonObject arguments;
        arguments.insert(QStringLiteral("storeKey"), result.key);
        result.key.fill(QChar('0'));
        // `session.restore` installs a key handed to it before it looks for a
        // session; on an empty device it answers "none" and the login follows.
        send(QStringLiteral("session.restore"), arguments, true);
    }
    emit storageChanged();
    emit storeKeyChecked(result.state == StoreKeyState::Available);
    refreshStorageStatus();
}

void MatrixBridge::retryUnlock()
{
    setLastError(QString());
    StoreKeyResult result = obtainStoreKey(m_dataDirectory);
    m_storeKeyState = result.state;
    m_storeKeyReason = result.errorMessage;
    m_secretsDaemonPresent = ::secretsDaemonPresent();
    emit storageChanged();
    QJsonObject arguments;
    if (!result.key.isEmpty()) {
        arguments.insert(QStringLiteral("storeKey"), result.key);
        // The original, not a copy of it: `fill()` resizes, which detaches a
        // shared QString - the copy would be wiped and the key would live on.
        result.key.fill(QChar('0'));
    }
    // The payload carries the key, wiped like a password. Without one the plain
    // restore reports "locked" again and the page keeps its retry.
    send(QStringLiteral("session.restore"), arguments, !arguments.isEmpty());
}

void MatrixBridge::startLogin(const QString &homeserver)
{
    const QString trimmed = homeserver.trimmed();
    if (trimmed.isEmpty()) {
        setLastError(tr("Enter a homeserver first."));
        return;
    }

    setLastError(QString());
    setLoginRunning(true);

    QJsonObject arguments;
    arguments.insert(QStringLiteral("homeserver"), trimmed);
    send(QStringLiteral("login.start"), arguments);
}

void MatrixBridge::startPasswordLogin(const QString &homeserver,
                                      const QString &user,
                                      const QString &password)
{
    const QString trimmedServer = homeserver.trimmed();
    const QString trimmedUser = user.trimmed();
    // The password is not trimmed - whitespace in it is the user's business -
    // and not validated, logged or kept: one command, then the buffer is wiped.
    if (trimmedServer.isEmpty() || trimmedUser.isEmpty() || password.isEmpty()) {
        setLastError(tr("Enter username and password first."));
        return;
    }

    setLastError(QString());
    setLoginRunning(true);

    QJsonObject arguments;
    arguments.insert(QStringLiteral("homeserver"), trimmedServer);
    arguments.insert(QStringLiteral("user"), trimmedUser);
    sendSecret(QStringLiteral("login.password"), arguments, "password", password);
    SecretPayload::wipe(password);
}

void MatrixBridge::startDeviceCodeLogin(const QString &homeserver)
{
    const QString trimmed = homeserver.trimmed();
    if (trimmed.isEmpty()) {
        setLastError(tr("Enter a homeserver first."));
        return;
    }

    setLastError(QString());
    setLoginRunning(true);

    QJsonObject arguments;
    arguments.insert(QStringLiteral("homeserver"), trimmed);
    send(QStringLiteral("login.deviceCode"), arguments);
}

void MatrixBridge::startQrLogin(const QString &homeserver, const QString &scanned)
{
    const QString trimmed = homeserver.trimmed();
    if (trimmed.isEmpty()) {
        setLastError(tr("Enter a homeserver first."));
        return;
    }
    setLastError(QString());
    setLoginRunning(true);
    QJsonObject arguments;
    arguments.insert(QStringLiteral("homeserver"), trimmed);
    if (!scanned.isEmpty()) {
        arguments.insert(QStringLiteral("scanned"), scanned);
    }
    send(QStringLiteral("login.qr"), arguments);
}

void MatrixBridge::requestRegistrationUrl(const QString &homeserver)
{
    const QString trimmed = homeserver.trimmed();
    if (trimmed.isEmpty()) {
        setLastError(tr("Enter a homeserver first."));
        return;
    }
    setLastError(QString());

    QJsonObject arguments;
    arguments.insert(QStringLiteral("homeserver"), trimmed);
    send(QStringLiteral("login.registrationUrl"), arguments);
}

void MatrixBridge::abortLogin()
{
    setLoginRunning(false);
    send(QStringLiteral("login.abort"));
}

void MatrixBridge::logout()
{
    // Before the core drops the client: afterwards the goodbye has nobody to send it.
    m_calls->leave();
    m_calls->forgetRelays();
    m_push->forget();
    send(QStringLiteral("logout"));
}

void MatrixBridge::startRoomList()
{
    m_roomListWanted = true;
    send(QStringLiteral("roomlist.start"));
}

void MatrixBridge::setRoomFilter(const QString &pattern)
{
    m_roomFilter = pattern;
    QJsonObject arguments;
    arguments.insert(QStringLiteral("pattern"), pattern);
    send(QStringLiteral("roomlist.filter"), arguments);
}

void MatrixBridge::loadMoreRooms()
{
    send(QStringLiteral("roomlist.more"));
}

void MatrixBridge::setUnreadCount(const QString &count)
{
    const RoomListModel::CountMode mode = count == QLatin1String("none")
            ? RoomListModel::CountNone
            : count == QLatin1String("notifying") ? RoomListModel::CountNotifying
                                                  : RoomListModel::CountAll;
    m_rooms.setCountMode(mode);
    m_spaces.setCountMode(mode);
    m_spaceRooms.setCountMode(mode);
    if (count != m_unreadCount) {
        m_unreadCount = count;
        bumpSpaceCounts();
    }
}

void MatrixBridge::setRoomOrder(bool byName, bool unreadFirst)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("byName"), byName);
    arguments.insert(QStringLiteral("unreadFirst"), unreadFirst);
    send(QStringLiteral("roomlist.order"), arguments);
}

void MatrixBridge::startSpaces()
{
    m_spacesWanted = true;
    send(QStringLiteral("spaces.start"));
}

void MatrixBridge::stopSpaces()
{
    m_spacesWanted = false;
    send(QStringLiteral("spaces.stop"));
}

void MatrixBridge::openSpace(const QString &roomId)
{
    if (roomId.isEmpty()) {
        qWarning("xmatic: open space requested without an id");
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    send(QStringLiteral("space.open"), arguments);
}

void MatrixBridge::closeSpace()
{
    send(QStringLiteral("space.close"));
}

void MatrixBridge::createSpace(const QString &name)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("name"), name);
    send(QStringLiteral("space.create"), arguments);
}

void MatrixBridge::leaveSpace(const QString &roomId)
{
    if (roomId.isEmpty()) {
        qWarning("xmatic: leave space requested without an id");
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    send(QStringLiteral("space.leave"), arguments);
}

void MatrixBridge::moveRoomToSpace(const QString &fromSpaceId,
                                   const QString &toSpaceId,
                                   const QString &roomId)
{
    if (fromSpaceId.isEmpty() || toSpaceId.isEmpty() || roomId.isEmpty()) {
        qWarning("xmatic: move-to-space requested without ids");
        return;
    }
    // Added before removed on purpose: if one of the two writes fails, the
    // room is in both spaces rather than in none.
    addRoomToSpace(toSpaceId, roomId);
    removeRoomFromSpace(fromSpaceId, roomId);
}

void MatrixBridge::addRoomToSpace(const QString &spaceId, const QString &roomId)
{
    if (spaceId.isEmpty() || roomId.isEmpty()) {
        qWarning("xmatic: add-to-space requested without ids");
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("spaceId"), spaceId);
    arguments.insert(QStringLiteral("roomId"), roomId);
    send(QStringLiteral("space.addChild"), arguments);
}

void MatrixBridge::removeRoomFromSpace(const QString &spaceId, const QString &roomId)
{
    if (spaceId.isEmpty() || roomId.isEmpty()) {
        qWarning("xmatic: remove-from-space requested without ids");
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("spaceId"), spaceId);
    arguments.insert(QStringLiteral("roomId"), roomId);
    send(QStringLiteral("space.removeChild"), arguments);
}

bool MatrixBridge::roomInvited(const QString &roomId) const
{
    return m_rooms.isInvite(roomId);
}

void MatrixBridge::openRoom(const QString &roomId, const QString &focus)
{
    if (roomId.isEmpty()) {
        qWarning("xmatic: open room requested without an id");
        return;
    }

    if (roomId == m_openRoomId && focus.isEmpty() && m_timelineFocus.isEmpty()
        && !m_rebuildTimeline) {
        // Already subscribed, rows kept. Asked anyway and without clearing: the core
        // answers `rebuilt: false` with where reading stopped, which a fresh page needs.
        qInfo("xmatic: room already open, %d rows kept", m_timeline.count());
        QJsonObject kept;
        kept.insert(QStringLiteral("roomId"), roomId);
        kept.insert(QStringLiteral("receipts"),
                    m_settings && m_settings->showReadStatus());
        // *Not* bumped here: the same view carries on and the core keeps the
        // stream it has. Raising it silenced every diff until a restart.
        kept.insert(QStringLiteral("token"), QString::number(m_timelineGeneration));
        m_openTimelineId = send(QStringLiteral("timeline.open"), kept);
        return;
    }

    qInfo("xmatic: opening a room%s", focus.isEmpty() ? "" : " (focused)");
    closeThread();
    setTimelineReady(false);

    // The model is emptied right away so the previous room's messages never
    // flash up under the new room's header.
    m_timeline.clear();
    if (m_openRoomId != roomId && !m_pinnedEventIds.isEmpty()) {
        m_pinnedEventIds.clear();
        m_pinnedPreview.clear();
        emit pinnedChanged();
    }
    if (m_openRoomId != roomId && !m_successorRoomId.isEmpty()) {
        // The core answers for the new room within the same open, but the
        // banner must not stand over the wrong conversation until it does.
        m_successorRoomId.clear();
        m_replacementReason.clear();
        m_replacementJoined = false;
        emit tombstoneChanged();
    }
    if (m_openRoomId != roomId) {
        // Memory hygiene, not correctness: the core prefixes attachment keys per
        // room, but nothing else would ever drop them over a long session.
        m_media.clear();
    }
    m_openRoomId = roomId;
    m_sendQueue->setRoom(roomId);
    if (m_timelineFocus != focus) {
        m_timelineFocus = focus;
        emit timelineFocusChanged();
    }
    setTimelineAtStart(false);
    // Only a slice has anything ahead of it.
    setTimelineAtEnd(focus.isEmpty() || focus == QLatin1String("pinned"));
    // A pagination still in flight belongs to the room being left. Left standing,
    // its id kept "load older messages" greyed out here and its answer declared
    // this room at its start.
    if (m_paginateId != 0) {
        m_paginateId = 0;
        emit paginatingChanged();
    }
    // Rights belong to a room, and only a successful open writes them. Kept, they
    // offer what this room's server refuses - or hide what it allows.
    if (!m_roomPermissions.isEmpty() || !m_roomDirectPeer.isEmpty() || m_roomDirect) {
        m_roomPermissions.clear();
        m_roomDirectPeer.clear();
        m_roomDirect = false;
        emit roomPermissionsChanged();
    }
    emit openRoomChanged();

    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    if (!focus.isEmpty()) {
        arguments.insert(QStringLiteral("focus"), focus);
    }
    arguments.insert(QStringLiteral("receipts"),
                     m_settings && m_settings->showReadStatus());
    arguments.insert(QStringLiteral("token"), QString::number(++m_timelineGeneration));
    if (m_rebuildTimeline) {
        arguments.insert(QStringLiteral("rebuild"), true);
        m_rebuildTimeline = false;
    }
    m_openTimelineId = send(QStringLiteral("timeline.open"), arguments);

    // Pull this room's keys out of the backup too: messages older than this
    // device can only be read that way, and the timeline retries on arrival.
    if (m_encryptionStatus.value(QStringLiteral("backupEnabled")).toBool()) {
        fetchRoomKeys(roomId);
    }
}

void MatrixBridge::closeRoom()
{
    if (m_openRoomId.isEmpty()) {
        return;
    }
    const QString closing = m_openRoomId;
    m_openRoomId.clear();
    m_sendQueue->setRoom(QString());
    if (!m_timelineFocus.isEmpty()) {
        m_timelineFocus.clear();
        emit timelineFocusChanged();
    }
    if (!m_pinnedEventIds.isEmpty()) {
        m_pinnedEventIds.clear();
        m_pinnedPreview.clear();
        emit pinnedChanged();
    }
    setTimelineReady(false);
    emit openRoomChanged();
    m_timeline.clear();
    // The core closes the thread with the room; only the model remains.
    m_openThreadRoot.clear();
    m_threadAfterRoom = QJsonObject();
    m_threadTimeline.clear();
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), closing);
    // The view being left: re-entering the room opens another under a new token,
    // and this close must not reach that one.
    arguments.insert(QStringLiteral("token"), QString::number(m_timelineGeneration));
    send(QStringLiteral("timeline.close"), arguments);
}

void MatrixBridge::loadOlder()
{
    // One at a time. A second request in flight makes the first answer
    // impossible to attribute, which is what the automatic fill needs.
    if (m_paginateId != 0) {
        return;
    }

    qInfo("xmatic: loading older messages, %d rows so far", m_timeline.count());
    QJsonObject arguments;
    // The room as it is now: the core paginates what is open, and by the time
    // this is answered that may be another one.
    arguments.insert(QStringLiteral("roomId"), m_openRoomId);
    const quint64 id = send(QStringLiteral("timeline.paginate"), arguments);
    if (id == 0) {
        return;
    }
    m_paginateId = id;
    m_paginateForwards = false;
    emit paginatingChanged();
}

void MatrixBridge::loadNewer()
{
    // The same one-at-a-time rule as backwards; live has nothing ahead.
    if (m_paginateId != 0 || m_timelineAtEnd) {
        return;
    }
    qInfo("xmatic: loading newer messages, %d rows so far", m_timeline.count());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), m_openRoomId);
    arguments.insert(QStringLiteral("forwards"), true);
    const quint64 id = send(QStringLiteral("timeline.paginate"), arguments);
    if (id == 0) {
        return;
    }
    m_paginateId = id;
    m_paginateForwards = true;
    emit paginatingChanged();
}

void MatrixBridge::openThread(const QString &roomId, const QString &rootEventId)
{
    if (roomId.isEmpty() || rootEventId.isEmpty()) {
        qWarning("xmatic: open thread requested without ids");
        return;
    }
    // Commands run concurrently, and a room's open drops its thread: the room's
    // answer has to be there first, also for an open of this room still in flight.
    const bool otherRoom = roomId != m_openRoomId;
    if (otherRoom) {
        openRoom(roomId);
    }
    const bool roomFirst = otherRoom || m_openTimelineId != 0;
    setLastError(QString());
    m_threadTimeline.clear();
    m_openThreadRoot = rootEventId;
    m_threadInstalled = false;
    // Reopening the same thread has to be told from the one before: the aborted
    // task's diffs can still be in the Qt queue. The root alone does not.
    ++m_threadGeneration;
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("rootEventId"), rootEventId);
    arguments.insert(QStringLiteral("token"), QString::number(m_threadGeneration));
    if (roomFirst) {
        m_threadAfterRoom = arguments;
        return;
    }
    m_threadAfterRoom = QJsonObject();
    sendThreadOpen(arguments);
}

void MatrixBridge::sendThreadOpen(const QJsonObject &arguments)
{
    const quint64 id = send(QStringLiteral("thread.open"), arguments);
    if (id != 0) {
        ThreadRequest request;
        request.root = arguments.value(QStringLiteral("rootEventId")).toString();
        request.generation = arguments.value(QStringLiteral("token")).toString().toULongLong();
        m_threadRequests.insert(id, request);
    }
}

void MatrixBridge::rememberThreadRequest(quint64 id, const QString &root, const QString &unsent)
{
    if (id == 0) {
        return;
    }
    ThreadRequest request;
    request.root = root;
    request.unsent = unsent;
    request.generation = m_threadGeneration;
    m_threadRequests.insert(id, request);
}

void MatrixBridge::forgetOpenThread()
{
    m_openThreadRoot.clear();
    m_threadInstalled = false;
    m_threadAfterRoom = QJsonObject();
    // Late diffs of that open are dropped by the generation.
    ++m_threadGeneration;
    m_threadTimeline.clear();
    if (!m_rebuildAfterThread.isEmpty()) {
        const QString room = m_rebuildAfterThread;
        m_rebuildAfterThread.clear();
        // Next turn: this may run inside `openRoom`.
        QTimer::singleShot(0, this, [this, room]() {
            if (room == m_openRoomId && m_openThreadRoot.isEmpty()) {
                rebuildOpenTimeline(false);
            }
        });
    }
}

bool MatrixBridge::threadOpen(const QString &rootEventId) const
{
    return !rootEventId.isEmpty() && rootEventId == m_openThreadRoot;
}

void MatrixBridge::closeThread(const QString &rootEventId)
{
    if (m_openThreadRoot.isEmpty()
        || (!rootEventId.isEmpty() && rootEventId != m_openThreadRoot)) {
        return;
    }
    // Named, because commands are independent tasks: a close and an open issued
    // back to back can arrive in either order.
    QJsonObject arguments;
    arguments.insert(QStringLiteral("rootEventId"), m_openThreadRoot);
    forgetOpenThread();
    send(QStringLiteral("thread.close"), arguments);
}

/// The picked mentions as the core takes them. Never the names: those are
/// looked up there, so what is linked comes from the room, not from the field.
static QJsonArray mentionArray(const QStringList &mentions)
{
    QJsonArray array;
    for (const QString &id : mentions) {
        if (!id.isEmpty()) {
            array.append(id);
        }
    }
    return array;
}

bool MatrixBridge::sendThreadMessage(const QString &rootEventId, const QString &body,
                                     const QStringList &mentions, bool emote)
{
    if (body.trimmed().isEmpty() || !threadOpen(rootEventId)) {
        return false;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("body"), body);
    arguments.insert(QStringLiteral("mentions"), mentionArray(mentions));
    arguments.insert(QStringLiteral("threadRoot"), rootEventId);
    arguments.insert(QStringLiteral("emote"), emote);
    const quint64 id = send(QStringLiteral("thread.send"), arguments);
    if (id == 0) {
        return false;
    }
    // As it was typed: a refused post comes back into the line.
    static const QRegularExpression command(QStringLiteral("^/(me|invite|join)(\\s|$)"),
                                            QRegularExpression::CaseInsensitiveOption);
    rememberThreadRequest(id, rootEventId,
                          emote ? QStringLiteral("/me ") + body
                                : command.match(body).hasMatch() ? QLatin1Char('/') + body : body);
    return true;
}

void MatrixBridge::threadLoadOlder(const QString &rootEventId)
{
    if (!threadOpen(rootEventId)) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("threadRoot"), rootEventId);
    rememberThreadRequest(send(QStringLiteral("thread.paginate"), arguments), rootEventId, QString());
}

void MatrixBridge::pinMessage(const QString &eventId, bool pin)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("eventId"), eventId);
    arguments.insert(QStringLiteral("pin"), pin);
    send(QStringLiteral("timeline.pin"), arguments);
}

void MatrixBridge::loadRoomInfo(const QString &roomId)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    send(QStringLiteral("room.info"), arguments);
}

void MatrixBridge::setRoomMuted(const QString &roomId, bool muted)
{
    // The quick toggle in the room list: muting sets the explicit rule,
    // unmuting returns the room to the account default.
    setRoomNotifyMode(roomId, muted ? QStringLiteral("mute") : QStringLiteral("default"));
}

void MatrixBridge::setRoomNotifyMode(const QString &roomId, const QString &mode)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("mode"), mode);
    send(QStringLiteral("room.setNotifyMode"), arguments);
}

void MatrixBridge::setRoomFavourite(const QString &roomId, bool favourite)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("favourite"), favourite);
    send(QStringLiteral("room.setFavourite"), arguments);
}

void MatrixBridge::setRoomLowPriority(const QString &roomId, bool lowPriority)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("lowPriority"), lowPriority);
    send(QStringLiteral("room.setLowPriority"), arguments);
}

QString MatrixBridge::emojiDirectory() const
{
    return m_dataDirectory + QStringLiteral("/emoji");
}

QString MatrixBridge::emojiSource(const QString &key) const
{
    if (key.isEmpty()) {
        return QString();
    }
    const auto cached = m_emojiSources.constFind(key);
    if (cached != m_emojiSources.constEnd()) {
        return *cached;
    }

    // Name built from the reaction the way emoji sets name their files: code
    // points in hex, joined by a dash, variation selector dropped unless joined.
    const QVector<uint> points = key.toUcs4();
    const bool joined = points.contains(0x200D);
    QStringList parts;
    QStringList bare;
    for (uint point : points) {
        const QString hex = QString::number(point, 16);
        if (point != 0xFE0F) {
            bare.append(hex);
        }
        if (point == 0xFE0F && !joined) {
            continue;
        }
        parts.append(hex);
    }

    // Second name: the first without any variation selector. Sets disagree on
    // some sequences, and a different spelling should not read as "no picture".
    QStringList names;
    names.append(parts.join(QLatin1Char('-')));
    if (bare != parts) {
        names.append(bare.join(QLatin1Char('-')));
    }

    QString found;
    // A set read in through the app is served by the provider against its
    // checksums; a hand-copied one is opened as a plain file, unchecked.
    const bool checked = m_emojiStore && m_emojiStore->verified();
    for (const QString &name : names) {
        if (name.isEmpty()) {
            continue;
        }
        if (checked) {
            if (m_emojiStore->knows(name + QStringLiteral(".png"))) {
                found = QStringLiteral("image://xmatic-emoji/") + name;
                break;
            }
            continue;
        }
        const QString base = emojiDirectory() + QLatin1Char('/') + name;
        // PNG only: a hand-copied set has no checksums, and handing an SVG to Qt
        // 5.6's parser once per row per redraw is what this must not do.
        for (const QString &extension : { QStringLiteral(".png") }) {
            const QFileInfo file(base + extension);
            if (file.exists() && file.isFile() && file.size() <= 64 * 1024) {
                found = QUrl::fromLocalFile(file.absoluteFilePath()).toString();
                break;
            }
        }
        if (!found.isEmpty()) {
            break;
        }
    }


    m_emojiSources.insert(key, found);
    return found;
}

void MatrixBridge::clearLastError()
{
    setLastError(QString());
}

void MatrixBridge::forgetRequest(quint64 id)
{
    // The registers that remember what a command was about. Emptied on the reply,
    // on the error, and - a dropped answer being neither - by the watchdog.
    m_mediaRequests.remove(id);
    m_hierarchyRequests.remove(id);
    m_recipientRequests.remove(id);
    m_removeRequests.remove(id);
    m_readerRequests.remove(id);
    m_reactorRequests.remove(id);
    m_threadRequests.remove(id);
    m_throwawaySends.remove(id);
    // A repair whose answer never came was not an attempt. Left set, the flag
    // spends the only try of this run on nothing. The id stays: a late answer
    // is matched by it, and `handleReply` is what clears it.
    if (id != 0 && id == m_repairId) {
        m_repairTried = false;
    }
}

void MatrixBridge::markRoomRead(const QString &roomId)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    // The same question the room's own mark-read asks. Without it the core sent
    // the receipt regardless, so the privacy switch held in one path only.
    arguments.insert(QStringLiteral("receipt"),
                     !m_settings || m_settings->sendReadReceipts());
    send(QStringLiteral("room.markRead"), arguments);
}

void MatrixBridge::markRoomUnread(const QString &roomId)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    send(QStringLiteral("room.markUnread"), arguments);
}

void MatrixBridge::resolveRoom(const QString &address, bool local)
{
    if (address.trimmed().isEmpty()) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("address"), address.trimmed());
    arguments.insert(QStringLiteral("local"), local);
    const quint64 id = send(QStringLiteral("room.resolve"), arguments);
    if (id != 0) {
        m_resolveRequests.insert(id, qMakePair(address.trimmed(), local));
    }
}

void MatrixBridge::checkRecipients(const QString &roomId)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    const quint64 id = send(QStringLiteral("room.checkRecipients"), arguments);
    m_recipientRequests.insert(id, roomId);
}

void MatrixBridge::enableEncryption(const QString &roomId)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    send(QStringLiteral("room.enableEncryption"), arguments);
}

void MatrixBridge::fetchProfile()
{
    send(QStringLiteral("account.get"));
}

void MatrixBridge::setDisplayName(const QString &name)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("name"), name);
    send(QStringLiteral("account.setDisplayName"), arguments);
}

void MatrixBridge::setAvatarFile(const QString &path)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("path"), path);
    send(QStringLiteral("account.setAvatar"), arguments);
}

void MatrixBridge::searchDirectory(const QString &pattern, const QString &server)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("pattern"), pattern);
    if (!server.trimmed().isEmpty()) {
        arguments.insert(QStringLiteral("server"), server.trimmed());
    }
    send(QStringLiteral("directory.search"), arguments);
}

// A server name as the user may type it: with a scheme, a trailing slash or
// stray spaces. Reduced to the bare name the directory API expects.
void MatrixBridge::directoryLoadMore()
{
    send(QStringLiteral("directory.loadMore"));
}

void MatrixBridge::stopDirectory()
{
    send(QStringLiteral("directory.stop"));
    m_directory.clear();
    if (!m_directoryAtEnd) {
        m_directoryAtEnd = true;
        emit directoryStateChanged();
    }
}

void MatrixBridge::indexRoom(const QString &roomId)
{
    if (m_indexRequest != 0) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    m_indexRequest = send(QStringLiteral("search.index"), arguments);
    emit indexingChanged();
}

void MatrixBridge::searchRoom(const QString &roomId, const QString &query)
{
    setLastError(QString());
    m_searchRoomId = roomId;
    m_searchQuery = query.trimmed();
    m_searchOffset = 0;
    m_searchResults.clear();
    if (m_searchHasMore) {
        m_searchHasMore = false;
        emit searchHasMoreChanged();
    }
    // An emptied box is not a search that found nothing, and it keeps the core
    // out of a query the user is in the middle of deleting.
    if (m_searchQuery.isEmpty()) {
        if (m_searchRequest != 0) {
            m_searchRequest = 0;
            emit searchingChanged();
        }
        return;
    }
    sendSearchPage();
}

void MatrixBridge::searchMore()
{
    if (m_searchRequest != 0 || !m_searchHasMore || m_searchQuery.isEmpty()) {
        return;
    }
    sendSearchPage();
}

void MatrixBridge::clearSearch()
{
    m_searchResults.clear();
    m_searchRoomId.clear();
    m_searchQuery.clear();
    m_searchOffset = 0;
    if (m_searchHasMore) {
        m_searchHasMore = false;
        emit searchHasMoreChanged();
    }
    if (m_searchRequest != 0) {
        m_searchRequest = 0;
        emit searchingChanged();
    }
}

/// Asks for the page at the current offset and remembers which request it is.
/// Only that answer may touch the model.
void MatrixBridge::sendSearchPage()
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), m_searchRoomId);
    arguments.insert(QStringLiteral("query"), m_searchQuery);
    arguments.insert(QStringLiteral("offset"), m_searchOffset);
    arguments.insert(QStringLiteral("limit"), SearchPageSize);
    m_searchRequest = send(QStringLiteral("search.room"), arguments);
    emit searchingChanged();
}

void MatrixBridge::loadMembers(const QString &roomId)
{
    // A stale error from elsewhere would show up on the freshly opened page.
    setLastError(QString());
    m_members.clear();
    m_membersRoomId = roomId;
    emit membersRoomChanged();
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    m_membersRequest = send(QStringLiteral("members.load"), arguments);
}

void MatrixBridge::removeMember(const QString &roomId, const QString &userId)
{
    setLastError(QString());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("userId"), userId);
    const quint64 id = send(QStringLiteral("member.remove"), arguments);
    m_removeRequests.insert(id, userId);
}

void MatrixBridge::loadMemberProfile(const QString &roomId, const QString &userId)
{
    setLastError(QString());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("userId"), userId);
    send(QStringLiteral("member.profile"), arguments);
}

void MatrixBridge::banMember(const QString &roomId, const QString &userId)
{
    setLastError(QString());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("userId"), userId);
    send(QStringLiteral("member.ban"), arguments);
}

void MatrixBridge::unbanMember(const QString &roomId, const QString &userId)
{
    setLastError(QString());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("userId"), userId);
    send(QStringLiteral("member.unban"), arguments);
}

void MatrixBridge::setMemberPower(const QString &roomId, const QString &userId, int power)
{
    setLastError(QString());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("userId"), userId);
    arguments.insert(QStringLiteral("power"), power);
    send(QStringLiteral("member.setPower"), arguments);
}

void MatrixBridge::setMemberIgnored(const QString &userId, bool ignored)
{
    setLastError(QString());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("userId"), userId);
    arguments.insert(QStringLiteral("ignored"), ignored);
    send(QStringLiteral("member.setIgnored"), arguments);
}

void MatrixBridge::withdrawMemberVerification(const QString &userId)
{
    setLastError(QString());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("userId"), userId);
    send(QStringLiteral("member.withdrawVerification"), arguments);
}

void MatrixBridge::loadIgnoredUsers()
{
    setLastError(QString());
    send(QStringLiteral("account.ignoredUsers"));
}

void MatrixBridge::resetRoomKeys(const QString &roomId)
{
    if (roomId.isEmpty()) {
        return;
    }
    setLastError(QString());
    qInfo("xmatic: resetting the room key");
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    send(QStringLiteral("room.resetKeys"), arguments);
}

void MatrixBridge::fetchSpaceHierarchy(const QString &spaceId)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), spaceId);
    const quint64 id = send(QStringLiteral("space.hierarchy"), arguments);
    m_hierarchyRequests.insert(id, spaceId);
}

void MatrixBridge::sendMessage(const QString &body, const QStringList &mentions, bool emote)
{
    // Length only, never content: this exists to tell "the UI never asked"
    // apart from "the server refused".
    qInfo("xmatic: send requested, %d characters", body.trimmed().length());

    if (body.trimmed().isEmpty()) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("body"), body);
    arguments.insert(QStringLiteral("mentions"), mentionArray(mentions));
    arguments.insert(QStringLiteral("emote"), emote);
    send(QStringLiteral("timeline.send"), arguments);
}

void MatrixBridge::markRead()
{
    // Not from a slice or the pinned view; the core refuses too.
    if (!m_timelineFocus.isEmpty()) {
        return;
    }
    // The privacy switch governs the receipt others see, not the fully-read
    // marker: holding that back hid nothing and cost the position the room opens at.
    QJsonObject arguments;
    arguments.insert(QStringLiteral("receipt"),
                     !m_settings || m_settings->sendReadReceipts());
    send(QStringLiteral("timeline.markRead"), arguments);
}

bool MatrixBridge::shareableFile(const QString &path) const
{
    QString local = path;
    if (local.startsWith(QLatin1String("file://"))) {
        local = QUrl(local).toLocalFile();
    }
    const QFileInfo info(local);
    const QString resolved = info.canonicalFilePath().isEmpty()
            ? info.absoluteFilePath()
            : info.canonicalFilePath();
    if (resolved.isEmpty()) {
        return false;
    }

    // Canonical on both sides, so a link cannot point in from outside.
    const QStringList mine {
        m_dataDirectory,
        m_cacheDirectory,
        QStandardPaths::writableLocation(QStandardPaths::AppConfigLocation),
    };
    for (const QString &directory : mine) {
        if (directory.isEmpty()) {
            continue;
        }
        const QFileInfo own(directory);
        const QString ownPath = own.canonicalFilePath().isEmpty()
                ? own.absoluteFilePath()
                : own.canonicalFilePath();
        if (!ownPath.isEmpty()
            && (resolved == ownPath || resolved.startsWith(ownPath + QLatin1Char('/')))) {
            qWarning("xmatic: a share pointed at this app's own data and was refused");
            return false;
        }
    }
    return true;
}

void MatrixBridge::clearMediaCache()
{
    m_linkPreviews->clear();
    m_locations->clear();
    if (m_cacheDirectory.isEmpty()) {
        return;
    }
    // Everything this app decrypts into. A wipe that leaves some of it behind is
    // not one - but `outgoing` and `stills` are also what a running upload reads
    // from, and the copy is handed to the core by path, not by content. Taking it
    // mid-send loses the picture or its preview, which is why the prune beside
    // them keeps a day. So: these three now, those two when nothing is sending.
    for (const QString &directory : { QStringLiteral("media"),
                                      QStringLiteral("voice"),
                                      QStringLiteral("transcribe") }) {
        QDir(m_cacheDirectory + QLatin1Char('/') + directory).removeRecursively();
    }
    m_media.clear();
    if (sendInFlight()) {
        m_wipeDeferred = true;
        return;
    }
    wipeOutgoingCopies();
}

bool MatrixBridge::sendInFlight() const
{
    if (m_videoStillsRunning > 0) {
        return true;
    }
    for (const PendingCommand &entry : m_pending) {
        if (entry.command == QLatin1String("timeline.sendMedia")
            || entry.command == QLatin1String("room.forward")) {
            return true;
        }
    }
    return false;
}

void MatrixBridge::wipeOutgoingCopies()
{
    m_wipeDeferred = false;
    if (m_cacheDirectory.isEmpty()) {
        return;
    }
    // `text`, `camera`: read by a running upload.
    for (const QString &directory : { QStringLiteral("outgoing"), QStringLiteral("stills"),
                                      QStringLiteral("text"), QStringLiteral("camera") }) {
        QDir(m_cacheDirectory + QLatin1Char('/') + directory).removeRecursively();
    }
}

bool MatrixBridge::callerAllowed(const QString &userId) const
{
    return m_privateLists.value(QStringLiteral("callers")).contains(userId.trimmed());
}

void MatrixBridge::allowCaller(const QString &userId)
{
    const QString id = userId.trimmed();
    // A Matrix address and nothing that could be a pattern: the list is
    // compared literally.
    if (!id.startsWith(QLatin1Char('@')) || !id.contains(QLatin1Char(':'))) {
        return;
    }
    QStringList callers = m_privateLists.value(QStringLiteral("callers"));
    if (callers.contains(id)) {
        return;
    }
    callers.append(id);
    sendPrivateList(QStringLiteral("callers"), callers);
}

void MatrixBridge::forbidCaller(const QString &userId)
{
    QStringList callers = m_privateLists.value(QStringLiteral("callers"));
    if (callers.removeAll(userId.trimmed()) == 0) {
        return;
    }
    sendPrivateList(QStringLiteral("callers"), callers);
}

bool MatrixBridge::recipientTrusted(const QString &userId) const
{
    return m_privateLists.value(QStringLiteral("trusted")).contains(userId);
}

void MatrixBridge::trustRecipient(const QString &userId)
{
    QStringList trusted = m_privateLists.value(QStringLiteral("trusted"));
    if (userId.isEmpty() || trusted.contains(userId)) {
        return;
    }
    trusted.append(userId);
    sendPrivateList(QStringLiteral("trusted"), trusted);
}

int MatrixBridge::resetRecipientWarnings()
{
    const int count = m_privateLists.value(QStringLiteral("trusted")).count();
    if (count > 0) {
        sendPrivateList(QStringLiteral("trusted"), QStringList());
    }
    return count;
}

void MatrixBridge::sendPrivateList(const QString &list, const QStringList &values)
{
    if (!m_privateListsReadable) {
        // Locked or damaged: writing now would replace what could not be read.
        setLastError(tr("The stored lists cannot be read right now."));
        return;
    }

    // Local first, so the UI does not wait for a round trip; the answer
    // carries the stored truth and overwrites it.
    m_privateLists.insert(list, values);
    sendPrivateLists();
}

/// Writes every list in one command. The core replaces the file with what
/// arrives, so there is no read-modify-write to race with.
void MatrixBridge::sendPrivateLists()
{
    if (!m_privateListsReadable) {
        setLastError(tr("The stored lists cannot be read right now."));
        return;
    }

    emit privateListsChanged();
    pushCallPolicy();

    QJsonObject lists;
    for (auto it = m_privateLists.constBegin(); it != m_privateLists.constEnd(); ++it) {
        lists.insert(it.key(), QJsonArray::fromStringList(it.value()));
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("lists"), lists);
    send(QStringLiteral("private.set"), arguments);
}

void MatrixBridge::pushCallPolicy()
{
    if (!m_settings) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("policy"), m_settings->callPolicy());
    arguments.insert(QStringLiteral("groups"), m_settings->groupCalls());
    arguments.insert(QStringLiteral("video"), m_settings->videoCalls());
    arguments.insert(QStringLiteral("flood"), m_settings->callFlood());
    arguments.insert(QStringLiteral("classic"), m_settings->classicCalls());
    arguments.insert(QStringLiteral("allowed"),
                     QJsonArray::fromStringList(allowedCallers()));
    send(QStringLiteral("calls.setPolicy"), arguments);
    const bool classic = m_settings->classicCalls();
    if (m_calls) {
        // Switched on while signed in: the relay credentials were never asked for.
        if (classic && !m_calls->classicCalls() && m_sessionState == QLatin1String("signed-in")) {
            send(QStringLiteral("call.turnServers"));
        } else if (!classic && m_calls->classicCalls()) {
            m_calls->forgetRelays();
        }
        m_calls->setClassicCalls(classic);
    }
}

void MatrixBridge::setEmojiStore(EmojiStore *store)
{
    m_emojiStore = store;
    if (!m_emojiStore) {
        return;
    }
    // Reading a set in, or dropping it, changes every cached lookup. Both signals
    // may come from the image thread, hence queued.
    const auto invalidate = [this]() {
        m_emojiSources.clear();
        ++m_emojiRevision;
        emit emojiRevisionChanged();
    };
    connect(m_emojiStore, &EmojiStore::contentChanged, this, invalidate, Qt::QueuedConnection);
    connect(m_emojiStore, &EmojiStore::tamperedChanged, this, invalidate, Qt::QueuedConnection);
}

void MatrixBridge::loadRoomLink(const QString &roomId)
{
    if (roomId.isEmpty()) {
        return;
    }
    setLastError(QString());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    send(QStringLiteral("room.permalink"), arguments);
}

void MatrixBridge::loadReaders(const QString &eventId, const QString &threadRoot)
{
    if (eventId.isEmpty()) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("eventId"), eventId);
    if (!threadRoot.isEmpty()) {
        arguments.insert(QStringLiteral("threadRoot"), threadRoot);
    }
    const quint64 id = send(QStringLiteral("timeline.readers"), arguments);
    m_readerRequests.insert(id, eventId);
}

void MatrixBridge::loadReactors(const QString &eventId, const QString &key,
                                const QString &threadRoot)
{
    if (eventId.isEmpty() || key.isEmpty()) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("eventId"), eventId);
    arguments.insert(QStringLiteral("key"), key);
    if (!threadRoot.isEmpty()) {
        arguments.insert(QStringLiteral("threadRoot"), threadRoot);
    }
    m_reactorRequests.insert(send(QStringLiteral("timeline.reactors"), arguments));
}

void MatrixBridge::requestVerification(const QString &userId)
{
    setLastError(QString());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("userId"), userId.trimmed());
    send(QStringLiteral("verification.request"), arguments);
}

void MatrixBridge::createRoom(const QVariantMap &options)
{
    const QString name = options.value(QStringLiteral("name")).toString().trimmed();
    if (name.isEmpty()) {
        return;
    }
    setLastError(QString());

    QJsonObject arguments;
    arguments.insert(QStringLiteral("name"), name);
    arguments.insert(QStringLiteral("topic"),
                     options.value(QStringLiteral("topic")).toString().trimmed());
    arguments.insert(QStringLiteral("alias"),
                     options.value(QStringLiteral("alias")).toString().trimmed());
    arguments.insert(QStringLiteral("encrypted"),
                     options.value(QStringLiteral("encrypted")).toBool());
    arguments.insert(QStringLiteral("public"),
                     options.value(QStringLiteral("public")).toBool());
    arguments.insert(QStringLiteral("historyVisibility"),
                     options.value(QStringLiteral("historyVisibility")).toString());
    arguments.insert(QStringLiteral("readOnly"),
                     options.value(QStringLiteral("readOnly")).toBool());
    arguments.insert(QStringLiteral("equalPower"),
                     options.value(QStringLiteral("equalPower")).toBool());
    // Absent means yes for this one, so the default cannot be read off a
    // missing key the way the flags above are.
    arguments.insert(QStringLiteral("federate"),
                     options.contains(QStringLiteral("federate"))
                             ? options.value(QStringLiteral("federate")).toBool()
                             : true);

    QJsonArray invited;
    const QStringList entries = options.value(QStringLiteral("invite")).toStringList();
    for (const QString &entry : entries) {
        const QString trimmed = entry.trimmed();
        if (!trimmed.isEmpty()) {
            invited.append(trimmed);
        }
    }
    arguments.insert(QStringLiteral("invite"), invited);

    send(QStringLiteral("room.create"), arguments);
}

void MatrixBridge::leaveRoom(const QString &roomId)
{
    if (roomId.isEmpty()) {
        qWarning("xmatic: leave room requested without an id");
        return;
    }
    closeBeforeLeaving(roomId);
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    send(QStringLiteral("room.leave"), arguments);
}

void MatrixBridge::closeBeforeLeaving(const QString &roomId)
{
    setLastError(QString());
    // Left while open, the timeline would stay subscribed to a room the account is no longer in.
    if (roomId == m_openRoomId) {
        closeRoom();
    }
}

void MatrixBridge::inviteToRoom(const QString &roomId, const QString &userId)
{
    if (roomId.isEmpty() || userId.trimmed().isEmpty()) {
        return;
    }
    setLastError(QString());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("userId"), userId.trimmed());
    send(QStringLiteral("room.invite"), arguments);
}

void MatrixBridge::startDirectChat(const QString &userId, const QString &message)
{
    if (userId.trimmed().isEmpty() || m_directChatId != 0) {
        return;
    }
    setLastError(QString());
    QJsonObject arguments;
    arguments.insert(QStringLiteral("userId"), userId.trimmed());
    arguments.insert(QStringLiteral("reason"), message.trimmed());
    m_directChatUser = userId.trimmed();
    m_directChatMessage = message.trimmed();
    m_directChatId = send(QStringLiteral("room.directChat"), arguments);
    emit startingDirectChatChanged();
}

void MatrixBridge::acceptVerification()
{
    send(QStringLiteral("verification.accept"));
}

void MatrixBridge::confirmVerification()
{
    send(QStringLiteral("verification.confirm"));
}

void MatrixBridge::cancelVerification()
{
    send(QStringLiteral("verification.cancel"));
}

void MatrixBridge::reportVerificationMismatch()
{
    send(QStringLiteral("verification.mismatch"));
}

void MatrixBridge::clearVerification()
{
    m_verificationState = QStringLiteral("none");
    m_verificationUser.clear();
    m_verificationIsSelf = false;
    m_verificationWeStarted = false;
    m_verificationEmoji.clear();
    emit verificationChanged();
}

void MatrixBridge::refreshEncryptionStatus()
{
    send(QStringLiteral("encryption.status"));
}

void MatrixBridge::refreshStorageStatus()
{
    send(QStringLiteral("storage.status"));
}

void MatrixBridge::recoverKeys(const QString &key)
{
    if (key.trimmed().isEmpty()) {
        setLastError(tr("Enter your recovery key first."));
        return;
    }
    setLastError(QString());

    // Like the login password: the recovery key unlocks the whole backup, so the
    // payload must not stay on the heap.
    const QString trimmed = key.trimmed();
    sendSecret(QStringLiteral("encryption.recover"), QJsonObject(), "key", trimmed);
    SecretPayload::wipe(trimmed);
    SecretPayload::wipe(key);
}

void MatrixBridge::enableKeyBackup()
{
    setLastError(QString());
    send(QStringLiteral("encryption.enableBackup"));
}

void MatrixBridge::fetchRoomKeys(const QString &roomId)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    send(QStringLiteral("encryption.fetchKeys"), arguments);
}

void MatrixBridge::replyToMessage(const QString &eventId, const QString &body,
                                  const QStringList &mentions, const QString &threadRoot,
                                  bool emote)
{
    if (eventId.isEmpty() || body.trimmed().isEmpty()) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("eventId"), eventId);
    arguments.insert(QStringLiteral("body"), body);
    arguments.insert(QStringLiteral("mentions"), mentionArray(mentions));
    if (!threadRoot.isEmpty()) {
        arguments.insert(QStringLiteral("threadRoot"), threadRoot);
    }
    arguments.insert(QStringLiteral("emote"), emote);
    send(QStringLiteral("timeline.reply"), arguments);
}

void MatrixBridge::editMessage(const QString &eventId, const QString &body,
                               const QStringList &mentions, const QString &threadRoot)
{
    if (eventId.isEmpty() || body.trimmed().isEmpty()) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("eventId"), eventId);
    arguments.insert(QStringLiteral("body"), body);
    arguments.insert(QStringLiteral("mentions"), mentionArray(mentions));
    if (!threadRoot.isEmpty()) {
        arguments.insert(QStringLiteral("threadRoot"), threadRoot);
    }
    send(QStringLiteral("timeline.edit"), arguments);
}

void MatrixBridge::toggleReaction(const QString &eventId, const QString &key,
                                  const QString &threadRoot)
{
    if (eventId.isEmpty() || key.isEmpty()) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("eventId"), eventId);
    arguments.insert(QStringLiteral("key"), key);
    if (!threadRoot.isEmpty()) {
        arguments.insert(QStringLiteral("threadRoot"), threadRoot);
    }
    send(QStringLiteral("timeline.react"), arguments);
}

/// Row and banner: one action, the queue module.
void MatrixBridge::retryMessage(const QString &txnId)
{
    m_sendQueue->retry(txnId);
}

void MatrixBridge::deleteMessage(const QString &eventId, const QString &txnId,
                                 const QString &threadRoot)
{
    if (eventId.isEmpty() && txnId.isEmpty()) {
        return;
    }
    // Never sent: out of the queue.
    if (eventId.isEmpty()) {
        m_sendQueue->discard(txnId);
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("eventId"), eventId);
    arguments.insert(QStringLiteral("txnId"), txnId);
    if (!threadRoot.isEmpty()) {
        arguments.insert(QStringLiteral("threadRoot"), threadRoot);
    }
    send(QStringLiteral("timeline.redact"), arguments);
}

/// Measurements from the header, `QImageReader::size()`, no decode. Without
/// them the SDK writes an empty `info` and every picture goes out undescribed.
static void insertDimensions(QJsonObject &arguments, const QString &localPath,
                             const QString &mimeType)
{
    if (!mimeType.startsWith(QLatin1String("image/"))) {
        return;
    }

    QImageReader reader(localPath);
    QSize size = reader.size();
    if (!size.isValid() || size.isEmpty()) {
        return;
    }
    // An original keeps its EXIF rotation: declare the size it is drawn at.
    if (reader.transformation() & QImageIOHandler::TransformationRotate90) {
        size.transpose();
    }

    arguments.insert(QStringLiteral("width"), double(size.width()));
    arguments.insert(QStringLiteral("height"), double(size.height()));
}

/// A frame out of a video, plus what the event has to declare about the film.
/// A homeserver makes no preview of a video, so it travels with one or the
/// receiver - and the sender - see a paper clip.
static void applyVideoStill(QJsonObject &arguments, const VideoStill &still)
{
    if (still.path.isEmpty()) {
        return;
    }
    QJsonObject thumbnail;
    thumbnail.insert(QStringLiteral("path"), still.path);
    thumbnail.insert(QStringLiteral("width"), double(still.width));
    thumbnail.insert(QStringLiteral("height"), double(still.height));
    arguments.insert(QStringLiteral("thumbnail"), thumbnail);
}

/// Decodes the frame on a thread of its own and sends the command once it is
/// there. A video without a frame goes out as it did before - the send is never
/// held back by a preview it could not get.
void MatrixBridge::startVideoSend(const QJsonObject &arguments, const QString &path,
                                  const QString &command)
{
    /// A healthy frame takes under a second; this bounds a file the decoder
    /// cannot finish. Measured on the device: one video never came back at all.
    const int Deadline = 10000;

    const QString target = videoStillPath(path);
    if (target.isEmpty()) {
        send(command, arguments);
        return;
    }
    pruneVideoStills();

    QProcess *helper = new QProcess(this);
    helper->setProcessEnvironment(helperEnvironment());
    helper->setStandardOutputFile(QProcess::nullDevice());
    helper->setStandardErrorFile(QProcess::nullDevice());
    // From here until the command goes out, an upload is in flight and the copy
    // it will read lives in a directory the media wipe empties.
    ++m_videoStillsRunning;

    connect(helper, static_cast<void (QProcess::*)(int, QProcess::ExitStatus)>(&QProcess::finished),
            this, [this, helper, arguments, command, target](int code, QProcess::ExitStatus status) {
        if (m_videoStillsRunning > 0) {
            --m_videoStillsRunning;
        }
        QJsonObject full = arguments;
        VideoStill still;
        if (code == 0 && status == QProcess::NormalExit) {
            still = readVideoStill(target);
        }
        if (still.path.isEmpty()) {
            qWarning("xmatic: no frame could be taken from the video, "
                     "sending it without a preview");
        }
        applyVideoStill(full, still);
        send(command, full);
        helper->deleteLater();
    });

    // Missing on an image that does not carry the thumbnailer, and then the
    // video goes out as it always did. The sandbox is the usual silent one.
    connect(helper, &QProcess::errorOccurred, this,
            [this, helper, arguments, command](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart) {
            return;
        }
        qWarning("xmatic: the video thumbnailer is not available, "
                 "sending the video without a preview");
        // No `finished` for a process that never started.
        if (m_videoStillsRunning > 0) {
            --m_videoStillsRunning;
        }
        send(command, arguments);
        helper->deleteLater();
    });

    // The whole reason this is a process: a decoder that will not finish can be
    // taken away, and the message goes without its preview.
    QTimer::singleShot(Deadline, helper, [helper]() {
        if (helper->state() != QProcess::NotRunning) {
            qWarning("xmatic: the video's frame took too long, dropping the helper");
            helper->kill();
        }
    });

    helper->start(videoStillProgram(), videoStillArguments(path, target));
}

bool MatrixBridge::sendTextAsFile(const QString &text, const QString &replyTo)
{
    if (!QDir().mkpath(m_textDirectory)) {
        return false;
    }
    // The name is what the other side sees; the time keeps two of them apart.
    const QString stem = m_textDirectory + QStringLiteral("/message-")
            + QDateTime::currentDateTime().toString(QStringLiteral("yyyyMMdd-HHmmss"));
    QString path = stem + QStringLiteral(".txt");
    for (int n = 2; QFile::exists(path); ++n) {
        path = stem + QStringLiteral("-%1.txt").arg(n);
    }
    QFile file(path);
    const QByteArray bytes = text.toUtf8();
    if (!file.open(QIODevice::WriteOnly) || file.write(bytes) != bytes.size()) {
        file.close();
        QFile::remove(path);
        return false;
    }
    file.close();
    sendMedia(path, QStringLiteral("text/plain"), QString(), replyTo);
    return true;
}

/// Said where a picture was not sent because its metadata could not be taken out.
QString MatrixBridge::metadataRefusal() const
{
    return tr("This picture could not be made smaller, and it carries metadata such as "
              "where it was taken, so it was not sent. Send it at original resolution "
              "to send it as it is.");
}

void MatrixBridge::sendMedia(const QString &path, const QString &mimeType,
                             const QString &caption, const QString &replyTo,
                             qint64 voiceDuration, bool original,
                             const QStringList &mentions, const QString &threadRoot)
{
    // The type, never the name: a file name carries whatever the user called
    // it, and the log is not the place for that.
    qInfo("xmatic: sending an attachment of type %s%s", qPrintable(mimeType),
          threadRoot.isEmpty() ? "" : " into a thread");

    QJsonObject arguments;
    // The picker hands out URLs; the core wants a plain path.
    QString local = path;
    if (local.startsWith(QLatin1String("file://"))) {
        local = QUrl(local).toLocalFile();
    }
    // A copy in the cache, or the file itself. Measured afterwards, never
    // before: the re-encode is what decides the dimensions that go out.
    const OutgoingImage outgoing = prepareOutgoingImage(local, mimeType, original);
    if (outgoing.refused) {
        setLastError(metadataRefusal());
        return;
    }
    arguments.insert(QStringLiteral("path"), outgoing.path);
    arguments.insert(QStringLiteral("mimeType"),
                     outgoing.mimeType.isEmpty() ? QStringLiteral("application/octet-stream")
                                                 : outgoing.mimeType);
    arguments.insert(QStringLiteral("caption"), caption);
    if (!caption.isEmpty() && !mentions.isEmpty()) {
        arguments.insert(QStringLiteral("mentions"), QJsonArray::fromStringList(mentions));
    }
    arguments.insert(QStringLiteral("replyTo"), replyTo);
    // The room as it is now, not as it will be when the command goes: a video's
    // still is decoded first, and the core refuses a room that moved on.
    arguments.insert(QStringLiteral("roomId"), m_openRoomId);
    if (!threadRoot.isEmpty()) {
        arguments.insert(QStringLiteral("threadRoot"), threadRoot);
    }
    insertDimensions(arguments, outgoing.path, outgoing.mimeType);
    // A video's frame is decoded off this thread and the command goes when it is
    // there: on the UI thread a file the decoders stumble over parks the whole
    // interface. Measured on the device - main thread in a futex, no way back.
    if (outgoing.mimeType.startsWith(QLatin1String("video/"))) {
        startVideoSend(arguments, outgoing.path, QStringLiteral("timeline.sendMedia"));
        return;
    }
    if (voiceDuration > 0) {
        arguments.insert(QStringLiteral("voice"), true);
        arguments.insert(QStringLiteral("duration"), double(voiceDuration));
    }
    const quint64 id = send(QStringLiteral("timeline.sendMedia"), arguments);
    // A recording or a text file of one's own is not a document the user keeps:
    // it goes as soon as it is out.
    if ((!m_voiceDirectory.isEmpty() && local.startsWith(m_voiceDirectory))
            || (!m_textDirectory.isEmpty() && local.startsWith(m_textDirectory))
            || m_cameraShots->owns(local)) {
        m_throwawaySends.insert(id, local);
    }
}

void MatrixBridge::forwardToRoom(const QString &roomId,
                                 const QString &body,
                                 const QString &path,
                                 const QString &mimeType,
                                 bool original)
{
    if (roomId.isEmpty()) {
        return;
    }

    QString local = path;
    if (local.startsWith(QLatin1String("file://"))) {
        local = QUrl(local).toLocalFile();
    }

    // A forwarded picture has been through someone's encoder already; one from
    // another application has not, and goes the same way the paper clip does.
    const OutgoingImage outgoing = prepareOutgoingImage(local, mimeType, original);
    if (outgoing.refused) {
        setLastError(metadataRefusal());
        return;
    }

    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("body"), body);
    arguments.insert(QStringLiteral("path"), outgoing.path);
    arguments.insert(QStringLiteral("mimeType"), outgoing.mimeType);
    insertDimensions(arguments, outgoing.path, outgoing.mimeType);
    if (outgoing.mimeType.startsWith(QLatin1String("video/"))) {
        startVideoSend(arguments, outgoing.path, QStringLiteral("room.forward"));
        return;
    }
    send(QStringLiteral("room.forward"), arguments);
}

QString MatrixBridge::mimeTypeForPath(const QString &path) const
{
    QString local = path;
    if (local.startsWith(QLatin1String("file://"))) {
        local = QUrl(local).toLocalFile();
    }

    // Content first, name second: the share dialog hands over whatever the
    // other application had, and a temporary copy may well carry no suffix.
    const QMimeType type = QMimeDatabase().mimeTypeForFile(local);
    return type.isValid() ? type.name() : QStringLiteral("application/octet-stream");
}

QVariantMap MatrixBridge::imageFactsForPath(const QString &path) const
{
    const ImageFacts facts = imageFacts(path);

    QVariantMap map;
    map.insert(QStringLiteral("format"), facts.format);
    map.insert(QStringLiteral("width"), facts.width);
    map.insert(QStringLiteral("height"), facts.height);
    map.insert(QStringLiteral("frames"), facts.frames);
    map.insert(QStringLiteral("mayAnimate"), mayAnimate(facts));
    return map;
}

QStringList MatrixBridge::animatableImageFormats() const
{
    return animatableFormats();
}

QString MatrixBridge::saveToPictures(const QString &path, const QString &suggestedName)
{
    return saveInto(QStandardPaths::PicturesLocation, path, suggestedName);
}

QString MatrixBridge::saveToDownloads(const QString &path, const QString &suggestedName)
{
    return saveInto(QStandardPaths::DownloadLocation, path, suggestedName);
}

QString MatrixBridge::saveInto(QStandardPaths::StandardLocation location,
                               const QString &path,
                               const QString &suggestedName)
{
    QString local = path;
    if (local.startsWith(QLatin1String("file://"))) {
        local = QUrl(local).toLocalFile();
    }

    const QString pictures = QStandardPaths::writableLocation(location);
    if (pictures.isEmpty() || !QFile::exists(local)) {
        setLastError(tr("The file could not be saved."));
        return QString();
    }
    QDir().mkpath(pictures);

    // The cache file name is a hash, so a readable name is derived from the
    // message and made unique rather than overwriting silently.
    QString base = QFileInfo(suggestedName).fileName();
    if (base.isEmpty()) {
        base = QStringLiteral("xmatic-attachment");
    }
    if (!base.contains(QLatin1Char('.'))) {
        const QString suffix = QFileInfo(local).suffix();
        if (!suffix.isEmpty()) {
            base += QLatin1Char('.') + suffix;
        }
    }

    const QFileInfo info(base);
    QString candidate = pictures + QLatin1Char('/') + base;
    for (int n = 1; QFile::exists(candidate); ++n) {
        candidate = QStringLiteral("%1/%2-%3.%4")
                        .arg(pictures, info.completeBaseName())
                        .arg(n)
                        .arg(info.suffix());
    }

    if (!QFile::copy(local, candidate)) {
        setLastError(tr("The file could not be saved."));
        return QString();
    }
    return candidate;
}

void MatrixBridge::requestMedia(const QString &key, const QVariant &source, bool thumbnail,
                                qint64 declaredSize, qint64 limitBytes)
{
    if (key.isEmpty()) {
        return;
    }
    if (!source.isValid()) {
        failMediaLater(key, true);
        return;
    }

    const QString known = m_media.value(key);
    if (!known.isEmpty()) {
        // Remembered is not still there: the cache sweep drops oldest first, and
        // handing out the path anyway left an empty frame with no second attempt.
        if (QFile::exists(known)) {
            emit mediaReady(key, known);
            return;
        }
        m_media.remove(key);
    }

    // One request per key at a time; the timeline asks again on every rebind.
    if (m_mediaRequests.values().contains(key)) {
        return;
    }

    // QML hands nested objects over as QJSValue, which QJsonValue::fromVariant
    // silently turns into null. Unwrap it first.
    QVariant plain = source;
    if (plain.canConvert<QJSValue>()) {
        plain = plain.value<QJSValue>().toVariant();
    }

    const QJsonValue encoded = QJsonValue::fromVariant(plain);
    if (!encoded.isObject()) {
        qWarning("xmatic: media request has no usable source (variant type %s)", source.typeName());
        failMediaLater(key, true);
        return;
    }

    QJsonObject arguments;
    arguments.insert(QStringLiteral("source"), encoded);
    arguments.insert(QStringLiteral("thumbnail"), thumbnail);
    if (declaredSize > 0) {
        arguments.insert(QStringLiteral("size"), double(declaredSize));
    }
    // What this one fetch may weigh, where the caller knows better than the
    // general ceiling - a profile picture is not an attachment.
    if (limitBytes > 0) {
        arguments.insert(QStringLiteral("limit"), double(limitBytes));
    }

    // The id `send` really used: with no core it answers 0 without advancing the
    // counter, and the entry left behind under the guessed id blocked this key
    // for the rest of the session.
    const quint64 id = send(QStringLiteral("media.fetch"), arguments);
    if (id != 0) {
        m_mediaRequests.insert(id, key);
    } else {
        failMediaLater(key, false);
    }
}

bool MatrixBridge::endsInCore(const QString &command)
{
    // Bounded there and always answered, some past the two minutes given up on here.
    return command == QLatin1String("media.fetch")
            || command == QLatin1String("identity.reset")
            || command == QLatin1String("room.invite")
            || command == QLatin1String("roomAdmin.answerKnock")
            || command == QLatin1String("invitation.send");
}

void MatrixBridge::failMediaLater(const QString &key, bool permanent)
{
    QMetaObject::invokeMethod(this, "mediaFailed", Qt::QueuedConnection,
                              Q_ARG(QString, key), Q_ARG(bool, permanent));
}

QString MatrixBridge::mediaPath(const QString &key) const
{
    // Remembered is not still there: the cache sweep drops the oldest.
    const QString path = m_media.value(key);
    return !path.isEmpty() && QFile::exists(path) ? path : QString();
}

QString MatrixBridge::imageSource(const QString &key) const
{
    const QString path = m_media.value(key);
    if (path.isEmpty() || m_oversized.contains(key)) {
        return QString();
    }
    return QStringLiteral("file://") + path;
}

QString MatrixBridge::localImageSource(const QString &path) const
{
    if (path.isEmpty() || imageBeyondDecodeBudget(path)) {
        return QString();
    }
    return QUrl::fromLocalFile(path).toString();
}

void MatrixBridge::requestAvatar(const QString &url)
{
    fetchMxcThumbnail(url, MaximumAvatarBytes);
}

void MatrixBridge::requestReactionPicture(const QString &url)
{
    // The switch is read here, not in the view: the view only decides what is drawn.
    if (!m_settings || !m_settings->reactionPictures()) {
        return;
    }
    // Same shape the core requires; nothing else is handed to a fetch.
    static const QRegularExpression plainMxc(
        QStringLiteral("^mxc://[A-Za-z0-9.:\\[\\]-]{1,230}/[A-Za-z0-9_-]{1,200}$"));
    if (url.size() > 255 || !plainMxc.match(url).hasMatch()) {
        return;
    }
    fetchMxcThumbnail(url, MaximumReactionPictureBytes);
}

void MatrixBridge::fetchMxcThumbnail(const QString &url, qint64 limit)
{
    if (url.isEmpty()) {
        return;
    }

    const QString known = m_media.value(url);
    if (!known.isEmpty()) {
        // Same check as the attachment path: the sweep may have taken the file, and
        // a picture that is gone must be asked for again.
        if (QFile::exists(known)) {
            emit mediaReady(url, known);
            return;
        }
        m_media.remove(url);
    }

    if (m_mediaRequests.values().contains(url)) {
        return;
    }

    // The SDK's media source is a struct: `{"url": …}` unencrypted. Avatars and
    // picture reactions are never encrypted.
    QJsonObject source;
    source.insert(QStringLiteral("url"), url);

    QJsonObject arguments;
    arguments.insert(QStringLiteral("source"), source);
    arguments.insert(QStringLiteral("thumbnail"), true);
    // No size is declared for an avatar or a reaction, so `limit` is what the fetch
    // may cost, and the bytes that arrive are weighed against it.
    arguments.insert(QStringLiteral("limit"), double(limit));

    // The id `send` really used, for the reason given in `requestMedia`.
    const quint64 id = send(QStringLiteral("media.fetch"), arguments);
    if (id != 0) {
        m_mediaRequests.insert(id, url);
    }
}

void MatrixBridge::handleMessage(const QString &json)
{
    const QJsonDocument document = QJsonDocument::fromJson(json.toUtf8());
    if (!document.isObject()) {
        return;
    }
    const QJsonObject message = document.object();
    const QString type = message.value(QStringLiteral("type")).toString();

    if (type == QLatin1String("reply")) {
        handleReply(message);
    } else if (type == QLatin1String("event")) {
        handleEvent(message);
    }
}

/// A command's answer: the bookkeeping every reply needs, then the one
/// handler that knows this command. Each group answers whether it took it.
void MatrixBridge::handleReply(const QJsonObject &message)
{
    const quint64 id = static_cast<quint64>(message.value(QStringLiteral("id")).toDouble());
    const PendingCommand entry = m_pending.take(id);
    QString command = entry.command;
    // A repair walks two SQLite files and can take longer than the stall watchdog
    // waits - which drops the entry, and with it the name every branch below
    // matches on. The id still says what this answer belongs to.
    if (command.isEmpty() && id != 0 && id == m_repairId) {
        command = QStringLiteral("storage.repair");
    }
    emit busyChanged();
    updateStallWatch();

    // A media wipe that had to wait for a send. The entry is already out of
    // `m_pending`, so the command answering here does not count itself; the
    // handlers below return early, so this cannot sit at the end.
    if (m_wipeDeferred && !sendInFlight()) {
        wipeOutgoingCopies();
    }

    // The other half of the stall report: how long it took in the end. Slow and
    // broken look the same without it.
    if (entry.reported) {
        qWarning("xmatic: %s answered after %d s",
                 qPrintable(command),
                 static_cast<int>((m_uptime.elapsed() - entry.sentAt) / 1000));
    }

    // Released before anything else looks at the reply, so a handler that
    // reacts to the result already sees the timeline as idle - and remembered,
    // because the handler still has to tell whose answer this is.
    m_paginateAnswered = (id != 0 && id == m_paginateId);
    if (m_paginateAnswered) {
        m_paginateId = 0;
        emit paginatingChanged();
    }
    if (id != 0 && id == m_directChatId) {
        m_directChatId = 0;
        emit startingDirectChatChanged();
    }

    if (!message.value(QStringLiteral("ok")).toBool()) {
        const QString error = message.value(QStringLiteral("error")).toString();
        qWarning("xmatic: %s failed: %s", qPrintable(command), qPrintable(error));
        m_resyncs.remove(id);
        if (m_resolveRequests.contains(id)) {
            const QPair<QString, bool> asked = m_resolveRequests.take(id);
            emit roomResolveFailed(asked.first, error, asked.second);
        }
        // Replaced by a later open or stopped by a close: nobody waits for it.
        if ((command == QLatin1String("timeline.open") || command == QLatin1String("thread.open"))
                && error.startsWith(QLatin1String("superseded"))) {
            // The thread this open was meant for is not open: the page may open it anew.
            QString lostThread;
            if (id != 0 && id == m_openTimelineId) {
                m_openTimelineId = 0;
                setTimelineReady(true);
                lostThread = m_threadAfterRoom.value(QStringLiteral("rootEventId")).toString();
            }
            if (m_threadRequests.contains(id)) {
                const ThreadRequest asked = m_threadRequests.value(id);
                if (asked.generation == m_threadGeneration && asked.root == m_openThreadRoot) {
                    lostThread = asked.root;
                }
            }
            forgetRequest(id);
            if (!lostThread.isEmpty()) {
                forgetOpenThread();
                emit threadFailed(lostThread, error, QString());
            }
            return;
        }
        if (command == QLatin1String("login.start")
            || command == QLatin1String("login.deviceCode")
            || command == QLatin1String("login.qr")
            || command == QLatin1String("login.password")) {
            setLoginRunning(false);
            emit loginFailed(error);
        }
        if (command.startsWith(QLatin1String("qr."))) {
            m_qrLink->reportFailure(command, error);
        }
        if (command == QLatin1String("room.directChat") && !m_directChatMessage.isEmpty()) {
            if (error != QLatin1String("signed out")) {
                emit directChatFailed(m_directChatUser, m_directChatMessage,
                                      Invitations::describe(error));
            }
            return;
        }
        if (command == QLatin1String("room.invite") && error != QLatin1String("not signed in")
                && error != QLatin1String("signed out")) {
            noteError(command, error);
            setLastError(Invitations::describe(error));
            return;
        }
        // Shown as "could not ask" on the page; the core logged why.
        if (m_invitations->deliverError(id, command, error)) {
            return;
        }
        if (m_joins->deliverError(id, command, error)) {
            // The notice says it in a sentence; the server's own words go here.
            if (error != QLatin1String("signed out")) {
                const QString detail = error.section(QLatin1Char(' '), 1);
                noteError(command, detail.isEmpty() ? error : detail);
            }
            return;
        }
        if (m_roomKeys->deliverError(command, error) || m_devices->deliverError(command, error)
                || m_drafts->deliverError(command, error)
                || m_roomAdmin->deliverError(command, error)
                || m_reports->deliverError(command, error)
                || m_inviteBlock->deliverError(command, error)
                || m_blockedServers->deliverError(command, error)
                || m_identityReset->deliverError(command, error)) {
            return;
        }
        if (command == QLatin1String("member.profile")) {
            emit memberProfileFailed(error);
        }
        if (m_recipientRequests.contains(id)) {
            emit recipientsCheckFailed(m_recipientRequests.take(id));
        }
        if (command.startsWith(QLatin1String("poll."))) {
            m_polls->reportFailure(command);
        }
        if (command.startsWith(QLatin1String("rtc."))) {
            m_calls->onNativeFailed(command);
        }
        if (command == QLatin1String("queue.retry") || command == QLatin1String("queue.discard")) {
            m_sendQueue->reportFailure(error);
        }
        if (command == QLatin1String("queue.stuck")) {
            m_sendQueue->reportUnanswered();
        }
        const bool locationQuiet = command.startsWith(QLatin1String("location."))
                && m_locations->reportFailure(id, command);
        if (id == m_indexRequest && m_indexRequest != 0) {
            m_indexRequest = 0;
            emit indexingChanged();
            // Not fatal: the search still works on whatever the index has.
            qWarning("xmatic: folding stored messages into the search index failed");
        }
        if (id == m_searchRequest && m_searchRequest != 0) {
            m_searchRequest = 0;
            emit searchingChanged();
            emit searchFailed(error);
        }
        if (m_threadRequests.contains(id)) {
            const ThreadRequest asked = m_threadRequests.take(id);
            const bool current = asked.generation == m_threadGeneration
                    && asked.root == m_openThreadRoot;
            // A failed open, or a core that lost the thread it had confirmed: closed here too.
            const bool lost = m_threadInstalled
                    && (error == QLatin1String("no thread is open")
                        || error == QLatin1String("the thread is no longer open"));
            if (current && (command == QLatin1String("thread.open") || lost)) {
                forgetOpenThread();
            }
            // An older open's failure is not this one's; a refused post's text still comes back.
            if (current || !asked.unsent.isEmpty()) {
                emit threadFailed(asked.root, current ? error : QString(), asked.unsent);
            }
        }
        // A failed open answers nothing, and the id filter below drops every
        // *older* answer - so without this the room keeps a spinner for good.
        // The id goes first, because a newer open may already be in flight.
        if (id != 0 && id == m_openTimelineId) {
            m_openTimelineId = 0;
            setTimelineReady(true);
            // The thread that waited for this room has no room to open in.
            if (!m_threadAfterRoom.isEmpty()) {
                const QString root = m_threadAfterRoom.value(QStringLiteral("rootEventId")).toString();
                forgetOpenThread();
                emit threadFailed(root, error, QString());
            }
        }
        // A failed media fetch has to say so, or the row keeps a spinner over a
        // download that will never arrive - refused oversized ones included.
        const bool wasMedia = m_mediaRequests.contains(id);
        const QString mediaKey = m_mediaRequests.value(id);
        // First: a page that asks again at once must not meet its own old request.
        forgetRequest(id);
        if (wasMedia) {
            emit mediaFailed(mediaKey, error.startsWith(QLatin1String("permanent ")));
        }
        // A push without its message is no failure to show.
        if (m_push->reportFailure(id, command, error)) {
            return;
        }
        if (entry.command == QLatin1String("private.set")) {
            // The local copy was updated before the round trip; a refused
            // write must not leave the caller looking allowed.
            send(QStringLiteral("private.get"));
        }
        // The recording stays: the send failed and it is the only copy. "command not
        // understood" means a stale core against a newer bridge - journal, not banner.
        if (error.startsWith(QLatin1String("command not understood"))) {
            qWarning("xmatic: %s rejected by the core: %s",
                     qPrintable(command), qPrintable(error.left(120)));
            return;
        }

        // Everything that failed goes in the log, whether or not it is worth
        // interrupting somebody with.
        noteError(command, error);
        // Between closing one room and opening the next there is a moment with no
        // timeline, and a request already in flight comes back into it. The user
        // switched rooms; there is nothing to act on. The log keeps it.
        if (error.startsWith(QLatin1String("no timeline is open"))
            || error.startsWith(QLatin1String("no thread is open"))) {
            qWarning("xmatic: %s came back to a view that had closed",
                     qPrintable(command));
            return;
        }
        // A picker asking who can be mentioned is nobody's errand: it fails
        // while the list is closed anyway, and a banner over it says nothing.
        if (command == QLatin1String("mention.candidates")) {
            return;
        }
        // Asked on sign-in, not by the user; the call page is where it matters.
        // A goodbye after the session ended has no one left to tell.
        if (command == QLatin1String("call.turnServers")) {
            m_calls->relayUnavailable();
            return;
        }
        if ((command == QLatin1String("call.hangup") || command == QLatin1String("call.reject"))
            && error == QLatin1String("not signed in")) {
            return;
        }
        // Cut off by a sign-out or an expiry, which says so itself.
        if (error == QLatin1String("signed out")) {
            return;
        }
        if (locationQuiet) {
            return;
        }
        // Shown on the page, not in the banner.
        if (m_roomSettings->reportFailure(id, error)
            || m_leftRooms->reportFailure(id, error)
            || m_bans->reportFailure(id, error)
            || m_pushRules->reportFailure(id, error)) {
            return;
        }
        const bool tokenRotated = error.contains(QLatin1String("M_UNKNOWN_TOKEN"));
        if (tokenRotated || wasMedia) {
            qWarning("xmatic: %s failed: %s", qPrintable(command),
                     qPrintable(error.left(160)));
            return;
        }
        setLastError(error);
        return;
    }

    const QJsonObject data = message.value(QStringLiteral("data")).toObject();

    // Nothing was sent: core/src/invitation.rs, `doubt`. `/invite` asks on its own page.
    const QJsonObject doubt = data.value(QStringLiteral("doubt")).toObject();
    if (!doubt.isEmpty() && !Invitations::handles(command)) {
        emit addressDoubted(data.value(QStringLiteral("roomId")).toString(),
                            doubt.value(QStringLiteral("typed")).toString(),
                            doubt.value(QStringLiteral("suggestions")).toArray().toVariantList(),
                            command == QLatin1String("room.directChat") ? m_directChatMessage
                                                                        : QString());
        return;
    }

    if (replyLogin(command, data)) {
        return;
    }
    if (replyAccount(command, data)) {
        return;
    }
    if (replyRoom(id, command, data)) {
        return;
    }
    if (replyMember(id, command, data)) {
        return;
    }
    if (replySearch(id, command, data)) {
        return;
    }
    if (replyTimeline(id, command, data)) {
        return;
    }
    if (command == QLatin1String("queue.stuck")) {
        m_sendQueue->reportStuck(data);
        return;
    }
    if (command == QLatin1String("queue.retry") || command == QLatin1String("queue.discard")) {
        m_sendQueue->reportDone(data);
        return;
    }
    if (m_push->deliver(id, command, data)) {
        return;
    }
    if (replyEncryption(command, data)) {
        return;
    }
    if (replyCall(command, data)) {
        return;
    }

    if (data.contains(QStringLiteral("state"))) {
        applySession(data);
    }
}

/// Replies about the login flow.
bool MatrixBridge::replyLogin(const QString &command, const QJsonObject &data)
{

    if (command == QLatin1String("login.registrationUrl")) {
        const QString url = data.value(QStringLiteral("url")).toString();
        if (!url.isEmpty()) {
            emit registrationUrlReady(url);
        }
        return true;
    }

    if (command == QLatin1String("login.start")) {
        // A server without OAuth that offers the password flow answers with a flag
        // instead of a URL. Not busy while the user types.
        if (data.value(QStringLiteral("passwordLogin")).toBool()) {
            setLoginRunning(false);
            emit passwordLoginNeeded();
            return true;
        }
        const QString url = data.value(QStringLiteral("url")).toString();
        if (url.isEmpty()) {
            setLoginRunning(false);
            emit loginFailed(tr("The homeserver did not return a login page."));
        } else {
            emit loginUrlReady(url);
        }
        return true;
    }

    if (command == QLatin1String("login.password")) {
        // The session.changed event that follows this reply carries the
        // whole outcome; nothing to do here.
        return true;
    }

    if (m_roomKeys->deliver(command, data) || m_devices->deliver(command, data)
            || m_drafts->deliver(command, data) || m_roomAdmin->deliver(command, data)
            || m_reports->deliver(command, data) || m_inviteBlock->deliver(command, data)
            || m_blockedServers->deliver(command, data)
            || m_identityReset->deliver(command, data)) {
        return true;
    }

    if (m_crossSigning->deliver(command, data)) {
        refreshEncryptionStatus();
        return true;
    }

    if (command == QLatin1String("login.deviceCode")) {
        // Prefer the short URL: the user has to type it on another
        // device, and the complete variant embeds the code anyway.
        const QString url = data.value(QStringLiteral("verificationUri")).toString();
        const QString code = data.value(QStringLiteral("userCode")).toString();
        if (url.isEmpty() || code.isEmpty()) {
            setLoginRunning(false);
            emit loginFailed(tr("The homeserver did not return a sign-in code."));
        } else {
            emit deviceCodeReady(url, code);
        }
        return true;
    }
    return false;
}

/// Replies about the account and its storage.
bool MatrixBridge::replyAccount(const QString &command, const QJsonObject &data)
{

    if (command == QLatin1String("account.get")) {
        const QString name = data.value(QStringLiteral("displayName")).toString();
        const QString avatar = data.value(QStringLiteral("avatarUrl")).toString();
        if (name != m_profileName || avatar != m_profileAvatar) {
            m_profileName = name;
            m_profileAvatar = avatar;
            emit profileChanged();
        }
        return true;
    }

    if (command == QLatin1String("account.ignoredUsers")) {
        QStringList users;
        const QJsonArray list = data.value(QStringLiteral("users")).toArray();
        for (const QJsonValue &value : list) {
            users.append(value.toString());
        }
        emit ignoredUsersReady(users);
        return true;
    }

    if (command == QLatin1String("storage.repair")) {
        const int dropped = data.value(QStringLiteral("dropped")).toInt();
        qWarning("xmatic: repair set aside %d of %d stored rows (%d room(s), %d room key(s), "
                 "%d of them without a backup)",
                 dropped,
                 data.value(QStringLiteral("checked")).toInt(),
                 data.value(QStringLiteral("rooms")).toInt(),
                 data.value(QStringLiteral("roomKeys")).toInt(),
                 data.value(QStringLiteral("roomKeysUnsaved")).toInt());
        m_repairId = 0;
        // Only a repair that removed something fixed something. Zero leaves the
        // line standing, because the sync is still stopped.
        if (dropped > 0) {
            m_repairTried = false;
            if (m_storageDamaged) {
                m_storageDamaged = false;
                emit storageDamagedChanged();
            }
        }
        return true;
    }

    if (command == QLatin1String("storage.status")) {
        m_storageStatus = data.toVariantMap();
        // Says what is on disk, names no path and no key.
        qInfo("xmatic: local storage: store=%s session=%s key=%s",
              m_storageStatus.value(QStringLiteral("storeEncrypted")).toBool()
                  ? "encrypted" : "plain",
              !m_storageStatus.value(QStringLiteral("sessionPresent")).toBool()
                  ? "none"
                  : (m_storageStatus.value(QStringLiteral("sessionEncrypted")).toBool()
                         ? "encrypted" : "plain"),
              m_storageStatus.value(QStringLiteral("keyAvailable")).toBool()
                  ? "available" : "missing");
        emit storageChanged();
        return true;
    }
    return false;
}

/// Replies about rooms and spaces.
bool MatrixBridge::replyRoom(quint64 id, const QString &command, const QJsonObject &data)
{
    if (command == QLatin1String("room.invite")) {
        m_invitations->noteOutcome(data);
    }
    if (m_joins->deliver(id, command, data) || m_invitations->deliver(id, command, data)) {
        return true;
    }
    if (m_roomSettings->deliver(id, data) || m_leftRooms->deliver(id, data)
            || m_pushRules->deliver(id, data)) {
        return true;
    }

    if (command == QLatin1String("space.hierarchy")) {
        const QString spaceId = m_hierarchyRequests.take(id);
        emit spaceHierarchyReady(spaceId,
                                 data.value(QStringLiteral("rooms")).toArray().toVariantList());
        return true;
    }

    if (command == QLatin1String("room.checkRecipients")) {
        m_recipientRequests.remove(id);
        emit recipientsChecked(data.value(QStringLiteral("roomId")).toString(),
                               data.value(QStringLiteral("users")).toArray().toVariantList());
        return true;
    }

    if (command == QLatin1String("room.setNotifyMode")) {
        // A push rule is not a notable change to the SDK's room list, so no diff
        // follows and the row would keep the old state. Write it into the models.
        const QString roomId = data.value(QStringLiteral("roomId")).toString();
        const QString mode = data.value(QStringLiteral("mode")).toString();
        m_rooms.setNotifyMode(roomId, mode);
        m_spaceRooms.setNotifyMode(roomId, mode);
        return true;
    }

    if (command == QLatin1String("room.resolve")) {
        const bool local = m_resolveRequests.take(id).second;
        emit roomResolved(data.value(QStringLiteral("address")).toString(),
                          data.value(QStringLiteral("roomId")).toString(),
                          data.value(QStringLiteral("joined")).toBool(), local);
        return true;
    }

    if (command == QLatin1String("room.markRead")) {
        // Same as the notify mode above: no diff need follow, and the badge would
        // stand until something else touched the room.
        const QString roomId = data.value(QStringLiteral("roomId")).toString();
        m_rooms.clearUnread(roomId);
        m_spaceRooms.clearUnread(roomId);
        return true;
    }

    if (command == QLatin1String("room.markUnread")) {
        // The flag returns with a sync at the earliest; the dot belongs on the tap.
        const QString roomId = data.value(QStringLiteral("roomId")).toString();
        const QJsonObject fields { { QStringLiteral("markedUnread"), true } };
        m_rooms.setFields(roomId, fields);
        m_spaceRooms.setFields(roomId, fields);
        return true;
    }

    if (command == QLatin1String("room.permalink")) {
        emit roomLinkReady(data.value(QStringLiteral("link")).toString());
        return true;
    }

    if (command == QLatin1String("room.directChat")) {
        emit directChatReady(data.value(QStringLiteral("roomId")).toString(),
                             data.value(QStringLiteral("note")).toString(), m_directChatMessage);
        return true;
    }

    if (command == QLatin1String("room.info")) {
        emit roomInfoReady(data.toVariantMap());
        return true;
    }

    if (command == QLatin1String("room.create")) {
        emit roomCreated(data.value(QStringLiteral("roomId")).toString(),
                         data.value(QStringLiteral("name")).toString(),
                         data.value(QStringLiteral("encrypted")).toBool());
        return true;
    }
    return false;
}

/// The answer to one page of a search.
bool MatrixBridge::replySearch(quint64 id, const QString &command, const QJsonObject &data)
{
    if (command == QLatin1String("search.index")) {
        const int count = data.value(QStringLiteral("count")).toInt();
        // The number, not the room: when a search comes back thin, how much of the
        // room is on the device is the first thing worth knowing.
        qInfo("xmatic: search index holds %d stored events", count);
        m_indexRequest = 0;
        emit indexingChanged();
        emit indexReady(count);
        return true;
    }
    if (command != QLatin1String("search.room")) {
        return false;
    }
    // Not ours any more - the user typed on, or the box was cleared. Dropping it
    // is the whole point of remembering the id.
    if (id != m_searchRequest) {
        return true;
    }
    m_searchRequest = 0;

    const QJsonArray rows = data.value(QStringLiteral("rows")).toArray();
    const bool more = data.value(QStringLiteral("more")).toBool();
    const bool first = data.value(QStringLiteral("offset")).toInt() == 0;

    QJsonObject operation;
    operation.insert(QStringLiteral("op"),
                     first ? QStringLiteral("reset") : QStringLiteral("append"));
    operation.insert(QStringLiteral("values"), rows);
    m_searchResults.applyOperations(QJsonArray{ operation });

    // The offset counts what was asked for. A row whose event could not be loaded
    // is dropped on the way, and counting survivors asks for the same page again.
    m_searchOffset += SearchPageSize;
    if (more != m_searchHasMore) {
        m_searchHasMore = more;
        emit searchHasMoreChanged();
    }
    emit searchingChanged();
    return true;
}

/// Replies about members and moderation.
bool MatrixBridge::replyMember(quint64 id, const QString &command, const QJsonObject &data)
{
    if (m_bans->deliver(id, data)) {
        return true;
    }
    if (command == QLatin1String("mention.candidates")) {
        m_mentions->deliver(data);
        return true;
    }

    if (command == QLatin1String("member.remove")) {
        m_members.removeUser(m_removeRequests.take(id));
        return true;
    }

    if (command == QLatin1String("member.profile")) {
        emit memberProfileReady(data.toVariantMap());
        return true;
    }

    // No diff follows core-made state changes, and the store learns of them on a
    // later sync - so the result is data for the page, never a hint to re-read.
    if (command == QLatin1String("member.ban")) {
        const QString userId = data.value(QStringLiteral("userId")).toString();
        // Only the model of the room this actually happened in.
        if (data.value(QStringLiteral("roomId")).toString() == m_membersRoomId) {
            m_members.removeUser(userId);
        }
        emit memberActionDone(QStringLiteral("ban"), data.toVariantMap());
        emit memberChanged(userId);
        return true;
    }

    if (command == QLatin1String("member.setPower")) {
        const QString userId = data.value(QStringLiteral("userId")).toString();
        if (data.value(QStringLiteral("roomId")).toString() == m_membersRoomId) {
            m_members.setPower(userId, data.value(QStringLiteral("power")).toInt());
        }
        emit memberActionDone(QStringLiteral("setPower"), data.toVariantMap());
        emit memberChanged(userId);
        return true;
    }

    if (command == QLatin1String("member.unban")
            || command == QLatin1String("member.setIgnored")
            || command == QLatin1String("member.withdrawVerification")) {
        const QString action = command == QLatin1String("member.unban")
                ? QStringLiteral("unban")
                : (command == QLatin1String("member.setIgnored")
                   ? QStringLiteral("setIgnored")
                   : QStringLiteral("withdrawVerification"));
        emit memberActionDone(action, data.toVariantMap());
        emit memberChanged(data.value(QStringLiteral("userId")).toString());
        return true;
    }
    return false;
}

/// Replies about the timeline and its media.
bool MatrixBridge::replyTimeline(quint64 id, const QString &command, const QJsonObject &data)
{

    if (command == QLatin1String("link.preview")) {
        m_linkPreviews->deliver(data);
        return true;
    }

    if (command == QLatin1String("thread.open") || command == QLatin1String("thread.send")
        || command == QLatin1String("thread.paginate")) {
        const ThreadRequest asked = m_threadRequests.take(id);
        if (command == QLatin1String("thread.open") && asked.root == m_openThreadRoot
            && asked.generation == m_threadGeneration) {
            m_threadInstalled = true;
        }
        if (command == QLatin1String("thread.paginate") && !asked.root.isEmpty()
            && asked.root == m_openThreadRoot && asked.generation == m_threadGeneration) {
            emit threadPaged(asked.root, data.value(QStringLiteral("reachedStart")).toBool());
        }
        return true;
    }

    if (command.startsWith(QLatin1String("location."))) {
        return m_locations->deliver(id, command, data);
    }

    if (command == QLatin1String("timeline.resync")) {
        if (m_resyncs.contains(id)) {
            const QPair<bool, quint64> asked = m_resyncs.take(id);
            if (!data.value(QStringLiteral("resync")).toBool()) {
                reopenOutOfStep(asked.first, asked.second);
            }
        }
        return true;
    }

    if (command == QLatin1String("media.fetch")) {
        const QString key = m_mediaRequests.take(id);
        const QString path = data.value(QStringLiteral("path")).toString();
        if (!key.isEmpty() && !path.isEmpty()) {
            // The one place a file arrives. Measured from the header of what
            // really came: the event's measurements are the sender's word and are
            // often absent entirely. This bounds what a *decoder* is handed - so
            // the file still arrives, and saving, forwarding and sharing it work.
            // Refusing it here took those with it, over a file lying complete on
            // the disk.
            if (imageBeyondDecodeBudget(path)) {
                qWarning("xmatic: a picture too large to decode, or an SVG, is not shown");
                m_oversized.insert(key);
            } else {
                m_oversized.remove(key);
            }
            m_media.insert(key, path);
            emit mediaReady(key, path);
        }
        return true;
    }

    if (command == QLatin1String("private.set") && m_legacyDropPending && m_settings) {
        // The encrypted copy exists now, so the plaintext one may go.
        m_legacyDropPending = false;
        m_settings->dropLegacyLists();
        m_spaceMarkers->dropLegacy();
    }

    if (command == QLatin1String("private.get") || command == QLatin1String("private.set")) {
        const QJsonObject lists = data.value(QStringLiteral("lists")).toObject();
        m_privateLists.clear();
        for (auto it = lists.constBegin(); it != lists.constEnd(); ++it) {
            QStringList values;
            for (const QJsonValue &value : it.value().toArray()) {
                values.append(value.toString());
            }
            m_privateLists.insert(it.key(), values);
        }

        // Whether the file could be read at all. Locked or damaged is not empty, and
        // the key is missing after every reboot until the system dialog has run.
        m_privateListsReadable = data.value(QStringLiteral("readable")).toBool();

        // What the plain settings file still holds moves over once and is removed
        // there - only where the encrypted file was readable, or the copy is gone.
        if (command == QLatin1String("private.get") && m_settings && m_privateListsReadable) {
            const QStringList callers = m_settings->legacyAllowedCallers();
            const QStringList trusted = m_settings->legacyTrustedRecipients();
            const QStringList colours = m_spaceMarkers->legacyEntries();
            if (!colours.isEmpty()) {
                // The encrypted copy wins where both name a space.
                QStringList merged = m_privateLists.value(QStringLiteral("spaceColours"));
                for (const QString &entry : colours) {
                    const QString key = entry.section(QLatin1Char('='), 0, 0) + QLatin1Char('=');
                    bool known = false;
                    for (const QString &kept : merged) {
                        known = known || kept.startsWith(key);
                    }
                    if (!known) {
                        merged.append(entry);
                    }
                }
                m_privateLists.insert(QStringLiteral("spaceColours"), merged);
            }
            if (!callers.isEmpty() || !trusted.isEmpty() || !colours.isEmpty()) {
                // Both lists in one write: two commands would be two read-modify-writes
                // racing, on the very migration that then deletes the original.
                for (const QString &caller : callers) {
                    QStringList merged = m_privateLists.value(QStringLiteral("callers"));
                    if (!merged.contains(caller)) {
                        merged.append(caller);
                        m_privateLists.insert(QStringLiteral("callers"), merged);
                    }
                }
                for (const QString &user : trusted) {
                    QStringList merged = m_privateLists.value(QStringLiteral("trusted"));
                    if (!merged.contains(user)) {
                        merged.append(user);
                        m_privateLists.insert(QStringLiteral("trusted"), merged);
                    }
                }
                sendPrivateLists();
                // Dropped only when the encrypted write came back ok; see
                // the reply handler for `private.set`.
                m_legacyDropPending = true;
            }
        }

        // Unreadable: the old plain colours, shown but not editable.
        m_spaceMarkers->setEditable(m_privateListsReadable);
        m_spaceMarkers->adoptStored(m_privateListsReadable
                                        ? m_privateLists.value(QStringLiteral("spaceColours"))
                                        : m_spaceMarkers->legacyEntries());
        emit privateListsChanged();
        pushCallPolicy();
        return true;
    }

    if (command == QLatin1String("timeline.markRead")) {
        // A receipt is not necessarily answered with a room-list diff, so the badge
        // stood on a room just read. Only where the core says it marked something.
        const bool read = data.value(QStringLiteral("read")).toBool();
        if (read) {
            const QString roomId = data.value(QStringLiteral("roomId")).toString();
            m_rooms.clearUnread(roomId);
            m_spaceRooms.clearUnread(roomId);
        } else {
            // Nothing to point a marker at. Said out loud: from outside this looks like
            // the badge simply not clearing, and the two are repaired elsewhere.
            qWarning("xmatic: nothing to mark read - the timeline has no newest event");
        }
        return true;
    }

    if (command == QLatin1String("timeline.sendMedia")) {
        const QString throwaway = m_throwawaySends.take(id);
        if (!throwaway.isEmpty()) {
            QFile::remove(throwaway);
        }
        return false;
    }

    if (command == QLatin1String("timeline.readers")) {
        const QString eventId = m_readerRequests.take(id);
        if (!eventId.isEmpty()) {
            emit readersReady(eventId,
                              data.value(QStringLiteral("readers")).toArray().toVariantList());
        }
        return true;
    }

    if (command == QLatin1String("timeline.reactors")) {
        if (m_reactorRequests.remove(id)) {
            // Both come from the core rather than being remembered here: one message can
            // carry several reactions, and the answer says which.
            emit reactorsReady(data.value(QStringLiteral("eventId")).toString(),
                               data.value(QStringLiteral("key")).toString(),
                               data.value(QStringLiteral("reactors")).toArray().toVariantList());
        }
        return true;
    }

    if (command == QLatin1String("timeline.open")) {
        // A slow server and a quick swipe put two opens in flight. The older
        // answer would hand this room the other one's rights and send it to a
        // read marker that means nothing here.
        if (id != 0 && id != m_openTimelineId) {
            qInfo("xmatic: a timeline answer for a room that is no longer open");
            return true;
        }
        m_openTimelineId = 0;
        setTimelineReady(true);
        if (!m_threadAfterRoom.isEmpty()
            && m_threadAfterRoom.value(QStringLiteral("roomId")).toString() == m_openRoomId) {
            const QJsonObject waiting = m_threadAfterRoom;
            m_threadAfterRoom = QJsonObject();
            sendThreadOpen(waiting);
        }
        // Permissions so menus ask instead of offering what the server will refuse.
        // Thread roots only on a rebuilt timeline - a kept one keeps its own.
        if (data.value(QStringLiteral("rebuilt")).toBool()) {
            m_timeline.setThreadRoots(QHash<QString, int>());
        }
        const QVariantMap can = data.value(QStringLiteral("can")).toObject().toVariantMap();
        // Absent for every room that is not an encrypted two-party chat, which
        // is what takes the entry away again on the next room.
        const QString peer = data.value(QStringLiteral("directWith")).toString();
        const bool direct = data.value(QStringLiteral("direct")).toBool();
        if (can != m_roomPermissions || peer != m_roomDirectPeer || direct != m_roomDirect) {
            m_roomPermissions = can;
            m_roomDirectPeer = peer;
            m_roomDirect = direct;
            emit roomPermissionsChanged();
        }
        // Live view only: a focused open shows a different slice, and the room's
        // read marker means nothing in it.
        if (m_timelineFocus.isEmpty()) {
            const QString marker = data.value(QStringLiteral("readMarker")).toString();
            const QString receipt = data.value(QStringLiteral("readReceipt")).toString();
            const bool rebuilt = data.value(QStringLiteral("rebuilt")).toBool();
            // Whether a marker came, never which one. Without it "opened at the newest
            // message" cannot be told from "said and not found", which want opposite fixes.
            qInfo("xmatic: room opened, read marker %s, rebuilt %d, %d rows",
                  marker.isEmpty() ? "none" : "present",
                  rebuilt ? 1 : 0,
                  m_timeline.count());
            emit timelineOpened(marker, receipt, rebuilt);
        }
        return true;
    }

    if (command == QLatin1String("timeline.paginate")) {
        // Answered for the room that asked. Applied here, "reached start" took a
        // room with a full history and declared it over.
        if (!m_paginateAnswered) {
            qInfo("xmatic: a pagination answer for a room that is no longer open");
            return true;
        }
        if (data.value(QStringLiteral("forwards")).toBool()) {
            setTimelineAtEnd(data.value(QStringLiteral("reachedEnd")).toBool());
            qInfo("xmatic: newer messages answered, %d rows in the model, at end %d",
                  m_timeline.count(), m_timelineAtEnd ? 1 : 0);
            emit paginatedNewer();
            return true;
        }
        setTimelineAtStart(data.value(QStringLiteral("reachedStart")).toBool());
        // The model's count now, not the page's yield - those rows may still be in
        // the diff stream. Two equal counts is what a fruitless round looks like.
        qInfo("xmatic: older messages answered, %d rows in the model, at start %d",
              m_timeline.count(), m_timelineAtStart ? 1 : 0);
        emit paginated();
        return true;
    }

    return false;
}

/// Replies about encryption.
bool MatrixBridge::replyEncryption(const QString &command, const QJsonObject &data)
{

    if (command == QLatin1String("encryption.status")
            || command == QLatin1String("encryption.recover")) {
        m_encryptionStatus = data.toVariantMap();
        // The import is done, but the recovery state rides the SDK's stream and lags.
        // Until it says enabled, the app says "still finishing".
        if (command == QLatin1String("encryption.recover")) {
            const bool settled =
                m_encryptionStatus.value(QStringLiteral("recovery")).toString()
                == QLatin1String("enabled");
            m_recoverySettling = !settled;
            if (m_recoverySettling) {
                m_recoverySettleTimeout.start();
            } else {
                m_recoverySettleTimeout.stop();
            }
        }
        emit encryptionChanged();
        return true;
    }

    if (command == QLatin1String("encryption.enableBackup")) {
        emit recoveryKeyReady(data.value(QStringLiteral("recoveryKey")).toString());
        return true;
    }
    return false;
}

/// A room's encryption as a native call reports it: 1, 0, or -1 where unknown.
static int encryptionOf(const QJsonObject &data)
{
    const QJsonValue value = data.value(QStringLiteral("encrypted"));
    return value.isBool() ? (value.toBool() ? 1 : 0) : -1;
}

/// Replies about calls.
bool MatrixBridge::replyCall(const QString &command, const QJsonObject &data)
{
    if (command == QLatin1String("qr.decode")) {
        m_qrLink->deliverDecoded(data);
        return true;
    }
    if (command.startsWith(QLatin1String("qr."))) {
        return true;
    }
    if (command == QLatin1String("rtc.pick")) {
        m_calls->onNativePicked(data.value(QStringLiteral("roomId")).toString(),
                                data.value(QStringLiteral("native")).toBool(),
                                data.value(QStringLiteral("peerRtc")).toBool(),
                                encryptionOf(data),
                                data.value(QStringLiteral("why")).toString());
        return true;
    }
    if (command.startsWith(QLatin1String("rtc."))) {
        return true;
    }
    if (command == QLatin1String("call.invite")) {
        // The one member who may answer, from the room's own membership.
        m_calls->setExpectedPeer(data.value(QStringLiteral("peer")).toString());
        return true;
    }


    if (command == QLatin1String("call.turnServers")) {
        // A late answer must not bring a signed-out session's credentials back, nor
        // ones for classic calls switched off while it was on its way.
        if (m_sessionState != QLatin1String("signed-in") || !m_calls->classicCalls()) {
            m_calls->relayUnavailable();
            return true;
        }
        QVariantList servers;
        QStringList kinds;
        const QJsonArray uris = data.value(QStringLiteral("uris")).toArray();
        for (const QJsonValue &uri : uris) {
            // Scheme and transport only; the host is the server's business.
            const QString text = uri.toString();
            const int query = text.indexOf(QLatin1String("transport="));
            kinds.append(text.section(QLatin1Char(':'), 0, 0)
                         + (query < 0 ? QString() : QLatin1Char('/') + text.mid(query + 10)));
            QVariantMap server;
            server.insert(QStringLiteral("uri"), uri.toString());
            server.insert(QStringLiteral("username"),
                          data.value(QStringLiteral("username")).toString());
            server.insert(QStringLiteral("password"),
                          data.value(QStringLiteral("password")).toString());
            servers.append(server);
        }
        const int ttl = data.value(QStringLiteral("ttl")).toInt();
        m_calls->setTurnServers(servers, ttl);
        qInfo("xmatic: %d relay servers available (%s), valid %d s",
              servers.size(), qPrintable(kinds.join(QLatin1Char(' '))), ttl);
        return true;
    }
    return false;
}
/// A message the core sent on its own. Same shape as the replies: one
/// handler per domain, the first that recognises the name takes it.
void MatrixBridge::handleEvent(const QJsonObject &message)
{
    const QString name = message.value(QStringLiteral("event")).toString();
    const QJsonObject data = message.value(QStringLiteral("data")).toObject();

    if (eventCall(name, data)) {
        return;
    }
    if (eventVerification(name, data)) {
        return;
    }
    if (eventTimeline(name, data)) {
        return;
    }
    if (eventLists(name, data)) {
        return;
    }
    if (eventSession(name, data)) {
        return;
    }
}

/// Events about a call's signalling.
bool MatrixBridge::eventCall(const QString &name, const QJsonObject &data)
{
    if (name == QLatin1String("rtc.ring")) {
        qInfo("xmatic: incoming native call, %lld ms after it was sent",
              static_cast<long long>(data.value(QStringLiteral("ageMs")).toDouble()));
        m_calls->onNativeRing(data.value(QStringLiteral("roomId")).toString(),
                              data.value(QStringLiteral("sender")).toString(),
                              data.value(QStringLiteral("eventId")).toString(),
                              data.value(QStringLiteral("video")).toBool(),
                              data.value(QStringLiteral("show")).toBool(true),
                              data.value(QStringLiteral("audible")).toBool(true),
                              qint64(data.value(QStringLiteral("lifetimeMs")).toDouble(90000)),
                              encryptionOf(data));
        return true;
    }
    if (name == QLatin1String("rtc.state")) {
        m_calls->onNativeState(data.value(QStringLiteral("roomId")).toString(),
                               quint64(data.value(QStringLiteral("call")).toDouble()),
                               data.value(QStringLiteral("state")).toString(),
                               data.value(QStringLiteral("reason")).toString(),
                               encryptionOf(data));
        return true;
    }
    if (name == QLatin1String("rtc.remoteVideo")) {
        m_calls->onNativeRemoteVideo(data.value(QStringLiteral("on")).toBool(),
                                     quint64(data.value(QStringLiteral("call")).toDouble()));
        return true;
    }
    if (name == QLatin1String("rtc.declined")) {
        m_calls->onNativeDeclined(data.value(QStringLiteral("roomId")).toString(),
                                  data.value(QStringLiteral("ring")).toString());
        return true;
    }
    if (name == QLatin1String("rtc.member")) {
        m_calls->onNativeMember(data.value(QStringLiteral("roomId")).toString(),
                                data.value(QStringLiteral("sender")).toString(),
                                data.value(QStringLiteral("live")).toBool(), m_userId);
        return true;
    }
    if (name == QLatin1String("call.invite")) {
        // A late ring is either our fault or the delivery's; this number says
        // which, without naming anybody.
        qInfo("xmatic: incoming call, %lld ms after it was sent",
              static_cast<long long>(data.value(QStringLiteral("ageMs")).toDouble()));
        m_calls->onRemoteInvite(data.value(QStringLiteral("roomId")).toString(),
                                data.value(QStringLiteral("video")).toBool(),
                                data.value(QStringLiteral("videoOffered")).toBool(),
                                data.value(QStringLiteral("sender")).toString(),
                                data.value(QStringLiteral("callId")).toString(),
                                data.value(QStringLiteral("sdp")).toString(),
                                // Missing means unknown, and unknown rings.
                                data.value(QStringLiteral("show")).toBool(true),
                                data.value(QStringLiteral("audible")).toBool(true),
                                qint64(data.value(QStringLiteral("lifetimeMs")).toDouble(60000)));
        m_calls->noteInviteVersion(data.value(QStringLiteral("callId")).toString(),
                                   data.value(QStringLiteral("version")).toString());
    } else if (name == QLatin1String("call.answeredElsewhere")) {
        // Another device of this account took the call. Without this every other
        // phone on the account keeps ringing over a conversation that is already
        // running somewhere else.
        m_calls->onAnsweredElsewhere(data.value(QStringLiteral("roomId")).toString(),
                                     data.value(QStringLiteral("callId")).toString(),
                                     data.value(QStringLiteral("partyId")).toString(),
                                     data.value(QStringLiteral("declined")).toBool());
    } else if (name == QLatin1String("call.selectAnswer")) {
        m_calls->onSelectAnswer(data.value(QStringLiteral("roomId")).toString(),
                                data.value(QStringLiteral("sender")).toString(),
                                data.value(QStringLiteral("callId")).toString(),
                                data.value(QStringLiteral("selectedPartyId")).toString());
    } else if (name == QLatin1String("call.answer")) {
        // Room and sender travel with the event and are checked in the engine:
        // a call id is public to everybody in the room.
        m_calls->onRemoteAnswer(data.value(QStringLiteral("roomId")).toString(),
                                data.value(QStringLiteral("sender")).toString(),
                                data.value(QStringLiteral("callId")).toString(),
                                data.value(QStringLiteral("partyId")).toString(),
                                data.value(QStringLiteral("sdp")).toString());
    } else if (name == QLatin1String("call.candidates")) {
        m_calls->onRemoteCandidates(data.value(QStringLiteral("roomId")).toString(),
                                    data.value(QStringLiteral("sender")).toString(),
                                    data.value(QStringLiteral("callId")).toString(),
                                    data.value(QStringLiteral("candidates")).toArray().toVariantList());
    } else if (name == QLatin1String("call.blocked")) {
        // The invitation still raised the server's counter, and the chat list turns
        // that into a banner. Refusing a call and then beeping about it is the opposite.
        const QString roomId = data.value(QStringLiteral("roomId")).toString();
        if (!roomId.isEmpty()) {
            // Short, once per room per minute: longer or repeatable turns a refused call
            // into a way of silencing a room, and the caller picks the timing.
            const qint64 now = m_uptime.elapsed();
            const qint64 last = m_blockedCallRooms.value(roomId, -60000);
            if (now - last >= 60000) {
                m_blockedCallRooms.insert(roomId, now);
            }
        }
        // No identifier, only the reason: this is the line that tells a silent
        // phone from a phone nobody called.
        qInfo("xmatic: an incoming call was refused (%s)",
              qPrintable(data.value(QStringLiteral("reason")).toString()));
    } else if (name == QLatin1String("call.hangup")) {
        m_calls->onRemoteHangup(data.value(QStringLiteral("roomId")).toString(),
                                data.value(QStringLiteral("sender")).toString(),
                                data.value(QStringLiteral("callId")).toString(),
                                data.value(QStringLiteral("partyId")).toString(),
                                data.value(QStringLiteral("declined")).toBool());
    } else {
        return false;
    }
    return true;
}

/// Events about verification and encryption.
bool MatrixBridge::eventVerification(const QString &name, const QJsonObject &data)
{
    if (name == QLatin1String("verification.request")) {
        m_verificationState = QStringLiteral("requested");
        m_verificationUser = data.value(QStringLiteral("userId")).toString();
        m_verificationIsSelf = data.value(QStringLiteral("isSelf")).toBool();
        m_verificationWeStarted = data.value(QStringLiteral("weStarted")).toBool();
        m_verificationEmoji.clear();
        qInfo("xmatic: verification requested (self=%d, inRoom=%d, weStarted=%d)",
              m_verificationIsSelf ? 1 : 0,
              data.value(QStringLiteral("inRoom")).toBool() ? 1 : 0,
              data.value(QStringLiteral("weStarted")).toBool() ? 1 : 0);
        emit verificationChanged();
    } else if (m_push->handleEvent(name, data)) {
        // See src/pushactions.cpp.
    } else if (name == QLatin1String("encryption.changed")) {
        m_encryptionStatus = data.toVariantMap();
        if (m_recoverySettling
            && m_encryptionStatus.value(QStringLiteral("recovery")).toString()
                   == QLatin1String("enabled")) {
            m_recoverySettling = false;
            m_recoverySettleTimeout.stop();
        }
        qInfo("xmatic: encryption: recovery=%s backup=%s enabled=%d",
              qPrintable(m_encryptionStatus.value(QStringLiteral("recovery")).toString()),
              qPrintable(m_encryptionStatus.value(QStringLiteral("backup")).toString()),
              m_encryptionStatus.value(QStringLiteral("backupEnabled")).toBool() ? 1 : 0);
        emit encryptionChanged();
    } else if (name == QLatin1String("verification.stage")) {
        // Stage names only — enough to tell a stalled flow from a declined one.
        qInfo("xmatic: verification stage: %s",
              qPrintable(data.value(QStringLiteral("stage")).toString()));
    } else if (name == QLatin1String("verification.failed")) {
        const QString error = data.value(QStringLiteral("message")).toString();
        qWarning("xmatic: verification failed: %s", qPrintable(error));
        setLastError(error);
    } else if (name == QLatin1String("verification.emoji")) {
        m_verificationEmoji.clear();
        const QJsonArray emoji = data.value(QStringLiteral("emoji")).toArray();
        for (const QJsonValue &value : emoji) {
            m_verificationEmoji.append(value.toObject().toVariantMap());
        }
        m_verificationState = QStringLiteral("comparing");
        emit verificationChanged();
    } else if (name == QLatin1String("verification.done")) {
        m_verificationState = QStringLiteral("done");
        qInfo("xmatic: verification done");
        emit verificationChanged();
    } else if (name == QLatin1String("verification.cancelled")) {
        m_verificationState = QStringLiteral("cancelled");
        qInfo("xmatic: verification cancelled");
        emit verificationChanged();
    } else {
        return false;
    }
    return true;
}

/// Events about the timeline and threads.
bool MatrixBridge::eventTimeline(const QString &name, const QJsonObject &data)
{
    if (name == QLatin1String("timeline.diff")) {
        // Room *and* generation: the pinned view opens the same room under a
        // different focus, so the diffs of the view being left pass a room test.
        const QString diffToken = data.value(QStringLiteral("token")).toString();
        const bool mine = data.value(QStringLiteral("roomId")).toString() == m_openRoomId
                && diffToken == QString::number(m_timelineGeneration);
        if (!mine) {
            // Once per token: a stream whose diffs are all dropped is a room
            // that stops moving, which reads as a broken sync.
            if (diffToken != m_lastDroppedToken) {
                m_lastDroppedToken = diffToken;
                qWarning("xmatic: dropping timeline diffs of another view (token %s, current %s)",
                         qPrintable(diffToken),
                         qPrintable(QString::number(m_timelineGeneration)));
            }
        }
        if (mine) {
            const QJsonArray ops = data.value(QStringLiteral("ops")).toArray();
            m_timeline.applyOperations(ops);

            // Operation names and the row count, no content: a timeline that empties
            // itself is otherwise indistinguishable from a rendering fault.
            QStringList names;
            for (const QJsonValue &value : ops) {
                names.append(value.toObject().value(QStringLiteral("op")).toString());
            }
            qInfo("xmatic: timeline diff [%s] -> %d rows",
                  qPrintable(names.join(QStringLiteral(","))),
                  m_timeline.count());
            reportSendFailures(ops);
        }
    } else if (name == QLatin1String("thread.diff")) {
        if (data.value(QStringLiteral("token")).toString()
                == QString::number(m_threadGeneration)) {
            const QJsonArray ops = data.value(QStringLiteral("ops")).toArray();
            m_threadTimeline.applyOperations(ops);
            qInfo("xmatic: thread diff -> %d rows", m_threadTimeline.count());
        } else {
            qInfo("xmatic: thread diff of a closed view dropped");
        }
    } else if (name == QLatin1String("thread.error")) {
        // By token too: a reopen of the same root must not take the old open's page.
        if (data.value(QStringLiteral("root")).toString() == m_openThreadRoot
            && data.value(QStringLiteral("token")).toString() == QString::number(m_threadGeneration)) {
            const QString message = data.value(QStringLiteral("message")).toString();
            qWarning("xmatic: thread could not be loaded: %s", qPrintable(message));
            emit threadFailed(m_openThreadRoot, message, QString());
        }
    } else if (name == QLatin1String("thread.paged")) {
        if (data.value(QStringLiteral("root")).toString() == m_openThreadRoot
            && data.value(QStringLiteral("token")).toString() == QString::number(m_threadGeneration)) {
            emit threadPaged(m_openThreadRoot, data.value(QStringLiteral("atStart")).toBool());
        }
    } else if (name == QLatin1String("send.stuck")) {
        m_sendQueue->reportRoomStuck(data.value(QStringLiteral("roomId")).toString());
    } else if (name == QLatin1String("poll.voteFailed")) {
        if (data.value(QStringLiteral("roomId")).toString() == m_openRoomId) {
            m_polls->reportVoteFailed(data.value(QStringLiteral("eventId")).toString());
        }
    } else if (name == QLatin1String("poll.endFailed")) {
        if (data.value(QStringLiteral("roomId")).toString() == m_openRoomId) {
            m_polls->reportFailure(QStringLiteral("poll.end"));
        }
    } else if (name == QLatin1String("poll.verified")) {
        // Who ended a poll is checked after the diff; the row learns it here.
        if (data.value(QStringLiteral("roomId")).toString() == m_openRoomId) {
            m_timeline.setPoll(data.value(QStringLiteral("eventId")).toString(),
                               data.value(QStringLiteral("poll")));
        }
    } else if (name == QLatin1String("timeline.detailError")) {
        // The quoted event of a reply could not be fetched; ids arrive
        // pre-truncated, the error pre-scrubbed.
        qInfo("xmatic: reply details failed for %s: %s",
              qPrintable(data.value(QStringLiteral("eventId")).toString()),
              qPrintable(data.value(QStringLiteral("error")).toString()));
    } else if (name == QLatin1String("timeline.threads")) {
        // The server's thread roots - the way into a thread whose root the store
        // knows without a summary, which is every event cached before threading.
        if (data.value(QStringLiteral("roomId")).toString() == m_openRoomId) {
            QHash<QString, int> roots;
            const QJsonArray listed = data.value(QStringLiteral("roots")).toArray();
            for (const QJsonValue &value : listed) {
                const QJsonObject entry = value.toObject();
                const QString id = entry.value(QStringLiteral("eventId")).toString();
                if (!id.isEmpty()) {
                    roots.insert(id, entry.value(QStringLiteral("count")).toInt(1));
                }
            }
            qInfo("xmatic: the server lists %d thread root(s) in this room", roots.count());
            m_timeline.setThreadRoots(roots);
        }
        return true;
    } else if (name == QLatin1String("timeline.pinned")) {
        if (data.value(QStringLiteral("roomId")).toString() == m_openRoomId) {
            QStringList ids;
            const QJsonArray eventIds = data.value(QStringLiteral("eventIds")).toArray();
            for (const QJsonValue &value : eventIds) {
                ids.append(value.toString());
            }
            const QString preview = data.value(QStringLiteral("preview")).toString();
            // Only worth a line where the room names pins that cannot be read: the view
            // is then empty for a reason outside this app.
            const int loaded = data.value(QStringLiteral("loaded")).toInt();
            // Against what the core looked at, not the room's whole list: the check is
            // capped, and comparing with the full count reported a failure everywhere.
            const int checked = data.value(QStringLiteral("checked")).toInt();
            if (checked > 0 && loaded < checked) {
                const QString loadError =
                    data.value(QStringLiteral("loadError")).toString();
                qWarning("xmatic: %d pinned, %d checked, only %d readable, "
                         "first failure: %s",
                         ids.count(), checked, loaded, qPrintable(loadError));
            }
            if (ids != m_pinnedEventIds || preview != m_pinnedPreview) {
                m_pinnedEventIds = ids;
                m_pinnedPreview = preview;
                emit pinnedChanged();
            }
        }
    } else if (name == QLatin1String("timeline.tombstone")) {
        if (data.value(QStringLiteral("roomId")).toString() == m_openRoomId) {
            // Sent for every room opened, the negative answer included: an
            // absent successor is what clears the banner of the room before.
            const QJsonObject successor =
                data.value(QStringLiteral("successor")).toObject();
            const QString roomId = successor.value(QStringLiteral("roomId")).toString();
            const QString reason = successor.value(QStringLiteral("reason")).toString();
            const bool joined = successor.value(QStringLiteral("joined")).toBool();
            if (roomId != m_successorRoomId || reason != m_replacementReason
                || joined != m_replacementJoined) {
                m_successorRoomId = roomId;
                m_replacementReason = reason;
                m_replacementJoined = joined;
                emit tombstoneChanged();
            }
        }
    } else {
        return false;
    }
    return true;
}

/// Events about the lists: rooms, spaces, directory, members.
bool MatrixBridge::eventLists(const QString &name, const QJsonObject &data)
{
    if (name == QLatin1String("roomlist.diff")) {
        const QJsonArray ops = data.value(QStringLiteral("ops")).toArray();
        m_rooms.applyOperations(ops);
        reportNewMessages(ops);
        // Unread counts feed the space badges, so a room list change may change
        // them even though the space list itself did not.
        bumpSpaceCounts();
    } else if (name == QLatin1String("leftRooms.count")) {
        m_leftRooms->setCount(data.value(QStringLiteral("count")).toInt());
    } else if (name == QLatin1String("roomlist.page")) {
        const bool more = data.value(QStringLiteral("more")).toBool();
        if (more != m_roomListHasMore) {
            m_roomListHasMore = more;
            emit roomTotalChanged();
        }
    } else if (name == QLatin1String("roomlist.name")) {
        // Computed after the row was sent; the SDK caches it without a diff.
        const QString roomId = data.value(QStringLiteral("id")).toString();
        const QJsonObject fields { { QStringLiteral("name"), data.value(QStringLiteral("name")) } };
        m_rooms.setFields(roomId, fields);
        m_spaces.setFields(roomId, fields);
        m_spaceRooms.setFields(roomId, fields);
    } else if (name == QLatin1String("roomlist.notify")) {
        // A push rule changed, possibly in another client: no diff follows.
        const QJsonArray rooms = data.value(QStringLiteral("rooms")).toArray();
        for (const QJsonValue &value : rooms) {
            const QJsonObject room = value.toObject();
            const QString roomId = room.value(QStringLiteral("id")).toString();
            const QString mode = room.value(QStringLiteral("notifyMode")).toString();
            m_rooms.setNotifyMode(roomId, mode);
            m_spaceRooms.setNotifyMode(roomId, mode);
            if (mode == QLatin1String("mute")) {
                m_quietRooms.insert(roomId);
            }
        }
    } else if (name == QLatin1String("spaces.diff")) {
        m_spaces.applyOperations(data.value(QStringLiteral("ops")).toArray());
    } else if (name == QLatin1String("space.diff")) {
        // A space's rooms are a subset of the main list, which already drives
        // notifications, so this view does not report new messages of its own.
        m_spaceRooms.applyOperations(data.value(QStringLiteral("ops")).toArray());
    } else if (name == QLatin1String("spaces.children")) {
        updateSpaceChildren(data.value(QStringLiteral("spaces")).toObject());
    } else if (name == QLatin1String("directory.diff")) {
        m_directory.applyOperations(data.value(QStringLiteral("ops")).toArray());
    } else if (name == QLatin1String("members.diff")) {
        // An answer for a page that is gone: its people are not in this room.
        if (static_cast<quint64>(data.value(QStringLiteral("request")).toDouble()) == m_membersRequest) {
            m_members.applyOperations(data.value(QStringLiteral("ops")).toArray());
        }
    } else if (name == QLatin1String("directory.state")) {
        const bool atEnd = data.value(QStringLiteral("atEnd")).toBool();
        if (atEnd != m_directoryAtEnd) {
            m_directoryAtEnd = atEnd;
            emit directoryStateChanged();
        }
        const QString error = data.value(QStringLiteral("error")).toString();
        if (!error.isEmpty()) {
            setLastError(error);
        }
    } else {
        return false;
    }
    return true;
}

/// Events about the session, sync and profile.
bool MatrixBridge::eventSession(const QString &name, const QJsonObject &data)
{
    if (name == QLatin1String("session.refreshed")) {
        // Nothing to do, everything to record: a request in flight across a refresh
        // comes back as "token is not active" while the sync carries on.
        qInfo("xmatic: session tokens refreshed");
        return true;
    }

    if (name == QLatin1String("identity.resetApproval")) {
        m_identityReset->noteApproval(data.value(QStringLiteral("url")).toString());
        return true;
    }

    if (name == QLatin1String("crossSigning.needsPassword")) {
        m_crossSigning->noteNeedsPassword();
        return true;
    }

    if (name == QLatin1String("session.expired")) {
        // Emitted by the core and, until now, understood by nobody: the room
        // list then sat there empty and quietly not syncing.
        qWarning("xmatic: the session expired");
        applySession(QJsonObject { { QStringLiteral("state"), QStringLiteral("none") } });
        setLastError(tr("Your session has ended. Please sign in again."));
        return true;
    }

    if (name == QLatin1String("sync.support")) {
        // A server that cannot do this app's sync fails every one, which offline mode
        // turns into a flashing banner over an empty list. Say what it is.
        const bool supported = data.value(QStringLiteral("supported")).toBool(true);
        const QString error = data.value(QStringLiteral("error")).toString();
        if (!error.isEmpty()) {
            qWarning("xmatic: could not ask the server what it supports: %s",
                     qPrintable(error));
        } else {
            qInfo("xmatic: homeserver supports the required sync: %d", supported ? 1 : 0);
        }
        if (m_serverSupported != supported) {
            m_serverSupported = supported;
            emit serverSupportedChanged();
        }
    } else if (name == QLatin1String("profile.changed")) {
        const QString displayName = data.value(QStringLiteral("displayName")).toString();
        const QString avatar = data.value(QStringLiteral("avatarUrl")).toString();
        if (displayName != m_profileName || avatar != m_profileAvatar) {
            m_profileName = displayName;
            m_profileAvatar = avatar;
            emit profileChanged();
        }
    } else if (name == QLatin1String("storage.damaged")) {
        // A row nothing can decode fails every sync the same way. The core has
        // stopped the retry loop; the repair is what gets the sync back.
        qWarning("xmatic: local data damaged: %s",
                 qPrintable(data.value(QStringLiteral("reason")).toString()));
        if (!m_storageDamaged) {
            m_storageDamaged = true;
            emit storageDamagedChanged();
        }
        if (!m_repairTried) {
            m_repairTried = true;
            m_repairId = send(QStringLiteral("storage.repair"));
        }
    } else if (name == QLatin1String("sync.state")) {
        const QString state = data.value(QStringLiteral("state")).toString();
        if (state != m_syncState) {
            qInfo("xmatic: sync state -> %s", qPrintable(state));
            m_syncState = state;
            emit syncStateChanged();
        }
    } else if (name == QLatin1String("roomlist.total")) {
        // The server's room count next to the rows the list holds: a short list is
        // either an ungrown sync window or one page asked for, and only both say which.
        const QJsonValue total = data.value(QStringLiteral("total"));
        const int count = total.isDouble() ? total.toInt() : -1;
        if (count != m_roomTotal) {
            qInfo("xmatic: server counts %d rooms", count);
            m_roomTotal = count;
            emit roomTotalChanged();
        }
    } else if (name == QLatin1String("roomlist.joined")) {
        const int joined = data.value(QStringLiteral("joined")).toInt(-1);
        if (joined != m_joinedRoomTotal) {
            qInfo("xmatic: server says %d rooms joined", joined);
            m_joinedRoomTotal = joined;
            emit roomTotalChanged();
        }
    } else if (name == QLatin1String("roomlist.known")) {
        const int known = data.value(QStringLiteral("known")).toInt(-1);
        const int joined = data.value(QStringLiteral("joined")).toInt(-1);
        if (known != m_knownRoomTotal || joined != m_syncedJoinedTotal) {
            m_knownRoomTotal = known;
            m_syncedJoinedTotal = joined;
            emit roomTotalChanged();
        }
    } else if (name == QLatin1String("session.changed")) {
        setLoginRunning(false);
        if (data.value(QStringLiteral("state")).toString() != QLatin1String("signed-in")) {
            m_rooms.clear();
            if (m_roomTotal != -1 || m_joinedRoomTotal != -1 || m_knownRoomTotal != -1
                    || m_syncedJoinedTotal != -1 || m_roomListHasMore) {
                m_roomTotal = -1;
                m_joinedRoomTotal = -1;
                m_knownRoomTotal = -1;
                m_syncedJoinedTotal = -1;
                m_roomListHasMore = false;
                emit roomTotalChanged();
            }
            m_spaces.clear();
            m_spaceRooms.clear();
            m_leftRooms->setCount(0);
            m_bans->clear();
            m_members.clear();
            m_membersRequest = 0;
            m_membersRoomId.clear();
            emit membersRoomChanged();
            m_unread.clear();
            m_notified.clear();
            m_spaceChildRooms.clear();
            m_spaceSubspaces.clear();
            bumpSpaceCounts();
            m_timeline.clear();
            m_openRoomId.clear();
            m_sendQueue->setRoom(QString());
            m_sendQueue->forgetRooms();
            emit openRoomChanged();
            m_directory.clear();
            if (!m_profileName.isEmpty() || !m_profileAvatar.isEmpty()) {
                m_profileName.clear();
                m_profileAvatar.clear();
                emit profileChanged();
            }
            // Unsent drafts and transcripts belong to the account that left,
            // whether it signed out or expired.
            m_drafts->clear();
            m_transcripts->clear();
            m_spaceMarkers->clear();
            m_crossSigning->reset();
            m_roomKeys->reset();
            m_devices->clear();
            m_roomAdmin->clear();
            m_reports->clear();
            m_joins->clear();
            m_invitations->clear();
            m_directChatUser.clear();
            m_directChatMessage.clear();
            m_inviteBlock->clear();
            m_blockedServers->clear();
            m_identityReset->reset();
            m_pushRules->clear();
        }
        // A rebuild restarts only what a standing page asked for; a new session's pages ask anew.
        if (data.value(QStringLiteral("state")).toString() == QLatin1String("none")) {
            m_roomListWanted = false;
            m_spacesWanted = false;
        }
        applySession(data);
        // A rebuild from a running session leaves the pages standing; they asked once.
        if (m_restartListsAfterRebuild
            && data.value(QStringLiteral("state")).toString() == QLatin1String("signed-in")) {
            m_restartListsAfterRebuild = false;
            if (m_roomListWanted) {
                send(QStringLiteral("roomlist.start"));
            }
            if (m_spacesWanted) {
                send(QStringLiteral("spaces.start"));
            }
        }
    } else if (name == QLatin1String("login.failed")) {
        setLoginRunning(false);
        const QString error = data.value(QStringLiteral("message")).toString();
        qWarning("xmatic: login failed: %s", qPrintable(error));
        setLastError(error);
        emit loginFailed(error);
    } else if (name == QLatin1String("qr.progress")) {
        m_qrLink->handleProgress(data);
    } else if (name == QLatin1String("login.aborted")) {
        setLoginRunning(false);
    } else if (name == QLatin1String("core.log")) {
        // The SDK's own words, scrubbed by the core. Errors go to the log page too:
        // the last line of a failure is rarely its cause.
        const QString message = data.value(QStringLiteral("message")).toString();
        const QString target = data.value(QStringLiteral("target")).toString();
        const QString level = data.value(QStringLiteral("level")).toString();
        const bool error = level == QLatin1String("error");
        if (level == QLatin1String("info")) {
            qInfo("xmatic: %s", qPrintable(message));
        } else {
            qWarning("xmatic: sdk %s %s: %s", error ? "error" : "warning", qPrintable(target),
                     qPrintable(message));
        }
        if (error) {
            noteError(target, message);
        }
    } else if (name == QLatin1String("session.warning")) {
        if (data.value(QStringLiteral("code")).toString() == QLatin1String("pusher-kept")) {
            setLastError(tr("The push registration could not be removed from the homeserver. "
                            "It is removed the next time this account signs in here."));
        } else {
            setLastError(data.value(QStringLiteral("message")).toString());
        }
    } else {
        return false;
    }
    return true;
}
void MatrixBridge::reportSendFailures(const QJsonArray &operations)
{
    // A message the queue gave up on stays in the room until the user acts, and
    // "not sent" is all the screen can say. The core scrubbed the reason.
    for (const QJsonValue &value : operations) {
        const QJsonObject op = value.toObject();
        QVector<QJsonObject> rows;
        if (op.value(QStringLiteral("value")).isObject()) {
            rows.append(op.value(QStringLiteral("value")).toObject());
        }
        for (const QJsonValue &entry : op.value(QStringLiteral("values")).toArray()) {
            rows.append(entry.toObject());
        }
        for (const QJsonObject &row : rows) {
            const QJsonObject error = row.value(QStringLiteral("sendError")).toObject();
            if (error.isEmpty()) {
                continue;
            }
            const QString key = row.value(QStringLiteral("txnId")).toString();
            if (key.isEmpty() || m_reportedSendFailures.contains(key)) {
                continue;
            }
            m_reportedSendFailures.insert(key);
            qWarning("xmatic: a message could not be sent (%s): %s",
                     error.value(QStringLiteral("recoverable")).toBool() ? "will retry"
                                                                        : "given up",
                     qPrintable(error.value(QStringLiteral("reason")).toString()));
        }
    }
}

void MatrixBridge::reportNewMessages(const QJsonArray &operations)
{
    // Every operation that carries rooms carries their full state, so a rising
    // unread count is visible without asking the core for anything.
    QVector<QJsonObject> rooms;
    for (const QJsonValue &value : operations) {
        const QJsonObject op = value.toObject();
        const QJsonValue single = op.value(QStringLiteral("value"));
        if (single.isObject()) {
            rooms.append(single.toObject());
        }
        const QJsonArray many = op.value(QStringLiteral("values")).toArray();
        for (const QJsonValue &entry : many) {
            rooms.append(entry.toObject());
        }
    }

    for (const QJsonObject &room : rooms) {
        const QString id = room.value(QStringLiteral("id")).toString();
        if (id.isEmpty()) {
            continue;
        }
        UnreadCounts counts;
        counts.all = RoomListModel::counted(room, RoomListModel::CountAll);
        counts.notifying = RoomListModel::counted(room, RoomListModel::CountNotifying);
        m_unread.insert(id, counts);
        // A tapped push banner may be waiting for this room.
        m_push->noteRoom(id);

        // The banner follows the notifying events, counted against the push rules;
        // `unread` counts everything, so "mentions only" kept notifying.
        const int notifications = room.value(QStringLiteral("notifications")).toInt();
        const int previous = m_notified.value(id, notifications);
        m_notified.insert(id, notifications);

        // Reading the room elsewhere clears the counter here too. Before the mute and
        // on-screen tests: those govern raising a banner, not taking one down.
        if (notifications == 0) {
            // A banner still waiting for its text is pointless now: the room
            // was read somewhere else, and what it would announce is gone.
            if (previous > 0) {
                m_pendingBanners.remove(id);
            }
            m_push->roomSettled(id, qint64(room.value(QStringLiteral("timestamp")).toDouble()),
                                previous > 0);
        }

        // Muted and low-priority rooms count their badge but never notify. Honoured
        // here because this app raises its own banners, so the server's rule never applies.
        if (room.value(QStringLiteral("muted")).toBool()
            || room.value(QStringLiteral("lowPriority")).toBool()) {
            m_quietRooms.insert(id);
            continue;
        }
        m_quietRooms.remove(id);

        // Only while the room really is on screen and the app in front. This tested
        // the *open* room, whose subscription outlives the page - so it went silent for good.
        const bool onScreen = !m_visibleRoomId.isEmpty() && id == m_visibleRoomId
                && QGuiApplication::applicationState() == Qt::ApplicationActive;
        // The room's latest event by its own timestamp: the preview belongs to that
        // event, so a moved timestamp proves the text is the new message's.
        const quint64 timestamp = static_cast<quint64>(
            room.value(QStringLiteral("timestamp")).toDouble());

        const auto waiting = m_pendingBanners.find(id);
        if (waiting != m_pendingBanners.end() && timestamp > waiting->timestamp) {
            const PendingBanner ready = *waiting;
            m_pendingBanners.erase(waiting);
            publishBanner(id, ready, room);
        }

        // The count shown is the notifying one - "50 new" over one mention points at
        // the wrong thing. A call refused a moment ago: its own rise would ring here.
        const auto blocked = m_blockedCallRooms.constFind(id);
        const bool afterBlockedCall = blocked != m_blockedCallRooms.constEnd()
                && m_uptime.elapsed() - *blocked < 5000;

        if (notifications > previous && !onScreen && !afterBlockedCall) {
            PendingBanner pending;
            pending.name = room.value(QStringLiteral("name")).toString();
            pending.notifications = notifications;
            pending.mentions = room.value(QStringLiteral("mentions")).toInt();
            pending.timestamp = timestamp;

            // Waits even without the text: the tone follows the new event's rule.
            m_pendingBanners.insert(id, pending);
            if (!m_bannerTimeout.isActive()) {
                m_bannerTimeout.start();
            }
        }
    }
}

/// One banner from what was known when the counts rose plus the room's text
/// now. An empty `room` is the timeout saying no text arrived.
void MatrixBridge::publishBanner(const QString &roomId, const PendingBanner &pending,
                                 const QJsonObject &room)
{
    const qint64 timestamp = room.isEmpty()
            ? qint64(pending.timestamp)
            : qint64(room.value(QStringLiteral("timestamp")).toDouble());
    // The message a push banner already announced; a later one is announced.
    if (m_push->syncBannerCovered(roomId, timestamp)) {
        return;
    }
    m_push->noteSyncBanner(roomId, timestamp);
    // The rule's sound tweak, as other clients play it; unknown keeps the tone.
    const QJsonValue sound = room.value(QStringLiteral("sound"));
    const bool audible = !sound.isBool() || sound.toBool();
    qInfo("xmatic: banner, rule sound %s, members %d",
          sound.isBool() ? (sound.toBool() ? "yes" : "no") : "unknown",
          room.value(QStringLiteral("members")).toInt(-1));
    emit roomActivity(roomId,
                      pending.name,
                      pending.notifications,
                      pending.mentions,
                      room.value(QStringLiteral("previewKind")).toString(),
                      room.value(QStringLiteral("previewText")).toString(),
                      room.value(QStringLiteral("previewSender")).toString(),
                      audible);
}

void MatrixBridge::updateSpaceChildren(const QJsonObject &spaces)
{
    m_spaceChildRooms.clear();
    m_spaceSubspaces.clear();
    for (auto it = spaces.constBegin(); it != spaces.constEnd(); ++it) {
        const QJsonObject entry = it.value().toObject();
        QStringList rooms;
        const QJsonArray roomArray = entry.value(QStringLiteral("rooms")).toArray();
        for (const QJsonValue &value : roomArray) {
            rooms.append(value.toString());
        }
        m_spaceChildRooms.insert(it.key(), rooms);
        m_spaceSubspaces.insert(it.key(),
                                entry.value(QStringLiteral("subspaces")).toInt());
    }
    m_spaceMarkers->update(spaces);
    bumpSpaceCounts();
}

void MatrixBridge::bumpSpaceCounts()
{
    ++m_spaceCountsRevision;
    emit spaceCountsChanged();
}

QString MatrixBridge::spaceBadge(const QString &spaceId) const
{
    const int subspaces = m_spaceSubspaces.value(spaceId, 0);

    // The member rooms' unread counts come from the same numbers the room list
    // shows, so the badge matches what the user sees inside the space.
    int messages = 0;
    const QStringList rooms = m_spaceChildRooms.value(spaceId);
    for (const QString &roomId : rooms) {
        const UnreadCounts counts = m_unread.value(roomId);
        if (m_unreadCount == QLatin1String("all")) {
            messages += counts.all;
        } else if (m_unreadCount == QLatin1String("notifying")) {
            messages += counts.notifying;
        }
    }

    if (subspaces > 0) {
        return QStringLiteral("(%1/%2)").arg(subspaces).arg(messages);
    }
    if (messages > 0) {
        return QStringLiteral("(%1)").arg(messages);
    }
    return QString();
}

void MatrixBridge::applySession(const QJsonObject &data)
{
    const QString state = data.value(QStringLiteral("state")).toString();
    const QString user = data.value(QStringLiteral("userId")).toString();
    const QString device = data.value(QStringLiteral("deviceId")).toString();

    // On every answer, not only on a change: a failed rebuild keeps the state.
    if (state == QLatin1String("unreadable")) {
        const QString reason = data.value(QStringLiteral("reason")).toString();
        qWarning("xmatic: local data unreadable: %s", qPrintable(reason));
        setLastError(reason);
    }
    if (state == QLatin1String("offline")) {
        const QString reason = data.value(QStringLiteral("reason")).toString();
        qWarning("xmatic: homeserver not reached at start: %s", qPrintable(reason));
        setLastError(reason);
    }

    if (state == m_sessionState && user == m_userId && device == m_deviceId) {
        return;
    }
    // The reason belonged to the page that goes.
    if (m_sessionState == QLatin1String("offline") && state == QLatin1String("signed-in")) {
        setLastError(QString());
    }

    // A call outlives no session: the sign-in page that follows has no way back
    // to it, and its microphone would stay open.
    if (m_sessionState == QLatin1String("signed-in") && state != QLatin1String("signed-in")) {
        m_calls->leave();
        // The relay password belongs to the session.
        m_calls->forgetRelays();
    }
    m_sessionState = state;
    m_userId = user;
    m_deviceId = device;

    // Only the state, never the identifiers: this ends up in the system
    // journal, which is not the place for a Matrix ID or a device ID.
    qInfo("xmatic: session state: %s", qPrintable(m_sessionState));

    // A sign-out dropped the core's call policy; the first sync must not run without it.
    if (m_sessionState == QLatin1String("signed-in")) {
        pushCallPolicy();
    }
    // Relay credentials are short-lived, only useful once signed in, and only for classic calls.
    if (m_sessionState == QLatin1String("signed-in") && m_settings && m_settings->classicCalls()) {
        send(QStringLiteral("call.turnServers"));
    }

    // A login creates the stores and their marker, a sign-out deletes them.
    // Both change the answer and neither sends a diff.
    refreshStorageStatus();

    emit sessionChanged();
}

QString MatrixBridge::previewLine(const QString &kind, const QString &text)
{
    if (kind == QLatin1String("text")) {
        return text;
    }
    if (kind == QLatin1String("emote")) {
        return text;
    }
    if (kind == QLatin1String("image")) {
        return tr("Picture");
    }
    if (kind == QLatin1String("video")) {
        return tr("Video");
    }
    if (kind == QLatin1String("audio")) {
        return tr("Voice message");
    }
    if (kind == QLatin1String("file")) {
        return tr("File");
    }
    if (kind == QLatin1String("location")) {
        return tr("Location");
    }
    if (kind == QLatin1String("poll")) {
        return text.isEmpty() ? tr("Poll") : tr("Poll: %1").arg(text);
    }
    if (kind == QLatin1String("encrypted")) {
        return tr("Encrypted message");
    }
    if (kind == QLatin1String("invite")) {
        return tr("Invitation");
    }
    return text;
}

void MatrixBridge::clearErrorLog()
{
    if (m_errorLog.isEmpty()) {
        return;
    }
    m_errorLog.clear();
    emit errorLogChanged();
}

void MatrixBridge::noteError(const QString &command, const QString &message)
{
    if (message.isEmpty()) {
        return;
    }
    QVariantMap entry;
    // The time of day only. A date would be one more thing to read on a
    // narrow row, and everything here happened in this run of the app.
    entry.insert(QStringLiteral("time"),
                 QTime::currentTime().toString(QStringLiteral("HH:mm:ss")));
    entry.insert(QStringLiteral("command"), command);
    entry.insert(QStringLiteral("message"), message);
    // Newest first: a log is read from the top, and the interesting entry is
    // the one that just happened.
    m_errorLog.prepend(entry);
    while (m_errorLog.size() > ErrorLogSize) {
        m_errorLog.removeLast();
    }
    emit errorLogChanged();
}

void MatrixBridge::setLastError(const QString &message)
{
    if (m_lastError == message) {
        return;
    }
    m_lastError = message;
    emit lastErrorChanged();
}

void MatrixBridge::setTimelineAtEnd(bool atEnd)
{
    if (m_timelineAtEnd == atEnd) {
        return;
    }
    m_timelineAtEnd = atEnd;
    emit timelineAtEndChanged();
}

void MatrixBridge::setTimelineAtStart(bool atStart)
{
    if (m_timelineAtStart == atStart) {
        return;
    }
    m_timelineAtStart = atStart;
    emit timelineAtStartChanged();
}

void MatrixBridge::setTimelineReady(bool ready)
{
    if (m_timelineReady == ready) {
        return;
    }
    m_timelineReady = ready;
    emit timelineReadyChanged();
}

void MatrixBridge::setLoginRunning(bool running)
{
    if (m_loginRunning == running) {
        return;
    }
    m_loginRunning = running;
    emit busyChanged();
}

/// Banner for a push in the running app; whether the sync said it is asked before.
void MatrixBridge::announcePush(const QVariantMap &notification, bool audible)
{
    const QString roomId = notification.value(QStringLiteral("roomId")).toString();
    if (roomId.isEmpty() || m_quietRooms.contains(roomId)) {
        return;
    }
    const bool onScreen = !m_visibleRoomId.isEmpty() && roomId == m_visibleRoomId
            && QGuiApplication::applicationState() == Qt::ApplicationActive;
    if (onScreen) {
        return;
    }
    // A sync banner waiting for the same message's text is this one.
    const auto waiting = m_pendingBanners.constFind(roomId);
    const qint64 timestamp = qint64(notification.value(QStringLiteral("timestamp")).toDouble());
    if (waiting != m_pendingBanners.constEnd() && qint64(waiting->timestamp) <= timestamp) {
        m_pendingBanners.remove(roomId);
    }
    const bool mention = notification.value(QStringLiteral("mention")).toBool();
    emit roomActivity(roomId,
                      notification.value(QStringLiteral("roomName")).toString(),
                      qMax(1, m_notified.value(roomId)),
                      mention ? 1 : 0,
                      notification.value(QStringLiteral("previewKind")).toString(),
                      notification.value(QStringLiteral("previewText")).toString(),
                      notification.value(QStringLiteral("sender")).toString(),
                      audible);
}

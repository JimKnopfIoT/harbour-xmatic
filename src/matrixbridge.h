#ifndef MATRIXBRIDGE_H
#define MATRIXBRIDGE_H

#include <QElapsedTimer>
#include <QHash>
#include <QPair>
#include <QJsonArray>
#include <QJsonObject>
#include <QStandardPaths>
#include <QObject>
#include <QTimer>
#include <QVariantList>
#include <QVariant>
#include <QVariantMap>
#include <QSet>
#include <QString>

#include "roomlistmodel.h"
#include "roomsortmodel.h"
#include "directorymodel.h"
#include "membermodel.h"
#include "mentions.h"
#include "searchmodel.h"
#include "callengine.h"
#include "linkpreviews.h"
#include "pollactions.h"
#include "qrlink.h"
#include "reportactions.h"
#include "invitations.h"
#include "joinactions.h"
#include "inviteblock.h"
#include "serverblock.h"
#include "pushactions.h"
#include "sendqueueactions.h"
#include "locationactions.h"
#include "camerashots.h"
#include "roomsettings.h"
#include "banlist.h"
#include "leftrooms.h"
#include "pushrules.h"
#include "crosssigning.h"
#include "roomkeyactions.h"
#include "deviceactions.h"
#include "draftstore.h"
#include "roomadminactions.h"
#include "identityresetactions.h"
#include "spacemarkers.h"
#include "voicetranscripts.h"
#include "voicerecorder.h"
#include "timelinemodel.h"
#include "secretskeeper.h"
#include "xmatic_core.h"

/// The single point of contact between QML and the Rust core. Commands as
/// JSON with a running id; replies arrive on a worker thread and are re-posted.
class AppSettings;
class EmojiStore;

class MatrixBridge : public QObject
{
    Q_OBJECT

    Q_PROPERTY(QString coreVersion READ coreVersion CONSTANT)
    Q_PROPERTY(QString emojiDirectory READ emojiDirectory CONSTANT)
    Q_PROPERTY(int emojiRevision READ emojiRevision NOTIFY emojiRevisionChanged)
    Q_PROPERTY(QStringList allowedCallers READ allowedCallers NOTIFY privateListsChanged)
    /// Whether the encrypted lists could be read at all. False means no key yet,
    /// and an empty list then says nothing about what is in the file.
    Q_PROPERTY(bool privateListsReadable READ privateListsReadable NOTIFY privateListsChanged)
    Q_PROPERTY(QString sessionState READ sessionState NOTIFY sessionChanged)
    Q_PROPERTY(QString syncState READ syncState NOTIFY syncStateChanged)
    /// False when the homeserver does not advertise this app's sync. "Offline"
    /// then means "cannot work with this server", not "no network".
    Q_PROPERTY(bool serverSupported READ serverSupported NOTIFY serverSupportedChanged)
    /// True while a row the store cannot decode is stopping the sync and the
    /// automatic repair has not cleared it. "Offline" then never ends by itself.
    Q_PROPERTY(bool storageDamaged READ storageDamaged NOTIFY storageDamagedChanged)
    /// Rooms the *server* counts, -1 until a sync answers. The window starts at
    /// twenty, so "fewer rooms than I have" has two causes; this tells them apart.
    Q_PROPERTY(int roomTotal READ roomTotal NOTIFY roomTotalChanged)
    /// Rooms the server says the account is in, -1 unknown. Above `roomTotal`, its
    /// sliding sync leaves rooms out.
    Q_PROPERTY(int joinedRoomTotal READ joinedRoomTotal NOTIFY roomTotalChanged)
    /// Rooms on this device the server's list counts too; below `roomTotal` while the sync grows.
    Q_PROPERTY(int knownRoomTotal READ knownRoomTotal NOTIFY roomTotalChanged)
    /// Joined rooms the sync has brought to this device, -1 unknown. Set against
    /// `joinedRoomTotal` once the window is complete.
    Q_PROPERTY(int syncedJoinedTotal READ syncedJoinedTotal NOTIFY roomTotalChanged)
    /// The chat list has rooms outside its loaded pages that a page can bring.
    Q_PROPERTY(bool roomListHasMore READ roomListHasMore NOTIFY roomTotalChanged)
    Q_PROPERTY(QString userId READ userId NOTIFY sessionChanged)
    Q_PROPERTY(QString deviceId READ deviceId NOTIFY sessionChanged)
    Q_PROPERTY(bool ready READ ready CONSTANT)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(bool loginRunning READ loginRunning NOTIFY busyChanged)
    /// A command of this app's encryption half is in flight. Separate from `busy`:
    /// a picture stuck in a retry greyed out the verify buttons for a minute.
    Q_PROPERTY(bool encryptionBusy READ encryptionBusy NOTIFY busyChanged)
    Q_PROPERTY(bool paginating READ paginating NOTIFY paginatingChanged)
    /// A direct chat is being looked up or created; a second tap would make a second room.
    Q_PROPERTY(bool startingDirectChat READ startingDirectChat NOTIFY startingDirectChatChanged)
    Q_PROPERTY(QObject *searchResults READ searchResults CONSTANT)
    /// Its own flag for the reason `paginating` is one: on the global `busy` the
    /// search box greyed out whenever anything else waited on a slow server.
    Q_PROPERTY(bool searching READ searching NOTIFY searchingChanged)
    /// Whether the last page came back full, so there may be another one.
    Q_PROPERTY(bool searchHasMore READ searchHasMore NOTIFY searchHasMoreChanged)
    /// True while the room's stored messages are being folded into the index.
    Q_PROPERTY(bool indexing READ indexing NOTIFY indexingChanged)
    Q_PROPERTY(QString lastError READ lastError NOTIFY lastErrorChanged)
    /// What a profile picture may weigh, for the callers that fetch one
    /// under their own key. From the core, not a second copy.
    Q_PROPERTY(qint64 maximumAvatarBytes READ maximumAvatarBytes CONSTANT)
    /// Everything that failed in this run, newest first: `time`, `command`,
    /// `message`. `lastError` is one string and the next failure overwrites it.
    Q_PROPERTY(QVariantList errorLog READ errorLog NOTIFY errorLogChanged)
    /// UnifiedPush on this device. See src/pushactions.cpp.
    Q_PROPERTY(QObject *push READ push CONSTANT)
    Q_PROPERTY(QObject *rooms READ rooms CONSTANT)
    // Forwarded from the room list so the cover, which only sees the bridge,
    // can show "rooms with news / messages" without touching a model.
    Q_PROPERTY(int unreadRooms READ unreadRooms NOTIFY unreadTotalsChanged)
    Q_PROPERTY(int unreadMessages READ unreadMessages NOTIFY unreadTotalsChanged)
    Q_PROPERTY(bool unreadCapped READ unreadCapped NOTIFY unreadTotalsChanged)
    Q_PROPERTY(QObject *spaces READ spaces CONSTANT)
    Q_PROPERTY(QObject *spaceRooms READ spaceRooms CONSTANT)
    Q_PROPERTY(QObject *spaceMarkers READ spaceMarkers CONSTANT)
    /// Whether a notification may carry the message itself. Off by default: the
    /// banner also lands on the lock screen.
    Q_PROPERTY(int spaceCounts READ spaceCounts NOTIFY spaceCountsChanged)
    Q_PROPERTY(QObject *timeline READ timeline CONSTANT)
    Q_PROPERTY(QObject *threadTimeline READ threadTimeline CONSTANT)
    Q_PROPERTY(QObject *recorder READ recorder CONSTANT)
    Q_PROPERTY(QObject *calls READ calls CONSTANT)
    Q_PROPERTY(QObject *polls READ polls CONSTANT)
    /// Linking devices by QR code; see src/qrlink.h.
    Q_PROPERTY(QObject *qrLink READ qrLink CONSTANT)
    Q_PROPERTY(QObject *sendQueue READ sendQueue CONSTANT)
    /// Empty for live, "pinned", or the event id of a slice.
    Q_PROPERTY(QString timelineFocus READ timelineFocus NOTIFY timelineFocusChanged)
    Q_PROPERTY(QObject *locations READ locations CONSTANT)
    Q_PROPERTY(QObject *cameraShots READ cameraShots CONSTANT)
    Q_PROPERTY(QObject *linkPreviews READ linkPreviews CONSTANT)
    Q_PROPERTY(QObject *roomSettings READ roomSettings CONSTANT)
    Q_PROPERTY(QObject *leftRooms READ leftRooms CONSTANT)
    Q_PROPERTY(QObject *bans READ bans CONSTANT)
    Q_PROPERTY(QObject *pushRules READ pushRules CONSTANT)
    Q_PROPERTY(QObject *crossSigning READ crossSigning CONSTANT)
    Q_PROPERTY(QObject *roomKeys READ roomKeys CONSTANT)
    Q_PROPERTY(QObject *devices READ devices CONSTANT)
    Q_PROPERTY(QObject *drafts READ drafts CONSTANT)
    Q_PROPERTY(QObject *roomAdmin READ roomAdmin CONSTANT)
    Q_PROPERTY(QObject *reports READ reports CONSTANT)
    Q_PROPERTY(QObject *joins READ joins CONSTANT)
    Q_PROPERTY(QObject *invitations READ invitations CONSTANT)
    Q_PROPERTY(QObject *inviteBlock READ inviteBlock CONSTANT)
    Q_PROPERTY(QObject *blockedServers READ blockedServers CONSTANT)
    Q_PROPERTY(QObject *identityReset READ identityReset CONSTANT)
    Q_PROPERTY(QObject *mentions READ mentions CONSTANT)
    Q_PROPERTY(QObject *transcripts READ transcripts CONSTANT)
    Q_PROPERTY(QString openRoomId READ openRoomId NOTIFY openRoomChanged)
    Q_PROPERTY(QStringList pinnedEventIds READ pinnedEventIds NOTIFY pinnedChanged)
    Q_PROPERTY(QString pinnedPreview READ pinnedPreview NOTIFY pinnedChanged)
    Q_PROPERTY(bool roomReplaced READ roomReplaced NOTIFY tombstoneChanged)
    Q_PROPERTY(QString replacementReason READ replacementReason NOTIFY tombstoneChanged)
    Q_PROPERTY(bool replacementJoined READ replacementJoined NOTIFY tombstoneChanged)
    Q_PROPERTY(bool timelineAtStart READ timelineAtStart NOTIFY timelineAtStartChanged)
    /// A slice that has paged forward to the live edge; always true for live.
    Q_PROPERTY(bool timelineAtEnd READ timelineAtEnd NOTIFY timelineAtEndChanged)
    Q_PROPERTY(bool timelineReady READ timelineReady NOTIFY timelineReadyChanged)
    Q_PROPERTY(QString verificationState READ verificationState NOTIFY verificationChanged)
    Q_PROPERTY(QString verificationUser READ verificationUser NOTIFY verificationChanged)
    Q_PROPERTY(bool verificationIsSelf READ verificationIsSelf NOTIFY verificationChanged)
    Q_PROPERTY(bool verificationWeStarted READ verificationWeStarted NOTIFY verificationChanged)
    Q_PROPERTY(QVariantList verificationEmoji READ verificationEmoji NOTIFY verificationChanged)
    Q_PROPERTY(QVariantMap encryptionStatus READ encryptionStatus NOTIFY encryptionChanged)
    /// What the app's files amount to: `encrypted`, `storeEncrypted`,
    /// `sessionEncrypted`, `keyAvailable`, `canEncrypt`. Needs no session.
    Q_PROPERTY(QVariantMap storageStatus READ storageStatus NOTIFY storageChanged)
    /// Whether this system has the secrets daemon at all. False means no retry
    /// helps - "the system cannot do this" against "not right now".
    Q_PROPERTY(bool secretsDaemonPresent READ secretsDaemonPresent NOTIFY storageChanged)
    /// True while a store must not be created: nothing on the device yet and no
    /// key to be had. The UI shows what to install, and there is no way past it.
    Q_PROPERTY(bool storageBlocked READ storageBlocked NOTIFY storageChanged)
    /// secretsd's own reason for the last failed attempt, for the page that
    /// explains it. Empty where nothing failed; never carries key material.
    Q_PROPERTY(QString storeKeyReason READ storeKeyReason NOTIFY storageChanged)
    /// Whether this device's browser can finish an OAuth sign-in. False on
    /// Sailfish 4, whose Gecko loops back to the MAS form.
    Q_PROPERTY(bool browserLoginReliable READ browserLoginReliable CONSTANT)
    /// Between a recovery key being accepted and the state settling. Without it a
    /// line stays orange long enough that testers paste the key twice.
    Q_PROPERTY(bool recoverySettling READ recoverySettling NOTIFY encryptionChanged)
    /// What the user may do in the open room: `pin`, `invite`, `redactOthers`,
    /// `topic`, `name`, `avatar`. A missing entry is "not answered yet", so menus
    /// show; `redactOthers`, which gates deleting someone else's message, is read strictly.
    Q_PROPERTY(QVariantMap roomPermissions READ roomPermissions NOTIFY roomPermissionsChanged)
    /// The other person in the open room where it is an encrypted two-party chat.
    /// The one place where a person to verify is already on screen.
    Q_PROPERTY(QString roomDirectPeer READ roomDirectPeer NOTIFY roomPermissionsChanged)
    /// A direct chat by the rule a native call is placed by, encrypted or not.
    Q_PROPERTY(bool roomDirect READ roomDirect NOTIFY roomPermissionsChanged)
    Q_PROPERTY(QString profileName READ profileName NOTIFY profileChanged)
    Q_PROPERTY(QString profileAvatar READ profileAvatar NOTIFY profileChanged)
    Q_PROPERTY(QObject *directory READ directory CONSTANT)
    Q_PROPERTY(bool directoryAtEnd READ directoryAtEnd NOTIFY directoryStateChanged)
    Q_PROPERTY(QObject *members READ members CONSTANT)
    /// Whose members the model holds; a list page of another room shows none of them.
    Q_PROPERTY(QString membersRoomId READ membersRoomId NOTIFY membersRoomChanged)

public:
    /// `storeKey` carries the base64 key and how the attempt ended: the key goes
    /// into the core's config, the state decides what the UI may offer.
    explicit MatrixBridge(const QString &dataDirectory,
                          const QString &cacheDirectory,
                          const StoreKeyResult &storeKey,
                          AppSettings *settings,
                          QObject *parent = nullptr);
    ~MatrixBridge() override;

    QString coreVersion() const { return m_coreVersion; }

    /// Where a user may put emoji images. Named on the appearance page so it
    /// can be found without guessing.
    QString emojiDirectory() const;

    /// The image for a reaction, or empty. Name derived from the code points, not
    /// from the directory; .svg and .png only, nothing past 64 KB.
    Q_INVOKABLE QString emojiSource(const QString &key) const;
    QString sessionState() const { return m_sessionState; }

    /// One of "idle", "running", "offline", "terminated", "error". "offline"
    /// means the core noticed the network is gone and reconnects on its own.
    QString syncState() const { return m_syncState; }
    bool serverSupported() const { return m_serverSupported; }
    bool storageDamaged() const { return m_storageDamaged; }
    int roomTotal() const { return m_roomTotal; }
    int joinedRoomTotal() const { return m_joinedRoomTotal; }
    int knownRoomTotal() const { return m_knownRoomTotal; }
    int syncedJoinedTotal() const { return m_syncedJoinedTotal; }
    bool roomListHasMore() const { return m_roomListHasMore; }
    QString userId() const { return m_userId; }
    QString deviceId() const { return m_deviceId; }
    bool ready() const { return m_core != nullptr; }
    bool busy() const { return !m_pending.isEmpty() || m_loginRunning; }
    /// Whether a sign-in is under way. Its own flag, like `paginating`: `busy`
    /// is any command, and a slow unrelated one greyed the login page out.
    bool loginRunning() const { return m_loginRunning; }
    bool encryptionBusy() const;

    /// A request for older messages is in flight. Separate from `busy`, which an
    /// avatar thumbnail also sets - that made the timeline controls dead.
    bool paginating() const { return m_paginateId != 0; }
    QString membersRoomId() const { return m_membersRoomId; }
    bool startingDirectChat() const { return m_directChatId != 0; }
    QObject *searchResults() { return &m_searchResults; }
    bool searching() const { return m_searchRequest != 0; }
    bool searchHasMore() const { return m_searchHasMore; }
    bool indexing() const { return m_indexRequest != 0; }
    QString lastError() const { return m_lastError; }
    QVariantList errorLog() const { return m_errorLog; }
    QObject *push() { return m_push; }
    PushActions *pushActions() { return m_push; }

    /// One banner line from a preview's kind and text, worded as `harbour-xmatic.qml`
    /// does it. Here as well because the woken process has no QML.
    static QString previewLine(const QString &kind, const QString &text);

    /// Empties the log. The entries are this run's only copy; nothing is
    /// written to disk.
    Q_INVOKABLE void clearErrorLog();
    // The UI sees the grouped view (favourites up, low priority down); the
    // core still drives the flat source underneath.
    QObject *rooms() { return &m_roomsSorted; }
    int unreadRooms() const { return m_rooms.unreadRooms(); }
    int unreadMessages() const { return m_rooms.unreadMessages(); }
    bool unreadCapped() const { return m_rooms.unreadCapped(); }
    QObject *spaces() { return &m_spacesSorted; }
    QObject *spaceRooms() { return &m_spaceRooms; }
    QObject *spaceMarkers() { return m_spaceMarkers; }
    int spaceCounts() const { return m_spaceCountsRevision; }
    QObject *timeline() { return &m_timeline; }
    QObject *threadTimeline() { return &m_threadTimeline; }
    QObject *recorder() { return m_recorder; }
    QObject *calls() { return m_calls; }
    QObject *polls() { return m_polls; }
    QObject *qrLink() { return m_qrLink; }
    QObject *sendQueue() { return m_sendQueue; }
    QString timelineFocus() const { return m_timelineFocus; }
    QObject *locations() { return m_locations; }
    QObject *cameraShots() { return m_cameraShots; }
    QObject *linkPreviews() { return m_linkPreviews; }
    QObject *roomSettings() { return m_roomSettings; }
    QObject *leftRooms() { return m_leftRooms; }
    QObject *bans() { return m_bans; }
    QObject *pushRules() { return m_pushRules; }
    QObject *crossSigning() { return m_crossSigning; }
    QObject *roomKeys() { return m_roomKeys; }
    QObject *devices() { return m_devices; }
    QObject *drafts() { return m_drafts; }
    QObject *roomAdmin() { return m_roomAdmin; }
    QObject *reports() { return m_reports; }
    QObject *joins() { return m_joins; }
    QObject *invitations() { return m_invitations; }
    QObject *inviteBlock() { return m_inviteBlock; }
    QObject *blockedServers() { return m_blockedServers; }
    QObject *identityReset() { return m_identityReset; }
    QObject *mentions() { return m_mentions; }
    QObject *transcripts() { return m_transcripts; }
    QString openRoomId() const { return m_openRoomId; }

    /// Event ids of the open room's pinned messages, for the banner and the
    /// per-row markers.
    QStringList pinnedEventIds() const { return m_pinnedEventIds; }

    /// Body of the newest pinned message; empty when there is nothing usable.
    QString pinnedPreview() const { return m_pinnedPreview; }

    /// Whether the open room was upgraded away. Such a room keeps its history but
    /// takes no new messages, which is invisible without saying so.
    bool roomReplaced() const { return !m_successorRoomId.isEmpty(); }

    /// The reason the tombstone gives, if any. Free text written by whoever
    /// upgraded the room.
    QString replacementReason() const { return m_replacementReason; }

    /// Whether the replacement room is one this account already joined — then
    /// following the upgrade is navigation, not a join.
    bool replacementJoined() const { return m_replacementJoined; }
    bool timelineAtStart() const { return m_timelineAtStart; }
    bool timelineAtEnd() const { return m_timelineAtEnd; }

    /// False between asking for a room's timeline and its first batch.
    bool timelineReady() const { return m_timelineReady; }

    /// One of "none", "requested", "comparing", "done", "cancelled".
    QString verificationState() const { return m_verificationState; }
    QString verificationUser() const { return m_verificationUser; }
    bool verificationIsSelf() const { return m_verificationIsSelf; }

    /// True when this side asked for the verification — it then waits for the
    /// other side to accept instead of offering accept/decline itself.
    bool verificationWeStarted() const { return m_verificationWeStarted; }
    QVariantList verificationEmoji() const { return m_verificationEmoji; }

    /// Members: recovery, backup, backupEnabled, backupOnServer, crossSigned.
    QVariantMap encryptionStatus() const { return m_encryptionStatus; }
    QVariantMap storageStatus() const { return m_storageStatus; }
    QVariantMap roomPermissions() const { return m_roomPermissions; }
    QString roomDirectPeer() const { return m_roomDirectPeer; }
    bool roomDirect() const { return m_roomDirect; }

    QString profileName() const { return m_profileName; }
    QString profileAvatar() const { return m_profileAvatar; }
    QObject *directory() { return &m_directory; }
    bool directoryAtEnd() const { return m_directoryAtEnd; }
    QObject *members() { return &m_members; }

    /// Looks for a persisted session and signs in with it if there is one.
    Q_INVOKABLE void restoreSession();

    /// Asks the secrets storage for the key again - the system may show its unlock
    /// dialog - and retries the restore. Never touches the stored data.
    Q_INVOKABLE void retryUnlock();

    /// Drops the stored rooms and messages and restores again, for a store that
    /// could not be read back. Session and encryption keys stay.
    Q_INVOKABLE void rebuildLocalData();

    /// Asks the secrets storage again from the blocked page. No session to restore
    /// yet: this only updates what the app knows, so the gate can open.
    Q_INVOKABLE void retryStoreKey();

    /// The secrets service's own state, for the help page. Never interactive.
    Q_INVOKABLE QVariantMap secretsDiagnosis() const;

    bool secretsDaemonPresent() const { return m_secretsDaemonPresent; }
    bool browserLoginReliable() const;
    bool recoverySettling() const { return m_recoverySettling; }
    bool storageBlocked() const;
    QString storeKeyReason() const { return m_storeKeyReason; }

    /// Begins the browser login against `homeserver` - server name or URL. Where
    /// the server offers only a password sign-in, passwordLoginNeeded() answers.
    Q_INVOKABLE void startLogin(const QString &homeserver);

    /// Signs in with username and password after passwordLoginNeeded(). Passed
    /// straight to the core, buffer wiped; never stored, never logged.
    Q_INVOKABLE void startPasswordLogin(const QString &homeserver,
                                        const QString &user,
                                        const QString &password);

    /// Begins the device-code login: deviceCodeReady() carries URL and code, and
    /// the sign-in happens in a browser on another device.
    Q_INVOKABLE void startDeviceCodeLogin(const QString &homeserver);

    /// Signs this device in from one already signed in (MSC4108): shows a QR code,
    /// or uses `scanned` (from qrLink.scanned); progress on qrLink.progress.
    Q_INVOKABLE void startQrLogin(const QString &homeserver, const QString &scanned = QString());

    /// Asks where an account can be created on `homeserver`; the answer
    /// arrives as registrationUrlReady().
    Q_INVOKABLE void requestRegistrationUrl(const QString &homeserver);

    /// Cancels a login that is waiting for the browser.
    Q_INVOKABLE void abortLogin();

    /// Ends the session and forgets the stored credentials.
    Q_INVOKABLE void logout();

    /// Starts syncing and streaming the room list.
    Q_INVOKABLE void startRoomList();

    /// Narrows the room list; an empty pattern shows everything again.
    Q_INVOKABLE void setRoomFilter(const QString &pattern);

    /// Asks for one more page of rooms. The list holds one page and grows only on
    /// request; harmless once everything is loaded.
    Q_INVOKABLE void loadMoreRooms();

    /// Whether the unread counts include messages that notify nobody (this device).
    /// "all", "notifying" or "none", as the behaviour setting names it.
    void setUnreadCount(const QString &count);
    /// Tells the core how the chat list is sorted: any order but recency needs
    /// every room loaded, not the first pages.
    void setRoomOrder(bool byName, bool unreadFirst);

    /// Starts streaming the joined spaces into the `spaces` model.
    Q_INVOKABLE void startSpaces();

    /// Stops streaming the space list.
    Q_INVOKABLE void stopSpaces();

    /// Streams one space's rooms into the `spaceRooms` model. Only one space
    /// is open at a time; opening another replaces it.
    Q_INVOKABLE void openSpace(const QString &roomId);

    /// Stops streaming the open space's rooms.
    Q_INVOKABLE void closeSpace();

    /// Creates a new, empty space with the given name.
    Q_INVOKABLE void createSpace(const QString &name);

    /// Leaves a space and forgets it — how a space is "deleted" client-side.
    Q_INVOKABLE void leaveSpace(const QString &roomId);

    /// Adds a room to a space.
    Q_INVOKABLE void addRoomToSpace(const QString &spaceId, const QString &roomId);

    /// Moves a room from one space to another: added to the target first, so a
    /// failure cannot leave the room in neither space.
    Q_INVOKABLE void moveRoomToSpace(const QString &fromSpaceId,
                                     const QString &toSpaceId,
                                     const QString &roomId);

    /// Removes a room from a space.
    Q_INVOKABLE void removeRoomFromSpace(const QString &spaceId, const QString &roomId);

    /// The badge for a space: "(messages)", "(subspaces/messages)", or empty.
    /// Recomputed as unread counts change.
    Q_INVOKABLE QString spaceBadge(const QString &spaceId) const;

    /// Whether a room is an invitation, for the ways into a room that carry no
    /// membership of their own - a notification above all.
    Q_INVOKABLE bool roomInvited(const QString &roomId) const;

    /// Opens a room's timeline, one at a time. `focus`: empty for live, "pinned",
    /// or an event id to show the history around it.
    Q_INVOKABLE void openRoom(const QString &roomId, const QString &focus = QString());

    /// Pins a message of the open room, or unpins it.
    Q_INVOKABLE void pinMessage(const QString &eventId, bool pin);

    /// Asks for everything the room-info page shows; the answer arrives as
    /// `roomInfoReady`. Read from local state, so it comes back at once.
    Q_INVOKABLE void loadRoomInfo(const QString &roomId);

    /// Mutes a room's notifications, or returns it to the default.
    Q_INVOKABLE void setRoomMuted(const QString &roomId, bool muted);
    /// "default", "all", "mentions" or "mute" — the per-room override on the
    /// account's push rules, so it holds in every client.
    Q_INVOKABLE void setRoomNotifyMode(const QString &roomId, const QString &mode);

    /// Marks a room as a favourite, or clears the tag. Clears low priority.
    Q_INVOKABLE void setRoomFavourite(const QString &roomId, bool favourite);

    /// Marks a room as low priority, or clears the tag. Clears favourite. Low
    /// priority also stops the room from raising notifications.
    Q_INVOKABLE void setRoomLowPriority(const QString &roomId, bool lowPriority);

    /// Asks the core which recipients of an encrypted room still have
    /// unverified devices. The answer comes back as `recipientsChecked`.
    Q_INVOKABLE void checkRecipients(const QString &roomId);

    /// Marks a room read from the chat list, without opening it.
    Q_INVOKABLE void markRoomRead(const QString &roomId);
    Q_INVOKABLE void markRoomUnread(const QString &roomId);

    /// Asks which room an address means and whether this account is in it.
    /// Resolving only: a tapped link must never join anything.
    /// `local`: a link from another app, resolved without asking any server.
    Q_INVOKABLE void resolveRoom(const QString &address, bool local = false);

    /// Turns on end-to-end encryption in a room; there is no way back, so the
    /// UI asks first.
    Q_INVOKABLE void enableEncryption(const QString &roomId);

    /// Asks for the account's display name and avatar; the answer lands in
    /// profileName / profileAvatar.
    Q_INVOKABLE void fetchProfile();

    /// Changes the display name. An empty name removes it.
    Q_INVOKABLE void setDisplayName(const QString &name);

    /// Uploads a picture and makes it the account's avatar.
    Q_INVOKABLE void setAvatarFile(const QString &path);

    /// Searches a public directory, results stream into `directory`. Empty pattern
    /// lists the popular rooms, empty server means the own homeserver.
    Q_INVOKABLE void searchDirectory(const QString &pattern,
                                     const QString &server = QString());

    /// Loads the next page of the current directory search.
    Q_INVOKABLE void directoryLoadMore();

    /// Drops the directory search and empties the model.
    Q_INVOKABLE void stopDirectory();

    /// Folds what is already stored for a room into its index. The SDK indexes on
    /// save, so history older than the index is invisible until this ran.
    Q_INVOKABLE void indexRoom(const QString &roomId);

    /// Searches one room's messages. Replaces whatever `searchResults` held;
    /// an empty query only clears it. Nothing leaves the device.
    Q_INVOKABLE void searchRoom(const QString &roomId, const QString &query);

    /// Appends the next page of the running search. Does nothing while one
    /// page is still in flight or when the last one was already short.
    Q_INVOKABLE void searchMore();

    /// Drops the results and forgets the query, for a page that is closing.
    Q_INVOKABLE void clearSearch();

    /// Loads a room's members into `members`. The list arrives as one reset.
    Q_INVOKABLE void loadMembers(const QString &roomId);

    /// Removes (kicks) a member from a room; the row disappears on success.
    Q_INVOKABLE void removeMember(const QString &roomId, const QString &userId);

    /// Asks for everything the member-profile page shows about one user in
    /// one room; the answer arrives as `memberProfileReady`.
    Q_INVOKABLE void loadMemberProfile(const QString &roomId, const QString &userId);

    /// Bans a member from a room — a kick that also blocks rejoining.
    Q_INVOKABLE void banMember(const QString &roomId, const QString &userId);

    /// Lifts a member's ban.
    Q_INVOKABLE void unbanMember(const QString &roomId, const QString &userId);

    /// Sets a member's power level: 0 member, 50 moderator, 100 admin.
    Q_INVOKABLE void setMemberPower(const QString &roomId, const QString &userId, int power);

    /// Ignores or unignores a user, account-wide.
    Q_INVOKABLE void setMemberIgnored(const QString &userId, bool ignored);

    /// Withdraws a verification after the other side's identity changed.
    Q_INVOKABLE void withdrawMemberVerification(const QString &userId);

    /// Asks for the account's ignored users; the answer arrives as
    /// `ignoredUsersReady`.
    Q_INVOKABLE void loadIgnoredUsers();

    /// Discards the room's outbound group session: the next message re-shares a
    /// fresh key. The remedy when the other side cannot read this device.
    Q_INVOKABLE void resetRoomKeys(const QString &roomId);

    /// Asks the server for a space's linked children, including rooms the
    /// user has not joined; the answer arrives as spaceHierarchyReady().
    Q_INVOKABLE void fetchSpaceHierarchy(const QString &spaceId);

    /// Closes the open timeline.
    Q_INVOKABLE void closeRoom();

    /// Which room is actually on screen, or empty. Not the open room: the core
    /// keeps one timeline alive after leaving, so that one is the last visited.
    Q_INVOKABLE void setVisibleRoom(const QString &roomId) { m_visibleRoomId = roomId; }

    /// Loads a page of older messages.
    Q_INVOKABLE void loadOlder();
    /// Loads a page of newer messages into a slice.
    Q_INVOKABLE void loadNewer();

    /// Opens one thread's timeline next to the room's; rows stream into
    /// `threadTimeline`. Another room open: that room first, the thread on its answer.
    Q_INVOKABLE void openThread(const QString &roomId, const QString &rootEventId);

    /// Closes the open thread and empties its model; a root names which.
    Q_INVOKABLE void closeThread(const QString &rootEventId = QString());

    /// Whether this thread is the one open, or opening.
    Q_INVOKABLE bool threadOpen(const QString &rootEventId) const;

    /// Sends a text message into this thread. False: not sent, nothing went out.
    Q_INVOKABLE bool sendThreadMessage(const QString &rootEventId, const QString &body,
                                       const QStringList &mentions = QStringList(),
                                       bool emote = false);

    /// Loads older events of this thread.
    Q_INVOKABLE void threadLoadOlder(const QString &rootEventId);

    /// Sends a plain text message to the open room.
    /// `emote` sends an action ("/me") instead of a text; so for the two others.
    Q_INVOKABLE void sendMessage(const QString &body,
                                 const QStringList &mentions = QStringList(),
                                 bool emote = false);

    /// Sends a read receipt for the open room.
    Q_INVOKABLE void markRead();

    /// The checked picture set, once it exists. Without one the app reads plain
    /// files, which is how a hand-copied set works - unchecked, and openly so.
    void setEmojiStore(EmojiStore *store);

    /// Bumped when the picture set changed. QML has to read it where it asks for a
    /// picture: `emojiSource` is a call, so nothing else re-triggers a binding.
    int emojiRevision() const { return m_emojiRevision; }

    /// The lists that name people. They live encrypted in the core; this is
    /// the copy the UI reads, refreshed from every answer.
    QStringList allowedCallers() const { return m_privateLists.value(QStringLiteral("callers")); }
    bool privateListsReadable() const { return m_privateListsReadable; }
    Q_INVOKABLE bool callerAllowed(const QString &userId) const;
    Q_INVOKABLE void allowCaller(const QString &userId);
    Q_INVOKABLE void forbidCaller(const QString &userId);

    /// Recipients the send warning is switched off for.
    Q_INVOKABLE bool recipientTrusted(const QString &userId) const;
    Q_INVOKABLE void trustRecipient(const QString &userId);
    Q_INVOKABLE int resetRecipientWarnings();

    /// Removes downloaded media and recordings: on the way out, once at start
    /// because a killed process never gets there, and on demand.
    Q_INVOKABLE void clearMediaCache();

    /// Whether a path from outside may be sent. Refuses this app's own
    /// directories - the session token and the crypto store live there.
    Q_INVOKABLE bool shareableFile(const QString &path) const;

    /// Asks for the room's matrix.to link. Answered by roomLinkReady().
    Q_INVOKABLE void loadRoomLink(const QString &roomId);

    /// Asks who has read up to this message. Answered by readersReady(); the
    /// rows carry only the count, names are fetched when they are wanted.
    Q_INVOKABLE void loadReaders(const QString &eventId, const QString &threadRoot = QString());

    /// Empties the last error. The field is global, and a page wants what happened
    /// there rather than what another command left behind.
    Q_INVOKABLE void clearLastError();

    /// Asks who reacted with this key; answered by reactorsReady(). The rows carry
    /// a count only, so the people are fetched on a long press.
    Q_INVOKABLE void loadReactors(const QString &eventId, const QString &key,
                                  const QString &threadRoot = QString());

    /// Creates a room from the options the page collected. A map because
    /// everything the server accepts only at creation belongs in it.
    Q_INVOKABLE void createRoom(const QVariantMap &options);

    /// Leaves a room and forgets it. On an invitation this declines it.
    Q_INVOKABLE void leaveRoom(const QString &roomId);

    /// Invites a user into a room.
    Q_INVOKABLE void inviteToRoom(const QString &roomId, const QString &userId);

    /// Opens, or creates, a direct chat with a user.
    /// `message` travels beside the invitation and is not encrypted.
    Q_INVOKABLE void startDirectChat(const QString &userId, const QString &message = QString());

    /// Asks a user to verify. An empty id means one's own other devices.
    Q_INVOKABLE void requestVerification(const QString &userId);

    /// Agrees to the verification request on screen.
    Q_INVOKABLE void acceptVerification();

    /// Confirms that the emoji match on both devices.
    Q_INVOKABLE void confirmVerification();

    /// Rejects the request or aborts the comparison.
    Q_INVOKABLE void cancelVerification();
    /// The emoji did not match. A different code on the wire from an ordinary
    /// cancel, and the only one that warns the other side.
    Q_INVOKABLE void reportVerificationMismatch();

    /// Forgets a finished verification so the page can close.
    Q_INVOKABLE void clearVerification();

    /// Asks the core for the state of key backup and recovery.
    Q_INVOKABLE void refreshEncryptionStatus();

    /// Unlocks the key backup with a recovery key or passphrase.
    Q_INVOKABLE void recoverKeys(const QString &key);

    /// Asks the core what the local files amount to; the answer lands in
    /// storageStatus().
    Q_INVOKABLE void refreshStorageStatus();

    /// Sets up key backup; the new recovery key arrives via recoveryKeyReady().
    Q_INVOKABLE void enableKeyBackup();

    /// Pulls one room's keys out of the backup.
    Q_INVOKABLE void fetchRoomKeys(const QString &roomId);

    /// Sends a reply to an earlier message.
    /// `threadRoot`, on this and the row actions below: the open thread's view.
    Q_INVOKABLE void replyToMessage(const QString &eventId, const QString &body,
                                    const QStringList &mentions = QStringList(),
                                    const QString &threadRoot = QString(),
                                    bool emote = false);

    /// Replaces the body of a message that was already sent. `mentions` are the
    /// ones picked while editing; the core keeps the original's that are still named.
    Q_INVOKABLE void editMessage(const QString &eventId, const QString &body,
                                 const QStringList &mentions = QStringList(),
                                 const QString &threadRoot = QString());

    /// Deletes a sent message, or discards one that never left: a send that failed
    /// for good has no event id and can only be named by its transaction id.
    Q_INVOKABLE void deleteMessage(const QString &eventId, const QString &txnId = QString(),
                                   const QString &threadRoot = QString());

    /// Puts a message the send queue parked back in line. Only for one that
    /// never reached the server.
    Q_INVOKABLE void retryMessage(const QString &txnId);

    /// Adds a reaction to a message, or takes ours back if it is already
    /// there. The key is the reaction itself - usually one emoji character.
    Q_INVOKABLE void toggleReaction(const QString &eventId, const QString &key,
                                    const QString &threadRoot = QString());

    /// Sends a file as an attachment; `caption` and `replyTo` may be empty and
    /// cannot be added later. `voiceDuration` above zero marks a voice message.
    /// `original` keeps a picture as it lies; without it, it is re-encoded
    /// towards a size a mobile line can carry. `mentions` are the caption's;
    /// `threadRoot` sends it into that thread, which must be the open one.
    Q_INVOKABLE void sendMedia(const QString &path, const QString &mimeType,
                               const QString &caption = QString(),
                               const QString &replyTo = QString(),
                               qint64 voiceDuration = 0,
                               bool original = false,
                               const QStringList &mentions = QStringList(),
                               const QString &threadRoot = QString());

    /// A draft too long for a bubble, sent as a text file. False where the file
    /// could not be written; the caller then sends it as a message.
    Q_INVOKABLE bool sendTextAsFile(const QString &text, const QString &replyTo = QString());

    /// Downloads an attachment, answered by mediaReady(key, path). `declaredSize`
    /// lets the core refuse an outsized file before it is held in memory whole.
    Q_INVOKABLE void requestMedia(const QString &key, const QVariant &source, bool thumbnail,
                                  qint64 declaredSize = 0, qint64 limitBytes = 0);

    /// The local path of an attachment that was already downloaded, or empty.
    qint64 maximumAvatarBytes() const { return MAX_AVATAR_BYTES; }

    Q_INVOKABLE QString mediaPath(const QString &key) const;

    /// Whether this file may be handed to an image decoder: not for an SVG or a
    /// header too large for memory. Such a file can still be saved and shared.
    Q_INVOKABLE bool mediaShowable(const QString &key) const { return !m_oversized.contains(key); }

    /// The only `file://` a received picture reaches an `Image` by: empty while
    /// unknown and for a file `mediaShowable` refuses (SVG, oversized).
    Q_INVOKABLE QString imageSource(const QString &key) const;
    /// The same gate for a file on this device: an SVG or a canvas past the
    /// decode budget is not drawn, whatever folder it came from.
    Q_INVOKABLE QString localImageSource(const QString &path) const;

    /// Downloads a profile picture, keyed by its address. Separate from
    /// requestMedia: a bare MXC address, and always wanted as a thumbnail.
    Q_INVOKABLE void requestAvatar(const QString &url);

    /// Fetches one picture reaction on the user's tap, answered by mediaReady.
    /// Refused while Privacy says no, and for anything but a plain MXC address.
    Q_INVOKABLE void requestReactionPicture(const QString &url);

    /// Sends a copy of a picture or a text to another room.
    Q_INVOKABLE void forwardToRoom(const QString &roomId,
                                   const QString &body,
                                   const QString &path,
                                   const QString &mimeType,
                                   bool original = true);

    /// The type of a file on disk, from name and content. A file handed over by
    /// another app carries none, and an attachment without one is not a picture.
    Q_INVOKABLE QString mimeTypeForPath(const QString &path) const;

    /// What a downloaded picture is, read from its header: `format`, `width`,
    /// `height`, `frames` and `mayAnimate`. The last one is the answer the
    /// viewer acts on — `AnimatedImage` bounds nothing itself.
    Q_INVOKABLE QVariantMap imageFactsForPath(const QString &path) const;

    /// The picture formats this device can animate, as media subtypes
    /// (`["gif"]` on this Qt). The conversation marks a picture from this, so
    /// the mark is not a promise the viewer cannot keep.
    Q_INVOKABLE QStringList animatableImageFormats() const;

    /// Copies a downloaded attachment into the user's picture folder.
    /// Returns the new path, or an empty string on failure.
    Q_INVOKABLE QString saveToPictures(const QString &path, const QString &suggestedName);

    /// Same, but into the download folder — for anything that is not a picture.
    Q_INVOKABLE QString saveToDownloads(const QString &path, const QString &suggestedName);

signals:
    void membersRoomChanged();
    void spaceCountsChanged();
    void unreadTotalsChanged();

    void sessionChanged();
    void syncStateChanged();
    void serverSupportedChanged();
    void storageDamagedChanged();
    void roomTotalChanged();
    void busyChanged();
    void paginatingChanged();
    void startingDirectChatChanged();
    void searchingChanged();
    void searchHasMoreChanged();
    void indexingChanged();
    /// The room's stored messages are in the index; `count` is how many were
    /// handed over. A search started before this is worth running again.
    void indexReady(int count);
    /// The search could not be run. The page says so instead of showing an
    /// empty result, which would read as "nothing found".
    void searchFailed(const QString &error);
    void lastErrorChanged();
    void errorLogChanged();
    void openRoomChanged();
    void timelineFocusChanged();
    void pinnedChanged();
    void tombstoneChanged();
    void timelineAtStartChanged();
    void timelineAtEndChanged();
    void timelineReadyChanged();
    void verificationChanged();
    void encryptionChanged();
    void profileChanged();
    void directoryStateChanged();

    /// A space's linked children as maps with id, name, topic, members,
    /// avatar, space and joined.
    void spaceHierarchyReady(const QString &spaceId, const QVariantList &rooms);

    /// The result of `checkRecipients`: joined recipients with unverified devices,
    /// as maps of userId, name and devices. Empty where there is nothing to warn.
    void recipientsChecked(const QString &roomId, const QVariantList &users);
    /// The question got no answer: nothing is known about the recipients.
    void recipientsCheckFailed(const QString &roomId);

    /// The freshly created recovery key. Shown once, never stored.
    void recoveryKeyReady(const QString &key);
    void storageChanged();
    /// A check from the blocked page finished; `available` says whether a key came
    /// out. Emitted even when nothing changed - a silent button looks broken.
    void storeKeyChecked(bool available);
    void roomPermissionsChanged();

    /// The open failed, so the room has nothing to wait for. Carries the
    /// scrubbed reason for the line under the placeholder.
    void timelineFailed(const QString &reason);
    /// A pagination came back. No row count on purpose: the rows arrive
    /// through the diff stream, regularly after this reply.
    void paginated();
    /// The same for a page of newer messages in a slice.
    void paginatedNewer();

    /// The timeline is ready, with where reading had stopped. `readReceipt` is the
    /// second guess: a marker can name an event this room has no row for.
    void timelineOpened(const QString &readMarker,
                        const QString &readReceipt,
                        bool rebuilt);

    /// A room address resolved: the room, and whether we are a member.
    /// `local`: the answer to a link from another app, which asked no server.
    void roomResolved(const QString &address, const QString &roomId, bool joined, bool local);
    /// That address could not be resolved; the message says why.
    void roomResolveFailed(const QString &address, const QString &message, bool local);

    /// An attachment finished downloading.
    void mediaReady(const QString &key, const QString &path);

    /// A direct chat is ready to be opened.
    /// `note` is empty or existing, noMessage, unconfirmed; `message` what was
    /// meant to travel along.
    void directChatReady(const QString &roomId, const QString &note, const QString &message);
    /// Not invited yet: `typed` is nobody's address, the suggestions are
    /// accounts that exist. Without a room it was to be a new chat, `message` going along.
    void addressDoubted(const QString &roomId, const QString &typed,
                        const QVariantList &suggestions, const QString &message);
    /// Only where a message was to travel along; the reason in a sentence.
    void directChatFailed(const QString &userId, const QString &message, const QString &error);

    /// A room's details for the info page: name, topic, alias, member counts,
    /// encryption, version, tags, predecessor and successor.
    void roomInfoReady(const QVariantMap &info);

    /// A member's profile, for the member-profile page.
    void memberProfileReady(const QVariantMap &profileData);
    /// Answer to loadRoomLink().
    void roomLinkReady(const QString &link);

    /// A media fetch that will not arrive - refused, failed or given up on.
    /// The row that asked stops waiting instead of spinning for good.
    /// `permanent`: asking again changes nothing (gone, refused, too large).
    void mediaFailed(const QString &key, bool permanent);

    /// Answer to loadReaders(): who has read up to that message.
    void readersReady(const QString &eventId, const QVariantList &readers);

    /// Answer to loadReactors(): who reacted with that key.
    void reactorsReady(const QString &eventId, const QString &key,
                       const QVariantList &reactors);
    void emojiRevisionChanged();
    void privateListsChanged();

    /// A moderation or ignore action succeeded; no diff follows, so the open
    /// profile page reloads on this.
    void memberChanged(const QString &changedUserId);

    /// The result of one member action, for pages that cannot re-read: the store
    /// only learns of the state event on a later sync.
    void memberActionDone(const QString &action, const QVariantMap &result);

    /// A member profile could not be read; the page needs a state of its own
    /// rather than a spinner that never stops.
    void memberProfileFailed(const QString &message);

    /// A thread could not be opened, paginated or posted to. Same reason:
    /// `lastError` is global, and the page must not sit on "loading". `unsent`: a refused post.
    void threadFailed(const QString &root, const QString &message, const QString &unsent);
    /// A page of the thread arrived; `atStart`: nothing older exists.
    void threadPaged(const QString &root, bool atStart);

    /// The account's ignored users, for the ignore list page.
    void ignoredUsersReady(const QStringList &users);

    /// A room was created and can be opened. Name and encryption state come
    /// back with it, so the room opens correctly before the first sync diff.
    void roomCreated(const QString &roomId, const QString &name, bool encrypted);

    /// Unread messages in a room that is not on screen. `previewKind` names the
    /// event's kind, `previewText` is set for text and emote only. `audible`:
    /// the matching push rule carries a sound.
    void roomActivity(const QString &roomId,
                      const QString &roomName,
                      int unread,
                      int mentions,
                      const QString &previewKind,
                      const QString &previewText,
                      const QString &previewSender,
                      bool audible);

    /// The URL that has to be opened in the browser to continue a login.
    void loginUrlReady(const QString &url);

    /// The homeserver has no OAuth and signs in with the classic password
    /// flow; the login page has to show the username and password form.
    void passwordLoginNeeded();

    /// A device-code login started: show `url` and `code`; the core keeps
    /// waiting until the user approves on another device.
    void deviceCodeReady(const QString &url, const QString &code);

    /// The sign-up page of the chosen homeserver.
    void registrationUrlReady(const QString &url);

    /// A login did not complete. `message` is safe to show.
    void loginFailed(const QString &message);

private slots:
    /// Receives one JSON message from the core, already back on the UI thread.
    void handleMessage(const QString &json);
    /// Says in the journal why a message did not go out, once per message.
    void reportSendFailures(const QJsonArray &operations);
    /// The two halves of an incoming message, each to its domain handler. A handler
    /// says whether the message was its own, so the chain stops at the first.
    void handleReply(const QJsonObject &message);
    void handleEvent(const QJsonObject &message);
    bool replyLogin(const QString &command, const QJsonObject &data);
    bool replyAccount(const QString &command, const QJsonObject &data);
    bool replyRoom(quint64 id, const QString &command, const QJsonObject &data);
    bool replyMember(quint64 id, const QString &command, const QJsonObject &data);
    bool replySearch(quint64 id, const QString &command, const QJsonObject &data);
    void sendSearchPage();
    bool replyTimeline(quint64 id, const QString &command, const QJsonObject &data);
    bool replyEncryption(const QString &command, const QJsonObject &data);
    bool replyCall(const QString &command, const QJsonObject &data);
    bool eventCall(const QString &name, const QJsonObject &data);
    bool eventVerification(const QString &name, const QJsonObject &data);
    bool eventTimeline(const QString &name, const QJsonObject &data);
    bool eventLists(const QString &name, const QJsonObject &data);
    bool eventSession(const QString &name, const QJsonObject &data);

    /// Names commands that have waited far too long, once each. For the journal:
    /// "the app does nothing" is not something a tester can report.
    void checkStalledCommands();

private:
    static void deliver(void *userData, const char *json);

    /// Runs the stall watch exactly while there is something to watch.
    void updateStallWatch();

    /// `wipePayload` overwrites the serialized command buffer after the core
    /// has taken its copy — for the one command that carries a password.
    quint64 send(const QString &command,
                 const QJsonObject &arguments = QJsonObject(),
                 bool wipePayload = false);
    /// `send` for a command with one secret field, which never passes through
    /// QJson; see src/secretpayload.h.
    quint64 sendSecret(const QString &command, const QJsonObject &arguments,
                       const char *field, const QString &secret);
    void applySession(const QJsonObject &data);
    /// Hands the privacy page's call rules to the core, which enforces them
    /// before anything rings.
    void pushCallPolicy();
    void reportNewMessages(const QJsonArray &operations);
    void updateSpaceChildren(const QJsonObject &spaces);
    void bumpSpaceCounts();
    QString saveInto(QStandardPaths::StandardLocation location,
                     const QString &path,
                     const QString &suggestedName);
    void setLastError(const QString &message);
    void closeBeforeLeaving(const QString &roomId);

    /// Appends to `errorLog`, oldest dropped past `ErrorLogSize`. Separate from
    /// `setLastError`: what to show now against what happened at all.
    void noteError(const QString &command, const QString &message);

    void setLoginRunning(bool running);
    void setTimelineAtStart(bool atStart);
    void setTimelineAtEnd(bool atEnd);
    QString metadataRefusal() const;
    /// A model's rows no longer match the diffs: the core sends the view anew.
    void requestResync(bool thread);
    /// The open room built anew in its current view, a slice included.
    void rebuildOpenTimeline(bool clear);
    /// The core could not resend the view: emptied and opened anew instead.
    void reopenOutOfStep(bool thread, quint64 generation);
    void setTimelineReady(bool ready);

    XmCore *m_core = nullptr;
    QString m_coreVersion;
    /// Where the session file and the stores live; the unlock retry asks
    /// the secrets keeper for the key against it.
    QString m_dataDirectory;
    /// What the last attempt at the store key produced. Re-measured by
    /// `retryStoreKey`, so the gate reflects the device as it is now.
    StoreKeyState m_storeKeyState = StoreKeyState::Unavailable;
    QString m_storeKeyReason;
    bool m_secretsDaemonPresent = false;
    /// Set when a recovery key was accepted, cleared when the state settles or the
    /// timer gives up: a claim of progress may not outlive the progress.
    bool m_recoverySettling = false;
    QTimer m_recoverySettleTimeout;
    QString m_cacheDirectory;
    /// Answers of emojiSource(), which QML asks once per chip per rebuild.
    mutable QHash<QString, QString> m_emojiSources;
    EmojiStore *m_emojiStore = nullptr;
    /// Mirror of the core's encrypted lists, by name.
    QHash<QString, QStringList> m_privateLists;
    /// Whether the encrypted file could be read. False means locked or
    /// damaged - the lists must not be written over in that state.
    bool m_privateListsReadable = false;
    bool m_legacyDropPending = false;
    /// Decodes a video's frame off the UI thread, then sends `command`.
    void startVideoSend(const QJsonObject &arguments, const QString &path,
                        const QString &command);
    void sendPrivateList(const QString &list, const QStringList &values);
    void sendPrivateLists();
    int m_emojiRevision = 0;
    QString m_sessionState = QStringLiteral("none");
    QString m_syncState = QStringLiteral("idle");
    bool m_serverSupported = true;
    bool m_storageDamaged = false;
    /// One automatic repair per damage, not per run: a second round on damage
    /// that is still there would be the flap this mechanism exists to stop.
    bool m_repairTried = false;
    /// Which lists the pages started, so a rebuild in a session can start them again.
    bool m_roomListWanted = false;
    bool m_spacesWanted = false;
    bool m_restartListsAfterRebuild = false;
    quint64 m_repairId = 0;
    /// Whether the reply being handled is the pagination that is outstanding.
    /// The id is cleared before the handlers run, and they still have to know.
    bool m_paginateAnswered = false;
    /// Whether the outstanding pagination goes towards the live edge.
    bool m_paginateForwards = false;
    /// Video stills being decoded right now. A send is in flight from the moment
    /// the picker closes, and its command only goes out when the helper is done.
    int m_videoStillsRunning = 0;
    /// A media wipe that had to wait for a send to finish. The files an upload
    /// reads live in the same directories.
    bool m_wipeDeferred = false;
    /// Files that arrived but must not reach a decoder on this device.
    QSet<QString> m_oversized;
    int m_roomTotal = -1;
    int m_joinedRoomTotal = -1;
    int m_knownRoomTotal = -1;
    int m_syncedJoinedTotal = -1;
    bool m_roomListHasMore = false;
    QString m_userId;
    QString m_deviceId;
    QString m_lastError;
    QVariantList m_errorLog;
    /// Muted or low-priority rooms.
    QSet<QString> m_quietRooms;
    void announcePush(const QVariantMap &notification, bool audible);
    /// Enough for a session's worth of trouble, small enough to stay in memory
    /// without a thought.
    static const int ErrorLogSize = 100;
    bool m_loginRunning = false;

    RoomListModel m_rooms;
    RoomSortModel m_roomsSorted;
    RoomListModel m_spaces;
    RoomSortModel m_spacesSorted;
    RoomListModel m_spaceRooms;
    VoiceRecorder *m_recorder = nullptr;
    CallEngine *m_calls = nullptr;
    PollActions *m_polls = nullptr;
    QrLink *m_qrLink = nullptr;
    PushActions *m_push = nullptr;
    SendQueueActions *m_sendQueue = nullptr;
    LocationActions *m_locations = nullptr;
    CameraShots *m_cameraShots = nullptr;
    SpaceMarkers *m_spaceMarkers = nullptr;
    LinkPreviews *m_linkPreviews = nullptr;
    RoomSettings *m_roomSettings = nullptr;
    LeftRooms *m_leftRooms = nullptr;
    BanList *m_bans = nullptr;
    PushRules *m_pushRules = nullptr;
    CrossSigning *m_crossSigning = nullptr;
    RoomKeyActions *m_roomKeys = nullptr;
    DeviceActions *m_devices = nullptr;
    DraftStore *m_drafts = nullptr;
    RoomAdminActions *m_roomAdmin = nullptr;
    ReportActions *m_reports = nullptr;
    JoinActions *m_joins = nullptr;
    Invitations *m_invitations = nullptr;
    InviteBlock *m_inviteBlock = nullptr;
    ServerBlock *m_blockedServers = nullptr;
    IdentityResetActions *m_identityReset = nullptr;
    Mentions *m_mentions = nullptr;
    VoiceTranscripts *m_transcripts = nullptr;
    TimelineModel m_timeline;
    TimelineModel m_threadTimeline;
    /// Which room `m_members` was loaded for, so an action in another room
    /// does not rewrite this one's rows.
    QString m_membersRoomId;
    quint64 m_membersRequest = 0;
    /// Root event of the open thread, to drop late diffs after a switch.
    QString m_openThreadRoot;
    /// The `timeline.open` that is waiting for its answer: an older one's reply
    /// would hand this room another's rights and read marker. Cleared on the
    /// answer, on the error and by the watchdog - each of the latter two also
    /// releases the spinner, because the filter drops what would have.
    quint64 m_openTimelineId = 0;
    /// Counts thread opens, so diffs of a previous open of the *same* thread
    /// can be told apart from this one's.
    quint64 m_threadGeneration = 0;
    // The core confirmed this generation's open; before that "no thread" is not a loss.
    bool m_threadInstalled = false;
    /// Which open a `timeline.diff` belongs to. The room id alone cannot say:
    /// the pinned view is the same room under another focus.
    quint64 m_timelineGeneration = 0;
    /// Resyncs in flight: thread or not, and the generation they were asked for.
    QHash<quint64, QPair<bool, quint64>> m_resyncs;
    /// Addresses being resolved, so a failure names the one it belongs to.
    QHash<quint64, QPair<QString, bool>> m_resolveRequests;
    /// The last token whose diffs were dropped, so the warning is said once
    /// per view rather than once per diff.
    QString m_lastDroppedToken;
    /// One MXC address as a thumbnail, at most `limit` bytes; answered by mediaReady.
    void fetchMxcThumbnail(const QString &url, qint64 limit);

    /// The user's preferences. Not owned - main() outlives the bridge. Read
    /// where a command needs one, and listened to where a change has to act.
    AppSettings *m_settings = nullptr;
    /// Transaction ids of messages whose failure was already reported, so a
    /// row that is rewritten does not repeat itself in the journal.
    QSet<QString> m_reportedSendFailures;
    QString m_openRoomId;
    /// The room actually on screen; see setVisibleRoom.
    QString m_visibleRoomId;
    /// Empty for the live view; "pinned" or an event id for a focused one.
    QString m_timelineFocus;
    /// One open that builds the live timeline anew.
    bool m_rebuildTimeline = false;
    /// A rebuild asked for while a thread was open, for this room.
    QString m_rebuildAfterThread;
    QStringList m_pinnedEventIds;
    QString m_pinnedPreview;
    QString m_successorRoomId;
    QString m_replacementReason;
    bool m_replacementJoined = false;
    bool m_timelineAtStart = false;
    bool m_timelineAtEnd = true;
    /// The room list's filter as last set, to ask for it again after a drift.
    QString m_roomFilter;
    bool m_timelineReady = false;
    QString m_verificationState = QStringLiteral("none");
    QString m_verificationUser;
    bool m_verificationIsSelf = false;
    bool m_verificationWeStarted = false;
    QVariantList m_verificationEmoji;
    QVariantMap m_encryptionStatus;
    QVariantMap m_storageStatus;
    QVariantMap m_roomPermissions;
    QString m_roomDirectPeer;
    bool m_roomDirect = false;

    /// Downloaded attachments by request key, and the requests in flight.
    QHash<QString, QString> m_media;
    QHash<quint64, QString> m_mediaRequests;

    /// Per room, the badge with and without messages that notify nobody.
    struct UnreadCounts {
        int all = 0;
        int notifying = 0;
    };
    QHash<QString, UnreadCounts> m_unread;
    QString m_unreadCount = QStringLiteral("all");

    /// Last seen notifying-events count per room. The banner follows this, not
    /// `m_unread` - see reportNewMessages.
    QHash<QString, int> m_notified;

    /// A banner whose text is not there yet: the SDK fills the room's latest event
    /// in a second pass, so a banner built from the first is one message behind.
    struct PendingBanner {
        QString name;
        int notifications = 0;
        int mentions = 0;
        /// The latest-event timestamp seen when the counts rose. The preview
        /// belongs to this one; anything newer is the message just announced.
        quint64 timestamp = 0;
    };
    QHash<QString, PendingBanner> m_pendingBanners;
    /// Rooms whose call this device refused, with the moment it happened: the
    /// counter the invitation raised must not ring as a message.
    QHash<QString, qint64> m_blockedCallRooms;
    QTimer m_bannerTimeout;
    void publishBanner(const QString &roomId, const PendingBanner &pending,
                       const QJsonObject &room);

    /// Per-space child structure from the core: the member rooms whose unread
    /// counts make up a space's badge, and how many children are sub-spaces.
    QHash<QString, QStringList> m_spaceChildRooms;
    QHash<QString, int> m_spaceSubspaces;
    /// Bumped whenever a space badge may have changed, so QML re-evaluates.
    int m_spaceCountsRevision = 0;

    QString m_profileName;
    QString m_profileAvatar;
    /// Which space a pending `space.hierarchy` request was made for.
    QHash<quint64, QString> m_hierarchyRequests;
    QHash<quint64, QString> m_recipientRequests;
    DirectoryModel m_directory;
    bool m_directoryAtEnd = true;
    MemberModel m_members;
    SearchModel m_searchResults;
    /// One screen of hits, asked for again when the list reaches its end.
    static const int SearchPageSize = 20;
    /// Room and query the results belong to, and the id of the page in flight - a
    /// reply carrying another one belongs to a search already moved on from.
    QString m_searchRoomId;
    QString m_searchQuery;
    int m_searchOffset = 0;
    bool m_searchHasMore = false;
    quint64 m_searchRequest = 0;
    quint64 m_indexRequest = 0;
    /// Which user a pending `member.remove` request is for.
    QHash<quint64, QString> m_removeRequests;
    /// Lets go of everything a finished, failed or abandoned command was
    /// remembered by.
    void forgetRequest(quint64 id);
    static bool endsInCore(const QString &command);
    /// From the event loop: the page that asks is still being built.
    void failMediaLater(const QString &key, bool permanent);
    /// Whether an attachment is on its way out: the helper is decoding, or a
    /// send command is waiting for its answer.
    bool sendInFlight() const;
    /// Removes the two directories an upload reads from, once nothing does.
    void wipeOutgoingCopies();
    /// Sends `thread.open` and remembers which thread it is about.
    void sendThreadOpen(const QJsonObject &arguments);

    /// Which message a pending `timeline.readers` request is about.
    QHash<quint64, QString> m_readerRequests;
    /// The thread a pending `thread.*` command is about, a post's text, and the
    /// open it was asked under: a reopen of the same root must not take its answer.
    struct ThreadRequest {
        QString root;
        QString unsent;
        quint64 generation = 0;
    };
    QHash<quint64, ThreadRequest> m_threadRequests;
    /// Records a `thread.*` command against the current open.
    void rememberThreadRequest(quint64 id, const QString &root, const QString &unsent);
    /// The thread is not open in the core any more: `threadOpen` answers false.
    void forgetOpenThread();
    /// A `thread.open` waiting for its room's `timeline.open`; empty when none.
    QJsonObject m_threadAfterRoom;
    /// Which message and key a pending `timeline.reactors` request is about.
    /// The core answers with both, so this only says the request was ours.
    QSet<quint64> m_reactorRequests;
    /// Recordings and text files waiting for their send to come back, so they can go.
    QHash<quint64, QString> m_throwawaySends;
    QString m_voiceDirectory;
    QString m_textDirectory;

    quint64 m_nextId = 1;

    /// A command waiting for its answer. The timestamp is the diagnostic half: a
    /// rate-limited request is retried for fifteen minutes without ever failing.
    struct PendingCommand {
        QString command;
        qint64 sentAt = 0;
        /// Whether the stall was already logged, so it is said once and not
        /// on every tick of the watch.
        bool reported = false;
    };

    QHash<quint64, PendingCommand> m_pending;
    /// Id of the pagination in flight, 0 when there is none.
    quint64 m_paginateId = 0;
    /// Id of the `room.directChat` in flight, 0 when there is none.
    quint64 m_directChatId = 0;
    QString m_directChatUser;
    QString m_directChatMessage;
    /// Runs only while something is pending; see checkStalledCommands.
    QTimer *m_stallWatch = nullptr;
    QElapsedTimer m_uptime;
};

#endif // MATRIXBRIDGE_H

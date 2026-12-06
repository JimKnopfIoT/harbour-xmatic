#ifndef CALLENGINE_H
#define CALLENGINE_H

#include <QAtomicInt>
#include <memory>
#include <QObject>

#include <atomic>
#include <QByteArray>
#include <QTimer>
#include <QImage>
#include <QMap>
#include <QQuickItem>
#include <QQuickItemGrabResult>
#include <QSharedPointer>
#include <QString>
#include <QVariantList>
#include <QVector>

#include "camerasource.h"
#include "callaudiorouter.h"
#include "echocanceller.h"
#include "videostream.h"

typedef struct _GstElement GstElement;
typedef struct _GstPromise GstPromise;
typedef struct _GstPad GstPad;

struct PipelineContext;

/// The media half of a call: Matrix carries only the negotiation, the audio
/// goes directly over WebRTC. This object owns no signalling.
class CallEngine : public QObject
{
    Q_OBJECT

    Q_PROPERTY(bool available READ available CONSTANT)
    Q_PROPERTY(QString status READ status NOTIFY statusChanged)
    /// Why a call ended badly. Apart from `status`, which carries running
    /// commentary that a finished call must not be held up by.
    Q_PROPERTY(QString failure READ failure NOTIFY failureChanged)

    /// One of "idle", "calling", "ringing", "connecting", "active".
    Q_PROPERTY(QString state READ state NOTIFY callChanged)
    Q_PROPERTY(QString roomId READ roomId NOTIFY callChanged)
    Q_PROPERTY(QString peer READ peer NOTIFY callChanged)
    Q_PROPERTY(bool muted READ muted NOTIFY mutedChanged)
    Q_PROPERTY(bool speaker READ speaker NOTIFY speakerChanged)
    Q_PROPERTY(bool video READ video NOTIFY callChanged)
    Q_PROPERTY(bool videoOffered READ videoOffered NOTIFY callChanged)
    Q_PROPERTY(bool videoRefused READ videoRefused NOTIFY callChanged)
    Q_PROPERTY(QObject *remoteVideo READ remoteVideo CONSTANT)
    Q_PROPERTY(QObject *selfVideo READ selfVideo CONSTANT)
    /// The camera's pictures come from the page's own viewfinder instead: on some
    /// devices the camera gives nothing to a surface in plain memory.
    Q_PROPERTY(bool gpuCapture READ gpuCapture NOTIFY callChanged)
    /// The call runs over MatrixRTC: the camera can come and go during it.
    Q_PROPERTY(bool native READ native NOTIFY callChanged)
    /// The camera can be switched now: a native call, or one still choosing its wire.
    Q_PROPERTY(bool videoSwitchable READ videoSwitchable NOTIFY callChanged)
    /// The lenses a native call can switch between (CameraSource::lenses) and
    /// the one in use; empty while the camera is off.
    Q_PROPERTY(QVariantList lenses READ lenses NOTIFY callChanged)
    Q_PROPERTY(QString lens READ lens NOTIFY callChanged)
    /// The other side sends a picture: an invitation to switch our camera on.
    Q_PROPERTY(bool remoteCamera READ remoteCamera NOTIFY callChanged)
    /// A native call in a room without encryption: its media are not encrypted either.
    Q_PROPERTY(bool unencrypted READ unencrypted NOTIFY callChanged)

public:
    explicit CallEngine(QObject *parent = nullptr);
    ~CallEngine() override;

    bool available() const { return m_available; }
    QString status() const { return m_status; }
    QString failure() const { return m_failure; }
    QString state() const { return m_state; }
    QString roomId() const { return m_roomId; }
    QString peer() const { return m_peer; }
    bool muted() const { return m_muted; }
    bool speaker() const { return m_speaker; }
    bool video() const { return m_withVideo; }
    /// Whether the ringing call offered video. Says what the two accept
    /// actions mean; it does not by itself open anything.
    bool videoOffered() const { return m_videoOffered; }
    /// The caller offered video and the privacy setting says no. The call goes
    /// through as a voice call, and the page says why.
    bool videoRefused() const { return m_videoRefused; }
    QObject *remoteVideo() { return &m_remoteVideo; }
    QObject *selfVideo() { return &m_selfVideo; }

    /// Rings the other side of `roomId`. With `withVideo` the offer carries a
    /// camera stream as well.
    Q_INVOKABLE void placeCall(const QString &roomId, bool withVideo = false);
    /// The same, classic (m.call) without asking for the native wire: for peers
    /// whose app takes no MatrixRTC ring. Only where classic calls are on.
    Q_INVOKABLE void placeClassicCall(const QString &roomId);

    /// Answers the ringing call. `withVideo` opens the camera - never the caller's
    /// choice, always the user's, and only where the offer had video.
    Q_INVOKABLE void acceptCall(bool withVideo = false);

    /// Who may answer the call this device placed, set from the reply before any
    /// answer can arrive: otherwise the first answer from anybody takes it.
    void setExpectedPeer(const QString &peer);

    /// Ends or declines the current call.
    Q_INVOKABLE void hangUp();
    /// Ends whatever runs because this app goes away: a native ring that was not
    /// answered stops here only, the account's other devices keep ringing.
    void leave();

    /// Silences the microphone without ending the call.
    Q_INVOKABLE void setMuted(bool muted);

    /// Loudspeaker or earpiece. Each call starts on the earpiece, a video call
    /// on the loudspeaker.
    Q_INVOKABLE void setSpeaker(bool on);

    /// Camera on or off during a native call; a classic call keeps what it began with.
    Q_INVOKABLE void setVideo(bool on);
    /// Switches to `device` during a native call, switching the camera on if off.
    Q_INVOKABLE void setLens(const QString &device);
    QVariantList lenses() const;
    QString lens() const { return m_withVideo ? m_camera.device() : QString(); }
    bool native() const { return m_native; }
    bool videoSwitchable() const { return m_native || m_picking || m_dialPending; }
    bool unencrypted() const { return m_native && m_unencrypted; }
    /// The id of the `rtc.start` the bridge just sent; events of other calls are dropped.
    void setNativeCall(quint64 call) { m_nativeCall = call; }
    bool remoteCamera() const { return m_remoteCamera; }

    /// Tells the engine how the phone is being held, so the picture it sends
    /// stays upright. Takes a Silica Orientation value.
    Q_INVOKABLE void setOrientation(int orientation);

    /// Grabs the page's viewfinder and sends it like a camera frame. One grab
    /// at a time; false while the last is still in flight.
    Q_INVOKABLE bool grabFrame(QQuickItem *item);
    bool gpuCapture() const { return m_gpuCapture; }

    /// Relay credentials, applied to the next call. Without them two devices
    /// behind NAT connect and stay silent. `ttl` in seconds, 0 when none given.
    void setTurnServers(const QVariantList &servers, int ttl);
    /// The relay answer failed: a waiting call goes on without.
    void relayUnavailable();
    /// Drops the relay credentials; on sign-out.
    void forgetRelays();

    // Fed from the core's signalling events.
    /// `show`/`audible`: the push rules' verdict. A hidden call takes no state;
    /// its id is kept for `lifetimeMs` so what follows it is dropped.
    void onRemoteInvite(const QString &roomId,
                        bool videoAllowed,
                        bool videoOffered,
                        const QString &sender,
                        const QString &callId,
                        const QString &sdp,
                        bool show,
                        bool audible,
                        qint64 lifetimeMs);
    /// Another device of this account picked the call up. The party id says
    /// which one, so this device can tell it apart from its own answer.
    void onAnsweredElsewhere(const QString &roomId, const QString &callId,
                             const QString &partyId, bool declined);
    /// The caller took another device's answer: this one stops.
    void onSelectAnswer(const QString &roomId, const QString &sender, const QString &callId,
                        const QString &selectedPartyId);
    /// The ringing invite's spec version: a version 0 caller knows no reject.
    void noteInviteVersion(const QString &callId, const QString &version);

    void onRemoteAnswer(const QString &roomId,
                        const QString &sender,
                        const QString &callId,
                        const QString &partyId,
                        const QString &sdp);
    void onRemoteCandidates(const QString &roomId,
                            const QString &sender,
                            const QString &callId,
                            const QVariantList &candidates);
    /// `reject`: an m.call.reject from the other side, void once an answer was taken.
    void onRemoteHangup(const QString &roomId, const QString &sender, const QString &callId,
                        const QString &partyId, bool reject);

    // MatrixRTC (src/nativecall.cpp): same page, ringtone and router, other wire.
    /// The core's answer to `rtc.pick`: native or classic for the waiting call.
    /// `peerRtc`: the other side has used MatrixRTC here, so a classic ring may
    /// never reach it.
    /// `encrypted`: the room's state, -1 where unknown.
    /// `why` names the reason where it is not native (no_transport, not_direct, unknown).
    void onNativePicked(const QString &roomId, bool native, bool peerRtc = false, int encrypted = -1,
                        const QString &why = QString());
    /// Classic m.call calls, off by default: off, none rings and none is placed.
    void setClassicCalls(bool on) { m_classic = on; }
    bool classicCalls() const { return m_classic; }
    void onNativeRing(const QString &roomId, const QString &sender, const QString &eventId,
                      bool video, bool show, bool audible, qint64 lifetimeMs, int encrypted = -1);
    /// The core's frame callback (xm_core_set_frame_callback), `user` this
    /// engine. Any thread; copies, then queues the newest per kind.
    static void nativeFrameArrived(void *user, unsigned kind, const unsigned char *data,
                                   size_t length, unsigned width, unsigned height,
                                   unsigned format, unsigned rotation);
    void onNativeState(const QString &roomId, quint64 call, const QString &state,
                       const QString &reason, int encrypted);
    /// Another own device declined the ring `ring` (MSC4310).
    void onNativeDeclined(const QString &roomId, const QString &ring);
    /// A membership changed: the caller left, or another own device joined.
    void onNativeMember(const QString &roomId, const QString &sender, bool live,
                        const QString &ownUser);
    /// The command failed before any state came back.
    void onNativeFailed(const QString &command);
    /// The other side switched its camera on or off.
    void onNativeRemoteVideo(bool on, quint64 call);

signals:
    void statusChanged();
    void failureChanged();
    void callChanged();
    void mutedChanged();
    void speakerChanged();

    // What the core has to put on the wire.
    void inviteReady(const QString &roomId,
                     const QString &callId,
                     const QString &partyId,
                     const QString &sdp);
    void answerReady(const QString &roomId,
                     const QString &callId,
                     const QString &partyId,
                     const QString &sdp);
    void candidatesReady(const QString &roomId,
                         const QString &callId,
                         const QString &partyId,
                         const QVariantList &candidates);
    void hangupReady(const QString &roomId, const QString &callId, const QString &partyId);
    void rejectReady(const QString &roomId, const QString &callId, const QString &partyId);
    void selectAnswerReady(const QString &roomId, const QString &callId, const QString &partyId,
                           const QString &selectedPartyId);

    /// Someone is calling; the UI should show the incoming call screen.
    /// `audible`: whether the push rules want a ringtone.
    void incomingCall(const QString &roomId, const QString &peer, bool audible);
    /// The relay credentials are expired or were never read.
    void relayRefreshNeeded();

    // MatrixRTC commands, for the bridge to send.
    void nativePickNeeded(const QString &roomId);
    void nativeStartReady(const QString &roomId, bool answer, bool video, bool muted);
    /// One camera frame for the core: `format` and `rotation` as frames.rs names them.
    void nativeCameraFrame(const QByteArray &data, int width, int height, int format,
                           int rotation);
    /// `call`: the `rtc.start` it ends, 0 where none went out.
    void nativeHangupReady(quint64 call);
    void nativeDeclineReady(const QString &roomId, const QString &eventId);
    void nativeMuteReady(bool muted);
    void nativeVideoReady(bool on);

// Every slot taking `generation` is queued from a GStreamer thread; one from a
// torn-down pipeline is dropped.
private slots:
    void deliverLocalDescription(int generation, const QString &sdp, bool isOffer);
    void deliverVideoFrame(const QImage &frame);
    void deliverSelfFrame(const QImage &frame);
    void deliverVideoYuv(int generation, const QByteArray &planes, int width, int height);
    void deliverSelfYuv(int generation, const QByteArray &planes, int width, int height);
    void flushCandidates();
    void pushCameraFrame(const QByteArray &data, int width, int height, const QString &format);
    void pushGrabbedFrame(const QImage &image);
    void deliverCandidate(int generation, const QString &candidate, int mediaLineIndex);
    void reportFailure(const QString &message);
    void reportFailureFor(int generation, const QString &message);
    /// A pipeline error, handed over from the GStreamer bus.
    Q_INVOKABLE void reportPipelineFailure(int generation, const QString &reason);
    void markConnected(int generation);
    void markDisconnected(int generation);
    void markFailed(int generation);
    /// webrtcbin's signal, moved off its own thread: the decision reads and
    /// writes call state and starts timers.
    void handleNegotiationNeeded(int generation);

private:
    static void negotiationNeeded(GstElement *webrtc, void *user);
    static void descriptionCreated(GstPromise *promise, void *user);
    static void iceCandidate(GstElement *webrtc, unsigned index, char *candidate, void *user);
    static void streamAdded(GstElement *webrtc, GstPad *pad, void *user);
    static void decodedPadAdded(GstElement *decode, GstPad *pad, void *user);
    static int busMessage(void *bus, void *message, void *user);
    static unsigned cameraProbe(GstPad *pad, void *info, void *user);
    static unsigned remoteProbe(GstPad *pad, void *info, void *user);
    static void iceStateChanged(GstElement *webrtc, void *spec, void *user);
    static int videoFrameArrived(void *sink, void *user);
    static int selfFrameArrived(void *sink, void *user);
    static void connectionStateChanged(GstElement *webrtc, void *spec, void *user);

    bool buildPipeline();
    void applyTurnServers();
    bool relayStale() const;
    /// Renews the credentials before they expire, only while a call rings or runs.
    void armRelayRefresh();
    int cameraFrames() const;
    int remotePackets() const;
    /// Holds a call until fresh credentials arrive, bounded by `m_relayWait`.
    bool waitForRelay(int next);
    void resumeAfterRelay();
    void answerOffer();
    void addRemoteCandidate(const QVariantMap &candidate);
    void logCandidates(const char *moment) const;
    void applyRemoteDescription(const QString &sdp, bool isOffer);
    void tearDown();
    void stopQuietly();
    void nativeAccept(bool withVideo);
    /// The ring goes out: now, or once the short choice between voice and video is over.
    void nativeDial();
    /// The classic wire, once its moment for the camera is over.
    void classicDial();
    bool pushNativeCameraFrame(const QByteArray &data, int width, int height,
                               const QString &format);
    Q_INVOKABLE void deliverNativeFrame(int kind, const QByteArray &planes, int width, int height);
    void nativeHangUp();
    void endNative(const QString &status);
    void setStatus(const QString &status);
    void setFailure(const QString &failure);
    /// Asks webrtcbin for the offer. Called from the negotiation signal, or
    /// later, once the camera has declared what it sends.
    void requestOffer();
    /// Whether every sink pad of webrtcbin has negotiated caps. Until the video
    /// pad has them, an offer describes that line as refused.
    void startOutgoing(bool withVideo);
    bool sendPadsReady() const;
    void setState(const QString &state);
    void pruneHiddenCalls();
    bool isHiddenCall(const QString &roomId, const QString &callId);
    bool current(int generation) const { return generation == m_generation.load(); }

    GstElement *m_pipeline = nullptr;
    GstElement *m_webrtc = nullptr;
    GstElement *m_audioSource = nullptr;

    bool m_available = false;
    /// GStreamer with webrtcbin: what a classic call needs.
    bool m_classicAvailable = false;
    bool m_classic = false;
    bool m_forceClassic = false;
    bool m_muted = false;
    bool m_speaker = false;
    /// True while this side is the caller, which decides offer versus answer.
    bool m_isCaller = false;
    /// The current call runs over MatrixRTC, not m.call.
    bool m_native = false;
    /// A placed call waits for `rtc.pick`.
    bool m_picking = false;
    bool m_pickVideo = false;
    QString m_ringEventId;
    /// A native call waits a moment before it rings, so a camera tap makes it video.
    bool m_dialPending = false;
    int m_dialSerial = 0;
    int m_nativeCameraFrames = 0;
    bool m_remoteCamera = false;
    bool m_unencrypted = false;
    quint64 m_nativeCall = 0;
    /// The lens the next camera opens with; empty for the front one.
    QString m_lens;
    /// One queued frame per kind (remote, self): the newest wins, none pile up.
    std::atomic<bool> m_nativeFramePending[3] = {};
    /// The answering party the caller took; later answers are ignored.
    QString m_selectedParty;
    QString m_inviteVersion;
    /// Whether this call negotiated a camera stream.
    bool m_withVideo = false;
    bool m_videoOffered = false;
    /// Stops a ring nobody answers.
    QTimer m_ringTimeout;
    bool m_videoRefused = false;

    QString m_status;
    QString m_failure;
    /// An offer that is waiting for the camera's first frame. Until one arrives
    /// the appsrc has no caps, so webrtcbin writes the video line as refused.
    bool m_offerDeferred = false;
    /// How often the deferred offer has looked for caps. Bounded, so a
    /// silent camera ends as a voice call rather than as nothing.
    int m_offerWaits = 0;
    QString m_state = QStringLiteral("idle");
    QString m_roomId;
    QString m_peer;
    QString m_callId;
    QString m_partyId;
    QString m_pendingRemoteOffer;
    /// Candidates that came while it rang: the pipeline exists only once answered.
    QVariantList m_earlyCandidates;
    /// The caller's own candidates until an answer: none reach the room before.
    QVariantList m_heldCandidates;
    /// Calls the push rules hid: no state, no reply, their events dropped.
    struct HiddenCall {
        QString roomId;
        QString callId;
        qint64 until;
    };
    QVector<HiddenCall> m_hiddenCalls;
    QVariantList m_turnServers;
    bool m_relayKnown = false;
    /// Wall clock: a monotonic one stops while the phone sleeps.
    qint64 m_relayExpiresAt = 0;
    QTimer m_relayRefresh;
    QTimer m_relayWait;
    /// ICE that fails before it ever connected waits for late candidates.
    QTimer m_iceGrace;
    int m_afterRelay = 0;
    /// Candidate kinds of this call, "type/transport/family" - never addresses.
    QMap<QString, int> m_localKinds;
    QMap<QString, int> m_remoteKinds;
    VideoStream m_remoteVideo;
    VideoStream m_selfVideo;
    CallAudioRouter m_audioRouter;
    /// The running pipeline's context; its callbacks hold their own copies.
    std::shared_ptr<PipelineContext> m_ctx;
    QVariantList m_pendingCandidates;
    QTimer m_candidateTimer;
    CameraSource m_camera;
    /// Falls back to voice when the camera stays silent.
    QTimer m_cameraWatchdog;
    QTimer m_cameraRetry;
    /// The other side gone without a hangup: nothing arrives, and ICE does not notice.
    QTimer m_mediaWatch;
    int m_lastRemotePackets = 0;
    int m_silentTicks = 0;
    GstElement *m_cameraFeed = nullptr;
    GstElement *m_cameraFlip = nullptr;
    int m_orientation = 1;
    int m_flipMethod = 3;
    bool m_gpuCapture = false;
    // Held here, not by QML: the JS collector never saw the image it carries.
    QSharedPointer<QQuickItemGrabResult> m_grab;
    bool m_grabPending = false;
    QString m_cameraFormat;

    /// The bus watch's source id, so it can be taken off the main context
    /// again. Zero when none is attached.
    unsigned int m_busWatch = 0;
    /// Raised once a pipeline is gone; its context stamps what it queues.
    QAtomicInt m_generation;
};

#endif // CALLENGINE_H

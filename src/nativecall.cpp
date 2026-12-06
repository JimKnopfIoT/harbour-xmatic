// The MatrixRTC half of CallEngine: the core runs the call and its sound, the
// engine keeps the page, ringtone, router and states. Commands go out as signals.

#include "callengine.h"

#include "camerasource.h"

#include <QMetaObject>
#include <QTimer>
#include <QtGlobal>

namespace {
/// After the caller left a native ring, before the page closes.
const int kLeaveGraceMs = 1500;
}

void CallEngine::onNativePicked(const QString &roomId, bool native, bool peerRtc, int encrypted,
                                const QString &why)
{
    if (!m_picking || roomId != m_roomId || m_state != QLatin1String("calling")) {
        return;
    }
    m_picking = false;
    if (native) {
        m_native = true;
        m_unencrypted = encrypted == 0;
        m_isCaller = true;
        m_withVideo = m_pickVideo && CameraSource::isAvailable();
        m_nativeCameraFrames = 0;
        setSpeaker(m_withVideo);
        if (m_withVideo) {
            m_camera.open(m_lens);
            m_cameraRetry.start();
            m_cameraWatchdog.start();
        }
        emit callChanged();
        if (m_withVideo) {
            // Chosen already: no reason to wait.
            nativeDial();
            return;
        }
        // Voice or video is settled with the ring: a moment for the camera.
        m_dialPending = true;
        const int serial = ++m_dialSerial;
        setStatus(tr("tap the camera to make it a video call"));
        QTimer::singleShot(2000, this, [this, serial]() {
            if (m_dialPending && serial == m_dialSerial) {
                nativeDial();
            }
        });
        return;
    }
    if (!m_classic) {
        // Classic calls are off: say why there is no call, and leave.
        if (why == QLatin1String("not_direct")) {
            setFailure(tr("Calls are possible in direct chats only."));
        } else if (why == QLatin1String("no_transport")) {
            setFailure(tr("Calls need a call server at your homeserver, and it offers none. Classic calls, under Privacy, call without one."));
        } else {
            setFailure(tr("Your homeserver could not be asked for its call server. Try again later."));
        }
        stopQuietly();
        return;
    }
    if (peerRtc) {
        // Their app may show this ring as unsupported; ours would ring on.
        setStatus(tr("the other side may only take calls through a call server, which your homeserver does not offer"));
    }
    m_withVideo = m_pickVideo;
    if (m_withVideo) {
        classicDial();
        return;
    }
    // The same moment for the camera as on the native wire.
    m_dialPending = true;
    emit callChanged();
    const int serial = ++m_dialSerial;
    QTimer::singleShot(2000, this, [this, serial]() {
        if (m_dialPending && serial == m_dialSerial) {
            classicDial();
        }
    });
}

void CallEngine::classicDial()
{
    if (m_native || m_state != QLatin1String("calling")) {
        return;
    }
    if (!m_classicAvailable) {
        setFailure(tr("This device has no WebRTC support."));
        stopQuietly();
        return;
    }
    m_dialPending = false;
    emit callChanged();
    if (!waitForRelay(1)) {
        startOutgoing(m_withVideo);
    }
}

void CallEngine::onNativeRing(const QString &roomId, const QString &sender, const QString &eventId,
                              bool video, bool show, bool audible, qint64 lifetimeMs,
                              int encrypted)
{
    if (!m_available || !show) {
        // Push rules said nothing to show: no state, no reply.
        return;
    }
    // Busy here is not busy on the account: a decline would end the ring on every
    // device, so this one stays silent and the others ring on.
    if (m_state != QLatin1String("idle")) {
        return;
    }
    setFailure(QString());
    m_native = true;
    m_unencrypted = encrypted == 0;
    m_nativeCall = 0;
    m_picking = false;
    m_roomId = roomId;
    m_peer = sender;
    m_ringEventId = eventId;
    m_isCaller = false;
    m_withVideo = false;
    m_videoOffered = video && CameraSource::isAvailable();
    m_videoRefused = video && !m_videoOffered;
    m_callId.clear();
    emit callChanged();
    qInfo("xmatic: incoming native call, sound %d", audible ? 1 : 0);
    setState(QStringLiteral("ringing"));
    m_ringTimeout.start(int(qBound<qint64>(10000, lifetimeMs, 120000)));
    emit incomingCall(roomId, sender, audible);
}

void CallEngine::nativeDial()
{
    if (!m_native || m_state != QLatin1String("calling")) {
        return;
    }
    m_dialPending = false;
    setStatus(QString());
    emit callChanged();
    emit nativeStartReady(m_roomId, false, m_withVideo, m_muted);
}

void CallEngine::nativeAccept(bool withVideo)
{
    if (m_state != QLatin1String("ringing")) {
        return;
    }
    m_withVideo = withVideo && m_videoOffered;
    m_nativeCameraFrames = 0;
    setSpeaker(m_withVideo);
    if (m_withVideo) {
        m_camera.open(m_lens);
        m_cameraRetry.start();
        m_cameraWatchdog.start();
    }
    emit callChanged();
    setState(QStringLiteral("connecting"));
    emit nativeStartReady(m_roomId, true, m_withVideo, m_muted);
}

bool CallEngine::pushNativeCameraFrame(const QByteArray &data, int width, int height,
                                       const QString &format)
{
    if (!m_native) {
        return false;
    }
    if (!m_withVideo || data.isEmpty()) {
        return true;
    }
    // frames.rs: 0 I420, 1 NV12, 2 NV21, 3 BGRx; anything else stays here.
    int code = -1;
    if (format == QLatin1String("I420")) {
        code = 0;
    } else if (format == QLatin1String("NV12")) {
        code = 1;
    } else if (format == QLatin1String("NV21")) {
        code = 2;
    } else if (format == QLatin1String("BGRx")) {
        code = 3;
    }
    if (code < 0) {
        static bool warned = false;
        if (!warned) {
            warned = true;
            qWarning("xmatic: camera format %s cannot go into a native call", qPrintable(format));
        }
        return true;
    }
    // Clockwise degrees to upright, from the sensor's mounting and how the
    // phone is held (Silica Orientation): the front side turns with it, the back against.
    int held = 0;
    switch (m_orientation) {
    case 2:
        held = 90;
        break;
    case 4:
        held = 180;
        break;
    case 8:
        held = 270;
        break;
    default:
        held = 0;
        break;
    }
    const int sensor = m_camera.sensorOrientation();
    const int rotation = m_camera.frontFacing() ? (sensor + held) % 360 : (sensor - held + 360) % 360;
    if (m_nativeCameraFrames++ == 0) {
        qInfo("xmatic: native call camera %s, %dx%d", qPrintable(format), width, height);
    }
    emit nativeCameraFrame(data, width, height, code, rotation);
    return true;
}

void CallEngine::nativeFrameArrived(void *user, unsigned kind, const unsigned char *data,
                                    size_t length, unsigned width, unsigned height,
                                    unsigned format, unsigned)
{
    auto *engine = static_cast<CallEngine *>(user);
    if (!engine || !data || format != 0 || kind < 1 || kind > 2
        || length != size_t(width) * height * 3 / 2) {
        return;
    }
    // Newest wins: while one waits for the Qt thread, later ones are dropped.
    if (engine->m_nativeFramePending[kind].exchange(true)) {
        return;
    }
    const QByteArray planes(reinterpret_cast<const char *>(data), int(length));
    QMetaObject::invokeMethod(engine, "deliverNativeFrame", Qt::QueuedConnection,
                              Q_ARG(int, int(kind)), Q_ARG(QByteArray, planes),
                              Q_ARG(int, int(width)), Q_ARG(int, int(height)));
}

void CallEngine::deliverNativeFrame(int kind, const QByteArray &planes, int width, int height)
{
    m_nativeFramePending[kind].store(false);
    if (!m_native || m_state == QLatin1String("idle")) {
        return;
    }
    if (kind == 1) {
        static bool logged = false;
        if (!logged) {
            logged = true;
            qInfo("xmatic: native call shows the first remote frame, %dx%d", width, height);
        }
        m_remoteVideo.presentYuv(planes, QSize(width, height));
    } else if (kind == 2 && m_withVideo) {
        m_selfVideo.presentYuv(planes, QSize(width, height));
    }
}

void CallEngine::leave()
{
    if (m_native && !m_isCaller && m_state == QLatin1String("ringing")) {
        endNative(QString());
        return;
    }
    hangUp();
}

void CallEngine::nativeHangUp()
{
    if (m_state == QLatin1String("ringing") && !m_isCaller && !m_ringEventId.isEmpty()) {
        emit nativeDeclineReady(m_roomId, m_ringEventId);
    } else {
        emit nativeHangupReady(m_nativeCall);
    }
    endNative(QString());
}

void CallEngine::endNative(const QString &status)
{
    if (!status.isEmpty()) {
        setStatus(status);
    }
    m_audioRouter.stop();
    stopQuietly();
}

void CallEngine::onNativeState(const QString &roomId, quint64 call, const QString &state,
                               const QString &reason, int encrypted)
{
    // A late event of the call before belongs to nobody.
    if (!m_native || call != m_nativeCall || roomId != m_roomId
        || m_state == QLatin1String("idle")) {
        return;
    }
    if (encrypted >= 0 && m_unencrypted != (encrypted == 0)) {
        m_unencrypted = encrypted == 0;
        emit callChanged();
    }
    if (state == QLatin1String("connected")) {
        if (m_state != QLatin1String("active")) {
            m_audioRouter.start();
            setState(QStringLiteral("active"));
            // The SFU sees every frame where the room is not encrypted.
            setStatus(encrypted != 0 ? tr("connected") : tr("connected — not end-to-end encrypted"));
        }
    } else if (state == QLatin1String("connecting") && m_state == QLatin1String("calling")) {
        setStatus(tr("ringing"));
    } else if (state == QLatin1String("ended")) {
        QString text;
        if (reason == QLatin1String("declined")) {
            text = tr("declined");
        } else if (reason == QLatin1String("unanswered")) {
            text = tr("no answer");
        } else if (reason == QLatin1String("remote_hangup")) {
            text = tr("the other side hung up");
        } else if (reason == QLatin1String("failed")) {
            setFailure(tr("the call could not be connected"));
        }
        emit nativeHangupReady(m_nativeCall);
        endNative(text);
    }
}

void CallEngine::onNativeDeclined(const QString &roomId, const QString &ring)
{
    if (m_native && m_state == QLatin1String("ringing") && roomId == m_roomId && ring == m_ringEventId) {
        endNative(tr("declined on another device"));
    }
}

void CallEngine::onNativeMember(const QString &roomId, const QString &sender, bool live,
                                const QString &ownUser)
{
    if (!m_native || m_state != QLatin1String("ringing") || roomId != m_roomId) {
        return;
    }
    if (!live && sender == m_peer) {
        // A classic invite may follow the leave in the same breath and take the page over.
        const QString ring = m_ringEventId;
        QTimer::singleShot(kLeaveGraceMs, this, [this, ring]() {
            if (m_native && m_state == QLatin1String("ringing") && m_ringEventId == ring) {
                endNative(tr("the other side hung up"));
            }
        });
    } else if (live && sender == ownUser) {
        endNative(tr("answered on another device"));
    }
}

void CallEngine::onNativeFailed(const QString &command)
{
    if (command == QLatin1String("rtc.pick")) {
        // No answer about the wire: classic where it is on, otherwise the reason.
        onNativePicked(m_roomId, false, false, -1, QStringLiteral("unknown"));
        return;
    }
    if (m_native && command == QLatin1String("rtc.start")) {
        setFailure(tr("the call could not be connected"));
        emit nativeHangupReady(m_nativeCall);
        endNative(QString());
    }
}

void CallEngine::setVideo(bool on)
{
    // Still choosing the wire: the choice rides on the ring (a video intent).
    if (m_picking && m_state == QLatin1String("calling")) {
        if (on && !CameraSource::isAvailable()) {
            setStatus(tr("no camera"));
            return;
        }
        m_pickVideo = on;
        m_withVideo = on;
        setSpeaker(on);
        emit callChanged();
        return;
    }
    if (!m_native && m_dialPending) {
        // The classic wire before its invitation: the camera goes into the offer.
        if (!on) {
            return;
        }
        if (!CameraSource::isAvailable()) {
            setStatus(tr("no camera"));
            return;
        }
        m_withVideo = true;
        m_pickVideo = true;
        classicDial();
        return;
    }
    if (m_native && m_dialPending) {
        if (!on) {
            return;
        }
        if (!CameraSource::isAvailable()) {
            setStatus(tr("no camera"));
            return;
        }
        // The camera before the ring: it goes out as a video call, now.
        m_withVideo = true;
        m_nativeCameraFrames = 0;
        setSpeaker(true);
        m_camera.open(m_lens);
        m_cameraRetry.start();
        m_cameraWatchdog.start();
        emit callChanged();
        nativeDial();
        return;
    }
    if (!m_native || m_state == QLatin1String("idle") || m_state == QLatin1String("ringing")
        || on == m_withVideo) {
        return;
    }
    if (on && !CameraSource::isAvailable()) {
        setStatus(tr("no camera"));
        return;
    }
    m_withVideo = on;
    if (on) {
        // A picture is looked at, so it is heard from the loudspeaker.
        setSpeaker(true);
        m_nativeCameraFrames = 0;
        m_camera.open(m_lens);
        m_cameraRetry.start();
        m_cameraWatchdog.start();
    } else {
        m_cameraRetry.stop();
        m_cameraWatchdog.stop();
        m_camera.close();
        m_gpuCapture = false;
        m_selfVideo.stop();
    }
    emit callChanged();
    emit nativeVideoReady(on);
}

void CallEngine::onNativeRemoteVideo(bool on, quint64 call)
{
    if (!m_native || call != m_nativeCall || m_remoteCamera == on) {
        return;
    }
    m_remoteCamera = on;
    if (!on) {
        m_remoteVideo.stop();
    }
    emit callChanged();
}

QVariantList CallEngine::lenses() const
{
    return m_native ? CameraSource::lenses() : QVariantList();
}

void CallEngine::setLens(const QString &device)
{
    if (!m_native || m_state == QLatin1String("idle") || m_state == QLatin1String("ringing")) {
        return;
    }
    const QString wanted = device;
    if (m_withVideo && m_camera.device() == wanted) {
        return;
    }
    m_lens = wanted;
    if (!m_withVideo) {
        setVideo(true);
        return;
    }
    // Same publication, another sensor: frames simply come from elsewhere.
    qInfo("xmatic: native call camera switches to %s", qPrintable(wanted));
    m_camera.close();
    m_gpuCapture = false;
    m_nativeCameraFrames = 0;
    m_camera.open(m_lens);
    m_cameraRetry.start();
    m_cameraWatchdog.start();
    emit callChanged();
}

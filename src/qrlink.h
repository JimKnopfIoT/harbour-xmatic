#ifndef QRLINK_H
#define QRLINK_H

#include <QElapsedTimer>
#include <QJsonObject>
#include <QObject>
#include <QQuickItem>
#include <QQuickItemGrabResult>
#include <QSharedPointer>

/// Linking devices by QR code (core/src/qrlogin.rs), as QML calls it:
/// `matrix.qrLink`. Hands finished commands up; the bridge sends them.
class QrLink : public QObject
{
    Q_OBJECT

public:
    explicit QrLink(QObject *parent = nullptr);

    /// Grabs `item` (a viewfinder) and asks the core for a QR code in it. One
    /// frame at a time; false while the last is still being read.
    Q_INVOKABLE bool scanFrame(QQuickItem *item);
    /// This signed-in device lets a new one in: shows a code, or with `scanned`
    /// (from scanned()) uses the new device's.
    Q_INVOKABLE void startGrant(const QString &scanned = QString());
    Q_INVOKABLE void continueGrant();
    Q_INVOKABLE void cancelGrant();
    /// The two digits the other device shows; false if they are not two digits.
    Q_INVOKABLE bool sendCheckCode(const QString &code);

    // From the bridge.
    void handleProgress(const QJsonObject &data);
    void deliverDecoded(const QJsonObject &data);
    void reportFailure(const QString &command, const QString &error);

signals:
    void commandReady(const QString &command, const QJsonObject &arguments);
    /// A code was read from the camera: base64 of its bytes.
    void scanned(const QString &payload);
    /// `role` login or grant; `stage` code (size, modules), scanned, check (code),
    /// waiting (code: the user code), auth (url), syncing, done, failed (message).
    void progress(const QString &role, const QString &stage, int size, const QString &modules,
                  const QString &code, const QString &url, const QString &message);

private:
    QSharedPointer<QQuickItemGrabResult> m_grab;
    QSharedPointer<QQuickItemGrabResult> m_stale;
    bool m_busy = false;
    QElapsedTimer m_busySince;
};

#endif // QRLINK_H

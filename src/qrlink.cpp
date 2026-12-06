#include "qrlink.h"

#include <QImage>
#include <QTimer>

namespace {
/// Frames are read at this width at most: a QR code on a screen needs no more.
const int kScanWidth = 640;
/// A grab that never reported back no longer blocks the next one.
const int kGrabTimeoutMs = 3000;
}

QrLink::QrLink(QObject *parent)
    : QObject(parent)
{
}

bool QrLink::scanFrame(QQuickItem *item)
{
    if (m_busy && m_busySince.elapsed() > kGrabTimeoutMs) {
        // Kept, not freed: the render thread may still be working on it.
        m_stale = m_grab;
        m_busy = false;
    }
    if (!item || m_busy || item->width() <= 0 || item->height() <= 0) {
        return false;
    }
    const qreal scale = qMin<qreal>(1.0, kScanWidth / item->width());
    m_grab = item->grabToImage(QSize(int(item->width() * scale), int(item->height() * scale)));
    if (!m_grab) {
        return false;
    }
    m_busy = true;
    m_busySince.start();
    QQuickItemGrabResult *grab = m_grab.data();
    // Not freed in its own signal: the next grab replaces it.
    connect(grab, &QQuickItemGrabResult::ready, this, [this, grab]() {
        const QImage grey = grab->image().convertToFormat(QImage::Format_Grayscale8);
        // Freed after its own signal, not inside it.
        QTimer::singleShot(0, this, [this, grab]() {
            if (m_grab.data() == grab) {
                m_grab.reset();
            }
        });
        if (grey.isNull()) {
            m_busy = false;
            return;
        }
        // Tight rows: the core reads width * height bytes.
        QByteArray pixels;
        pixels.reserve(grey.width() * grey.height());
        for (int y = 0; y < grey.height(); ++y) {
            pixels.append(reinterpret_cast<const char *>(grey.constScanLine(y)), grey.width());
        }
        QJsonObject arguments;
        arguments.insert(QStringLiteral("image"), QString::fromLatin1(pixels.toBase64()));
        arguments.insert(QStringLiteral("width"), grey.width());
        arguments.insert(QStringLiteral("height"), grey.height());
        emit commandReady(QStringLiteral("qr.decode"), arguments);
    });
    return true;
}

void QrLink::deliverDecoded(const QJsonObject &data)
{
    m_busy = false;
    const QString found = data.value(QStringLiteral("data")).toString();
    if (!found.isEmpty()) {
        emit scanned(found);
    }
}

void QrLink::startGrant(const QString &scanned)
{
    QJsonObject arguments;
    if (!scanned.isEmpty()) {
        arguments.insert(QStringLiteral("scanned"), scanned);
    }
    emit commandReady(QStringLiteral("qr.grant"), arguments);
}

void QrLink::continueGrant()
{
    emit commandReady(QStringLiteral("qr.continue"), QJsonObject());
}

void QrLink::cancelGrant()
{
    emit commandReady(QStringLiteral("qr.cancel"), QJsonObject());
}

bool QrLink::sendCheckCode(const QString &code)
{
    const QString digits = code.trimmed();
    bool ok = false;
    const int value = digits.toInt(&ok);
    if (!ok || digits.size() != 2 || value < 0 || value > 99) {
        return false;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("code"), value);
    emit commandReady(QStringLiteral("qr.checkCode"), arguments);
    return true;
}

void QrLink::handleProgress(const QJsonObject &data)
{
    const QString stage = data.value(QStringLiteral("stage")).toString();
    QString code = data.value(QStringLiteral("code")).toString();
    if (stage == QLatin1String("waiting")) {
        code = data.value(QStringLiteral("userCode")).toString();
    }
    emit progress(data.value(QStringLiteral("role")).toString(), stage,
                  data.value(QStringLiteral("size")).toInt(),
                  data.value(QStringLiteral("modules")).toString(), code,
                  data.value(QStringLiteral("url")).toString(),
                  data.value(QStringLiteral("message")).toString());
}

void QrLink::reportFailure(const QString &command, const QString &error)
{
    if (command == QLatin1String("qr.decode")) {
        m_busy = false;
        return;
    }
    emit progress(command == QLatin1String("qr.grant") ? QStringLiteral("grant")
                                                        : QStringLiteral("link"),
                  QStringLiteral("failed"), 0, QString(), QString(), QString(), error);
}

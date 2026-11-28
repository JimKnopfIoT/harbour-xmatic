#include "roomkeyactions.h"

#include "secretpayload.h"

#include <QDate>
#include <QDir>
#include <QStandardPaths>
#include <QUrl>

namespace {

// Same number as MIN_PASSPHRASE in core/src/roomkeys.rs, which decides.
const int minimumPassphrase = 12;

QString documentsPath()
{
    return QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation);
}

}

RoomKeyActions::RoomKeyActions(QObject *parent)
    : QObject(parent)
{
}

int RoomKeyActions::minimumLength() const
{
    return minimumPassphrase;
}

QString RoomKeyActions::folderName() const
{
    return QDir(documentsPath()).dirName();
}

void RoomKeyActions::exportKeys(const QString &passphrase, const QString &repeat)
{
    if (m_busy) {
        return;
    }
    // Both wiped on every way out, and only after the send: they may share a buffer.
    const auto wipeBoth = [&passphrase, &repeat]() {
        SecretPayload::wipe(passphrase);
        SecretPayload::wipe(repeat);
    };
    if (passphrase != repeat) {
        wipeBoth();
        emit failed(tr("The two passphrases differ."));
        return;
    }
    if (passphrase.size() < minimumPassphrase || passphrase.trimmed().isEmpty()) {
        wipeBoth();
        emit failed(describe(QStringLiteral("short-passphrase")));
        return;
    }
    const QString directory = documentsPath();
    if (directory.isEmpty() || !QDir().mkpath(directory)) {
        wipeBoth();
        emit failed(describe(QStringLiteral("write-failed")));
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("directory"), directory);
    arguments.insert(QStringLiteral("stem"),
                     QStringLiteral("xmatic-keys-") + QDate::currentDate().toString(Qt::ISODate));
    setBusy(true);
    emit secretCommandReady(QStringLiteral("keys.export"), arguments, passphrase);
    wipeBoth();
}

void RoomKeyActions::importKeys(const QString &fileUrl, const QString &passphrase)
{
    if (m_busy) {
        return;
    }
    const QUrl url(fileUrl);
    const QString path = url.isLocalFile() ? url.toLocalFile() : fileUrl;
    if (path.isEmpty() || !QDir::isAbsolutePath(path)) {
        SecretPayload::wipe(passphrase);
        emit failed(describe(QStringLiteral("read-failed")));
        return;
    }
    if (passphrase.isEmpty()) {
        emit failed(describe(QStringLiteral("empty-passphrase")));
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("path"), path);
    setBusy(true);
    emit secretCommandReady(QStringLiteral("keys.import"), arguments, passphrase);
    SecretPayload::wipe(passphrase);
}

bool RoomKeyActions::deliver(const QString &command, const QJsonObject &data)
{
    if (command == QLatin1String("keys.export")) {
        setBusy(false);
        emit exported(data.value(QStringLiteral("file")).toString(),
                      data.value(QStringLiteral("count")).toInt());
        return true;
    }
    if (command == QLatin1String("keys.import")) {
        setBusy(false);
        emit imported(data.value(QStringLiteral("imported")).toInt(),
                      data.value(QStringLiteral("total")).toInt());
        return true;
    }
    return false;
}

bool RoomKeyActions::deliverError(const QString &command, const QString &code)
{
    if (!command.startsWith(QLatin1String("keys."))) {
        return false;
    }
    setBusy(false);
    emit failed(describe(code));
    return true;
}

void RoomKeyActions::reset()
{
    setBusy(false);
}

void RoomKeyActions::setBusy(bool busy)
{
    if (busy != m_busy) {
        m_busy = busy;
        emit busyChanged();
    }
}

QString RoomKeyActions::describe(const QString &code)
{
    if (code == QLatin1String("short-passphrase")) {
        return tr("The passphrase needs at least %n characters.", nullptr, minimumPassphrase);
    }
    if (code == QLatin1String("empty-passphrase")) {
        return tr("Enter the passphrase first.");
    }
    if (code == QLatin1String("wrong-passphrase")) {
        return tr("Wrong passphrase, or the file was changed.");
    }
    if (code == QLatin1String("not-an-export")) {
        return tr("This is not a room key export.");
    }
    if (code == QLatin1String("damaged")) {
        return tr("The file opens with this passphrase but its content is damaged.");
    }
    if (code == QLatin1String("too-large")) {
        return tr("The file is too large to be a room key export.");
    }
    if (code == QLatin1String("no-keys")) {
        return tr("There are no room keys on this device yet. Nothing was written.");
    }
    if (code == QLatin1String("busy")) {
        return tr("An export or import is already running.");
    }
    if (code == QLatin1String("verify-failed")) {
        return tr("The written file could not be read back, so it was removed. Nothing was kept.");
    }
    if (code == QLatin1String("write-failed")) {
        return tr("The file could not be written.");
    }
    if (code == QLatin1String("read-failed")) {
        return tr("The file could not be read.");
    }
    if (code == QLatin1String("not-signed-in")) {
        return tr("Not signed in.");
    }
    return tr("The room keys could not be imported.");
}

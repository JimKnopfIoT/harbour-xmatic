#include "deviceactions.h"

#include "secretpayload.h"

#include <QJsonArray>
#include <QUrl>

DeviceActions::DeviceActions(QObject *parent)
    : QObject(parent)
{
}

void DeviceActions::refresh()
{
    if (m_loading) {
        return;
    }
    setLoading(true);
    emit commandReady(QStringLiteral("devices.list"), QJsonObject());
}

void DeviceActions::remove(const QString &deviceId, const QString &password)
{
    if (deviceId.isEmpty() || !m_removing.isEmpty()) {
        SecretPayload::wipe(password);
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("deviceId"), deviceId);
    setRemoving(deviceId);
    if (password.isEmpty()) {
        emit commandReady(QStringLiteral("devices.remove"), arguments);
    } else {
        emit secretCommandReady(QStringLiteral("devices.remove"), arguments, password);
        SecretPayload::wipe(password);
    }
}

bool DeviceActions::deliver(const QString &command, const QJsonObject &data)
{
    if (command == QLatin1String("devices.list")) {
        setLoading(false);
        m_devices = data.value(QStringLiteral("devices")).toArray().toVariantList();
        m_oauth = data.value(QStringLiteral("oauth")).toBool();
        emit devicesChanged();
        return true;
    }
    if (command != QLatin1String("devices.remove")) {
        return false;
    }
    const QString target = m_removing;
    setRemoving(QString());
    const QString page = data.value(QStringLiteral("accountPage")).toString();
    if (!page.isEmpty()) {
        const QUrl url(page);
        if (url.isValid() && url.scheme() == QLatin1String("https")) {
            emit accountPageReady(page);
        } else {
            emit failed(describe(QStringLiteral("no-account-page")));
        }
        return true;
    }
    const QString removedId = data.value(QStringLiteral("removed")).toString();
    for (int i = 0; i < m_devices.size(); ++i) {
        if (m_devices.at(i).toMap().value(QStringLiteral("deviceId")).toString() == removedId) {
            m_devices.removeAt(i);
            emit devicesChanged();
            break;
        }
    }
    emit removed(removedId.isEmpty() ? target : removedId);
    return true;
}

bool DeviceActions::deliverError(const QString &command, const QString &code)
{
    if (command == QLatin1String("devices.list")) {
        setLoading(false);
        emit failed(describe(code));
        return true;
    }
    if (command == QLatin1String("devices.remove")) {
        setRemoving(QString());
        emit failed(describe(code));
        return true;
    }
    return false;
}

void DeviceActions::clear()
{
    m_devices.clear();
    m_oauth = false;
    setLoading(false);
    setRemoving(QString());
    emit devicesChanged();
}

void DeviceActions::setLoading(bool loading)
{
    if (loading != m_loading) {
        m_loading = loading;
        emit loadingChanged();
    }
}

void DeviceActions::setRemoving(const QString &deviceId)
{
    if (deviceId != m_removing) {
        m_removing = deviceId;
        emit removingChanged();
    }
}

QString DeviceActions::describe(const QString &code)
{
    if (code == QLatin1String("own-device")) {
        return tr("This device signs out through the sign-out.");
    }
    if (code == QLatin1String("needs-password") || code == QLatin1String("wrong-password")) {
        return tr("The server did not accept the password.");
    }
    if (code == QLatin1String("no-password-flow")) {
        return tr("Your server wants a confirmation this app cannot give. Sign the device out from another client.");
    }
    if (code == QLatin1String("no-account-page")) {
        return tr("Your server names no account page for signing devices out.");
    }
    if (code == QLatin1String("timeout")) {
        return tr("The server did not answer in time.");
    }
    if (code == QLatin1String("not-signed-in")) {
        return tr("Not signed in.");
    }
    return tr("The server refused the request.");
}

#include "serverblock.h"

#include <QJsonArray>

ServerBlock::ServerBlock(QObject *parent)
    : QObject(parent)
{
}

void ServerBlock::load()
{
    if (busy()) {
        return;
    }
    ++m_pending;
    emit changed();
    emit commandReady(QStringLiteral("servers.blockedGet"), QJsonObject());
}

// One change at a time, applied by the core to the server's copy.
void ServerBlock::change(const QString &key, const QString &value)
{
    if (!m_servers.isValid() || busy() || value.trimmed().isEmpty()) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(key, value.trimmed());
    ++m_pending;
    emit changed();
    emit commandReady(QStringLiteral("servers.blockedSet"), arguments);
}

void ServerBlock::add(const QString &entry)
{
    change(QStringLiteral("add"), entry);
}

void ServerBlock::remove(const QString &server)
{
    change(QStringLiteral("remove"), server);
}

bool ServerBlock::deliver(const QString &command, const QJsonObject &data)
{
    if (!command.startsWith(QLatin1String("servers.blocked"))) {
        return false;
    }
    if (m_pending == 0) {
        // An answer for the account that signed out.
        return true;
    }
    --m_pending;
    const QJsonValue servers = data.value(QStringLiteral("servers"));
    m_servers = servers.isArray() ? QVariant(servers.toVariant().toStringList()) : QVariant();
    const QJsonValue serverSide = data.value(QStringLiteral("serverSide"));
    m_serverSide = serverSide.isBool() ? QVariant(serverSide.toBool()) : QVariant();
    emit changed();
    if (command == QLatin1String("servers.blockedSet")) {
        emit saved();
    }
    return true;
}

bool ServerBlock::deliverError(const QString &command, const QString &code)
{
    if (!command.startsWith(QLatin1String("servers.blocked"))) {
        return false;
    }
    if (m_pending == 0) {
        return true;
    }
    --m_pending;
    if (code == QLatin1String("own-server")) {
        emit failed(tr("That is your own homeserver."));
    } else if (code == QLatin1String("bad-entry")) {
        emit failed(tr("That is not a server name. Enter it like matrix.example.org."));
    } else if (code == QLatin1String("too-many")) {
        emit failed(tr("The list is full."));
    } else if (command == QLatin1String("servers.blockedSet")) {
        emit failed(tr("The list could not be changed."));
    }
    emit changed();
    return true;
}

void ServerBlock::abandon()
{
    m_pending = qMax(0, m_pending - 1);
    emit changed();
}

void ServerBlock::clear()
{
    m_servers = QVariant();
    m_serverSide = QVariant();
    m_pending = 0;
    emit changed();
}

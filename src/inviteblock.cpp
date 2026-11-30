#include "inviteblock.h"

InviteBlock::InviteBlock(QObject *parent)
    : QObject(parent)
{
}

void InviteBlock::load()
{
    ++m_pending;
    emit changed();
    emit commandReady(QStringLiteral("invites.blockGet"), QJsonObject());
}

void InviteBlock::setBlocked(bool blocked)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("blocked"), blocked);
    ++m_pending;
    emit changed();
    emit commandReady(QStringLiteral("invites.blockSet"), arguments);
}

void InviteBlock::take(const QJsonObject &data)
{
    const QJsonValue supported = data.value(QStringLiteral("supported"));
    const QJsonValue blocked = data.value(QStringLiteral("blocked"));
    m_supported = supported.isBool() ? QVariant(supported.toBool()) : QVariant();
    m_blocked = blocked.isBool() ? QVariant(blocked.toBool()) : QVariant();
}

bool InviteBlock::deliver(const QString &command, const QJsonObject &data)
{
    if (!command.startsWith(QLatin1String("invites.block"))) {
        return false;
    }
    if (m_pending == 0) {
        // An answer for the account that signed out.
        return true;
    }
    --m_pending;
    take(data);
    emit changed();
    return true;
}

bool InviteBlock::deliverError(const QString &command, const QString &code)
{
    if (!command.startsWith(QLatin1String("invites.block"))) {
        return false;
    }
    if (m_pending == 0) {
        return true;
    }
    --m_pending;
    if (code == QLatin1String("unsupported")) {
        m_supported = false;
        emit failed(tr("Your homeserver does not support blocking invitations."));
    } else if (command == QLatin1String("invites.blockSet")) {
        // A write that timed out may still have landed; the reload below says.
        emit failed(tr("The setting could not be changed."));
    }
    emit changed();
    // What the server holds now, not what was asked for.
    if (command == QLatin1String("invites.blockSet") && code != QLatin1String("unsupported")) {
        load();
    }
    return true;
}

void InviteBlock::abandon()
{
    m_pending = qMax(0, m_pending - 1);
    emit changed();
}

void InviteBlock::clear()
{
    m_supported = QVariant();
    m_blocked = QVariant();
    m_pending = 0;
    emit changed();
}

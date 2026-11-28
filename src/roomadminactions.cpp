#include "roomadminactions.h"

#include <QJsonArray>
#include <QRegularExpression>

RoomAdminActions::RoomAdminActions(QObject *parent)
    : QObject(parent)
{
}

void RoomAdminActions::issue(const QString &command, const QJsonObject &arguments)
{
    ++m_pending;
    emit busyChanged();
    emit commandReady(command, arguments);
}

void RoomAdminActions::load(const QString &roomId)
{
    if (roomId != m_roomId) {
        m_roomId = roomId;
        m_info.clear();
        m_knocks.clear();
        emit infoChanged();
        emit knocksChanged();
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    issue(QStringLiteral("roomAdmin.load"), arguments);
}

void RoomAdminActions::setJoinRule(const QString &roomId, const QString &rule, const QStringList &spaces)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("rule"), rule);
    arguments.insert(QStringLiteral("spaces"), QJsonArray::fromStringList(spaces));
    issue(QStringLiteral("roomAdmin.setJoinRule"), arguments);
}

void RoomAdminActions::setHistory(const QString &roomId, const QString &visibility)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("visibility"), visibility);
    issue(QStringLiteral("roomAdmin.setHistory"), arguments);
}

void RoomAdminActions::addAlias(const QString &roomId, const QString &localPart)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("localPart"), localPart.trimmed());
    issue(QStringLiteral("roomAdmin.addAlias"), arguments);
}

void RoomAdminActions::removeAlias(const QString &roomId, const QString &alias)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("alias"), alias);
    issue(QStringLiteral("roomAdmin.removeAlias"), arguments);
}

void RoomAdminActions::setCanonical(const QString &roomId, const QString &alias)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("alias"), alias);
    issue(QStringLiteral("roomAdmin.setCanonical"), arguments);
}

QJsonArray RoomAdminActions::entries(const QString &text)
{
    QJsonArray out;
    const QStringList parts = text.split(QRegularExpression(QStringLiteral("[\\s,]+")),
                                         QString::SkipEmptyParts);
    for (const QString &part : parts) {
        out.append(part);
    }
    return out;
}

void RoomAdminActions::setServerAcl(const QString &roomId, const QString &allow,
                                    const QString &deny, bool allowIpLiterals)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("allow"), entries(allow));
    arguments.insert(QStringLiteral("deny"), entries(deny));
    arguments.insert(QStringLiteral("allowIpLiterals"), allowIpLiterals);
    issue(QStringLiteral("roomAdmin.setServerAcl"), arguments);
}

void RoomAdminActions::upgrade(const QString &roomId, const QString &version)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("version"), version.trimmed());
    issue(QStringLiteral("roomAdmin.upgrade"), arguments);
}

void RoomAdminActions::loadKnocks(const QString &roomId)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    issue(QStringLiteral("roomAdmin.knocks"), arguments);
}

void RoomAdminActions::answerKnock(const QString &roomId, const QString &userId, bool accept,
                                   const QString &reason)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("userId"), userId);
    arguments.insert(QStringLiteral("accept"), accept);
    if (!reason.trimmed().isEmpty()) {
        arguments.insert(QStringLiteral("reason"), reason.trimmed());
    }
    issue(QStringLiteral("roomAdmin.answerKnock"), arguments);
}

void RoomAdminActions::knock(const QString &target, const QString &reason)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("target"), target.trimmed());
    if (!reason.trimmed().isEmpty()) {
        arguments.insert(QStringLiteral("reason"), reason.trimmed());
    }
    issue(QStringLiteral("roomAdmin.knock"), arguments);
}

void RoomAdminActions::redactRecent(const QString &roomId, const QString &userId, const QString &reason)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("userId"), userId);
    if (!reason.trimmed().isEmpty()) {
        arguments.insert(QStringLiteral("reason"), reason.trimmed());
    }
    issue(QStringLiteral("roomAdmin.redactRecent"), arguments);
}

bool RoomAdminActions::deliver(const QString &command, const QJsonObject &data)
{
    if (!command.startsWith(QLatin1String("roomAdmin."))) {
        return false;
    }
    m_pending = qMax(0, m_pending - 1);
    emit busyChanged();

    if (command == QLatin1String("roomAdmin.load")) {
        if (data.value(QStringLiteral("roomId")).toString() == m_roomId) {
            m_info = data.toVariantMap();
            emit infoChanged();
        }
        return true;
    }
    if (command == QLatin1String("roomAdmin.knocks")) {
        if (data.value(QStringLiteral("roomId")).toString() == m_roomId) {
            m_knocks = data.value(QStringLiteral("knocks")).toArray().toVariantList();
            emit knocksChanged();
        }
        return true;
    }
    if (command == QLatin1String("roomAdmin.upgrade")) {
        emit upgraded(data.value(QStringLiteral("replacement")).toString());
        return true;
    }
    if (command == QLatin1String("roomAdmin.knock")) {
        emit knocked(data.value(QStringLiteral("roomId")).toString());
        return true;
    }
    if (command == QLatin1String("roomAdmin.redactRecent")) {
        emit redacted(data.value(QStringLiteral("redacted")).toInt(),
                      data.value(QStringLiteral("failed")).toInt());
        return true;
    }
    if (command == QLatin1String("roomAdmin.answerKnock")) {
        const QString userId = data.value(QStringLiteral("userId")).toString();
        for (int i = 0; i < m_knocks.size(); ++i) {
            if (m_knocks.at(i).toMap().value(QStringLiteral("userId")).toString() == userId) {
                m_knocks.removeAt(i);
                emit knocksChanged();
                break;
            }
        }
    }
    emit changed(command);
    // What the server holds now, not what was asked for.
    if (!m_roomId.isEmpty() && command != QLatin1String("roomAdmin.answerKnock")) {
        load(m_roomId);
    }
    return true;
}

bool RoomAdminActions::deliverError(const QString &command, const QString &code)
{
    if (!command.startsWith(QLatin1String("roomAdmin."))) {
        return false;
    }
    m_pending = qMax(0, m_pending - 1);
    emit busyChanged();
    emit failed(command, describe(code));
    return true;
}

void RoomAdminActions::clear()
{
    m_info.clear();
    m_knocks.clear();
    m_roomId.clear();
    m_pending = 0;
    emit infoChanged();
    emit knocksChanged();
    emit busyChanged();
}

QString RoomAdminActions::describe(const QString &code)
{
    if (code == QLatin1String("not-allowed")) {
        return tr("Your role in this room does not allow that.");
    }
    if (code == QLatin1String("locks-out")) {
        return tr("These lists would shut out your own server. Nobody here could undo that, so nothing was sent.");
    }
    if (code == QLatin1String("unsupported")) {
        return tr("This room or server does not support that.");
    }
    if (code == QLatin1String("unknown-state")) {
        return tr("The server could not be asked about the current setting, so nothing was changed.");
    }
    if (code == QLatin1String("taken")) {
        return tr("This address is already taken.");
    }
    if (code == QLatin1String("bad-value")) {
        return tr("That value is not valid here.");
    }
    if (code == QLatin1String("not-joined")) {
        return tr("Only a joined room can be changed.");
    }
    if (code == QLatin1String("not-signed-in")) {
        return tr("Not signed in.");
    }
    return tr("The server refused the request.");
}

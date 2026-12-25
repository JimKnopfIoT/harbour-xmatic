#include "joinactions.h"

static const QString Accept = QStringLiteral("room.join");
static const QString ByAddress = QStringLiteral("room.joinByAlias");
static const QString Follow = QStringLiteral("room.followSuccessor");

JoinActions::JoinActions(QObject *parent)
    : QObject(parent)
{
}

void JoinActions::accept(const QString &roomId)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    emit commandReady(Accept, arguments);
}

void JoinActions::byAddress(const QString &address)
{
    if (address.trimmed().isEmpty()) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("alias"), address.trimmed());
    emit commandReady(ByAddress, arguments);
}

void JoinActions::followSuccessor(const QString &roomId)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    emit commandReady(Follow, arguments);
}

bool JoinActions::handles(const QString &command)
{
    return command == Accept || command == ByAddress || command == Follow;
}

void JoinActions::sent(quint64 id, const QString &command, const QJsonObject &arguments)
{
    m_pending.insert(id, command == Accept ? arguments.value(QStringLiteral("roomId")).toString()
                                           : QString());
}

bool JoinActions::deliver(quint64 id, const QString &command, const QJsonObject &data)
{
    if (!handles(command)) {
        return false;
    }
    // Unknown: an answer for the account that signed out.
    if (m_pending.remove(id) > 0 && command == Follow) {
        emit successorReady(data.value(QStringLiteral("roomId")).toString());
    }
    return true;
}

bool JoinActions::deliverError(quint64 id, const QString &command, const QString &error)
{
    if (!handles(command)) {
        return false;
    }
    if (!m_pending.contains(id)) {
        return true;
    }
    const QString roomId = m_pending.take(id);
    // Cut off by a sign-out, which says so itself.
    if (error != QLatin1String("signed out")) {
        emit failed(roomId, describe(error.section(QLatin1Char('\n'), 0, 0)));
    }
    return true;
}

void JoinActions::abandon(quint64 id)
{
    if (m_pending.contains(id)) {
        emit failed(m_pending.take(id), describe(QStringLiteral("no-answer")));
    }
}

void JoinActions::clear()
{
    m_pending.clear();
}

QString JoinActions::describe(const QString &code)
{
    if (code == QLatin1String("bad-address")) {
        return tr("This is not a valid room address. It looks like #room:server.");
    }
    if (code == QLatin1String("not-found")) {
        return tr("The room was not found. Check the address; its server may also be unreachable.");
    }
    if (code == QLatin1String("refused")) {
        return tr("You cannot join this room. It needs an invitation, or you are banned from it.");
    }
    if (code == QLatin1String("unreachable")) {
        return tr("Joining did not work: a server could not be reached or is overloaded. Try again later.");
    }
    if (code == QLatin1String("offline")) {
        return tr("Your homeserver cannot be reached. Check your connection.");
    }
    if (code == QLatin1String("no-answer")) {
        return tr("The server has not answered yet. If the join still goes through, the room appears in the list later.");
    }
    return tr("Could not join the room. The error log under Account has the details.");
}

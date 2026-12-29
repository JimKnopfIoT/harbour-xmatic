#include "invitations.h"

#include <QJsonArray>

static const QString Details = QStringLiteral("invitation.details");
static const QString Shared = QStringLiteral("invitation.sharedRooms");
static const QString Send = QStringLiteral("invitation.send");

static QStringList namesIn(const QJsonObject &data)
{
    QStringList names;
    for (const QJsonValue &name : data.value(QStringLiteral("sharedRooms")).toArray()) {
        names.append(name.toString());
    }
    return names;
}

Invitations::Invitations(QObject *parent)
    : QObject(parent)
{
}

void Invitations::load(const QString &roomId)
{
    if (roomId.isEmpty()) {
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    emit commandReady(Details, arguments);
    emit commandReady(Shared, arguments);
}

void Invitations::invite(const QString &roomId, const QString &userId, const QString &reason)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("userId"), userId);
    arguments.insert(QStringLiteral("reason"), reason);
    emit commandReady(Send, arguments);
}

bool Invitations::handles(const QString &command)
{
    return command == Details || command == Shared || command == Send;
}

void Invitations::sent(quint64 id, const QString &command, const QJsonObject &arguments)
{
    const QString roomId = arguments.value(QStringLiteral("roomId")).toString();
    if (command == Shared) {
        m_asking.insert(id, roomId);
    } else if (command == Send) {
        m_inviting.insert(id, qMakePair(roomId, arguments.value(QStringLiteral("userId")).toString()));
    } else {
        m_loading.insert(id, roomId);
    }
}

bool Invitations::deliver(quint64 id, const QString &command, const QJsonObject &data)
{
    if (!handles(command)) {
        return false;
    }
    // Unknown: an answer for the account that signed out.
    if (m_loading.contains(id)) {
        emit details(m_loading.take(id), data.toVariantMap());
    } else if (m_asking.contains(id)) {
        emit sharedRooms(m_asking.take(id), namesIn(data),
                         data.value(QStringLiteral("complete")).toBool());
    } else if (m_inviting.contains(id)) {
        const QPair<QString, QString> whom = m_inviting.take(id);
        const QJsonObject doubt = data.value(QStringLiteral("doubt")).toObject();
        if (doubt.isEmpty()) {
            emit invited(whom.first, whom.second);
            noteOutcome(data);
        } else {
            emit doubted(whom.first, whom.second,
                         doubt.value(QStringLiteral("suggestions")).toArray().toVariantList());
        }
    }
    return true;
}

void Invitations::noteOutcome(const QJsonObject &data)
{
    const QString note = data.value(QStringLiteral("note")).toString();
    if (!note.isEmpty()) {
        emit incomplete(note);
    }
}

bool Invitations::deliverError(quint64 id, const QString &command, const QString &error)
{
    if (!handles(command)) {
        return false;
    }
    if (error == QLatin1String("signed out")) {
        m_inviting.remove(id);
    }
    failInvite(id, error);
    abandon(id);
    return true;
}

void Invitations::abandon(quint64 id)
{
    m_loading.remove(id);
    failInvite(id, QStringLiteral("no-answer"));
    if (m_asking.contains(id)) {
        emit sharedRooms(m_asking.take(id), QStringList(), false);
    }
}

void Invitations::clear()
{
    m_loading.clear();
    m_asking.clear();
    m_inviting.clear();
}

void Invitations::failInvite(quint64 id, const QString &code)
{
    if (m_inviting.contains(id)) {
        const QPair<QString, QString> whom = m_inviting.take(id);
        emit inviteFailed(whom.first, whom.second, describe(code));
    }
}

QString Invitations::describe(const QString &code)
{
    if (code == QLatin1String("bad-user")) {
        return tr("This is not a valid address. It looks like @name:server.");
    }
    if (code == QLatin1String("refused")) {
        return tr("The server refused the invitation. You may not be allowed to invite here, or the person is already in the room or banned from it.");
    }
    if (code == QLatin1String("no-answer")) {
        return tr("The server did not answer. Check whether the invitation arrived before you try again.");
    }
    if (code == QLatin1String("too-long")) {
        return tr("The message with the invitation is too long.");
    }
    return tr("The invitation could not be sent. Try again later.");
}

#include "reportactions.h"

ReportActions::ReportActions(QObject *parent)
    : QObject(parent)
{
}

void ReportActions::issue(const QString &command, QJsonObject arguments, const QString &reason)
{
    arguments.insert(QStringLiteral("reason"), reason.trimmed());
    ++m_pending;
    emit commandReady(command, arguments);
}

void ReportActions::reportInvite(const QString &roomId, const QString &reason)
{
    if (m_inviting.contains(roomId)) {
        return;
    }
    m_inviting.insert(roomId);
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    issue(QStringLiteral("report.invite"), arguments, reason);
}

void ReportActions::reportEvent(const QString &roomId, const QString &eventId, const QString &reason)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("roomId"), roomId);
    arguments.insert(QStringLiteral("eventId"), eventId);
    issue(QStringLiteral("report.event"), arguments, reason);
}

void ReportActions::reportUser(const QString &userId, const QString &reason)
{
    QJsonObject arguments;
    arguments.insert(QStringLiteral("userId"), userId);
    issue(QStringLiteral("report.user"), arguments, reason);
}

bool ReportActions::deliver(const QString &command, const QJsonObject &data)
{
    if (!command.startsWith(QLatin1String("report."))) {
        return false;
    }
    if (m_pending == 0) {
        // An answer for the account that signed out.
        return true;
    }
    --m_pending;
    if (command == QLatin1String("report.invite")) {
        m_inviting.remove(data.value(QStringLiteral("roomId")).toString());
        const QString reported = data.value(QStringLiteral("reported")).toString();
        if (!data.value(QStringLiteral("open")).toBool(true) && !data.value(QStringLiteral("declined")).toBool()) {
            // Accepted meanwhile: nothing was declined, and nothing is open either.
            emit done(command, reported == QLatin1String("none") ? describe(QStringLiteral("not-invited"))
                                                                 : tr("Reported to your homeserver."));
            return true;
        }
        emit done(command, describeInvite(reported, data.value(QStringLiteral("declined")).toBool()));
        return true;
    }
    emit done(command, tr("Reported to your homeserver."));
    return true;
}

QString ReportActions::describeInvite(const QString &reported, bool declined)
{
    const bool sent = reported == QLatin1String("room") || reported == QLatin1String("inviter");
    if (!declined) {
        return sent ? tr("Reported to your homeserver, but the invitation could not be declined. It is still open.")
                    : tr("Neither the report nor the decline went through. The invitation is still open.");
    }
    if (reported == QLatin1String("room")) {
        return tr("Reported to your homeserver and declined.");
    }
    if (reported == QLatin1String("inviter")) {
        return tr("Your homeserver cannot take reports of rooms, so the person who invited you was reported. The invitation is declined.");
    }
    return tr("Declined, but the report could not be sent.");
}

bool ReportActions::deliverError(const QString &command, const QString &code)
{
    if (!command.startsWith(QLatin1String("report."))) {
        return false;
    }
    if (m_pending == 0) {
        return true;
    }
    --m_pending;
    if (command == QLatin1String("report.invite")) {
        // The refusals carry no room; nothing was sent for any of them.
        m_inviting.clear();
    }
    emit failed(command, describe(code));
    return true;
}

void ReportActions::abandon(const QString &command)
{
    m_pending = qMax(0, m_pending - 1);
    if (command == QLatin1String("report.invite")) {
        m_inviting.clear();
    }
}

void ReportActions::clear()
{
    m_pending = 0;
    m_inviting.clear();
}

QString ReportActions::describe(const QString &code)
{
    if (code == QLatin1String("unsupported")) {
        return tr("Your homeserver does not accept this kind of report.");
    }
    if (code == QLatin1String("too-long")) {
        return tr("The reason is too long.");
    }
    if (code == QLatin1String("not-invited")) {
        return tr("This invitation is no longer open.");
    }
    if (code == QLatin1String("not-joined")) {
        return tr("Only messages in a room you are in can be reported.");
    }
    if (code == QLatin1String("bad-user")) {
        return tr("This address cannot be reported.");
    }
    if (code == QLatin1String("not-signed-in")) {
        return tr("Not signed in.");
    }
    return tr("The report could not be sent.");
}

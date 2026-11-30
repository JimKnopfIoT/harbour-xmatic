#ifndef REPORTACTIONS_H
#define REPORTACTIONS_H

#include <QJsonObject>
#include <QObject>
#include <QSet>

/// `matrix.reports`: reports to the own homeserver's moderators. An invitation
/// is reported and declined in one command, each half answered.
class ReportActions : public QObject
{
    Q_OBJECT

public:
    explicit ReportActions(QObject *parent = nullptr);

    Q_INVOKABLE void reportInvite(const QString &roomId, const QString &reason = QString());
    Q_INVOKABLE void reportEvent(const QString &roomId, const QString &eventId,
                                 const QString &reason = QString());
    Q_INVOKABLE void reportUser(const QString &userId, const QString &reason = QString());

    bool deliver(const QString &command, const QJsonObject &data);
    bool deliverError(const QString &command, const QString &code);
    /// The bridge gave up on an answer: its guards must not outlive it.
    void abandon(const QString &command);
    void clear();

signals:
    void commandReady(const QString &command, const QJsonObject &arguments);
    /// `message` is the line to show.
    void done(const QString &command, const QString &message);
    void failed(const QString &command, const QString &message);

private:
    void issue(const QString &command, QJsonObject arguments, const QString &reason);
    static QString describe(const QString &code);
    static QString describeInvite(const QString &reported, bool declined);

    int m_pending = 0;
    /// Invitations with a report under way: a second tap must not report twice.
    QSet<QString> m_inviting;
};

#endif // REPORTACTIONS_H

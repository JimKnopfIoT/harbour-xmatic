#ifndef INVITATIONS_H
#define INVITATIONS_H

#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QPair>
#include <QStringList>
#include <QVariantMap>

/// `matrix.invitations`: who sent an invitation and which rooms are shared with
/// them, and the way out: inviting with a message.
class Invitations : public QObject
{
    Q_OBJECT

public:
    explicit Invitations(QObject *parent = nullptr);

    /// Answered by details() at once and by sharedRooms() after the server.
    Q_INVOKABLE void load(const QString &roomId);

    /// Invites with a message, which is not encrypted; empty is allowed.
    Q_INVOKABLE void invite(const QString &roomId, const QString &userId,
                            const QString &reason);

    static bool handles(const QString &command);
    /// A refusal in a sentence; for a direct chat with a message too.
    static QString describe(const QString &code);
    void sent(quint64 id, const QString &command, const QJsonObject &arguments);
    bool deliver(quint64 id, const QString &command, const QJsonObject &data);
    bool deliverError(quint64 id, const QString &command, const QString &error);
    /// The bridge gave up on an answer.
    void abandon(quint64 id);
    void clear();

    void noteOutcome(const QJsonObject &data);

signals:
    void commandReady(const QString &command, const QJsonObject &arguments);
    void details(const QString &roomId, const QVariantMap &inviter);
    /// `complete` is false where the server did not say: none known is not none.
    void sharedRooms(const QString &roomId, const QStringList &names, bool complete);
    void invited(const QString &roomId, const QString &userId);
    /// Invited, but without the earlier messages (`noHistory`) or without the message (`noMessage`).
    void incomplete(const QString &note);
    /// Not invited yet: nobody has `userId`, the suggestions exist.
    void doubted(const QString &roomId, const QString &userId, const QVariantList &suggestions);
    void inviteFailed(const QString &roomId, const QString &userId, const QString &message);

private:
    void failInvite(quint64 id, const QString &code);

    /// Invitations on their way out: room and person.
    QHash<quint64, QPair<QString, QString>> m_inviting;
    /// Command id to room id, for the questions about shared rooms only.
    QHash<quint64, QString> m_asking;
    /// The same for the details.
    QHash<quint64, QString> m_loading;
};

#endif // INVITATIONS_H

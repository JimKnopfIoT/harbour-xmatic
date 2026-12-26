#ifndef JOINACTIONS_H
#define JOINACTIONS_H

#include <QHash>
#include <QJsonObject>
#include <QObject>

/// `matrix.joins`: every way into a room. The dialog it began in is closed by
/// the time an answer comes, so the main window shows the failure.
class JoinActions : public QObject
{
    Q_OBJECT

public:
    explicit JoinActions(QObject *parent = nullptr);

    /// Accepts an invitation or joins a known room.
    Q_INVOKABLE void accept(const QString &roomId);
    /// Joins by address, for example "#room:server", or by room id.
    Q_INVOKABLE void byAddress(const QString &address);
    /// The room at an address, joined first where needed; answered by opened().
    Q_INVOKABLE void open(const QString &address);
    /// Joins the room that replaced this one; answered by successorReady().
    Q_INVOKABLE void followSuccessor(const QString &roomId);

    static bool handles(const QString &command);
    void sent(quint64 id, const QString &command, const QJsonObject &arguments);
    bool deliver(quint64 id, const QString &command, const QJsonObject &data);
    bool deliverError(quint64 id, const QString &command, const QString &error);
    /// The bridge gave up on an answer.
    void abandon(quint64 id);
    void clear();

signals:
    void commandReady(const QString &command, const QJsonObject &arguments);
    void successorReady(const QString &roomId);
    void opened(const QString &address, const QString &roomId);
    /// Beside failed(), for the page that asked.
    void openFailed(const QString &address);
    /// `roomId` is the invitation's room, empty for the other ways.
    void failed(const QString &roomId, const QString &message);

private:
    static QString describe(const QString &code);
    void fail(quint64 id, const QString &code);

    /// Joins under way; the room for an accepted invitation.
    QHash<quint64, QString> m_pending;
    /// Of those, the ones whose room is to be opened, by address.
    QHash<quint64, QString> m_opening;
};

#endif // JOINACTIONS_H

#ifndef ROOMADMINACTIONS_H
#define ROOMADMINACTIONS_H

#include <QJsonArray>
#include <QJsonObject>
#include <QObject>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

/// `matrix.roomAdmin`: join rule, history, addresses, server access, upgrade,
/// requests to join and removing recent messages. No diff follows any of
/// these, so the page's state is reloaded on every reply.
class RoomAdminActions : public QObject
{
    Q_OBJECT
    Q_PROPERTY(QVariantMap info READ info NOTIFY infoChanged)
    Q_PROPERTY(QVariantList knocks READ knocks NOTIFY knocksChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)

public:
    explicit RoomAdminActions(QObject *parent = nullptr);

    QVariantMap info() const { return m_info; }
    QVariantList knocks() const { return m_knocks; }
    bool busy() const { return m_pending > 0; }

    Q_INVOKABLE void load(const QString &roomId);
    Q_INVOKABLE void setJoinRule(const QString &roomId, const QString &rule,
                                 const QStringList &spaces = QStringList());
    Q_INVOKABLE void setHistory(const QString &roomId, const QString &visibility);
    Q_INVOKABLE void addAlias(const QString &roomId, const QString &localPart);
    Q_INVOKABLE void removeAlias(const QString &roomId, const QString &alias);
    Q_INVOKABLE void setCanonical(const QString &roomId, const QString &alias);
    /// One server per line or comma; empty lines are dropped.
    Q_INVOKABLE void setServerAcl(const QString &roomId, const QString &allow,
                                  const QString &deny, bool allowIpLiterals);
    Q_INVOKABLE void upgrade(const QString &roomId, const QString &version);
    Q_INVOKABLE void loadKnocks(const QString &roomId);
    Q_INVOKABLE void answerKnock(const QString &roomId, const QString &userId, bool accept,
                                 const QString &reason = QString());
    Q_INVOKABLE void knock(const QString &target, const QString &reason = QString());
    Q_INVOKABLE void redactRecent(const QString &roomId, const QString &userId,
                                  const QString &reason = QString());

    bool deliver(const QString &command, const QJsonObject &data);
    bool deliverError(const QString &command, const QString &code);
    void clear();

signals:
    void infoChanged();
    void knocksChanged();
    void busyChanged();
    void commandReady(const QString &command, const QJsonObject &arguments);
    void changed(const QString &command);
    void upgraded(const QString &replacementRoomId);
    void knocked(const QString &roomId);
    void redacted(int count, int refused);
    void failed(const QString &command, const QString &message);

private:
    void issue(const QString &command, const QJsonObject &arguments);
    static QString describe(const QString &code);
    static QJsonArray entries(const QString &text);

    QVariantMap m_info;
    QVariantList m_knocks;
    QString m_roomId;
    int m_pending = 0;
};

#endif // ROOMADMINACTIONS_H

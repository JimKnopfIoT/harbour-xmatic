#ifndef INVITEBLOCK_H
#define INVITEBLOCK_H

#include <QJsonObject>
#include <QObject>
#include <QVariant>

/// `matrix.inviteBlock`: the homeserver refuses every invitation. `supported`
/// and `blocked` stay undefined until the server has answered.
class InviteBlock : public QObject
{
    Q_OBJECT
    Q_PROPERTY(QVariant supported READ supported NOTIFY changed)
    Q_PROPERTY(QVariant blocked READ blocked NOTIFY changed)
    Q_PROPERTY(bool busy READ busy NOTIFY changed)

public:
    explicit InviteBlock(QObject *parent = nullptr);

    QVariant supported() const { return m_supported; }
    QVariant blocked() const { return m_blocked; }
    bool busy() const { return m_pending > 0; }

    Q_INVOKABLE void load();
    Q_INVOKABLE void setBlocked(bool blocked);

    bool deliver(const QString &command, const QJsonObject &data);
    bool deliverError(const QString &command, const QString &code);
    /// The bridge gave up on an answer: `busy` must not outlive it.
    void abandon();
    void clear();

signals:
    void changed();
    void commandReady(const QString &command, const QJsonObject &arguments);
    void failed(const QString &message);

private:
    void take(const QJsonObject &data);

    QVariant m_supported;
    QVariant m_blocked;
    int m_pending = 0;
};

#endif // INVITEBLOCK_H

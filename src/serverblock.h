#ifndef SERVERBLOCK_H
#define SERVERBLOCK_H

#include <QJsonObject>
#include <QObject>
#include <QStringList>
#include <QVariant>

/// `matrix.blockedServers`: invitations from these servers are declined unseen.
/// `servers` is undefined until the server answered; `serverSide` says it enforces too.
class ServerBlock : public QObject
{
    Q_OBJECT
    Q_PROPERTY(QVariant servers READ servers NOTIFY changed)
    Q_PROPERTY(QVariant serverSide READ serverSide NOTIFY changed)
    Q_PROPERTY(bool busy READ busy NOTIFY changed)

public:
    explicit ServerBlock(QObject *parent = nullptr);

    QVariant servers() const { return m_servers; }
    QVariant serverSide() const { return m_serverSide; }
    bool busy() const { return m_pending > 0; }

    Q_INVOKABLE void load();
    Q_INVOKABLE void add(const QString &entry);
    Q_INVOKABLE void remove(const QString &server);

    bool deliver(const QString &command, const QJsonObject &data);
    bool deliverError(const QString &command, const QString &code);
    /// The bridge gave up on an answer: `busy` must not outlive it.
    void abandon();
    void clear();

signals:
    void changed();
    void commandReady(const QString &command, const QJsonObject &arguments);
    void failed(const QString &message);
    /// A change went through; the field may be emptied.
    void saved();

private:
    void change(const QString &key, const QString &value);

    QVariant m_servers;
    QVariant m_serverSide;
    int m_pending = 0;
};

#endif // SERVERBLOCK_H

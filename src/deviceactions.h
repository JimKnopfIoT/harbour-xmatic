#ifndef DEVICEACTIONS_H
#define DEVICEACTIONS_H

#include <QJsonObject>
#include <QObject>
#include <QVariantList>

/// `matrix.devices`: the account's devices and signing one of them out. No
/// diff follows a removal, so the row is taken out on the reply.
class DeviceActions : public QObject
{
    Q_OBJECT
    Q_PROPERTY(QVariantList devices READ devices NOTIFY devicesChanged)
    Q_PROPERTY(bool loading READ loading NOTIFY loadingChanged)
    Q_PROPERTY(QString removing READ removing NOTIFY removingChanged)
    Q_PROPERTY(bool oauth READ oauth NOTIFY devicesChanged)

public:
    explicit DeviceActions(QObject *parent = nullptr);

    QVariantList devices() const { return m_devices; }
    bool loading() const { return m_loading; }
    QString removing() const { return m_removing; }
    bool oauth() const { return m_oauth; }

    Q_INVOKABLE void refresh();
    /// `password` only for a password account; an OAuth one answers with its page.
    Q_INVOKABLE void remove(const QString &deviceId, const QString &password);

    bool deliver(const QString &command, const QJsonObject &data);
    bool deliverError(const QString &command, const QString &code);
    void clear();

signals:
    void devicesChanged();
    void loadingChanged();
    void removingChanged();
    void commandReady(const QString &command, const QJsonObject &arguments);
    void secretCommandReady(const QString &command, const QJsonObject &arguments,
                            const QString &password);
    void removed(const QString &deviceId);
    /// The removal happens on the account page; the page asks before opening it.
    void accountPageReady(const QString &url);
    void failed(const QString &message);

private:
    void setLoading(bool loading);
    void setRemoving(const QString &deviceId);
    static QString describe(const QString &code);

    QVariantList m_devices;
    bool m_loading = false;
    QString m_removing;
    bool m_oauth = false;
};

#endif // DEVICEACTIONS_H

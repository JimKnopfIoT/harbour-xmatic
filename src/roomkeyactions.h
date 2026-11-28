#ifndef ROOMKEYACTIONS_H
#define ROOMKEYACTIONS_H

#include <QJsonObject>
#include <QObject>
#include <QString>

/// `matrix.roomKeys`: room key export and import. The passphrase is compared
/// here, handed up once with its own signal and wiped; the core checks again.
class RoomKeyActions : public QObject
{
    Q_OBJECT
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(int minimumLength READ minimumLength CONSTANT)
    Q_PROPERTY(QString folderName READ folderName CONSTANT)

public:
    explicit RoomKeyActions(QObject *parent = nullptr);

    bool busy() const { return m_busy; }
    int minimumLength() const;
    QString folderName() const;

    /// Both entries must match. Into Documents, under a dated new name.
    Q_INVOKABLE void exportKeys(const QString &passphrase, const QString &repeat);
    /// `fileUrl` as the picker hands it.
    Q_INVOKABLE void importKeys(const QString &fileUrl, const QString &passphrase);

    /// Replies to `keys.*`; `false` if it is not one.
    bool deliver(const QString &command, const QJsonObject &data);
    bool deliverError(const QString &command, const QString &code);
    void reset();

signals:
    void busyChanged();
    void secretCommandReady(const QString &command, const QJsonObject &arguments,
                            const QString &passphrase);
    void exported(const QString &fileName, int count);
    void imported(int imported, int total);
    void failed(const QString &message);

private:
    void setBusy(bool busy);
    static QString describe(const QString &code);

    bool m_busy = false;
};

#endif // ROOMKEYACTIONS_H

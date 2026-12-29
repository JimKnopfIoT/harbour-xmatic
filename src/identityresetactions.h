#ifndef IDENTITYRESETACTIONS_H
#define IDENTITYRESETACTIONS_H

#include <QJsonObject>
#include <QObject>
#include <QString>

/// `matrix.identityReset`: the new cross-signing identity behind two
/// confirmations. A password account is asked for its password only once the
/// core said it needs one; nothing is deleted before that answer.
class IdentityResetActions : public QObject
{
    Q_OBJECT
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(bool needsPassword READ needsPassword NOTIFY needsPasswordChanged)
    Q_PROPERTY(QString approvalUrl READ approvalUrl NOTIFY approvalUrlChanged)

public:
    explicit IdentityResetActions(QObject *parent = nullptr);

    bool busy() const { return m_busy; }
    bool needsPassword() const { return m_needsPassword; }
    QString approvalUrl() const { return m_approvalUrl; }

    /// Only after the page's own confirmations; `password` may be empty.
    Q_INVOKABLE void start(const QString &password);
    Q_INVOKABLE void cancel();

    void noteApproval(const QString &url);
    bool deliver(const QString &command, const QJsonObject &data);
    bool deliverError(const QString &command, const QString &code);
    void reset();

signals:
    void busyChanged();
    void needsPasswordChanged();
    void approvalUrlChanged();
    void commandReady(const QString &command, const QJsonObject &arguments);
    void secretCommandReady(const QString &command, const QJsonObject &arguments,
                            const QString &password);
    /// `leftovers`: the new identity stands, the old backup was not removed.
    void done(bool leftovers);
    void failed(const QString &message);

private:
    void setBusy(bool busy);
    void setApprovalUrl(const QString &url);
    static QString describe(const QString &code);

    bool m_busy = false;
    bool m_needsPassword = false;
    QString m_approvalUrl;
};

#endif // IDENTITYRESETACTIONS_H

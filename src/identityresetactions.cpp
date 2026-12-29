#include "identityresetactions.h"

#include "secretpayload.h"

#include <QCoreApplication>
#include <QUrl>

namespace {

// The same word as CONFIRMATION in core/src/identityreset.rs.
const char confirmationWord[] = "reset-identity";

}

IdentityResetActions::IdentityResetActions(QObject *parent)
    : QObject(parent)
{
}

void IdentityResetActions::start(const QString &password)
{
    if (m_busy) {
        SecretPayload::wipe(password);
        return;
    }
    QJsonObject arguments;
    arguments.insert(QStringLiteral("confirm"), QString::fromLatin1(confirmationWord));
    setApprovalUrl(QString());
    setBusy(true);
    if (password.isEmpty()) {
        emit commandReady(QStringLiteral("identity.reset"), arguments);
    } else {
        emit secretCommandReady(QStringLiteral("identity.reset"), arguments, password);
        SecretPayload::wipe(password);
    }
}

void IdentityResetActions::cancel()
{
    if (m_busy) {
        emit commandReady(QStringLiteral("identity.resetCancel"), QJsonObject());
    }
}

void IdentityResetActions::noteApproval(const QString &url)
{
    const QUrl parsed(url);
    if (parsed.isValid() && parsed.scheme() == QLatin1String("https")) {
        setApprovalUrl(url);
    }
}

bool IdentityResetActions::deliver(const QString &command, const QJsonObject &data)
{
    if (command == QLatin1String("identity.resetCancel")) {
        return true;
    }
    if (command != QLatin1String("identity.reset")) {
        return false;
    }
    setBusy(false);
    setApprovalUrl(QString());
    if (m_needsPassword) {
        m_needsPassword = false;
        emit needsPasswordChanged();
    }
    emit done(data.value(QStringLiteral("leftovers")).toBool());
    return true;
}

bool IdentityResetActions::deliverError(const QString &command, const QString &code)
{
    if (command == QLatin1String("identity.resetCancel")) {
        return true;
    }
    if (command != QLatin1String("identity.reset")) {
        return false;
    }
    setBusy(false);
    setApprovalUrl(QString());
    if (code == QLatin1String("needs-password") && !m_needsPassword) {
        m_needsPassword = true;
        emit needsPasswordChanged();
    }
    emit failed(describe(code));
    return true;
}

void IdentityResetActions::reset()
{
    setBusy(false);
    setApprovalUrl(QString());
    if (m_needsPassword) {
        m_needsPassword = false;
        emit needsPasswordChanged();
    }
}

void IdentityResetActions::setBusy(bool busy)
{
    if (busy != m_busy) {
        m_busy = busy;
        emit busyChanged();
    }
}

void IdentityResetActions::setApprovalUrl(const QString &url)
{
    if (url != m_approvalUrl) {
        m_approvalUrl = url;
        emit approvalUrlChanged();
    }
}

QString IdentityResetActions::describe(const QString &code)
{
    if (code == QLatin1String("needs-password")) {
        return tr("Your server wants your password for this. Nothing has been changed yet.");
    }
    if (code == QLatin1String("wrong-password")) {
        return tr("The server did not accept the password. Nothing has been changed.");
    }
    if (code == QLatin1String("cancelled")) {
        return tr("The reset was stopped. Nothing has been changed.");
    }
    if (code == QLatin1String("timeout")) {
        return tr("No approval arrived in time. Nothing has been changed.");
    }
    if (code == QLatin1String("offline")) {
        return QCoreApplication::translate("DeviceActions", "The server did not answer in time.");
    }
    if (code == QLatin1String("busy")) {
        return tr("A reset is already running.");
    }
    if (code == QLatin1String("no-approval-page")) {
        return tr("Your server named no secure page to approve the reset.");
    }
    if (code == QLatin1String("not-confirmed")) {
        return tr("The reset was not confirmed.");
    }
    if (code == QLatin1String("not-signed-in")) {
        return tr("Not signed in.");
    }
    return tr("The reset failed. Start again to finish it.");
}

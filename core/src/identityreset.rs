//! The last way out when the recovery key is lost and no verified device is
//! left: a new cross-signing identity. The SDK deletes the key backup before it
//! asks for authorisation, so everything that can refuse is checked first.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use matrix_sdk::authentication::AuthApi;
use matrix_sdk::encryption::recovery::{IdentityResetHandle, RecoveryError};
use matrix_sdk::encryption::CrossSigningResetAuthType;
use matrix_sdk::ruma::api::client::uiaa;
use matrix_sdk::Client;
use serde_json::json;
use tokio::sync::Mutex;

use crate::protocol::{event, reply_error, reply_ok, Command, Secret};
use crate::runtime::Sink;

/// What the page sends after its two confirmations; anything else is refused.
pub const CONFIRMATION: &str = "reset-identity";
/// Beyond the SDK's own two minutes of polling, which answers as a timeout.
const APPROVAL_LIMIT: Duration = Duration::from_secs(3 * 60);
const RESET_LIMIT: Duration = Duration::from_secs(120);

pub mod code {
    pub const NOT_SIGNED_IN: &str = "not-signed-in";
    pub const NOT_CONFIRMED: &str = "not-confirmed";
    pub const BUSY: &str = "busy";
    pub const NEEDS_PASSWORD: &str = "needs-password";
    pub const WRONG_PASSWORD: &str = "wrong-password";
    pub const NO_APPROVAL_PAGE: &str = "no-approval-page";
    pub const CANCELLED: &str = "cancelled";
    pub const TIMEOUT: &str = "timeout";
    pub const FAILED: &str = "failed";
}

static RUNNING: Mutex<()> = Mutex::const_new(());
static PENDING: StdMutex<Option<Arc<IdentityResetHandle>>> = StdMutex::new(None);
/// A cancelled reset returns `Ok` from the SDK; this is how it is told apart.
static CANCEL_ASKED: AtomicBool = AtomicBool::new(false);

/// Sign-out: a waiting reset must not keep the old client alive.
pub fn forget() {
    if let Ok(mut slot) = PENDING.lock() {
        *slot = None;
    }
}

pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) {
    let id = command.id();
    match command {
        Command::IdentityReset { confirm, password, .. } => {
            let Some(client) = client else {
                sink.emit(reply_error(id, code::NOT_SIGNED_IN));
                return;
            };
            match reset(&client, &confirm, password, sink).await {
                Ok(()) => {
                    sink.emit(reply_ok(id, json!({ "done": true })));
                    let status = crate::recovery::status(&client).await;
                    sink.emit(event("encryption.changed", status));
                }
                Err(error) => sink.emit(reply_error(id, error)),
            }
        }
        Command::IdentityResetCancel { .. } => {
            let pending = PENDING.lock().ok().and_then(|slot| slot.clone());
            if let Some(handle) = pending {
                CANCEL_ASKED.store(true, Ordering::SeqCst);
                handle.cancel().await;
            }
            sink.emit(reply_ok(id, json!({ "cancelled": true })));
        }
        _ => sink.emit(reply_error(id, code::FAILED)),
    }
}

/// Everything that can refuse before the SDK starts deleting.
pub fn preflight(confirm: &str, oauth: bool, has_password: bool) -> Result<(), &'static str> {
    if confirm != CONFIRMATION {
        return Err(code::NOT_CONFIRMED);
    }
    if !oauth && !has_password {
        return Err(code::NEEDS_PASSWORD);
    }
    Ok(())
}

async fn reset(client: &Client, confirm: &str, password: Option<Secret>, sink: &Arc<Sink>) -> Result<(), &'static str> {
    let oauth = matches!(client.auth_api(), Some(AuthApi::OAuth(_)));
    let has_password = password.as_ref().is_some_and(|p| !p.as_str().is_empty());
    preflight(confirm, oauth, has_password)?;
    let Ok(_running) = RUNNING.try_lock() else {
        return Err(code::BUSY);
    };
    tracing::warn!("identity reset: started on the user's double confirmation");

    let handle = client.encryption().recovery().reset_identity().await.map_err(|_| code::FAILED)?;
    let Some(handle) = handle else {
        tracing::info!("identity reset: done without authorisation");
        return Ok(());
    };
    let handle = Arc::new(handle);
    match handle.auth_type().clone() {
        CrossSigningResetAuthType::Uiaa(info) => {
            let Some(password) = password else {
                return Err(code::NEEDS_PASSWORD);
            };
            let user = client.user_id().ok_or(code::NOT_SIGNED_IN)?.to_string();
            let auth = info.as_password_auth_data(
                uiaa::UserIdentifier::Matrix(uiaa::MatrixUserIdentifier::new(user)),
                password.as_str().to_owned(),
            );
            drop(password);
            let outcome = tokio::time::timeout(RESET_LIMIT, handle.reset(auth))
                .await
                .map_err(|_| code::TIMEOUT)?;
            outcome.map_err(|error| match &error {
                matrix_sdk::encryption::recovery::RecoveryError::Sdk(sdk) if sdk.as_uiaa_response().is_some() => {
                    code::WRONG_PASSWORD
                }
                _ => code::FAILED,
            })?;
        }
        CrossSigningResetAuthType::OAuth(info) => {
            drop(password);
            if info.approval_url.scheme() != "https" {
                handle.cancel().await;
                return Err(code::NO_APPROVAL_PAGE);
            }
            CANCEL_ASKED.store(false, Ordering::SeqCst);
            if let Ok(mut slot) = PENDING.lock() {
                *slot = Some(handle.clone());
            }
            sink.emit(event("identity.resetApproval", json!({ "url": info.approval_url.as_str() })));
            let outcome = tokio::time::timeout(APPROVAL_LIMIT, handle.reset(info.as_auth_data())).await;
            if let Ok(mut slot) = PENDING.lock() {
                *slot = None;
            }
            match outcome {
                Err(_) => {
                    handle.cancel().await;
                    return Err(code::TIMEOUT);
                }
                Ok(Err(RecoveryError::Sdk(matrix_sdk::Error::Timeout))) => return Err(code::TIMEOUT),
                Ok(Err(_)) => return Err(code::CANCELLED),
                Ok(Ok(())) if CANCEL_ASKED.load(Ordering::SeqCst) => return Err(code::CANCELLED),
                Ok(Ok(())) => {}
            }
        }
    }
    tracing::warn!("identity reset: a new identity is in place");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_starts_without_the_confirmation_or_the_password() {
        assert_eq!(preflight("", false, true), Err(code::NOT_CONFIRMED));
        assert_eq!(preflight("yes", true, false), Err(code::NOT_CONFIRMED));
        assert_eq!(preflight(CONFIRMATION, false, false), Err(code::NEEDS_PASSWORD));
        assert_eq!(preflight(CONFIRMATION, false, true), Ok(()));
        assert_eq!(preflight(CONFIRMATION, true, false), Ok(()));
    }
}

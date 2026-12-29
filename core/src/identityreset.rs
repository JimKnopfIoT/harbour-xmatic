//! The last way out when the recovery key is lost and no verified device is
//! left: a new cross-signing identity. The SDK replaces the identity first and
//! deletes the key backup after, so a failure says nothing until the keys are compared.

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
/// Two minutes for the approval are the SDK's own; the rest is for the clean-up.
const RESET_LIMIT: Duration = Duration::from_secs(5 * 60);
const LOOK_LIMIT: Duration = Duration::from_secs(20);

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
    pub const OFFLINE: &str = "offline";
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
                Ok(ended) => {
                    sink.emit(reply_ok(id, json!({ "done": true, "leftovers": ended == Done::Leftovers })))
                }
                Err(error) => sink.emit(reply_error(id, error)),
            }
            // Whatever it answered: the pages must not show what was before.
            let status = crate::recovery::status(&client).await;
            sink.emit(event("encryption.changed", status));
        }
        Command::IdentityResetCancel { .. } => {
            // Before the look at the slot: a reset still on its way there reads this.
            CANCEL_ASKED.store(true, Ordering::SeqCst);
            let pending = PENDING.lock().ok().and_then(|slot| slot.clone());
            if let Some(handle) = pending {
                handle.cancel().await;
            }
            sink.emit(reply_ok(id, json!({ "cancelled": true })));
        }
        _ => sink.emit(reply_error(id, code::FAILED)),
    }
}

/// Everything that can refuse before the first request.
pub fn preflight(confirm: &str, oauth: bool, has_password: bool) -> Result<(), &'static str> {
    if confirm != CONFIRMATION {
        return Err(code::NOT_CONFIRMED);
    }
    if !oauth && !has_password {
        return Err(code::NEEDS_PASSWORD);
    }
    Ok(())
}

/// How a reset ended.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Done {
    Clean,
    /// The new identity stands, the old key backup or recovery may too.
    Leftovers,
}

/// What was found after a reset that did not report plain success.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Found {
    Unknown,
    Unchanged,
    /// A new identity on the server, but its private keys are not here.
    Foreign,
    Own { backup_gone: bool },
}

/// The identity is replaced first, so a failure afterwards is not "nothing happened".
fn verdict(outcome: Result<(), &'static str>, found: Found) -> Result<Done, &'static str> {
    match (outcome, found) {
        (Ok(()), _) | (Err(_), Found::Own { backup_gone: true }) => Ok(Done::Clean),
        (Err(_), Found::Own { backup_gone: false }) => Ok(Done::Leftovers),
        (Err(error), Found::Unchanged) => Err(error),
        // No code that promises an unchanged account, and no new identity either.
        (Err(_), Found::Unknown | Found::Foreign) => Err(code::FAILED),
    }
}

async fn look(client: &Client, before: &str) -> Found {
    let Some(after) = master_key(client).await else {
        return Found::Unknown;
    };
    if after == before {
        return Found::Unchanged;
    }
    let held = client.encryption().cross_signing_status().await;
    if !held.is_some_and(|keys| keys.has_master && keys.has_self_signing) {
        return Found::Foreign;
    }
    let backups = client.encryption().backups();
    let exists = tokio::time::timeout(LOOK_LIMIT, backups.fetch_exists_on_server()).await;
    Found::Own { backup_gone: matches!(exists, Ok(Ok(false))) }
}

/// The own public master key, from the server where it answers.
async fn master_key(client: &Client) -> Option<String> {
    let own = client.user_id()?;
    let asked = client.encryption();
    match tokio::time::timeout(LOOK_LIMIT, asked.request_user_identity(own)).await {
        Ok(Ok(identity)) => {
            Some(identity.and_then(|own| own.master_key().get_first_key().map(|key| key.to_base64())).unwrap_or_default())
        }
        _ => None,
    }
}

async fn reset(client: &Client, confirm: &str, password: Option<Secret>, sink: &Arc<Sink>) -> Result<Done, &'static str> {
    let oauth = matches!(client.auth_api(), Some(AuthApi::OAuth(_)));
    let has_password = password.as_ref().is_some_and(|p| !p.as_str().is_empty());
    preflight(confirm, oauth, has_password)?;
    let Ok(_running) = RUNNING.try_lock() else {
        return Err(code::BUSY);
    };
    CANCEL_ASKED.store(false, Ordering::SeqCst);
    // Without the key of before nothing can be told apart afterwards.
    let before = master_key(client).await.ok_or(code::OFFLINE)?;
    if CANCEL_ASKED.load(Ordering::SeqCst) {
        return Err(code::CANCELLED);
    }
    tracing::warn!("identity reset: started on the user's double confirmation");

    let outcome = tokio::time::timeout(RESET_LIMIT, run(client, password, sink))
        .await
        .unwrap_or(Err(code::TIMEOUT));
    if let Ok(mut slot) = PENDING.lock() {
        *slot = None;
    }
    let found = match outcome {
        Ok(()) => Found::Unknown,
        Err(_) => look(client, &before).await,
    };
    let ended = verdict(outcome, found);
    match ended {
        Ok(Done::Clean) => tracing::warn!("identity reset: a new identity is in place"),
        Ok(Done::Leftovers) => tracing::warn!("identity reset: a new identity is in place, the old backup was not cleaned up"),
        Err(error) => tracing::warn!("identity reset: ended without a new identity: {error}"),
    }
    ended
}

/// The SDK bounds the approval itself, at two minutes.
async fn run(client: &Client, password: Option<Secret>, sink: &Arc<Sink>) -> Result<(), &'static str> {
    let handle = client.encryption().recovery().reset_identity().await.map_err(|_| code::FAILED)?;
    let Some(handle) = handle else {
        return Ok(());
    };
    let handle = Arc::new(handle);
    let outcome = match handle.auth_type().clone() {
        CrossSigningResetAuthType::Uiaa(info) => {
            let Some(password) = password else {
                return Err(code::NEEDS_PASSWORD);
            };
            if CANCEL_ASKED.load(Ordering::SeqCst) {
                return Err(code::CANCELLED);
            }
            let user = client.user_id().ok_or(code::NOT_SIGNED_IN)?.to_string();
            let auth = info.as_password_auth_data(
                uiaa::UserIdentifier::Matrix(uiaa::MatrixUserIdentifier::new(user)),
                password.as_str().to_owned(),
            );
            drop(password);
            handle.reset(auth).await
        }
        CrossSigningResetAuthType::OAuth(info) => {
            drop(password);
            if info.approval_url.scheme() != "https" {
                handle.cancel().await;
                return Err(code::NO_APPROVAL_PAGE);
            }
            if let Ok(mut slot) = PENDING.lock() {
                *slot = Some(handle.clone());
            }
            if CANCEL_ASKED.load(Ordering::SeqCst) {
                handle.cancel().await;
                return Err(code::CANCELLED);
            }
            sink.emit(event("identity.resetApproval", json!({ "url": info.approval_url.as_str() })));
            handle.reset(info.as_auth_data()).await
        }
    };
    match outcome {
        // The SDK answers a cancel with success; the keys tell which it was.
        Ok(()) if CANCEL_ASKED.load(Ordering::SeqCst) => Err(code::CANCELLED),
        Ok(()) => Ok(()),
        Err(RecoveryError::Sdk(matrix_sdk::Error::Timeout)) => Err(code::TIMEOUT),
        Err(RecoveryError::Sdk(sdk)) if sdk.as_uiaa_response().is_some() => Err(code::WRONG_PASSWORD),
        Err(_) if CANCEL_ASKED.load(Ordering::SeqCst) => Err(code::CANCELLED),
        Err(_) => Err(code::FAILED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_after_the_new_identity_is_not_called_nothing() {
        for error in [code::CANCELLED, code::TIMEOUT, code::FAILED] {
            assert_eq!(verdict(Err(error), Found::Own { backup_gone: false }), Ok(Done::Leftovers));
            assert_eq!(verdict(Err(error), Found::Own { backup_gone: true }), Ok(Done::Clean));
            assert_eq!(verdict(Err(error), Found::Unchanged), Err(error));
            // New on the server, but not ours to sign with: that needs another reset.
            assert_eq!(verdict(Err(error), Found::Foreign), Err(code::FAILED));
            // "Nothing has been changed" is only said where it was looked up.
            assert_eq!(verdict(Err(error), Found::Unknown), Err(code::FAILED));
        }
        assert_eq!(verdict(Ok(()), Found::Unknown), Ok(Done::Clean));
    }

    #[test]
    fn nothing_starts_without_the_confirmation_or_the_password() {
        assert_eq!(preflight("", false, true), Err(code::NOT_CONFIRMED));
        assert_eq!(preflight("yes", true, false), Err(code::NOT_CONFIRMED));
        assert_eq!(preflight(CONFIRMATION, false, false), Err(code::NEEDS_PASSWORD));
        assert_eq!(preflight(CONFIRMATION, false, true), Ok(()));
        assert_eq!(preflight(CONFIRMATION, true, false), Ok(()));
    }
}

//! "Block all invitations" (Matrix 1.18, MSC4380), enforced by the homeserver in
//! every client. Not written where the server does not advertise it.

use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::ruma::api::{MatrixVersion, SupportedVersions};
use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::Client;
use serde_json::{json, Value};

use crate::protocol::{reply_error, reply_ok, Command};
use crate::runtime::Sink;

pub mod code {
    pub const NOT_SIGNED_IN: &str = "not-signed-in";
    pub const UNSUPPORTED: &str = "unsupported";
    pub const FAILED: &str = "failed";
}

const STABLE_TYPE: &str = "m.invite_permission_config";
const UNSTABLE_TYPE: &str = "org.matrix.msc4380.invite_permission_config";
const UNSTABLE_FEATURE: &str = "org.matrix.msc4380";
/// Measured on Synapse (matrix.org too): announced below v1.18 as this flag.
const STABLE_FEATURE: &str = "org.matrix.msc4380.stable";
const ASK_TIMEOUT: Duration = Duration::from_secs(20);

/// Which form of the setting the server reads.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    Stable,
    Unstable,
}

impl Form {
    fn event_type(self) -> &'static str {
        match self {
            Form::Stable => STABLE_TYPE,
            Form::Unstable => UNSTABLE_TYPE,
        }
    }

    /// The stored content with only our field changed: another client's
    /// `deny_public`, or a field this app does not know, survives switching off.
    fn content(self, current: &Value, blocked: bool) -> Value {
        let mut content = current.as_object().cloned().unwrap_or_default();
        match (self, blocked) {
            (Form::Stable, true) => {
                content.insert("default_action".to_owned(), json!("block"));
            }
            (Form::Stable, false) => {
                if self.reads_blocked(current) {
                    content.remove("default_action");
                }
            }
            (Form::Unstable, blocked) => {
                content.insert("block_all".to_owned(), json!(blocked));
            }
        }
        Value::Object(content)
    }

    fn reads_blocked(self, content: &Value) -> bool {
        match self {
            Form::Stable => content.get("default_action").and_then(Value::as_str) == Some("block"),
            Form::Unstable => content.get("block_all").and_then(Value::as_bool) == Some(true),
        }
    }
}

pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) {
    let id = command.id();
    let Some(client) = client else {
        sink.emit(reply_error(id, code::NOT_SIGNED_IN));
        return;
    };
    let outcome = match command {
        Command::InvitesBlockGet { .. } => get(&client).await,
        Command::InvitesBlockSet { blocked, .. } => set(&client, blocked).await,
        _ => Err(code::FAILED),
    };
    match outcome {
        Ok(data) => sink.emit(reply_ok(id, data)),
        Err(error) => sink.emit(reply_error(id, error)),
    }
}

/// `Err` is "could not ask", which is not "not supported".
async fn form(client: &Client) -> Result<Option<Form>, ()> {
    let versions = match tokio::time::timeout(ASK_TIMEOUT, client.supported_versions()).await {
        Ok(Ok(versions)) => versions,
        _ => return Err(()),
    };
    Ok(pick(&versions))
}

/// Stable where the server speaks 1.18 or flags the stable form, the MSC's form where it only advertises that.
fn pick(versions: &SupportedVersions) -> Option<Form> {
    let flagged = |name: &str| versions.features.iter().any(|feature| feature.as_str() == name);
    if versions.versions.iter().any(|version| *version >= MatrixVersion::V1_18) || flagged(STABLE_FEATURE) {
        return Some(Form::Stable);
    }
    if versions.features.iter().any(|feature| feature.as_str() == UNSTABLE_FEATURE) {
        return Some(Form::Unstable);
    }
    None
}

/// The server's copy, `{}` where there is none. `Err` is "could not ask".
async fn stored(client: &Client, form: Form) -> Result<Value, ()> {
    let event_type = GlobalAccountDataEventType::from(form.event_type());
    match tokio::time::timeout(ASK_TIMEOUT, client.account().fetch_account_data(event_type)).await {
        Ok(Ok(Some(raw))) => serde_json::from_str::<Value>(raw.json().get()).map_err(drop),
        Ok(Ok(None)) => Ok(json!({})),
        _ => Err(()),
    }
}

/// `supported` and `blocked` are null where the server could not be asked.
async fn get(client: &Client) -> Result<Value, &'static str> {
    let form = match form(client).await {
        Ok(Some(form)) => form,
        Ok(None) => return Ok(json!({ "supported": false, "blocked": false })),
        Err(()) => return Ok(json!({ "supported": null, "blocked": null })),
    };
    let blocked = match stored(client, form).await {
        Ok(content) => Value::Bool(form.reads_blocked(&content)),
        Err(()) => Value::Null,
    };
    Ok(json!({ "supported": true, "blocked": blocked }))
}

async fn set(client: &Client, blocked: bool) -> Result<Value, &'static str> {
    let form = match form(client).await {
        Ok(Some(form)) => form,
        Ok(None) => return Err(code::UNSUPPORTED),
        Err(()) => return Err(code::FAILED),
    };
    // Read first: a write from an unknown state would drop what another client set.
    let current = stored(client, form).await.map_err(|()| code::FAILED)?;
    let raw = Raw::new(&form.content(&current, blocked)).map_err(|_| code::FAILED)?.cast_unchecked();
    let event_type = GlobalAccountDataEventType::from(form.event_type());
    let written = tokio::time::timeout(ASK_TIMEOUT, client.account().set_account_data_raw(event_type, raw)).await;
    match written {
        Ok(Ok(_)) => Ok(json!({ "supported": true, "blocked": blocked })),
        Ok(Err(error)) => {
            tracing::warn!("invite block: write failed: {}", crate::text::scrub_ids(&error.to_string()));
            Err(code::FAILED)
        }
        Err(_) => {
            tracing::warn!("invite block: write unanswered in time");
            Err(code::FAILED)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_form_round_trips() {
        assert!(Form::Stable.reads_blocked(&Form::Stable.content(&json!({}), true)));
        assert!(!Form::Stable.reads_blocked(&Form::Stable.content(&json!({ "default_action": "block" }), false)));
    }

    #[test]
    fn unstable_form_round_trips() {
        assert!(Form::Unstable.reads_blocked(&Form::Unstable.content(&json!({}), true)));
        assert!(!Form::Unstable.reads_blocked(&Form::Unstable.content(&json!({ "block_all": true }), false)));
    }

    #[test]
    fn unknown_values_read_as_not_blocked() {
        assert!(!Form::Stable.reads_blocked(&json!({ "default_action": "deny_public" })));
        assert!(!Form::Stable.reads_blocked(&json!({ "block_all": true })));
        assert!(!Form::Unstable.reads_blocked(&json!({ "block_all": "yes" })));
    }

    #[test]
    fn switching_off_keeps_what_another_client_set() {
        let theirs = json!({ "default_action": "deny_public", "x.other": 1 });
        assert_eq!(Form::Stable.content(&theirs, false), theirs);
        let ours = json!({ "default_action": "block", "x.other": 1 });
        assert_eq!(Form::Stable.content(&ours, false), json!({ "x.other": 1 }));
        assert_eq!(Form::Stable.content(&theirs, true)["x.other"], 1);
    }

    #[test]
    fn the_form_follows_what_the_server_advertises() {
        let versions = |list: &[&str], features: &[&str]| {
            SupportedVersions::from_parts(
                &list.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
                &features.iter().map(|f| (f.to_string(), true)).collect(),
            )
        };
        assert_eq!(pick(&versions(&["v1.18"], &[])), Some(Form::Stable));
        assert_eq!(pick(&versions(&["v1.19"], &[])), Some(Form::Stable));
        assert_eq!(pick(&versions(&["v1.12"], &[UNSTABLE_FEATURE])), Some(Form::Unstable));
        assert_eq!(pick(&versions(&["v1.12"], &[STABLE_FEATURE])), Some(Form::Stable));
        assert_eq!(pick(&versions(&["v1.12"], &[STABLE_FEATURE, UNSTABLE_FEATURE])), Some(Form::Stable));
        assert_eq!(pick(&versions(&["v1.12"], &[])), None);
    }
}

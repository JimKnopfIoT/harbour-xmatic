//! The account's devices: list and sign-out. The own device is never removed
//! here - that is the sign-out. Device ids and addresses stay out of the log.

use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::authentication::AuthApi;
use matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::{
    AccountManagementActionData, DeviceDeleteData,
};
use matrix_sdk::ruma::api::client::uiaa;
use matrix_sdk::ruma::OwnedDeviceId;
use matrix_sdk::Client;
use serde_json::{json, Value};

use crate::protocol::{reply_error, reply_ok, Command, Secret};
use crate::runtime::Sink;

/// The SDK's retry has no ceiling; a removal waits this long, then says so.
const REMOVE_LIMIT: Duration = Duration::from_secs(60);

pub mod code {
    pub const NOT_SIGNED_IN: &str = "not-signed-in";
    pub const OWN_DEVICE: &str = "own-device";
    pub const BAD_ID: &str = "bad-id";
    pub const NEEDS_PASSWORD: &str = "needs-password";
    pub const WRONG_PASSWORD: &str = "wrong-password";
    pub const NO_PASSWORD_FLOW: &str = "no-password-flow";
    pub const NO_ACCOUNT_PAGE: &str = "no-account-page";
    pub const TIMEOUT: &str = "timeout";
    pub const FAILED: &str = "failed";
}

/// Entry for `devices.*`; the runtime only routes.
pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) {
    let id = command.id();
    let Some(client) = client else {
        sink.emit(reply_error(id, code::NOT_SIGNED_IN));
        return;
    };
    let outcome = match command {
        Command::DevicesList { .. } => list(&client).await,
        Command::DevicesRemove { device_id, password, .. } => remove(&client, &device_id, password).await,
        _ => Err(code::FAILED),
    };
    match outcome {
        Ok(data) => sink.emit(reply_ok(id, data)),
        Err(error) => sink.emit(reply_error(id, error)),
    }
}

async fn list(client: &Client) -> Result<Value, &'static str> {
    let own_user = client.user_id().ok_or(code::NOT_SIGNED_IN)?.to_owned();
    let own_device = client.device_id().map(|d| d.to_owned());
    let response = client.devices().await.map_err(|error| {
        tracing::warn!("devices: list failed ({})", status_of(&error));
        code::FAILED
    })?;
    let mut rows = Vec::with_capacity(response.devices.len());
    for device in response.devices {
        // A device without published keys has no verification state: null, not false.
        let verified = match client.encryption().get_device(&own_user, &device.device_id).await {
            Ok(Some(keys)) => Value::Bool(keys.is_verified()),
            _ => Value::Null,
        };
        rows.push(json!({
            "deviceId": device.device_id.as_str(),
            "name": device.display_name.as_deref().map(crate::text::strip_bidi).unwrap_or_default(),
            "lastSeen": device.last_seen_ts.map(|ts| u64::from(ts.0)).unwrap_or(0),
            "own": own_device.as_deref() == Some(device.device_id.as_ref()),
            "verified": verified,
        }));
    }
    sort_rows(&mut rows);
    tracing::info!("devices: {} listed", rows.len());
    // An OAuth account signs devices out on its account page, without a password here.
    let oauth = matches!(client.auth_api(), Some(AuthApi::OAuth(_)));
    Ok(json!({ "devices": rows, "oauth": oauth }))
}

/// Own device first, then by last activity, newest first.
pub fn sort_rows(rows: &mut [Value]) {
    rows.sort_by(|a, b| {
        let own = |row: &Value| row["own"].as_bool().unwrap_or(false);
        let seen = |row: &Value| row["lastSeen"].as_u64().unwrap_or(0);
        own(b).cmp(&own(a)).then(seen(b).cmp(&seen(a)))
    });
}

/// Whether a removal may even be tried: never the own device, never an empty id.
pub fn removable(target: &str, own: Option<&str>) -> Result<(), &'static str> {
    if target.trim().is_empty() || target.len() > 255 {
        return Err(code::BAD_ID);
    }
    if own == Some(target) {
        return Err(code::OWN_DEVICE);
    }
    Ok(())
}

async fn remove(client: &Client, target: &str, password: Option<Secret>) -> Result<Value, &'static str> {
    removable(target, client.device_id().map(|d| d.as_str()))?;
    let device: OwnedDeviceId = target.into();

    // An OAuth account removes devices on its account page, not over the API.
    if let Some(AuthApi::OAuth(oauth)) = client.auth_api() {
        drop(password);
        let metadata = oauth.server_metadata().await.map_err(|_| code::NO_ACCOUNT_PAGE)?;
        let url = metadata
            .account_management_url_with_action(AccountManagementActionData::DeviceDelete(
                DeviceDeleteData::new(&device),
            ))
            .filter(|url| url.scheme() == "https")
            .ok_or(code::NO_ACCOUNT_PAGE)?;
        return Ok(json!({ "accountPage": url.as_str() }));
    }

    // First round without auth: the server names its flows and its session.
    let first = tokio::time::timeout(REMOVE_LIMIT, client.delete_devices(&[device.clone()], None)).await;
    let first = first.map_err(|_| code::TIMEOUT)?;
    let uiaa_info = match first {
        Ok(_) => return Ok(json!({ "removed": target })),
        Err(error) => match error.as_uiaa_response() {
            Some(info) => info.clone(),
            None => {
                tracing::warn!("devices: removal refused ({})", status_of(&error));
                return Err(code::FAILED);
            }
        },
    };
    if !offers_password(&uiaa_info) {
        return Err(code::NO_PASSWORD_FLOW);
    }
    let Some(password) = password else {
        return Err(code::NEEDS_PASSWORD);
    };
    let user = client.user_id().ok_or(code::NOT_SIGNED_IN)?.to_string();
    let mut auth = uiaa::Password::new(
        uiaa::UserIdentifier::Matrix(uiaa::MatrixUserIdentifier::new(user)),
        password.as_str().to_owned(),
    );
    auth.session = uiaa_info.session.clone();
    drop(password);
    let second = tokio::time::timeout(
        REMOVE_LIMIT,
        client.delete_devices(&[device], Some(uiaa::AuthData::Password(auth))),
    )
    .await
    .map_err(|_| code::TIMEOUT)?;
    match second {
        Ok(_) => {
            tracing::info!("devices: one removed");
            Ok(json!({ "removed": target }))
        }
        Err(error) if error.as_uiaa_response().is_some() => Err(code::WRONG_PASSWORD),
        Err(error) => {
            tracing::warn!("devices: removal failed ({})", status_of(&error));
            Err(code::FAILED)
        }
    }
}

/// A flow that the password alone completes.
pub fn offers_password(info: &uiaa::UiaaInfo) -> bool {
    info.flows.iter().any(|flow| flow.stages.len() == 1 && flow.stages[0] == uiaa::AuthType::Password)
}

/// The HTTP status at most; an SDK error's text carries the request URL.
fn status_of(error: &matrix_sdk::HttpError) -> String {
    error
        .as_client_api_error()
        .map(|api| api.status_code.as_u16().to_string())
        .unwrap_or_else(|| "no status".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_device_and_empty_ids_are_never_removed() {
        assert_eq!(removable("ABC", Some("ABC")), Err(code::OWN_DEVICE));
        assert_eq!(removable("", Some("ABC")), Err(code::BAD_ID));
        assert_eq!(removable("  ", None), Err(code::BAD_ID));
        assert_eq!(removable("XYZ", Some("ABC")), Ok(()));
        // own device unknown: still removable by id, the server decides
        assert_eq!(removable("XYZ", None), Ok(()));
    }

    #[test]
    fn rows_sort_own_first_then_newest() {
        let mut rows = vec![
            json!({"deviceId": "a", "own": false, "lastSeen": 5}),
            json!({"deviceId": "b", "own": true, "lastSeen": 1}),
            json!({"deviceId": "c", "own": false, "lastSeen": 9}),
        ];
        sort_rows(&mut rows);
        let order: Vec<_> = rows.iter().map(|r| r["deviceId"].as_str().unwrap().to_owned()).collect();
        assert_eq!(order, ["b", "c", "a"]);
    }

    #[test]
    fn password_flow_only_when_it_completes_alone() {
        let mut info = uiaa::UiaaInfo::new(vec![uiaa::AuthFlow::new(vec![uiaa::AuthType::Password])]);
        assert!(offers_password(&info));
        info.flows = vec![uiaa::AuthFlow::new(vec![uiaa::AuthType::Password, uiaa::AuthType::EmailIdentity])];
        assert!(!offers_password(&info));
        info.flows = vec![uiaa::AuthFlow::new(vec![uiaa::AuthType::Sso])];
        assert!(!offers_password(&info));
    }
}

//! The MatrixRTC library's view of the account: sends, room subjects and
//! to-device messages over SDK 0.21. Sticky events do not exist here.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use matrix_rtc_core::{
    BackendError, CommandError, EventEncryption, EventIn, MatrixBackend, OpenIdToken, RoomSink,
    RoomSubjects, Subscription, ToDeviceDelivery, ToDeviceMessageIn, ToDeviceRecipient,
    ToDeviceSink,
};
use matrix_sdk::config::RequestConfig;
use matrix_sdk::deserialized_responses::{
    EncryptionInfo, RawAnySyncOrStrippedState, VerificationLevel, VerificationState,
};
use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::encryption::identities::Device;
use matrix_sdk::room::{IncludeRelations, RelationsOptions};
use matrix_sdk::ruma::api::client::account::request_openid_token;
use matrix_sdk::ruma::api::client::delayed_events::{
    delayed_state_event, update_delayed_event, DelayParameters,
};
use matrix_sdk::ruma::api::client::delayed_events::update_delayed_event::UpdateAction;
use matrix_sdk::ruma::events::relation::RelationType;
use matrix_sdk::ruma::events::{
    AnySyncStateEvent, AnySyncTimelineEvent, AnyToDeviceEvent, AnyToDeviceEventContent,
    StateEventType, TimelineEventType,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{EventId, OwnedDeviceId, OwnedEventId, OwnedUserId, RoomId, UserId};
use matrix_sdk::{Client, HttpError, Room};
use matrix_sdk_base::crypto::CollectStrategy;

use serde_json::Value;

/// Bounded: the library retries on its own schedule.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);

fn request_config() -> RequestConfig {
    super::request_config()
}

/// The account the call runs under. Cheap to clone.
#[derive(Clone)]
pub struct XmBackend {
    client: Client,
}

impl XmBackend {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    fn room(&self, room_id: &str) -> Result<Room, CommandError> {
        let id = RoomId::parse(room_id).map_err(|_| CommandError::InvalidRoomId)?;
        self.client.get_room(&id).ok_or(CommandError::InvalidRoomId)
    }
}

fn backend_error(error: &HttpError) -> BackendError {
    match error.as_client_api_error() {
        Some(api) => {
            let errcode = api.error_kind().map(|kind| kind.errcode().to_string());
            // The SDK already waits out a rate limit's delay before its retry.
            BackendError::with_matrix_error(errcode, Some(api.status_code.as_u16()), "request refused")
        }
        None => BackendError::new("request failed"),
    }
}

fn sdk_error(error: matrix_sdk::Error) -> CommandError {
    match error {
        matrix_sdk::Error::Http(http) => CommandError::Backend(backend_error(&http)),
        _ => CommandError::ClientRejected("refused by the client".to_owned()),
    }
}

fn delayed_error(error: HttpError) -> CommandError {
    let backend = backend_error(&error);
    match backend.errcode.as_deref() {
        Some("M_UNRECOGNIZED") | Some("M_FORBIDDEN") => {
            CommandError::DelayedEventsNotSupported("refused by the homeserver".to_owned())
        }
        _ if backend.is_unrecognized_endpoint() => {
            CommandError::DelayedEventsNotSupported("no endpoint".to_owned())
        }
        _ => CommandError::Backend(backend),
    }
}

/// MSC4153 trust: signed by its owner, owner not in violation.
pub(super) fn confirmed(state: &VerificationState) -> bool {
    match state {
        VerificationState::Verified => true,
        VerificationState::Unverified(VerificationLevel::UnverifiedIdentity) => true,
        VerificationState::Unverified(_) => false,
    }
}

fn device_confirmed(device: &Device) -> bool {
    device.is_verified() || device.is_cross_signed_by_owner()
}

fn encryption_of(info: Option<&EncryptionInfo>) -> EventEncryption {
    match info {
        None => EventEncryption::Cleartext,
        Some(info) => EventEncryption::encrypted(
            info.sender_device.as_ref().map(|d| d.to_string()),
            Some(confirmed(&info.verification_state)),
        ),
    }
}

/// Unsigned may only mean "keys not fetched yet": ask once.
fn trust_pending(info: &EncryptionInfo) -> bool {
    matches!(
        info.verification_state,
        VerificationState::Unverified(VerificationLevel::UnsignedDevice)
            | VerificationState::Unverified(VerificationLevel::None(_))
    )
}

async fn settle_trust(client: &Client, info: &EncryptionInfo) -> EventEncryption {
    if !trust_pending(info) {
        return encryption_of(Some(info));
    }
    let encryption = client.encryption();
    if encryption.request_user_identity(&info.sender).await.is_err() {
        return encryption_of(Some(info));
    }
    let Some(device_id) = info.sender_device.as_ref() else {
        return encryption_of(Some(info));
    };
    let violation = matches!(
        encryption.get_user_identity(&info.sender).await,
        Ok(Some(identity)) if identity.has_verification_violation()
    );
    match encryption.get_device(&info.sender, device_id).await {
        Ok(Some(device)) => EventEncryption::encrypted(
            Some(device_id.to_string()),
            Some(!violation && device_confirmed(&device)),
        ),
        _ => encryption_of(Some(info)),
    }
}

fn event_in(raw: &Value, encryption: EventEncryption) -> Option<EventIn> {
    let text = |key: &str| raw.get(key).and_then(Value::as_str).map(str::to_owned);
    Some(EventIn {
        event_id: text("event_id")?,
        sender: text("sender")?,
        event_type: text("type")?,
        state_key: text("state_key"),
        origin_server_ts: raw.get("origin_server_ts").and_then(Value::as_u64).unwrap_or(0),
        content: safe_foci(raw.get("content").cloned().unwrap_or(Value::Null)),
        encryption,
    })
}

/// A member's focus is where our OpenID token and media requests go, and the
/// member names it: only https to a public host is kept.
fn safe_foci(mut content: Value) -> Value {
    if let Some(foci) = content.get_mut("foci_preferred").and_then(Value::as_array_mut) {
        foci.retain(|focus| {
            focus
                .get("livekit_service_url")
                .and_then(Value::as_str)
                .is_none_or(super::public_https)
        });
    }
    content
}


/// Handles removed on cancel; cancelling twice is a no-op.
struct Handlers {
    client: Client,
    handles: Mutex<Vec<EventHandlerHandle>>,
}

impl Subscription for Handlers {
    fn cancel(&self) {
        let handles = std::mem::take(&mut *self.handles.lock().unwrap_or_else(|p| p.into_inner()));
        for handle in handles {
            self.client.remove_event_handler(handle);
        }
    }
}

/// Complete current sets, as the sink's contract asks, each time. `fresh` is
/// the event that woke us: the store may not hold it yet, so it wins its key.
async fn deliver_state(room: &Room, types: &[String], sink: &Arc<dyn RoomSink>, fresh: Option<&Value>) {
    for kind in types {
        let Ok(events) = room.get_state_events(StateEventType::from(kind.as_str())).await else {
            continue;
        };
        let mut set: Vec<EventIn> = events
            .iter()
            .filter_map(|ev| match ev {
                RawAnySyncOrStrippedState::Sync(raw) => raw.deserialize_as::<Value>().ok(),
                RawAnySyncOrStrippedState::Stripped(_) => None,
            })
            .filter_map(|v| event_in(&v, EventEncryption::Cleartext))
            .collect();
        if let Some(ev) = fresh.filter(|v| v.get("type").and_then(Value::as_str) == Some(kind.as_str())) {
            if let Some(ev) = event_in(ev, EventEncryption::Cleartext) {
                let newer = |old: &EventIn| old.origin_server_ts <= ev.origin_server_ts;
                if let Some(pos) = set.iter().position(|old| old.state_key == ev.state_key) {
                    if newer(&set[pos]) && set[pos].event_id != ev.event_id {
                        set[pos] = ev;
                    }
                } else {
                    set.push(ev);
                }
            }
        }
        sink.on_state_events(kind.clone(), set);
    }
}

/// The store lags its own handlers by a moment: read once more after it.
const STATE_REREAD: std::time::Duration = std::time::Duration::from_millis(700);

async fn deliver_members(room: &Room, sink: &Arc<dyn RoomSink>) {
    if let Ok(members) = room.members(matrix_sdk::RoomMemberships::JOIN).await {
        sink.on_joined_members(members.iter().map(|m| m.user_id().to_string()).collect());
    }
}

async fn deliver_encryption(room: &Room, sink: &Arc<dyn RoomSink>) {
    if let Ok(state) = room.latest_encryption_state().await {
        sink.on_encryption(state.is_encrypted());
    }
}

#[async_trait]
impl MatrixBackend for XmBackend {
    fn own_user_id(&self) -> String {
        self.client.user_id().map(|u| u.to_string()).unwrap_or_default()
    }

    fn own_device_id(&self) -> String {
        self.client.device_id().map(|d| d.to_string()).unwrap_or_default()
    }

    async fn send_sticky_event(
        &self,
        _room_id: String,
        _event_type: String,
        _content: Value,
        _duration_ms: u64,
    ) -> Result<String, CommandError> {
        Err(CommandError::ClientRejected("sticky events unsupported".to_owned()))
    }

    async fn send_delayed_state_event(
        &self,
        room_id: String,
        event_type: String,
        state_key: String,
        content: Value,
        delay_ms: u64,
    ) -> Result<String, CommandError> {
        let room = self.room(&room_id)?;
        let body = Raw::new(&content).map_err(|e| CommandError::SerializationError(e.to_string()))?;
        let request = delayed_state_event::msc4140::Request::new_raw(
            room.room_id().to_owned(),
            state_key,
            StateEventType::from(event_type.as_str()),
            DelayParameters::Timeout { timeout: Duration::from_millis(delay_ms) },
            body.cast_unchecked(),
        );
        let response = self
            .client
            .send(request)
            .with_request_config(request_config())
            .await
            .map_err(delayed_error)?;
        Ok(response.delay_id)
    }

    async fn send_delayed_sticky_event(
        &self,
        _room_id: String,
        _event_type: String,
        _content: Value,
        _sticky_duration_ms: u64,
        _delay_ms: u64,
    ) -> Result<String, CommandError> {
        Err(CommandError::DelayedEventsNotSupported("no sticky events".to_owned()))
    }

    async fn restart_delayed_event(&self, _room_id: String, delay_id: String) -> Result<(), CommandError> {
        let request = update_delayed_event::msc4140_v1::Request::new(delay_id, UpdateAction::Restart);
        self.client
            .send(request)
            .with_request_config(request_config())
            .await
            .map_err(delayed_error)?;
        Ok(())
    }

    async fn cancel_delayed_event(&self, _room_id: String, delay_id: String) -> Result<(), CommandError> {
        let request = update_delayed_event::msc4140_v1::Request::new(delay_id, UpdateAction::Cancel);
        self.client
            .send(request)
            .with_request_config(request_config())
            .await
            .map_err(delayed_error)?;
        Ok(())
    }

    /// Olm only, owner-signed devices only (MSC4153); a changed verified
    /// identity gets nothing.
    async fn send_to_device_message(
        &self,
        recipients: Vec<ToDeviceRecipient>,
        message_type: String,
        content: Value,
    ) -> Result<Vec<ToDeviceDelivery>, CommandError> {
        let encryption = self.client.encryption();
        let mut deliveries = Vec::new();
        let mut devices: Vec<(ToDeviceRecipient, Device)> = Vec::new();
        for recipient in recipients {
            let (Ok(user), Ok(device_id)) = (
                UserId::parse(&recipient.user_id),
                OwnedDeviceId::try_from(recipient.device_id.as_str()),
            ) else {
                deliveries.push(ToDeviceDelivery::failed(recipient, "bad address"));
                continue;
            };
            let mut found = encryption.get_device(&user, &device_id).await.ok().flatten();
            if found.is_none() && encryption.request_user_identity(&user).await.is_ok() {
                found = encryption.get_device(&user, &device_id).await.ok().flatten();
            }
            match found {
                Some(device) => devices.push((recipient, device)),
                None => deliveries.push(ToDeviceDelivery::failed(recipient, "unknown device")),
            }
        }
        if devices.is_empty() {
            return Ok(deliveries);
        }
        let raw: Raw<AnyToDeviceEventContent> =
            Raw::new(&content).map_err(|e| CommandError::SerializationError(e.to_string()))?.cast_unchecked();
        let failures = encryption
            .encrypt_and_send_raw_to_device(
                devices.iter().map(|(_, d)| d).collect(),
                &message_type,
                raw,
                CollectStrategy::IdentityBasedStrategy,
            )
            .await
            .map_err(sdk_error)?;
        for (recipient, device) in devices {
            let failed = failures
                .iter()
                .any(|(u, d)| u == device.user_id() && d == device.device_id());
            deliveries.push(if failed {
                ToDeviceDelivery::failed(recipient, "withheld or not sent")
            } else {
                ToDeviceDelivery::sent(recipient)
            });
        }
        Ok(deliveries)
    }

    async fn send_state_event(
        &self,
        room_id: String,
        event_type: String,
        state_key: String,
        content: Value,
    ) -> Result<String, CommandError> {
        let room = self.room(&room_id)?;
        let response = room
            .send_state_event_raw(&event_type, &state_key, content)
            .await
            .map_err(sdk_error)?;
        Ok(response.event_id.to_string())
    }

    async fn send_room_event(
        &self,
        room_id: String,
        event_type: String,
        content: Value,
    ) -> Result<String, CommandError> {
        let room = self.room(&room_id)?;
        let response = room.send_raw(&event_type, content).await.map_err(sdk_error)?;
        Ok(response.response.event_id.to_string())
    }

    async fn redact_event(
        &self,
        room_id: String,
        event_id: String,
        reason: Option<String>,
    ) -> Result<(), CommandError> {
        let room = self.room(&room_id)?;
        let id = EventId::parse(&event_id).map_err(|_| CommandError::ClientRejected("bad event".to_owned()))?;
        room.redact(&id, reason.as_deref(), None)
            .await
            .map_err(|e| CommandError::Backend(backend_error(&e)))?;
        Ok(())
    }

    async fn subscribe_room(
        &self,
        room_id: String,
        subjects: RoomSubjects,
        sink: Arc<dyn RoomSink>,
    ) -> Result<Arc<dyn Subscription>, BackendError> {
        let room = self.room(&room_id).map_err(|_| BackendError::new("room not known").permanent())?;
        let state_types = Arc::new(subjects.state_event_types);
        let timeline_types = Arc::new(subjects.timeline_event_types);

        sink.on_sticky_events(Vec::new());
        deliver_state(&room, &state_types, &sink, None).await;
        deliver_members(&room, &sink).await;
        deliver_encryption(&room, &sink).await;

        let handlers = Arc::new(Handlers { client: self.client.clone(), handles: Mutex::new(Vec::new()) });
        let mut handles = Vec::new();

        // State, from either section of a sync: re-read in a task, never inline.
        let on_state = {
            let sink = sink.clone();
            let state_types = state_types.clone();
            move |raw: Raw<AnySyncStateEvent>, room: Room| {
                let sink = sink.clone();
                let state_types = state_types.clone();
                async move {
                    let Ok(value) = raw.deserialize_as::<Value>() else { return };
                    let kind = value.get("type").and_then(Value::as_str).unwrap_or("").to_owned();
                    tokio::spawn(async move {
                        if state_types.iter().any(|t| *t == kind) {
                            deliver_state(&room, &state_types, &sink, Some(&value)).await;
                            tokio::time::sleep(STATE_REREAD).await;
                            deliver_state(&room, &state_types, &sink, Some(&value)).await;
                        } else if kind == "m.room.member" {
                            deliver_members(&room, &sink).await;
                        } else if kind == "m.room.encryption" {
                            deliver_encryption(&room, &sink).await;
                        }
                    });
                }
            }
        };
        handles.push(self.client.add_room_event_handler(room.room_id(), on_state));

        let on_timeline = {
            let sink = sink.clone();
            let timeline_types = timeline_types.clone();
            move |raw: Raw<AnySyncTimelineEvent>, info: Option<EncryptionInfo>| {
                let sink = sink.clone();
                let timeline_types = timeline_types.clone();
                async move {
                    let Ok(value) = raw.deserialize_as::<Value>() else { return };
                    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
                    if kind == "m.room.redaction" {
                        let redacts = value
                            .get("redacts")
                            .or_else(|| value.get("content").and_then(|c| c.get("redacts")))
                            .and_then(Value::as_str);
                        if let Some(id) = redacts {
                            sink.on_redaction(id.to_owned());
                        }
                        return;
                    }
                    if value.get("state_key").is_some() || !timeline_types.iter().any(|t| t == kind) {
                        return;
                    }
                    if let Some(ev) = event_in(&value, encryption_of(info.as_ref())) {
                        sink.on_timeline_events(vec![ev]);
                    }
                }
            }
        };
        handles.push(self.client.add_room_event_handler(room.room_id(), on_timeline));

        *handlers.handles.lock().unwrap_or_else(|p| p.into_inner()) = handles;
        Ok(handlers)
    }

    async fn subscribe_to_device(
        &self,
        event_types: Vec<String>,
        sink: Arc<dyn ToDeviceSink>,
    ) -> Result<Arc<dyn Subscription>, BackendError> {
        let types = Arc::new(event_types);
        let handler = {
            let types = types.clone();
            move |raw: Raw<AnyToDeviceEvent>, info: Option<EncryptionInfo>, client: Client| {
                let sink = sink.clone();
                let types = types.clone();
                async move {
                    let Ok(value) = raw.deserialize_as::<Value>() else { return };
                    let kind = value.get("type").and_then(Value::as_str).unwrap_or("").to_owned();
                    if !types.iter().any(|t| *t == kind) {
                        return;
                    }
                    let sender = value.get("sender").and_then(Value::as_str).unwrap_or("").to_owned();
                    let content = value.get("content").cloned().unwrap_or(Value::Null);
                    // A key query is a round trip: never inside the sync.
                    tokio::spawn(async move {
                        let encryption = match info.as_ref() {
                            Some(info) => settle_trust(&client, info).await,
                            None => EventEncryption::Cleartext,
                        };
                        sink.on_to_device_message(ToDeviceMessageIn { sender, event_type: kind, content, encryption });
                    });
                }
            }
        };
        let handle = self.client.add_event_handler(handler);
        Ok(Arc::new(Handlers { client: self.client.clone(), handles: Mutex::new(vec![handle]) }))
    }

    async fn relations(
        &self,
        room_id: String,
        event_id: String,
        rel_type: String,
        event_type: String,
    ) -> Result<Vec<EventIn>, BackendError> {
        let room = self.room(&room_id).map_err(|_| BackendError::new("room not known").permanent())?;
        let id = OwnedEventId::try_from(event_id).map_err(|_| BackendError::new("bad event").permanent())?;
        let options = RelationsOptions {
            include_relations: IncludeRelations::RelationsOfType(RelationType::from(rel_type.as_str())),
            ..Default::default()
        };
        let relations = room.relations(id, options).await.map_err(|e| match e {
            matrix_sdk::Error::Http(http) => backend_error(&http),
            _ => BackendError::new("relations failed"),
        })?;
        let wanted = TimelineEventType::from(event_type.as_str()).to_string();
        Ok(relations
            .chunk
            .iter()
            .filter_map(|ev| {
                let value = ev.raw().deserialize_as::<Value>().ok()?;
                if value.get("type").and_then(Value::as_str) != Some(wanted.as_str()) {
                    return None;
                }
                event_in(&value, encryption_of(ev.encryption_info().map(|i| i.as_ref())))
            })
            .collect())
    }

    async fn openid_token(&self) -> Result<OpenIdToken, BackendError> {
        let user: OwnedUserId = self.client.user_id().ok_or_else(|| BackendError::new("signed out"))?.to_owned();
        let response = self
            .client
            .send(request_openid_token::v3::Request::new(user))
            .with_request_config(request_config())
            .await
            .map_err(|e| backend_error(&e))?;
        Ok(OpenIdToken {
            access_token: response.access_token.into(),
            token_type: response.token_type.to_string(),
            matrix_server_name: response.matrix_server_name.to_string(),
            expires_in: response.expires_in.as_secs(),
        })
    }

    async fn rtc_transports(&self) -> Result<Value, BackendError> {
        match self.client.discover_rtc_transports().await {
            Ok(Some(transports)) => serde_json::to_value(transports).map_err(|_| BackendError::new("bad transports")),
            Ok(None) => Ok(Value::Array(Vec::new())),
            Err(e) => Err(backend_error(&e)),
        }
    }
}

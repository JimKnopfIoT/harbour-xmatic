//! An incoming MatrixRTC ring (MSC4075) and its decline (MSC4310). The
//! library only sends rings; receiving them is ours, under the call policy.

use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState;
use matrix_sdk::ruma::events::{AnySyncStateEvent, AnySyncTimelineEvent, StateEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, RoomId};
use matrix_sdk::{Client, Room};
use serde_json::{json, Value};

use crate::call;
use crate::protocol::event;
use crate::runtime::Sink;

const RING_TYPES: [&str; 2] = ["org.matrix.msc4075.rtc.notification", "m.rtc.notification"];
const DECLINE_TYPE: &str = "org.matrix.msc4310.rtc.decline";
const MEMBER_TYPES: [&str; 2] = ["org.matrix.msc3401.call.member", "m.call.member"];
/// MSC4075: receivers cap the lifetime at two minutes.
const MAX_LIFETIME_MS: u64 = 120_000;
const DEFAULT_LIFETIME_MS: u64 = 90_000;
/// Clock skew between the caller and the server.
const CLOCK_SKEW_MS: u64 = 30_000;
/// The caller's membership may land a moment after its ring.
const MEMBERSHIP_WAIT: Duration = Duration::from_secs(4);
/// Rings another own device declined; one arriving in the same sync stays silent.
static DECLINED: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

fn declined(ring: &str) -> bool {
    DECLINED.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|seen| seen == ring)
}

pub fn room_of(client: &Client, room_id: &str) -> Option<Room> {
    client.get_room(&RoomId::parse(room_id).ok()?)
}

/// Members of a DM other than us; empty where we cannot tell.
async fn others(room: &Room) -> Vec<String> {
    let own = room.own_user_id().to_owned();
    match room.members(matrix_sdk::RoomMemberships::ACTIVE).await {
        Ok(members) => members
            .iter()
            .map(|m| m.user_id().to_owned())
            .filter(|u| *u != own)
            .map(|u| u.to_string())
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Senders with a membership; `live` keeps only non-empty ones.
async fn members_in_call(room: &Room, live: bool) -> Vec<String> {
    let mut senders = Vec::new();
    for kind in MEMBER_TYPES {
        let Ok(events) = room.get_state_events(StateEventType::from(kind)).await else { continue };
        for ev in events {
            let RawAnySyncOrStrippedState::Sync(raw) = ev else { continue };
            let Ok(value) = raw.deserialize_as::<Value>() else { continue };
            let empty = value
                .get("content")
                .and_then(Value::as_object)
                .is_none_or(|content| content.is_empty());
            if live && empty {
                continue;
            }
            if let Some(sender) = value.get("sender").and_then(Value::as_str) {
                senders.push(sender.to_owned());
            }
        }
    }
    senders
}

/// The other member has been in a MatrixRTC call here, even an ended one.
pub async fn peer_has_membership(room: &Room) -> bool {
    let peers = others(room).await;
    members_in_call(room, false).await.iter().any(|s| peers.contains(s))
}

/// The other member is in a call here now; our own leftover membership does not count.
pub async fn peer_in_call(room: &Room) -> bool {
    let peers = others(room).await;
    members_in_call(room, true).await.iter().any(|s| peers.contains(s))
}

pub async fn decline(client: &Client, room_id: &str, event_id: &str) -> Result<(), &'static str> {
    let room = room_of(client, room_id).ok_or(super::code::BAD_ROOM)?;
    send_reference(&room, DECLINE_TYPE, event_id).await
}

async fn send_reference(room: &Room, kind: &str, event_id: &str) -> Result<(), &'static str> {
    let content = json!({ "m.relates_to": { "rel_type": "m.reference", "event_id": event_id } });
    let send = room.send_raw(kind, content).with_request_config(super::request_config());
    send.await.map(|_| ()).map_err(|_| super::code::FAILED)
}

/// Whether the ring is addressed to us: our id among the mentions, or the room.
fn mentions_us(content: &Value, own: &str) -> bool {
    let Some(mentions) = content.get("m.mentions") else { return true };
    mentions.get("room").and_then(Value::as_bool).unwrap_or(false)
        || mentions
            .get("user_ids")
            .and_then(Value::as_array)
            .is_some_and(|ids| ids.iter().any(|id| id.as_str() == Some(own)))
}

pub fn install(client: &Client, sink: Arc<Sink>) {
    // A ring ends when its caller leaves, or when another own device joins.
    client.add_event_handler({
        let sink = sink.clone();
        move |raw: Raw<AnySyncStateEvent>, room: Room| {
            let sink = sink.clone();
            async move {
                let Ok(value) = raw.deserialize_as::<Value>() else { return };
                let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
                if !MEMBER_TYPES.contains(&kind) {
                    return;
                }
                let live = value
                    .get("content")
                    .and_then(Value::as_object)
                    .is_some_and(|content| !content.is_empty());
                let sender = value.get("sender").and_then(Value::as_str).unwrap_or("");
                sink.emit(event(
                    "rtc.member",
                    json!({ "roomId": room.room_id().as_str(), "sender": sender, "live": live }),
                ));
            }
        }
    });

    client.add_event_handler(move |raw: Raw<AnySyncTimelineEvent>, room: Room, client: Client| {
        let sink = sink.clone();
        async move {
            let Ok(value) = raw.deserialize_as::<Value>() else { return };
            let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
            let Some(own) = client.user_id().map(|u| u.to_string()) else { return };
            let sender = value.get("sender").and_then(Value::as_str).unwrap_or("").to_owned();
            // Declined on another own device (MSC4310): the ring ends here too.
            if sender == own && (kind == DECLINE_TYPE || kind == "m.rtc.decline") {
                let ring = value.pointer("/content/m.relates_to/event_id").and_then(Value::as_str).unwrap_or("");
                {
                    let mut seen = DECLINED.lock().unwrap_or_else(|p| p.into_inner());
                    seen.push_back(ring.to_owned());
                    if seen.len() > 16 {
                        seen.pop_front();
                    }
                }
                sink.emit(event("rtc.declined", json!({ "roomId": room.room_id().as_str(), "ring": ring })));
                return;
            }
            if sender == own || sender.is_empty() {
                return;
            }
            let content = value.get("content").cloned().unwrap_or(Value::Null);
            if !RING_TYPES.contains(&kind) {
                return;
            }
            if content.get("notification_type").and_then(Value::as_str) != Some("ring") || !mentions_us(&content, &own) {
                return;
            }
            let lifetime = content
                .get("lifetime")
                .and_then(Value::as_u64)
                .unwrap_or(DEFAULT_LIFETIME_MS)
                .min(MAX_LIFETIME_MS);
            let sent = value.get("origin_server_ts").and_then(Value::as_u64).unwrap_or(0);
            let now = u64::from(MilliSecondsSinceUnixEpoch::now().get());
            let age = now.saturating_sub(sent);
            if age > lifetime + CLOCK_SKEW_MS {
                return;
            }
            let Some(event_id) = value.get("event_id").and_then(Value::as_str).map(str::to_owned) else { return };

            // One policy for both call kinds: who may ring, and the brake.
            if !call::may_ring(&sender, &room) {
                sink.emit(event("call.blocked", json!({ "reason": "policy", "roomId": room.room_id().as_str() })));
                return;
            }
            if !call::ring_is_due(&sender, &event_id, call::policy().flood) {
                sink.emit(event("call.blocked", json!({ "reason": "repeat", "roomId": room.room_id().as_str() })));
                return;
            }
            let ring = call::ring_as_call(&client, &room, &value).await.unwrap_or(call::UNKNOWN_RING);
            let intent = content.get("m.call.intent").and_then(Value::as_str).unwrap_or("audio").to_owned();

            // No noise for a session that is not there: the caller must be in it.
            tokio::spawn(async move {
                let deadline = tokio::time::Instant::now() + MEMBERSHIP_WAIT;
                loop {
                    if members_in_call(&room, true).await.contains(&sender) {
                        break;
                    }
                    if tokio::time::Instant::now() >= deadline {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                let encrypted = room.latest_encryption_state().await.ok().map(|state| state.is_encrypted());
                // Checked last, right before the ring: a decline may have come in while waiting.
                if declined(&event_id) {
                    return;
                }
                sink.emit(event(
                    "rtc.ring",
                    json!({
                        "roomId": room.room_id().as_str(),
                        "sender": sender,
                        "eventId": event_id,
                        "video": intent == "video" && call::policy().video,
                        "ageMs": age,
                        "lifetimeMs": lifetime,
                        "show": ring.show,
                        "audible": ring.audible,
                        "encrypted": encrypted,
                    }),
                ));
            });
        }
    });
}

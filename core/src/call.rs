//! Call signalling: Matrix carries the negotiation only. The media travels
//! over WebRTC, which the Qt side drives with GStreamer.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use matrix_sdk::{
    ruma::{
        api::{client::voip::get_turn_server_info, error::FromHttpResponseError},
        events::{
            call::{
                answer::{CallAnswerEventContent, SyncCallAnswerEvent},
                candidates::{CallCandidatesEventContent, Candidate, SyncCallCandidatesEvent},
                hangup::{CallHangupEventContent, SyncCallHangupEvent},
                invite::{CallInviteEventContent, SyncCallInviteEvent},
                reject::{CallRejectEventContent, SyncCallRejectEvent},
                select_answer::{CallSelectAnswerEventContent, SyncCallSelectAnswerEvent},
                SessionDescription,
            },
            AnyMessageLikeEventContent, AnySyncTimelineEvent,
        },
        push::{Action, AnyPushRuleRef, PushConditionRoomCtx, RuleKind, Ruleset},
        serde::Raw,
        MilliSecondsSinceUnixEpoch, OwnedVoipId, RoomId, UInt, UserId, VoipVersionId,
    },
    event_handler::RawEvent,
    Client, HttpError, Room, RoomMemberships,
};
use matrix_sdk::deserialized_responses::EncryptionInfo;
use serde_json::{json, Value};

use crate::protocol::event;
use crate::runtime::Sink;

/// How long an invitation stays valid, in milliseconds. The other side stops
/// showing the call as ringing once this has passed.
const INVITE_LIFETIME: u64 = 60_000;

fn room_of(client: &Client, room_id: &str) -> Result<Room, String> {
    let parsed = RoomId::parse(room_id).map_err(|_| "not a room identifier".to_owned())?;
    client
        .get_room(&parsed)
        .ok_or_else(|| "room is not known".to_owned())
}

/// Whether an SDP offers a video line that is actually live. Walks the section:
/// a port of zero counts as refused only where no `a=bundle-only` follows before
/// the next media line.
fn offers_active_video(sdp: &str) -> bool {
    let mut in_video = false;
    let mut port_zero = false;
    for line in sdp.lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with("m=") {
            // The previous video section ended without `a=bundle-only`.
            if in_video && !port_zero {
                return true;
            }
            in_video = line.starts_with("m=video");
            port_zero = in_video
                && line
                    .split_whitespace()
                    .nth(1)
                    .map(|port| port == "0")
                    .unwrap_or(false);
            continue;
        }
        if in_video && port_zero && line == "a=bundle-only" {
            return true;
        }
    }
    in_video && !port_zero
}

/// The offer without its candidate lines: the caller's addresses go out only
/// after an answer, in the held candidates, never in the invite itself.
fn without_candidates(sdp: &str) -> String {
    sdp.split('\n')
        .filter(|line| {
            let line = line.trim_end_matches('\r');
            !line.starts_with("a=candidate:") && line != "a=end-of-candidates"
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Rings the other side, offering the local session description.
pub async fn invite(
    client: &Client,
    room_id: &str,
    call_id: &str,
    party_id: &str,
    sdp: String,
) -> Result<Option<String>, String> {
    let room = room_of(client, room_id)?;

    // Same rule as for an incoming call: in a room with more than two people the
    // call id is public and whoever answers first gets the microphone.
    if !policy().groups && room.active_members_count() > 2 {
        return Err("calls in group rooms are switched off".to_owned());
    }

    let mut content = CallInviteEventContent::new(
        OwnedVoipId::from(call_id.to_owned()),
        UInt::new(INVITE_LIFETIME).unwrap_or(UInt::MAX),
        SessionDescription::new("offer".to_owned(), without_candidates(&sdp)),
        VoipVersionId::V1,
    );
    content.party_id = Some(OwnedVoipId::from(party_id.to_owned()));

    room.send(AnyMessageLikeEventContent::CallInvite(content))
        .await
        .map_err(|error| format!("could not place the call: {}", crate::text::scrub_ids(&error.to_string())))?;

    // Who is allowed to answer. Binding it here closes the window in which any
    // member could answer first; the engine keeps its "first answer wins" rule.
    let own = room.own_user_id().to_owned();
    let expected = room
        .members_no_sync(RoomMemberships::JOIN)
        .await
        .ok()
        .and_then(|members| {
            let others: Vec<String> = members
                .iter()
                .map(|member| member.user_id().to_string())
                .filter(|user| user != own.as_str())
                .collect();
            if others.len() == 1 {
                others.into_iter().next()
            } else {
                None
            }
        });
    Ok(expected)
}

/// Accepts a call with the local answer.
pub async fn answer(
    client: &Client,
    room_id: &str,
    call_id: &str,
    party_id: &str,
    sdp: String,
) -> Result<(), String> {
    let room = room_of(client, room_id)?;

    let mut content = CallAnswerEventContent::new(
        SessionDescription::new("answer".to_owned(), sdp),
        OwnedVoipId::from(call_id.to_owned()),
        VoipVersionId::V1,
    );
    content.party_id = Some(OwnedVoipId::from(party_id.to_owned()));

    room.send(AnyMessageLikeEventContent::CallAnswer(content))
        .await
        .map(|_| ())
        .map_err(|error| format!("could not answer: {error}"))
}

/// Forwards gathered ICE candidates. An empty candidate string ends the list,
/// as version 1 of the specification has it.
pub async fn candidates(
    client: &Client,
    room_id: &str,
    call_id: &str,
    party_id: &str,
    entries: Vec<Value>,
) -> Result<(), String> {
    let room = room_of(client, room_id)?;

    let list: Vec<Candidate> = entries
        .into_iter()
        .filter_map(|entry| {
            let candidate = entry.get("candidate")?.as_str()?.to_owned();
            let mut parsed = Candidate::new(candidate);
            parsed.sdp_mid = entry
                .get("sdpMid")
                .and_then(|value| value.as_str())
                .map(|value| value.to_owned());
            parsed.sdp_m_line_index = entry
                .get("sdpMLineIndex")
                .and_then(|value| value.as_u64())
                .and_then(|value| UInt::new(value));
            Some(parsed)
        })
        .collect();

    if list.is_empty() {
        return Ok(());
    }

    let mut content =
        CallCandidatesEventContent::new(OwnedVoipId::from(call_id.to_owned()), list, VoipVersionId::V1);
    content.party_id = Some(OwnedVoipId::from(party_id.to_owned()));

    room.send(AnyMessageLikeEventContent::CallCandidates(content))
        .await
        .map(|_| ())
        .map_err(|error| format!("could not send candidates: {error}"))
}

/// Ends a call, whether it was answered or not.
pub async fn hangup(
    client: &Client,
    room_id: &str,
    call_id: &str,
    party_id: &str,
) -> Result<(), String> {
    let room = room_of(client, room_id)?;

    let mut content =
        CallHangupEventContent::new(OwnedVoipId::from(call_id.to_owned()), VoipVersionId::V1);
    content.party_id = Some(OwnedVoipId::from(party_id.to_owned()));

    room.send(AnyMessageLikeEventContent::CallHangup(content))
        .await
        .map(|_| ())
        .map_err(|error| format!("could not hang up: {error}"))
}

/// Declines a call that was never answered (v1): unlike a hangup, it also
/// stops this account's other devices ringing.
pub async fn reject(
    client: &Client,
    room_id: &str,
    call_id: &str,
    party_id: &str,
) -> Result<(), String> {
    let room = room_of(client, room_id)?;
    let content = CallRejectEventContent::new(
        OwnedVoipId::from(call_id.to_owned()),
        OwnedVoipId::from(party_id.to_owned()),
        VoipVersionId::V1,
    );
    room.send(AnyMessageLikeEventContent::CallReject(content))
        .await
        .map(|_| ())
        .map_err(|error| format!("could not decline the call: {error}"))
}

/// The caller names the answer it took, so the other devices that answered stop.
pub async fn select_answer(
    client: &Client,
    room_id: &str,
    call_id: &str,
    party_id: &str,
    selected_party_id: &str,
) -> Result<(), String> {
    let room = room_of(client, room_id)?;
    let content = CallSelectAnswerEventContent::new(
        OwnedVoipId::from(call_id.to_owned()),
        OwnedVoipId::from(party_id.to_owned()),
        OwnedVoipId::from(selected_party_id.to_owned()),
        VoipVersionId::V1,
    );
    room.send(AnyMessageLikeEventContent::CallSelectAnswer(content))
        .await
        .map(|_| ())
        .map_err(|error| format!("could not select the answer: {error}"))
}

/// Credentials for the homeserver's TURN server: without a relay two devices
/// behind NAT negotiate happily and then hear nothing.
pub async fn turn_servers(client: &Client) -> Result<Value, String> {
    let response = match client.send(get_turn_server_info::v3::Request::new()).await {
        Ok(response) => response,
        // No TURN configured: the reference homeserver answers `{}`, others 404 or unrecognized.
        Err(error) if no_relay_configured(&error) => return Ok(json!({ "uris": [] })),
        Err(error) => return Err(format!("no relay available: {error}")),
    };

    Ok(json!({
        "username": response.username,
        "password": response.password,
        "uris": response.uris,
        "ttl": response.ttl.as_secs(),
    }))
}

fn no_relay_configured(error: &HttpError) -> bool {
    if error.is_endpoint_not_implemented() {
        return true;
    }
    if let HttpError::Api(inner) = error {
        if matches!(**inner, FromHttpResponseError::Deserialization(_)) {
            return true;
        }
    }
    error.as_client_api_error().map(|api| api.status_code.as_u16()) == Some(404)
}

/// A call event sent in the clear into a room that encrypts is refused: its SDP
/// would pick the DTLS keys, so a homeserver could put itself into the call.
/// An unknown room state counts as encrypted, the side that changes nothing.
fn plain_in_encrypted(room: &Room, encryption: &Option<EncryptionInfo>) -> bool {
    encryption.is_none() && !matches!(room.encryption_state(), matrix_sdk::EncryptionState::NotEncrypted)
}

/// Who may make this phone ring, enforced here before anything is emitted -
/// and answered in no way: a hangup would confirm the account is online.
#[derive(Clone)]
pub struct CallPolicy {
    /// "all", "direct" or "list".
    pub who: String,
    /// Whether a call arriving in a room with more than two members counts.
    pub groups: bool,
    /// Whether an offer with video may open the camera.
    pub video: bool,
    /// Whether a caller has to wait between two calls.
    pub flood: bool,
    /// People who may always call, whatever `who` says.
    pub allowed: Vec<String>,
    /// Classic m.call calls at all; off, none rings and none is answered.
    pub classic: bool,
}

impl Default for CallPolicy {
    fn default() -> Self {
        Self {
            who: "direct".to_owned(),
            groups: false,
            video: false,
            flood: false,
            allowed: Vec::new(),
            classic: false,
        }
    }
}

static POLICY: Mutex<Option<CallPolicy>> = Mutex::new(None);
/// When each caller last rang, and for which call. A second genuine attempt
/// after a missed call must get through, which a flat minute swallowed.
static LAST_RING: Mutex<Option<HashMap<String, (Instant, String)>>> = Mutex::new(None);
const RING_INTERVAL: Duration = Duration::from_secs(10);

/// Drops the policy and the ring history. Called on sign-out: the allow list
/// names people, and it belongs to the account that is leaving.
pub fn forget_state() {
    if let Ok(mut guard) = POLICY.lock() {
        *guard = None;
    }
    if let Ok(mut guard) = LAST_RING.lock() {
        *guard = None;
    }
}

pub fn set_policy(policy: CallPolicy) {
    if let Ok(mut guard) = POLICY.lock() {
        *guard = Some(policy);
    }
}

pub(crate) fn policy() -> CallPolicy {
    POLICY
        .lock()
        .ok()
        .and_then(|guard| guard.clone())
        .unwrap_or_default()
}

/// Whether this caller is due a ring. The same call never rings twice - that is
/// the invitation arriving again - a different one waits out a short floor.
pub(crate) fn ring_is_due(sender: &str, call_id: &str, brake: bool) -> bool {
    let Ok(mut guard) = LAST_RING.lock() else {
        return true;
    };
    let seen = guard.get_or_insert_with(HashMap::new);
    let now = Instant::now();
    if let Some((last, last_call)) = seen.get(sender) {
        // The same call arriving again is never a second ring, brake or not:
        // that is the invitation repeating, not a new attempt.
        if last_call == call_id {
            return false;
        }
        if brake && now.duration_since(*last) < RING_INTERVAL {
            return false;
        }
    }
    seen.insert(sender.to_owned(), (now, call_id.to_owned()));
    true
}

/// Nothing here awaits: the SDK runs handlers inline while processing a sync,
/// so every await delays the ring itself.
pub(crate) fn may_ring(sender: &str, room: &Room) -> bool {
    let policy = policy();

    // A room with more people is where the call id is public, which is what makes
    // a call there worth hijacking. The allow list says who may call, not where from.
    if !policy.groups && room.active_members_count() > 2 {
        return false;
    }

    if policy.allowed.iter().any(|allowed| allowed == sender) {
        return true;
    }

    match policy.who.as_str() {
        "all" => true,
        "list" => false,
        // A direct chat, not merely a room with two people in it - which is any
        // room a stranger shares. `m.direct` is per account, by the server.
        _ => !room.direct_targets().is_empty(),
    }
}

/// How a ringing call is presented: the call page at all, and with a tone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ring {
    pub(crate) show: bool,
    pub(crate) audible: bool,
}

/// Rules that cannot be read ring: a call silenced by mistake is the harmful failure.
pub(crate) const UNKNOWN_RING: Ring = Ring { show: true, audible: true };

const CALL_RULE: &str = ".m.rule.call";

fn rings(actions: &[Action]) -> bool {
    actions.iter().any(Action::should_notify) && actions.iter().any(|action| action.sound().is_some())
}

/// "Calls: off" hides a call unless a rule ahead of it asks for a notification (a room
/// set to all messages); a silent rule shows the page mute; none rings past the call level.
async fn ring_mode<T>(rules: &Ruleset, event: &Raw<T>, context: &PushConditionRoomCtx) -> Ring {
    let call = rules.get(RuleKind::Underride, CALL_RULE);
    let call_disabled = call.is_some_and(|rule| !rule.enabled());
    let call_off = call.is_some_and(|rule| !rule.enabled() || !rule.triggers_notification());
    let matched = rules.get_match(event, context).await;
    // Underride is the call rule or what a switched-off one falls through to.
    let notified_ahead = match matched {
        Some(AnyPushRuleRef::Underride(_)) | None => false,
        Some(rule) => rule.triggers_notification(),
    };
    // A server without the call rule has no call level to cap with.
    let call_rings = call.is_none_or(|rule| rule.enabled() && rings(rule.actions()));
    Ring {
        show: !(call_off && !notified_ahead),
        audible: call_rings && matched.is_some_and(|rule| rings(rule.actions())),
    }
}

/// Bounded: this runs inside the sync, and the candidates behind the invite wait.
const PUSH_BOUND: Duration = Duration::from_secs(2);

/// The account's rules on this invite, from the store; `None` where they cannot be read.
pub(crate) async fn invite_ring(client: &Client, room: &Room, raw: &RawEvent) -> Option<Ring> {
    let event = Raw::<AnySyncTimelineEvent>::from_json(raw.0.clone());
    let read = async {
        let context = room.push_condition_room_ctx().await.ok()??;
        let rules = client.account().push_rules().await.ok()?;
        Some(ring_mode(&rules, &event, &context).await)
    };
    tokio::time::timeout(PUSH_BOUND, read).await.ok().flatten()
}

/// A native ring matches no push rule of its own: read it as the call it is,
/// so mute and "calls off" decide as for a classic ring.
pub(crate) async fn ring_as_call(client: &Client, room: &Room, value: &serde_json::Value) -> Option<Ring> {
    // Without its content: the ring's own m.mentions would hit the mention rule first.
    let mut call = value.clone();
    call["type"] = serde_json::Value::from("m.call.invite");
    call["content"] = serde_json::json!({});
    let event = Raw::<AnySyncTimelineEvent>::from_json(serde_json::value::to_raw_value(&call).ok()?);
    let read = async {
        let context = room.push_condition_room_ctx().await.ok()??;
        let rules = client.account().push_rules().await.ok()?;
        Some(ring_mode(&rules, &event, &context).await)
    };
    tokio::time::timeout(PUSH_BOUND, read).await.ok().flatten()
}

/// In a room of two only the other member answers; the engine's peer may still be
/// unset when the answer comes. A store that cannot tell leaves it to the engine.
async fn answer_may_come_from(room: &Room, sender: &UserId) -> bool {
    let own = room.own_user_id().to_owned();
    let read = tokio::time::timeout(PUSH_BOUND, room.members_no_sync(RoomMemberships::JOIN)).await;
    let Ok(Ok(members)) = read else {
        return true;
    };
    let others: Vec<_> = members
        .iter()
        .map(|member| member.user_id())
        .filter(|user| *user != own)
        .collect();
    others.len() != 1 || others[0] == sender
}

/// Handlers run inline in the sync: every wait here is bounded, and the invite's
/// keeps its candidates behind it.
pub fn install(client: &Client, sink: Arc<Sink>) {
    client.add_event_handler({
        let sink = sink.clone();
        move |ev: SyncCallInviteEvent, room: Room, client: Client, raw: RawEvent, encryption: Option<EncryptionInfo>| {
            let sink = sink.clone();
            async move {
                let Some(ev) = ev.as_original() else { return };
                if plain_in_encrypted(&room, &encryption) {
                    return;
                }
                // Our own events echo back through sync; acting on them would
                // make the caller answer, then hang up, its own call.
                if Some(&*ev.sender) == client.user_id() {
                    return;
                }
                // A replayed invite must not ring for a call that ended: its own `lifetime` is
                // the window. The skew is far larger - a fast clock would eat every call.
                const CLOCK_SKEW_MS: u64 = 5 * 60 * 1000;
                let now = u64::from(MilliSecondsSinceUnixEpoch::now().get());
                let sent = u64::from(ev.origin_server_ts.get());
                if now.saturating_sub(sent) > u64::from(ev.content.lifetime) + CLOCK_SKEW_MS {
                    return;
                }

                // Decided here, not in the UI: a refused call must not reach the screen. The
                // reason goes out so a silent phone can be told from one nobody called.
                if !policy().classic {
                    sink.emit(event(
                        "call.blocked",
                        json!({ "reason": "classic", "roomId": room.room_id().as_str() }),
                    ));
                    return;
                }
                if !may_ring(ev.sender.as_str(), &room) {
                    sink.emit(event(
                        "call.blocked",
                        json!({ "reason": "policy", "roomId": room.room_id().as_str() }),
                    ));
                    return;
                }
                if !ring_is_due(
                    ev.sender.as_str(),
                    ev.content.call_id.as_str(),
                    policy().flood,
                ) {
                    sink.emit(event(
                        "call.blocked",
                        json!({ "reason": "repeat", "roomId": room.room_id().as_str() }),
                    ));
                    return;
                }

                // Whether the offer carries video, so the UI can say what is offered and
                // open the camera only on the user's choice.
                //
                // Port 0 alone does *not* mean declined. Under BUNDLE every media
                // line after the first is written with port 0 plus `a=bundle-only`
                // and runs over the first line's transport (RFC 9143) - which is
                // exactly what `bundle-policy=max-bundle` makes webrtcbin do, so
                // xmatic's own video offers looked declined to xmatic. Measured on
                // the device: `m=video 0 … | a=bundle-only | a=sendrecv |
                // a=rtpmap:96 VP8/90000`. Declined is port 0 *without* it.
                let offers_video = offers_active_video(&ev.content.offer.sdp);

                // The media lines of their offer, and nothing else: port and codec
                // numbers, no addresses. Without this "no video offered" is a
                // claim about a string nobody has seen.
                let media_lines: Vec<&str> = ev
                    .content
                    .offer
                    .sdp
                    .lines()
                    .filter(|line| line.starts_with("m="))
                    .collect();
                sink.emit(event(
                    "core.log",
                    json!({
                        "level": "warn",
                        "target": "xmatic",
                        "message": format!(
                            "incoming offer media lines: {}",
                            media_lines.join(" | ")
                        ),
                    }),
                ));

                // Inline, not spawned: the caller's candidates must not overtake the invite.
                let read = invite_ring(&client, &room, &raw).await;
                let ring = read.unwrap_or(UNKNOWN_RING);
                sink.emit(event(
                    "core.log",
                    json!({
                        "level": "info",
                        "target": "xmatic",
                        "message": format!(
                            "incoming call push rules {}: show {}, audible {}",
                            if read.is_some() { "read" } else { "unknown" },
                            ring.show,
                            ring.audible
                        ),
                    }),
                ));

                // How old the invitation is by the time this device rings.
                // Says whether a late ring was made here or on the way.
                sink.emit(event(
                    "call.invite",
                    json!({
                        "roomId": room.room_id().as_str(),
                        "sender": ev.sender.as_str(),
                        "callId": ev.content.call_id.as_str(),
                        "partyId": ev.content.party_id.as_ref().map(|id| id.as_str()),
                        "version": ev.content.version.as_str(),
                        "sdp": ev.content.offer.sdp,
                        "video": offers_video && policy().video,
                        "videoOffered": offers_video,
                        "ageMs": now.saturating_sub(sent),
                        "lifetimeMs": u64::from(ev.content.lifetime),
                        "show": ring.show,
                        "audible": ring.audible,
                    }),
                ));
            }
        }
    });

    client.add_event_handler({
        let sink = sink.clone();
        move |ev: SyncCallAnswerEvent, room: Room, client: Client, encryption: Option<EncryptionInfo>| {
            let sink = sink.clone();
            async move {
                let Some(ev) = ev.as_original() else { return };
                if plain_in_encrypted(&room, &encryption) {
                    return;
                }
                // An answer from this account is another of its devices picking
                // the call up - the party id says which one. Dropped outright,
                // the phones that did not answer keep ringing, because nothing
                // else tells them the call is taken.
                if Some(&*ev.sender) == client.user_id() {
                    sink.emit(event(
                        "call.answeredElsewhere",
                        json!({
                            "roomId": room.room_id().as_str(),
                            "callId": ev.content.call_id.as_str(),
                            "partyId": ev.content.party_id.as_ref().map(|id| id.as_str()),
                        }),
                    ));
                    return;
                }
                if !answer_may_come_from(&room, &ev.sender).await {
                    sink.emit(event(
                        "core.log",
                        json!({ "level": "warn", "target": "xmatic",
                                "message": "call answer from outside the two-person room dropped" }),
                    ));
                    return;
                }
                sink.emit(event(
                    "call.answer",
                    json!({
                        "roomId": room.room_id().as_str(),
                        "sender": ev.sender.as_str(),
                        "callId": ev.content.call_id.as_str(),
                        "partyId": ev.content.party_id.as_ref().map(|id| id.as_str()),
                        "sdp": ev.content.answer.sdp,
                    }),
                ));
            }
        }
    });

    client.add_event_handler({
        let sink = sink.clone();
        move |ev: SyncCallCandidatesEvent, room: Room, client: Client, encryption: Option<EncryptionInfo>| {
            let sink = sink.clone();
            async move {
                let Some(ev) = ev.as_original() else { return };
                if plain_in_encrypted(&room, &encryption) {
                    return;
                }
                if Some(&*ev.sender) == client.user_id() {
                    return;
                }
                let list: Vec<Value> = ev
                    .content
                    .candidates
                    .iter()
                    .map(|candidate| {
                        json!({
                            "candidate": candidate.candidate,
                            "sdpMid": candidate.sdp_mid,
                            "sdpMLineIndex": candidate.sdp_m_line_index.map(u64::from),
                        })
                    })
                    .collect();

                sink.emit(event(
                    "call.candidates",
                    json!({
                        "roomId": room.room_id().as_str(),
                        "sender": ev.sender.as_str(),
                        "callId": ev.content.call_id.as_str(),
                        "candidates": list,
                    }),
                ));
            }
        }
    });

    client.add_event_handler({
        let sink = sink.clone();
        move |ev: SyncCallHangupEvent, room: Room, client: Client, encryption: Option<EncryptionInfo>| {
            let sink = sink.clone();
            async move {
                let Some(ev) = ev.as_original() else { return };
                if plain_in_encrypted(&room, &encryption) {
                    return;
                }
                if Some(&*ev.sender) == client.user_id() {
                    return;
                }
                sink.emit(event(
                    "call.hangup",
                    json!({
                        "roomId": room.room_id().as_str(),
                        "sender": ev.sender.as_str(),
                        "callId": ev.content.call_id.as_str(),
                        "partyId": ev.content.party_id.as_ref().map(|id| id.as_str()),
                    }),
                ));
            }
        }
    });

    // A decline: from the other side it ends our offer, from another of our
    // devices it ends the ringing here.
    client.add_event_handler({
        let sink = sink.clone();
        move |ev: SyncCallRejectEvent, room: Room, client: Client, encryption: Option<EncryptionInfo>| {
            let sink = sink.clone();
            async move {
                let Some(ev) = ev.as_original() else { return };
                if plain_in_encrypted(&room, &encryption) {
                    return;
                }
                let own = Some(&*ev.sender) == client.user_id();
                sink.emit(event(
                    if own { "call.answeredElsewhere" } else { "call.hangup" },
                    json!({
                        "roomId": room.room_id().as_str(),
                        "sender": ev.sender.as_str(),
                        "callId": ev.content.call_id.as_str(),
                        "partyId": ev.content.party_id.as_str(),
                        "declined": true,
                    }),
                ));
            }
        }
    });

    // The caller's choice among several answering devices.
    client.add_event_handler({
        let sink = sink.clone();
        move |ev: SyncCallSelectAnswerEvent, room: Room, client: Client, encryption: Option<EncryptionInfo>| {
            let sink = sink.clone();
            async move {
                let Some(ev) = ev.as_original() else { return };
                if plain_in_encrypted(&room, &encryption) {
                    return;
                }
                if Some(&*ev.sender) == client.user_id() {
                    return;
                }
                sink.emit(event(
                    "call.selectAnswer",
                    json!({
                        "roomId": room.room_id().as_str(),
                        "sender": ev.sender.as_str(),
                        "callId": ev.content.call_id.as_str(),
                        "selectedPartyId": ev.content.selected_party_id.as_str(),
                    }),
                ));
            }
        }
    });
}

#[cfg(test)]
mod video_offer_tests {
    use super::offers_active_video;

    #[test]
    fn bundle_only_is_not_a_refusal() {
        let sdp = "v=0\r\na=group:BUNDLE audio0 video1\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:audio0\r\nm=video 0 UDP/TLS/RTP/SAVPF 96\r\na=bundle-only\r\na=sendrecv\r\na=rtpmap:96 VP8/90000\r\n";
        assert!(offers_active_video(sdp));
    }

    #[test]
    fn port_zero_alone_is_a_refusal() {
        let sdp = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\nm=video 0 UDP/TLS/RTP/SAVPF 96\r\na=inactive\r\n";
        assert!(!offers_active_video(sdp));
    }

    #[test]
    fn a_plain_port_offers_video() {
        let sdp = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\nm=video 9 UDP/TLS/RTP/SAVPF 96 97\r\na=sendrecv\r\n";
        assert!(offers_active_video(sdp));
    }

    #[test]
    fn a_voice_call_offers_none() {
        let sdp = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=sendrecv\r\n";
        assert!(!offers_active_video(sdp));
    }

    #[test]
    fn a_later_section_does_not_rescue_it() {
        let sdp = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\nm=video 0 UDP/TLS/RTP/SAVPF 96\r\nm=application 0 UDP/DTLS/SCTP webrtc-datachannel\r\na=bundle-only\r\n";
        assert!(!offers_active_video(sdp));
    }
}

#[cfg(test)]
mod ring_mode_tests {
    use super::{ring_mode, without_candidates, Ring, CALL_RULE, UNKNOWN_RING};
    use matrix_sdk::ruma::events::AnySyncTimelineEvent;
    use matrix_sdk::ruma::push::{
        Action, EventMatchConditionData, NewConditionalPushRule, NewPushRule, NewSimplePushRule,
        PushCondition, PushConditionRoomCtx, RuleKind, Ruleset, Tweak,
    };
    use matrix_sdk::ruma::serde::Raw;
    use matrix_sdk::ruma::{owned_room_id, uint, user_id};

    const ROOM: &str = "!r:example.org";

    async fn verdict(rules: &Ruleset) -> Ring {
        let user = user_id!("@a:example.org");
        let context = PushConditionRoomCtx::new(
            owned_room_id!("!r:example.org"),
            uint!(2),
            user.to_owned(),
            "a".to_owned(),
        );
        let invite: Raw<AnySyncTimelineEvent> = serde_json::from_str(
            r#"{"type":"m.call.invite","sender":"@b:example.org","event_id":"$e",
                "origin_server_ts":1,"content":{"call_id":"c","lifetime":60000,
                "version":"1","offer":{"type":"offer","sdp":"v=0"}}}"#,
        )
        .unwrap();
        ring_mode(rules, &invite, &context).await
    }

    fn defaults() -> Ruleset {
        Ruleset::server_default(user_id!("@a:example.org"))
    }

    fn noisy() -> Vec<Action> {
        vec![Action::Notify, Action::SetTweak(Tweak::Sound("default".into()))]
    }

    fn with_call(mut rules: Ruleset, actions: Vec<Action>) -> Ruleset {
        rules.set_actions(RuleKind::Underride, CALL_RULE, actions).unwrap();
        rules
    }

    fn with_room_rule(mut rules: Ruleset, actions: Vec<Action>) -> Ruleset {
        let rule = NewSimplePushRule::new(owned_room_id!("!r:example.org"), actions);
        rules.insert(NewPushRule::Room(rule), None, None).unwrap();
        rules
    }

    const SHOW_MUTE: Ring = Ring { show: true, audible: false };
    const HIDDEN: Ring = Ring { show: false, audible: false };

    #[tokio::test]
    async fn the_server_default_rings() {
        assert_eq!(verdict(&defaults()).await, Ring { show: true, audible: true });
    }

    #[tokio::test]
    async fn calls_off_hide_the_call() {
        assert_eq!(verdict(&with_call(defaults(), Vec::new())).await, Ring { show: false, audible: false });
    }

    #[tokio::test]
    async fn a_disabled_call_rule_is_calls_off() {
        let mut rules = defaults();
        rules.set_enabled(RuleKind::Underride, CALL_RULE, false).unwrap();
        assert_eq!(verdict(&rules).await, Ring { show: false, audible: false });
    }

    #[tokio::test]
    async fn calls_without_tone_show_silently() {
        assert_eq!(verdict(&with_call(defaults(), vec![Action::Notify])).await, SHOW_MUTE);
    }

    #[tokio::test]
    async fn a_muted_room_shows_silently() {
        let mut rules = defaults();
        let condition = PushCondition::EventMatch(EventMatchConditionData::new(
            "room_id".to_owned(),
            ROOM.to_owned(),
        ));
        let rule = NewConditionalPushRule::new(ROOM.to_owned(), vec![condition], Vec::new());
        rules.insert(NewPushRule::Override(rule), None, None).unwrap();
        assert_eq!(verdict(&rules).await, SHOW_MUTE);
    }

    #[tokio::test]
    async fn mentions_only_shows_silently() {
        assert_eq!(verdict(&with_room_rule(defaults(), Vec::new())).await, SHOW_MUTE);
    }

    #[tokio::test]
    async fn the_master_rule_shows_silently() {
        let mut rules = defaults();
        rules.set_enabled(RuleKind::Override, ".m.rule.master", true).unwrap();
        assert_eq!(verdict(&rules).await, SHOW_MUTE);
    }

    #[tokio::test]
    async fn calls_off_stays_hidden_in_a_silent_room() {
        let off = |rules| with_call(rules, Vec::new());
        assert_eq!(verdict(&off(with_room_rule(defaults(), Vec::new()))).await, HIDDEN);
        let mut master = off(defaults());
        master.set_enabled(RuleKind::Override, ".m.rule.master", true).unwrap();
        assert_eq!(verdict(&master).await, HIDDEN);
    }

    #[tokio::test]
    async fn a_noisy_room_is_not_louder_than_calls() {
        let quiet = with_call(with_room_rule(defaults(), noisy()), vec![Action::Notify]);
        assert_eq!(verdict(&quiet).await, SHOW_MUTE);
        let off = with_call(with_room_rule(defaults(), noisy()), Vec::new());
        assert_eq!(verdict(&off).await, SHOW_MUTE);
        let loud = with_room_rule(defaults(), noisy());
        assert_eq!(verdict(&loud).await, Ring { show: true, audible: true });
    }

    #[test]
    fn unknown_rings() {
        assert_eq!(UNKNOWN_RING, Ring { show: true, audible: true });
    }

    #[test]
    fn the_offer_loses_its_candidates() {
        let sdp = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:0\r\n\
                   a=candidate:1 1 UDP 2015363327 192.0.2.7 50000 typ host\r\n\
                   a=end-of-candidates\r\na=sendrecv\r\n";
        assert_eq!(
            without_candidates(sdp),
            "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:0\r\na=sendrecv\r\n"
        );
        let bare = "v=0\nm=audio 9 RTP/AVP 0\na=candidate:2 1 UDP 1 198.51.100.1 9 typ host";
        assert_eq!(without_candidates(bare), "v=0\nm=audio 9 RTP/AVP 0");
    }
}

#[cfg(test)]
mod relay_tests {
    use super::no_relay_configured;
    use matrix_sdk::ruma::api::{client::voip::get_turn_server_info, IncomingResponseExt};
    use matrix_sdk::ruma::exports::http;
    use matrix_sdk::{HttpError, RumaApiError};

    fn answer(status: u16, body: &str) -> Option<HttpError> {
        let response = http::Response::builder()
            .status(status)
            .body(body.as_bytes())
            .unwrap();
        get_turn_server_info::v3::Response::try_from_http_response(response)
            .err()
            .map(|error| HttpError::from(error.map(RumaApiError::MatrixError)))
    }

    #[test]
    fn an_empty_object_is_no_relay() {
        let error = answer(200, "{}").expect("ruma rejects {}");
        assert!(error.to_string().contains("missing field `username`"));
        assert!(no_relay_configured(&error));
    }

    #[test]
    fn not_found_and_unrecognized_are_no_relay() {
        let not_found = answer(404, r#"{"errcode":"M_NOT_FOUND","error":"x"}"#).unwrap();
        assert!(no_relay_configured(&not_found));
        let unknown = answer(404, r#"{"errcode":"M_UNRECOGNIZED","error":"x"}"#).unwrap();
        assert!(no_relay_configured(&unknown));
    }

    #[test]
    fn a_server_fault_stays_an_error() {
        let fault = answer(500, r#"{"errcode":"M_UNKNOWN","error":"x"}"#).unwrap();
        assert!(!no_relay_configured(&fault));
        let limited = answer(429, r#"{"errcode":"M_LIMIT_EXCEEDED","error":"x"}"#).unwrap();
        assert!(!no_relay_configured(&limited));
    }

    #[test]
    fn a_configured_relay_parses() {
        let body = r#"{"username":"u","password":"p","uris":["turn:t:3478"],"ttl":86400}"#;
        assert!(answer(200, body).is_none());
    }
}

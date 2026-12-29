//! Who sent an invitation, and the rooms shared with them. The details come
//! from local state; shared rooms are asked of the own homeserver only.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::join_all;
use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::api::client::discovery::get_capabilities;
use matrix_sdk::ruma::api::client::membership::get_mutual_rooms;
use matrix_sdk::ruma::api::client::membership::invite_user::{
    self, v3::InvitationRecipient, v3::InviteUserId,
};
use matrix_sdk::ruma::api::client::profile::get_profile;
use matrix_sdk::ruma::api::client::room::create_room;
use matrix_sdk::ruma::api::client::state::send_state_event;
use matrix_sdk::ruma::api::{MatrixVersion, SupportedVersions};
use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;
use matrix_sdk::ruma::events::room::member::{MembershipState, RoomMemberEventContent};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedRoomId, OwnedUserId, RoomId, UserId};
use matrix_sdk::{Client, HttpError, Room};
use serde_json::{json, Value};

use crate::protocol::{reply_error, reply_ok, Command};
use crate::runtime::Sink;
use crate::text::{few_breaks, one_line, scrub_ids, strip_bidi};
use crate::{roomlist, timeline};

const UNSTABLE_FEATURE: &str = "uk.half-shot.msc2666.query_mutual_rooms";
const STABLE_FEATURE: &str = "uk.half-shot.msc2666.query_mutual_rooms.stable";
/// For everything the server is asked here, all pages together.
const ASK_LIMIT: Duration = Duration::from_secs(15);
const INVITE_TIMEOUT: Duration = Duration::from_secs(30);
/// Reading the keys out of the backup takes its time in a long room.
const HISTORY_LIMIT: Duration = Duration::from_secs(120);
const MAX_PAGES: usize = 5;
/// Each one is a question to the server.
const MAX_SPELLINGS: usize = 8;
/// A stranger's text: a paragraph, not a wall.
const REASON_CHARS: usize = 500;

/// Which form of the question the server takes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    Stable,
    Unstable,
}

pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) {
    let id = command.id();
    let Some(client) = client else {
        sink.emit(reply_error(id, "not-signed-in"));
        return;
    };
    let outcome = match command {
        Command::InvitationDetails { room_id, .. } => details(&client, &room_id).await,
        Command::InvitationSharedRooms { room_id, .. } => shared_rooms(&client, &room_id).await,
        Command::InvitationSend { room_id, user_id, reason, .. } => {
            send(&client, &room_id, &user_id, &reason).await
        }
        _ => Err("failed"),
    };
    match outcome {
        Ok(data) => sink.emit(reply_ok(id, data)),
        Err(error) => sink.emit(reply_error(id, error)),
    }
}

fn known_room(client: &Client, room_id: &str) -> Result<Room, &'static str> {
    let parsed = RoomId::parse(room_id).map_err(|_| "bad-room")?;
    client.get_room(&parsed).ok_or("bad-room")
}

async fn details(client: &Client, room_id: &str) -> Result<Value, &'static str> {
    let room = known_room(client, room_id)?;
    let invite = room.invite_details().await.map_err(|error| {
        tracing::warn!("invitation: no details: {}", scrub_ids(&error.to_string()));
        "not-invited"
    })?;
    let name = invite
        .inviter
        .as_ref()
        .and_then(|member| member.display_name())
        .map(one_line)
        .unwrap_or_default();
    Ok(json!({
        "userId": strip_bidi(invite.inviter_id.as_str()),
        "displayName": name,
        "reason": shown_reason(invite.invitee.event().reason().unwrap_or_default()),
    }))
}

fn shown_reason(reason: &str) -> String {
    let cleaned = few_breaks(reason);
    if cleaned.chars().count() <= REASON_CHARS {
        return cleaned;
    }
    cleaned.chars().take(REASON_CHARS).chain(std::iter::once('…')).collect()
}

/// `complete` only where the server answered in full: the local store knows
/// members of opened rooms, so an empty list from it proves nothing.
async fn shared_rooms(client: &Client, room_id: &str) -> Result<Value, &'static str> {
    let room = known_room(client, room_id)?;
    let inviter = room.invite_details().await.map_err(|_| "not-invited")?.inviter_id;

    let mut rooms = known_locally(client, &inviter).await;
    let complete = match tokio::time::timeout(ASK_LIMIT, ask(client, &inviter)).await {
        Ok(Some((joined, complete))) => {
            rooms.extend(joined);
            complete
        }
        Ok(None) => false,
        Err(_) => {
            tracing::warn!("invitation: shared rooms not answered in time");
            false
        }
    };

    let mut names: Vec<String> = rooms
        .iter()
        .map(|id| {
            client
                .get_room(id)
                .and_then(|room| room.cached_display_name())
                .map(|name| one_line(&name.to_string()))
                .unwrap_or_else(|| id.as_str().to_owned())
        })
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    Ok(json!({ "sharedRooms": names, "complete": complete }))
}

/// Invites with the message beside the invitation, in the clear by design.
async fn send(client: &Client, room_id: &str, user_id: &str, reason: &str) -> Result<Value, &'static str> {
    let room = known_room(client, room_id)?;
    let reason = strip_bidi(reason.trim());
    if reason.chars().count() > REASON_CHARS {
        return Err("too-long");
    }
    let user = UserId::parse(user_id.trim()).map_err(|_| "bad-user")?;
    if let Some(doubt) = doubt(client, user_id).await {
        return Ok(json!({ "doubt": doubt }));
    }
    let note = invite(&room, &user, &reason).await?;
    Ok(json!({ "invited": true, "note": note }))
}

/// The menu's invitation: the same one, without a message.
pub async fn plain(client: &Client, room_id: &str, user_id: &str) -> Result<&'static str, &'static str> {
    let room = known_room(client, room_id)?;
    let user = UserId::parse(user_id.trim()).map_err(|_| "bad-user")?;
    invite(&room, &user, "").await
}

/// Invites, and hands over the keys to the earlier messages where the room shows them to
/// new members (MSC4268). Answers what did not come along: "", `noHistory`, `noMessage`.
async fn invite(room: &Room, user: &UserId, reason: &str) -> Result<&'static str, &'static str> {
    let shares = room.encryption_state().is_encrypted() && shown_to_new_members(&room.history_visibility_or_default());
    if !shares {
        request_invite(room, user, reason).await?;
        return Ok("");
    }
    // Without an own identity the SDK hands over nothing and does not say so.
    let own = room.own_user_id();
    if !matches!(room.client().encryption().get_user_identity(own).await, Ok(Some(_))) {
        request_invite(room, user, reason).await?;
        return Ok("noHistory");
    }
    // The SDK sends the keys, then an invitation without a message.
    match tokio::time::timeout(HISTORY_LIMIT, room.invite_user_by_id(user)).await {
        Ok(Ok(())) if reason.is_empty() => Ok(""),
        // Inviting again only adds the message.
        Ok(Ok(())) => Ok(request_invite(room, user, reason).await.map_or("noMessage", |()| "")),
        failed => {
            if let Ok(Err(error)) = failed {
                tracing::warn!("invitation: history not shared: {}", scrub_ids(&error.to_string()));
            } else {
                tracing::warn!("invitation: history not shared in time");
            }
            // The keys must not stand in the way of the invitation; its own answer counts.
            request_invite(room, user, reason).await.map(|()| "noHistory")
        }
    }
}

fn shown_to_new_members(visibility: &HistoryVisibility) -> bool {
    matches!(visibility, HistoryVisibility::Shared | HistoryVisibility::WorldReadable)
}

async fn request_invite(room: &Room, user: &UserId, reason: &str) -> Result<(), &'static str> {
    let mut invitee = InviteUserId::new(user.to_owned());
    invitee.reason = Some(reason.to_owned()).filter(|text| !text.is_empty());
    let request =
        invite_user::v3::Request::new(room.room_id().to_owned(), InvitationRecipient::UserId(invitee));
    let config = RequestConfig::new().disable_retry().timeout(INVITE_TIMEOUT);
    room.client().send(request).with_request_config(config).await.map_err(|error| refusal(&error))?;
    // As the SDK's own invite does: the next send must know the new member.
    room.mark_members_missing();
    Ok(())
}

/// What to ask the user before an invitation goes out: a server invites an account
/// nobody has without a word, and a display name is easily taken for the address.
/// `None` where the address exists, or nothing better is known.
pub async fn doubt(client: &Client, typed: &str) -> Option<Value> {
    let typed = typed.trim();
    let user = UserId::parse(typed).ok()?;
    // Only a clear "no such account" asks.
    if has_profile(client, &user).await != Some(false) {
        return None;
    }
    let mut candidates = known_spellings(client, &user).await;
    for spelling in usual_spellings(&user) {
        if !candidates.contains(&spelling) {
            candidates.push(spelling);
        }
    }
    candidates.truncate(MAX_SPELLINGS);
    let answers = join_all(candidates.iter().map(|candidate| has_profile(client, candidate))).await;
    let found: Vec<&str> = candidates
        .iter()
        .zip(answers)
        .filter(|(_, exists)| *exists == Some(true))
        .map(|(candidate, _)| candidate.as_str())
        .collect();
    (!found.is_empty()).then(|| json!({ "typed": typed, "suggestions": found }))
}

/// Accounts the homeserver's directory holds under this name, in whatever case.
async fn known_spellings(client: &Client, user: &UserId) -> Vec<OwnedUserId> {
    match tokio::time::timeout(ASK_LIMIT, client.search_users(user.localpart(), 20)).await {
        Ok(Ok(answer)) => answer
            .results
            .into_iter()
            .map(|entry| entry.user_id)
            .filter(|known| known != user && known.as_str().eq_ignore_ascii_case(user.as_str()))
            .collect(),
        _ => Vec::new(),
    }
}

/// The ways a name is usually written; every mix of cases would be thousands.
fn usual_spellings(user: &UserId) -> Vec<OwnedUserId> {
    let name = user.localpart();
    let lower = name.to_ascii_lowercase();
    let mut spellings = vec![
        lower.clone(),
        with_first(&lower, true),
        with_first(name, false),
        with_first(name, true),
        words_capitalised(&lower),
        name.to_ascii_uppercase(),
    ];
    let mut seen = BTreeSet::from([name.to_owned()]);
    spellings.retain(|spelling| seen.insert(spelling.clone()));
    spellings
        .into_iter()
        .filter_map(|spelling| UserId::parse(format!("@{spelling}:{}", user.server_name())).ok())
        .collect()
}

fn with_first(name: &str, upper: bool) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| {
        let first = if upper { first.to_ascii_uppercase() } else { first.to_ascii_lowercase() };
        std::iter::once(first).chain(chars).collect()
    })
}

fn words_capitalised(name: &str) -> String {
    let mut start = true;
    name.chars()
        .map(|c| {
            let shown = if start { c.to_ascii_uppercase() } else { c };
            start = !c.is_ascii_alphanumeric();
            shown
        })
        .collect()
}

/// `None` where the server could not or would not say.
async fn has_profile(client: &Client, user: &UserId) -> Option<bool> {
    let config = RequestConfig::new().disable_retry().timeout(ASK_LIMIT).force_auth();
    let request = get_profile::v3::Request::new(user.to_owned());
    match client.send(request).with_request_config(config).await {
        Ok(_) => Some(true),
        Err(error) => error
            .as_client_api_error()
            .is_some_and(|api| api.status_code.as_u16() == 404)
            .then_some(false),
    }
}

/// Why an invitation did not go out. No answer is not a refusal: it may have arrived.
fn refusal(error: &HttpError) -> &'static str {
    tracing::warn!("invitation: not sent: {}", scrub_ids(&error.to_string()));
    match error.as_client_api_error().map(|api| api.status_code.as_u16()) {
        Some(403) => "refused",
        Some(_) => "failed",
        None => "no-answer",
    }
}

/// A direct chat whose invitation carries a message. Creating a room has no field
/// for one, so the invitation follows as a member event, marked direct itself.
pub async fn direct_chat(client: &Client, user_id: &str, reason: &str) -> Result<Value, &'static str> {
    let user = UserId::parse(user_id.trim()).map_err(|_| "bad-user")?;
    let reason = strip_bidi(reason.trim());
    if reason.chars().count() > REASON_CHARS {
        return Err("too-long");
    }
    let existing = timeline::existing_direct_room(client, &user).await.map_err(|error| {
        tracing::warn!("invitation: {error}");
        "no-answer"
    })?;
    if let Some(room_id) = existing {
        return Ok(json!({ "roomId": room_id, "note": "existing" }));
    }

    let mut request = timeline::direct_chat_request();
    if let Err(error) = grant_equal(client, &user, &mut request).await {
        tracing::warn!("invitation: equal power not granted: {error}");
    }
    let room = client.create_room(request).await.map_err(|error| match &error {
        matrix_sdk::Error::Http(http) => refusal(http),
        _ => "failed",
    })?;
    let room_id = room.room_id().to_owned();

    let mut content = RoomMemberEventContent::new(MembershipState::Invite);
    content.is_direct = Some(true);
    content.reason = Some(reason);
    let request = send_state_event::v3::Request::new(room_id.clone(), &user, &content).map_err(|_| "failed")?;
    let config = RequestConfig::new().disable_retry().timeout(INVITE_TIMEOUT);
    let outcome = client.send(request).with_request_config(config).await;

    let note = match outcome.as_ref().map_err(refusal) {
        Ok(_) => "",
        // Left standing: the invitation may be on its way.
        Err("no-answer") => "unconfirmed",
        Err(code) => {
            // Nobody was invited, so the empty room goes again.
            if let Err(error) = roomlist::leave_room(client, room_id.as_str()).await {
                tracing::warn!("invitation: empty room left behind: {}", scrub_ids(&error));
            }
            if code == "refused" {
                return Err(code);
            }
            // This server takes no such event: the plain way, without the message.
            let room_id = timeline::direct_chat(client, user.as_str()).await.map_err(|error| {
                tracing::warn!("invitation: {}", scrub_ids(&error));
                "failed"
            })?;
            return Ok(json!({ "roomId": room_id, "note": "noMessage" }));
        }
    };
    room.mark_members_missing();
    if let Err(error) = client.account().mark_as_dm(&room_id, &[user]).await {
        tracing::warn!("invitation: not marked as direct: {}", scrub_ids(&error.to_string()));
    }
    Ok(json!({ "roomId": room_id.as_str(), "note": note }))
}

/// The preset gives power only to whom the creation itself invites. From room
/// version 12 on that is a creator, before it a power level.
async fn grant_equal(client: &Client, user: &UserId, request: &mut create_room::v3::Request) -> Result<(), String> {
    let config = RequestConfig::new().disable_retry().timeout(ASK_LIMIT);
    let capabilities = client
        .send(get_capabilities::v3::Request::new())
        .with_request_config(config)
        .await
        .map_err(|error| scrub_ids(&error.to_string()))?
        .capabilities;
    let own = client.user_id().ok_or("not signed in")?;
    let (creation, levels) = equal_power(capabilities.room_versions.default.as_str(), own, user);
    if let Some(creation) = creation {
        request.creation_content = Some(Raw::new(&creation).map_err(|error| error.to_string())?.cast_unchecked());
    }
    if let Some(levels) = levels {
        request.power_level_content_override =
            Some(Raw::new(&levels).map_err(|error| error.to_string())?.cast_unchecked());
    }
    Ok(())
}

/// Creation content or power levels; neither for a version that has no number.
fn equal_power(version: &str, own: &UserId, user: &UserId) -> (Option<Value>, Option<Value>) {
    match version.parse::<u32>() {
        Ok(number) if number >= 12 => (Some(json!({ "additional_creators": [user] })), None),
        Ok(_) => (None, Some(json!({ "users": { own.as_str(): 100, user.as_str(): 100 } }))),
        Err(_) => (None, None),
    }
}

async fn known_locally(client: &Client, user: &UserId) -> BTreeSet<OwnedRoomId> {
    let mut rooms = BTreeSet::new();
    for room in client.joined_rooms() {
        let member = room.get_member_no_sync(user).await;
        if matches!(member, Ok(Some(member)) if member.membership() == &MembershipState::Join) {
            rooms.insert(room.room_id().to_owned());
        }
    }
    rooms
}

fn pick(versions: &SupportedVersions) -> Option<Form> {
    let flagged = |name: &str| versions.features.iter().any(|feature| feature.as_str() == name);
    if versions.versions.iter().any(|version| *version >= MatrixVersion::V1_19) || flagged(STABLE_FEATURE) {
        return Some(Form::Stable);
    }
    flagged(UNSTABLE_FEATURE).then_some(Form::Unstable)
}

/// The server's list and whether it is all of it; `None` is "could not ask".
async fn ask(client: &Client, user: &UserId) -> Option<(Vec<OwnedRoomId>, bool)> {
    let note = |error: &dyn std::fmt::Display| {
        tracing::warn!("invitation: shared rooms not answered: {}", scrub_ids(&error.to_string()));
    };
    let versions = client.supported_versions().await.map_err(|error| note(&error)).ok()?;
    let form = pick(&versions)?;
    let config = RequestConfig::new().disable_retry().timeout(ASK_LIMIT);

    let mut rooms = Vec::new();
    let mut from: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let page = match form {
            Form::Stable => {
                let mut request = get_mutual_rooms::v1::Request::new(user.to_owned());
                request.from = from.take();
                client
                    .send(request)
                    .with_request_config(config)
                    .await
                    .map(|answer| (answer.joined, answer.next_batch))
            }
            Form::Unstable => {
                let mut request = get_mutual_rooms::msc2666::Request::new(user.to_owned());
                request.from = from.take();
                client
                    .send(request)
                    .with_request_config(config)
                    .await
                    .map(|answer| (answer.joined, answer.next_batch))
            }
        };
        match page {
            Ok((joined, next)) => {
                rooms.extend(joined);
                if next.is_none() {
                    return Some((rooms, true));
                }
                from = next;
            }
            Err(error) => {
                note(&error);
                break;
            }
        }
    }
    Some((rooms, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn versions(list: &[&str], features: &[&str]) -> SupportedVersions {
        let list: Vec<String> = list.iter().map(|item| (*item).to_owned()).collect();
        let features = features.iter().map(|name| ((*name).to_owned(), true)).collect();
        SupportedVersions::from_parts(&list, &features)
    }

    #[test]
    fn the_question_is_asked_only_where_advertised() {
        assert_eq!(pick(&versions(&["v1.11"], &[])), None);
        assert_eq!(pick(&versions(&["v1.11"], &[UNSTABLE_FEATURE])), Some(Form::Unstable));
        assert_eq!(pick(&versions(&["v1.11"], &[UNSTABLE_FEATURE, STABLE_FEATURE])), Some(Form::Stable));
        assert_eq!(pick(&versions(&["v1.19"], &[])), Some(Form::Stable));
    }

    #[test]
    fn both_sides_get_equal_power_in_the_versions_own_way() {
        let own = UserId::parse("@a:example.org").unwrap();
        let user = UserId::parse("@b:example.org").unwrap();
        let (creation, levels) = equal_power("12", &own, &user);
        assert_eq!(creation, Some(json!({ "additional_creators": ["@b:example.org"] })));
        assert!(levels.is_none());
        let (creation, levels) = equal_power("11", &own, &user);
        assert!(creation.is_none());
        assert_eq!(levels, Some(json!({ "users": { "@a:example.org": 100, "@b:example.org": 100 } })));
        assert_eq!(equal_power("org.example.x", &own, &user), (None, None));
    }

    #[test]
    fn the_usual_spellings_leave_out_the_typed_one() {
        let of = |typed: &str| -> Vec<String> {
            let user = UserId::parse(typed).unwrap();
            usual_spellings(&user).iter().map(|user| user.localpart().to_owned()).collect()
        };
        assert_eq!(
            of("@Some_oNe:example.org"),
            ["some_one", "Some_one", "some_oNe", "Some_One", "SOME_ONE"]
        );
        assert_eq!(of("@bob:example.org"), ["Bob", "BOB"]);
        assert!(of("@123:example.org").is_empty());
    }

    #[test]
    fn a_reason_is_bounded_and_keeps_its_direction() {
        assert_eq!(shown_reason("  hi \u{202E}there "), "hi there");
        let long = shown_reason(&"a".repeat(REASON_CHARS + 50));
        assert_eq!(long.chars().count(), REASON_CHARS + 1);
        assert!(long.ends_with('…'));
    }
}

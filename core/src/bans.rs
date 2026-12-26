//! A room's ban list and the ban itself: who is banned, by whom and why, and
//! the rules an address passes before a ban goes out. The runtime routes.

use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::api::client::membership::get_member_events;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::{OwnedUserId, RoomId, UserId};
use matrix_sdk::{Client, Room};
use serde_json::{json, Value};

use crate::protocol::{reply_error, reply_ok, Command};
use crate::runtime::Sink;
use crate::text::{scrub_ids, strip_bidi};

/// Exact texts: the bridge maps them to translated messages.
pub const NOT_AN_ADDRESS: &str = "not a Matrix address";
pub const NOT_YOURSELF: &str = "you cannot ban yourself";
pub const REASON_TOO_LONG: &str = "the reason is too long";

/// The reason travels in the room's state; past this it is a letter, not a reason.
const REASON_CHARS: usize = 500;
/// What a row shows of somebody else's reason.
const SHOWN_REASON_CHARS: usize = 300;
/// The spec's bound on any identifier.
const ID_MAX_BYTES: usize = 255;
const LIST_TIMEOUT: Duration = Duration::from_secs(30);

pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) {
    let id = command.id();
    let Some(client) = client else {
        sink.emit(reply_error(id, "not signed in"));
        return;
    };
    let outcome = match command {
        Command::BansList { room_id, .. } => list(&client, &room_id).await,
        Command::BansAdd { room_id, user_id, reason, .. } => {
            ban(&client, &room_id, &user_id, &reason).await
        }
        Command::BansLift { room_id, user_id, .. } => lift(&client, &room_id, &user_id).await,
        // The profile page's two commands, same rules, their old reply shape.
        Command::MemberBan { room_id, user_id, .. } => ban(&client, &room_id, &user_id, "")
            .await
            .map(|_| json!({ "roomId": room_id, "userId": user_id })),
        Command::MemberUnban { room_id, user_id, .. } => lift(&client, &room_id, &user_id).await,
        _ => Err("not a ban command".to_owned()),
    };
    match outcome {
        Ok(data) => sink.emit(reply_ok(id, data)),
        Err(message) => sink.emit(reply_error(id, message)),
    }
}

fn known_room(client: &Client, room_id: &str) -> Result<Room, String> {
    let parsed = RoomId::parse(room_id).map_err(|_| "not a room identifier".to_owned())?;
    client
        .get_room(&parsed)
        .ok_or_else(|| "room is not known yet".to_owned())
}

/// A typed address, or why it is none. Historical localparts pass, they
/// exist; a server without a dot is a typo far more often than a host.
pub(crate) fn parse_address(input: &str) -> Result<OwnedUserId, String> {
    let address = input.trim();
    if address.is_empty()
        || !address.starts_with('@')
        || address.len() > ID_MAX_BYTES
        || address.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(NOT_AN_ADDRESS.to_owned());
    }
    let user = UserId::parse(address).map_err(|_| NOT_AN_ADDRESS.to_owned())?;
    let host = user.server_name().host();
    let plausible_host = host.contains('.') || host.starts_with('[') || host == "localhost";
    // The SDK parses leniently; the spec's historical set is printable ASCII.
    let printable = user.localpart().bytes().all(|b| (0x21..=0x7E).contains(&b));
    if user.localpart().is_empty() || !printable || !plausible_host {
        return Err(NOT_AN_ADDRESS.to_owned());
    }
    Ok(user)
}

/// Someone the room's store knows is real whatever the host looks like; only
/// a typed stranger has to pass the plausibility rule.
async fn target(room: &Room, input: &str) -> Result<OwnedUserId, String> {
    if let Ok(user) = UserId::parse(input.trim()) {
        if matches!(room.get_member_no_sync(&user).await, Ok(Some(_))) {
            return Ok(user);
        }
    }
    parse_address(input)
}

/// A banned account cannot lift its own ban; the server would let it try.
pub(crate) fn refuse_self(target: &UserId, own: Option<&UserId>) -> Result<(), String> {
    match own {
        Some(own) if own == target => Err(NOT_YOURSELF.to_owned()),
        _ => Ok(()),
    }
}

/// Empty means none; over the bound is refused rather than cut.
pub(crate) fn checked_reason(reason: &str) -> Result<Option<String>, String> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Ok(None);
    }
    if reason.chars().count() > REASON_CHARS {
        return Err(REASON_TOO_LONG.to_owned());
    }
    Ok(Some(reason.to_owned()))
}

fn shown(text: &str, limit: usize) -> String {
    let mut cut: String = text.chars().take(limit).collect();
    if cut.chars().count() < text.chars().count() {
        cut.push('…');
    }
    strip_bidi(&cut)
}

/// The room's banned, by name, plus whether this account may ban at all. Asked of
/// the server every time: the store may never hear of a ban made after it was filled.
async fn list(client: &Client, room_id: &str) -> Result<Value, String> {
    let room = known_room(client, room_id)?;
    let mut request = get_member_events::v3::Request::new(room.room_id().to_owned());
    request.membership = Some(MembershipState::Ban);
    let config = RequestConfig::new().retry_limit(1).timeout(LIST_TIMEOUT);
    let events = client
        .send(request)
        .with_request_config(config)
        .await
        .map_err(|error| format!("bans unavailable: {}", scrub_ids(&error.to_string())))?
        .chunk;

    let own = client.user_id().map(|own| own.to_owned());
    let levels = room.power_levels_or_default().await;
    let can_ban = own.as_deref().is_some_and(|own| levels.user_can_ban(own));

    let mut rows: Vec<(String, Value)> = Vec::with_capacity(events.len());
    for event in &events {
        let Some(ban) = Ban::read(event.json().get()) else { continue };
        let name = match stored_name(&room, &ban.user).await {
            name if name.is_empty() => ban.name,
            name => name,
        };
        let by_name = stored_name(&room, &ban.by).await;
        let can_unban = own
            .as_deref()
            .is_some_and(|own| own != ban.user && levels.user_can_unban_user(own, &ban.user));
        let key = if name.is_empty() { ban.user.as_str() } else { name.as_str() }.to_lowercase();
        rows.push((
            key,
            json!({
                "userId": ban.user.as_str(),
                "displayName": name,
                "reason": ban.reason,
                "bannedBy": ban.by.as_str(),
                "bannedByName": by_name,
                "sinceMs": ban.since_ms,
                "canUnban": can_unban,
            }),
        ));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));

    Ok(json!({
        "roomId": room_id,
        "canBan": can_ban,
        "bans": rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>(),
    }))
}

async fn stored_name(room: &Room, user: &UserId) -> String {
    match room.get_member_no_sync(user).await {
        Ok(Some(member)) => strip_bidi(member.display_name().unwrap_or_default()),
        _ => String::new(),
    }
}

/// One ban as the server lists it.
#[derive(Debug, PartialEq)]
struct Ban {
    user: OwnedUserId,
    by: OwnedUserId,
    name: String,
    reason: String,
    since_ms: u64,
}

impl Ban {
    /// `None` for anything else, should the server ignore the filter.
    fn read(json: &str) -> Option<Self> {
        let event: Value = serde_json::from_str(json).ok()?;
        let content = &event["content"];
        if content["membership"] != "ban" {
            return None;
        }
        Some(Self {
            user: UserId::parse(event["state_key"].as_str()?).ok()?,
            by: UserId::parse(event["sender"].as_str()?).ok()?,
            name: strip_bidi(content["displayname"].as_str().unwrap_or_default()),
            reason: shown(content["reason"].as_str().unwrap_or_default(), SHOWN_REASON_CHARS),
            since_ms: event["origin_server_ts"].as_u64().unwrap_or(0),
        })
    }
}

/// Bans by address, member or not. Answers the row the list shows: no diff
/// brings it, and the store learns of it only on a later sync.
async fn ban(client: &Client, room_id: &str, user_id: &str, reason: &str) -> Result<Value, String> {
    let reason = checked_reason(reason)?;
    let room = known_room(client, room_id)?;
    let user = target(&room, user_id).await?;
    refuse_self(&user, client.user_id())?;

    room.ban_user(&user, reason.as_deref())
        .await
        .map_err(|error| format!("could not ban: {}", scrub_ids(&error.to_string())))?;
    room.mark_members_missing();

    // The store's last name for them, if they were ever here; the address otherwise.
    let name = match room.get_member_no_sync(&user).await {
        Ok(Some(member)) => strip_bidi(member.display_name().unwrap_or_default()),
        _ => String::new(),
    };
    let own = client.user_id().map(|own| own.to_owned());
    let levels = room.power_levels_or_default().await;
    let can_unban = own.as_deref().is_some_and(|own| levels.user_can_unban_user(own, &user));
    let now_ms: u64 = matrix_sdk::ruma::MilliSecondsSinceUnixEpoch::now().0.into();

    Ok(json!({
        "roomId": room_id,
        "userId": user.as_str(),
        "row": {
            "userId": user.as_str(),
            "displayName": name,
            "reason": reason.as_deref().map(|r| shown(r, SHOWN_REASON_CHARS)).unwrap_or_default(),
            "bannedBy": own.as_deref().map(|own| own.as_str()).unwrap_or_default(),
            "bannedByName": "",
            "sinceMs": now_ms,
            "canUnban": can_unban,
        },
    }))
}

/// Lifts a ban. The address is checked like a ban's.
async fn lift(client: &Client, room_id: &str, user_id: &str) -> Result<Value, String> {
    let room = known_room(client, room_id)?;
    let user = target(&room, user_id).await?;
    refuse_self(&user, client.user_id())?;
    room.unban_user(&user, None)
        .await
        .map_err(|error| format!("could not lift the ban: {}", scrub_ids(&error.to_string())))?;
    room.mark_members_missing();
    Ok(json!({ "roomId": room_id, "userId": user.as_str() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ban_is_read_and_anything_else_is_not() {
        let event = |membership: &str| {
            json!({
                "type": "m.room.member", "state_key": "@b:example.org", "sender": "@a:example.org",
                "origin_server_ts": 5, "content": { "membership": membership, "reason": "spam" },
            })
            .to_string()
        };
        let ban = Ban::read(&event("ban")).unwrap();
        assert_eq!((ban.user.as_str(), ban.by.as_str()), ("@b:example.org", "@a:example.org"));
        assert_eq!((ban.reason.as_str(), ban.since_ms, ban.name.as_str()), ("spam", 5, ""));
        assert_eq!(Ban::read(&event("join")), None);
        assert_eq!(Ban::read("{}"), None);
    }

    #[test]
    fn plain_address_parses() {
        let user = parse_address("@spam-bot:example.org").unwrap();
        assert_eq!(user.as_str(), "@spam-bot:example.org");
    }

    #[test]
    fn surrounding_space_is_trimmed() {
        let user = parse_address("  @a:example.org\n").unwrap();
        assert_eq!(user.as_str(), "@a:example.org");
    }

    #[test]
    fn port_and_ip_literal_pass() {
        assert!(parse_address("@a:example.org:8448").is_ok());
        assert!(parse_address("@a:[::1]").is_ok());
        assert!(parse_address("@a:localhost").is_ok());
    }

    #[test]
    fn historical_localpart_passes() {
        assert!(parse_address("@Old_Name:example.org").is_ok());
    }

    #[test]
    fn malformed_addresses_are_refused() {
        for input in [
            "",
            "   ",
            "name:example.org",
            "@:example.org",
            "@name",
            "@name:",
            "@na me:example.org",
            "@name:exa mple.org",
            "@name:server",
            "#room:example.org",
            "!room:example.org",
            "@name:example.org\u{0}",
            "@näme:example.org",
        ] {
            assert_eq!(parse_address(input), Err(NOT_AN_ADDRESS.to_owned()), "{input:?}");
        }
    }

    #[test]
    fn overlong_address_is_refused() {
        let long = format!("@{}:example.org", "a".repeat(250));
        assert_eq!(parse_address(&long), Err(NOT_AN_ADDRESS.to_owned()));
    }

    #[test]
    fn self_ban_is_refused() {
        let own = UserId::parse("@me:example.org").unwrap();
        let other = UserId::parse("@bot:example.org").unwrap();
        assert_eq!(refuse_self(&own, Some(&own)), Err(NOT_YOURSELF.to_owned()));
        assert_eq!(refuse_self(&other, Some(&own)), Ok(()));
        assert_eq!(refuse_self(&other, None), Ok(()));
    }

    #[test]
    fn reason_is_optional_and_bounded() {
        assert_eq!(checked_reason(""), Ok(None));
        assert_eq!(checked_reason("  \n "), Ok(None));
        assert_eq!(checked_reason(" spam "), Ok(Some("spam".to_owned())));
        assert!(checked_reason(&"x".repeat(REASON_CHARS)).is_ok());
        assert_eq!(
            checked_reason(&"x".repeat(REASON_CHARS + 1)),
            Err(REASON_TOO_LONG.to_owned())
        );
    }
}

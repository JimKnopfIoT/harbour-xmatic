//! Room administration beyond name, topic and picture: who may join, who reads
//! the history, addresses, server access, upgrades, requests to join, and
//! removing a person's recent messages. Every change is checked against the
//! room's power levels first; the server checks again.

use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::config::RequestConfig;
use matrix_sdk::room::MessagesOptions;
use matrix_sdk::ruma::api::client::discovery::get_capabilities;
use matrix_sdk::ruma::api::client::filter::RoomEventFilter;
use matrix_sdk::ruma::api::client::room::upgrade_room;
use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;
use matrix_sdk::ruma::events::room::join_rules::{AllowRule, JoinRule, Restricted};
use matrix_sdk::ruma::events::room::server_acl::RoomServerAclEventContent;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{
    OwnedRoomAliasId, OwnedRoomOrAliasId, OwnedServerName, OwnedUserId, RoomAliasId, RoomId,
    RoomVersionId, UserId,
};
use matrix_sdk::{Client, Room, RoomMemberships, RoomState};
use serde_json::{json, Value};

use crate::protocol::{reply_error, reply_ok, Command};
use crate::runtime::Sink;
use crate::text::strip_bidi;

const STATE_TIMEOUT: Duration = Duration::from_secs(20);
/// Most events one "remove recent messages" touches.
pub const REDACT_LIMIT: usize = 100;
/// Between two redactions: a server that rate-limits sees a person, not a script.
const REDACT_PACE: Duration = Duration::from_millis(300);

pub mod code {
    pub const NOT_SIGNED_IN: &str = "not-signed-in";
    pub const NOT_JOINED: &str = "not-joined";
    pub const BAD_ROOM: &str = "bad-room";
    pub const NOT_ALLOWED: &str = "not-allowed";
    pub const BAD_VALUE: &str = "bad-value";
    pub const UNSUPPORTED: &str = "unsupported";
    pub const LOCKS_OUT: &str = "locks-out";
    pub const UNKNOWN_STATE: &str = "unknown-state";
    pub const TAKEN: &str = "taken";
    pub const FAILED: &str = "failed";
}

pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) {
    let id = command.id();
    let Some(client) = client else {
        sink.emit(reply_error(id, code::NOT_SIGNED_IN));
        return;
    };
    let outcome = match command {
        Command::RoomAdminLoad { room_id, .. } => load(&client, &room_id).await,
        Command::RoomAdminSetJoinRule { room_id, rule, spaces, .. } => {
            set_join_rule(&client, &room_id, &rule, &spaces).await
        }
        Command::RoomAdminSetHistory { room_id, visibility, .. } => {
            set_history(&client, &room_id, &visibility).await
        }
        Command::RoomAdminAddAlias { room_id, local_part, .. } => {
            add_alias(&client, &room_id, &local_part).await
        }
        Command::RoomAdminRemoveAlias { room_id, alias, .. } => remove_alias(&client, &room_id, &alias).await,
        Command::RoomAdminSetCanonical { room_id, alias, .. } => {
            set_canonical(&client, &room_id, &alias).await
        }
        Command::RoomAdminSetServerAcl { room_id, allow, deny, allow_ip_literals, .. } => {
            set_server_acl(&client, &room_id, allow, deny, allow_ip_literals).await
        }
        Command::RoomAdminUpgrade { room_id, version, .. } => upgrade(&client, &room_id, &version).await,
        Command::RoomAdminKnocks { room_id, .. } => knocks(&client, &room_id).await,
        Command::RoomAdminAnswerKnock { room_id, user_id, accept, reason, .. } => {
            answer_knock(&client, &room_id, &user_id, accept, reason).await
        }
        Command::RoomAdminKnock { target, reason, via, .. } => knock(&client, &target, reason, via).await,
        Command::RoomAdminRedactRecent { room_id, user_id, reason, .. } => {
            redact_recent(&client, &room_id, &user_id, reason).await
        }
        _ => Err(code::FAILED),
    };
    match outcome {
        Ok(data) => sink.emit(reply_ok(id, data)),
        Err(error) => sink.emit(reply_error(id, error)),
    }
}

fn joined(client: &Client, room_id: &str) -> Result<Room, &'static str> {
    let parsed = RoomId::parse(room_id).map_err(|_| code::BAD_ROOM)?;
    let room = client.get_room(&parsed).ok_or(code::BAD_ROOM)?;
    if room.state() != RoomState::Joined {
        return Err(code::NOT_JOINED);
    }
    Ok(room)
}

async fn may_send(client: &Client, room: &Room, kind: StateEventType) -> bool {
    let Some(own) = client.user_id() else { return false };
    room.power_levels_or_default().await.user_can_send_state(own, kind)
}

async fn require(client: &Client, room: &Room, kind: StateEventType) -> Result<(), &'static str> {
    if may_send(client, room, kind).await {
        Ok(())
    } else {
        Err(code::NOT_ALLOWED)
    }
}

/// One state event's content from the server: `Ok(None)` where the room has
/// none, `Err` where the server could not be asked - which is not "none".
async fn server_state(client: &Client, room: &Room, kind: StateEventType) -> Result<Option<Value>, ()> {
    let request = get_state_event_for_key::v3::Request::new(room.room_id().to_owned(), kind, String::new());
    let config = RequestConfig::new().disable_retry().timeout(STATE_TIMEOUT);
    match client.send(request).with_request_config(config).await {
        Ok(response) => serde_json::from_str(response.event_or_content.get()).map(Some).map_err(|_| ()),
        Err(error) => {
            let missing = error
                .as_client_api_error()
                .is_some_and(|api| api.status_code.as_u16() == 404);
            if missing {
                Ok(None)
            } else {
                Err(())
            }
        }
    }
}

fn unknown_or(state: &Result<Option<Value>, ()>) -> Value {
    match state {
        Ok(Some(content)) => content.clone(),
        Ok(None) => json!({}),
        Err(()) => json!({ "unknown": true }),
    }
}

async fn load(client: &Client, room_id: &str) -> Result<Value, &'static str> {
    let room = joined(client, room_id)?;
    let own = client.user_id().ok_or(code::NOT_SIGNED_IN)?.to_owned();
    let levels = room.power_levels_or_default().await;
    let can = |kind: StateEventType| levels.user_can_send_state(&own, kind);

    // Not all of these are in the sliding sync's required state, so the server is asked.
    let (join, history, aliases, acl) = tokio::join!(
        server_state(client, &room, StateEventType::RoomJoinRules),
        server_state(client, &room, StateEventType::RoomHistoryVisibility),
        server_state(client, &room, StateEventType::RoomCanonicalAlias),
        server_state(client, &room, StateEventType::RoomServerAcl),
    );
    let rules = room.clone_info().room_version_rules_or_default().authorization;
    let version = room.clone_info().room_version().map(|v| v.to_string()).unwrap_or_default();

    Ok(json!({
        "roomId": room_id,
        "version": version,
        "server": own.server_name().as_str(),
        "joinRules": unknown_or(&join),
        "history": unknown_or(&history),
        "aliases": unknown_or(&aliases),
        "serverAcl": unknown_or(&acl),
        "supports": {
            "knock": rules.knocking,
            "restricted": rules.restricted_join_rule,
            "knockRestricted": rules.knock_restricted_join_rule,
        },
        "can": {
            "joinRules": can(StateEventType::RoomJoinRules) && join.is_ok(),
            "history": can(StateEventType::RoomHistoryVisibility) && history.is_ok(),
            "aliases": can(StateEventType::RoomCanonicalAlias) && aliases.is_ok(),
            "serverAcl": can(StateEventType::RoomServerAcl) && acl.is_ok(),
            "upgrade": can(StateEventType::RoomTombstone),
            "invite": levels.user_can_invite(&own),
            "kick": levels.user_can_kick(&own),
            "redactOthers": levels.user_can_redact_event_of_other(&own),
        },
    }))
}

/// The rules this client offers, named as on the wire.
pub fn parse_join_rule(rule: &str, spaces: &[String]) -> Result<JoinRule, &'static str> {
    let allow = || -> Result<Vec<AllowRule>, &'static str> {
        if spaces.is_empty() || spaces.len() > 50 {
            return Err(code::BAD_VALUE);
        }
        spaces
            .iter()
            .map(|space| RoomId::parse(space).map(AllowRule::room_membership).map_err(|_| code::BAD_VALUE))
            .collect()
    };
    match rule {
        "invite" => Ok(JoinRule::Invite),
        "knock" => Ok(JoinRule::Knock),
        "public" => Ok(JoinRule::Public),
        "restricted" => Ok(JoinRule::Restricted(Restricted::new(allow()?))),
        "knock_restricted" => Ok(JoinRule::KnockRestricted(Restricted::new(allow()?))),
        _ => Err(code::BAD_VALUE),
    }
}

async fn set_join_rule(client: &Client, room_id: &str, rule: &str, spaces: &[String]) -> Result<Value, &'static str> {
    let room = joined(client, room_id)?;
    require(client, &room, StateEventType::RoomJoinRules).await?;
    let parsed = parse_join_rule(rule, spaces)?;
    let rules = room.clone_info().room_version_rules_or_default().authorization;
    let supported = match &parsed {
        JoinRule::Knock => rules.knocking,
        JoinRule::Restricted(_) => rules.restricted_join_rule,
        JoinRule::KnockRestricted(_) => rules.knock_restricted_join_rule,
        _ => true,
    };
    if !supported {
        return Err(code::UNSUPPORTED);
    }
    room.privacy_settings().update_join_rule(parsed).await.map_err(|_| code::FAILED)?;
    Ok(json!({ "joinRule": rule }))
}

pub fn parse_history(visibility: &str) -> Result<HistoryVisibility, &'static str> {
    match visibility {
        "shared" => Ok(HistoryVisibility::Shared),
        "invited" => Ok(HistoryVisibility::Invited),
        "joined" => Ok(HistoryVisibility::Joined),
        "world_readable" => Ok(HistoryVisibility::WorldReadable),
        _ => Err(code::BAD_VALUE),
    }
}

async fn set_history(client: &Client, room_id: &str, visibility: &str) -> Result<Value, &'static str> {
    let room = joined(client, room_id)?;
    require(client, &room, StateEventType::RoomHistoryVisibility).await?;
    let parsed = parse_history(visibility)?;
    room.privacy_settings()
        .update_room_history_visibility(parsed)
        .await
        .map_err(|_| code::FAILED)?;
    Ok(json!({ "history": visibility }))
}

/// A local part as a person types it; the server part is always the own one.
pub fn alias_on(local_part: &str, server: &str) -> Result<OwnedRoomAliasId, &'static str> {
    let local = local_part.trim().trim_start_matches('#');
    let fits = !local.is_empty()
        && local.len() <= 200
        && local.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.=".contains(&b));
    if !fits {
        return Err(code::BAD_VALUE);
    }
    RoomAliasId::parse(format!("#{local}:{server}")).map_err(|_| code::BAD_VALUE)
}

/// The canonical alias event as the server holds it; never guessed from the store.
async fn current_aliases(client: &Client, room: &Room) -> Result<(Option<OwnedRoomAliasId>, Vec<OwnedRoomAliasId>), &'static str> {
    let content = server_state(client, room, StateEventType::RoomCanonicalAlias)
        .await
        .map_err(|_| code::UNKNOWN_STATE)?
        .unwrap_or_else(|| json!({}));
    let canonical = content
        .get("alias")
        .and_then(Value::as_str)
        .and_then(|a| RoomAliasId::parse(a).ok());
    let alt = content
        .get("alt_aliases")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .filter_map(|a| RoomAliasId::parse(a).ok())
                .collect()
        })
        .unwrap_or_default();
    Ok((canonical, alt))
}

async fn add_alias(client: &Client, room_id: &str, local_part: &str) -> Result<Value, &'static str> {
    let room = joined(client, room_id)?;
    require(client, &room, StateEventType::RoomCanonicalAlias).await?;
    let server = client.user_id().ok_or(code::NOT_SIGNED_IN)?.server_name().to_owned();
    let alias = alias_on(local_part, server.as_str())?;
    if !client.is_room_alias_available(&alias).await.map_err(|_| code::FAILED)? {
        return Err(code::TAKEN);
    }
    client.create_room_alias(&alias, room.room_id()).await.map_err(|_| code::FAILED)?;
    // Listed in the room as well, so other clients show it; the first becomes the main one.
    let (canonical, mut alt) = current_aliases(client, &room).await?;
    let canonical = canonical.or_else(|| Some(alias.clone()));
    if canonical.as_ref() != Some(&alias) && !alt.contains(&alias) {
        alt.push(alias.clone());
    }
    room.privacy_settings()
        .update_canonical_alias(canonical, alt)
        .await
        .map_err(|_| code::FAILED)?;
    Ok(json!({ "alias": alias.as_str() }))
}

async fn remove_alias(client: &Client, room_id: &str, alias: &str) -> Result<Value, &'static str> {
    let room = joined(client, room_id)?;
    require(client, &room, StateEventType::RoomCanonicalAlias).await?;
    let alias = RoomAliasId::parse(alias).map_err(|_| code::BAD_VALUE)?;
    let (mut canonical, mut alt) = current_aliases(client, &room).await?;
    alt.retain(|a| a != &alias);
    if canonical.as_ref() == Some(&alias) {
        canonical = None;
    }
    room.privacy_settings()
        .update_canonical_alias(canonical, alt)
        .await
        .map_err(|_| code::FAILED)?;
    // The directory entry only where it is on the own server: others are not ours to delete.
    let own_server = client.user_id().map(|u| u.server_name().to_owned());
    if own_server.as_deref() == Some(alias.server_name()) {
        let _ = client.remove_room_alias(&alias).await;
    }
    Ok(json!({ "removed": alias.as_str() }))
}

async fn set_canonical(client: &Client, room_id: &str, alias: &str) -> Result<Value, &'static str> {
    let room = joined(client, room_id)?;
    require(client, &room, StateEventType::RoomCanonicalAlias).await?;
    let alias = RoomAliasId::parse(alias).map_err(|_| code::BAD_VALUE)?;
    let (canonical, mut alt) = current_aliases(client, &room).await?;
    // Only an address the room already lists: a new one goes through add.
    if canonical.as_ref() != Some(&alias) && !alt.contains(&alias) {
        return Err(code::BAD_VALUE);
    }
    alt.retain(|a| a != &alias);
    if let Some(previous) = canonical {
        if previous != alias {
            alt.insert(0, previous);
        }
    }
    room.privacy_settings()
        .update_canonical_alias(Some(alias.clone()), alt)
        .await
        .map_err(|_| code::FAILED)?;
    Ok(json!({ "canonical": alias.as_str() }))
}

/// Server ACL globs: `*` any run, `?` one character, as the spec defines them.
pub fn glob_matches(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Whether `server` still takes part under these lists. An ACL that shuts out
/// the own server leaves nobody here able to undo it, so it is never sent.
pub fn acl_admits(server: &str, allow: &[String], deny: &[String]) -> bool {
    !deny.iter().any(|d| glob_matches(d, server)) && allow.iter().any(|a| glob_matches(a, server))
}

fn clean_entries(entries: Vec<String>) -> Result<Vec<String>, &'static str> {
    if entries.len() > 500 {
        return Err(code::BAD_VALUE);
    }
    let mut out: Vec<String> = Vec::new();
    for entry in entries {
        let entry = entry.trim().to_lowercase();
        if entry.is_empty() {
            continue;
        }
        let fits = entry.len() <= 255
            && entry.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.*?:[]".contains(&b));
        if !fits {
            return Err(code::BAD_VALUE);
        }
        if !out.contains(&entry) {
            out.push(entry);
        }
    }
    Ok(out)
}

async fn set_server_acl(
    client: &Client,
    room_id: &str,
    allow: Vec<String>,
    deny: Vec<String>,
    allow_ip_literals: bool,
) -> Result<Value, &'static str> {
    let room = joined(client, room_id)?;
    require(client, &room, StateEventType::RoomServerAcl).await?;
    let allow = clean_entries(allow)?;
    let deny = clean_entries(deny)?;
    let own = client.user_id().ok_or(code::NOT_SIGNED_IN)?.server_name().to_owned();
    if !acl_admits(own.as_str(), &allow, &deny) {
        return Err(code::LOCKS_OUT);
    }
    let content = RoomServerAclEventContent::new(allow_ip_literals, allow, deny);
    room.send_state_event(content).await.map_err(|_| code::FAILED)?;
    Ok(json!({ "done": true }))
}

async fn upgrade(client: &Client, room_id: &str, version: &str) -> Result<Value, &'static str> {
    let room = joined(client, room_id)?;
    require(client, &room, StateEventType::RoomTombstone).await?;
    let wanted = RoomVersionId::try_from(version).map_err(|_| code::BAD_VALUE)?;
    if room.clone_info().room_version() == Some(&wanted) {
        return Err(code::BAD_VALUE);
    }
    // Only a version the server calls stable: an upgrade cannot be undone.
    let config = RequestConfig::new().disable_retry().timeout(STATE_TIMEOUT);
    let capabilities = client
        .send(get_capabilities::v3::Request::new())
        .with_request_config(config)
        .await
        .map_err(|_| code::UNKNOWN_STATE)?
        .capabilities;
    let stable = capabilities
        .room_versions
        .available
        .get(&wanted)
        .is_some_and(|stability| stability.as_str() == "stable");
    if !stable {
        return Err(code::UNSUPPORTED);
    }
    let response = client
        .send(upgrade_room::v3::Request::new(room.room_id().to_owned(), wanted))
        .await
        .map_err(|_| code::FAILED)?;
    tracing::info!("room admin: one room upgraded");
    Ok(json!({ "replacement": response.replacement_room.as_str() }))
}

async fn knocks(client: &Client, room_id: &str) -> Result<Value, &'static str> {
    let room = joined(client, room_id)?;
    let members = room.members(RoomMemberships::KNOCK).await.map_err(|_| code::FAILED)?;
    let rows: Vec<Value> = members
        .iter()
        .map(|member| {
            let reason = member.event().reason().map(strip_bidi).unwrap_or_default();
            json!({
                "userId": member.user_id().as_str(),
                "name": member.display_name().map(strip_bidi).unwrap_or_default(),
                "avatar": member.avatar_url().map(|u| u.to_string()),
                "reason": reason.chars().take(500).collect::<String>(),
            })
        })
        .collect();
    Ok(json!({ "roomId": room_id, "knocks": rows }))
}

async fn answer_knock(
    client: &Client,
    room_id: &str,
    user_id: &str,
    accept: bool,
    reason: Option<String>,
) -> Result<Value, &'static str> {
    let room = joined(client, room_id)?;
    let user: OwnedUserId = UserId::parse(user_id).map_err(|_| code::BAD_VALUE)?;
    // Only an open request: an accept must not invite somebody who withdrew it.
    let knocking = room
        .members(RoomMemberships::KNOCK)
        .await
        .map_err(|_| code::FAILED)?
        .iter()
        .any(|member| member.user_id() == user);
    if !knocking {
        return Err(code::BAD_VALUE);
    }
    let own = client.user_id().ok_or(code::NOT_SIGNED_IN)?.to_owned();
    let levels = room.power_levels_or_default().await;
    if accept {
        if !levels.user_can_invite(&own) {
            return Err(code::NOT_ALLOWED);
        }
        // Bounded, and without the keys to earlier messages where those fail.
        crate::invitation::plain(client, room_id, user_id).await.map_err(|_| code::FAILED)?;
    } else {
        if !levels.user_can_kick(&own) {
            return Err(code::NOT_ALLOWED);
        }
        let reason = reason.map(|r| r.trim().chars().take(500).collect::<String>()).filter(|r| !r.is_empty());
        room.kick_user(&user, reason.as_deref()).await.map_err(|_| code::FAILED)?;
    }
    Ok(json!({ "roomId": room_id, "userId": user_id, "accepted": accept }))
}

async fn knock(client: &Client, target: &str, reason: Option<String>, via: Vec<String>) -> Result<Value, &'static str> {
    let target = OwnedRoomOrAliasId::try_from(target.trim()).map_err(|_| code::BAD_VALUE)?;
    let via: Vec<OwnedServerName> = via
        .iter()
        .take(10)
        .filter_map(|server| OwnedServerName::try_from(server.as_str()).ok())
        .collect();
    let reason = reason.map(|r| r.trim().chars().take(500).collect::<String>()).filter(|r| !r.is_empty());
    let room = client.knock(target, reason, via).await.map_err(|_| code::FAILED)?;
    Ok(json!({ "roomId": room.room_id().as_str() }))
}

/// Walks back through the room for one sender's messages and removes them, at
/// most `REDACT_LIMIT`. State events stay: a redacted membership is not removed.
async fn redact_recent(
    client: &Client,
    room_id: &str,
    user_id: &str,
    reason: Option<String>,
) -> Result<Value, &'static str> {
    let room = joined(client, room_id)?;
    let own = client.user_id().ok_or(code::NOT_SIGNED_IN)?.to_owned();
    let user = UserId::parse(user_id).map_err(|_| code::BAD_VALUE)?;
    if user == own {
        return Err(code::BAD_VALUE);
    }
    if !room.power_levels_or_default().await.user_can_redact_event_of_other(&own) {
        return Err(code::NOT_ALLOWED);
    }
    let reason = reason.map(|r| r.trim().chars().take(500).collect::<String>()).filter(|r| !r.is_empty());

    let mut filter = RoomEventFilter::default();
    filter.senders = Some(vec![user.clone()]);
    let mut from: Option<String> = None;
    let mut found = Vec::new();
    for _ in 0..10 {
        let mut options = MessagesOptions::backward();
        options.from = from.clone();
        options.limit = 50u32.into();
        options.filter = filter.clone();
        let page = room.messages(options).await.map_err(|_| code::FAILED)?;
        for event in &page.chunk {
            let raw: Value = match serde_json::from_str(event.raw().json().get()) {
                Ok(value) => value,
                Err(_) => continue,
            };
            let redactable = raw.get("state_key").is_none()
                && raw.get("type").and_then(Value::as_str) != Some("m.room.redaction")
                && raw.get("sender").and_then(Value::as_str) == Some(user.as_str())
                && raw.pointer("/unsigned/redacted_because").is_none();
            if let (true, Some(id)) = (redactable, event.event_id()) {
                found.push(id.to_owned());
                if found.len() >= REDACT_LIMIT {
                    break;
                }
            }
        }
        if found.len() >= REDACT_LIMIT || page.end.is_none() {
            break;
        }
        from = page.end;
    }

    let mut redacted = 0usize;
    let mut failed = 0usize;
    for event_id in &found {
        match room.redact(event_id, reason.as_deref(), None).await {
            Ok(_) => redacted += 1,
            Err(_) => failed += 1,
        }
        tokio::time::sleep(REDACT_PACE).await;
    }
    tracing::info!("room admin: {redacted} messages removed, {failed} refused");
    Ok(json!({ "redacted": redacted, "failed": failed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_rules_parse_and_need_spaces_where_restricted() {
        assert!(matches!(parse_join_rule("invite", &[]), Ok(JoinRule::Invite)));
        assert!(matches!(parse_join_rule("knock", &[]), Ok(JoinRule::Knock)));
        assert!(parse_join_rule("restricted", &[]).is_err());
        assert!(parse_join_rule("restricted", &["!space:example.org".to_owned()]).is_ok());
        assert!(parse_join_rule("restricted", &["not a room".to_owned()]).is_err());
        assert!(parse_join_rule("private", &[]).is_err());
    }

    #[test]
    fn history_values_are_the_spec_names() {
        assert!(parse_history("shared").is_ok());
        assert!(parse_history("world_readable").is_ok());
        assert!(parse_history("everyone").is_err());
    }

    #[test]
    fn aliases_live_on_the_own_server() {
        assert_eq!(alias_on("#room", "example.org").unwrap().as_str(), "#room:example.org");
        assert_eq!(alias_on(" room ", "example.org").unwrap().as_str(), "#room:example.org");
        assert!(alias_on("", "example.org").is_err());
        assert!(alias_on("a:b", "example.org").is_err());
        assert!(alias_on("a b", "example.org").is_err());
    }

    #[test]
    fn globs_follow_the_spec() {
        assert!(glob_matches("*", "example.org"));
        assert!(glob_matches("*.example.org", "chat.example.org"));
        assert!(!glob_matches("*.example.org", "example.org"));
        assert!(glob_matches("example.???", "example.org"));
        assert!(glob_matches("EXAMPLE.org", "example.org"));
        assert!(!glob_matches("evil.org", "example.org"));
    }

    #[test]
    fn an_acl_never_shuts_out_the_own_server() {
        let star = vec!["*".to_owned()];
        assert!(acl_admits("example.org", &star, &[]));
        assert!(!acl_admits("example.org", &star, &["example.org".to_owned()]));
        assert!(!acl_admits("example.org", &star, &["*.org".to_owned()]));
        assert!(!acl_admits("example.org", &["other.org".to_owned()], &[]));
        assert!(!acl_admits("example.org", &[], &[]));
        assert!(acl_admits("example.org", &["example.org".to_owned()], &["evil.org".to_owned()]));
    }

    #[test]
    fn acl_entries_are_cleaned_and_bounded() {
        let cleaned = clean_entries(vec![" Evil.org ".into(), "evil.org".into(), "".into()]).unwrap();
        assert_eq!(cleaned, vec!["evil.org".to_owned()]);
        assert!(clean_entries(vec!["bad entry".into()]).is_err());
        assert!(clean_entries(vec!["x".into(); 501]).is_err());
    }
}

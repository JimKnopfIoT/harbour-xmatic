//! Joining: by address, on an invitation, into the room that replaced one.
//! Every way ends in time and with a code the bridge can word.

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::api::client::alias::get_alias;
use matrix_sdk::ruma::events::room::tombstone::RoomTombstoneEventContent;
use matrix_sdk::ruma::{
    OwnedRoomId, OwnedRoomOrAliasId, OwnedServerName, OwnedUserId, RoomAliasId, RoomId,
};
use matrix_sdk::{Client, HttpError, RoomState};
use serde_json::{json, Value};

use crate::protocol::{reply_error, reply_ok, Command};
use crate::runtime::Sink;
use crate::text::scrub_ids;

/// Exact codes: the bridge maps them to translated messages.
pub mod code {
    pub const NOT_SIGNED_IN: &str = "not-signed-in";
    pub const BAD_ADDRESS: &str = "bad-address";
    pub const NOT_FOUND: &str = "not-found";
    pub const REFUSED: &str = "refused";
    pub const UNREACHABLE: &str = "unreachable";
    pub const OFFLINE: &str = "offline";
    pub const NO_ANSWER: &str = "no-answer";
    pub const FAILED: &str = "failed";
}

const RESOLVE_TIMEOUT: Duration = Duration::from_secs(30);
/// Above the SDK's thirty seconds per attempt, so a silent server is told from
/// one whose errors the SDK keeps retrying - up to a quarter of an hour.
const JOIN_LIMIT: Duration = Duration::from_secs(40);

/// A code for the user, a detail for the error log.
#[derive(Debug)]
struct Failure {
    code: &'static str,
    detail: String,
}

impl Failure {
    fn new(code: &'static str, detail: &str) -> Self {
        Self { code, detail: scrub_ids(detail) }
    }

    /// The code is the first word: the scrubber leaves no line break standing.
    fn wire(&self) -> String {
        format!("{} {}", self.code, self.detail)
    }
}

pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) {
    let id = command.id();
    let Some(client) = client else {
        sink.emit(reply_error(id, code::NOT_SIGNED_IN));
        return;
    };
    let outcome = match command {
        Command::RoomJoin { room_id, .. } => accept(&client, &room_id).await,
        Command::RoomJoinByAlias { alias, .. } => by_address(&client, &alias).await,
        Command::RoomOpen { address, .. } => open(&client, &address).await,
        Command::RoomFollowSuccessor { room_id, .. } => follow_successor(&client, &room_id).await,
        _ => Err(Failure::new(code::FAILED, "not a join command")),
    };
    match outcome {
        Ok(room_id) => sink.emit(reply_ok(id, reply(&room_id))),
        Err(failure) => sink.emit(reply_error(id, failure.wire())),
    }
}

fn reply(room_id: &RoomId) -> Value {
    json!({ "joined": true, "roomId": room_id.as_str() })
}

/// Accepts an invitation, or joins a room that is already known.
async fn accept(client: &Client, room_id: &str) -> Result<OwnedRoomId, Failure> {
    let parsed = RoomId::parse(room_id)
        .map_err(|_| Failure::new(code::BAD_ADDRESS, "not a room identifier"))?;
    if client.get_room(&parsed).is_none() {
        return Err(Failure::new(code::NOT_FOUND, "room is not known yet"));
    }
    join(client, parsed, Vec::new()).await
}

/// By address or id. The server named in it travels as a routing hint, which
/// lets a join succeed for a room this homeserver never saw.
async fn by_address(client: &Client, address: &str) -> Result<OwnedRoomId, Failure> {
    let address = address.trim();
    if address.starts_with('!') {
        let room_id = RoomId::parse(address)
            .map_err(|_| Failure::new(code::BAD_ADDRESS, "not a room identifier"))?;
        let via = room_id.server_name().map(|server| server.to_owned()).into_iter().collect();
        return join(client, room_id, via).await;
    }
    let alias = RoomAliasId::parse(address)
        .map_err(|_| Failure::new(code::BAD_ADDRESS, "not a room address"))?;
    let config = RequestConfig::new().disable_retry().timeout(RESOLVE_TIMEOUT);
    let found = client
        .send(get_alias::v3::Request::new(alias.clone()))
        .with_request_config(config)
        .await
        .map_err(|error| Failure::new(classify(&error), &format!("address: {error}")))?;
    let mut via = vec![alias.server_name().to_owned()];
    // A few are enough, and they end up in the request's address.
    via.extend(found.servers.into_iter().filter(|server| server != alias.server_name()).take(4));
    join(client, found.room_id, via).await
}

/// A joined room by one of its addresses needs no request; anything else joins.
async fn open(client: &Client, address: &str) -> Result<OwnedRoomId, Failure> {
    let address = address.trim();
    let held = client.joined_rooms().into_iter().find(|room| {
        room.canonical_alias().is_some_and(|alias| alias.as_str() == address)
            || room.alt_aliases().iter().any(|alias| alias.as_str() == address)
    });
    match held {
        Some(room) => Ok(room.room_id().to_owned()),
        None => by_address(client, address).await,
    }
}

/// Joins the room that replaced `room_id`. Routing hints come from the
/// tombstone's sender: from room version 12 a room id carries no server part.
async fn follow_successor(client: &Client, room_id: &str) -> Result<OwnedRoomId, Failure> {
    let parsed = RoomId::parse(room_id)
        .map_err(|_| Failure::new(code::BAD_ADDRESS, "not a room identifier"))?;
    let room = client
        .get_room(&parsed)
        .ok_or_else(|| Failure::new(code::NOT_FOUND, "room is not known"))?;
    let replacement = room
        .successor_room()
        .ok_or_else(|| Failure::new(code::NOT_FOUND, "this room has no successor"))?
        .room_id;

    let sender = room
        .get_state_event_static::<RoomTombstoneEventContent>()
        .await
        .ok()
        .flatten()
        .and_then(|raw| match raw {
            matrix_sdk::deserialized_responses::RawSyncOrStrippedState::Sync(raw) => {
                raw.get_field::<OwnedUserId>("sender").ok().flatten()
            }
            matrix_sdk::deserialized_responses::RawSyncOrStrippedState::Stripped(raw) => {
                raw.get_field::<OwnedUserId>("sender").ok().flatten()
            }
        });
    let mut via: Vec<OwnedServerName> = Vec::new();
    for server in [
        replacement.server_name().map(|name| name.to_owned()),
        sender.map(|user| user.server_name().to_owned()),
        parsed.server_name().map(|name| name.to_owned()),
    ]
    .into_iter()
    .flatten()
    {
        if !via.contains(&server) {
            via.push(server);
        }
    }
    join(client, replacement, via).await
}

fn is_joined(client: &Client, room_id: &RoomId) -> bool {
    client.get_room(room_id).is_some_and(|room| room.state() == RoomState::Joined)
}

/// The SDK's own join: it also marks an accepted direct chat as one. Bounded
/// from outside, because it takes no request config.
async fn join(
    client: &Client,
    room_id: OwnedRoomId,
    via: Vec<OwnedServerName>,
) -> Result<OwnedRoomId, Failure> {
    // Followed before, or on another device: nothing to join.
    if is_joined(client, &room_id) {
        return Ok(room_id);
    }
    let target = OwnedRoomOrAliasId::from(room_id.clone());
    let mut request = pin!(client.join_room_by_id_or_alias(&target, &via));
    let answer = match tokio::time::timeout(JOIN_LIMIT, &mut request).await {
        Ok(answer) => Some(answer),
        // Through already, only the work behind it is slow.
        Err(_) if is_joined(client, &room_id) => {
            tokio::time::timeout(JOIN_LIMIT, &mut request).await.ok()
        }
        Err(_) => None,
    };
    let failure = match answer {
        Some(Ok(_)) => return Ok(room_id),
        Some(Err(error)) => {
            let code = match &error {
                matrix_sdk::Error::Http(http) => classify(http),
                _ => code::FAILED,
            };
            Failure::new(code, &format!("could not join: {error}"))
        }
        None => Failure::new(code::UNREACHABLE, "could not join: the server kept answering with errors"),
    };
    // What failed came after the join, or the sync brought it meanwhile.
    if is_joined(client, &room_id) {
        return Ok(room_id);
    }
    Err(failure)
}

fn classify(error: &HttpError) -> &'static str {
    if let HttpError::Reqwest(error) = error {
        return if error.is_timeout() && !error.is_connect() { code::NO_ANSWER } else { code::OFFLINE };
    }
    error
        .as_client_api_error()
        .map_or(code::FAILED, |api| by_status(api.status_code.as_u16()))
}

fn by_status(status: u16) -> &'static str {
    match status {
        403 => code::REFUSED,
        404 => code::NOT_FOUND,
        429 | 500..=599 => code::UNREACHABLE,
        _ => code::FAILED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_become_reasons() {
        assert_eq!(by_status(403), code::REFUSED);
        assert_eq!(by_status(404), code::NOT_FOUND);
        for status in [429, 500, 502, 504, 520] {
            assert_eq!(by_status(status), code::UNREACHABLE);
        }
        assert_eq!(by_status(400), code::FAILED);
    }

    #[test]
    fn the_code_reaches_the_bridge_as_the_first_word() {
        let wire = Failure::new(code::REFUSED, "could not join:\nno").wire();
        let reply = reply_error(1, wire);
        let error = reply["error"].as_str().unwrap();
        assert_eq!(error.split(' ').next(), Some(code::REFUSED));
        assert!(error.ends_with("no"));
    }
}

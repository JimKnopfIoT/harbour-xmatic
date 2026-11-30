//! Reports to the own homeserver's moderators: an invitation (then declined),
//! a message, a person. Nothing reaches the reported side. The runtime routes.

use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::config::RequestConfig;
use matrix_sdk::ruma::api::client::reporting::report_user;
use matrix_sdk::ruma::api::client::room::{report_content, report_room};
use matrix_sdk::ruma::{EventId, OwnedUserId, RoomId, UserId};
use matrix_sdk::{Client, HttpError, Room, RoomState};
use serde_json::{json, Value};

use crate::protocol::{reply_error, reply_ok, Command};
use crate::runtime::Sink;
use crate::text::{scrub_ids, strip_bidi};

/// Exact codes: the bridge maps them to translated messages.
pub mod code {
    pub const NOT_SIGNED_IN: &str = "not-signed-in";
    pub const BAD_ROOM: &str = "bad-room";
    pub const BAD_EVENT: &str = "bad-event";
    pub const BAD_USER: &str = "bad-user";
    pub const NOT_INVITED: &str = "not-invited";
    pub const NOT_JOINED: &str = "not-joined";
    pub const TOO_LONG: &str = "too-long";
    pub const UNSUPPORTED: &str = "unsupported";
    pub const FAILED: &str = "failed";
}

/// A reason is a line for a moderator, not a letter.
const REASON_CHARS: usize = 1000;
/// No unbounded retry: a report that hangs would hold the decline behind it.
const REPORT_TIMEOUT: Duration = Duration::from_secs(20);
/// The decline keeps the SDK's retries for a flaky line, but not its fifteen minutes.
const DECLINE_LIMIT: Duration = Duration::from_secs(60);

pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) {
    let id = command.id();
    let Some(client) = client else {
        sink.emit(reply_error(id, code::NOT_SIGNED_IN));
        return;
    };
    let outcome = match command {
        Command::ReportInvite { room_id, reason, .. } => invite(&client, &room_id, &reason).await,
        Command::ReportEvent { room_id, event_id, reason, .. } => {
            event(&client, &room_id, &event_id, &reason).await
        }
        Command::ReportUser { user_id, reason, .. } => user(&client, &user_id, &reason).await,
        _ => Err(code::FAILED),
    };
    match outcome {
        Ok(data) => sink.emit(reply_ok(id, data)),
        Err(error) => sink.emit(reply_error(id, error)),
    }
}

/// Trimmed, direction marks out, bounded; empty is allowed.
pub fn clean_reason(reason: &str) -> Result<String, &'static str> {
    let cleaned = strip_bidi(reason.trim());
    if cleaned.chars().count() > REASON_CHARS {
        return Err(code::TOO_LONG);
    }
    Ok(cleaned)
}

fn config() -> RequestConfig {
    RequestConfig::new().disable_retry().timeout(REPORT_TIMEOUT)
}

/// The server lacks the endpoint, as opposed to refusing this one report.
fn unsupported(error: &HttpError) -> bool {
    error.is_endpoint_not_implemented()
}

/// No room report possible: no endpoint, or a room the server does not hold.
fn room_unreportable(error: &HttpError) -> bool {
    unsupported(error) || error.as_client_api_error().is_some_and(|api| api.status_code.as_u16() == 404)
}

fn known_room(client: &Client, room_id: &str) -> Result<Room, &'static str> {
    let parsed = RoomId::parse(room_id).map_err(|_| code::BAD_ROOM)?;
    client.get_room(&parsed).ok_or(code::BAD_ROOM)
}

/// What became of the report half of "report and decline".
#[derive(Debug, PartialEq)]
enum Reported {
    Room,
    Inviter,
    Not,
}

impl Reported {
    fn as_str(&self) -> &'static str {
        match self {
            Reported::Room => "room",
            Reported::Inviter => "inviter",
            Reported::Not => "none",
        }
    }
}

/// The journal's half of a failure: the reply carries only a code.
fn note(what: &str, error: &impl std::fmt::Display) {
    tracing::warn!("report: {what} failed: {}", scrub_ids(&error.to_string()));
}

/// Reports the room, or its inviter where the server cannot take a room
/// report, then declines. Each half is answered on its own: neither hides the other.
async fn invite(client: &Client, room_id: &str, reason: &str) -> Result<Value, &'static str> {
    let reason = clean_reason(reason)?;
    let room = known_room(client, room_id)?;
    if room.state() != RoomState::Invited {
        return Err(code::NOT_INVITED);
    }
    let inviter: Option<OwnedUserId> = room.invite_details().await.ok().map(|invite| invite.inviter_id);

    let request = report_room::v3::Request::new(room.room_id().to_owned(), reason.clone());
    let reported = match client.send(request).with_request_config(config()).await {
        Ok(_) => Reported::Room,
        Err(error) if room_unreportable(&error) => match inviter {
            Some(inviter) => {
                let request = report_user::v3::Request::new(inviter, reason);
                match client.send(request).with_request_config(config()).await {
                    Ok(_) => Reported::Inviter,
                    Err(error) => {
                        note("the inviter report", &error);
                        Reported::Not
                    }
                }
            }
            None => Reported::Not,
        },
        Err(error) => {
            note("the room report", &error);
            Reported::Not
        }
    };

    // Accepted meanwhile, here or elsewhere: what the user chose to leave was an invitation.
    if room.state() != RoomState::Invited {
        return Ok(json!({ "roomId": room_id, "reported": reported.as_str(), "declined": false, "open": false }));
    }
    let declined = match tokio::time::timeout(DECLINE_LIMIT, crate::roomlist::leave_room(client, room_id)).await {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            note("the decline", &error);
            false
        }
        // The leave may be through and only the forget behind it slow.
        Err(_) => {
            note("the decline", &"no answer in time");
            room.state() != RoomState::Invited
        }
    };
    Ok(json!({ "roomId": room_id, "reported": reported.as_str(), "declined": declined, "open": !declined }))
}

async fn event(client: &Client, room_id: &str, event_id: &str, reason: &str) -> Result<Value, &'static str> {
    let reason = clean_reason(reason)?;
    let room = known_room(client, room_id)?;
    if room.state() != RoomState::Joined {
        return Err(code::NOT_JOINED);
    }
    let event_id = EventId::parse(event_id).map_err(|_| code::BAD_EVENT)?;
    let mut request = report_content::v3::Request::new(room.room_id().to_owned(), event_id);
    request.reason = (!reason.is_empty()).then_some(reason);
    match client.send(request).with_request_config(config()).await {
        Ok(_) => Ok(json!({ "reported": true })),
        Err(error) if unsupported(&error) => Err(code::UNSUPPORTED),
        Err(error) => {
            note("the message report", &error);
            Err(code::FAILED)
        }
    }
}

async fn user(client: &Client, user_id: &str, reason: &str) -> Result<Value, &'static str> {
    let reason = clean_reason(reason)?;
    let user = UserId::parse(user_id.trim()).map_err(|_| code::BAD_USER)?;
    if client.user_id() == Some(user.as_ref()) {
        return Err(code::BAD_USER);
    }
    let request = report_user::v3::Request::new(user, reason);
    match client.send(request).with_request_config(config()).await {
        Ok(_) => Ok(json!({ "reported": true })),
        Err(error) if unsupported(&error) => Err(code::UNSUPPORTED),
        Err(error) => {
            note("the person report", &error);
            Err(code::FAILED)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reason_is_trimmed_and_bounded() {
        assert_eq!(clean_reason("  spam \n").unwrap(), "spam");
        assert_eq!(clean_reason("").unwrap(), "");
        assert!(clean_reason(&"x".repeat(REASON_CHARS)).is_ok());
        assert_eq!(clean_reason(&"x".repeat(REASON_CHARS + 1)), Err(code::TOO_LONG));
    }

    #[test]
    fn reason_loses_direction_marks() {
        assert_eq!(clean_reason("a\u{202E}b").unwrap(), "ab");
    }

    #[test]
    fn reported_names_are_the_wire_values() {
        assert_eq!(Reported::Room.as_str(), "room");
        assert_eq!(Reported::Inviter.as_str(), "inviter");
        assert_eq!(Reported::Not.as_str(), "none");
    }
}

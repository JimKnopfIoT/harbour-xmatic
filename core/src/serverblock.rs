//! Blocked servers: an invitation whose sender is on one is declined and
//! forgotten. The list lives in the account; mirrored into MSC4155 where on.

use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant};

use matrix_sdk::ruma::events::GlobalAccountDataEventType;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedRoomId, RoomId};
use matrix_sdk::{Client, RoomState};
use serde_json::{json, Value};
use tokio::task::JoinHandle;

use crate::protocol::{reply_error, reply_ok, Command};
use crate::runtime::Sink;
use crate::text::scrub_ids;

pub mod code {
    pub const NOT_SIGNED_IN: &str = "not-signed-in";
    pub const BAD_ENTRY: &str = "bad-entry";
    pub const OWN_SERVER: &str = "own-server";
    pub const TOO_MANY: &str = "too-many";
    pub const FAILED: &str = "failed";
}

const LIST_TYPE: &str = "org.xmatic.blocked_servers";
const MSC4155_TYPE: &str = "org.matrix.msc4155.invite_permission_config";
const MSC4155_FEATURE: &str = "org.matrix.msc4155";
const MOST: usize = 200;
const ASK_TIMEOUT: Duration = Duration::from_secs(20);
const DECLINE_LIMIT: Duration = Duration::from_secs(60);

static LIST: RwLock<Vec<String>> = RwLock::new(Vec::new());
/// Invitations being declined: hidden from the room list only while that runs.
static HIDDEN: LazyLock<RwLock<HashSet<OwnedRoomId>>> = LazyLock::new(|| RwLock::new(HashSet::new()));
/// The room list re-applies its filter on this: a change to HIDDEN brings no diff.
pub static REFILTER: LazyLock<tokio::sync::Notify> = LazyLock::new(tokio::sync::Notify::new);
/// The sweep a change started; aborted on sign-out, it holds a client.
static SWEEP: Mutex<Option<tokio::task::AbortHandle>> = Mutex::new(None);
/// Until the sync echoes a change into the store, the store holds the old list.
static LOCAL_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
const ECHO_GRACE: Duration = Duration::from_secs(60);

/// `server.example`, `*.server.example` or a server with its port, as the host a
/// pattern names. A user ID is refused: pasted for one spammer, it blocks his whole server.
pub fn normalize(entry: &str) -> Option<String> {
    let host = entry.trim().to_ascii_lowercase();
    if host.starts_with('@') {
        return None;
    }
    let host = host.trim_start_matches("*.").trim_start_matches('.');
    let host = host.split(':').next().unwrap_or_default().trim_end_matches('.');
    let plausible = host.len() <= 253
        && host.contains('.')
        && host.split('.').all(|label| {
            !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    plausible.then(|| host.to_owned())
}

/// The server itself or any below it: `spam.example` covers `relay.spam.example`.
pub fn matches(list: &[String], server: &str) -> bool {
    let host = server.split(':').next().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
    list.iter().any(|blocked| host == *blocked || host.ends_with(&format!(".{blocked}")))
}

/// The push side of `check`: never the own server, whatever the list says.
pub fn sender_blocked(server: &str, own: Option<&str>) -> bool {
    matches(&current(), server) && !own.is_some_and(|own| matches(&[own.to_ascii_lowercase()], server))
}

pub fn hidden(room_id: &RoomId) -> bool {
    HIDDEN.read().map(|set| set.contains(room_id)).unwrap_or(false)
}

/// Sign-out: the next account brings its own list.
pub fn forget() {
    if let Ok(mut list) = LIST.write() {
        list.clear();
    }
    if let Ok(mut set) = HIDDEN.write() {
        set.clear();
    }
    if let Some(sweep) = SWEEP.lock().ok().and_then(|mut slot| slot.take()) {
        sweep.abort();
    }
    if let Ok(mut until) = LOCAL_UNTIL.lock() {
        *until = None;
    }
}

/// Claims the room for one decline and hides it; `false` where one already runs.
fn claim(room_id: &RoomId) -> bool {
    let claimed = HIDDEN.write().map(|mut set| set.insert(room_id.to_owned())).unwrap_or(false);
    if claimed {
        REFILTER.notify_one();
    }
    claimed
}

/// Done with it. Declined, the room is Left and filtered anyway: only a refusal
/// needs the list to look again.
fn release(room_id: &RoomId, declined: bool) {
    if let Ok(mut set) = HIDDEN.write() {
        set.remove(room_id);
    }
    if !declined {
        REFILTER.notify_one();
    }
}

fn current() -> Vec<String> {
    LIST.read().map(|list| list.clone()).unwrap_or_default()
}

fn parse_list(content: &Value) -> Vec<String> {
    let mut list: Vec<String> = content
        .get("servers")
        .and_then(Value::as_array)
        .map(|entries| entries.iter().filter_map(Value::as_str).filter_map(normalize).collect())
        .unwrap_or_default();
    list.sort();
    list.dedup();
    list.truncate(MOST);
    list
}

pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) {
    let id = command.id();
    let Some(client) = client else {
        sink.emit(reply_error(id, code::NOT_SIGNED_IN));
        return;
    };
    let outcome = match command {
        Command::ServersBlockedGet { .. } => get(&client).await,
        Command::ServersBlockedSet { add, remove, .. } => set(&client, add, remove).await,
        _ => Err(code::FAILED),
    };
    match outcome {
        Ok(data) => sink.emit(reply_ok(id, data)),
        Err(error) => sink.emit(reply_error(id, error)),
    }
}

/// The server's copy, `{}` where there is none; `Err` is "could not ask".
async fn stored(client: &Client, kind: &str) -> Result<Value, ()> {
    let event_type = GlobalAccountDataEventType::from(kind);
    match tokio::time::timeout(ASK_TIMEOUT, client.account().fetch_account_data(event_type)).await {
        Ok(Ok(Some(raw))) => serde_json::from_str::<Value>(raw.json().get()).map_err(drop),
        Ok(Ok(None)) => Ok(json!({})),
        _ => Err(()),
    }
}

async fn write(client: &Client, kind: &str, content: &Value) -> Result<(), &'static str> {
    let raw = Raw::new(content).map_err(|_| code::FAILED)?.cast_unchecked();
    let event_type = GlobalAccountDataEventType::from(kind);
    match tokio::time::timeout(ASK_TIMEOUT, client.account().set_account_data_raw(event_type, raw)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => {
            tracing::warn!("blocked servers: write failed: {}", scrub_ids(&error.to_string()));
            Err(code::FAILED)
        }
        Err(_) => {
            tracing::warn!("blocked servers: write unanswered in time");
            Err(code::FAILED)
        }
    }
}

/// `Some(true)` where the server flags MSC4155, `None` where it could not be asked.
async fn server_filters(client: &Client) -> Option<bool> {
    let versions = tokio::time::timeout(ASK_TIMEOUT, client.supported_versions()).await.ok()?.ok()?;
    Some(versions.features.iter().any(|feature| feature.as_str() == MSC4155_FEATURE))
}

/// Whether the server holds every entry: a flag alone is no promise.
async fn enforced(client: &Client, list: &[String]) -> Option<bool> {
    if !server_filters(client).await? {
        return Some(false);
    }
    let content = stored(client, MSC4155_TYPE).await.ok()?;
    Some(mirror_holds(&content, list))
}

fn mirror_holds(content: &Value, list: &[String]) -> bool {
    let held: HashSet<&str> = content
        .get("blocked_servers")
        .and_then(Value::as_array)
        .map(|entries| entries.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    list.iter().all(|host| held.contains(host.as_str()) && held.contains(format!("*.{host}").as_str()))
}

fn hold(list: &[String]) {
    if let Ok(mut held) = LIST.write() {
        *held = list.to_vec();
    }
}

async fn get(client: &Client) -> Result<Value, &'static str> {
    let list = match stored(client, LIST_TYPE).await {
        Ok(content) => parse_list(&content),
        Err(()) => return Ok(json!({ "servers": null, "serverSide": null })),
    };
    hold(&list);
    Ok(json!({ "servers": list, "serverSide": enforced(client, &list).await }))
}

fn hosts(value: Option<&Value>) -> HashSet<String> {
    value
        .and_then(Value::as_array)
        .map(|entries| entries.iter().filter_map(Value::as_str).filter_map(normalize).collect())
        .unwrap_or_default()
}

fn sorted(set: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut list: Vec<String> = set.into_iter().collect::<HashSet<_>>().into_iter().collect();
    list.sort();
    list
}

fn globs(list: &[String]) -> Vec<String> {
    // Both forms: whether a bare name also covers what is below it is the server's glob.
    list.iter().flat_map(|host| [host.clone(), format!("*.{host}")]).collect()
}

/// Our previous entries swapped for the new ones; what another client blocked stays.
fn msc4155_content(current: &Value, previous: &[String], list: &[String]) -> Value {
    let mut content = current.as_object().cloned().unwrap_or_default();
    let ours: HashSet<String> = globs(previous).into_iter().collect();
    let mut blocked: Vec<String> = content
        .get("blocked_servers")
        .and_then(Value::as_array)
        .map(|entries| entries.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default();
    blocked.retain(|entry| !ours.contains(entry));
    for glob in globs(list) {
        if !blocked.contains(&glob) {
            blocked.push(glob);
        }
    }
    content.insert("blocked_servers".to_owned(), json!(blocked));
    Value::Object(content)
}

async fn set(client: &Client, add: Option<String>, remove: Option<String>) -> Result<Value, &'static str> {
    let add = match add.filter(|entry| !entry.trim().is_empty()) {
        Some(entry) => Some(normalize(&entry).ok_or(code::BAD_ENTRY)?),
        None => None,
    };
    let own = client.user_id().map(|user| user.server_name().as_str().to_ascii_lowercase());
    if let (Some(host), Some(own)) = (&add, &own) {
        if matches(std::slice::from_ref(host), own) {
            return Err(code::OWN_SERVER);
        }
    }
    // Against the server's copy, not the page's: a list another device changed stays changed.
    let current = stored(client, LIST_TYPE).await.map_err(|()| code::FAILED)?;
    let previous = parse_list(&current);
    let mut list = previous.clone();
    if let Some(host) = remove {
        list.retain(|entry| *entry != host);
    }
    if let Some(host) = add {
        if !list.contains(&host) {
            list.push(host);
        }
    }
    list.sort();
    if list.len() > MOST {
        return Err(code::TOO_MANY);
    }
    // What xmatic ever put into MSC4155 and has not taken out: written first, so an
    // interrupted mirror is still ours to clean the next time.
    let mut ours = hosts(current.get("mirrored"));
    ours.extend(previous.iter().cloned());
    let mut pending = ours.clone();
    pending.extend(list.iter().cloned());
    let mut content = current.as_object().cloned().unwrap_or_default();
    content.insert("servers".to_owned(), json!(list));
    content.insert("mirrored".to_owned(), json!(sorted(pending)));
    write(client, LIST_TYPE, &Value::Object(content.clone())).await?;
    hold(&list);
    if let Ok(mut until) = LOCAL_UNTIL.lock() {
        *until = Some(Instant::now() + ECHO_GRACE);
    }
    if server_filters(client).await == Some(true) {
        if let Ok(mirror) = stored(client, MSC4155_TYPE).await {
            let ours: Vec<String> = sorted(ours);
            if write(client, MSC4155_TYPE, &msc4155_content(&mirror, &ours, &list)).await.is_ok() {
                content.insert("mirrored".to_owned(), json!(list));
                let _ = write(client, LIST_TYPE, &Value::Object(content)).await;
            }
        }
    }
    let server_side = enforced(client, &list).await;
    // After the answer: one slow decline per waiting invitation must not hold the page.
    // A running sweep reads the list per room and covers this change too. Only
    // sign-out aborts one: an abort mid-decline would leave its room claimed.
    if let Ok(mut slot) = SWEEP.lock() {
        if !slot.as_ref().is_some_and(|running| !running.is_finished()) {
            let sweeper = client.clone();
            let handle = tokio::spawn(async move {
                sweep(&sweeper).await;
            });
            *slot = Some(handle.abort_handle());
        }
    }
    Ok(json!({ "servers": list, "serverSide": server_side }))
}

/// Declines one invitation if its sender is blocked; `true` where it did.
async fn check(client: &Client, room_id: &RoomId) -> bool {
    let list = current();
    if list.is_empty() {
        return false;
    }
    let Some(room) = client.get_room(room_id) else { return false };
    if room.state() != RoomState::Invited {
        return false;
    }
    let Ok(invite) = room.invite_details().await else { return false };
    let server = invite.inviter_id.server_name().as_str();
    // Never the own server, whatever a list from elsewhere says.
    let own = client.user_id().map(|user| user.server_name().as_str().to_ascii_lowercase());
    if !matches(&list, server) || own.is_some_and(|own| matches(std::slice::from_ref(&own), server)) {
        return false;
    }
    // One decline per room: the watcher and a sweep can meet here.
    if !claim(room_id) {
        return false;
    }
    let declined = matches!(
        tokio::time::timeout(DECLINE_LIMIT, crate::roomlist::leave_room(client, room_id.as_str())).await,
        Ok(Ok(()))
    );
    release(room_id, declined);
    if !declined {
        tracing::warn!("blocked servers: an invitation could not be declined; tried again at the next start or list change");
    }
    declined
}

async fn sweep(client: &Client) -> usize {
    let mut declined = 0;
    for room in client.invited_rooms() {
        if check(client, room.room_id()).await {
            declined += 1;
        }
    }
    declined
}

/// Started with the session: reads the list, declines what is already waiting,
/// then every invitation a sync brings. Its own task: never inside a handler.
/// The list as the last sync left it in the store; `None` where it holds none.
async fn kept(client: &Client) -> Option<Vec<String>> {
    let event_type = GlobalAccountDataEventType::from(LIST_TYPE);
    let raw = client.account().account_data_raw(event_type).await.ok().flatten()?;
    serde_json::from_str::<Value>(raw.json().get()).ok().map(|content| parse_list(&content))
}

pub fn watch(client: &Client) -> JoinHandle<()> {
    let client = client.clone();
    tokio::spawn(async move {
        let mut updates = client.subscribe_to_all_room_updates();
        match kept(&client).await {
            Some(list) => hold(&list),
            // Not in the store yet: the server's copy, once.
            None => {
                let _ = get(&client).await;
            }
        }
        sweep(&client).await;
        loop {
            match updates.recv().await {
                Ok(update) => {
                    // Another device may have changed the list in the same sync.
                    let fresh = LOCAL_UNTIL
                        .lock()
                        .ok()
                        .and_then(|until| *until)
                        .is_some_and(|until| Instant::now() < until);
                    if !update.invited.is_empty() && !fresh {
                        if let Some(list) = kept(&client).await {
                            hold(&list);
                        }
                    }
                    for room_id in update.invited.keys() {
                        check(&client, room_id).await;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    sweep(&client).await;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_become_hosts() {
        assert_eq!(normalize("spam.example").as_deref(), Some("spam.example"));
        assert_eq!(normalize(" *.Spam.EXAMPLE ").as_deref(), Some("spam.example"));
        assert_eq!(normalize("@spam:matrix.org"), None);
        assert_eq!(normalize("spam.example:8448").as_deref(), Some("spam.example"));
        assert_eq!(normalize("com"), None);
        assert_eq!(normalize("*"), None);
        assert_eq!(normalize("bad host.biz"), None);
        assert_eq!(normalize(""), None);
    }

    #[test]
    fn a_name_covers_what_is_below_it_and_nothing_beside() {
        let list = vec!["spam.example".to_owned()];
        assert!(matches(&list, "spam.example"));
        assert!(matches(&list, "relay.spam.example"));
        assert!(matches(&list, "relay.spam.example:8448"));
        assert!(!matches(&list, "notspam.example"));
        assert!(!matches(&list, "matrix.org"));
        assert!(!matches(&[], "spam.example"));
        assert!(matches(&list, "relay.spam.example."));
    }

    #[test]
    fn the_mirror_changes_only_its_own_entries() {
        let theirs = json!({ "blocked_users": ["@a:b.c"], "blocked_servers": ["old.example", "gone.example", "*.gone.example"] });
        let written = msc4155_content(&theirs, &["gone.example".to_owned()], &["spam.example".to_owned()]);
        assert_eq!(written["blocked_users"], json!(["@a:b.c"]));
        assert_eq!(written["blocked_servers"], json!(["old.example", "spam.example", "*.spam.example"]));
        assert!(mirror_holds(&written, &["spam.example".to_owned()]));
        assert!(!mirror_holds(&written, &["other.example".to_owned()]));
        assert!(!mirror_holds(&json!({}), &["spam.example".to_owned()]));
    }

    #[test]
    fn a_stored_list_is_cleaned_and_bounded() {
        let content = json!({ "servers": ["B.example", "b.example", "x", 3] });
        assert_eq!(parse_list(&content), vec!["b.example".to_owned()]);
    }
}

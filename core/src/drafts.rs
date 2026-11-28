//! Unsent message text per room and per thread, kept across restarts in the
//! state store - only where that store is encrypted. Elsewhere nothing is
//! written and the bridge keeps the draft in memory, as before.

use std::collections::HashMap;
use std::sync::Arc;

use matrix_sdk::ruma::{EventId, RoomId};
use matrix_sdk::{Client, ComposerDraft, ComposerDraftType};
use serde_json::json;
use tokio::sync::Mutex;

use crate::protocol::{reply_error, reply_ok, Command};
use crate::runtime::Sink;

/// Longer than any message the composer sends; a draft past it is not kept.
pub const MAX_DRAFT_BYTES: usize = 1024 * 1024;

pub mod code {
    pub const NOT_SIGNED_IN: &str = "not-signed-in";
    pub const UNENCRYPTED: &str = "unencrypted";
    pub const BAD_ROOM: &str = "bad-room";
    pub const TOO_LONG: &str = "too-long";
    pub const FAILED: &str = "failed";
}

/// Saves run as tasks of their own; the lock orders them and the sequence
/// number keeps a late older one from overwriting a newer one.
static WRITES: Mutex<Option<HashMap<(String, String), u64>>> = Mutex::const_new(None);

/// Entry for `draft.save` and `draft.load`; the runtime only routes.
pub async fn handle(command: Command, client: Option<Client>, store_encrypted: bool, sink: &Arc<Sink>) {
    let id = command.id();
    let Some(client) = client else {
        sink.emit(reply_error(id, code::NOT_SIGNED_IN));
        return;
    };
    if !store_encrypted {
        sink.emit(reply_error(id, code::UNENCRYPTED));
        return;
    }
    let outcome = match command {
        Command::DraftSave { room_id, thread_root, text, seq, .. } => {
            save(&client, &room_id, &thread_root, text.as_str(), seq)
                .await
                .map(|written| json!({ "written": written }))
        }
        Command::DraftLoad { room_id, thread_root, .. } => load(&client, &room_id, &thread_root)
            .await
            .map(|text| json!({ "roomId": room_id, "threadRoot": thread_root, "text": text })),
        _ => Err(code::FAILED),
    };
    match outcome {
        Ok(data) => sink.emit(reply_ok(id, data)),
        Err(error) => sink.emit(reply_error(id, error)),
    }
}

/// Whether a save numbered `seq` is newer than the last one written for its key.
pub fn is_newer(written: &mut HashMap<(String, String), u64>, key: (String, String), seq: u64) -> bool {
    match written.get(&key) {
        Some(last) if *last >= seq => false,
        _ => {
            written.insert(key, seq);
            true
        }
    }
}

async fn save(client: &Client, room_id: &str, thread_root: &str, text: &str, seq: u64) -> Result<bool, &'static str> {
    if text.len() > MAX_DRAFT_BYTES {
        return Err(code::TOO_LONG);
    }
    let (room, thread) = parse(client, room_id, thread_root)?;
    let mut guard = WRITES.lock().await;
    let written = guard.get_or_insert_with(HashMap::new);
    if !is_newer(written, (room_id.to_owned(), thread_root.to_owned()), seq) {
        return Ok(false);
    }
    let outcome = if text.trim().is_empty() {
        room.clear_composer_draft(thread.as_deref()).await
    } else {
        let draft = ComposerDraft {
            plain_text: text.to_owned(),
            html_text: None,
            draft_type: ComposerDraftType::NewMessage,
            attachments: Vec::new(),
        };
        room.save_composer_draft(draft, thread.as_deref()).await
    };
    outcome.map(|_| true).map_err(|_| {
        tracing::warn!("draft: the store refused a write");
        code::FAILED
    })
}

async fn load(client: &Client, room_id: &str, thread_root: &str) -> Result<String, &'static str> {
    let (room, thread) = parse(client, room_id, thread_root)?;
    match room.load_composer_draft(thread.as_deref()).await {
        // Only plain new-message drafts are written here; another client's edit
        // or reply draft has a context this composer would not show.
        Ok(Some(draft)) if draft.draft_type == ComposerDraftType::NewMessage => Ok(draft.plain_text),
        Ok(_) => Ok(String::new()),
        Err(_) => {
            tracing::warn!("draft: the store could not be read");
            Err(code::FAILED)
        }
    }
}

fn parse(
    client: &Client,
    room_id: &str,
    thread_root: &str,
) -> Result<(matrix_sdk::Room, Option<matrix_sdk::ruma::OwnedEventId>), &'static str> {
    let room_id = RoomId::parse(room_id).map_err(|_| code::BAD_ROOM)?;
    let room = client.get_room(&room_id).ok_or(code::BAD_ROOM)?;
    let thread = if thread_root.is_empty() {
        None
    } else {
        Some(EventId::parse(thread_root).map_err(|_| code::BAD_ROOM)?)
    };
    Ok((room, thread))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_save_never_overwrites_a_newer_one() {
        let mut written = HashMap::new();
        let room = || ("!r:x".to_owned(), String::new());
        assert!(is_newer(&mut written, room(), 2));
        assert!(!is_newer(&mut written, room(), 1));
        assert!(!is_newer(&mut written, room(), 2));
        assert!(is_newer(&mut written, room(), 3));
        // a thread is its own key
        assert!(is_newer(&mut written, ("!r:x".to_owned(), "$t".to_owned()), 1));
    }
}

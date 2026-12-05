//! MatrixRTC calls (MSC4143) in direct chats, beside the classic `m.call`.
//! The library keeps membership, keys and ring; this module routes.

#[cfg(target_arch = "aarch64")]
pub mod audio;
#[cfg(target_arch = "aarch64")]
pub mod backend;
#[cfg(target_arch = "aarch64")]
mod call;
#[cfg(target_arch = "aarch64")]
mod video;
pub mod ring;

use std::sync::Arc;

use matrix_sdk::Client;
use serde_json::json;

use crate::protocol::{event, reply_error, reply_ok, Command};
use crate::runtime::Sink;

/// Exact codes: the bridge maps them to translated messages.
#[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
pub mod code {
    pub const NOT_SIGNED_IN: &str = "not-signed-in";
    pub const BAD_ROOM: &str = "bad-room";
    pub const NOT_DIRECT: &str = "not-direct";
    pub const UNSUPPORTED: &str = "unsupported";
    pub const NO_CALL: &str = "no-call";
    pub const FAILED: &str = "failed";
}

/// Diagnosis outside the SDK's line budget; scrubbed, never an identifier.
pub(crate) fn note(sink: &Sink, message: &str) {
    sink.emit(event(
        "core.log",
        json!({ "level": "info", "target": "xmatic_core::rtc", "message": format!("rtc: {}", crate::text::scrub_ids(message)) }),
    ));
}

pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) {
    let id = command.id();
    let Some(client) = client else {
        sink.emit(reply_error(id, code::NOT_SIGNED_IN));
        return;
    };
    let outcome = match command {
        Command::RtcPick { room_id, .. } => pick(&client, sink, &room_id).await,
        Command::RtcDecline { room_id, event_id, .. } => {
            ring::decline(&client, &room_id, &event_id).await.map(|_| json!({}))
        }
        #[cfg(target_arch = "aarch64")]
        Command::RtcStart { room_id, answer, video, .. } => {
            call::start(client, sink.clone(), &room_id, answer, video).await.map(|_| json!({}))
        }
        #[cfg(target_arch = "aarch64")]
        Command::RtcHangup { .. } => {
            call::hangup().await;
            Ok(json!({}))
        }
        #[cfg(target_arch = "aarch64")]
        Command::RtcMute { muted, .. } => call::mute(muted).await.map(|_| json!({})),
        #[cfg(target_arch = "aarch64")]
        Command::RtcVideo { on, .. } => call::video(on).await.map(|_| json!({})),
        _ => Err(code::UNSUPPORTED),
    };
    match outcome {
        Ok(data) => sink.emit(reply_ok(id, data)),
        Err(error) => sink.emit(reply_error(id, error)),
    }
}

/// Whether "Call" places a MatrixRTC call here. Never by device name: that is
/// the other side's own word. No SFU on our server means classic.
async fn pick(client: &Client, sink: &Sink, room_id: &str) -> Result<serde_json::Value, &'static str> {
    let room = ring::room_of(client, room_id).ok_or(code::BAD_ROOM)?;
    if !cfg!(target_arch = "aarch64") {
        return Ok(json!({ "roomId": room_id, "native": false, "join": false, "why": "unsupported" }));
    }
    let direct = room.is_direct().await.unwrap_or(false) && room.active_members_count() <= 2;
    if !direct {
        return Ok(json!({ "roomId": room_id, "native": false, "join": false, "why": "not_direct" }));
    }
    let running = room.has_active_room_call();
    if running {
        return Ok(json!({ "roomId": room_id, "native": true, "join": true, "why": "running" }));
    }
    let peer_rtc = ring::peer_has_membership(&room).await;
    let transports = client.discover_rtc_transports().await.ok().flatten().unwrap_or_default();
    if transports.is_empty() {
        note(sink, &format!("no call server advertised, classic call (peer used MatrixRTC here: {peer_rtc})"));
        return Ok(json!({ "roomId": room_id, "native": false, "join": false, "why": "no_transport", "peerRtc": peer_rtc }));
    }
    let why = if peer_rtc { "member" } else { "default" };
    note(sink, &format!("native call ({why}), {} transport(s)", transports.len()));
    Ok(json!({ "roomId": room_id, "native": true, "join": false, "why": why }))
}

/// Media work on a thread of its own: the core's two workers also carry sync
/// and timelines, and a voice read there arrives in clumps. Stops when dropped.
#[cfg(target_arch = "aarch64")]
pub(crate) struct Dedicated {
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    done: Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(target_arch = "aarch64")]
impl Dedicated {
    pub(crate) fn spawn<F>(name: &str, work: F) -> Option<Self>
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = done.clone();
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    rt.block_on(async move {
                        tokio::select! { _ = work => {}, _ = stopped => {} }
                    });
                }
                flag.store(true, std::sync::atomic::Ordering::Release);
            })
            .ok()?;
        Some(Self { stop: Some(stop), done })
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.done.load(std::sync::atomic::Ordering::Acquire)
    }
}

#[cfg(target_arch = "aarch64")]
impl Drop for Dedicated {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

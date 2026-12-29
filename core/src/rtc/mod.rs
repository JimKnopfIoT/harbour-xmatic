//! MatrixRTC calls (MSC4143) in direct chats, beside the classic `m.call`.
//! The library keeps membership, keys and ring; this module routes.

#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
pub mod audio;
#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
pub mod backend;
#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
mod call;
#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
mod video;
pub mod ring;

use std::sync::Arc;

use matrix_sdk::Client;
use serde_json::json;

use crate::protocol::{event, reply_error, reply_ok, Command};
use crate::runtime::Sink;

/// Exact codes: the bridge maps them to translated messages.
#[cfg_attr(not(any(target_arch = "aarch64", target_arch = "arm")), allow(dead_code))]
pub mod code {
    pub const NOT_SIGNED_IN: &str = "not-signed-in";
    pub const BAD_ROOM: &str = "bad-room";
    pub const NOT_DIRECT: &str = "not-direct";
    pub const UNSUPPORTED: &str = "unsupported";
    pub const NO_CALL: &str = "no-call";
    pub const FAILED: &str = "failed";
}

/// Call signalling is time-critical: bounded, never the SDK's open-ended retry.
pub(crate) fn request_config() -> matrix_sdk::config::RequestConfig {
    matrix_sdk::config::RequestConfig::new().timeout(std::time::Duration::from_secs(10)).retry_limit(1)
}

/// Diagnosis outside the SDK's line budget; scrubbed, never an identifier.
pub(crate) fn note(sink: &Sink, message: &str) {
    sink.emit(event(
        "core.log",
        json!({ "level": "info", "target": "xmatic_core::rtc", "message": format!("rtc: {}", crate::text::scrub_ids(message)) }),
    ));
}

/// `true` when a native call was started; the runtime then keeps its room.
pub async fn handle(command: Command, client: Option<Client>, sink: &Arc<Sink>) -> bool {
    let id = command.id();
    // Hanging up needs no session: it is also how a call ends at sign-out.
    if let Command::RtcHangup { call, .. } = command {
        #[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
        call::hangup(call).await;
        let _ = call;
        sink.emit(reply_ok(id, json!({})));
        return false;
    }
    let Some(client) = client else {
        sink.emit(reply_error(id, code::NOT_SIGNED_IN));
        return false;
    };
    #[cfg_attr(not(any(target_arch = "aarch64", target_arch = "arm")), allow(unused_mut))]
    let mut started = false;
    let outcome = match command {
        Command::RtcPick { room_id, .. } => pick(&client, sink, &room_id).await,
        Command::RtcDecline { room_id, event_id, .. } => {
            ring::decline(&client, &room_id, &event_id).await.map(|_| json!({}))
        }
        #[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
        Command::RtcStart { id, room_id, answer, video, muted } => {
            call::start(client, sink.clone(), &room_id, id, answer, video, muted).await.map(|ran| {
                started = ran;
                json!({ "call": id, "started": ran })
            })
        }
        #[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
        Command::RtcMute { muted, .. } => call::mute(muted).await.map(|_| json!({})),
        #[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
        Command::RtcVideo { on, .. } => call::video(on).await.map(|_| json!({})),
        _ => Err(code::UNSUPPORTED),
    };
    match outcome {
        Ok(data) => sink.emit(reply_ok(id, data)),
        Err(error) => sink.emit(reply_error(id, error)),
    }
    started
}

/// Ends a native call whatever state the session is in; for the teardown.
pub async fn shutdown() {
    #[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
    call::shutdown().await;
}

/// Whether "Call" places a MatrixRTC call here. Never by device name: that is
/// the other side's own word. No SFU on our server means no native call.
async fn pick(client: &Client, sink: &Sink, room_id: &str) -> Result<serde_json::Value, &'static str> {
    let room = ring::room_of(client, room_id).ok_or(code::BAD_ROOM)?;
    if !cfg!(any(target_arch = "aarch64", target_arch = "arm")) {
        return Ok(json!({ "roomId": room_id, "native": false, "join": false, "why": "unsupported" }));
    }
    let direct = room.is_direct().await.unwrap_or(false) && room.active_members_count() <= 2;
    if !direct {
        return Ok(json!({ "roomId": room_id, "native": false, "join": false, "why": "not_direct" }));
    }
    if ring::peer_in_call(&room).await {
        let encrypted = room.latest_encryption_state().await.ok().map(|state| state.is_encrypted());
        return Ok(json!({ "roomId": room_id, "native": true, "join": true, "why": "running", "encrypted": encrypted }));
    }
    let peer_rtc = ring::peer_has_membership(&room).await;
    let transports = match client.discover_rtc_transports().await {
        Ok(found) => found.unwrap_or_default(),
        Err(_) => {
            // Unknown is not "none"; a native call would need that server now as well.
            note(sink, "could not ask the homeserver for a call server, no native call");
            return Ok(json!({ "roomId": room_id, "native": false, "join": false, "why": "unknown", "peerRtc": peer_rtc }));
        }
    };
    if transports.is_empty() {
        note(sink, &format!("no call server advertised, no native call (peer used MatrixRTC here: {peer_rtc})"));
        return Ok(json!({ "roomId": room_id, "native": false, "join": false, "why": "no_transport", "peerRtc": peer_rtc }));
    }
    let why = if peer_rtc { "member" } else { "default" };
    note(sink, &format!("native call ({why}), {} transport(s)", transports.len()));
    let encrypted = room.latest_encryption_state().await.ok().map(|state| state.is_encrypted());
    Ok(json!({ "roomId": room_id, "native": true, "join": false, "why": why, "encrypted": encrypted }))
}

/// The SFU a token answer names: the same rule, over a WebSocket.
#[cfg_attr(not(any(target_arch = "aarch64", target_arch = "arm")), allow(dead_code))]
pub(crate) fn public_sfu(url: &str) -> bool {
    match url.get(..6) {
        Some(scheme) if scheme.eq_ignore_ascii_case("wss://") => public_https(&format!("https://{}", &url[6..])),
        _ => public_https(url),
    }
}

/// https to a public host: what a focus named by a room member must be.
#[cfg_attr(not(any(target_arch = "aarch64", target_arch = "arm")), allow(dead_code))]
pub(crate) fn public_https(url: &str) -> bool {
    let Ok(url) = url::Url::parse(url) else { return false };
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    match url.host() {
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            !(name == "localhost"
                || !name.contains('.')
                || [".localhost", ".local", ".lan", ".home.arpa", ".internal", ".intranet"]
                    .iter()
                    .any(|suffix| name.ends_with(suffix)))
        }
        Some(url::Host::Ipv4(ip)) => {
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_documentation()
                || (ip.octets()[0] == 100 && (ip.octets()[1] & 0xc0) == 64))
        }
        Some(url::Host::Ipv6(ip)) => {
            let first = ip.segments()[0];
            !(ip.is_loopback()
                || ip.is_unspecified()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || ip.to_ipv4_mapped().is_some())
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::public_https;

    #[test]
    fn foci_must_be_public_https() {
        assert!(public_https("https://livekit-jwt.call.matrix.org"));
        assert!(public_https("https://matrix.example.org/livekit/jwt"));
        assert!(!public_https("http://livekit.example.org"));
        assert!(!public_https("https://192.168.1.1:8080"));
        assert!(!public_https("https://10.0.0.1"));
        assert!(!public_https("https://127.0.0.1"));
        assert!(!public_https("https://100.64.1.1"));
        assert!(!public_https("https://[::1]"));
        assert!(!public_https("https://[fd00::1]"));
        assert!(!public_https("https://router.local"));
        assert!(!public_https("https://localhost"));
        assert!(!public_https("https://nas"));
        assert!(!public_https("https://user:pw@example.org"));
        assert!(!public_https("not a url"));
    }

    #[test]
    fn the_sfu_named_by_a_token_must_be_public_and_secured() {
        for url in ["wss://sfu.example.org", "WSS://sfu.example.org:7880/x", "https://sfu.example.org"] {
            assert!(super::public_sfu(url), "{url}");
        }
        for url in ["ws://sfu.example.org", "http://sfu.example.org", "wss://192.168.1.1:7880", "wss://nas",
                    "wss://router.local", "wss://[::1]", "wss://u:p@sfu.example.org", "wss://", "", "ü"] {
            assert!(!super::public_sfu(url), "{url}");
        }
    }
}

/// Media work on a thread of its own: the core's two workers also carry sync
/// and timelines, and a voice read there arrives in clumps. Stops when dropped.
#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
pub(crate) struct Dedicated {
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    done: Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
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

#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
impl Drop for Dedicated {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

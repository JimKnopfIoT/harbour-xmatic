//! One native call at a time: join, attach the SFU, publish the microphone,
//! play the voices; its state goes out as `rtc.state`.

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use matrix_rtc_call::{
    CallEnd, CallIntent, CallJoinOptions, CallKind, CallStatus, JoinOptions, JoinTransport, RingConfig, RtcClient,
};
use matrix_rtc_call_sdk::{attach_livekit, CallEvent, LiveKitAttachOptions};
use matrix_rtc_core::compat::MembershipFormat;
use matrix_rtc_core::{MatrixBackend, RoomOptions};
use matrix_rtc_transport::{
    AudioFrame, Dimensions, LocalTrackHandle, MediaConstraints, MediaStreamKind, PublishOptions, VideoDetail,
};
use matrix_sdk::{Client, Room};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::sync::{mpsc, Mutex};
use tokio::task::JoinHandle;

use super::audio::{CallAudio, Voices, FRAME, RATE};
use super::backend::XmBackend;
use super::code;
use crate::protocol::event;
use crate::runtime::Sink;

/// The library's own leave goes out before the room closes under it.
const LEAVE_GRACE: Duration = Duration::from_secs(3);
const HANGUP_WAIT: Duration = Duration::from_secs(10);
const SHUTDOWN_WAIT: Duration = Duration::from_secs(3);
const JOIN_FINISH: Duration = Duration::from_secs(5);
const CAMERA_OFF_WAIT: Duration = Duration::from_secs(3);
const AUDIO_OPEN: Duration = Duration::from_secs(5);

enum Ctl {
    Hangup,
    Mute(bool),
    Video(bool),
}

struct Active {
    /// The id of the `rtc.start` that began it; events carry it.
    call: u64,
    ctl: mpsc::UnboundedSender<Ctl>,
    task: JoinHandle<()>,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::const_new(None);
/// The newest call the front end hung up: a start that arrives after its own
/// hang up (commands run concurrently) must not ring.
static HUNG_UP: AtomicU64 = AtomicU64::new(0);
/// Mute as the user wants it, and whether the call is through: the microphone
/// stays silent while it rings, the SFU has no business with that.
static WANT_MUTED: AtomicBool = AtomicBool::new(false);
static CONNECTED: AtomicBool = AtomicBool::new(false);

pub async fn start(
    client: Client,
    sink: Arc<Sink>,
    room_id: &str,
    call: u64,
    answer: bool,
    video: bool,
    muted: bool,
) -> Result<bool, &'static str> {
    let room = super::ring::room_of(&client, room_id).ok_or(code::BAD_ROOM)?;
    let direct = room.is_direct().await.unwrap_or(false) && room.active_members_count() <= 2;
    if !direct {
        return Err(code::NOT_DIRECT);
    }
    // The peer already in a call is joined, never rung again; our own leftover is not a call.
    let answer = answer || super::ring::peer_in_call(&room).await;
    // Checked and taken under one lock: a hang up is either before or after.
    {
        let mut slot = ACTIVE.lock().await;
        if HUNG_UP.load(Ordering::Acquire) >= call {
            return Ok(false);
        }
        let previous = slot.take().map(|p| (p, HANGUP_WAIT));
        WANT_MUTED.store(muted, Ordering::Release);
        CONNECTED.store(false, Ordering::Release);
        let (ctl, rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(run(client, sink, room, call, answer, video, rx, previous));
        *slot = Some(Active { call, ctl, task });
    }
    Ok(true)
}

/// Ends the call `call` (or any, for `None`) and marks it hung up for a start
/// that has not arrived yet.
pub async fn hangup(call: Option<u64>) {
    let active = {
        let mut slot = ACTIVE.lock().await;
        match call {
            Some(call) => {
                HUNG_UP.fetch_max(call, Ordering::AcqRel);
                if slot.as_ref().is_some_and(|a| a.call <= call) {
                    slot.take()
                } else {
                    None
                }
            }
            None => slot.take(),
        }
    };
    if let Some(active) = active {
        stop(active, HANGUP_WAIT).await;
    }
}

/// For the teardown: short, and nothing may outlive the session.
pub async fn shutdown() {
    let active = ACTIVE.lock().await.take();
    if let Some(active) = active {
        stop(active, SHUTDOWN_WAIT).await;
    }
}

async fn stop(active: Active, wait: Duration) {
    let _ = active.ctl.send(Ctl::Hangup);
    let mut task = active.task;
    if tokio::time::timeout(wait, &mut task).await.is_err() {
        // Its media and counters are owned by it and stop with it.
        task.abort();
    }
}

pub async fn video(on: bool) -> Result<(), &'static str> {
    let guard = ACTIVE.lock().await;
    let active = guard.as_ref().ok_or(code::NO_CALL)?;
    active.ctl.send(Ctl::Video(on)).map_err(|_| code::NO_CALL)
}

pub async fn mute(muted: bool) -> Result<(), &'static str> {
    WANT_MUTED.store(muted, Ordering::Release);
    apply_mute().await;
    let guard = ACTIVE.lock().await;
    let active = guard.as_ref().ok_or(code::NO_CALL)?;
    active.ctl.send(Ctl::Mute(muted)).map_err(|_| code::NO_CALL)
}

/// The published microphone follows the wish, and is silent until connected.
async fn apply_mute() {
    let silent = WANT_MUTED.load(Ordering::Acquire) || !CONNECTED.load(Ordering::Acquire);
    if let Some(mic) = MIC.lock().await.as_ref() {
        let _ = mic.set_muted(silent);
    }
}

/// Aborts the task when dropped, so an aborted call takes its media along.
struct Owned(JoinHandle<()>);

impl Drop for Owned {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn state_name(status: &CallStatus) -> &'static str {
    match status {
        CallStatus::Connecting => "connecting",
        CallStatus::Calling { .. } => "calling",
        CallStatus::Connected { .. } => "connected",
        CallStatus::Ended { .. } => "ended",
    }
}

fn end_name(end: &CallEnd) -> &'static str {
    match end {
        CallEnd::Left => "hangup",
        CallEnd::Declined => "declined",
        CallEnd::Unanswered => "unanswered",
        CallEnd::OthersLeft => "remote_hangup",
        _ => "failed",
    }
}

#[allow(clippy::too_many_arguments)]
async fn run(
    client: Client,
    sink: Arc<Sink>,
    room: Room,
    call_id: u64,
    answer: bool,
    video: bool,
    mut ctl: mpsc::UnboundedReceiver<Ctl>,
    previous: Option<(Active, Duration)>,
) {
    // The call before leaves first: one membership per device and slot.
    if let Some((previous, wait)) = previous {
        stop(previous, wait).await;
    }
    let room_id = room.room_id().to_string();
    // Unknown stays unknown: the front end only names a room it knows is plain.
    let encrypted = room.latest_encryption_state().await.ok().map(|s| s.is_encrypted());
    let emit = |state: &str, extra: Value| {
        let mut data = json!({ "roomId": room_id, "call": call_id, "state": state, "encrypted": encrypted });
        if let (Some(d), Some(e)) = (data.as_object_mut(), extra.as_object()) {
            d.extend(e.clone());
        }
        sink.emit(event("rtc.state", data));
    };
    emit(if answer { "connecting" } else { "calling" }, json!({}));

    // The camera as wanted now; it may change while the call is being joined.
    let mut wanted_video = video;
    let backend = Arc::new(XmBackend::new(client));
    let join = async {
        let rtc = RtcClient::new(backend.clone());
        let rtc_room = rtc
            .room(room_id.clone(), RoomOptions { format: MembershipFormat::RoomState })
            .await
            .map_err(|e| format!("room: {e}"))?;
        rtc_room.seeded().await;
        let mut options = JoinOptions { slot_id: "m.call#room".to_owned(), ..JoinOptions::application("m.call".to_owned()) };
        options.transport = JoinTransport::Advertised;
        let intent = if video { CallIntent::Video } else { CallIntent::Audio };
        let kind = if answer {
            CallKind::Direct { ring: None }
        } else {
            CallKind::Direct { ring: Some(RingConfig { lifetime_ms: None, intent: Some(intent.as_str().to_owned()) }) }
        };
        let call = rtc_room
            .join_call(CallJoinOptions { join: options, kind, reactions: None, intent: Some(intent) })
            .await
            .map_err(|e| format!("join: {e}"))?;
        let attach = LiveKitAttachOptions {
            http: token_client(),
            auto_subscribe: true,
            stability: Default::default(),
            own_reconnect_budget: None,
            sfu_fallback: false,
            allow_livekit_get_token: false,
        };
        let dyn_backend: Arc<dyn MatrixBackend> = backend.clone();
        match attach_livekit(&call, dyn_backend, attach).await {
            Ok(attachment) => Ok((rtc, rtc_room, call, attachment)),
            Err(e) => {
                let _ = call.leave(Default::default()).await;
                Err(format!("attach: {e}"))
            }
        }
    };
    tokio::pin!(join);
    let joined = tokio::select! {
        joined = &mut join => Some(joined),
        _ = wait_hangup(&mut ctl, &mut wanted_video) => None,
    };
    let (_rtc, _rtc_room, call, attachment) = match joined {
        Some(Ok(parts)) => parts,
        Some(Err(why)) => {
            super::note(&sink, &format!("call could not start: {why}"));
            emit("ended", json!({ "reason": "failed" }));
            return;
        }
        None => {
            // Hung up while joining: finish the join so a leave goes out,
            // or the peer keeps ringing for a call nobody is in.
            if let Ok(Ok((_, _, call, _))) = tokio::time::timeout(JOIN_FINISH, join).await {
                let _ = call.leave(Default::default()).await;
            }
            emit("ended", json!({ "reason": "hangup" }));
            return;
        }
    };

    // The rest of the attachment (key bridge, connection) lives to the end.
    let engine = Arc::new(attachment.media.engine);
    super::note(&sink, &format!("joined, media attached, encrypted room: {encrypted:?}"));
    let mut camera = if wanted_video {
        super::Dedicated::spawn("rtc-camera", super::video::run_camera(engine.clone(), sink.clone()))
    } else {
        None
    };
    let _media = Owned(tokio::spawn(run_media(engine.clone(), sink.clone(), call_id)));
    // Sound counters every 10 s while the call runs: measured, not guessed.
    let _counters = Owned({
        let sink = sink.clone();
        tokio::spawn(async move {
            use std::sync::atomic::Ordering::Relaxed;
            loop {
                tokio::time::sleep(Duration::from_secs(10)).await;
                super::note(
                    &sink,
                    &format!(
                        "sound: mic dropped {}, remote dropped {}, voice gaps {}, silence frames {}, sink underruns {}",
                        super::audio::MIC_DROPPED.load(Relaxed),
                        super::audio::VOICE_DROPPED.load(Relaxed),
                        super::audio::PLAY_GAPS.load(Relaxed),
                        super::audio::SILENCE_FRAMES.load(Relaxed),
                        super::audio::SINK_UNDERRUNS.load(Relaxed)
                    ),
                );
            }
        })
    });
    let mut status = call.subscribe_status();
    let mut last = "";
    let mut muted = WANT_MUTED.load(Ordering::Acquire);
    let mut hung_up = false;
    loop {
        let now = call.status();
        let name = state_name(&now);
        if name != last && !matches!(now, CallStatus::Ended { .. }) {
            if matches!(now, CallStatus::Connected { .. }) {
                CONNECTED.store(true, Ordering::Release);
                apply_mute().await;
            }
            super::note(&sink, &format!("state {name}"));
            emit(name, json!({ "muted": muted }));
        }
        last = name;
        if matches!(now, CallStatus::Ended { .. }) {
            break;
        }
        tokio::select! {
            c = ctl.recv() => match c {
                Some(Ctl::Mute(on)) => {
                    muted = on;
                    emit(last, json!({ "muted": muted }));
                }
                Some(Ctl::Video(on)) => {
                    if on && camera.as_ref().is_none_or(|task| task.is_finished()) {
                        super::note(&sink, "camera on");
                        camera = super::Dedicated::spawn("rtc-camera", super::video::run_camera(engine.clone(), sink.clone()));
                    } else if !on {
                        if camera.take().is_some() {
                            super::note(&sink, "camera off");
                        }
                        // Bounded: a hang up must not wait behind a stuck unpublish.
                        let _ = tokio::time::timeout(CAMERA_OFF_WAIT, super::video::unpublish_camera()).await;
                    }
                }
                Some(Ctl::Hangup) | None => { hung_up = true; break; }
            },
            _ = status.changed() => {}
        }
    }

    drop(_media);
    drop(_counters);
    drop(camera);
    super::video::forget_camera();
    crate::frames::clear_camera();
    *MIC.lock().await = None;
    let reason = match call.status() {
        CallStatus::Ended { reason } => end_name(&reason),
        _ => "hangup",
    };
    if hung_up && !matches!(call.status(), CallStatus::Ended { .. }) {
        let _ = call.leave(Default::default()).await;
    } else {
        tokio::time::sleep(LEAVE_GRACE).await;
    }
    super::note(&sink, &format!(
        "ended: {reason} ({:?}); since start: microphone frames dropped {}, remote frames dropped {}, playback gaps {}",
        call.status(),
        super::audio::MIC_DROPPED.load(std::sync::atomic::Ordering::Relaxed),
        super::audio::VOICE_DROPPED.load(std::sync::atomic::Ordering::Relaxed),
        super::audio::PLAY_GAPS.load(std::sync::atomic::Ordering::Relaxed)
    ));
    emit("ended", json!({ "reason": reason }));
}

/// Until a hang up; a camera switched meanwhile is remembered, a mute is
/// sent again by the front end once connected.
async fn wait_hangup(ctl: &mut mpsc::UnboundedReceiver<Ctl>, video: &mut bool) {
    while let Some(c) = ctl.recv().await {
        match c {
            Ctl::Hangup => return,
            Ctl::Video(on) => *video = on,
            Ctl::Mute(_) => {}
        }
    }
}

/// The published microphone, for mute.
static MIC: Mutex<Option<Arc<dyn LocalTrackHandle>>> = Mutex::const_new(None);

/// Microphone out, voices in, until aborted.
async fn run_media(engine: Arc<matrix_rtc_call_sdk::CallEngine>, sink: Arc<Sink>, call_id: u64) {
    let mut events = engine.subscribe_events();
    let mic = match engine.publish(PublishOptions::microphone()).await {
        Ok(mic) => mic,
        Err(e) => {
            super::note(&sink, &format!("microphone not published: {e}"));
            return;
        }
    };
    *MIC.lock().await = Some(mic.clone());
    // Published live: silent until connected, and as the user wants it after.
    apply_mute().await;

    let voices = Voices::default();
    // 100 ms of slack: a busy worker must delay frames, not drop them.
    let (mic_tx, mut mic_rx) = mpsc::channel::<Vec<i16>>(10);
    let opened = tokio::time::timeout(
        AUDIO_OPEN,
        tokio::task::spawn_blocking({
            let voices = voices.clone();
            move || CallAudio::start(voices, mic_tx)
        }),
    )
    .await;
    let _audio = match opened {
        Ok(Ok(Ok(audio))) => {
            super::note(&sink, "microphone published, sound open");
            audio
        }
        Ok(Ok(Err(e))) => {
            super::note(&sink, &format!("no call sound: {e}"));
            return;
        }
        _ => {
            super::note(&sink, "no call sound: the sound server did not answer");
            return;
        }
    };

    // Its own thread: the core's two workers also carry sync and timelines.
    let (feed_done, feed_stop) = tokio::sync::oneshot::channel::<()>();
    let feed_thread = std::thread::Builder::new().name("rtc-mic".into()).spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        rt.block_on(async move {
            let pump = async {
                while let Some(pcm) = mic_rx.recv().await {
                    let frame = AudioFrame { data: pcm, sample_rate: RATE, num_channels: 1, samples_per_channel: FRAME as u32 };
                    if mic.capture_audio(frame).await.is_err() {
                        break;
                    }
                }
            };
            tokio::select! { _ = pump => {}, _ = feed_stop => {} }
        });
    });
    if feed_thread.is_err() {
        super::note(&sink, "no thread for the microphone");
        return;
    }
    struct StopFeed(Option<tokio::sync::oneshot::Sender<()>>);
    impl Drop for StopFeed {
        fn drop(&mut self) {
            if let Some(stop) = self.0.take() {
                let _ = stop.send(());
            }
        }
    }
    let _feed = StopFeed(Some(feed_done));
    let mut players: Vec<super::Dedicated> = Vec::new();

    loop {
        match events.recv().await {
            Ok(CallEvent::StreamStarted { member_id, kind: MediaStreamKind::Microphone }) => {
                super::note(&sink, "remote voice started");
                let Some(mut frames) = engine
                    .remote_track(&member_id, MediaStreamKind::Microphone)
                    .and_then(|track| track.audio_frames())
                else {
                    continue;
                };
                let voices = voices.clone();
                let sink = sink.clone();
                players.extend(super::Dedicated::spawn("rtc-voice", async move {
                    let mut first = true;
                    while let Some(frame) = frames.next().await {
                        if first {
                            first = false;
                            super::note(
                                &sink,
                                &format!("remote voice: {} Hz, {} channel(s), {} samples", frame.sample_rate, frame.num_channels, frame.samples_per_channel),
                            );
                        }
                        if frame.sample_rate == RATE && frame.num_channels == 1 {
                            voices.push(&member_id, &frame.data);
                        }
                    }
                    voices.remove(&member_id);
                }));
            }
            Ok(CallEvent::StreamStopped { member_id, kind: MediaStreamKind::Microphone }) => {
                voices.remove(&member_id);
            }
            Ok(CallEvent::StreamStopped { kind: MediaStreamKind::Camera, .. }) => {
                super::note(&sink, "remote camera stopped");
                sink.emit(crate::protocol::event("rtc.remoteVideo", json!({ "on": false, "call": call_id })));
            }
            Ok(CallEvent::StreamStarted { member_id, kind: MediaStreamKind::Camera }) => {
                super::note(&sink, "remote camera started");
                // A remote picture starts paused until the host says it is shown.
                engine.set_constraints(
                    member_id.clone(),
                    MediaStreamKind::Camera,
                    MediaConstraints {
                        enabled: true,
                        visible: true,
                        detail: VideoDetail::Dimensions(Dimensions { width: 640, height: 640 }),
                    },
                );
                players.extend(super::Dedicated::spawn("rtc-video", super::video::play_remote(engine.clone(), member_id, sink.clone(), call_id)));
            }
            Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}

/// The token service is named by whoever holds the focus, possibly the peer:
/// https only, no redirects, bounded in time.
fn token_client() -> Option<reqwest_rtc::Client> {
    // The address in the answer is that service's word as well; without the rule nothing connects.
    let _ = matrix_rtc_livekit::session::SFU_ADDRESS_RULE.set(super::public_sfu);
    reqwest_rtc::Client::builder()
        .https_only(true)
        .redirect(reqwest_rtc::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .build()
        .ok()
}

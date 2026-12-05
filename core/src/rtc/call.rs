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
const AUDIO_OPEN: Duration = Duration::from_secs(5);

enum Ctl {
    Hangup,
    Mute(bool),
    Video(bool),
}

struct Active {
    ctl: mpsc::UnboundedSender<Ctl>,
    task: JoinHandle<()>,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::const_new(None);

pub async fn start(client: Client, sink: Arc<Sink>, room_id: &str, answer: bool, video: bool) -> Result<(), &'static str> {
    hangup().await;
    let room = super::ring::room_of(&client, room_id).ok_or(code::BAD_ROOM)?;
    let direct = room.is_direct().await.unwrap_or(false) && room.active_members_count() <= 2;
    if !direct {
        return Err(code::NOT_DIRECT);
    }
    // A call already running is joined, never rung again.
    let answer = answer || room.has_active_room_call();
    let (ctl, rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(run(client, sink, room, answer, video, rx));
    *ACTIVE.lock().await = Some(Active { ctl, task });
    Ok(())
}

pub async fn hangup() {
    let Some(active) = ACTIVE.lock().await.take() else { return };
    let _ = active.ctl.send(Ctl::Hangup);
    let mut task = active.task;
    if tokio::time::timeout(HANGUP_WAIT, &mut task).await.is_err() {
        task.abort();
    }
}

pub async fn video(on: bool) -> Result<(), &'static str> {
    let guard = ACTIVE.lock().await;
    let active = guard.as_ref().ok_or(code::NO_CALL)?;
    active.ctl.send(Ctl::Video(on)).map_err(|_| code::NO_CALL)
}

pub async fn mute(muted: bool) -> Result<(), &'static str> {
    let guard = ACTIVE.lock().await;
    let active = guard.as_ref().ok_or(code::NO_CALL)?;
    active.ctl.send(Ctl::Mute(muted)).map_err(|_| code::NO_CALL)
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

async fn run(client: Client, sink: Arc<Sink>, room: Room, answer: bool, video: bool, mut ctl: mpsc::UnboundedReceiver<Ctl>) {
    let room_id = room.room_id().to_string();
    let encrypted = room.latest_encryption_state().await.map(|s| s.is_encrypted()).unwrap_or(false);
    let emit = |state: &str, extra: Value| {
        let mut data = json!({ "roomId": room_id, "state": state, "encrypted": encrypted });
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
            http: None,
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
    let (_rtc, _rtc_room, call, attachment) = tokio::select! {
        joined = join => match joined {
            Ok(parts) => parts,
            Err(why) => {
                super::note(&sink, &format!("call could not start: {why}"));
                emit("ended", json!({ "reason": "failed" }));
                return;
            }
        },
        _ = wait_hangup(&mut ctl, &mut wanted_video) => {
            emit("ended", json!({ "reason": "hangup" }));
            return;
        }
    };

    // The rest of the attachment (key bridge, connection) lives to the end.
    let engine = Arc::new(attachment.media.engine);
    super::note(&sink, &format!("joined, media attached, encrypted room: {encrypted}"));
    let mut camera = if wanted_video {
        super::Dedicated::spawn("rtc-camera", super::video::run_camera(engine.clone(), sink.clone()))
    } else {
        None
    };
    let media = tokio::spawn(run_media(engine.clone(), sink.clone()));
    // Sound counters every 10 s while the call runs: measured, not guessed.
    let counters = {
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
    };
    let mut status = call.subscribe_status();
    let mut last = "";
    let mut muted = false;
    let mut hung_up = false;
    loop {
        let now = call.status();
        let name = state_name(&now);
        if name != last && !matches!(now, CallStatus::Ended { .. }) {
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
                    if let Some(mic) = MIC.lock().await.as_ref() {
                        let _ = mic.set_muted(on);
                    }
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
                        super::video::unpublish_camera().await;
                    }
                }
                Some(Ctl::Hangup) | None => { hung_up = true; break; }
            },
            _ = status.changed() => {}
        }
    }

    media.abort();
    counters.abort();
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
async fn run_media(engine: Arc<matrix_rtc_call_sdk::CallEngine>, sink: Arc<Sink>) {
    let mut events = engine.subscribe_events();
    let mic = match engine.publish(PublishOptions::microphone()).await {
        Ok(mic) => mic,
        Err(e) => {
            super::note(&sink, &format!("microphone not published: {e}"));
            return;
        }
    };
    *MIC.lock().await = Some(mic.clone());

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
                sink.emit(crate::protocol::event("rtc.remoteVideo", json!({ "on": false })));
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
                players.extend(super::Dedicated::spawn("rtc-video", super::video::play_remote(engine.clone(), member_id, sink.clone())));
            }
            Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
        }
    }
}

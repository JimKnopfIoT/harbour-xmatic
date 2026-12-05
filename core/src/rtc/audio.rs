//! The native call's sound: one thread, two PulseAudio streams, AEC3 between
//! them. 10 ms frames on both taps; the playback tap is what enters the sink.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use libpulse_binding as pulse;
use livekit::webrtc::native::apm::AudioProcessingModule;
use pulse::context::{Context, FlagSet as ContextFlags, State as ContextState};
use pulse::def::BufferAttr;
use pulse::mainloop::standard::{IterateResult, Mainloop};
use pulse::proplist::Proplist;
use pulse::sample::{Format, Spec};
use pulse::stream::{FlagSet as StreamFlags, Latency, PeekResult, SeekMode, State as StreamState, Stream};
use tokio::sync::mpsc;

pub const RATE: u32 = 48_000;
/// One 10 ms frame, mono.
pub const FRAME: usize = (RATE / 100) as usize;
const FRAME_BYTES: u32 = (FRAME * 2) as u32;
/// Per voice: playback starts once this much is queued, and again after a gap.
const PRIME_FRAMES: usize = 6;
/// Per voice: beyond this the oldest go, down to the prime level.
const VOICE_MAX_FRAMES: usize = 20;
/// The sound server's target fill (tlength): the J2's HAL works in 20 ms blocks
/// and more, 40 ms ran dry. Silence only below a third of it.
const PLAY_TARGET_FRAMES: usize = 12;
/// The router finds the call's streams by this name (callaudiorouter.cpp).
const STREAM_NAME: &str = "xmatic call";

/// Microphone frames the call could not take in time, since start.
pub static MIC_DROPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Remote frames dropped for being too late, and gaps filled with silence.
pub static VOICE_DROPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static PLAY_GAPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Silence frames written to keep the sink fed, and the sound server's own underruns.
pub static SILENCE_FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static SINK_UNDERRUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Back to this many frames when a voice overflows: trims, does not jump.
const TRIM_TO_FRAMES: usize = 10;

#[derive(Default)]
struct Voice {
    queue: VecDeque<i16>,
    /// Enough queued to play through the network's jitter.
    primed: bool,
}

/// Remote voices waiting to be mixed, by track.
#[derive(Clone, Default)]
pub struct Voices(Arc<Mutex<HashMap<String, Voice>>>);

impl Voices {
    pub fn push(&self, track: &str, pcm: &[i16]) {
        let mut voices = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let voice = voices.entry(track.to_owned()).or_default();
        voice.queue.extend(pcm.iter().copied());
        if voice.queue.len() > VOICE_MAX_FRAMES * FRAME {
            let excess = voice.queue.len() - TRIM_TO_FRAMES * FRAME;
            voice.queue.drain(..excess);
            VOICE_DROPPED.fetch_add((excess / FRAME) as u64, Ordering::Relaxed);
        }
        if !voice.primed && voice.queue.len() >= PRIME_FRAMES * FRAME {
            voice.primed = true;
        }
    }

    pub fn remove(&self, track: &str) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).remove(track);
    }

    /// Whether some voice can give a frame now.
    fn ready(&self) -> bool {
        let voices = self.0.lock().unwrap_or_else(|p| p.into_inner());
        voices.values().any(|v| v.primed && v.queue.len() >= FRAME)
    }

    /// One frame of every playing voice summed; a voice that ran dry primes again.
    fn mix(&self, out: &mut [i16]) {
        let mut acc = [0i32; FRAME];
        let mut voices = self.0.lock().unwrap_or_else(|p| p.into_inner());
        for voice in voices.values_mut() {
            if !voice.primed {
                continue;
            }
            if voice.queue.len() < FRAME {
                voice.primed = false;
                PLAY_GAPS.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            for (slot, sample) in acc.iter_mut().zip(voice.queue.drain(..FRAME)) {
                *slot += i32::from(sample);
            }
        }
        for (o, a) in out.iter_mut().zip(acc.iter()) {
            *o = (*a).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        }
    }
}

/// Runs until dropped.
pub struct CallAudio {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for CallAudio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl CallAudio {
    /// Microphone frames, echo cancelled, go to `mic`; a full queue drops.
    pub fn start(voices: Voices, mic: mpsc::Sender<Vec<i16>>) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("rtc-audio".into())
            .spawn({
                let stop = stop.clone();
                move || run(voices, mic, stop, ready_tx)
            })
            .map_err(|e| format!("no audio thread: {e}"))?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self { stop, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err("audio thread ended".to_owned()),
        }
    }
}

fn proplist() -> Result<Proplist, String> {
    let mut props = Proplist::new().ok_or("no proplist")?;
    props.set_str("application.name", STREAM_NAME).map_err(|_| "proplist")?;
    // The call's role passes the muted "x-maemo" stream-restore entry.
    props.set_str("media.role", "phone").map_err(|_| "proplist")?;
    Ok(props)
}

fn wait_until(mainloop: &mut Mainloop, mut done: impl FnMut() -> Result<bool, String>) -> Result<(), String> {
    for _ in 0..2000 {
        if let IterateResult::Quit(_) | IterateResult::Err(_) = mainloop.iterate(true) {
            return Err("mainloop ended".to_owned());
        }
        if done()? {
            return Ok(());
        }
    }
    Err("sound server did not answer".to_owned())
}

fn latency_ms(stream: &Stream) -> i32 {
    match stream.get_latency() {
        Ok(Latency::Positive(us)) => (us.0 / 1000) as i32,
        _ => 0,
    }
}

fn run(
    voices: Voices,
    mic: mpsc::Sender<Vec<i16>>,
    stop: Arc<AtomicBool>,
    ready: std::sync::mpsc::Sender<Result<(), String>>,
) {
    let setup = || -> Result<(Mainloop, Context, Stream, Stream), String> {
        let mut mainloop = Mainloop::new().ok_or("no mainloop")?;
        let mut props = proplist()?;
        let mut context = Context::new_with_proplist(&mainloop, STREAM_NAME, &props).ok_or("no context")?;
        context.connect(None, ContextFlags::NOFLAGS, None).map_err(|e| format!("connect: {e}"))?;
        wait_until(&mut mainloop, || match context.get_state() {
            ContextState::Ready => Ok(true),
            ContextState::Failed | ContextState::Terminated => Err("sound server refused".to_owned()),
            _ => Ok(false),
        })?;

        let spec = Spec { format: Format::S16le, channels: 1, rate: RATE };
        let mut record = Stream::new_with_proplist(&mut context, STREAM_NAME, &spec, None, &mut props)
            .ok_or("no record stream")?;
        let mut playback = Stream::new_with_proplist(&mut context, STREAM_NAME, &spec, None, &mut props)
            .ok_or("no playback stream")?;
        let flags = StreamFlags::ADJUST_LATENCY | StreamFlags::AUTO_TIMING_UPDATE | StreamFlags::INTERPOLATE_TIMING;
        let record_attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: FRAME_BYTES,
        };
        let playback_attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: FRAME_BYTES * PLAY_TARGET_FRAMES as u32,
            prebuf: FRAME_BYTES,
            minreq: FRAME_BYTES,
            fragsize: u32::MAX,
        };
        record.connect_record(None, Some(&record_attr), flags).map_err(|e| format!("record: {e}"))?;
        playback
            .connect_playback(None, Some(&playback_attr), flags, None, None)
            .map_err(|e| format!("playback: {e}"))?;
        wait_until(&mut mainloop, || {
            for stream in [&record, &playback] {
                match stream.get_state() {
                    StreamState::Failed | StreamState::Terminated => return Err("stream refused".to_owned()),
                    StreamState::Ready => {}
                    _ => return Ok(false),
                }
            }
            Ok(true)
        })?;
        playback.set_underflow_callback(Some(Box::new(|| {
            SINK_UNDERRUNS.fetch_add(1, Ordering::Relaxed);
        })));
        Ok((mainloop, context, record, playback))
    };

    let (mut mainloop, mut context, mut record, mut playback) = match setup() {
        Ok(parts) => {
            let _ = ready.send(Ok(()));
            parts
        }
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };

    let mut apm = AudioProcessingModule::new(true, true, true, true);
    let mut captured: Vec<i16> = Vec::with_capacity(FRAME * 4);
    let mut played = [0i16; FRAME];
    let mut rounds: u32 = 0;

    while !stop.load(Ordering::Acquire) {
        if let IterateResult::Quit(_) | IterateResult::Err(_) = mainloop.iterate(true) {
            break;
        }
        if matches!(record.get_state(), StreamState::Failed | StreamState::Terminated)
            || matches!(playback.get_state(), StreamState::Failed | StreamState::Terminated)
        {
            break;
        }

        // Playback first: the far end's frame reaches the canceller before the mic's.
        // A voice plays when it has a frame; silence goes in only to keep the
        // sink from running dry, never ahead of a frame that is on its way.
        while let Some(writable) = playback.writable_size().filter(|w| *w >= FRAME_BYTES as usize) {
            let buffered = (PLAY_TARGET_FRAMES * FRAME * 2).saturating_sub(writable);
            if voices.ready() {
                voices.mix(&mut played);
            } else if buffered < (PLAY_TARGET_FRAMES / 3) * FRAME * 2 {
                played = [0i16; FRAME];
                SILENCE_FRAMES.fetch_add(1, Ordering::Relaxed);
            } else {
                break;
            }
            let mut reverse = played;
            let _ = apm.process_reverse_stream(&mut reverse, RATE as i32, 1);
            let bytes: Vec<u8> = played.iter().flat_map(|s| s.to_le_bytes()).collect();
            if playback.write(&bytes, None, 0, SeekMode::Relative).is_err() {
                break;
            }
        }

        while record.readable_size().unwrap_or(0) > 0 {
            match record.peek() {
                Ok(PeekResult::Data(data)) => {
                    captured.extend(data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
                    let _ = record.discard();
                }
                Ok(PeekResult::Hole(_)) => {
                    let _ = record.discard();
                }
                Ok(PeekResult::Empty) | Err(_) => break,
            }
        }
        while captured.len() >= FRAME {
            let mut frame: Vec<i16> = captured.drain(..FRAME).collect();
            let _ = apm.process_stream(&mut frame, RATE as i32, 1);
            if mic.try_send(frame).is_err() {
                MIC_DROPPED.fetch_add(1, Ordering::Relaxed);
            }
        }

        rounds = rounds.wrapping_add(1);
        if rounds % 100 == 0 {
            let _ = apm.set_stream_delay_ms(latency_ms(&record) + latency_ms(&playback));
        }
    }

    let _ = record.disconnect();
    let _ = playback.disconnect();
    context.disconnect();
}

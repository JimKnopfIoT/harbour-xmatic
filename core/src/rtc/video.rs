//! A native call's pictures: camera frames from the front end out, the other
//! side's back to it, both as tight I420. Video off never ends the call.

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use livekit::webrtc::native::yuv_helper;
use matrix_rtc_call_sdk::CallEngine;
use matrix_rtc_transport::{
    I420Buffer, LocalTrackHandle, MediaStreamKind, PublishOptions, VideoFrame, VideoRotation,
    VideoSourceConfig,
};

use crate::frames::{self, RawFrame};
use crate::runtime::Sink;

/// The camera's first frame; without one the call stays voice.
const FIRST_FRAME: Duration = Duration::from_secs(8);
/// Every n-th frame also goes back as the self view.
const SELF_EVERY: u32 = 2;

fn rotation_of(degrees: u32) -> VideoRotation {
    match degrees {
        90 => VideoRotation::Deg90,
        180 => VideoRotation::Deg180,
        270 => VideoRotation::Deg270,
        _ => VideoRotation::Deg0,
    }
}

/// Any accepted layout to tight I420; None where refused.
fn to_i420(frame: &RawFrame) -> Option<I420Buffer> {
    let (w, h) = (frame.width, frame.height);
    if frames::expected_len(frame.format, w, h) != Some(frame.data.len()) {
        return None;
    }
    let luma = (w * h) as usize;
    let chroma = luma / 4;
    let mut y = vec![0u8; luma];
    let mut u = vec![0u8; chroma];
    let mut v = vec![0u8; chroma];
    match frame.format {
        frames::FORMAT_I420 => {
            y.copy_from_slice(&frame.data[..luma]);
            u.copy_from_slice(&frame.data[luma..luma + chroma]);
            v.copy_from_slice(&frame.data[luma + chroma..]);
        }
        frames::FORMAT_NV12 | frames::FORMAT_NV21 => {
            let (src_y, src_uv) = frame.data.split_at(luma);
            // NV21 is NV12 with the chroma pair swapped.
            let (du, dv) = if frame.format == frames::FORMAT_NV12 { (&mut u, &mut v) } else { (&mut v, &mut u) };
            yuv_helper::nv12_to_i420(src_y, w, src_uv, w, &mut y, w, du, w / 2, dv, w / 2, w as i32, h as i32);
        }
        frames::FORMAT_BGRX => {
            // libyuv's ARGB is B, G, R, A in memory: Qt's RGB32 on a little-endian device.
            yuv_helper::argb_to_i420(&frame.data, w * 4, &mut y, w, &mut u, w / 2, &mut v, w / 2, w as i32, h as i32);
        }
        _ => return None,
    }
    Some(I420Buffer { width: w, height: h, data_y: y, stride_y: w, data_u: u, stride_u: w / 2, data_v: v, stride_v: w / 2 })
}

/// One plane turned clockwise by `degrees`; returns the new width.
fn rotate_plane(src: &[u8], w: usize, h: usize, degrees: u32, out: &mut Vec<u8>) -> usize {
    match degrees {
        90 => {
            for x in 0..w {
                for y in (0..h).rev() {
                    out.push(src[y * w + x]);
                }
            }
            h
        }
        180 => {
            out.extend(src[..w * h].iter().rev());
            w
        }
        270 => {
            for x in (0..w).rev() {
                for y in 0..h {
                    out.push(src[y * w + x]);
                }
            }
            h
        }
        _ => {
            out.extend_from_slice(&src[..w * h]);
            w
        }
    }
}

/// Tight I420 turned upright for a view that does not rotate.
fn upright(i420: &[u8], w: u32, h: u32, degrees: u32) -> (Vec<u8>, u32, u32) {
    let (w, h) = (w as usize, h as usize);
    let luma = w * h;
    let mut out = Vec::with_capacity(i420.len());
    let nw = rotate_plane(&i420[..luma], w, h, degrees, &mut out);
    rotate_plane(&i420[luma..luma + luma / 4], w / 2, h / 2, degrees, &mut out);
    rotate_plane(&i420[luma + luma / 4..], w / 2, h / 2, degrees, &mut out);
    let nh = luma / nw;
    (out, nw as u32, nh as u32)
}

/// To the front end, upright.
fn show(kind: u32, i420: &[u8], w: u32, h: u32, degrees: u32) {
    if degrees == 0 {
        frames::deliver(kind, w, h, 0, i420);
    } else {
        let (turned, nw, nh) = upright(i420, w, h, degrees);
        frames::deliver(kind, nw, nh, 0, &turned);
    }
}

/// Tight I420, cut to even sides: a decoder may hand out an odd one.
fn tight(buffer: &I420Buffer) -> Option<Vec<u8>> {
    let (w, h) = (buffer.width as usize & !1, buffer.height as usize & !1);
    if w == 0 || h == 0 {
        return None;
    }
    let mut out = Vec::with_capacity(w * h * 3 / 2);
    let planes = [
        (&buffer.data_y, buffer.stride_y as usize, w, h),
        (&buffer.data_u, buffer.stride_u as usize, w / 2, h / 2),
        (&buffer.data_v, buffer.stride_v as usize, w / 2, h / 2),
    ];
    for (data, stride, pw, ph) in planes {
        for row in 0..ph {
            out.extend_from_slice(data.get(row * stride..row * stride + pw)?);
        }
    }
    Some(out)
}

/// The published camera, so that "camera off" can withdraw it.
static PUBLISHED: tokio::sync::Mutex<Option<Arc<dyn LocalTrackHandle>>> = tokio::sync::Mutex::const_new(None);

/// Withdraws the camera from the call; the other side sees it stop.
pub async fn unpublish_camera() {
    frames::clear_camera();
    if let Some(camera) = PUBLISHED.lock().await.take() {
        let _ = camera.unpublish().await;
    }
}

/// At the call's end: the publication ends with it.
pub fn forget_camera() {
    frames::clear_camera();
    if let Ok(mut published) = PUBLISHED.try_lock() {
        published.take();
    }
}

/// Publishes the camera once a frame arrived, then feeds it until aborted.
pub async fn run_camera(engine: Arc<CallEngine>, sink: Arc<Sink>) {
    frames::clear_camera();
    let Ok(first) = tokio::time::timeout(FIRST_FRAME, frames::next_camera()).await else {
        super::note(&sink, "camera: no frame, the call stays voice");
        return;
    };
    let config = VideoSourceConfig { width: first.width, height: first.height };
    let mut options = PublishOptions::camera(config);
    // One layer: a phone's encoder has no time for three.
    options.simulcast = false;
    let camera = match engine.publish(options).await {
        Ok(camera) => camera,
        Err(e) => {
            super::note(&sink, &format!("camera not published: {e}"));
            return;
        }
    };
    super::note(&sink, &format!("camera published, {}x{}", first.width, first.height));
    *PUBLISHED.lock().await = Some(camera.clone());
    let mut frame = first;
    let mut count: u32 = 0;
    let started = std::time::Instant::now();
    loop {
        if let Some(buffer) = to_i420(&frame) {
            count = count.wrapping_add(1);
            if count % SELF_EVERY == 0 {
                if let Some(bytes) = tight(&buffer) {
                    show(frames::KIND_SELF, &bytes, buffer.width & !1, buffer.height & !1, frame.rotation);
                }
            }
            let video = VideoFrame {
                buffer,
                rotation: rotation_of(frame.rotation),
                timestamp_us: started.elapsed().as_micros() as i64,
            };
            if camera.capture_video(video).is_err() {
                super::note(&sink, "camera publication gone");
                return;
            }
        }
        frame = frames::next_camera().await;
    }
}

/// The track may follow its own start event by a moment.
const TRACK_WAIT: Duration = Duration::from_secs(3);

/// The other side's camera to the front end, until its stream ends.
pub async fn play_remote(engine: Arc<CallEngine>, member_id: String, sink: Arc<Sink>) {
    let deadline = tokio::time::Instant::now() + TRACK_WAIT;
    let (track, mut stream) = loop {
        if let Some(track) = engine.remote_track(&member_id, MediaStreamKind::Camera) {
            if let Some(stream) = track.video_frames() {
                break (track, stream);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            // Our own camera is announced the same way and has no remote track.
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    super::note(&sink, "remote camera: reading");
    sink.emit(crate::protocol::event("rtc.remoteVideo", serde_json::json!({ "on": true })));
    // Until the first frame: arriving, decoding, or neither.
    let probe = {
        let sink = sink.clone();
        let track = track.clone();
        tokio::spawn(async move {
            for _ in 0..6 {
                tokio::time::sleep(Duration::from_secs(3)).await;
                match track.receive_stats().await {
                    Some(stats) => super::note(
                        &sink,
                        &format!(
                            "remote camera: {} packets, {} bytes, {} decoded, {} dropped, codec {:?}",
                            stats.packets_received, stats.bytes_received, stats.frames_decoded, stats.frames_dropped, stats.codec
                        ),
                    ),
                    None => super::note(&sink, "remote camera: no receive report yet"),
                }
            }
        })
    };
    let mut first = true;
    while let Some(frame) = stream.next().await {
        if first {
            first = false;
            probe.abort();
            super::note(
                &sink,
                &format!("remote camera: first frame {}x{}, {:?}", frame.buffer.width, frame.buffer.height, frame.rotation),
            );
        }
        let degrees = match frame.rotation {
            VideoRotation::Deg0 => 0,
            VideoRotation::Deg90 => 90,
            VideoRotation::Deg180 => 180,
            VideoRotation::Deg270 => 270,
        };
        if let Some(bytes) = tight(&frame.buffer) {
            show(frames::KIND_REMOTE, &bytes, frame.buffer.width & !1, frame.buffer.height & !1, degrees);
        }
    }
    probe.abort();
    super::note(&sink, "remote camera: stream ended");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_reach_i420_with_their_chroma_in_place() {
        // 2x2: one chroma sample per plane.
        let nv21 = RawFrame { data: vec![1, 2, 3, 4, 9, 7], width: 2, height: 2, format: frames::FORMAT_NV21, rotation: 0 };
        let buffer = to_i420(&nv21).expect("converted");
        assert_eq!(buffer.data_y, vec![1, 2, 3, 4]);
        assert_eq!((buffer.data_u[0], buffer.data_v[0]), (7, 9), "NV21 carries V first");
        let packed = tight(&buffer).expect("packed");
        assert_eq!(packed, vec![1, 2, 3, 4, 7, 9]);
        // 2x2 luma turned a quarter clockwise: 1 2 / 3 4 becomes 3 1 / 4 2.
        let (turned, w, h) = upright(&[1, 2, 3, 4, 5, 6], 2, 2, 90);
        assert_eq!((w, h), (2, 2));
        assert_eq!(&turned[..4], &[3, 1, 4, 2]);
        let short = RawFrame { data: vec![0; 5], width: 2, height: 2, format: frames::FORMAT_I420, rotation: 0 };
        assert!(to_i420(&short).is_none());
    }
}

//! The one raw channel beside the JSON: video frames, both ways. Latest frame
//! wins in each direction; control stays in commands and events.

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, RwLock};

use tokio::sync::Notify;

/// What a frame is, as `kind` names it on the ABI.
pub const KIND_CAMERA: u32 = 0;
pub const KIND_REMOTE: u32 = 1;
pub const KIND_SELF: u32 = 2;

/// Byte layouts, as `format` names them on the ABI. Out is always I420.
pub const FORMAT_I420: u32 = 0;
pub const FORMAT_NV12: u32 = 1;
pub const FORMAT_NV21: u32 = 2;
/// 32-bit little-endian B, G, R, x: Qt's RGB32.
pub const FORMAT_BGRX: u32 = 3;

/// Larger frames are refused at the door.
pub const MAX_SIDE: u32 = 1920;

pub type FrameCallback =
    extern "C" fn(*mut c_void, u32, *const u8, usize, u32, u32, u32, u32);

/// One camera frame as it arrived, copied.
pub struct RawFrame {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    /// Clockwise degrees to show it upright: 0, 90, 180, 270.
    pub rotation: u32,
}

/// The byte count `format` needs at this size; None where refused.
pub fn expected_len(format: u32, width: u32, height: u32) -> Option<usize> {
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || width % 2 != 0 || height % 2 != 0 {
        return None;
    }
    let pixels = width as usize * height as usize;
    match format {
        FORMAT_I420 | FORMAT_NV12 | FORMAT_NV21 => Some(pixels * 3 / 2),
        FORMAT_BGRX => Some(pixels * 4),
        _ => None,
    }
}

static CAMERA: Mutex<Option<RawFrame>> = Mutex::new(None);
static CAMERA_READY: Notify = Notify::const_new();

/// From the ABI: checked, copied, replaces any frame not yet taken.
pub fn push_camera(frame: RawFrame) -> bool {
    if expected_len(frame.format, frame.width, frame.height) != Some(frame.data.len())
        || !matches!(frame.rotation, 0 | 90 | 180 | 270)
    {
        return false;
    }
    *CAMERA.lock().unwrap_or_else(|p| p.into_inner()) = Some(frame);
    CAMERA_READY.notify_one();
    true
}

/// The newest camera frame, waiting for one.
pub async fn next_camera() -> RawFrame {
    loop {
        if let Some(frame) = CAMERA.lock().unwrap_or_else(|p| p.into_inner()).take() {
            return frame;
        }
        CAMERA_READY.notified().await;
    }
}

/// Drops what a finished call left behind.
pub fn clear_camera() {
    CAMERA.lock().unwrap_or_else(|p| p.into_inner()).take();
}

struct Slot {
    func: Option<FrameCallback>,
    user_data: *mut c_void,
}

// The pointer is the front end's and only handed back to it.
unsafe impl Send for Slot {}
unsafe impl Sync for Slot {}

static OUT: RwLock<Slot> = RwLock::new(Slot { func: None, user_data: std::ptr::null_mut() });

/// Returns once no delivery to the previous callback runs.
pub fn set_callback(func: Option<FrameCallback>, user_data: *mut c_void) {
    let mut slot = OUT.write().unwrap_or_else(|p| p.into_inner());
    slot.func = func;
    slot.user_data = user_data;
}

/// Tightly packed I420 to the front end; the pointer lives for the call only.
pub fn deliver(kind: u32, width: u32, height: u32, rotation: u32, i420: &[u8]) {
    if expected_len(FORMAT_I420, width, height) != Some(i420.len()) {
        return;
    }
    let slot = OUT.read().unwrap_or_else(|p| p.into_inner());
    let Some(func) = slot.func else { return };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        func(slot.user_data, kind, i420.as_ptr(), i420.len(), width, height, FORMAT_I420, rotation)
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_checked_before_anything_is_kept() {
        assert_eq!(expected_len(FORMAT_I420, 640, 480), Some(640 * 480 * 3 / 2));
        assert_eq!(expected_len(FORMAT_BGRX, 4, 2), Some(32));
        assert_eq!(expected_len(FORMAT_NV21, 641, 480), None, "odd sizes have no chroma grid");
        assert_eq!(expected_len(FORMAT_I420, 4000, 480), None, "too large");
        assert_eq!(expected_len(9, 640, 480), None, "unknown layout");
        let bad = RawFrame { data: vec![0; 10], width: 640, height: 480, format: FORMAT_I420, rotation: 0 };
        assert!(!push_camera(bad), "a short buffer is refused");
        let turned = RawFrame { data: vec![0; 6], width: 2, height: 2, format: FORMAT_I420, rotation: 45 };
        assert!(!push_camera(turned), "only quarter turns");
    }
}

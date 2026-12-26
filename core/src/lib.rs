//! xmatic-core behind a tiny C ABI: six functions, JSON in, JSON out.
//! Everything else is a message type, not a symbol - see `protocol.rs`.

// The dispatcher's futures nest deeply — every command arm contributes its own
// future to one enum — which overruns the default limit while computing layout.
#![recursion_limit = "512"]

mod bans;
mod call;
mod compose;
mod devices;
mod drafts;
mod frames;
mod directory;
mod gate;
mod identityreset;
mod inviteblock;
mod invitation;
mod leftrooms;
mod join;
mod linkpreview;
mod location;
mod login;
mod media;
mod members;
mod mention;
mod netwatch;
mod profile;
mod push;
mod qrlogin;
mod pushrules;
mod poll;
mod roomsettings;
mod private;
mod protocol;
mod markup;
mod recovery;
mod replaced;
mod report;
mod roomadmin;
mod roomcount;
mod roomkeys;
mod roomlist;
mod rtc;
mod runtime;
mod sdklog;
mod search;
mod sendqueue;
mod serverblock;
mod session;
mod storehealth;
mod text;
mod timeline;
mod verification;

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Arc;

use serde::Deserialize;
use tokio::sync::mpsc;

use crate::protocol::{reply_error, Command};
use crate::runtime::Sink;

/// Opaque handle owned by the front end.
pub struct XmCore {
    /// Kept alive for as long as the core exists; dropping it stops all tasks.
    runtime: tokio::runtime::Runtime,
    commands: mpsc::UnboundedSender<Command>,
    sink: Arc<Sink>,
}

#[derive(Deserialize)]
struct CoreConfig {
    /// Directory the core may write to. Everything it persists lives below it.
    #[serde(rename = "dataDir")]
    data_dir: PathBuf,

    /// Directory for data that may be thrown away at any time.
    #[serde(rename = "cacheDir")]
    cache_dir: PathBuf,

    /// Base64 of the 32-byte store key. Absent where the secrets store is
    /// unavailable; never logged, wiped after decoding.
    #[serde(rename = "storeKey", default)]
    store_key: Option<String>,
}

/// Hands out a heap-allocated C string, or NULL. Every pointer crossing the
/// ABI comes from here, so `xm_string_free` always releases it.
fn into_c_string(value: String) -> *mut c_char {
    match CString::new(value) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// Reads a borrowed UTF-8 string from the ABI.
/// # Safety: `pointer` must be NULL or a valid NUL-terminated string.
unsafe fn borrow_str<'a>(pointer: *const c_char) -> Option<&'a str> {
    if pointer.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(pointer) }.to_str().ok()
}

/// Version of the core. The caller owns the string and releases it with
/// `xm_string_free`; NULL where it could not be produced.
#[no_mangle]
pub extern "C" fn xm_version() -> *mut c_char {
    catch_unwind(AssertUnwindSafe(|| {
        into_c_string(format!("xmatic-core {}", env!("CARGO_PKG_VERSION")))
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// Creates a core instance from a config object with a `dataDir`. NULL on a
/// bad config. # Safety: valid NUL-terminated UTF-8; free with `xm_core_free`.
#[no_mangle]
pub unsafe extern "C" fn xm_core_new(config_json: *const c_char) -> *mut XmCore {
    let result = catch_unwind(AssertUnwindSafe(|| {
        // Before any TLS in either process.
        push::install_crypto_provider();
        let raw = unsafe { borrow_str(config_json) }?;
        let mut config: CoreConfig = serde_json::from_str(raw).ok()?;

        let paths = session::Paths::new(&config.data_dir, &config.cache_dir);
        paths.prepare().ok()?;

        let store_key = config
            .store_key
            .take()
            .and_then(|mut encoded| {
                let key = session::decode_key(&encoded);
                // The base64 copy is as much the key as the key itself.
                use zeroize::Zeroize;
                encoded.zeroize();
                key
            });

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("xmatic")
            .build()
            .ok()?;

        let sink = Arc::new(Sink::new());
        sdklog::install(sink.clone());
        netwatch::start(sink.clone());
        let commands = runtime::spawn(&runtime, paths, store_key, sink.clone());

        Some(Box::into_raw(Box::new(XmCore {
            runtime,
            commands,
            sink,
        })))
    }));

    result.ok().flatten().unwrap_or(std::ptr::null_mut())
}

/// Registers the callback for every reply and event. It runs on a worker
/// thread, and the string it is handed is only valid for that call. Returns
/// once no call to the previous callback is running.
#[no_mangle]
pub unsafe extern "C" fn xm_core_set_callback(
    core: *mut XmCore,
    callback: Option<extern "C" fn(*mut c_void, *const c_char)>,
    user_data: *mut c_void,
) {
    if core.is_null() {
        return;
    }
    let core = unsafe { &*core };
    core.sink.set_callback(callback, user_data);
}

/// Queues a command and returns at once; the reply arrives through the
/// callback. # Safety: a handle from `xm_core_new`, valid UTF-8.
#[no_mangle]
pub unsafe extern "C" fn xm_core_send(core: *mut XmCore, command_json: *const c_char) {
    if core.is_null() {
        return;
    }
    let core = unsafe { &*core };

    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(raw) = (unsafe { borrow_str(command_json) }) else {
            core.sink.emit(reply_error(0, "command was not valid UTF-8"));
            return;
        };

        // The id is parsed separately so a malformed command still gets the right id.
        // Into a struct holding only that: a `Value` would copy a password unwiped.
        #[derive(serde::Deserialize)]
        struct CommandId {
            #[serde(default)]
            id: u64,
        }
        let id = serde_json::from_str::<CommandId>(raw)
            .map(|command| command.id)
            .unwrap_or(0);

        match serde_json::from_str::<Command>(raw) {
            Ok(command) => {
                if core.commands.send(command).is_err() {
                    core.sink.emit(reply_error(id, "core is shutting down"));
                }
            }
            Err(error) => {
                core.sink
                    .emit(reply_error(id, format!("command not understood: {error}")));
            }
        }
    }));
}

/// Hands one camera frame to a running MatrixRTC call: `format` and `rotation`
/// as in core/src/frames.rs. Copied before it returns; refused when malformed.
/// # Safety: a handle from `xm_core_new`; `data` valid for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn xm_core_push_frame(
    core: *mut XmCore,
    kind: u32,
    data: *const u8,
    len: usize,
    width: u32,
    height: u32,
    format: u32,
    rotation: u32,
) {
    if core.is_null() || data.is_null() || kind != frames::KIND_CAMERA {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if frames::expected_len(format, width, height) != Some(len) {
            return;
        }
        let bytes = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();
        frames::push_camera(frames::RawFrame { data: bytes, width, height, format, rotation });
    }));
}

/// Registers the callback for decoded frames: `kind` remote or self, always
/// tightly packed I420, valid for that call only. Waits out running calls.
/// # Safety: a handle from `xm_core_new`.
#[no_mangle]
pub unsafe extern "C" fn xm_core_set_frame_callback(
    core: *mut XmCore,
    callback: Option<extern "C" fn(*mut c_void, u32, *const u8, usize, u32, u32, u32, u32)>,
    user_data: *mut c_void,
) {
    if core.is_null() {
        return;
    }
    frames::set_callback(callback, user_data);
}

/// Releases the core and stops its runtime.
/// # Safety: a handle from `xm_core_new`, not used afterwards.
#[no_mangle]
pub unsafe extern "C" fn xm_core_free(core: *mut XmCore) {
    if core.is_null() {
        return;
    }
    let core = unsafe { Box::from_raw(core) };
    // Stop delivering into a front end that is going away, then let the
    // runtime wind down without blocking the caller's thread.
    core.sink.set_callback(None, std::ptr::null_mut());
    frames::set_callback(None, std::ptr::null_mut());
    let XmCore {
        runtime, commands, ..
    } = *core;
    drop(commands);
    runtime.shutdown_background();
}

/// Releases a string this library returned.
/// # Safety: NULL or one of ours, and never twice.
#[no_mangle]
pub unsafe extern "C" fn xm_string_free(s: *mut c_char) {
    if s.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        drop(unsafe { CString::from_raw(s) });
    }));
}

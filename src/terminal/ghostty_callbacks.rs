//! C-ABI callbacks, PNG decoding, and push/write response capture for Ghostty.

use std::ffi::c_void;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock, PoisonError};

use lapis_desktop::services::{Osc7501Kind, Osc7501State};

use super::ghostty_abi::{
    GHOSTTY_SUCCESS, Geometry, GhosttyProgramStatus, GhosttySizeReportSize, GhosttyString, GhosttySysImage,
    GhosttyTerminal, ImageData, LoadedGhostty,
};

const SYS_OPT_USERDATA: i32 = 1;
const SYS_OPT_DECODE_PNG: i32 = 2;
const MAX_PNG_PIXELS: u64 = 16_000_000;
const MAX_PNG_BYTES: usize = 67_108_864;
const MAX_LABEL_CHARS: usize = 120;

pub(crate) struct CallbackData {
    pub(crate) responses: Vec<Vec<u8>>,
    pub(crate) geometry: Geometry,
    pub(crate) osc: Option<Osc7501State>,
}

pub(crate) struct CallbackState {
    pub(crate) data: Mutex<CallbackData>,
}

pub(crate) struct DecodeContext {
    pub(crate) loaded: Arc<LoadedGhostty>,
}

static DECODE_STATE: OnceLock<Box<DecodeContext>> = OnceLock::new();
static DECODE_INIT: Once = Once::new();
static DECODE_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// Result check for the two system option registrations.
///
/// # Errors
/// Returns an error naming failing statuses.
pub(crate) fn sys_result(userdata: i32, decode: i32) -> Result<(), String> {
    if (userdata, decode) == (GHOSTTY_SUCCESS, GHOSTTY_SUCCESS) {
        Ok(())
    } else {
        Err(format!("ghostty sys options failed (userdata={userdata}, decode={decode})"))
    }
}

/// Register the PNG decoder once process-wide.
///
/// # Errors
/// Returns an error when `ghostty_sys_set` rejects an option.
pub(crate) fn ensure_png_decoder(loaded: &Arc<LoadedGhostty>) -> Result<(), String> {
    DECODE_INIT.call_once(|| {
        let context = DECODE_STATE.get_or_init(|| Box::new(DecodeContext { loaded: Arc::clone(loaded) }));
        let context_ptr = (&**context as *const DecodeContext).cast::<c_void>();
        let decode_ptr = decode_png_callback as *const () as *const c_void;
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call registering the live decode context pointer.
        let userdata = unsafe { (loaded.api.sys_set)(SYS_OPT_USERDATA, context_ptr) };
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call registering the extern C decode callback.
        let decoder = unsafe { (loaded.api.sys_set)(SYS_OPT_DECODE_PNG, decode_ptr) };
        if let Err(error) = sys_result(userdata, decoder) {
            *DECODE_ERROR.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
        }
    });
    let error = DECODE_ERROR.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if let Some(message) = error { Err(message) } else { Ok(()) }
}

pub(crate) fn png_input_ok(len: usize) -> bool {
    (1..=MAX_PNG_BYTES).contains(&len)
}

pub(crate) fn png_dims_ok(width: u32, height: u32) -> bool {
    let Some(pixels) = width.checked_mul(height) else { return false };
    (1..=MAX_PNG_PIXELS).contains(&u64::from(pixels))
}

pub(crate) fn decode_png_rgba(data: &[u8]) -> Option<ImageData> {
    use image::ImageDecoder;
    let decoder = image::codecs::png::PngDecoder::new(std::io::Cursor::new(data)).ok()?;
    let (width, height) = decoder.dimensions();
    if !png_dims_ok(width, height) {
        return None;
    }
    let image = image::DynamicImage::from_decoder(decoder).ok()?;
    let rgba = image.to_rgba8();
    Some(ImageData { width, height, bytes: rgba.into_raw() })
}

pub(crate) extern "C" fn decode_png_callback(
    userdata: *mut c_void,
    allocator: *const c_void,
    data: *const u8,
    data_len: usize,
    out: *mut GhosttySysImage,
) -> bool {
    // FFI boundary: contain any Rust panic before it can unwind into libghostty-vt.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decode_png_impl(userdata, allocator, data, data_len, out)
    }))
    .unwrap_or(false)
}

fn decode_png_impl(
    userdata: *mut c_void,
    allocator: *const c_void,
    data: *const u8,
    data_len: usize,
    out: *mut GhosttySysImage,
) -> bool {
    if !png_input_ok(data_len) || data.is_null() {
        return false;
    }
    // SAFETY: userdata is the live DecodeContext pointer installed once via GHOSTTY_SYS_OPT_USERDATA.
    let Some(context) = (unsafe { (userdata as *const DecodeContext).as_ref() }) else {
        return false;
    };
    // SAFETY: libghostty-vt supplies a valid writable GhosttySysImage pointer for the callback duration.
    let Some(out) = (unsafe { out.as_mut() }) else {
        return false;
    };
    // SAFETY: data_len was bounded above and libghostty-vt guarantees data points to that many bytes.
    let bytes = unsafe { std::slice::from_raw_parts(data, data_len) };
    let Some(png) = decode_png_rgba(bytes) else {
        return false;
    };
    let len = png.bytes.len();
    // SAFETY: pinned libghostty-vt 1.1.0 vtable call allocating len bytes with the library allocator.
    let ptr = unsafe { (context.loaded.api.alloc)(allocator, len) };
    if ptr.is_null() {
        return false;
    }
    // SAFETY: ghostty_alloc returned ptr for len writable bytes and png.bytes has exactly len bytes.
    unsafe { std::ptr::copy_nonoverlapping(png.bytes.as_ptr(), ptr, len) };
    *out = GhosttySysImage { width: png.width, height: png.height, data: ptr, data_len: len };
    true
}

pub(crate) fn wire_string(value: GhosttyString) -> String {
    if value.ptr.is_null() {
        return String::new();
    }
    // SAFETY: libghostty-vt guarantees ptr/len is a valid borrowed byte slice for this call.
    let bytes = unsafe { std::slice::from_raw_parts(value.ptr, value.len) };
    String::from_utf8_lossy(bytes).into_owned()
}

const PROGRAM_KINDS: [Osc7501Kind; 5] =
    [Osc7501Kind::Idle, Osc7501Kind::Working, Osc7501Kind::Done, Osc7501Kind::Blocked, Osc7501Kind::Failed];

pub(crate) fn program_kind(state: i32) -> Option<Osc7501Kind> {
    let index = usize::try_from(state).ok()?;
    PROGRAM_KINDS.get(index).copied()
}

pub(crate) fn clean_label(text: &str) -> Option<String> {
    let cleaned: String = text.chars().filter(|ch| !ch.is_control()).take(MAX_LABEL_CHARS).collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

pub(crate) extern "C" fn write_pty_callback(
    _terminal: GhosttyTerminal,
    userdata: *mut c_void,
    data: *const u8,
    len: usize,
) {
    // FFI boundary: contain any Rust panic before it can unwind into libghostty-vt.
    let _ignored = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if len == 0 || data.is_null() {
            return;
        }
        // SAFETY: userdata is the live CallbackState pointer installed via GHOSTTY_TERMINAL_OPT_USERDATA.
        let Some(state) = (unsafe { (userdata as *const CallbackState).as_ref() }) else {
            return;
        };
        // SAFETY: libghostty-vt guarantees data/len is valid for the duration of this callback.
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        state.data.lock().unwrap_or_else(PoisonError::into_inner).responses.push(bytes.to_vec());
    }));
}

pub(crate) extern "C" fn size_callback(
    _terminal: GhosttyTerminal,
    userdata: *mut c_void,
    out: *mut GhosttySizeReportSize,
) -> bool {
    // FFI boundary: contain any Rust panic before it can unwind into libghostty-vt.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: userdata is the live CallbackState pointer installed via GHOSTTY_TERMINAL_OPT_USERDATA.
        let Some(state) = (unsafe { (userdata as *const CallbackState).as_ref() }) else {
            return false;
        };
        // SAFETY: libghostty-vt supplies a writable GhosttySizeReportSize pointer for this callback.
        let Some(out) = (unsafe { out.as_mut() }) else {
            return false;
        };
        let data = state.data.lock().unwrap_or_else(PoisonError::into_inner);
        *out = GhosttySizeReportSize {
            rows: data.geometry.rows,
            columns: data.geometry.cols,
            cell_width: data.geometry.cell_width,
            cell_height: data.geometry.cell_height,
        };
        true
    }))
    .unwrap_or(false)
}

#[cfg(test)]
static DEVICE_ATTR_CALLS: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
pub(crate) fn device_attribute_calls() -> usize {
    DEVICE_ATTR_CALLS.load(Ordering::Relaxed)
}

pub(crate) extern "C" fn device_attributes_callback(
    _terminal: GhosttyTerminal,
    _userdata: *mut c_void,
    _out: *mut c_void,
) -> bool {
    #[cfg(test)]
    DEVICE_ATTR_CALLS.fetch_add(1, Ordering::Relaxed);
    // FFI boundary: contain any Rust panic before it can unwind into libghostty-vt.
    std::panic::catch_unwind(|| false).unwrap_or(false)
}

pub(crate) extern "C" fn program_status_callback(
    _terminal: GhosttyTerminal,
    userdata: *mut c_void,
    report: *const GhosttyProgramStatus,
) {
    // FFI boundary: contain any Rust panic before it can unwind into libghostty-vt.
    let _ignored = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: userdata is the live CallbackState pointer installed via GHOSTTY_TERMINAL_OPT_USERDATA.
        let Some(state) = (unsafe { (userdata as *const CallbackState).as_ref() }) else {
            return;
        };
        // SAFETY: libghostty-vt supplies a valid GhosttyProgramStatus pointer for the callback duration.
        let Some(report) = (unsafe { report.as_ref() }) else {
            return;
        };
        let mut data = state.data.lock().unwrap_or_else(PoisonError::into_inner);
        if report.state == 5 {
            data.osc = None;
            return;
        }
        let Some(kind) = program_kind(report.state) else {
            return;
        };
        let message = wire_string(report.message);
        let title = wire_string(report.title);
        let label = clean_label(if message.is_empty() { &title } else { &message });
        data.osc = Some(Osc7501State { kind, label });
    }));
}

pub(crate) fn update_geometry(callbacks: &Arc<CallbackState>, geometry: Geometry) {
    callbacks.data.lock().unwrap_or_else(PoisonError::into_inner).geometry = geometry;
}

/// Decode PNG bytes through the registered allocator for unit tests.
#[cfg(test)]
pub(crate) fn decode_png_for_test(
    loaded: &Arc<LoadedGhostty>,
    allocator: *const c_void,
    data: *const u8,
    data_len: usize,
) -> Option<GhosttySysImage> {
    let context = DecodeContext { loaded: Arc::clone(loaded) };
    let mut out = GhosttySysImage::default();
    let ok = decode_png_callback(
        (&context as *const DecodeContext).cast_mut().cast::<c_void>(),
        allocator,
        data,
        data_len,
        &mut out,
    );
    ok.then_some(out)
}

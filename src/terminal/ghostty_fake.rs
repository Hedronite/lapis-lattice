#![cfg(feature = "desktop")]

//! Unit tests for the Ghostty ABI loader and engine using a fake C-ABI table.
//! These run on every platform without `libghostty-vt`; real probes live in
//! `tests/ghostty_vt.rs`.

use std::cell::RefCell;
use std::ffi::{OsStr, c_void};
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::ghostty::*;
use super::ghostty_abi::*;
use std::sync::PoisonError;

const TERM: usize = 1;
const RENDER: usize = 2;
const ROWS: usize = 3;
const CELLS: usize = 4;
const IMAGES: usize = 5;
const GRAPHICS: usize = 6;
const FAILED: i32 = -2;

fn handle(value: usize) -> *mut c_void {
    std::ptr::without_provenance_mut(value)
}

fn addr(func: *const ()) -> usize {
    func.expose_provenance()
}

fn image_handle(id: u32) -> *const c_void {
    std::ptr::without_provenance(usize::try_from(id).unwrap_or(0))
}

fn image_id(ptr: *const c_void) -> u32 {
    u32::try_from(ptr.expose_provenance()).unwrap_or(0)
}

#[derive(Clone, Default)]
struct FakeCell {
    text: String,
    flags: u16,
    bg: Option<GhosttyColorRgb>,
    fg: Option<GhosttyColorRgb>,
    fail_text_copy: bool,
}

#[derive(Clone, Default)]
struct FakeRow {
    cells: Vec<FakeCell>,
}

#[derive(Clone, Default)]
struct FakeImage {
    id: u32,
    width: u32,
    height: u32,
    format: i32,
    pixels: Vec<u8>,
}

#[derive(Clone, Default)]
struct FakePlacement {
    protocol: i32,
    image_id: u32,
    generation: u64,
    layer: i32,
    z: i32,
    col: i32,
    row: i32,
    grid_cols: u32,
    grid_rows: u32,
    offset_x: u32,
    offset_y: u32,
    pixel_width: u32,
    pixel_height: u32,
    source_x: u32,
    source_y: u32,
    source_width: u32,
    source_height: u32,
    placement_id: u32,
}

#[derive(Default)]
struct FakeState {
    new_dims: Option<(u16, u16)>,
    resize_dims: Option<(u16, u16, u32, u32)>,
    resize_calls: usize,
    options: Vec<i32>,
    userdata: usize,
    write_cb: usize,
    size_cb: usize,
    attrs_cb: usize,
    status_cb: usize,
    storage_limit_seen: Option<u64>,
    file_enabled: Option<bool>,
    shm_enabled: Option<bool>,
    temp_dir_seen: Option<String>,
    terminal_free_calls: usize,
    render_free_calls: usize,
    row_free_calls: usize,
    cells_free_calls: usize,
    image_free_calls: usize,
    render_new_calls: usize,
    row_new_calls: usize,
    cells_new_calls: usize,
    image_new_calls: usize,
    terminal_new_result: i32,
    fail_set_option: Option<i32>,
    vt_write_calls: usize,
    last_write: Vec<u8>,
    emit_response: Option<Vec<u8>>,
    emit_status: Option<(i32, Vec<u8>, Vec<u8>)>,
    callbacks: u8,
    last_size_ok: Option<bool>,
    last_size: Option<GhosttySizeReportSize>,
    last_attrs: Option<bool>,
    kitty_flags: u8,
    scrollback_rows: usize,
    enabled_modes: Vec<u16>,
    requested_modes: Vec<u16>,
    mode_result: i32,
    storage_limit_query: u64,
    graphics_handle: Option<usize>,
    graphics_get_result: i32,
    update_result: i32,
    update_calls: usize,
    fail_render_get_key: Option<i32>,
    bg: GhosttyColorRgb,
    fg: GhosttyColorRgb,
    palette: Vec<GhosttyColorRgb>,
    color_fail_key: Option<i32>,
    cursor_style: i32,
    cursor_visible: u8,
    cursor_has_value: u8,
    cursor_x: u16,
    cursor_y: u16,
    rows: Vec<FakeRow>,
    row_index: i32,
    fail_row_get_row: Option<usize>,
    cells_x: usize,
    cells_selected: Vec<u16>,
    placements: Vec<FakePlacement>,
    image_index: i32,
    images: Vec<FakeImage>,
    image_pixel_reads: Vec<(u32, i32)>,
    animation_next: Option<u64>,
    animation_now: Option<u64>,
    alloc_fail: u8,
}

thread_local! {
    static FAKE: RefCell<FakeState> = RefCell::new(FakeState::default());
}

static SYS_CALLS: Mutex<Vec<(i32, usize)>> = Mutex::new(Vec::new());

fn reset_fake() {
    FAKE.with(|fake| *fake.borrow_mut() = FakeState::default());
}

fn with_fake<R>(run: impl FnOnce(&mut FakeState) -> R) -> R {
    FAKE.with(|fake| run(&mut fake.borrow_mut()))
}

fn out_ref<'a, T>(out: *mut c_void) -> Option<&'a mut T> {
    if out.is_null() {
        return None;
    }
    // SAFETY: the engine passes a valid writable pointer of the expected fake type.
    Some(unsafe { &mut *out.cast::<T>() })
}

fn write_out<T: Copy>(out: *mut c_void, value: T) -> bool {
    let Some(target) = out_ref::<T>(out) else { return false };
    *target = value;
    true
}

fn write_slice(out: *mut c_void, values: &[GhosttyColorRgb]) -> bool {
    let Some(target) = out_ref::<[GhosttyColorRgb; 256]>(out) else { return false };
    *target = [GhosttyColorRgb::default(); 256];
    if let Some(first) = values.get(..256) {
        target.copy_from_slice(first);
    }
    true
}

fn read_ghostty_string(value: *const c_void) -> Option<String> {
    let string = out_ref::<GhosttyString>(value.cast_mut())?;
    // SAFETY: terminal_set receives a valid GhosttyString pointer for the duration of the call.
    let bytes = unsafe { std::slice::from_raw_parts(string.ptr, string.len) };
    Some(String::from_utf8_lossy(bytes).into_owned())
}

extern "C" fn fake_sys_set(option: i32, value: *const c_void) -> i32 {
    SYS_CALLS.lock().unwrap_or_else(PoisonError::into_inner).push((option, value as usize));
    0
}

extern "C" fn fake_alloc(_allocator: *const c_void, len: usize) -> *mut u8 {
    if with_fake(|state| state.alloc_fail != 0) || len == 0 {
        return std::ptr::null_mut();
    }
    // SAFETY: malloc returns an allocation owned by the caller for len bytes.
    unsafe { libc::malloc(len).cast::<u8>() }
}

extern "C" fn fake_terminal_new(
    _allocator: *const c_void,
    out: *mut GhosttyTerminal,
    cols: u16,
    rows: u16,
) -> i32 {
    let result = with_fake(|state| {
        state.new_dims = Some((cols, rows));
        state.terminal_new_result
    });
    if result != 0 {
        return result;
    }
    let _ = write_out(out.cast::<c_void>(), handle(TERM));
    0
}

extern "C" fn fake_terminal_free(_terminal: GhosttyTerminal) {
    with_fake(|state| state.terminal_free_calls += 1);
}

extern "C" fn fake_terminal_resize(
    _terminal: GhosttyTerminal,
    cols: u16,
    rows: u16,
    cell_width: u32,
    cell_height: u32,
) -> i32 {
    with_fake(|state| {
        state.resize_dims = Some((cols, rows, cell_width, cell_height));
        state.resize_calls += 1;
    });
    0
}

extern "C" fn fake_terminal_set(terminal: GhosttyTerminal, option: i32, value: *const c_void) -> i32 {
    if terminal != handle(TERM) {
        return FAILED;
    }
    let fail = with_fake(|state| {
        if state.fail_set_option == Some(option) {
            return true;
        }
        state.options.push(option);
        let raw = value as usize;
        match option {
            1 => state.userdata = raw,
            2 => state.write_cb = raw,
            7 => state.size_cb = raw,
            9 => state.attrs_cb = raw,
            47 => state.status_cb = raw,
            16 => state.storage_limit_seen = out_ref::<u64>(value.cast_mut()).copied(),
            17 => state.file_enabled = out_ref::<bool>(value.cast_mut()).copied(),
            18 => state.temp_dir_seen = read_ghostty_string(value),
            19 => state.shm_enabled = out_ref::<bool>(value.cast_mut()).copied(),
            _ => {}
        }
        false
    });
    if fail { FAILED } else { 0 }
}

fn invoke_write(userdata: *mut c_void, bytes: &[u8]) {
    write_pty_callback(handle(TERM), userdata, bytes.as_ptr(), bytes.len());
}

fn invoke_size(userdata: *mut c_void) -> (bool, GhosttySizeReportSize) {
    let mut out = GhosttySizeReportSize::default();
    let ok = size_callback(handle(TERM), userdata, &mut out);
    (ok, out)
}

fn invoke_attrs(userdata: *mut c_void) -> bool {
    let mut out = 0u64;
    device_attributes_callback(handle(TERM), userdata, (&mut out as *mut u64).cast())
}

fn invoke_status(userdata: *mut c_void, status: &(i32, Vec<u8>, Vec<u8>)) {
    let (state, title, message) = status;
    let report = GhosttyProgramStatus {
        state: *state,
        kind: 0,
        progress: -1,
        _padding: [0; 7],
        id: GhosttyString::default(),
        app: GhosttyString::default(),
        title: GhosttyString { ptr: title.as_ptr(), len: title.len() },
        message: GhosttyString { ptr: message.as_ptr(), len: message.len() },
    };
    program_status_callback(handle(TERM), userdata, &report);
}

extern "C" fn fake_vt_write(_terminal: GhosttyTerminal, data: *const u8, len: usize) {
    let (userdata, response, status, callbacks) = with_fake(|state| {
        state.vt_write_calls += 1;
        if !data.is_null() && len > 0 {
            // SAFETY: libghostty-vt passes a valid data buffer for len bytes.
            state.last_write.extend_from_slice(unsafe { std::slice::from_raw_parts(data, len) });
        }
        (state.userdata, state.emit_response.clone(), state.emit_status.clone(), state.callbacks)
    });
    let userdata = std::ptr::with_exposed_provenance_mut(userdata);
    if let Some(bytes) = response {
        invoke_write(userdata, &bytes);
    }
    if let Some(status) = status {
        invoke_status(userdata, &status);
    }
    if callbacks & 1 != 0 {
        let (ok, out) = invoke_size(userdata);
        with_fake(|state| {
            state.last_size_ok = Some(ok);
            state.last_size = Some(out);
        });
    }
    if callbacks & 2 != 0 {
        let ok = invoke_attrs(userdata);
        with_fake(|state| state.last_attrs = Some(ok));
    }
}

extern "C" fn fake_terminal_get(_terminal: GhosttyTerminal, key: i32, out: *mut c_void) -> i32 {
    if out.is_null() {
        return FAILED;
    }
    with_fake(|state| match key {
        8 => {
            let _ = write_out(out, state.kitty_flags);
            0
        }
        15 => {
            let _ = write_out(out, state.scrollback_rows);
            0
        }
        26 => {
            let _ = write_out(out, state.storage_limit_query);
            0
        }
        30 => {
            if state.graphics_get_result != 0 {
                return state.graphics_get_result;
            }
            let value = handle(state.graphics_handle.unwrap_or(GRAPHICS));
            let _ = write_out(out, value);
            0
        }
        37 => {
            let Some(config) = out_ref::<GhosttyTerminalModeConfig>(out) else { return FAILED };
            let requested = config.mode;
            state.requested_modes.push(requested);
            config.value = state.enabled_modes.contains(&requested);
            state.mode_result
        }
        _ => FAILED,
    })
}

extern "C" fn fake_render_new(_allocator: *const c_void, out: *mut GhosttyRenderState) -> i32 {
    with_fake(|state| state.render_new_calls += 1);
    let _ = write_out(out.cast::<c_void>(), handle(RENDER));
    0
}

extern "C" fn fake_render_free(_state: GhosttyRenderState) {
    with_fake(|state| state.render_free_calls += 1);
}

extern "C" fn fake_render_update(_state: GhosttyRenderState, _terminal: GhosttyTerminal) -> i32 {
    with_fake(|state| {
        state.update_calls += 1;
        state.update_result
    })
}

fn fake_render_colors(state: &mut FakeState, key: i32, out: *mut c_void) -> Option<i32> {
    match key {
        5 => {
            let _ = write_out(out, state.bg);
            Some(0)
        }
        6 => {
            let _ = write_out(out, state.fg);
            Some(0)
        }
        9 => {
            let _ = write_slice(out, &state.palette);
            Some(0)
        }
        10 => {
            let _ = write_out(out, state.cursor_style);
            Some(0)
        }
        _ => None,
    }
}

fn fake_render_cursor(state: &mut FakeState, key: i32, out: *mut c_void) -> Option<i32> {
    match key {
        11 => {
            let _ = write_out(out, state.cursor_visible != 0);
            Some(0)
        }
        14 => {
            let _ = write_out(out, state.cursor_has_value != 0);
            Some(0)
        }
        15 => {
            let _ = write_out(out, state.cursor_x);
            Some(0)
        }
        16 => {
            let _ = write_out(out, state.cursor_y);
            Some(0)
        }
        _ => None,
    }
}

fn fake_render_scalar(state: &mut FakeState, key: i32, out: *mut c_void) -> Option<i32> {
    fake_render_colors(state, key, out).or_else(|| fake_render_cursor(state, key, out))
}

extern "C" fn fake_render_get(_state: GhosttyRenderState, key: i32, out: *mut c_void) -> i32 {
    with_fake(|state| {
        if state.fail_render_get_key == Some(key) || state.color_fail_key == Some(key) {
            return FAILED;
        }
        if key == 4 {
            state.row_index = -1;
            return 0;
        }
        if key == 22 {
            state.image_index = -1;
            return 0;
        }
        fake_render_scalar(state, key, out).unwrap_or(FAILED)
    })
}

extern "C" fn fake_row_new(_allocator: *const c_void, out: *mut GhosttyRowIterator) -> i32 {
    with_fake(|state| state.row_new_calls += 1);
    let _ = write_out(out.cast::<c_void>(), handle(ROWS));
    0
}

extern "C" fn fake_row_free(_iter: GhosttyRowIterator) {
    with_fake(|state| state.row_free_calls += 1);
}

extern "C" fn fake_row_next(_iter: GhosttyRowIterator) -> bool {
    with_fake(|state| {
        let next = state.row_index + 1;
        if usize::try_from(next).is_ok_and(|index| index < state.rows.len()) {
            state.row_index = next;
            true
        } else {
            false
        }
    })
}

extern "C" fn fake_row_get(_iter: GhosttyRowIterator, key: i32, _out: *mut c_void) -> i32 {
    with_fake(|state| {
        if key != 3 {
            return FAILED;
        }
        let row = usize::try_from(state.row_index).unwrap_or(usize::MAX);
        if state.fail_row_get_row == Some(row) {
            return FAILED;
        }
        if row < state.rows.len() { 0 } else { FAILED }
    })
}

extern "C" fn fake_cells_new(_allocator: *const c_void, out: *mut GhosttyCells) -> i32 {
    with_fake(|state| state.cells_new_calls += 1);
    let _ = write_out(out.cast::<c_void>(), handle(CELLS));
    0
}

extern "C" fn fake_cells_free(_cells: GhosttyCells) {
    with_fake(|state| state.cells_free_calls += 1);
}

extern "C" fn fake_cells_select(_cells: GhosttyCells, x: u16) -> i32 {
    with_fake(|state| {
        state.cells_selected.push(x);
        state.cells_x = usize::from(x);
        let row = usize::try_from(state.row_index).unwrap_or(usize::MAX);
        let width = state.rows.get(row).map_or(0, |entry| entry.cells.len());
        if state.cells_x < width { 0 } else { FAILED }
    })
}

fn fake_write_color(color: Option<GhosttyColorRgb>, out: *mut c_void) -> i32 {
    match color {
        Some(color) => {
            let _ = write_out(out, color);
            0
        }
        None => -4,
    }
}

extern "C" fn fake_cells_get(_cells: GhosttyCells, key: i32, out: *mut c_void) -> i32 {
    let cell = with_fake(|state| {
        let row = usize::try_from(state.row_index).unwrap_or(usize::MAX);
        state.rows.get(row).and_then(|entry| entry.cells.get(state.cells_x)).cloned()
    });
    let Some(cell) = cell else { return FAILED };
    match key {
        2 => {
            let style = GhosttyStyle { flags: cell.flags, ..GhosttyStyle::default() };
            let _ = write_out(out, style);
            0
        }
        5 => fake_write_color(cell.bg, out),
        6 => fake_write_color(cell.fg, out),
        9 => fake_cell_text(&cell, out),
        _ => FAILED,
    }
}

fn fake_cell_text(cell: &FakeCell, out: *mut c_void) -> i32 {
    let Some(buffer) = out_ref::<GhosttyBuffer>(out) else { return FAILED };
    if cell.text.is_empty() {
        buffer.len = 0;
        return 0;
    }
    let bytes = cell.text.as_bytes();
    if buffer.ptr.is_null() || buffer.cap < bytes.len() {
        buffer.len = bytes.len();
        return -3;
    }
    if cell.fail_text_copy {
        return FAILED;
    }
    // SAFETY: buffer.cap was checked to fit bytes.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer.ptr, bytes.len()) };
    buffer.len = bytes.len();
    0
}

extern "C" fn fake_image_new(_allocator: *const c_void, out: *mut GhosttyImageIterator) -> i32 {
    with_fake(|state| state.image_new_calls += 1);
    let _ = write_out(out.cast::<c_void>(), handle(IMAGES));
    0
}

extern "C" fn fake_image_free(_iter: GhosttyImageIterator) {
    with_fake(|state| state.image_free_calls += 1);
}

extern "C" fn fake_image_next(_iter: GhosttyImageIterator) -> bool {
    with_fake(|state| {
        let next = state.image_index + 1;
        if usize::try_from(next).is_ok_and(|index| index < state.placements.len()) {
            state.image_index = next;
            true
        } else {
            false
        }
    })
}

fn fake_image_first(p: &FakePlacement, key: i32, out: *mut c_void) -> Option<bool> {
    match key {
        1 => Some(write_out(out, p.protocol)),
        2 => Some(write_out(out, p.image_id)),
        3 => Some(write_out(out, p.generation)),
        4 => Some(write_out(out, p.layer)),
        5 => Some(write_out(out, p.z)),
        6 => Some(write_out(out, p.col)),
        _ => None,
    }
}

fn fake_image_second(p: &FakePlacement, key: i32, out: *mut c_void) -> Option<bool> {
    match key {
        7 => Some(write_out(out, p.row)),
        8 => Some(write_out(out, p.grid_cols)),
        9 => Some(write_out(out, p.grid_rows)),
        10 => Some(write_out(out, p.offset_x)),
        11 => Some(write_out(out, p.offset_y)),
        12 => Some(write_out(out, p.pixel_width)),
        _ => None,
    }
}

fn fake_image_third(p: &FakePlacement, key: i32, out: *mut c_void) -> Option<bool> {
    match key {
        13 => Some(write_out(out, p.pixel_height)),
        14 => Some(write_out(out, p.source_x)),
        15 => Some(write_out(out, p.source_y)),
        16 => Some(write_out(out, p.source_width)),
        17 => Some(write_out(out, p.source_height)),
        18 => Some(write_out(out, p.placement_id)),
        _ => None,
    }
}

extern "C" fn fake_image_get(_iter: GhosttyImageIterator, key: i32, out: *mut c_void) -> i32 {
    let placement = with_fake(|state| {
        usize::try_from(state.image_index).ok().and_then(|index| state.placements.get(index).cloned())
    });
    let Some(p) = placement else { return FAILED };
    let result = fake_image_first(&p, key, out)
        .or_else(|| fake_image_second(&p, key, out))
        .or_else(|| fake_image_third(&p, key, out));
    match result {
        Some(true) => 0,
        _ => FAILED,
    }
}

extern "C" fn fake_kitty_image(_graphics: GhosttyKittyGraphics, id: u32) -> GhosttyKittyImage {
    with_fake(|state| {
        if state.images.iter().any(|image| image.id == id) { image_handle(id) } else { std::ptr::null() }
    })
}

extern "C" fn fake_kitty_image_get(image: GhosttyKittyImage, key: i32, out: *mut c_void) -> i32 {
    if image.is_null() {
        return FAILED;
    }
    let id = image_id(image);
    with_fake(|state| {
        let Some(index) = state.images.iter().position(|entry| entry.id == id) else { return FAILED };
        if key == 7 {
            state.image_pixel_reads.push((id, key));
        }
        let Some(image) = state.images.get(index) else { return FAILED };
        let ok = match key {
            3 => write_out(out, image.width),
            4 => write_out(out, image.height),
            5 => write_out(out, image.format),
            7 => write_out(out, GhosttyString { ptr: image.pixels.as_ptr(), len: image.pixels.len() }),
            _ => false,
        };
        if ok { 0 } else { FAILED }
    })
}

extern "C" fn fake_animation_tick(_graphics: GhosttyKittyGraphics, now: u64, out: *mut u64) -> i32 {
    with_fake(|state| {
        state.animation_now = Some(now);
        match state.animation_next {
            Some(next) if write_out(out.cast::<c_void>(), next) => 0,
            Some(_) => FAILED,
            None => -4,
        }
    })
}

fn fake_api() -> GhosttyApi {
    GhosttyApi {
        sys_set: fake_sys_set,
        alloc: fake_alloc,
        terminal_new: fake_terminal_new,
        terminal_free: fake_terminal_free,
        terminal_resize: fake_terminal_resize,
        terminal_set: fake_terminal_set,
        terminal_vt_write: fake_vt_write,
        terminal_get: fake_terminal_get,
        render_state_new: fake_render_new,
        render_state_free: fake_render_free,
        render_state_update: fake_render_update,
        render_state_get: fake_render_get,
        row_iterator_new: fake_row_new,
        row_iterator_free: fake_row_free,
        row_iterator_next: fake_row_next,
        row_get: fake_row_get,
        cells_new: fake_cells_new,
        cells_free: fake_cells_free,
        cells_select: fake_cells_select,
        cells_get: fake_cells_get,
        image_iterator_new: fake_image_new,
        image_iterator_free: fake_image_free,
        image_iterator_next: fake_image_next,
        image_get: fake_image_get,
        kitty_graphics_image: fake_kitty_image,
        kitty_image_get: fake_kitty_image_get,
        kitty_animation_tick: fake_animation_tick,
    }
}

fn fake_loaded() -> Arc<LoadedGhostty> {
    Arc::new(LoadedGhostty { api: fake_api(), _library: None })
}

/// # Panics
/// Panics when the fake engine cannot initialize.
fn fake_engine(cols: u16, rows: u16, tmp: &Path) -> GhosttyEngine {
    GhosttyEngine::with_api(fake_loaded(), (cols, rows, 10, 20), tmp).expect("fake engine")
}

#[cfg(test)]
#[path = "ghostty_tests.rs"]
mod tests;

//! Unit tests for the fake C-ABI Ghostty harness.

use super::super::engine::TerminalEngine;
use super::*;
use lapis_desktop::services::{Osc7501Kind, TerminalCursorShape, TerminalEngineKind, TerminalGraphicLayer};

macro_rules! dummy {
    ($name:ident() -> $ret:ty) => {
        extern "C" fn $name() -> $ret {
            Default::default()
        }
    };
    ($name:ident($($arg:ty),+ $(,)?) -> $ret:ty) => {
        extern "C" fn $name($(_: $arg),+) -> $ret {
            Default::default()
        }
    };
}

dummy!(d_sys_set(i32, *const c_void) -> i32);
dummy!(d_alloc(*const c_void, usize) -> *mut u8);
dummy!(d_terminal_new(*const c_void, *mut GhosttyTerminal, u16, u16) -> i32);
dummy!(d_terminal_free(GhosttyTerminal) -> ());
dummy!(d_terminal_resize(GhosttyTerminal, u16, u16, u32, u32) -> i32);
dummy!(d_terminal_set(GhosttyTerminal, i32, *const c_void) -> i32);
dummy!(d_terminal_vt_write(GhosttyTerminal, *const u8, usize) -> ());
dummy!(d_terminal_get(GhosttyTerminal, i32, *mut c_void) -> i32);
dummy!(d_render_new(*const c_void, *mut GhosttyRenderState) -> i32);
dummy!(d_render_free(GhosttyRenderState) -> ());
dummy!(d_render_update(GhosttyRenderState, GhosttyTerminal) -> i32);
dummy!(d_render_get(GhosttyRenderState, i32, *mut c_void) -> i32);
dummy!(d_row_new(*const c_void, *mut GhosttyRowIterator) -> i32);
dummy!(d_row_free(GhosttyRowIterator) -> ());
dummy!(d_row_next(GhosttyRowIterator) -> bool);
dummy!(d_row_get(GhosttyRowIterator, i32, *mut c_void) -> i32);
dummy!(d_cells_new(*const c_void, *mut GhosttyCells) -> i32);
dummy!(d_cells_free(GhosttyCells) -> ());
dummy!(d_cells_select(GhosttyCells, u16) -> i32);
dummy!(d_cells_get(GhosttyCells, i32, *mut c_void) -> i32);
dummy!(d_image_new(*const c_void, *mut GhosttyImageIterator) -> i32);
dummy!(d_image_free(GhosttyImageIterator) -> ());
dummy!(d_image_next(GhosttyImageIterator) -> bool);
dummy!(d_image_get(GhosttyImageIterator, i32, *mut c_void) -> i32);
dummy!(d_kitty_image(GhosttyKittyGraphics, u32) -> GhosttyKittyImage);
dummy!(d_kitty_get(GhosttyKittyImage, i32, *mut c_void) -> i32);
dummy!(d_kitty_tick(GhosttyKittyGraphics, u64, *mut u64) -> i32);

#[derive(Default)]
struct FakeSymbols {
    values: std::collections::BTreeMap<&'static [u8], Box<dyn std::any::Any>>,
    calls: RefCell<Vec<Vec<u8>>>,
}

impl SymbolTable for FakeSymbols {
    /// # Errors
    /// Returns an error for a missing symbol.
    fn typed<T: Copy + 'static>(&self, name: &[u8]) -> Result<T, String> {
        self.calls.borrow_mut().push(name.to_vec());
        self.values
            .get(name)
            .and_then(|value| value.downcast_ref::<T>())
            .copied()
            .ok_or_else(|| format!("missing symbol {}", String::from_utf8_lossy(name)))
    }
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn put_symbol<T: Copy + 'static>(
    values: &mut std::collections::BTreeMap<&'static [u8], Box<dyn std::any::Any>>,
    name: &'static [u8],
    value: T,
) {
    values.insert(name, Box::new(value));
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn fake_symbols() -> FakeSymbols {
    let mut values: std::collections::BTreeMap<&'static [u8], Box<dyn std::any::Any>> =
        std::collections::BTreeMap::new();
    put_symbol(&mut values, b"ghostty_sys_set\0", d_sys_set as SysSetFn);
    put_symbol(&mut values, b"ghostty_alloc\0", d_alloc as AllocFn);
    put_symbol(&mut values, b"ghostty_terminal_new\0", d_terminal_new as TerminalNewFn);
    put_symbol(&mut values, b"ghostty_terminal_free\0", d_terminal_free as TerminalFreeFn);
    put_symbol(&mut values, b"ghostty_terminal_resize\0", d_terminal_resize as TerminalResizeFn);
    put_symbol(&mut values, b"ghostty_terminal_set\0", d_terminal_set as TerminalSetFn);
    put_symbol(&mut values, b"ghostty_terminal_vt_write\0", d_terminal_vt_write as VtWriteFn);
    put_symbol(&mut values, b"ghostty_terminal_get\0", d_terminal_get as TerminalGetFn);
    put_symbol(&mut values, b"ghostty_render_state_new\0", d_render_new as RenderNewFn);
    put_symbol(&mut values, b"ghostty_render_state_free\0", d_render_free as RenderFreeFn);
    put_symbol(&mut values, b"ghostty_render_state_update\0", d_render_update as RenderUpdateFn);
    put_symbol(&mut values, b"ghostty_render_state_get\0", d_render_get as RenderGetFn);
    put_symbol(&mut values, b"ghostty_render_state_row_iterator_new\0", d_row_new as RowNewFn);
    put_symbol(&mut values, b"ghostty_render_state_row_iterator_free\0", d_row_free as RowFreeFn);
    put_symbol(&mut values, b"ghostty_render_state_row_iterator_next\0", d_row_next as RowNextFn);
    put_symbol(&mut values, b"ghostty_render_state_row_get\0", d_row_get as RowGetFn);
    put_symbol(&mut values, b"ghostty_render_state_row_cells_new\0", d_cells_new as CellsNewFn);
    put_symbol(&mut values, b"ghostty_render_state_row_cells_free\0", d_cells_free as CellsFreeFn);
    put_symbol(&mut values, b"ghostty_render_state_row_cells_select\0", d_cells_select as CellsSelectFn);
    put_symbol(&mut values, b"ghostty_render_state_row_cells_get\0", d_cells_get as CellsGetFn);
    put_symbol(&mut values, b"ghostty_render_state_image_iterator_new\0", d_image_new as ImageNewFn);
    put_symbol(&mut values, b"ghostty_render_state_image_iterator_free\0", d_image_free as ImageFreeFn);
    put_symbol(&mut values, b"ghostty_render_state_image_iterator_next\0", d_image_next as ImageNextFn);
    put_symbol(&mut values, b"ghostty_render_state_image_get\0", d_image_get as ImageGetFn);
    put_symbol(&mut values, b"ghostty_kitty_graphics_image\0", d_kitty_image as KittyGraphicsImageFn);
    put_symbol(&mut values, b"ghostty_kitty_graphics_image_get\0", d_kitty_get as KittyImageGetFn);
    put_symbol(&mut values, b"ghostty_kitty_graphics_animation_tick\0", d_kitty_tick as KittyAnimationTickFn);
    FakeSymbols { values, calls: RefCell::new(Vec::new()) }
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn api_from_loader_binds_core_symbols() {
    let symbols = fake_symbols();
    let api = GhosttyApi::from_loader(&symbols).expect("fake api");
    assert!(std::ptr::fn_addr_eq(api.sys_set, d_sys_set as SysSetFn));
    assert!(std::ptr::fn_addr_eq(api.alloc, d_alloc as AllocFn));
    assert!(std::ptr::fn_addr_eq(api.terminal_new, d_terminal_new as TerminalNewFn));
    assert!(std::ptr::fn_addr_eq(api.terminal_free, d_terminal_free as TerminalFreeFn));
    assert!(std::ptr::fn_addr_eq(api.terminal_resize, d_terminal_resize as TerminalResizeFn));
    assert!(std::ptr::fn_addr_eq(api.terminal_set, d_terminal_set as TerminalSetFn));
    assert!(std::ptr::fn_addr_eq(api.terminal_vt_write, d_terminal_vt_write as VtWriteFn));
    assert!(std::ptr::fn_addr_eq(api.terminal_get, d_terminal_get as TerminalGetFn));
    assert!(std::ptr::fn_addr_eq(api.render_state_new, d_render_new as RenderNewFn));
    assert!(std::ptr::fn_addr_eq(api.render_state_free, d_render_free as RenderFreeFn));
    assert!(std::ptr::fn_addr_eq(api.render_state_update, d_render_update as RenderUpdateFn));
    assert!(std::ptr::fn_addr_eq(api.render_state_get, d_render_get as RenderGetFn));
    assert!(std::ptr::fn_addr_eq(api.row_iterator_new, d_row_new as RowNewFn));
    assert!(std::ptr::fn_addr_eq(api.row_iterator_free, d_row_free as RowFreeFn));
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn api_from_loader_binds_iterator_and_graphics_symbols() {
    let symbols = fake_symbols();
    let api = GhosttyApi::from_loader(&symbols).expect("fake api");
    assert!(std::ptr::fn_addr_eq(api.row_iterator_next, d_row_next as RowNextFn));
    assert!(std::ptr::fn_addr_eq(api.row_get, d_row_get as RowGetFn));
    assert!(std::ptr::fn_addr_eq(api.cells_new, d_cells_new as CellsNewFn));
    assert!(std::ptr::fn_addr_eq(api.cells_free, d_cells_free as CellsFreeFn));
    assert!(std::ptr::fn_addr_eq(api.cells_select, d_cells_select as CellsSelectFn));
    assert!(std::ptr::fn_addr_eq(api.cells_get, d_cells_get as CellsGetFn));
    assert!(std::ptr::fn_addr_eq(api.image_iterator_new, d_image_new as ImageNewFn));
    assert!(std::ptr::fn_addr_eq(api.image_iterator_free, d_image_free as ImageFreeFn));
    assert!(std::ptr::fn_addr_eq(api.image_iterator_next, d_image_next as ImageNextFn));
    assert!(std::ptr::fn_addr_eq(api.image_get, d_image_get as ImageGetFn));
    assert!(std::ptr::fn_addr_eq(api.kitty_graphics_image, d_kitty_image as KittyGraphicsImageFn));
    assert!(std::ptr::fn_addr_eq(api.kitty_image_get, d_kitty_get as KittyImageGetFn));
    assert!(std::ptr::fn_addr_eq(api.kitty_animation_tick, d_kitty_tick as KittyAnimationTickFn));
    assert_eq!(symbols.calls.borrow().len(), 27);
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn api_from_loader_propagates_missing_symbol() {
    let symbols = FakeSymbols::default();
    let error = GhosttyApi::from_loader(&symbols).expect_err("must fail");
    assert!(error.contains("missing symbol"), "{error}");
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn library_candidates_enforce_strict_override_and_platform_paths() {
    let dir = Path::new("/tmp/lapis-app/bin");
    let relative = library_candidates(Some(OsStr::new("libghostty-vt.dylib")), dir).expect_err("relative");
    assert!(relative.contains("absolute path"), "{relative}");
    let empty = library_candidates(Some(OsStr::new("")), dir).expect_err("empty");
    assert!(empty.contains("absolute path"), "{empty}");
    let absolute = Path::new("/opt/ghostty/libghostty-vt.1.1.0.dylib");
    let picked = library_candidates(Some(absolute.as_os_str()), dir).expect("absolute override");
    assert_eq!(picked, vec![absolute.to_path_buf()]);
    let defaults = library_candidates(None, dir).expect("defaults");
    #[cfg(target_os = "macos")]
    {
        assert_eq!(
            defaults,
            vec![dir.join("../Frameworks/libghostty-vt.1.dylib"), dir.join("libghostty-vt.dylib"),]
        );
    }
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(defaults, vec![dir.join("libghostty-vt.so.1"), dir.join("libghostty-vt.so")]);
    }
}

#[cfg(not(lapis_ghostty_static))]
/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn load_with_reports_missing_library_and_strict_override_errors() {
    let dir = Path::new("/definitely/not/a/lapis/app");
    let missing = load_with(None, dir).expect_err("missing lib");
    assert!(missing.contains("libghostty-vt 1.1.0 was not found"), "{missing}");
    let strict = load_with(Some(OsStr::new("/definitely/not/a/lib.dylib")), dir).expect_err("strict");
    assert!(strict.contains("LAPIS_GHOSTTY_VT_LIBRARY could not be loaded"), "{strict}");
    let relative = load_with(Some(OsStr::new("relative.dylib")), dir).expect_err("relative");
    assert!(relative.contains("must be an absolute path"), "{relative}");
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn availability_from_preserves_override_errors_and_falls_back_otherwise() {
    assert_eq!(availability_from(Ok(()), false), Ok(true));
    assert_eq!(availability_from(Err("bad".into()), false), Ok(false));
    let error = availability_from(Err("strict failure".into()), true).expect_err("strict");
    assert_eq!(error, "strict failure");
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn engine_configure_wires_all_options_and_callbacks() {
    reset_fake();
    let tmp = Path::new("/tmp/lapis-ghostty-fake");
    let engine = fake_engine(80, 24, tmp);
    with_fake(|state| {
        assert_eq!(state.new_dims, Some((80, 24)));
        assert_eq!(state.resize_calls, 1);
        assert_eq!(state.resize_dims, Some((80, 24, 10, 20)));
        assert_eq!(state.options, vec![1, 2, 7, 9, 47, 16, 17, 18, 19]);
        assert_eq!(state.write_cb, addr(write_pty_callback as *const ()));
        assert_eq!(state.size_cb, addr(size_callback as *const ()));
        assert_eq!(state.attrs_cb, addr(device_attributes_callback as *const ()));
        assert_eq!(state.status_cb, addr(program_status_callback as *const ()));
        assert_eq!(state.storage_limit_seen, Some(128 * 1024 * 1024));
        assert_eq!(state.file_enabled, Some(false));
        assert_eq!(state.shm_enabled, Some(false));
        assert_eq!(state.temp_dir_seen.as_deref(), Some("/tmp/lapis-ghostty-fake"));
        assert_eq!(state.render_new_calls, 1);
        assert_eq!(state.row_new_calls, 1);
        assert_eq!(state.cells_new_calls, 1);
        assert_eq!(state.image_new_calls, 1);
    });
    assert_eq!(engine.engine_kind(), TerminalEngineKind::Ghostty);
    let caps = engine.capabilities();
    assert!(caps.features.kitty_graphics && caps.mouse_sgr_pixels);
    assert_eq!(engine.storage_limit_bytes(), 0, "default fake value");
    drop(engine);
    with_fake(|state| {
        assert_eq!(state.terminal_free_calls, 1);
        assert_eq!(state.render_free_calls, 1);
        assert_eq!(state.row_free_calls, 1);
        assert_eq!(state.cells_free_calls, 1);
        assert_eq!(state.image_free_calls, 1);
    });
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn engine_init_failures_propagate_and_still_free() {
    reset_fake();
    with_fake(|state| state.terminal_new_result = FAILED);
    let error =
        GhosttyEngine::with_api(fake_loaded(), (80, 24, 10, 20), Path::new("/tmp")).err().expect("new fail");
    assert!(error.contains("terminal_new"), "{error}");
    reset_fake();
    with_fake(|state| state.fail_set_option = Some(7));
    let error =
        GhosttyEngine::with_api(fake_loaded(), (80, 24, 10, 20), Path::new("/tmp")).err().expect("set fail");
    assert!(error.contains("terminal_set"), "{error}");
    with_fake(|state| {
        assert_eq!(state.terminal_free_calls, 1);
        assert_eq!(state.render_free_calls, 0);
        assert_eq!(state.row_free_calls, 0);
        assert_eq!(state.cells_free_calls, 0);
        assert_eq!(state.image_free_calls, 0);
    });
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn test_callback_state() -> CallbackState {
    CallbackState {
        data: Mutex::new(CallbackData {
            responses: Vec::new(),
            geometry: Geometry { cols: 80, rows: 24, cell_width: 10, cell_height: 20 },
            osc: None,
        }),
    }
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn gstring(bytes: &[u8]) -> GhosttyString {
    GhosttyString { ptr: bytes.as_ptr(), len: bytes.len() }
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn report(state: i32, title: &[u8], message: &[u8]) -> GhosttyProgramStatus {
    GhosttyProgramStatus {
        state,
        kind: 0,
        progress: -1,
        _padding: [0; 7],
        id: GhosttyString::default(),
        app: GhosttyString::default(),
        title: gstring(title),
        message: gstring(message),
    }
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn locked_osc(state: &CallbackState) -> Option<lapis_desktop::services::Osc7501State> {
    state.data.lock().unwrap_or_else(PoisonError::into_inner).osc.clone()
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn png_sys_decoder_is_registered_with_expected_options() {
    reset_fake();
    let _engine = fake_engine(80, 24, Path::new("/tmp"));
    let calls = SYS_CALLS.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert!(calls.iter().any(|(option, value)| *option == 1 && *value != 0), "userdata call: {calls:?}");
    assert!(
        calls.iter().any(|(option, value)| *option == 2 && *value == addr(decode_png_callback as *const ())),
        "decode callback call: {calls:?}"
    );
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn write_pty_callback_copies_bytes_and_ignores_bad_inputs() {
    let state = test_callback_state();
    let userdata = (&state as *const CallbackState).cast_mut().cast::<c_void>();
    write_pty_callback(handle(TERM), userdata, std::ptr::null(), 3);
    write_pty_callback(handle(TERM), userdata, b"x".as_ptr(), 0);
    write_pty_callback(handle(TERM), std::ptr::null_mut(), b"x".as_ptr(), 1);
    write_pty_callback(handle(TERM), userdata, b"abc".as_ptr(), 3);
    let responses = state.data.lock().unwrap_or_else(PoisonError::into_inner).responses.clone();
    assert_eq!(responses, vec![b"abc".to_vec()]);
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn size_and_device_callbacks_fill_geometry_or_return_false() {
    let state = test_callback_state();
    let userdata = (&state as *const CallbackState).cast_mut().cast::<c_void>();
    let mut out = GhosttySizeReportSize::default();
    assert!(size_callback(handle(TERM), userdata, &mut out));
    assert_eq!((out.rows, out.columns, out.cell_width, out.cell_height), (24, 80, 10, 20));
    assert!(!size_callback(handle(TERM), userdata, std::ptr::null_mut()));
    assert!(!size_callback(handle(TERM), std::ptr::null_mut(), &mut out));
    let before = device_attribute_calls();
    assert!(!device_attributes_callback(handle(TERM), userdata, std::ptr::null_mut()));
    let mut attrs = 0u64;
    assert!(!device_attributes_callback(handle(TERM), userdata, (&mut attrs as *mut u64).cast()));
    assert_eq!(device_attribute_calls(), before + 2);
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn program_status_callback_maps_states_labels_controls_and_clear() {
    let state = test_callback_state();
    let userdata = (&state as *const CallbackState).cast_mut().cast::<c_void>();
    let cases = [
        (0, Osc7501Kind::Idle),
        (1, Osc7501Kind::Working),
        (2, Osc7501Kind::Done),
        (3, Osc7501Kind::Blocked),
        (4, Osc7501Kind::Failed),
    ];
    for (raw, kind) in cases {
        program_status_callback(handle(TERM), userdata, &report(raw, b"Title", b"Msg"));
        let osc = locked_osc(&state).expect("status");
        assert_eq!((osc.kind, osc.label.as_deref()), (kind, Some("Msg")));
    }
    program_status_callback(handle(TERM), userdata, &report(1, b"Title", b""));
    assert_eq!(locked_osc(&state).and_then(|s| s.label), Some("Title".into()));
    program_status_callback(handle(TERM), userdata, &report(1, b"\x01ab\x02", b""));
    assert_eq!(locked_osc(&state).and_then(|s| s.label), Some("ab".into()));
    program_status_callback(handle(TERM), userdata, &report(6, b"ignored", b""));
    assert_eq!(locked_osc(&state).map(|s| s.kind), Some(Osc7501Kind::Working));
    program_status_callback(handle(TERM), userdata, &report(5, b"", b""));
    assert_eq!(locked_osc(&state), None);
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn program_status_callback_handles_null_and_truncates_labels() {
    let state = test_callback_state();
    let userdata = (&state as *const CallbackState).cast_mut().cast::<c_void>();
    program_status_callback(handle(TERM), std::ptr::null_mut(), &report(1, b"", b""));
    program_status_callback(handle(TERM), userdata, std::ptr::null());
    let long = vec![b'x'; 140];
    program_status_callback(handle(TERM), userdata, &report(1, &long, b""));
    assert_eq!(locked_osc(&state).and_then(|s| s.label).map(|label| label.len()), Some(120));
    program_status_callback(handle(TERM), userdata, &report(1, b"", b""));
    assert_eq!(locked_osc(&state).and_then(|s| s.label), None);
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn pure_helpers_cover_error_and_string_boundaries() {
    assert_eq!(sys_result(0, 0), Ok(()));
    assert!(sys_result(1, 0).expect_err("userdata failure").contains("userdata=1"));
    assert!(sys_result(0, 1).expect_err("decode failure").contains("decode=1"));
    assert!(check(0, "op").is_ok());
    assert!(check(-1, "op").expect_err("op failure").contains("ghostty op failed (-1)"));
    assert_eq!(wire_string(GhosttyString::default()), "");
    assert_eq!(wire_string(GhosttyString { ptr: std::ptr::null(), len: 5 }), "");
    assert_eq!(wire_string(GhosttyString { ptr: b"x".as_ptr(), len: 0 }), "");
    assert_eq!(wire_string(gstring(b"ok")), "ok");
    assert_eq!(wire_string(gstring(&[0xff])), "\u{fffd}");
    assert_eq!(clean_label(""), None);
    assert_eq!(clean_label("a\nb").as_deref(), Some("ab"));
    assert_eq!(clean_label(&"z".repeat(130)).map(|s| s.len()), Some(120));
    assert_eq!(
        rgb(GhosttyColorRgb { r: 1, g: 2, b: 3 }),
        lapis_desktop::services::TerminalColor::new(1, 2, 3)
    );
    assert_eq!(program_kind(5), None);
    assert_eq!(program_kind(99), None);
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn pure_mappings_cover_styles_cursors_layers_and_modes() {
    assert_eq!(cursor_shape(0), TerminalCursorShape::Beam);
    assert_eq!(cursor_shape(1), TerminalCursorShape::Block);
    assert_eq!(cursor_shape(2), TerminalCursorShape::Underline);
    assert_eq!(cursor_shape(3), TerminalCursorShape::HollowBlock);
    assert_eq!(cursor_shape(99), TerminalCursorShape::Block);
    assert_eq!(map_layer(0), TerminalGraphicLayer::BelowCellBackground);
    assert_eq!(map_layer(1), TerminalGraphicLayer::BelowText);
    assert_eq!(map_layer(2), TerminalGraphicLayer::AboveText);
    assert_eq!(map_layer(99), TerminalGraphicLayer::BelowText);
    let cases = [
        (1, true, false, false, false, false, false, false),
        (2, false, true, false, false, false, false, false),
        (4, false, false, true, false, false, false, false),
        (16, false, false, false, true, false, false, false),
        (32, false, false, false, false, false, true, false),
        (64, false, false, false, false, false, false, false),
        (0x100, false, false, false, false, true, false, false),
    ];
    for (flags, bold, italic, dim, inverse, underline, hidden, strikeout) in cases {
        let (font, decor, layout) = map_style(flags);
        assert_eq!((font.bold, font.italic, font.dim), (bold, italic, dim), "flags {flags:#x}");
        assert_eq!((decor.inverse, decor.underline), (inverse, underline), "flags {flags:#x}");
        assert_eq!((layout.hidden, layout.wide, layout.wide_spacer), (hidden, false, false));
        assert!(!decor.strikeout || flags == 64 || strikeout, "flags {flags:#x}");
    }
    let (_, decor, _) = map_style(64);
    assert!(decor.strikeout);
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn png_red_blue() -> Vec<u8> {
    let image = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).expect("image");
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("png encode");
    bytes
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn png_bounds_helpers_cover_exact_limits() {
    assert!(!png_input_ok(0));
    assert!(png_input_ok(1));
    assert!(png_input_ok(64 * 1024 * 1024));
    assert!(!png_input_ok(64 * 1024 * 1024 + 1));
    assert!(!png_dims_ok(0, 1));
    assert!(!png_dims_ok(1, 0));
    assert!(png_dims_ok(4000, 4000));
    assert!(!png_dims_ok(4001, 4000));
    assert!(png_dims_ok(16_000_000, 1));
    assert!(!png_dims_ok(16_000_001, 1));
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn png_decode_rgba_validates_input_and_returns_straight_rows() {
    let png = png_red_blue();
    let decoded = decode_png_rgba(&png).expect("decode");
    assert_eq!((decoded.width, decoded.height), (2, 1));
    assert_eq!(decoded.bytes, vec![255, 0, 0, 255, 0, 0, 255, 255]);
    assert!(decode_png_rgba(b"not a png").is_none());
    assert!(decode_png_rgba(&[]).is_none());
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn decode_png_callback_allocates_with_ghostty_alloc_and_handles_rejections() {
    reset_fake();
    let loaded = fake_loaded();
    let png = png_red_blue();
    let out = decode_png_for_test(&loaded, std::ptr::null(), png.as_ptr(), png.len()).expect("decoded");
    assert_eq!((out.width, out.height, out.data_len), (2, 1, 8));
    // SAFETY: ghostty_alloc returned out.data for out.data_len bytes.
    let bytes = unsafe { std::slice::from_raw_parts(out.data, out.data_len) };
    assert_eq!(bytes, [255, 0, 0, 255, 0, 0, 255, 255]);
    // SAFETY: free the test allocation with the libc allocator used by fake_alloc.
    unsafe { libc::free(out.data.cast()) };
    assert!(decode_png_for_test(&loaded, std::ptr::null(), b"bad".as_ptr(), 3).is_none());
    let context = DecodeContext { loaded: Arc::clone(&loaded) };
    let userdata = (&context as *const DecodeContext).cast_mut().cast::<c_void>();
    let mut target = GhosttySysImage::default();
    assert!(!decode_png_callback(userdata, std::ptr::null(), std::ptr::null(), 0, &mut target));
    assert!(!decode_png_callback(userdata, std::ptr::null(), std::ptr::null(), 1, &mut target));
    assert!(!decode_png_callback(userdata, std::ptr::null(), png.as_ptr(), 0, &mut target));
    let huge = 64 * 1024 * 1024 + 1;
    assert!(!decode_png_callback(userdata, std::ptr::null(), png.as_ptr(), huge, &mut target));
    assert!(!decode_png_callback(
        std::ptr::null_mut(),
        std::ptr::null(),
        png.as_ptr(),
        png.len(),
        &mut target
    ));
    assert!(!decode_png_callback(userdata, std::ptr::null(), png.as_ptr(), png.len(), std::ptr::null_mut()));
    with_fake(|state| state.alloc_fail = 1);
    assert!(decode_png_for_test(&loaded, std::ptr::null(), png.as_ptr(), png.len()).is_none());
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn convert_bgra_handles_rgb_rgba_gray_gray_alpha_and_errors() {
    let bytes = |format, pixels: &[u8], width, height| {
        convert_bgra(format, pixels, width, height).map(|image| (image.width, image.height, image.bytes))
    };
    assert_eq!(bytes(0, &[255, 0, 0, 0, 0, 255], 2, 1), Some((2, 1, vec![0, 0, 255, 255, 255, 0, 0, 255])));
    assert_eq!(bytes(1, &[10, 20, 30, 40], 1, 1), Some((1, 1, vec![30, 20, 10, 40])));
    assert_eq!(bytes(3, &[90, 70], 1, 1), Some((1, 1, vec![90, 90, 90, 70])));
    assert_eq!(bytes(4, &[33], 1, 1), Some((1, 1, vec![33, 33, 33, 255])));
    assert_eq!(bytes(2, &[0], 1, 1), None);
    assert_eq!(bytes(0, &[1, 2, 3], 0, 1), None);
    assert_eq!(bytes(0, &[1, 2, 3], 2, 1), None);
    assert_eq!(bytes(0, &[1, 2], 1, 1), None);
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn cell(text: &str) -> FakeCell {
    FakeCell { text: text.into(), ..FakeCell::default() }
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn engine_feed_responses_resize_and_live_callbacks() {
    reset_fake();
    let mut engine = fake_engine(80, 24, Path::new("/tmp"));
    with_fake(|state| {
        state.emit_response = Some(b"pong".to_vec());
        state.emit_status = Some((1, b"Build".to_vec(), b"Working".to_vec()));
        state.callbacks = 3;
        state.storage_limit_query = 4242;
    });
    engine.feed(b"abc");
    assert_eq!(engine.take_responses(), vec![b"pong".to_vec()]);
    assert!(engine.take_responses().is_empty());
    with_fake(|state| {
        assert_eq!(state.vt_write_calls, 1);
        assert_eq!(state.last_write, b"abc");
        assert_eq!(state.last_size_ok, Some(true));
        let size = state.last_size.expect("size callback");
        assert_eq!((size.rows, size.columns, size.cell_width, size.cell_height), (24, 80, 10, 20));
        assert_eq!(state.last_attrs, Some(false));
    });
    assert_eq!(engine.storage_limit_bytes(), 4242);
    engine.resize(100, 30, 9, 18);
    with_fake(|state| {
        assert_eq!(state.resize_calls, 2);
        assert_eq!(state.resize_dims, Some((100, 30, 9, 18)));
    });
    engine.feed(b"x");
    let snapshot = engine.snapshot();
    assert_eq!((snapshot.cols, snapshot.rows), (100, 30));
    assert_eq!(snapshot.revision, 3, "feed + resize + tick-less snapshot revision");
    assert_eq!(snapshot.osc7501.as_ref().map(|s| s.kind), Some(Osc7501Kind::Working));
    assert_eq!(snapshot.osc7501.as_ref().and_then(|s| s.label.as_deref()), Some("Working"));
    with_fake(|state| {
        let size = state.last_size.expect("resized size");
        assert_eq!((size.rows, size.columns, size.cell_width, size.cell_height), (30, 100, 9, 18));
        assert_eq!(state.update_calls, 1);
    });
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn setup_snapshot_fake() {
    reset_fake();
    with_fake(|state| {
        let mut styled = cell("A");
        styled.flags = 1 | 2 | 4 | 16 | 32 | 64 | 0x100;
        styled.bg = Some(GhosttyColorRgb { r: 10, g: 20, b: 30 });
        styled.fg = Some(GhosttyColorRgb { r: 40, g: 50, b: 60 });
        let mut broken = cell("Z");
        broken.fail_text_copy = true;
        let mut second = cell("B");
        second.fg = Some(GhosttyColorRgb { r: 9, g: 8, b: 7 });
        state.rows = vec![FakeRow { cells: vec![styled, cell("")] }, FakeRow { cells: vec![broken, second] }];
        state.bg = GhosttyColorRgb { r: 7, g: 8, b: 9 };
        state.fg = GhosttyColorRgb { r: 1, g: 2, b: 3 };
        let mut palette = vec![GhosttyColorRgb::default(); 256];
        if let Some(slot) = palette.get_mut(5) {
            *slot = GhosttyColorRgb { r: 11, g: 12, b: 13 };
        }
        state.palette = palette;
        state.cursor_style = 2;
        state.cursor_visible = 1;
        state.cursor_has_value = 1;
        state.cursor_x = 1;
        state.cursor_y = 1;
        state.kitty_flags = 0x2a;
        state.enabled_modes = vec![1, 2004, 1002, 1006, 1016];
        state.scrollback_rows = 77;
    });
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn snapshot_reads_rows_styles_colors_cursor_modes_and_palette() {
    setup_snapshot_fake();
    let mut engine = fake_engine(2, 2, Path::new("/tmp"));
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.lines.len(), 2);
    let first = snapshot.lines.first().expect("row zero");
    let styled = first.cells.first().expect("cell zero");
    assert_eq!(styled.text, "A");
    assert!(styled.font.bold && styled.font.italic && styled.font.dim);
    assert!(styled.decor.inverse && styled.decor.underline && styled.decor.strikeout);
    assert!(styled.layout.hidden && !styled.layout.wide && !styled.layout.wide_spacer);
    assert_eq!(styled.foreground, lapis_desktop::services::TerminalColor::new(40, 50, 60));
    assert_eq!(styled.background, lapis_desktop::services::TerminalColor::new(10, 20, 30));
    let empty = first.cells.get(1).expect("empty cell");
    assert_eq!(empty.text, "");
    assert_eq!(empty.background, snapshot.default_background);
    assert_eq!(empty.foreground, snapshot.default_foreground);
    assert_eq!(snapshot.default_background, lapis_desktop::services::TerminalColor::new(7, 8, 9));
    assert_eq!(snapshot.default_foreground, lapis_desktop::services::TerminalColor::new(1, 2, 3));
    assert_eq!(snapshot.palette.len(), 256);
    assert_eq!(snapshot.palette.get(5), Some(&lapis_desktop::services::TerminalColor::new(11, 12, 13)));
    let second = snapshot.lines.get(1).expect("row one");
    assert_eq!(second.cells.first().map(|c| c.text.as_str()), Some(""));
    assert_eq!(second.cells.get(1).map(|c| c.text.as_str()), Some("B"));
    assert_eq!((snapshot.cursor.col, snapshot.cursor.row, snapshot.cursor.visible), (1, 1, true));
    assert_eq!(snapshot.cursor.shape, TerminalCursorShape::Underline);
    assert_eq!(snapshot.modes.kitty_keyboard_flags, 0x2a);
    assert!(snapshot.modes.input.application_cursor && snapshot.modes.input.bracketed_paste);
    assert!(!snapshot.modes.input.focus_events);
    assert!(!snapshot.modes.mouse.mouse_report_click && snapshot.modes.mouse.mouse_drag);
    assert!(!snapshot.modes.mouse.mouse_motion && snapshot.modes.screen.sgr_mouse);
    assert!(snapshot.modes.screen.sgr_pixels);
    assert!(!snapshot.modes.screen.alternate_screen);
    assert_eq!(snapshot.scrollback_lines, 77);
    with_fake(|state| {
        assert_eq!(state.requested_modes, vec![1, 2004, 1004, 1000, 1002, 1003, 1006, 1016, 1049]);
        assert_eq!(state.cells_selected, vec![0, 1, 0, 1]);
    });
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn snapshot_fallbacks_cover_hidden_cursor_mode_failure_and_row_errors() {
    reset_fake();
    with_fake(|state| {
        state.rows = vec![FakeRow { cells: vec![cell("x")] }, FakeRow { cells: vec![cell("y")] }];
        state.fail_row_get_row = Some(0);
        state.cursor_style = 0;
        state.cursor_visible = 0;
        state.cursor_has_value = 0;
        state.cursor_x = 9;
        state.cursor_y = 9;
        state.mode_result = FAILED;
        state.enabled_modes = vec![1, 2004, 1004, 1000, 1002, 1003, 1006, 1049];
        state.color_fail_key = Some(5);
    });
    let mut engine = fake_engine(1, 2, Path::new("/tmp"));
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.lines.len(), 1);
    assert_eq!(snapshot.lines.first().and_then(|r| r.cells.first()).map(|c| c.text.as_str()), Some("y"));
    assert_eq!((snapshot.cursor.col, snapshot.cursor.row, snapshot.cursor.visible), (0, 0, false));
    assert_eq!(snapshot.cursor.shape, TerminalCursorShape::Hidden);
    assert!(!snapshot.modes.input.application_cursor && !snapshot.modes.screen.sgr_mouse);
    assert_eq!(snapshot.default_background, lapis_desktop::services::TerminalColor::new(30, 31, 41));
    with_fake(|state| state.fail_render_get_key = Some(4));
    assert!(engine.snapshot().lines.is_empty());
    with_fake(|state| {
        state.fail_render_get_key = None;
        state.color_fail_key = Some(6);
    });
    let fallback_fg = engine.snapshot();
    assert_eq!(fallback_fg.default_foreground, lapis_desktop::services::TerminalColor::new(216, 222, 233));
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn graphics_placement(image_id: u32, generation: u64) -> FakePlacement {
    FakePlacement {
        protocol: 0,
        image_id,
        generation,
        layer: 2,
        z: -3,
        col: -1,
        row: 2,
        grid_cols: 3,
        grid_rows: 1,
        offset_x: 5,
        offset_y: 6,
        pixel_width: 20,
        pixel_height: 10,
        source_x: 1,
        source_y: 2,
        source_width: 3,
        source_height: 4,
        placement_id: 7,
    }
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn setup_graphics_fake() {
    reset_fake();
    with_fake(|state| {
        state.images = vec![
            FakeImage { id: 1, width: 2, height: 1, format: 0, pixels: vec![255, 0, 0, 0, 0, 255] },
            FakeImage { id: 2, width: 1, height: 1, format: 1, pixels: vec![10, 20, 30, 40] },
            FakeImage { id: 3, width: 1, height: 1, format: 4, pixels: vec![77] },
            FakeImage { id: 4, width: 1, height: 1, format: 2, pixels: vec![1, 2, 3] },
            FakeImage { id: 5, width: 1, height: 1, format: 4, pixels: Vec::new() },
        ];
        let first = graphics_placement(1, 100);
        let mut duplicate = first.clone();
        duplicate.placement_id = 8;
        let mut next_generation = first.clone();
        next_generation.generation = 101;
        next_generation.placement_id = 9;
        let mut rgba = graphics_placement(2, 200);
        rgba.layer = 1;
        rgba.placement_id = 10;
        let mut gray = graphics_placement(3, 300);
        gray.layer = 0;
        gray.placement_id = 11;
        let mut non_kitty = graphics_placement(1, 100);
        non_kitty.protocol = 1;
        let missing = graphics_placement(99, 400);
        let bad_format = graphics_placement(4, 500);
        let empty_pixels = graphics_placement(5, 600);
        state.placements =
            vec![first, duplicate, next_generation, rgba, gray, non_kitty, missing, bad_format, empty_pixels];
    });
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn snapshot_extracts_graphics_from_render_iterator_with_generation_cache() {
    setup_graphics_fake();
    let mut engine = fake_engine(4, 2, Path::new("/tmp"));
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.graphics.len(), 5);
    let first = snapshot.graphics.first().expect("first graphic");
    assert_eq!((first.image_id, first.placement_id, first.generation), (1, 7, 100));
    assert_eq!(first.layer, TerminalGraphicLayer::AboveText);
    assert_eq!((first.z_index, first.viewport_col, first.viewport_row), (-3, -1, 2));
    assert_eq!((first.grid_cols, first.grid_rows), (3, 1));
    assert_eq!((first.cell_offset_x, first.cell_offset_y), (5, 6));
    assert_eq!((first.pixel_width, first.pixel_height), (20, 10));
    assert_eq!((first.source_x, first.source_y, first.source_width, first.source_height), (1, 2, 3, 4));
    assert_eq!((first.width, first.height), (2, 1));
    assert_eq!(first.bgra, vec![0, 0, 255, 255, 255, 0, 0, 255]);
    assert_eq!(snapshot.graphics.get(1).map(|g| g.placement_id), Some(8));
    let next = snapshot.graphics.get(2).expect("new generation");
    assert_eq!((next.generation, next.placement_id), (101, 9));
    let rgba = snapshot.graphics.get(3).expect("rgba graphic");
    assert_eq!(
        (rgba.image_id, rgba.layer, rgba.bgra.clone()),
        (2, TerminalGraphicLayer::BelowText, vec![30, 20, 10, 40])
    );
    let gray = snapshot.graphics.get(4).expect("gray graphic");
    assert_eq!(
        (gray.image_id, gray.layer, gray.bgra.clone()),
        (3, TerminalGraphicLayer::BelowCellBackground, vec![77, 77, 77, 255])
    );
    with_fake(|state| {
        let reads = |id: u32| state.image_pixel_reads.iter().filter(|(got, _)| *got == id).count();
        assert_eq!(reads(1), 2, "generation-keyed cache: one read per id+generation");
        assert_eq!(reads(2), 1);
        assert_eq!(reads(3), 1);
    });
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn graphics_snapshot_handles_iterator_failures_and_null_handles() {
    reset_fake();
    let mut engine = fake_engine(4, 2, Path::new("/tmp"));
    with_fake(|state| state.fail_render_get_key = Some(22));
    assert!(engine.snapshot().graphics.is_empty());
    with_fake(|state| {
        state.fail_render_get_key = None;
        state.graphics_get_result = FAILED;
    });
    assert!(engine.snapshot().graphics.is_empty());
    with_fake(|state| {
        state.graphics_get_result = 0;
        state.graphics_handle = Some(0);
        state.images = vec![FakeImage { id: 1, width: 1, height: 1, format: 4, pixels: vec![7] }];
        state.placements = vec![graphics_placement(1, 5)];
    });
    assert!(engine.snapshot().graphics.is_empty());
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn animation_tick_returns_next_time_and_handles_missing_graphics() {
    reset_fake();
    let mut engine = fake_engine(4, 2, Path::new("/tmp"));
    with_fake(|state| state.animation_next = Some(1500));
    assert_eq!(engine.tick_animations(1000), Some(1500));
    with_fake(|state| assert_eq!(state.animation_now, Some(1000)));
    assert_eq!(engine.snapshot().revision, 1);
    with_fake(|state| state.animation_next = None);
    assert_eq!(engine.tick_animations(2000), None);
    assert_eq!(engine.snapshot().revision, 1);
    with_fake(|state| state.graphics_get_result = FAILED);
    assert_eq!(engine.tick_animations(3000), None);
    with_fake(|state| {
        state.graphics_get_result = 0;
        state.graphics_handle = Some(0);
        state.animation_next = Some(5000);
    });
    assert_eq!(engine.tick_animations(4000), None);
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn dynamic_symbols_reads_system_symbol_and_reports_missing() {
    let candidates = [
        "/usr/lib/libSystem.B.dylib",
        "/lib/x86_64-linux-gnu/libc.so.6",
        "/lib/aarch64-linux-gnu/libc.so.6",
        "/usr/lib/libc.so.6",
        "/lib/libc.so.6",
    ];
    for path in candidates {
        // SAFETY: loading a system library only to read its exported symbol table for this unit test.
        let Ok(library) = (unsafe { libloading::Library::new(path) }) else { continue };
        let symbols = DynamicSymbols(&library);
        let free: Result<extern "C" fn(*mut std::ffi::c_void), String> = symbols.typed(b"free\0");
        assert!(free.is_ok(), "system library {path} should export free");
        let missing: Result<extern "C" fn(*mut std::ffi::c_void), String> =
            symbols.typed(b"lapis_missing_symbol\0");
        let error = missing.expect_err("missing symbol must fail");
        assert!(error.contains("lapis_missing_symbol"), "{error}");
        return;
    }
    assert!(candidates.iter().any(|path| Path::new(path).exists()), "no system library candidate");
}

/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn loaded_ghostty_debug_reports_dynamic_state() {
    let loaded = fake_loaded();
    let text = format!("{loaded:?}");
    assert!(text.contains("dynamic: false"), "{text}");
}

/// # Panics
/// Panics when the child availability check fails.
#[test]
fn available_preserves_strict_override_in_subprocess() {
    let exe = std::env::current_exe().expect("current test executable");
    let output = std::process::Command::new(exe)
        .args(["--exact", "terminal::ghostty_fake::tests::availability_child_strict_override"])
        .env("LAPIS_GHOSTTY_VT_LIBRARY", "relative.dylib")
        .env_remove("LAPIS_GHOSTTY_VT_STATIC_DIR")
        .output()
        .expect("spawn child test");
    assert!(output.status.success(), "child: {}", String::from_utf8_lossy(&output.stderr));
}

/// # Panics
/// Panics when the strict override is not rejected.
#[test]
fn availability_child_strict_override() {
    if std::env::var_os("LAPIS_GHOSTTY_VT_LIBRARY").is_none() {
        return;
    }
    let error = available().expect_err("relative override must fail");
    assert!(error.contains("must be an absolute path"), "{error}");
}

/// # Panics
/// Panics when fake unknown-key assertions fail.
#[test]
fn fake_api_unknown_keys_cover_fallbacks() {
    reset_fake();
    let mut out = 0u64;
    let out_ptr = (&mut out as *mut u64).cast::<c_void>();
    assert_eq!(fake_render_get(handle(RENDER), 999, out_ptr), FAILED);
    with_fake(|state| {
        state.placements = vec![graphics_placement(1, 1)];
        state.image_index = 0;
        state.rows = vec![FakeRow { cells: vec![cell("x")] }];
        state.row_index = 0;
        state.cells_x = 0;
    });
    assert_eq!(fake_image_get(handle(IMAGES), 999, out_ptr), FAILED);
    assert_eq!(fake_cells_get(handle(CELLS), 999, out_ptr), FAILED);
}

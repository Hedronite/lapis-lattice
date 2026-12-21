//! C ABI boundary for pinned `libghostty-vt 1.1.0`.
//!
//! The engine talks to a function-pointer vtable: dynamic loading uses
//! `libloading` (strict `LAPIS_GHOSTTY_VT_LIBRARY` override, then app bundle
//! candidates), optional static linkage uses `terminal-ghostty`, and unit tests
//! substitute a fake C-ABI table. No other module calls foreign symbols.

use std::ffi::{OsStr, c_void};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) const GHOSTTY_SUCCESS: i32 = 0;

pub(crate) type GhosttyTerminal = *mut c_void;
pub(crate) type GhosttyRenderState = *mut c_void;
pub(crate) type GhosttyRowIterator = *mut c_void;
pub(crate) type GhosttyCells = *mut c_void;
pub(crate) type GhosttyImageIterator = *mut c_void;
pub(crate) type GhosttyKittyGraphics = *mut c_void;
pub(crate) type GhosttyKittyImage = *const c_void;

#[derive(Clone, Copy)]
pub(crate) struct Geometry {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    pub(crate) cell_width: u32,
    pub(crate) cell_height: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct ImageData {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bytes: Vec<u8>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GhosttyColorRgb {
    pub(crate) r: u8,
    pub(crate) g: u8,
    pub(crate) b: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GhosttyString {
    pub(crate) ptr: *const u8,
    pub(crate) len: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GhosttyBuffer {
    pub(crate) ptr: *mut u8,
    pub(crate) cap: usize,
    pub(crate) len: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GhosttyStyleColor {
    pub(crate) tag: u8,
    pub(crate) value: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GhosttyStyle {
    pub(crate) fg_color: GhosttyStyleColor,
    pub(crate) bg_color: GhosttyStyleColor,
    pub(crate) underline_color: GhosttyStyleColor,
    pub(crate) flags: u16,
    pub(crate) reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GhosttySizeReportSize {
    pub(crate) rows: u16,
    pub(crate) columns: u16,
    pub(crate) cell_width: u32,
    pub(crate) cell_height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GhosttyTerminalModeConfig {
    pub(crate) mode: u16,
    pub(crate) value: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct GhosttyProgramStatus {
    pub(crate) state: i32,
    pub(crate) kind: i32,
    pub(crate) progress: i8,
    pub(crate) _padding: [u8; 7],
    pub(crate) id: GhosttyString,
    pub(crate) app: GhosttyString,
    pub(crate) title: GhosttyString,
    pub(crate) message: GhosttyString,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GhosttySysImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) data: *mut u8,
    pub(crate) data_len: usize,
}

pub(crate) type SysSetFn = unsafe extern "C" fn(i32, *const c_void) -> i32;
pub(crate) type AllocFn = unsafe extern "C" fn(*const c_void, usize) -> *mut u8;
pub(crate) type TerminalNewFn = unsafe extern "C" fn(*const c_void, *mut GhosttyTerminal, u16, u16) -> i32;
pub(crate) type TerminalFreeFn = unsafe extern "C" fn(GhosttyTerminal);
pub(crate) type TerminalResizeFn = unsafe extern "C" fn(GhosttyTerminal, u16, u16, u32, u32) -> i32;
pub(crate) type TerminalSetFn = unsafe extern "C" fn(GhosttyTerminal, i32, *const c_void) -> i32;
pub(crate) type VtWriteFn = unsafe extern "C" fn(GhosttyTerminal, *const u8, usize);
pub(crate) type TerminalGetFn = unsafe extern "C" fn(GhosttyTerminal, i32, *mut c_void) -> i32;
pub(crate) type RenderNewFn = unsafe extern "C" fn(*const c_void, *mut GhosttyRenderState) -> i32;
pub(crate) type RenderFreeFn = unsafe extern "C" fn(GhosttyRenderState);
pub(crate) type RenderUpdateFn = unsafe extern "C" fn(GhosttyRenderState, GhosttyTerminal) -> i32;
pub(crate) type RenderGetFn = unsafe extern "C" fn(GhosttyRenderState, i32, *mut c_void) -> i32;
pub(crate) type RowNewFn = unsafe extern "C" fn(*const c_void, *mut GhosttyRowIterator) -> i32;
pub(crate) type RowFreeFn = unsafe extern "C" fn(GhosttyRowIterator);
pub(crate) type RowNextFn = unsafe extern "C" fn(GhosttyRowIterator) -> bool;
pub(crate) type RowGetFn = unsafe extern "C" fn(GhosttyRowIterator, i32, *mut c_void) -> i32;
pub(crate) type CellsNewFn = unsafe extern "C" fn(*const c_void, *mut GhosttyCells) -> i32;
pub(crate) type CellsFreeFn = unsafe extern "C" fn(GhosttyCells);
pub(crate) type CellsSelectFn = unsafe extern "C" fn(GhosttyCells, u16) -> i32;
pub(crate) type CellsGetFn = unsafe extern "C" fn(GhosttyCells, i32, *mut c_void) -> i32;
pub(crate) type ImageNewFn = unsafe extern "C" fn(*const c_void, *mut GhosttyImageIterator) -> i32;
pub(crate) type ImageFreeFn = unsafe extern "C" fn(GhosttyImageIterator);
pub(crate) type ImageNextFn = unsafe extern "C" fn(GhosttyImageIterator) -> bool;
pub(crate) type ImageGetFn = unsafe extern "C" fn(GhosttyImageIterator, i32, *mut c_void) -> i32;
pub(crate) type KittyGraphicsImageFn = unsafe extern "C" fn(GhosttyKittyGraphics, u32) -> GhosttyKittyImage;
pub(crate) type KittyImageGetFn = unsafe extern "C" fn(GhosttyKittyImage, i32, *mut c_void) -> i32;
pub(crate) type KittyAnimationTickFn = unsafe extern "C" fn(GhosttyKittyGraphics, u64, *mut u64) -> i32;

/// Typed symbol source (dynamic library or fake test table).
pub(crate) trait SymbolTable {
    /// Resolve one typed C symbol.
    ///
    /// # Errors
    /// Returns an error when the symbol is absent or has the wrong type.
    fn typed<T: Copy + 'static>(&self, name: &[u8]) -> Result<T, String>;
}

/// Function-pointer vtable for the `libghostty-vt 1.1.0` C ABI.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GhosttyApi {
    pub(crate) sys_set: SysSetFn,
    pub(crate) alloc: AllocFn,
    pub(crate) terminal_new: TerminalNewFn,
    pub(crate) terminal_free: TerminalFreeFn,
    pub(crate) terminal_resize: TerminalResizeFn,
    pub(crate) terminal_set: TerminalSetFn,
    pub(crate) terminal_vt_write: VtWriteFn,
    pub(crate) terminal_get: TerminalGetFn,
    pub(crate) render_state_new: RenderNewFn,
    pub(crate) render_state_free: RenderFreeFn,
    pub(crate) render_state_update: RenderUpdateFn,
    pub(crate) render_state_get: RenderGetFn,
    pub(crate) row_iterator_new: RowNewFn,
    pub(crate) row_iterator_free: RowFreeFn,
    pub(crate) row_iterator_next: RowNextFn,
    pub(crate) row_get: RowGetFn,
    pub(crate) cells_new: CellsNewFn,
    pub(crate) cells_free: CellsFreeFn,
    pub(crate) cells_select: CellsSelectFn,
    pub(crate) cells_get: CellsGetFn,
    pub(crate) image_iterator_new: ImageNewFn,
    pub(crate) image_iterator_free: ImageFreeFn,
    pub(crate) image_iterator_next: ImageNextFn,
    pub(crate) image_get: ImageGetFn,
    pub(crate) kitty_graphics_image: KittyGraphicsImageFn,
    pub(crate) kitty_image_get: KittyImageGetFn,
    pub(crate) kitty_animation_tick: KittyAnimationTickFn,
}

impl GhosttyApi {
    /// Build the vtable from a typed symbol source.
    ///
    /// # Errors
    /// Returns an error when any pinned symbol is missing.
    pub(crate) fn from_loader(loader: &impl SymbolTable) -> Result<Self, String> {
        macro_rules! sym {
            ($name:literal, $ty:ty) => {
                loader.typed::<$ty>($name)?
            };
        }
        Ok(Self {
            sys_set: sym!(b"ghostty_sys_set\0", SysSetFn),
            alloc: sym!(b"ghostty_alloc\0", AllocFn),
            terminal_new: sym!(b"ghostty_terminal_new\0", TerminalNewFn),
            terminal_free: sym!(b"ghostty_terminal_free\0", TerminalFreeFn),
            terminal_resize: sym!(b"ghostty_terminal_resize\0", TerminalResizeFn),
            terminal_set: sym!(b"ghostty_terminal_set\0", TerminalSetFn),
            terminal_vt_write: sym!(b"ghostty_terminal_vt_write\0", VtWriteFn),
            terminal_get: sym!(b"ghostty_terminal_get\0", TerminalGetFn),
            render_state_new: sym!(b"ghostty_render_state_new\0", RenderNewFn),
            render_state_free: sym!(b"ghostty_render_state_free\0", RenderFreeFn),
            render_state_update: sym!(b"ghostty_render_state_update\0", RenderUpdateFn),
            render_state_get: sym!(b"ghostty_render_state_get\0", RenderGetFn),
            row_iterator_new: sym!(b"ghostty_render_state_row_iterator_new\0", RowNewFn),
            row_iterator_free: sym!(b"ghostty_render_state_row_iterator_free\0", RowFreeFn),
            row_iterator_next: sym!(b"ghostty_render_state_row_iterator_next\0", RowNextFn),
            row_get: sym!(b"ghostty_render_state_row_get\0", RowGetFn),
            cells_new: sym!(b"ghostty_render_state_row_cells_new\0", CellsNewFn),
            cells_free: sym!(b"ghostty_render_state_row_cells_free\0", CellsFreeFn),
            cells_select: sym!(b"ghostty_render_state_row_cells_select\0", CellsSelectFn),
            cells_get: sym!(b"ghostty_render_state_row_cells_get\0", CellsGetFn),
            image_iterator_new: sym!(b"ghostty_render_state_image_iterator_new\0", ImageNewFn),
            image_iterator_free: sym!(b"ghostty_render_state_image_iterator_free\0", ImageFreeFn),
            image_iterator_next: sym!(b"ghostty_render_state_image_iterator_next\0", ImageNextFn),
            image_get: sym!(b"ghostty_render_state_image_get\0", ImageGetFn),
            kitty_graphics_image: sym!(b"ghostty_kitty_graphics_image\0", KittyGraphicsImageFn),
            kitty_image_get: sym!(b"ghostty_kitty_graphics_image_get\0", KittyImageGetFn),
            kitty_animation_tick: sym!(b"ghostty_kitty_graphics_animation_tick\0", KittyAnimationTickFn),
        })
    }
}

/// One loaded library plus its vtable; the `Library` handle stays resident for
/// as long as any symbol pointer can be called.
pub(crate) struct LoadedGhostty {
    pub(crate) api: GhosttyApi,
    pub(crate) _library: Option<libloading::Library>,
}

impl std::fmt::Debug for LoadedGhostty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedGhostty").field("dynamic", &self._library.is_some()).finish()
    }
}

/// Candidate paths in strict precedence order.
///
/// # Errors
/// Returns an error when the explicit override is empty or not absolute.
pub(crate) fn library_candidates(
    override_path: Option<&OsStr>,
    exe_dir: &Path,
) -> Result<Vec<PathBuf>, String> {
    if let Some(value) = override_path {
        let path = Path::new(value);
        if value.is_empty() || !path.is_absolute() {
            return Err(format!(
                "LAPIS_GHOSTTY_VT_LIBRARY must be an absolute path and load: {}",
                path.display()
            ));
        }
        return Ok(vec![path.to_path_buf()]);
    }
    #[cfg(target_os = "macos")]
    {
        const BUNDLE: &str = "../Frameworks/libghostty-vt.1.dylib";
        Ok(vec![exe_dir.join(BUNDLE), exe_dir.join("libghostty-vt.dylib")])
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(vec![exe_dir.join("libghostty-vt.so.1"), exe_dir.join("libghostty-vt.so")])
    }
}

pub(crate) struct DynamicSymbols<'a>(pub(crate) &'a libloading::Library);

impl SymbolTable for DynamicSymbols<'_> {
    /// Resolve one typed symbol from the loaded dynamic library.
    ///
    /// # Errors
    /// Returns an error when the symbol is missing.
    fn typed<T: Copy + 'static>(&self, name: &[u8]) -> Result<T, String> {
        // SAFETY: name is a NUL-terminated static libghostty-vt entry point looked up in the live handle.
        let symbol = unsafe { self.0.get::<T>(name) }.map_err(|error| {
            let text = String::from_utf8_lossy(name);
            format!("{}: {}", text.trim_end_matches('\0'), error)
        })?;
        Ok(*symbol)
    }
}

/// Open one dynamic library and resolve its vtable.
///
/// # Errors
/// Returns an error when the library cannot be opened or lacks a symbol.
fn load_library(path: &Path) -> Result<LoadedGhostty, String> {
    // SAFETY: the path is the strict absolute override or a candidate beside the executable; loading libghostty-vt is the intended native boundary.
    let library =
        unsafe { libloading::Library::new(path) }.map_err(|error| format!("{}: {error}", path.display()))?;
    let api = GhosttyApi::from_loader(&DynamicSymbols(&library))?;
    Ok(LoadedGhostty { api, _library: Some(library) })
}

/// Load the dynamic library, or fall back to the linked static table when
/// compiled with both `terminal-ghostty` and the static build hook.
///
/// # Errors
/// Returns a clear error for a bad strict override or when no library is found.
pub(crate) fn load() -> Result<Arc<LoadedGhostty>, String> {
    let override_value = std::env::var_os("LAPIS_GHOSTTY_VT_LIBRARY");
    let exe = std::env::current_exe().map_err(|error| format!("current executable: {error}"))?;
    let directory = exe.parent().ok_or_else(|| "current executable has no directory".to_string())?;
    load_with(override_value.as_deref(), directory)
}

/// Load from explicit override and executable directory inputs.
///
/// # Errors
/// Returns a clear error for a bad strict override or when no library is found.
pub(crate) fn load_with(
    override_value: Option<&OsStr>,
    directory: &Path,
) -> Result<Arc<LoadedGhostty>, String> {
    let candidates = library_candidates(override_value, directory)?;
    let mut last_error = String::new();
    for path in candidates {
        match load_library(&path) {
            Ok(loaded) => return Ok(Arc::new(loaded)),
            Err(error) => last_error = error,
        }
    }
    if override_value.is_some() {
        return Err(format!("LAPIS_GHOSTTY_VT_LIBRARY could not be loaded: {last_error}"));
    }
    #[cfg(all(feature = "terminal-ghostty", lapis_ghostty_static))]
    return Ok(Arc::new(LoadedGhostty { api: static_api(), _library: None }));
    #[cfg(not(all(feature = "terminal-ghostty", lapis_ghostty_static)))]
    Err(format!("libghostty-vt 1.1.0 was not found ({last_error})"))
}

/// Interpret a load result for Auto fallback while preserving strict override errors.
///
/// # Errors
/// Returns the loader error when a strict override was set.
pub(crate) fn availability_from(load_result: Result<(), String>, override_set: bool) -> Result<bool, String> {
    match load_result {
        Ok(()) => Ok(true),
        Err(error) if override_set => Err(error),
        Err(_) => Ok(false),
    }
}

#[cfg(lapis_ghostty_static)]
include!(concat!(env!("OUT_DIR"), "/ghostty_static.rs"));

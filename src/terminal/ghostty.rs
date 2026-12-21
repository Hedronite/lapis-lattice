//! `GhosttyEngine`: `libghostty-vt 1.1.0` VT backend with full Kitty graphics.
//!
//! All foreign calls go through [`super::ghostty_abi::GhosttyApi`]. Rendering
//! reads only `GHOSTTY_RENDER_STATE_DATA_IMAGE_ITERATOR` (22) and resolves pixels
//! through `GHOSTTY_TERMINAL_DATA_KITTY_GRAPHICS` (30), keyed by the render
//! state's `IMAGE_DATA_GENERATION`.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, PoisonError};

use lapis_desktop::services::{
    TerminalCaps, TerminalCell, TerminalCellLayout, TerminalColor, TerminalCursor, TerminalCursorShape,
    TerminalDecor, TerminalEngineKind, TerminalFeatureCaps, TerminalFont, TerminalGraphic,
    TerminalGraphicLayer, TerminalInputModes, TerminalModes, TerminalMouseModes, TerminalRow,
    TerminalScreenModes, TerminalSnapshot,
};

use super::engine::TerminalEngine;
use super::ghostty_abi::{
    GHOSTTY_SUCCESS, GhosttyApi, GhosttyBuffer, GhosttyCells, GhosttyColorRgb, GhosttyImageIterator,
    GhosttyKittyGraphics, GhosttyKittyImage, GhosttyRenderState, GhosttyRowIterator, GhosttyString,
    GhosttyStyle, GhosttyTerminal, GhosttyTerminalModeConfig, LoadedGhostty, load,
};
pub(crate) use super::ghostty_abi::{Geometry, ImageData};
pub(crate) use super::ghostty_callbacks::*;

const OPT_USERDATA: i32 = 1;
const OPT_WRITE_PTY: i32 = 2;
const OPT_SIZE: i32 = 7;
const OPT_DEVICE_ATTRIBUTES: i32 = 9;
const OPT_STORAGE_LIMIT: i32 = 16;
const OPT_MEDIUM_FILE: i32 = 17;
const OPT_MEDIUM_TEMP_FILE: i32 = 18;
const OPT_MEDIUM_SHARED_MEM: i32 = 19;
const OPT_PROGRAM_STATUS: i32 = 47;

const DATA_KITTY_KEYBOARD_FLAGS: i32 = 8;
const DATA_SCROLLBACK_ROWS: i32 = 15;
const DATA_KITTY_GRAPHICS: i32 = 30;
#[cfg(test)]
const DATA_KITTY_IMAGE_STORAGE_LIMIT: i32 = 26;
const DATA_MODE: i32 = 37;

const RENDER_ROW_ITERATOR: i32 = 4;
const RENDER_COLOR_BACKGROUND: i32 = 5;
const RENDER_COLOR_FOREGROUND: i32 = 6;
const RENDER_COLOR_PALETTE: i32 = 9;
const RENDER_CURSOR_STYLE: i32 = 10;
const RENDER_CURSOR_VISIBLE: i32 = 11;
const RENDER_CURSOR_HAS_VALUE: i32 = 14;
const RENDER_CURSOR_X: i32 = 15;
const RENDER_CURSOR_Y: i32 = 16;
const RENDER_IMAGE_ITERATOR: i32 = 22;

const ROW_DATA_CELLS: i32 = 3;
const CELL_STYLE: i32 = 2;
const CELL_BG: i32 = 5;
const CELL_FG: i32 = 6;
const CELL_GRAPHEMES_UTF8: i32 = 9;

const IMAGE_PROTOCOL: i32 = 1;
const IMAGE_ID: i32 = 2;
const IMAGE_GENERATION: i32 = 3;
const IMAGE_LAYER: i32 = 4;
const IMAGE_Z: i32 = 5;
const IMAGE_VIEWPORT_COL: i32 = 6;
const IMAGE_VIEWPORT_ROW: i32 = 7;
const IMAGE_GRID_COLS: i32 = 8;
const IMAGE_GRID_ROWS: i32 = 9;
const IMAGE_OFFSET_X: i32 = 10;
const IMAGE_OFFSET_Y: i32 = 11;
const IMAGE_PIXEL_WIDTH: i32 = 12;
const IMAGE_PIXEL_HEIGHT: i32 = 13;
const IMAGE_SOURCE_X: i32 = 14;
const IMAGE_SOURCE_Y: i32 = 15;
const IMAGE_SOURCE_WIDTH: i32 = 16;
const IMAGE_SOURCE_HEIGHT: i32 = 17;
const IMAGE_PLACEMENT_ID: i32 = 18;

const KITTY_IMAGE_WIDTH: i32 = 3;
const KITTY_IMAGE_HEIGHT: i32 = 4;
const KITTY_IMAGE_FORMAT: i32 = 5;
const KITTY_IMAGE_PIXELS: i32 = 7;

const STORAGE_LIMIT_BYTES: u64 = 134_217_728;
const DEFAULT_FG: GhosttyColorRgb = GhosttyColorRgb { r: 216, g: 222, b: 233 };
const DEFAULT_BG: GhosttyColorRgb = GhosttyColorRgb { r: 30, g: 31, b: 41 };

/// Whether the pinned Ghostty engine can load in this process/build.
///
/// # Errors
/// Returns an error when a strict `LAPIS_GHOSTTY_VT_LIBRARY` override is set
/// but cannot be loaded.
pub(crate) fn available() -> Result<bool, String> {
    let override_set = std::env::var_os("LAPIS_GHOSTTY_VT_LIBRARY").is_some();
    let loaded = load().map(|_loaded| ());
    super::ghostty_abi::availability_from(loaded, override_set)
}

pub(crate) fn read_mode(api: &GhosttyApi, terminal: GhosttyTerminal, value: u16) -> bool {
    let mut config = GhosttyTerminalModeConfig { mode: value, value: false };
    // SAFETY: pinned libghostty-vt 1.1.0 vtable call with a writable mode config out pointer.
    let result = unsafe {
        (api.terminal_get)(terminal, DATA_MODE, (&mut config as *mut GhosttyTerminalModeConfig).cast())
    };
    result == GHOSTTY_SUCCESS && config.value
}

pub(crate) fn cursor_shape(style: i32) -> TerminalCursorShape {
    match style {
        0 => TerminalCursorShape::Beam,
        2 => TerminalCursorShape::Underline,
        3 => TerminalCursorShape::HollowBlock,
        _ => TerminalCursorShape::Block,
    }
}

pub(crate) fn rgb(color: GhosttyColorRgb) -> TerminalColor {
    TerminalColor::new(color.r, color.g, color.b)
}

fn flag(flags: u16, mask: u16) -> bool {
    flags & mask != 0
}

pub(crate) fn map_style(flags: u16) -> (TerminalFont, TerminalDecor, TerminalCellLayout) {
    let font = TerminalFont { bold: flag(flags, 1), dim: flag(flags, 4), italic: flag(flags, 2) };
    let decor =
        TerminalDecor { underline: flag(flags, 0x700), inverse: flag(flags, 16), strikeout: flag(flags, 64) };
    let layout = TerminalCellLayout { hidden: flag(flags, 32), wide: false, wide_spacer: false };
    (font, decor, layout)
}

pub(crate) fn map_layer(layer: i32) -> TerminalGraphicLayer {
    match layer {
        0 => TerminalGraphicLayer::BelowCellBackground,
        2 => TerminalGraphicLayer::AboveText,
        _ => TerminalGraphicLayer::BelowText,
    }
}

pub(crate) use super::ghostty_convert::convert_bgra;

fn ghostty_value<T: Copy + Default>(api: &GhosttyApi, iter: GhosttyImageIterator, key: i32) -> T {
    let mut value = T::default();
    // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing a typed local out value.
    let result = unsafe { (api.image_get)(iter, key, (&mut value as *mut T).cast()) };
    if result == GHOSTTY_SUCCESS { value } else { T::default() }
}

fn row_cells_value<T: Copy + Default>(api: &GhosttyApi, cells: GhosttyCells, key: i32) -> T {
    let mut value = T::default();
    // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing a typed local out value.
    let result = unsafe { (api.cells_get)(cells, key, (&mut value as *mut T).cast()) };
    if result == GHOSTTY_SUCCESS { value } else { T::default() }
}

fn cell_text(api: &GhosttyApi, cells: GhosttyCells) -> String {
    let mut required = GhosttyBuffer::default();
    // SAFETY: pinned libghostty-vt 1.1.0 vtable call sizing the local grapheme buffer.
    let _ignored =
        unsafe { (api.cells_get)(cells, CELL_GRAPHEMES_UTF8, (&mut required as *mut GhosttyBuffer).cast()) };
    if required.len == 0 {
        return String::new();
    }
    let mut bytes = vec![0u8; required.len];
    let mut buffer = GhosttyBuffer { ptr: bytes.as_mut_ptr(), cap: bytes.len(), len: 0 };
    // SAFETY: pinned libghostty-vt 1.1.0 vtable call filling the allocated grapheme buffer.
    let _ignored =
        unsafe { (api.cells_get)(cells, CELL_GRAPHEMES_UTF8, (&mut buffer as *mut GhosttyBuffer).cast()) };
    bytes.truncate(buffer.len);
    String::from_utf8_lossy(&bytes).into_owned()
}

fn color_value<T: Copy + Default>(api: &GhosttyApi, cells: GhosttyCells, key: i32) -> Option<T> {
    let mut value = T::default();
    // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing a typed local out value.
    let result = unsafe { (api.cells_get)(cells, key, (&mut value as *mut T).cast()) };
    (result == GHOSTTY_SUCCESS).then_some(value)
}

struct EngineState {
    loaded: Arc<LoadedGhostty>,
    terminal: GhosttyTerminal,
    render: GhosttyRenderState,
    rows: GhosttyRowIterator,
    cells: GhosttyCells,
    images: GhosttyImageIterator,
    callbacks: Arc<CallbackState>,
    cols: u16,
    rows_count: u16,
    cell_width: u16,
    cell_height: u16,
    revision: u64,
}

/// `libghostty-vt` engine. Owns a terminal, its render state, and iterators.
pub(crate) struct GhosttyEngine {
    state: EngineState,
}

// SAFETY: every engine call takes &mut self or is under the session mutex, and the terminal's callback state is mutex-protected; ownership can move between threads but access is never concurrent.
unsafe impl Send for GhosttyEngine {}

impl GhosttyEngine {
    /// Construct a terminal with explicit cell pixel metrics and temp directory.
    ///
    /// # Errors
    /// Returns an error when `libghostty-vt` is unavailable or rejects configuration.
    pub(crate) fn new(
        cols: u16,
        rows: u16,
        cell_width: u16,
        cell_height: u16,
        _scrollback: usize,
        temp_dir: &Path,
    ) -> Result<Self, String> {
        Self::with_loaded(load()?, (cols, rows, cell_width, cell_height), temp_dir)
    }

    /// Construct an engine over the supplied test vtable.
    ///
    /// # Errors
    /// Returns an error when configuration fails.
    #[cfg(test)]
    pub(crate) fn with_api(
        loaded: Arc<LoadedGhostty>,
        dims: (u16, u16, u16, u16),
        temp_dir: &Path,
    ) -> Result<Self, String> {
        Self::with_loaded(loaded, dims, temp_dir)
    }

    #[cfg(test)]
    pub(crate) fn storage_limit_bytes(&self) -> u64 {
        let mut value = 0u64;
        let _ignored =
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing the storage-limit local.
            unsafe {
                (self.state.loaded.api.terminal_get)(
                    self.state.terminal,
                    DATA_KITTY_IMAGE_STORAGE_LIMIT,
                    (&mut value as *mut u64).cast(),
                )
            };
        value
    }

    /// Construct an engine over a loaded ABI table.
    ///
    /// # Errors
    /// Returns an error when configuration fails.
    fn with_loaded(
        loaded: Arc<LoadedGhostty>,
        dims: (u16, u16, u16, u16),
        temp_dir: &Path,
    ) -> Result<Self, String> {
        let (cols, rows, cell_width, cell_height) = dims;
        ensure_png_decoder(&loaded)?;
        let geometry =
            Geometry { cols, rows, cell_width: u32::from(cell_width), cell_height: u32::from(cell_height) };
        let callbacks = Arc::new(CallbackState {
            data: Mutex::new(CallbackData { responses: Vec::new(), geometry, osc: None }),
        });
        let mut terminal: GhosttyTerminal = null_mut();
        check(
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call creating a terminal into a local slot.
            unsafe { (loaded.api.terminal_new)(null(), &mut terminal, cols, rows) },
            "terminal_new",
        )?;
        let mut engine = Self {
            state: EngineState {
                loaded,
                terminal,
                render: null_mut(),
                rows: null_mut(),
                cells: null_mut(),
                images: null_mut(),
                callbacks,
                cols,
                rows_count: rows,
                cell_width,
                cell_height,
                revision: 0,
            },
        };
        engine.configure(temp_dir)?;
        Ok(engine)
    }

    /// Configure callbacks, storage limits, and render handles.
    ///
    /// # Errors
    /// Returns an error when an option or handle initialization fails.
    fn configure(&mut self, temp_dir: &Path) -> Result<(), String> {
        self.configure_options(temp_dir)?;
        self.configure_handles()
    }

    /// Set all terminal callbacks and Kitty medium options.
    ///
    /// # Errors
    /// Returns an error when libghostty-vt rejects an option.
    fn configure_options(&self, temp_dir: &Path) -> Result<(), String> {
        let callbacks = Arc::as_ptr(&self.state.callbacks).cast::<c_void>();
        let write_ptr = write_pty_callback as *const () as *const c_void;
        let size_ptr = size_callback as *const () as *const c_void;
        let attrs_ptr = device_attributes_callback as *const () as *const c_void;
        let status_ptr = program_status_callback as *const () as *const c_void;
        let storage_limit = STORAGE_LIMIT_BYTES;
        let disabled = false;
        let dir = temp_dir.to_string_lossy().into_owned().into_bytes();
        let temp_string = GhosttyString { ptr: dir.as_ptr(), len: dir.len() };
        let options: [(i32, *const c_void); 9] = [
            (OPT_USERDATA, callbacks),
            (OPT_WRITE_PTY, write_ptr),
            (OPT_SIZE, size_ptr),
            (OPT_DEVICE_ATTRIBUTES, attrs_ptr),
            (OPT_PROGRAM_STATUS, status_ptr),
            (OPT_STORAGE_LIMIT, (&storage_limit as *const u64).cast()),
            (OPT_MEDIUM_FILE, (&disabled as *const bool).cast()),
            (OPT_MEDIUM_TEMP_FILE, (&temp_string as *const GhosttyString).cast()),
            (OPT_MEDIUM_SHARED_MEM, (&disabled as *const bool).cast()),
        ];
        for (option, value) in options {
            self.set_option(option, value)?;
        }
        Ok(())
    }

    /// Create owned render and iterator handles and apply the initial resize.
    ///
    /// # Errors
    /// Returns an error when a handle or resize call is rejected.
    fn configure_handles(&mut self) -> Result<(), String> {
        let api = self.state.loaded.api;
        check(
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call creating a render state into a local slot.
            unsafe { (api.render_state_new)(null(), &mut self.state.render) },
            "render_state_new",
        )?;
        check(
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call creating a row iterator into a local slot.
            unsafe { (api.row_iterator_new)(null(), &mut self.state.rows) },
            "row_iterator_new",
        )?;
        check(
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call creating a cells handle into a local slot.
            unsafe { (api.cells_new)(null(), &mut self.state.cells) },
            "cells_new",
        )?;
        check(
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call creating an image iterator into a local slot.
            unsafe { (api.image_iterator_new)(null(), &mut self.state.images) },
            "image_iterator_new",
        )?;
        self.resize_terminal(
            self.state.cols,
            self.state.rows_count,
            self.state.cell_width,
            self.state.cell_height,
        )
    }

    /// Apply one terminal option.
    ///
    /// # Errors
    /// Returns an error when libghostty-vt rejects the option.
    fn set_option(&self, option: i32, value: *const c_void) -> Result<(), String> {
        let api = self.state.loaded.api;
        check(
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call forwarding a caller-provided option value.
            unsafe { (api.terminal_set)(self.state.terminal, option, value) },
            "terminal_set",
        )
    }

    fn geometry(&self) -> Geometry {
        Geometry {
            cols: self.state.cols,
            rows: self.state.rows_count,
            cell_width: u32::from(self.state.cell_width),
            cell_height: u32::from(self.state.cell_height),
        }
    }

    /// Resize the terminal and update live size callback geometry.
    ///
    /// # Errors
    /// Returns an error when libghostty-vt rejects the dimensions.
    fn resize_terminal(&mut self, cols: u16, rows: u16, cell_w: u16, cell_h: u16) -> Result<(), String> {
        self.state.cols = cols;
        self.state.rows_count = rows;
        self.state.cell_width = cell_w;
        self.state.cell_height = cell_h;
        let geometry = self.geometry();
        update_geometry(&self.state.callbacks, geometry);
        let api = self.state.loaded.api;
        check(
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call resizing the owned terminal.
            unsafe {
                (api.terminal_resize)(
                    self.state.terminal,
                    cols,
                    rows,
                    geometry.cell_width,
                    geometry.cell_height,
                )
            },
            "terminal_resize",
        )
    }

    fn row_snapshot(
        &self,
        cols: u16,
        default_bg: GhosttyColorRgb,
        default_fg: GhosttyColorRgb,
    ) -> TerminalRow {
        let api = self.state.loaded.api;
        let mut cells = Vec::with_capacity(usize::from(cols));
        for x in 0..cols {
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call selecting a column in the owned row.
            let selected = unsafe { (api.cells_select)(self.state.cells, x) };
            if selected != GHOSTTY_SUCCESS {
                break;
            }
            let text = cell_text(&api, self.state.cells);
            let style: GhosttyStyle = row_cells_value(&api, self.state.cells, CELL_STYLE);
            let background = color_value(&api, self.state.cells, CELL_BG).unwrap_or(default_bg);
            let foreground = color_value(&api, self.state.cells, CELL_FG).unwrap_or(default_fg);
            let (font, decor, layout) = map_style(style.flags);
            cells.push(TerminalCell {
                text,
                foreground: rgb(foreground),
                background: rgb(background),
                font,
                decor,
                layout,
            });
        }
        TerminalRow { cells, wrapped: false }
    }

    fn rows_snapshot(
        &mut self,
        default_bg: GhosttyColorRgb,
        default_fg: GhosttyColorRgb,
    ) -> Vec<TerminalRow> {
        let api = self.state.loaded.api;
        let mut lines = Vec::new();
        let populated =
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call populating the owned row iterator.
            unsafe {
                (api.render_state_get)(
                    self.state.render,
                    RENDER_ROW_ITERATOR,
                    (&mut self.state.rows as *mut GhosttyRowIterator).cast(),
                )
            };
        if populated != GHOSTTY_SUCCESS {
            return lines;
        }
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call advancing the engine-owned row iterator.
        while unsafe { (api.row_iterator_next)(self.state.rows) } {
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call populating the owned cells handle.
            let result = unsafe {
                (api.row_get)(
                    self.state.rows,
                    ROW_DATA_CELLS,
                    (&mut self.state.cells as *mut GhosttyCells).cast(),
                )
            };
            if result != GHOSTTY_SUCCESS {
                continue;
            }
            lines.push(self.row_snapshot(self.state.cols, default_bg, default_fg));
        }
        lines
    }

    fn colors_snapshot(&self) -> (GhosttyColorRgb, GhosttyColorRgb, Vec<TerminalColor>) {
        let api = self.state.loaded.api;
        let mut background = DEFAULT_BG;
        let mut foreground = DEFAULT_FG;
        let _ignored =
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing the background color local.
            unsafe {
                (api.render_state_get)(
                    self.state.render,
                    RENDER_COLOR_BACKGROUND,
                    (&mut background as *mut GhosttyColorRgb).cast(),
                )
            };
        let _ignored =
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing the foreground color local.
            unsafe {
                (api.render_state_get)(
                    self.state.render,
                    RENDER_COLOR_FOREGROUND,
                    (&mut foreground as *mut GhosttyColorRgb).cast(),
                )
            };
        let mut palette = [GhosttyColorRgb::default(); 256];
        let _ignored =
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call filling the local 256-color palette.
            unsafe {
                (api.render_state_get)(
                    self.state.render,
                    RENDER_COLOR_PALETTE,
                    palette.as_mut_ptr().cast(),
                )
            };
        (background, foreground, palette.iter().map(|color| rgb(*color)).collect())
    }

    fn cursor_snapshot(&self) -> TerminalCursor {
        let api = self.state.loaded.api;
        let mut style = 1i32;
        let mut visible = false;
        let mut has_value = false;
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing the cursor style local.
        let _ignored = unsafe {
            (api.render_state_get)(self.state.render, RENDER_CURSOR_STYLE, (&mut style as *mut i32).cast())
        };
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing the cursor visibility local.
        let _ignored = unsafe {
            (api.render_state_get)(
                self.state.render,
                RENDER_CURSOR_VISIBLE,
                (&mut visible as *mut bool).cast(),
            )
        };
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing the cursor-value-presence local.
        let _ignored = unsafe {
            (api.render_state_get)(
                self.state.render,
                RENDER_CURSOR_HAS_VALUE,
                (&mut has_value as *mut bool).cast(),
            )
        };
        let mut x = 0u16;
        let mut y = 0u16;
        if has_value {
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing the cursor column local.
            let _ignored = unsafe {
                (api.render_state_get)(self.state.render, RENDER_CURSOR_X, (&mut x as *mut u16).cast())
            };
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing the cursor row local.
            let _ignored = unsafe {
                (api.render_state_get)(self.state.render, RENDER_CURSOR_Y, (&mut y as *mut u16).cast())
            };
        }
        let shape = if visible { cursor_shape(style) } else { TerminalCursorShape::Hidden };
        TerminalCursor { col: x, row: y, visible, shape }
    }

    fn modes_snapshot(&self) -> TerminalModes {
        let api = self.state.loaded.api;
        let mut flags = 0u8;
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing the Kitty keyboard flags local.
        let _ignored = unsafe {
            (api.terminal_get)(self.state.terminal, DATA_KITTY_KEYBOARD_FLAGS, (&mut flags as *mut u8).cast())
        };
        let terminal = self.state.terminal;
        TerminalModes {
            input: TerminalInputModes {
                application_cursor: read_mode(&api, terminal, 1),
                bracketed_paste: read_mode(&api, terminal, 2004),
                focus_events: read_mode(&api, terminal, 1004),
            },
            mouse: TerminalMouseModes {
                mouse_report_click: read_mode(&api, terminal, 1000),
                mouse_drag: read_mode(&api, terminal, 1002),
                mouse_motion: read_mode(&api, terminal, 1003),
            },
            screen: TerminalScreenModes {
                sgr_mouse: read_mode(&api, terminal, 1006),
                sgr_pixels: read_mode(&api, terminal, 1016),
                alternate_screen: read_mode(&api, terminal, 1049),
            },
            kitty_keyboard_flags: flags,
        }
    }

    fn graphics_snapshot(&mut self) -> Vec<TerminalGraphic> {
        let api = self.state.loaded.api;
        let result =
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call populating the owned image iterator.
            unsafe {
                (api.render_state_get)(
                    self.state.render,
                    RENDER_IMAGE_ITERATOR,
                    (&mut self.state.images as *mut GhosttyImageIterator).cast(),
                )
            };
        if result != GHOSTTY_SUCCESS {
            return Vec::new();
        }
        let mut graphics: GhosttyKittyGraphics = null_mut();
        let result =
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call borrowing the terminal graphics storage.
            unsafe {
                (api.terminal_get)(
                    self.state.terminal,
                    DATA_KITTY_GRAPHICS,
                    (&mut graphics as *mut GhosttyKittyGraphics).cast(),
                )
            };
        if result != GHOSTTY_SUCCESS {
            return Vec::new();
        }
        if graphics.is_null() {
            return Vec::new();
        }
        let mut cache: HashMap<(u32, u64), ImageData> = HashMap::new();
        let mut out = Vec::new();
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call advancing the engine-owned image iterator.
        while unsafe { (api.image_iterator_next)(self.state.images) } {
            if let Some(graphic) = self.image_snapshot(graphics, &mut cache) {
                out.push(graphic);
            }
        }
        out
    }

    fn image_snapshot(
        &self,
        graphics: GhosttyKittyGraphics,
        cache: &mut HashMap<(u32, u64), ImageData>,
    ) -> Option<TerminalGraphic> {
        let api = self.state.loaded.api;
        let iter = self.state.images;
        let protocol: i32 = ghostty_value(&api, iter, IMAGE_PROTOCOL);
        if protocol != 0 {
            return None;
        }
        let image_id: u32 = ghostty_value(&api, iter, IMAGE_ID);
        let generation: u64 = ghostty_value(&api, iter, IMAGE_GENERATION);
        let pixels = self.cached_image_pixels(graphics, image_id, generation, cache)?;
        let layer = map_layer(ghostty_value(&api, iter, IMAGE_LAYER));
        Some(TerminalGraphic {
            image_id,
            placement_id: ghostty_value(&api, iter, IMAGE_PLACEMENT_ID),
            layer,
            z_index: ghostty_value(&api, iter, IMAGE_Z),
            viewport_col: ghostty_value(&api, iter, IMAGE_VIEWPORT_COL),
            viewport_row: ghostty_value(&api, iter, IMAGE_VIEWPORT_ROW),
            grid_cols: ghostty_value(&api, iter, IMAGE_GRID_COLS),
            grid_rows: ghostty_value(&api, iter, IMAGE_GRID_ROWS),
            cell_offset_x: ghostty_value(&api, iter, IMAGE_OFFSET_X),
            cell_offset_y: ghostty_value(&api, iter, IMAGE_OFFSET_Y),
            pixel_width: ghostty_value(&api, iter, IMAGE_PIXEL_WIDTH),
            pixel_height: ghostty_value(&api, iter, IMAGE_PIXEL_HEIGHT),
            source_x: ghostty_value(&api, iter, IMAGE_SOURCE_X),
            source_y: ghostty_value(&api, iter, IMAGE_SOURCE_Y),
            source_width: ghostty_value(&api, iter, IMAGE_SOURCE_WIDTH),
            source_height: ghostty_value(&api, iter, IMAGE_SOURCE_HEIGHT),
            width: pixels.width,
            height: pixels.height,
            generation,
            bgra: pixels.bytes,
        })
    }

    fn cached_image_pixels(
        &self,
        graphics: GhosttyKittyGraphics,
        image_id: u32,
        generation: u64,
        cache: &mut HashMap<(u32, u64), ImageData>,
    ) -> Option<ImageData> {
        match cache.entry((image_id, generation)) {
            std::collections::hash_map::Entry::Occupied(entry) => Some(entry.get().clone()),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let api = self.state.loaded.api;
                // SAFETY: pinned libghostty-vt 1.1.0 vtable call looking up a borrowed image handle.
                let image = unsafe { (api.kitty_graphics_image)(graphics, image_id) };
                let value = self.fetch_image_pixels(image)?;
                let copy = value.clone();
                entry.insert(value);
                Some(copy)
            }
        }
    }

    fn fetch_image_pixels(&self, image: GhosttyKittyImage) -> Option<ImageData> {
        let api = self.state.loaded.api;
        if image.is_null() {
            return None;
        }
        let width: u32 = image_value(&api, image, KITTY_IMAGE_WIDTH)?;
        let height: u32 = image_value(&api, image, KITTY_IMAGE_HEIGHT)?;
        let format: i32 = image_value(&api, image, KITTY_IMAGE_FORMAT)?;
        let pixels: GhosttyString = image_value(&api, image, KITTY_IMAGE_PIXELS)?;
        if pixels.ptr.is_null() {
            return None;
        }
        // SAFETY: libghostty-vt owns the image pixel slice until the next mutating terminal call.
        let bytes = unsafe { std::slice::from_raw_parts(pixels.ptr, pixels.len) };
        convert_bgra(format, bytes, width, height)
    }
}

fn image_value<T: Copy + Default>(api: &GhosttyApi, image: GhosttyKittyImage, key: i32) -> Option<T> {
    let mut value = T::default();
    // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing a typed local image value.
    let result = unsafe { (api.kitty_image_get)(image, key, (&mut value as *mut T).cast()) };
    (result == GHOSTTY_SUCCESS).then_some(value)
}

/// Convert a libghostty-vt result code into a Rust result.
///
/// # Errors
/// Returns an error naming the failed operation.
pub(crate) fn check(result: i32, operation: &str) -> Result<(), String> {
    if result == GHOSTTY_SUCCESS { Ok(()) } else { Err(format!("ghostty {operation} failed ({result})")) }
}

impl Drop for GhosttyEngine {
    fn drop(&mut self) {
        let api = self.state.loaded.api;
        if !self.state.images.is_null() {
            // SAFETY: non-null image iterator was created by this engine and is freed once here.
            unsafe { (api.image_iterator_free)(self.state.images) };
        }
        if !self.state.cells.is_null() {
            // SAFETY: non-null cells handle was created by this engine and is freed once here.
            unsafe { (api.cells_free)(self.state.cells) };
        }
        if !self.state.rows.is_null() {
            // SAFETY: non-null row iterator was created by this engine and is freed once here.
            unsafe { (api.row_iterator_free)(self.state.rows) };
        }
        if !self.state.render.is_null() {
            // SAFETY: non-null render state was created by this engine and is freed once here.
            unsafe { (api.render_state_free)(self.state.render) };
        }
        if !self.state.terminal.is_null() {
            // SAFETY: non-null terminal handle was created by this engine and is freed once here.
            unsafe { (api.terminal_free)(self.state.terminal) };
        }
    }
}

impl TerminalEngine for GhosttyEngine {
    fn feed(&mut self, bytes: &[u8]) {
        let api = self.state.loaded.api;
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call feeding the borrowed byte slice.
        unsafe { (api.terminal_vt_write)(self.state.terminal, bytes.as_ptr(), bytes.len()) };
        self.state.revision = self.state.revision.saturating_add(1);
    }

    fn resize(&mut self, cols: u16, rows: u16, cell_w: u16, cell_h: u16) {
        let _ignored = self.resize_terminal(cols, rows, cell_w, cell_h);
        self.state.revision = self.state.revision.saturating_add(1);
    }

    fn snapshot(&mut self) -> TerminalSnapshot {
        let api = self.state.loaded.api;
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call updating the owned render state.
        let _ignored = unsafe { (api.render_state_update)(self.state.render, self.state.terminal) };
        let (background, foreground, palette) = self.colors_snapshot();
        let lines = self.rows_snapshot(background, foreground);
        let cursor = self.cursor_snapshot();
        let modes = self.modes_snapshot();
        let graphics = self.graphics_snapshot();
        let mut scrollback_lines = 0usize;
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call writing the scrollback row count local.
        let _ignored = unsafe {
            (api.terminal_get)(
                self.state.terminal,
                DATA_SCROLLBACK_ROWS,
                (&mut scrollback_lines as *mut usize).cast(),
            )
        };
        let osc7501 = self.state.callbacks.data.lock().unwrap_or_else(PoisonError::into_inner).osc.clone();
        TerminalSnapshot {
            id: lapis_desktop::services::TerminalId(0),
            revision: self.state.revision,
            engine: TerminalEngineKind::Ghostty,
            cols: self.state.cols,
            rows: self.state.rows_count,
            lines,
            cursor,
            default_foreground: rgb(foreground),
            default_background: rgb(background),
            palette,
            modes,
            osc7501,
            graphics,
            scrollback_lines,
        }
    }

    fn take_responses(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(
            &mut self.state.callbacks.data.lock().unwrap_or_else(PoisonError::into_inner).responses,
        )
    }

    fn tick_animations(&mut self, now_ms: u64) -> Option<u64> {
        let api = self.state.loaded.api;
        let mut graphics: GhosttyKittyGraphics = null_mut();
        let result =
            // SAFETY: pinned libghostty-vt 1.1.0 vtable call borrowing the terminal graphics storage.
            unsafe {
                (api.terminal_get)(
                    self.state.terminal,
                    DATA_KITTY_GRAPHICS,
                    (&mut graphics as *mut GhosttyKittyGraphics).cast(),
                )
            };
        if result != GHOSTTY_SUCCESS {
            return None;
        }
        if graphics.is_null() {
            return None;
        }
        let mut next = 0u64;
        // SAFETY: pinned libghostty-vt 1.1.0 vtable call ticking the borrowed graphics storage.
        let tick = unsafe { (api.kitty_animation_tick)(graphics, now_ms, &mut next) };
        if tick == GHOSTTY_SUCCESS {
            self.state.revision = self.state.revision.saturating_add(1);
            Some(next)
        } else {
            None
        }
    }

    fn capabilities(&self) -> TerminalCaps {
        TerminalCaps {
            engine: TerminalEngineKind::Ghostty,
            features: TerminalFeatureCaps { kitty_graphics: true, kitty_keyboard: true, osc7501: true },
            mouse_sgr_pixels: true,
            max_sessions: crate::terminal::MAX_TERMINAL_SESSIONS,
        }
    }

    fn engine_kind(&self) -> TerminalEngineKind {
        TerminalEngineKind::Ghostty
    }
}

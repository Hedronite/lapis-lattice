//! Pure-Rust Alacritty terminal engine.
//!
//! Wraps `alacritty_terminal::Term` with an `EventListener` that queues VT
//! replies for the PTY writer and an OSC 7501 status parser.

use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor, Processor, Rgb};
use lapis_desktop::services::{
    Osc7501State, TerminalCaps, TerminalCell, TerminalColor, TerminalCursor, TerminalCursorShape,
    TerminalEngineKind, TerminalModes, TerminalRow, TerminalSnapshot,
};

use super::engine::{TerminalEngine, alacritty_caps};
use super::osc7501::Osc7501Parser;

const DEFAULT_FG: TerminalColor = TerminalColor::new(216, 222, 233);
const DEFAULT_BG: TerminalColor = TerminalColor::new(30, 31, 41);
const ANSI: [TerminalColor; 16] = [
    TerminalColor::new(0, 0, 0),
    TerminalColor::new(205, 49, 49),
    TerminalColor::new(13, 188, 121),
    TerminalColor::new(229, 229, 16),
    TerminalColor::new(36, 114, 200),
    TerminalColor::new(188, 63, 188),
    TerminalColor::new(17, 168, 205),
    TerminalColor::new(229, 229, 229),
    TerminalColor::new(102, 102, 102),
    TerminalColor::new(241, 76, 76),
    TerminalColor::new(35, 209, 139),
    TerminalColor::new(245, 245, 67),
    TerminalColor::new(59, 142, 234),
    TerminalColor::new(214, 112, 214),
    TerminalColor::new(41, 184, 219),
    TerminalColor::new(255, 255, 255),
];

type ColorFormatter = Arc<dyn Fn(Rgb) -> String + Send + Sync + 'static>;
type SizeFormatter = Arc<dyn Fn(WindowSize) -> String + Send + Sync + 'static>;

enum PendingReply {
    Written(Vec<u8>),
    Color(usize, ColorFormatter),
    Size(SizeFormatter),
}

#[derive(Default)]
struct ListenerState {
    window: Option<WindowSize>,
    replies: Vec<PendingReply>,
}

#[derive(Clone, Default)]
struct Listener {
    shared: Arc<Mutex<ListenerState>>,
}

impl Listener {
    fn set_window(&self, window: WindowSize) {
        let mut state = self.shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.window = Some(window);
    }

    fn drain(&self) -> (Vec<PendingReply>, Option<WindowSize>) {
        let mut state = self.shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (std::mem::take(&mut state.replies), state.window)
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let mut state = self.shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match event {
            Event::PtyWrite(text) => state.replies.push(PendingReply::Written(text.into_bytes())),
            Event::ColorRequest(index, formatter) => {
                state.replies.push(PendingReply::Color(index, formatter))
            }
            Event::TextAreaSizeRequest(formatter) => state.replies.push(PendingReply::Size(formatter)),
            _ => {}
        }
    }
}

struct Size {
    columns: usize,
    screen_lines: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines
    }

    fn screen_lines(&self) -> usize {
        self.screen_lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

/// `alacritty_terminal` text engine with queued VT responses and OSC 7501 snapshots.
pub struct AlacrittyEngine {
    term: Term<Listener>,
    parser: Processor,
    listener: Listener,
    cols: u16,
    rows: u16,
    cell_w_px: u16,
    cell_h_px: u16,
    revision: u64,
    osc: Osc7501Parser,
    osc_state: Option<Osc7501State>,
}

impl std::fmt::Debug for AlacrittyEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AlacrittyEngine")
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl AlacrittyEngine {
    /// Construct an engine with `cols` x `rows` cells and the given scrollback limit.
    pub fn new(cols: u16, rows: u16, scrollback: usize) -> Self {
        let cols = cols.max(2);
        let rows = rows.max(1);
        let listener = Listener::default();
        let config =
            Config { scrolling_history: scrollback.min(50_000), kitty_keyboard: true, ..Config::default() };
        let size = Size { columns: usize::from(cols), screen_lines: usize::from(rows) };
        let term = Term::new(config, &size, listener.clone());
        listener.set_window(WindowSize { num_lines: rows, num_cols: cols, cell_width: 10, cell_height: 20 });
        Self {
            term,
            parser: Processor::new(),
            listener,
            cols,
            rows,
            cell_w_px: 10,
            cell_h_px: 20,
            revision: 0,
            osc: Osc7501Parser::new(),
            osc_state: None,
        }
    }

    fn window_size(&self) -> WindowSize {
        WindowSize {
            num_lines: self.rows,
            num_cols: self.cols,
            cell_width: self.cell_w_px,
            cell_height: self.cell_h_px,
        }
    }
}

impl TerminalEngine for AlacrittyEngine {
    fn feed(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        for report in self.osc.feed(bytes) {
            self.osc_state = Some(report);
        }
        self.parser.advance(&mut self.term, bytes);
        self.revision = self.revision.saturating_add(1);
    }

    fn resize(&mut self, cols: u16, rows: u16, cell_w_px: u16, cell_h_px: u16) {
        let cols = cols.max(2);
        let rows = rows.max(1);
        self.cols = cols;
        self.rows = rows;
        self.cell_w_px = cell_w_px.max(1);
        self.cell_h_px = cell_h_px.max(1);
        self.term.resize(Size { columns: usize::from(cols), screen_lines: usize::from(rows) });
        self.listener.set_window(self.window_size());
        self.revision = self.revision.saturating_add(1);
    }

    fn snapshot(&mut self) -> TerminalSnapshot {
        let cols = Dimensions::columns(&self.term);
        let rows = Dimensions::screen_lines(&self.term);
        let content = self.term.renderable_content();
        let default_foreground = resolve_color(AnsiColor::Named(NamedColor::Foreground), content.colors);
        let default_background = resolve_color(AnsiColor::Named(NamedColor::Background), content.colors);
        let palette = (0..256).map(|index| palette_color(index, content.colors)).collect();
        let mode = content.mode;
        let cursor_shape = map_cursor_shape(content.cursor.shape);
        let cursor = TerminalCursor {
            col: u16::try_from(content.cursor.point.column.0).unwrap_or(u16::MAX),
            row: u16::try_from(content.cursor.point.line.0).unwrap_or(0),
            visible: cursor_shape != TerminalCursorShape::Hidden,
            shape: cursor_shape,
        };
        drop(content);
        let mut lines: Vec<TerminalRow> = Vec::with_capacity(rows);
        let content = self.term.renderable_content();
        let mut cells = Vec::with_capacity(cols);
        let mut wrapped = false;
        for item in content.display_iter {
            wrapped = item.cell.flags.contains(Flags::WRAPLINE);
            cells.push(cell_snapshot(item.cell, content.colors));
            if cells.len() == cols {
                lines.push(TerminalRow { cells: std::mem::take(&mut cells), wrapped });
                cells = Vec::with_capacity(cols);
            }
        }
        if !cells.is_empty() {
            lines.push(TerminalRow { cells, wrapped });
        }
        while lines.len() < rows {
            lines.push(TerminalRow {
                cells: vec![blank_cell(default_foreground, default_background); cols],
                wrapped: false,
            });
        }
        TerminalSnapshot {
            id: lapis_desktop::services::TerminalId(0),
            revision: self.revision,
            engine: TerminalEngineKind::Alacritty,
            cols: self.cols,
            rows: self.rows,
            lines,
            cursor,
            default_foreground,
            default_background,
            palette,
            modes: modes_from(mode),
            osc7501: self.osc_state.clone(),
            graphics: Vec::new(),
            scrollback_lines: self.term.history_size(),
        }
    }

    fn take_responses(&mut self) -> Vec<Vec<u8>> {
        let (replies, window) = self.listener.drain();
        let mut written = Vec::with_capacity(replies.len());
        for reply in replies {
            match reply {
                PendingReply::Written(bytes) => written.push(bytes),
                PendingReply::Color(index, formatter) => {
                    let color = palette_color(index, self.term.colors());
                    written.push(formatter(Rgb { r: color.r, g: color.g, b: color.b }).into_bytes());
                }
                PendingReply::Size(formatter) => {
                    let window = window.unwrap_or_else(|| self.window_size());
                    written.push(formatter(window).into_bytes());
                }
            }
        }
        written
    }

    fn tick_animations(&mut self, _now_ms: u64) -> Option<u64> {
        None
    }

    fn capabilities(&self) -> TerminalCaps {
        alacritty_caps(crate::terminal::MAX_TERMINAL_SESSIONS)
    }

    fn engine_kind(&self) -> TerminalEngineKind {
        TerminalEngineKind::Alacritty
    }
}

fn modes_from(mode: TermMode) -> TerminalModes {
    let kitty_bits = u32::try_from((mode & TermMode::KITTY_KEYBOARD_PROTOCOL).bits() >> 18).unwrap_or(0);
    TerminalModes {
        application_cursor: mode.contains(TermMode::APP_CURSOR),
        bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        focus_events: mode.contains(TermMode::FOCUS_IN_OUT),
        mouse_report_click: mode.contains(TermMode::MOUSE_REPORT_CLICK),
        mouse_drag: mode.contains(TermMode::MOUSE_DRAG),
        mouse_motion: mode.contains(TermMode::MOUSE_MOTION),
        sgr_mouse: mode.contains(TermMode::SGR_MOUSE),
        alternate_screen: mode.contains(TermMode::ALT_SCREEN),
        kitty_keyboard_flags: u8::try_from(kitty_bits).unwrap_or(0),
    }
}

fn map_cursor_shape(shape: CursorShape) -> TerminalCursorShape {
    match shape {
        CursorShape::Block => TerminalCursorShape::Block,
        CursorShape::Underline => TerminalCursorShape::Underline,
        CursorShape::Beam => TerminalCursorShape::Beam,
        CursorShape::HollowBlock => TerminalCursorShape::HollowBlock,
        CursorShape::Hidden => TerminalCursorShape::Hidden,
    }
}

fn blank_cell(foreground: TerminalColor, background: TerminalColor) -> TerminalCell {
    TerminalCell {
        text: " ".into(),
        foreground,
        background,
        bold: false,
        dim: false,
        italic: false,
        underline: false,
        inverse: false,
        hidden: false,
        strikeout: false,
        wide: false,
        wide_spacer: false,
    }
}

fn cell_snapshot(cell: &Cell, colors: &alacritty_terminal::term::color::Colors) -> TerminalCell {
    let mut text = String::new();
    text.push(cell.c);
    if let Some(extra) = cell.zerowidth() {
        for ch in extra {
            text.push(*ch);
        }
    }
    let flags = cell.flags;
    TerminalCell {
        text,
        foreground: resolve_color(cell.fg, colors),
        background: resolve_color(cell.bg, colors),
        bold: flags.intersects(Flags::BOLD | Flags::BOLD_ITALIC),
        dim: flags.intersects(Flags::DIM | Flags::DIM_BOLD),
        italic: flags.intersects(Flags::ITALIC | Flags::BOLD_ITALIC),
        underline: flags.intersects(Flags::ALL_UNDERLINES),
        inverse: flags.contains(Flags::INVERSE),
        hidden: flags.contains(Flags::HIDDEN),
        strikeout: flags.contains(Flags::STRIKEOUT),
        wide: flags.contains(Flags::WIDE_CHAR),
        wide_spacer: flags.contains(Flags::WIDE_CHAR_SPACER),
    }
}

fn resolve_color(color: AnsiColor, colors: &alacritty_terminal::term::color::Colors) -> TerminalColor {
    match color {
        AnsiColor::Spec(rgb) => TerminalColor::new(rgb.r, rgb.g, rgb.b),
        AnsiColor::Named(named) => palette_color(named as usize, colors),
        AnsiColor::Indexed(index) => palette_color(usize::from(index), colors),
    }
}

fn palette_color(index: usize, colors: &alacritty_terminal::term::color::Colors) -> TerminalColor {
    if let Some(rgb) = colors[index] {
        return TerminalColor::new(rgb.r, rgb.g, rgb.b);
    }
    match index {
        0..=15 => ANSI.get(index).copied().unwrap_or(DEFAULT_FG),
        16..=231 => cube_color(index - 16),
        232..=255 => gray_color(index - 232),
        named => named_color(named),
    }
}

fn cube_color(index: usize) -> TerminalColor {
    let levels = [0u8, 95, 135, 175, 215, 255];
    let level = |slot: usize| levels.get(slot).copied().unwrap_or(0);
    let r = index / 36;
    let g = (index % 36) / 6;
    let b = index % 6;
    TerminalColor::new(level(r), level(g), level(b))
}

fn gray_color(index: usize) -> TerminalColor {
    let value = u8::try_from(8 + index * 10).unwrap_or(u8::MAX);
    TerminalColor::new(value, value, value)
}

fn dim(color: TerminalColor) -> TerminalColor {
    let channel = |value: u8| u8::try_from(u16::from(value) * 2 / 3).unwrap_or(u8::MAX);
    TerminalColor::new(channel(color.r), channel(color.g), channel(color.b))
}

fn named_color(index: usize) -> TerminalColor {
    match index {
        x if x == NamedColor::Foreground as usize => DEFAULT_FG,
        x if x == NamedColor::Background as usize => DEFAULT_BG,
        x if x == NamedColor::Cursor as usize => DEFAULT_FG,
        x if x == NamedColor::BrightForeground as usize => DEFAULT_FG,
        x if x == NamedColor::DimForeground as usize => dim(DEFAULT_FG),
        x if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&x) => {
            let base = x - NamedColor::DimBlack as usize;
            ANSI.get(base).copied().map(dim).unwrap_or(DEFAULT_FG)
        }
        _ => DEFAULT_FG,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(snapshot: &TerminalSnapshot) -> String {
        snapshot
            .lines
            .iter()
            .map(|line| {
                line.cells.iter().map(|cell| cell.text.as_str()).collect::<String>().trim_end().to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn feeds_text_cursor_colors_and_attributes() {
        let mut engine = AlacrittyEngine::new(10, 3, 100);
        assert_eq!(engine.engine_kind(), TerminalEngineKind::Alacritty);
        assert_eq!(engine.tick_animations(10), None);
        engine.feed(b"hi");
        let snap = engine.snapshot();
        assert_eq!(snap.engine, TerminalEngineKind::Alacritty);
        assert_eq!((snap.cols, snap.rows), (10, 3));
        assert_eq!(text_of(&snap).lines().next(), Some("hi"));
        assert_eq!((snap.cursor.col, snap.cursor.row, snap.cursor.visible), (2, 0, true));
        assert_eq!(snap.default_foreground, DEFAULT_FG);
        assert_eq!(snap.default_background, DEFAULT_BG);
        assert_eq!(snap.palette.len(), 256);
        assert_eq!(snap.palette[1], ANSI[1]);
        assert!(snap.graphics.is_empty());
        assert_eq!(snap.osc7501, None);
        assert!(engine.capabilities().osc7501);
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn styles_wide_and_combining_cells_and_modes() {
        let mut engine = AlacrittyEngine::new(8, 2, 100);
        engine.feed(b"\x1b[1;3;4;9;31mX\xe2\x80\x8by\xe4\xb8\xad\x1b[0m");
        let styled = engine.snapshot();
        let cell = &styled.lines[0].cells[0];
        assert!(cell.bold && cell.italic && cell.underline && cell.strikeout, "{cell:?}");
        assert_eq!(cell.foreground, ANSI[1]);
        assert!(cell.text.contains('X') && cell.text.contains('\u{200b}'));
        let wide = &styled.lines[0].cells[2];
        assert!(wide.wide && wide.text.contains('中'));
        assert!(styled.lines[0].cells[3].wide_spacer);
        engine.feed(b"\x1b[?25l\x1b[?1049h\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[?1004h\x1b[=1;1u\x1b[>1u");
        let snap = engine.snapshot();
        assert!(!snap.cursor.visible);
        assert_eq!(snap.cursor.shape, TerminalCursorShape::Hidden);
        assert!(snap.modes.alternate_screen);
        assert!(snap.modes.bracketed_paste && snap.modes.focus_events);
        assert!(snap.modes.mouse_report_click);
        assert!(!snap.modes.mouse_drag && !snap.modes.mouse_motion);
        assert!(snap.modes.sgr_mouse);
        assert_eq!(snap.modes.kitty_keyboard_flags, 1);
        engine.feed(b"\x1b[?1002h");
        assert!(engine.snapshot().modes.mouse_drag);
        engine.feed(b"\x1b[?1003h");
        assert!(engine.snapshot().modes.mouse_motion);
        engine.feed(
            b"\x1b[?1049l\x1b[>0u\x1b[?25h\x1b[?1h\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1004l",
        );
        let snap = engine.snapshot();
        assert!(!snap.modes.alternate_screen && !snap.modes.mouse_report_click);
        assert!(snap.modes.application_cursor);
        assert!(snap.cursor.visible);
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn queues_da1_cursor_size_and_color_replies() {
        let mut engine = AlacrittyEngine::new(10, 4, 100);
        engine.feed(b"\x1b[c\x1b[6n\x1b[14t\x1b]10;?\x1b\\\x1b]11;?\x1b\\");
        let responses = engine
            .take_responses()
            .into_iter()
            .map(|b| String::from_utf8(b).expect("utf8"))
            .collect::<Vec<_>>();
        assert_eq!(responses.len(), 5, "{responses:?}");
        assert_eq!(responses[0], "\x1b[?6c");
        assert_eq!(responses[1], "\x1b[1;1R");
        assert_eq!(responses[2], "\x1b[4;80;100t");
        assert_eq!(responses[3], "\x1b]10;rgb:d8d8/dede/e9e9\x1b\\");
        assert_eq!(responses[4], "\x1b]11;rgb:1e1e/1f1f/2929\x1b\\");
        assert!(engine.take_responses().is_empty());
        engine.resize(20, 5, 9, 18);
        engine.feed(b"\x1b[14t");
        let size = engine
            .take_responses()
            .into_iter()
            .map(|b| String::from_utf8(b).expect("utf8"))
            .collect::<Vec<_>>();
        assert_eq!(size[0], "\x1b[4;90;180t");
        engine.feed(b"\x1b]4;1;rgb:12/34/56\x1b\\\x1b[31mX");
        let snap = engine.snapshot();
        assert_eq!(snap.lines[0].cells[0].foreground, TerminalColor::new(0x12, 0x34, 0x56));
        assert_eq!(snap.palette[1], TerminalColor::new(0x12, 0x34, 0x56));
        engine.feed(b"\x1b]10;rgb:ab/cd/ef\x1b\\\x1b]10;?\x1b\\");
        let color = String::from_utf8(engine.take_responses().remove(0)).expect("utf8");
        assert!(color.contains("abab/cdcd/efef"), "{color}");
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn resize_scrollback_and_osc7501_status() {
        let mut engine = AlacrittyEngine::new(5, 2, 20);
        engine.feed(b"a\r\nb\r\nc\r\nd\r\ne");
        let snap = engine.snapshot();
        assert_eq!(snap.scrollback_lines, 3);
        assert_eq!(snap.rows, 2);
        assert_eq!(snap.lines.len(), 2);
        engine.resize(20, 5, 8, 16);
        let snap = engine.snapshot();
        assert_eq!((snap.cols, snap.rows, snap.lines.len()), (20, 5, 5));
        engine.feed(b"\x1b]7501;state=working:label=Building\x07");
        let snap = engine.snapshot();
        assert_eq!(
            snap.osc7501,
            Some(Osc7501State {
                kind: lapis_desktop::services::Osc7501Kind::Working,
                label: Some("Building".into())
            })
        );
        engine.feed(b"");
        assert_eq!(engine.snapshot().osc7501.as_ref().and_then(|s| s.label.as_deref()), Some("Building"));
        assert_eq!(engine.take_responses().len(), 0);
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn palette_edges_and_cursor_shapes_and_wrapping() {
        let mut engine = AlacrittyEngine::new(10, 2, 10);
        engine.feed(b"\x1b[38;5;196mA\x1b[38;5;232mB\x1b[39m\x1b[2J\x1b[1;1H");
        let snap = engine.snapshot();
        assert_eq!(snap.lines[0].cells[0].text, " ");
        assert_eq!(cube_color(0), TerminalColor::new(0, 0, 0));
        assert_eq!(cube_color(215), TerminalColor::new(255, 255, 255));
        assert_eq!(gray_color(23), TerminalColor::new(238, 238, 238));
        assert_eq!(named_color(NamedColor::Foreground as usize), DEFAULT_FG);
        assert_eq!(named_color(NamedColor::Background as usize), DEFAULT_BG);
        assert_eq!(named_color(NamedColor::Cursor as usize), DEFAULT_FG);
        assert_eq!(named_color(NamedColor::BrightForeground as usize), DEFAULT_FG);
        assert_eq!(named_color(NamedColor::DimForeground as usize), dim(DEFAULT_FG));
        assert_eq!(named_color(NamedColor::DimRed as usize), dim(ANSI[1]));
        assert_eq!(named_color(999), DEFAULT_FG);
        assert_eq!(map_cursor_shape(CursorShape::Underline), TerminalCursorShape::Underline);
        assert_eq!(map_cursor_shape(CursorShape::Beam), TerminalCursorShape::Beam);
        assert_eq!(map_cursor_shape(CursorShape::HollowBlock), TerminalCursorShape::HollowBlock);
        engine.feed(b"0123456789ABCDEFGHIJ");
        let snap = engine.snapshot();
        assert!(snap.lines[0].wrapped, "wrapped flag set on last cell");
        let _ = format!("{:?}", engine);
    }
}

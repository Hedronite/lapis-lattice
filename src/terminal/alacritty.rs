//! Pure-Rust Alacritty terminal engine.
//!
//! Wraps `alacritty_terminal::Term` with an `EventListener` that queues VT
//! replies for the PTY writer and an OSC 7501 status parser.

use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, RenderableCursor, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor, Processor, Rgb};
use lapis_desktop::services::{
    Osc7501State, TerminalCaps, TerminalCell, TerminalCellLayout, TerminalColor, TerminalCursor,
    TerminalCursorShape, TerminalDecor, TerminalEngineKind, TerminalFeatureCaps, TerminalFont,
    TerminalInputModes, TerminalModes, TerminalMouseModes, TerminalRow, TerminalScreenModes,
    TerminalSnapshot,
};

use super::engine::TerminalEngine;
use super::osc7501::Osc7501Parser;

const DEFAULT_FG: TerminalColor = TerminalColor::new(216, 222, 233);
#[cfg(test)]
const DEFAULT_BG: TerminalColor = TerminalColor::new(30, 31, 41);

#[rustfmt::skip]
const PALETTE: [TerminalColor; 269] = [
    TerminalColor::new(0, 0, 0), TerminalColor::new(205, 49, 49), TerminalColor::new(13, 188, 121), TerminalColor::new(229, 229, 16), TerminalColor::new(36, 114, 200),
    TerminalColor::new(188, 63, 188), TerminalColor::new(17, 168, 205), TerminalColor::new(229, 229, 229), TerminalColor::new(102, 102, 102), TerminalColor::new(241, 76, 76),
    TerminalColor::new(35, 209, 139), TerminalColor::new(245, 245, 67), TerminalColor::new(59, 142, 234), TerminalColor::new(214, 112, 214), TerminalColor::new(41, 184, 219),
    TerminalColor::new(255, 255, 255), TerminalColor::new(0, 0, 0), TerminalColor::new(0, 0, 95), TerminalColor::new(0, 0, 135), TerminalColor::new(0, 0, 175),
    TerminalColor::new(0, 0, 215), TerminalColor::new(0, 0, 255), TerminalColor::new(0, 95, 0), TerminalColor::new(0, 95, 95), TerminalColor::new(0, 95, 135),
    TerminalColor::new(0, 95, 175), TerminalColor::new(0, 95, 215), TerminalColor::new(0, 95, 255), TerminalColor::new(0, 135, 0), TerminalColor::new(0, 135, 95),
    TerminalColor::new(0, 135, 135), TerminalColor::new(0, 135, 175), TerminalColor::new(0, 135, 215), TerminalColor::new(0, 135, 255), TerminalColor::new(0, 175, 0),
    TerminalColor::new(0, 175, 95), TerminalColor::new(0, 175, 135), TerminalColor::new(0, 175, 175), TerminalColor::new(0, 175, 215), TerminalColor::new(0, 175, 255),
    TerminalColor::new(0, 215, 0), TerminalColor::new(0, 215, 95), TerminalColor::new(0, 215, 135), TerminalColor::new(0, 215, 175), TerminalColor::new(0, 215, 215),
    TerminalColor::new(0, 215, 255), TerminalColor::new(0, 255, 0), TerminalColor::new(0, 255, 95), TerminalColor::new(0, 255, 135), TerminalColor::new(0, 255, 175),
    TerminalColor::new(0, 255, 215), TerminalColor::new(0, 255, 255), TerminalColor::new(95, 0, 0), TerminalColor::new(95, 0, 95), TerminalColor::new(95, 0, 135),
    TerminalColor::new(95, 0, 175), TerminalColor::new(95, 0, 215), TerminalColor::new(95, 0, 255), TerminalColor::new(95, 95, 0), TerminalColor::new(95, 95, 95),
    TerminalColor::new(95, 95, 135), TerminalColor::new(95, 95, 175), TerminalColor::new(95, 95, 215), TerminalColor::new(95, 95, 255), TerminalColor::new(95, 135, 0),
    TerminalColor::new(95, 135, 95), TerminalColor::new(95, 135, 135), TerminalColor::new(95, 135, 175), TerminalColor::new(95, 135, 215), TerminalColor::new(95, 135, 255),
    TerminalColor::new(95, 175, 0), TerminalColor::new(95, 175, 95), TerminalColor::new(95, 175, 135), TerminalColor::new(95, 175, 175), TerminalColor::new(95, 175, 215),
    TerminalColor::new(95, 175, 255), TerminalColor::new(95, 215, 0), TerminalColor::new(95, 215, 95), TerminalColor::new(95, 215, 135), TerminalColor::new(95, 215, 175),
    TerminalColor::new(95, 215, 215), TerminalColor::new(95, 215, 255), TerminalColor::new(95, 255, 0), TerminalColor::new(95, 255, 95), TerminalColor::new(95, 255, 135),
    TerminalColor::new(95, 255, 175), TerminalColor::new(95, 255, 215), TerminalColor::new(95, 255, 255), TerminalColor::new(135, 0, 0), TerminalColor::new(135, 0, 95),
    TerminalColor::new(135, 0, 135), TerminalColor::new(135, 0, 175), TerminalColor::new(135, 0, 215), TerminalColor::new(135, 0, 255), TerminalColor::new(135, 95, 0),
    TerminalColor::new(135, 95, 95), TerminalColor::new(135, 95, 135), TerminalColor::new(135, 95, 175), TerminalColor::new(135, 95, 215), TerminalColor::new(135, 95, 255),
    TerminalColor::new(135, 135, 0), TerminalColor::new(135, 135, 95), TerminalColor::new(135, 135, 135), TerminalColor::new(135, 135, 175), TerminalColor::new(135, 135, 215),
    TerminalColor::new(135, 135, 255), TerminalColor::new(135, 175, 0), TerminalColor::new(135, 175, 95), TerminalColor::new(135, 175, 135), TerminalColor::new(135, 175, 175),
    TerminalColor::new(135, 175, 215), TerminalColor::new(135, 175, 255), TerminalColor::new(135, 215, 0), TerminalColor::new(135, 215, 95), TerminalColor::new(135, 215, 135),
    TerminalColor::new(135, 215, 175), TerminalColor::new(135, 215, 215), TerminalColor::new(135, 215, 255), TerminalColor::new(135, 255, 0), TerminalColor::new(135, 255, 95),
    TerminalColor::new(135, 255, 135), TerminalColor::new(135, 255, 175), TerminalColor::new(135, 255, 215), TerminalColor::new(135, 255, 255), TerminalColor::new(175, 0, 0),
    TerminalColor::new(175, 0, 95), TerminalColor::new(175, 0, 135), TerminalColor::new(175, 0, 175), TerminalColor::new(175, 0, 215), TerminalColor::new(175, 0, 255),
    TerminalColor::new(175, 95, 0), TerminalColor::new(175, 95, 95), TerminalColor::new(175, 95, 135), TerminalColor::new(175, 95, 175), TerminalColor::new(175, 95, 215),
    TerminalColor::new(175, 95, 255), TerminalColor::new(175, 135, 0), TerminalColor::new(175, 135, 95), TerminalColor::new(175, 135, 135), TerminalColor::new(175, 135, 175),
    TerminalColor::new(175, 135, 215), TerminalColor::new(175, 135, 255), TerminalColor::new(175, 175, 0), TerminalColor::new(175, 175, 95), TerminalColor::new(175, 175, 135),
    TerminalColor::new(175, 175, 175), TerminalColor::new(175, 175, 215), TerminalColor::new(175, 175, 255), TerminalColor::new(175, 215, 0), TerminalColor::new(175, 215, 95),
    TerminalColor::new(175, 215, 135), TerminalColor::new(175, 215, 175), TerminalColor::new(175, 215, 215), TerminalColor::new(175, 215, 255), TerminalColor::new(175, 255, 0),
    TerminalColor::new(175, 255, 95), TerminalColor::new(175, 255, 135), TerminalColor::new(175, 255, 175), TerminalColor::new(175, 255, 215), TerminalColor::new(175, 255, 255),
    TerminalColor::new(215, 0, 0), TerminalColor::new(215, 0, 95), TerminalColor::new(215, 0, 135), TerminalColor::new(215, 0, 175), TerminalColor::new(215, 0, 215),
    TerminalColor::new(215, 0, 255), TerminalColor::new(215, 95, 0), TerminalColor::new(215, 95, 95), TerminalColor::new(215, 95, 135), TerminalColor::new(215, 95, 175),
    TerminalColor::new(215, 95, 215), TerminalColor::new(215, 95, 255), TerminalColor::new(215, 135, 0), TerminalColor::new(215, 135, 95), TerminalColor::new(215, 135, 135),
    TerminalColor::new(215, 135, 175), TerminalColor::new(215, 135, 215), TerminalColor::new(215, 135, 255), TerminalColor::new(215, 175, 0), TerminalColor::new(215, 175, 95),
    TerminalColor::new(215, 175, 135), TerminalColor::new(215, 175, 175), TerminalColor::new(215, 175, 215), TerminalColor::new(215, 175, 255), TerminalColor::new(215, 215, 0),
    TerminalColor::new(215, 215, 95), TerminalColor::new(215, 215, 135), TerminalColor::new(215, 215, 175), TerminalColor::new(215, 215, 215), TerminalColor::new(215, 215, 255),
    TerminalColor::new(215, 255, 0), TerminalColor::new(215, 255, 95), TerminalColor::new(215, 255, 135), TerminalColor::new(215, 255, 175), TerminalColor::new(215, 255, 215),
    TerminalColor::new(215, 255, 255), TerminalColor::new(255, 0, 0), TerminalColor::new(255, 0, 95), TerminalColor::new(255, 0, 135), TerminalColor::new(255, 0, 175),
    TerminalColor::new(255, 0, 215), TerminalColor::new(255, 0, 255), TerminalColor::new(255, 95, 0), TerminalColor::new(255, 95, 95), TerminalColor::new(255, 95, 135),
    TerminalColor::new(255, 95, 175), TerminalColor::new(255, 95, 215), TerminalColor::new(255, 95, 255), TerminalColor::new(255, 135, 0), TerminalColor::new(255, 135, 95),
    TerminalColor::new(255, 135, 135), TerminalColor::new(255, 135, 175), TerminalColor::new(255, 135, 215), TerminalColor::new(255, 135, 255), TerminalColor::new(255, 175, 0),
    TerminalColor::new(255, 175, 95), TerminalColor::new(255, 175, 135), TerminalColor::new(255, 175, 175), TerminalColor::new(255, 175, 215), TerminalColor::new(255, 175, 255),
    TerminalColor::new(255, 215, 0), TerminalColor::new(255, 215, 95), TerminalColor::new(255, 215, 135), TerminalColor::new(255, 215, 175), TerminalColor::new(255, 215, 215),
    TerminalColor::new(255, 215, 255), TerminalColor::new(255, 255, 0), TerminalColor::new(255, 255, 95), TerminalColor::new(255, 255, 135), TerminalColor::new(255, 255, 175),
    TerminalColor::new(255, 255, 215), TerminalColor::new(255, 255, 255), TerminalColor::new(8, 8, 8), TerminalColor::new(18, 18, 18), TerminalColor::new(28, 28, 28),
    TerminalColor::new(38, 38, 38), TerminalColor::new(48, 48, 48), TerminalColor::new(58, 58, 58), TerminalColor::new(68, 68, 68), TerminalColor::new(78, 78, 78),
    TerminalColor::new(88, 88, 88), TerminalColor::new(98, 98, 98), TerminalColor::new(108, 108, 108), TerminalColor::new(118, 118, 118), TerminalColor::new(128, 128, 128),
    TerminalColor::new(138, 138, 138), TerminalColor::new(148, 148, 148), TerminalColor::new(158, 158, 158), TerminalColor::new(168, 168, 168), TerminalColor::new(178, 178, 178),
    TerminalColor::new(188, 188, 188), TerminalColor::new(198, 198, 198), TerminalColor::new(208, 208, 208), TerminalColor::new(218, 218, 218), TerminalColor::new(228, 228, 228),
    TerminalColor::new(238, 238, 238), TerminalColor::new(216, 222, 233), TerminalColor::new(30, 31, 41), TerminalColor::new(216, 222, 233), TerminalColor::new(0, 0, 0),
    TerminalColor::new(102, 24, 24), TerminalColor::new(6, 94, 60), TerminalColor::new(114, 114, 8), TerminalColor::new(18, 57, 100), TerminalColor::new(94, 31, 94),
    TerminalColor::new(8, 84, 102), TerminalColor::new(114, 114, 114), TerminalColor::new(216, 222, 233), TerminalColor::new(108, 111, 116),
];

type ColorFormatter = Arc<dyn Fn(Rgb) -> String + Send + Sync + 'static>;

enum PendingReply {
    Written(Vec<u8>),
    Color(usize, ColorFormatter),
}

#[derive(Clone, Default)]
struct Listener(Arc<Mutex<Vec<PendingReply>>>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let reply = match event {
            Event::PtyWrite(text) => PendingReply::Written(text.into_bytes()),
            Event::ColorRequest(index, formatter) => PendingReply::Color(index, formatter),
            _ => return,
        };
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(reply);
    }
}

/// `alacritty_terminal` text engine with queued VT responses and OSC 7501 snapshots.
pub(crate) struct AlacrittyEngine {
    term: Term<Listener>,
    parser: Processor,
    replies: Arc<Mutex<Vec<PendingReply>>>,
    cols: u16,
    rows: u16,
    revision: u64,
    osc: Osc7501Parser,
    osc_state: Option<Osc7501State>,
}

impl AlacrittyEngine {
    /// Construct an engine with `cols` x `rows` cells and the given scrollback limit.
    pub(crate) fn new(cols: u16, rows: u16, scrollback: usize) -> Self {
        let cols = cols.max(2);
        let rows = rows.max(1);
        let replies = Arc::new(Mutex::new(Vec::new()));
        let listener = Listener(Arc::clone(&replies));
        let config =
            Config { scrolling_history: scrollback.min(50_000), kitty_keyboard: true, ..Config::default() };
        let term = Term::new(config, &TermSize::new(usize::from(cols), usize::from(rows)), listener);
        Self {
            term,
            parser: Processor::new(),
            replies,
            cols,
            rows,
            revision: 0,
            osc: Osc7501Parser::new(),
            osc_state: None,
        }
    }
}

impl TerminalEngine for AlacrittyEngine {
    fn feed(&mut self, bytes: &[u8]) {
        for report in self.osc.feed(bytes) {
            self.osc_state = Some(report);
        }
        self.parser.advance(&mut self.term, bytes);
        self.revision = self.revision.saturating_add(1);
    }

    fn resize(&mut self, cols: u16, rows: u16, _cell_w_px: u16, _cell_h_px: u16) {
        self.cols = cols.max(2);
        self.rows = rows.max(1);
        self.term.resize(TermSize::new(usize::from(self.cols), usize::from(self.rows)));
        self.revision = self.revision.saturating_add(1);
    }

    fn snapshot(&mut self) -> TerminalSnapshot {
        let columns = self.term.columns();
        let content = self.term.renderable_content();
        let default_foreground = resolve_color(AnsiColor::Named(NamedColor::Foreground), content.colors);
        let default_background = resolve_color(AnsiColor::Named(NamedColor::Background), content.colors);
        let palette = (0..256).map(|index| palette_color(index, content.colors)).collect();
        let mode = content.mode;
        let cursor = cursor_of(content.cursor);
        let mut lines: Vec<TerminalRow> = Vec::new();
        let mut cells = Vec::new();
        let mut wrapped = false;
        let colors = content.colors;
        for item in content.display_iter {
            wrapped = item.cell.flags.contains(Flags::WRAPLINE);
            cells.push(cell_snapshot(item.cell, colors));
            if cells.len() == columns {
                lines.push(TerminalRow { cells: std::mem::take(&mut cells), wrapped });
            }
        }
        if !cells.is_empty() {
            lines.push(TerminalRow { cells, wrapped });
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
        let replies =
            std::mem::take(&mut *self.replies.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        let mut written = Vec::with_capacity(replies.len());
        for reply in replies {
            match reply {
                PendingReply::Written(bytes) => written.push(bytes),
                PendingReply::Color(index, formatter) => {
                    let color = palette_color(index, self.term.colors());
                    written.push(formatter(Rgb { r: color.r, g: color.g, b: color.b }).into_bytes());
                }
            }
        }
        written
    }

    fn tick_animations(&mut self, _now_ms: u64) -> Option<u64> {
        None
    }

    fn capabilities(&self) -> TerminalCaps {
        TerminalCaps {
            engine: TerminalEngineKind::Alacritty,
            features: TerminalFeatureCaps { kitty_graphics: false, kitty_keyboard: true, osc7501: true },
            mouse_sgr_pixels: false,
            max_sessions: crate::terminal::MAX_TERMINAL_SESSIONS,
        }
    }

    fn engine_kind(&self) -> TerminalEngineKind {
        TerminalEngineKind::Alacritty
    }
}

fn modes_from(mode: TermMode) -> TerminalModes {
    let kitty_bits = (mode & TermMode::KITTY_KEYBOARD_PROTOCOL).bits() >> 18;
    TerminalModes {
        input: TerminalInputModes {
            application_cursor: mode.contains(TermMode::APP_CURSOR),
            bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
            focus_events: mode.contains(TermMode::FOCUS_IN_OUT),
        },
        mouse: TerminalMouseModes {
            mouse_report_click: mode.contains(TermMode::MOUSE_REPORT_CLICK),
            mouse_drag: mode.contains(TermMode::MOUSE_DRAG),
            mouse_motion: mode.contains(TermMode::MOUSE_MOTION),
        },
        screen: TerminalScreenModes {
            sgr_mouse: mode.contains(TermMode::SGR_MOUSE),
            sgr_pixels: false,
            alternate_screen: mode.contains(TermMode::ALT_SCREEN),
        },
        kitty_keyboard_flags: u8::try_from(kitty_bits).unwrap_or(0),
    }
}

fn cursor_of(cursor: RenderableCursor) -> TerminalCursor {
    let shape = map_cursor_shape(cursor.shape);
    TerminalCursor {
        col: u16::try_from(cursor.point.column.0).unwrap_or(u16::MAX),
        row: u16::try_from(cursor.point.line.0).unwrap_or(0),
        visible: shape != TerminalCursorShape::Hidden,
        shape,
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

fn cell_snapshot(cell: &Cell, colors: &Colors) -> TerminalCell {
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
        font: TerminalFont {
            bold: flags.contains(Flags::BOLD),
            dim: flags.contains(Flags::DIM),
            italic: flags.contains(Flags::ITALIC),
        },
        decor: TerminalDecor {
            underline: flags.intersects(Flags::ALL_UNDERLINES),
            inverse: flags.contains(Flags::INVERSE),
            strikeout: flags.contains(Flags::STRIKEOUT),
        },
        layout: TerminalCellLayout {
            hidden: flags.contains(Flags::HIDDEN),
            wide: flags.contains(Flags::WIDE_CHAR),
            wide_spacer: flags.contains(Flags::WIDE_CHAR_SPACER),
        },
    }
}

fn resolve_color(color: AnsiColor, colors: &Colors) -> TerminalColor {
    match color {
        AnsiColor::Spec(rgb) => TerminalColor::new(rgb.r, rgb.g, rgb.b),
        AnsiColor::Named(named) => palette_color(named as usize, colors),
        AnsiColor::Indexed(index) => palette_color(usize::from(index), colors),
    }
}

fn palette_color(index: usize, colors: &Colors) -> TerminalColor {
    if let Some(rgb) = colors[index] {
        return TerminalColor::new(rgb.r, rgb.g, rgb.b);
    }
    PALETTE.get(index).copied().unwrap_or(DEFAULT_FG)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// # Panics
    /// Panics when snapshot assertions fail.
    fn row(snapshot: &TerminalSnapshot, index: usize) -> &TerminalRow {
        snapshot.lines.get(index).expect("row")
    }

    /// # Panics
    /// Panics when a test assertion fails.
    fn cell(snapshot: &TerminalSnapshot, row_index: usize, cell_index: usize) -> &TerminalCell {
        row(snapshot, row_index).cells.get(cell_index).expect("cell")
    }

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

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn feeds_text_cursor_colors_and_attributes() {
        let mut engine = AlacrittyEngine::new(10, 3, 100);
        assert_eq!(engine.engine_kind(), TerminalEngineKind::Alacritty);
        assert_eq!(engine.tick_animations(10), None);
        engine.feed(b"hi");
        let snap = engine.snapshot();
        assert_eq!(snap.engine, TerminalEngineKind::Alacritty);
        assert_eq!((snap.cols, snap.rows), (10, 3));
        assert_eq!(snap.lines.len(), 3);
        assert_eq!(text_of(&snap).lines().next(), Some("hi"));
        assert_eq!((snap.cursor.col, snap.cursor.row, snap.cursor.visible), (2, 0, true));
        assert_eq!(snap.default_foreground, DEFAULT_FG);
        assert_eq!(snap.default_background, DEFAULT_BG);
        assert_eq!(snap.palette.len(), 256);
        assert_eq!(snap.palette.get(1).expect("palette"), ANSI.get(1).expect("ansi"));
        assert!(snap.graphics.is_empty());
        assert_eq!(snap.osc7501, None);
        assert!(engine.capabilities().features.osc7501);
    }

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn styles_wide_and_combining_cells_and_modes() {
        let mut engine = AlacrittyEngine::new(8, 2, 100);
        engine.feed(b"\x1b[1;3;4;9;31mX\xe2\x80\x8by\xe4\xb8\xad\x1b[0m");
        let styled = engine.snapshot();
        let styled_cell = cell(&styled, 0, 0);
        assert!(
            styled_cell.font.bold
                && styled_cell.font.italic
                && styled_cell.decor.underline
                && styled_cell.decor.strikeout,
            "{styled_cell:?}"
        );
        assert_eq!(styled_cell.foreground, *ANSI.get(1).expect("ansi"));
        assert!(styled_cell.text.contains('X') && styled_cell.text.contains('\u{200b}'));
        let wide = cell(&styled, 0, 2);
        assert!(wide.layout.wide && wide.text.contains('中'));
        assert!(cell(&styled, 0, 3).layout.wide_spacer);
        engine.feed(b"\x1b[?25l\x1b[?1049h\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b[?1004h\x1b[=1;1u\x1b[>1u");
        let snap = engine.snapshot();
        assert!(!snap.cursor.visible);
        assert_eq!(snap.cursor.shape, TerminalCursorShape::Hidden);
        assert!(snap.modes.screen.alternate_screen);
        assert!(snap.modes.input.bracketed_paste && snap.modes.input.focus_events);
        assert!(snap.modes.mouse.mouse_report_click);
        assert!(!snap.modes.mouse.mouse_drag && !snap.modes.mouse.mouse_motion);
        assert!(snap.modes.screen.sgr_mouse);
        assert_eq!(snap.modes.kitty_keyboard_flags, 1);
        engine.feed(b"\x1b[?1002h");
        assert!(engine.snapshot().modes.mouse.mouse_drag);
        engine.feed(b"\x1b[?1003h");
        assert!(engine.snapshot().modes.mouse.mouse_motion);
        engine.feed(
            b"\x1b[?1049l\x1b[>0u\x1b[?25h\x1b[?1h\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1004l",
        );
        let snap = engine.snapshot();
        assert!(!snap.modes.screen.alternate_screen && !snap.modes.mouse.mouse_report_click);
        assert!(snap.modes.input.application_cursor);
        assert!(snap.cursor.visible);
    }

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn queues_da1_cursor_and_color_replies() {
        let mut engine = AlacrittyEngine::new(10, 4, 100);
        engine.feed(b"\x1b[c\x1b[6n\x1b]10;?\x1b\\\x1b]11;?\x1b\\");
        let responses = engine
            .take_responses()
            .into_iter()
            .map(|b| String::from_utf8(b).expect("utf8"))
            .collect::<Vec<_>>();
        assert_eq!(responses.len(), 4, "{responses:?}");
        assert_eq!(responses.first().expect("da1").as_str(), "\x1b[?6c");
        assert_eq!(responses.get(1).expect("cursor").as_str(), "\x1b[1;1R");
        assert_eq!(responses.get(2).expect("fg").as_str(), "\x1b]10;rgb:d8d8/dede/e9e9\x1b\\");
        assert_eq!(responses.get(3).expect("bg").as_str(), "\x1b]11;rgb:1e1e/1f1f/2929\x1b\\");
        assert!(engine.take_responses().is_empty());
        engine.resize(20, 5, 9, 18);
        engine.feed(b"\x1b]4;1;rgb:12/34/56\x1b\\\x1b[31mX");
        let snap = engine.snapshot();
        assert_eq!(cell(&snap, 0, 0).foreground, TerminalColor::new(0x12, 0x34, 0x56));
        assert_eq!(snap.palette.get(1).expect("palette"), &TerminalColor::new(0x12, 0x34, 0x56));
        engine.feed(b"\x1b]10;rgb:ab/cd/ef\x1b\\\x1b]10;?\x1b\\");
        let color = String::from_utf8(engine.take_responses().remove(0)).expect("utf8");
        assert!(color.contains("abab/cdcd/efef"), "{color}");
    }

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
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

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn palette_edges_and_cursor_shapes_and_wrapping() {
        let mut engine = AlacrittyEngine::new(10, 2, 10);
        engine.feed(b"\x1b[2J\x1b[1;1H");
        let snap = engine.snapshot();
        assert_eq!(cell(&snap, 0, 0).text, " ");
        let colors = Colors::default();
        assert_eq!(palette_color(16, &colors), TerminalColor::new(0, 0, 0));
        assert_eq!(palette_color(231, &colors), TerminalColor::new(255, 255, 255));
        assert_eq!(palette_color(255, &colors), TerminalColor::new(238, 238, 238));
        assert_eq!(palette_color(NamedColor::Foreground as usize, &colors), DEFAULT_FG);
        assert_eq!(palette_color(NamedColor::Background as usize, &colors), DEFAULT_BG);
        assert_eq!(
            palette_color(NamedColor::DimRed as usize, &colors),
            TerminalColor::new(205 / 2, 49 / 2, 49 / 2)
        );
        assert_eq!(
            palette_color(NamedColor::DimForeground as usize, &colors),
            TerminalColor::new(108, 111, 116)
        );
        assert_eq!(map_cursor_shape(CursorShape::Underline), TerminalCursorShape::Underline);
        assert_eq!(map_cursor_shape(CursorShape::Beam), TerminalCursorShape::Beam);
        assert_eq!(map_cursor_shape(CursorShape::HollowBlock), TerminalCursorShape::HollowBlock);
        engine.feed(b"0123456789ABCDEFGHIJ");
        let snap = engine.snapshot();
        assert!(row(&snap, 0).wrapped, "wrapped flag set on last cell");
    }
}

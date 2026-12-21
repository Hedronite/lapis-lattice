//! Pure terminal input encoders: keyboard, mouse, paste, focus and selection.
use crate::services::{TerminalModes, TerminalSnapshot};
use gpui_kit::Modifiers;

/// One mouse gesture converted into terminal input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MouseKind {
    /// Button press.
    Press,
    /// Drag with a held button.
    Drag,
    /// Button release.
    Release,
    /// Motion without a button.
    Motion,
    /// Scroll up.
    WheelUp,
    /// Scroll down.
    WheelDown,
}

/// Mouse button carried by a gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MouseButton {
    /// Primary button.
    Left,
    /// Middle button.
    Middle,
    /// Secondary button.
    Right,
    /// No button (wheel/motion).
    None,
}

/// Cell and pixel coordinates plus the mouse mode for one gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MouseInput {
    /// Gesture kind.
    pub kind: MouseKind,
    /// Button for the gesture.
    pub button: MouseButton,
    /// Zero-based grid column.
    pub col: u16,
    /// Zero-based grid row.
    pub row: u16,
    /// Zero-based pixel x within the viewport.
    pub pixel_x: u32,
    /// Zero-based pixel y within the viewport.
    pub pixel_y: u32,
    /// Use SGR-Pixels (1016) coordinates instead of SGR (1006) cells.
    pub pixels: bool,
}

const CURSOR_KEYS: &[(&str, char)] = &[("up", 'A'), ("down", 'B'), ("right", 'C'), ("left", 'D')];

const NAMED_KEYS: &[(&str, &[u8])] = &[
    ("home", b"\x1b[H"),
    ("end", b"\x1b[F"),
    ("insert", b"\x1b[2~"),
    ("delete", b"\x1b[3~"),
    ("pageup", b"\x1b[5~"),
    ("pagedown", b"\x1b[6~"),
    ("enter", b"\r"),
    ("return", b"\r"),
    ("tab", b"\t"),
    ("backspace", b"\x7f"),
    ("escape", b"\x1b"),
    ("space", b" "),
];

fn kitty_modifiers(modifiers: Modifiers) -> u8 {
    let mut bits = 0u8;
    if modifiers.shift {
        bits |= 1;
    }
    if modifiers.alt {
        bits |= 2;
    }
    if modifiers.control {
        bits |= 4;
    }
    if modifiers.platform {
        bits |= 8;
    }
    1 + bits
}

fn append_cursor(key: &str, modifiers: Modifiers, modes: &TerminalModes, out: &mut Vec<u8>) -> bool {
    let Some(letter) = CURSOR_KEYS.iter().find_map(|(name, letter)| (*name == key).then_some(*letter)) else {
        return false;
    };
    let mods = kitty_modifiers(modifiers);
    if mods > 1 {
        out.extend_from_slice(format!("\x1b[1;{mods}{letter}").as_bytes());
    } else {
        let lead = if modes.input.application_cursor { 'O' } else { '[' };
        out.extend_from_slice(format!("\x1b{lead}{letter}").as_bytes());
    }
    true
}

fn append_kitty_escape(modifiers: Modifiers, out: &mut Vec<u8>) {
    let mods = kitty_modifiers(modifiers);
    if mods == 1 {
        out.extend_from_slice(b"\x1b[27u");
    } else {
        out.extend_from_slice(format!("\x1b[27;{mods}u").as_bytes());
    }
}

fn named_bytes(key: &str) -> Option<&'static [u8]> {
    NAMED_KEYS.iter().find_map(|(name, bytes)| (*name == key).then_some(*bytes))
}

fn named_key_bytes(key: &str, modifiers: Modifiers) -> Option<&'static [u8]> {
    let bytes = named_bytes(key)?;
    Some(if key == "tab" && modifiers.shift { b"\x1b[Z" } else { bytes })
}

fn append_named(key: &str, modifiers: Modifiers, modes: &TerminalModes, out: &mut Vec<u8>) -> bool {
    if key == "escape" && modes.kitty_keyboard_flags > 0 {
        append_kitty_escape(modifiers, out);
        return true;
    }
    let Some(bytes) = named_key_bytes(key, modifiers) else {
        return false;
    };
    if modifiers.alt {
        out.push(0x1b);
    }
    out.extend_from_slice(bytes);
    true
}

fn printable_text<'a>(key: &'a str, key_char: Option<&'a str>) -> &'a str {
    match key_char {
        Some(text) if !text.is_empty() && !text.chars().any(char::is_control) => text,
        _ => key,
    }
}

fn key_code_point(key: &str) -> Option<u32> {
    let mut chars = key.chars();
    let ch = chars.next()?;
    (chars.next().is_none() && !ch.is_control()).then_some(u32::from(ch))
}

fn is_chord(modifiers: Modifiers) -> bool {
    modifiers.control || modifiers.alt || modifiers.platform
}

fn append_kitty_text(text: &str, out: &mut Vec<u8>) -> bool {
    if text.is_empty() {
        return false;
    }
    if text.chars().any(char::is_control) {
        return false;
    }
    out.extend_from_slice(text.as_bytes());
    true
}

fn append_kitty_csi_u(source: &str, modifiers: Modifiers, out: &mut Vec<u8>) -> bool {
    let Some(code) = key_code_point(source) else {
        return false;
    };
    let mods = kitty_modifiers(modifiers);
    if mods == 1 {
        out.extend_from_slice(format!("\x1b[{code}u").as_bytes());
    } else {
        out.extend_from_slice(format!("\x1b[{code};{mods}u").as_bytes());
    }
    true
}

fn append_kitty(
    key: &str,
    key_char: Option<&str>,
    modifiers: Modifiers,
    modes: &TerminalModes,
    out: &mut Vec<u8>,
) -> bool {
    let flags = modes.kitty_keyboard_flags;
    if flags == 0 {
        return false;
    }
    let chord = is_chord(modifiers);
    let text = printable_text(key, key_char);
    if !chord && flags & 8 == 0 {
        return append_kitty_text(text, out);
    }
    let source = if chord { key } else { text };
    append_kitty_csi_u(source, modifiers, out)
}

fn append_plain(key: &str, key_char: Option<&str>, modifiers: Modifiers, out: &mut Vec<u8>) {
    let chord = is_chord(modifiers);
    let text = if chord { key } else { printable_text(key, key_char) };
    if modifiers.alt {
        out.push(0x1b);
    }
    if modifiers.control {
        let mut chars = text.chars();
        if let (Some(ch), None) = (chars.next(), chars.next()) {
            let lower = ch.to_ascii_lowercase();
            if lower.is_ascii_alphabetic() {
                out.push(lower as u8 & 0x1f);
                return;
            }
        }
    }
    out.extend_from_slice(text.as_bytes());
}

/// Encode one key event into the terminal output buffer using the current modes.
pub(crate) fn encode_key(
    key: &str,
    key_char: Option<&str>,
    modifiers: Modifiers,
    modes: &TerminalModes,
    out: &mut Vec<u8>,
) {
    if append_cursor(key, modifiers, modes, out) {
        return;
    }
    if append_named(key, modifiers, modes, out) {
        return;
    }
    if append_kitty(key, key_char, modifiers, modes, out) {
        return;
    }
    append_plain(key, key_char, modifiers, out);
}

fn mouse_suffix(kind: MouseKind) -> char {
    if kind == MouseKind::Release { 'm' } else { 'M' }
}

fn mouse_coordinates(input: MouseInput, pixels: bool) -> (u64, u64) {
    if pixels {
        (u64::from(input.pixel_x) + 1, u64::from(input.pixel_y) + 1)
    } else {
        (u64::from(input.col) + 1, u64::from(input.row) + 1)
    }
}

fn mouse_pixels(input: MouseInput, modes: &TerminalModes) -> Option<bool> {
    if !mouse_active(input.kind, modes) {
        return None;
    }
    let pixels = input.pixels && modes.screen.sgr_pixels;
    if !pixels && !modes.screen.sgr_mouse {
        return None;
    }
    Some(pixels)
}

/// Encode a mouse gesture as SGR 1006 or SGR-Pixels 1016 into `out`; returns false when
/// local selection/scrollback owns the gesture.
pub(crate) fn encode_mouse(input: MouseInput, modes: &TerminalModes, out: &mut Vec<u8>) -> bool {
    let Some(pixels) = mouse_pixels(input, modes) else {
        return false;
    };
    let code = mouse_code(input);
    let suffix = mouse_suffix(input.kind);
    let (x, y) = mouse_coordinates(input, pixels);
    out.extend_from_slice(format!("\x1b[<{code};{x};{y}{suffix}").as_bytes());
    true
}

/// Append pasted text into `out`, wrapping it for bracketed-paste mode.
pub(crate) fn append_paste(text: &str, modes: &TerminalModes, out: &mut Vec<u8>) {
    if modes.input.bracketed_paste {
        out.extend_from_slice(b"\x1b[200~");
        out.extend_from_slice(text.as_bytes());
        out.extend_from_slice(b"\x1b[201~");
    } else {
        out.extend_from_slice(text.as_bytes());
    }
}

/// Append focus report bytes when the child enabled focus reporting.
pub(crate) fn append_focus(focused: bool, modes: &TerminalModes, out: &mut Vec<u8>) {
    if !modes.input.focus_events {
        return;
    }
    out.extend_from_slice(if focused { b"\x1b[I" } else { b"\x1b[O" });
}

fn mouse_button_code(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::None => 35,
    }
}

fn click_or_drag(modes: &TerminalModes) -> bool {
    modes.mouse.mouse_report_click || modes.mouse.mouse_drag
}

fn any_mouse(modes: &TerminalModes) -> bool {
    click_or_drag(modes) || modes.mouse.mouse_motion
}

fn mouse_active(kind: MouseKind, modes: &TerminalModes) -> bool {
    match kind {
        MouseKind::Press => modes.mouse.mouse_report_click,
        MouseKind::Drag => modes.mouse.mouse_drag,
        MouseKind::Release => click_or_drag(modes),
        MouseKind::Motion => modes.mouse.mouse_motion,
        MouseKind::WheelUp | MouseKind::WheelDown => any_mouse(modes),
    }
}

fn mouse_code(input: MouseInput) -> u8 {
    match input.kind {
        MouseKind::WheelUp => 64,
        MouseKind::WheelDown => 65,
        MouseKind::Motion => 35,
        MouseKind::Drag => 32 + mouse_button_code(input.button),
        MouseKind::Press | MouseKind::Release => mouse_button_code(input.button),
    }
}

fn selection_row(line: &crate::services::TerminalRow, from: u16, to: u16) -> String {
    let mut out = String::new();
    for col in from..=to {
        if let Some(cell) = line.cells.get(usize::from(col))
            && !cell.layout.hidden
            && !cell.layout.wide_spacer
        {
            out.push_str(&cell.text);
        }
    }
    out
}

/// Copy a row-major cell selection as plain text, skipping cells outside the snapshot.
pub(crate) fn copy_selection(snapshot: &TerminalSnapshot, start: (u16, u16), end: (u16, u16)) -> String {
    let (first, last) = if start <= end { (start, end) } else { (end, start) };
    let mut lines = Vec::new();
    for row in first.0..=last.0 {
        let Some(line) = snapshot.lines.get(usize::from(row)) else {
            continue;
        };
        let from = if row == first.0 { first.1 } else { 0 };
        let last_col = u16::try_from(line.cells.len().saturating_sub(1)).unwrap_or(0);
        let to = if row == last.0 { last.1 } else { last_col };
        lines.push(selection_row(line, from, to));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{
        TerminalCell, TerminalCellLayout, TerminalCursor, TerminalCursorShape, TerminalDecor,
        TerminalEngineKind, TerminalFont, TerminalId, TerminalInputModes, TerminalMouseModes, TerminalRow,
        TerminalScreenModes,
    };
    use gpui_kit::Keystroke;

    fn key_bytes(key: &str, modifiers: Modifiers, modes: &TerminalModes) -> Vec<u8> {
        let mut out = Vec::new();
        super::encode_key(key, None, modifiers, modes, &mut out);
        out
    }

    fn keystroke_bytes(keystroke: &Keystroke, modes: &TerminalModes) -> Vec<u8> {
        let mut out = Vec::new();
        super::encode_key(
            &keystroke.key,
            keystroke.key_char.as_deref(),
            keystroke.modifiers,
            modes,
            &mut out,
        );
        out
    }

    fn mouse_bytes(input: MouseInput, modes: &TerminalModes) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        super::encode_mouse(input, modes, &mut out).then_some(out)
    }

    fn paste_bytes(text: &str, modes: &TerminalModes) -> Vec<u8> {
        let mut out = Vec::new();
        super::append_paste(text, modes, &mut out);
        out
    }

    fn focus_bytes(focused: bool, modes: &TerminalModes) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        super::append_focus(focused, modes, &mut out);
        (!out.is_empty()).then_some(out)
    }

    fn modes() -> TerminalModes {
        TerminalModes::default()
    }

    fn mods(control: bool, alt: bool, shift: bool) -> Modifiers {
        Modifiers { control, alt, shift, platform: false, function: false }
    }

    fn platform_mods() -> Modifiers {
        Modifiers { platform: true, ..Modifiers::default() }
    }

    fn keystroke(key: &str, key_char: Option<&str>, modifiers: Modifiers) -> Keystroke {
        Keystroke { key: key.into(), key_char: key_char.map(str::to_string), modifiers }
    }

    fn cell(ch: &str) -> TerminalCell {
        TerminalCell {
            text: ch.into(),
            foreground: Default::default(),
            background: Default::default(),
            font: TerminalFont::default(),
            decor: TerminalDecor::default(),
            layout: TerminalCellLayout::default(),
        }
    }

    fn snapshot() -> TerminalSnapshot {
        TerminalSnapshot {
            id: TerminalId(1),
            revision: 1,
            engine: TerminalEngineKind::Alacritty,
            cols: 3,
            rows: 2,
            lines: vec![
                TerminalRow { cells: vec![cell("a"), cell("b"), cell("c")], wrapped: false },
                TerminalRow { cells: vec![cell("d"), cell("e"), cell("f")], wrapped: false },
            ],
            cursor: TerminalCursor { col: 0, row: 0, visible: true, shape: TerminalCursorShape::Block },
            default_foreground: Default::default(),
            default_background: Default::default(),
            palette: vec![],
            modes: modes(),
            osc7501: None,
            graphics: vec![],
            scrollback_lines: 0,
        }
    }

    /// # Panics
    #[test]
    fn keyboard_standard_control_alt_and_application_cursor() {
        let plain = modes();
        let none = mods(false, false, false);
        assert_eq!(key_bytes("a", none, &plain), b"a");
        assert_eq!(key_bytes("a", mods(true, false, false), &plain), vec![1]);
        assert_eq!(key_bytes("C", mods(true, false, true), &plain), vec![3]);
        assert_eq!(key_bytes("x", mods(false, true, false), &plain), b"\x1bx");
        assert_eq!(key_bytes("enter", none, &plain), b"\r");
        assert_eq!(key_bytes("return", mods(false, true, false), &plain), b"\x1b\r");
        assert_eq!(key_bytes("tab", none, &plain), b"\t");
        assert_eq!(key_bytes("tab", mods(false, false, true), &plain), b"\x1b[Z");
        assert_eq!(key_bytes("backspace", none, &plain), vec![0x7f]);
        assert_eq!(key_bytes("escape", none, &plain), vec![0x1b]);
        assert_eq!(key_bytes("space", none, &plain), b" ");
        assert_eq!(key_bytes("home", none, &plain), b"\x1b[H");
        assert_eq!(key_bytes("end", none, &plain), b"\x1b[F");
        assert_eq!(key_bytes("insert", none, &plain), b"\x1b[2~");
        assert_eq!(key_bytes("delete", none, &plain), b"\x1b[3~");
        assert_eq!(key_bytes("pageup", none, &plain), b"\x1b[5~");
        assert_eq!(key_bytes("pagedown", none, &plain), b"\x1b[6~");
        assert_eq!(key_bytes("up", none, &plain), b"\x1b[A");
        assert_eq!(key_bytes("down", none, &plain), b"\x1b[B");
        assert_eq!(key_bytes("right", none, &plain), b"\x1b[C");
        assert_eq!(key_bytes("left", mods(true, false, false), &plain), b"\x1b[1;5D");
        let mut application = plain;
        application.input.application_cursor = true;
        assert_eq!(key_bytes("down", none, &application), b"\x1bOB");
        assert_eq!(key_bytes("9", mods(true, false, false), &plain), b"9");
        assert_eq!(key_bytes("ctrl", mods(true, false, false), &plain), b"ctrl");
        assert_eq!(key_bytes("é", none, &plain), "é".as_bytes());
    }

    /// # Panics
    #[test]
    fn keyboard_kitty_uses_plain_text_for_unmodified_printable_keys() {
        let mut kitty = modes();
        kitty.kitty_keyboard_flags = 1;
        let none = mods(false, false, false);
        let shift = mods(false, false, true);
        assert_eq!(key_bytes("a", none, &kitty), b"a");
        assert_eq!(keystroke_bytes(&keystroke("a", Some("a"), none), &kitty), b"a");
        assert_eq!(keystroke_bytes(&keystroke("a", Some("A"), shift), &kitty), b"A");
        assert_eq!(key_bytes("A", none, &kitty), b"A");
        assert_eq!(keystroke_bytes(&keystroke("slash", Some("?"), shift), &kitty), b"?");
        assert_eq!(key_bytes("escape", none, &kitty), b"\x1b[27u");
        assert_eq!(key_bytes("escape", shift, &kitty), b"\x1b[27;2u");
        assert_eq!(key_bytes("a", mods(true, false, false), &kitty), b"\x1b[97;5u");
        assert_eq!(key_bytes("a", mods(false, true, false), &kitty), b"\x1b[97;3u");
        assert_eq!(key_bytes("x", mods(false, true, false), &kitty), b"\x1b[120;3u");
        assert_eq!(key_bytes("p", platform_mods(), &kitty), b"\x1b[112;9u");
        assert_eq!(key_bytes("up", shift, &kitty), b"\x1b[1;2A");
        assert_eq!(
            keystroke_bytes(&keystroke("a", Some("\x01"), mods(true, false, false)), &kitty),
            b"\x1b[97;5u"
        );
        assert_eq!(
            keystroke_bytes(&keystroke("a", Some("å"), mods(false, true, false)), &kitty),
            b"\x1b[97;3u"
        );
        assert_eq!(keystroke_bytes(&keystroke("ctrl", None, mods(true, false, false)), &kitty), b"ctrl");
    }

    /// # Panics
    #[test]
    fn keyboard_plain_chords_use_logical_key_and_printable_fallback() {
        let plain = modes();
        let none = mods(false, false, false);
        let control = mods(true, false, false);
        let alt = mods(false, true, false);
        assert_eq!(keystroke_bytes(&keystroke("a", Some(""), none), &plain), b"a");
        assert_eq!(keystroke_bytes(&keystroke("a", Some("\x01"), none), &plain), b"a");
        assert_eq!(keystroke_bytes(&keystroke("a", Some("A"), none), &plain), b"A");
        assert_eq!(keystroke_bytes(&keystroke("a", Some("å"), control), &plain), vec![1]);
        assert_eq!(keystroke_bytes(&keystroke("a", Some("å"), alt), &plain), b"\x1ba");
        assert_eq!(keystroke_bytes(&keystroke("a", Some("å"), platform_mods()), &plain), b"a");
        let mut kitty = modes();
        kitty.kitty_keyboard_flags = 1;
        assert_eq!(keystroke_bytes(&keystroke("a", Some(""), none), &kitty), b"a");
        assert_eq!(keystroke_bytes(&keystroke("a", Some("\x01"), none), &kitty), b"a");
        assert_eq!(keystroke_bytes(&keystroke("\x01", None, none), &kitty), vec![1]);
        assert_eq!(
            keystroke_bytes(&keystroke("\x01", None, control), &kitty),
            vec![1],
            "control characters are not CSI-u code points"
        );
        let mut out = Vec::new();
        assert!(!super::append_kitty("", None, none, &kitty, &mut out));
        assert!(out.is_empty());
        assert!(super::append_kitty_text("a", &mut out));
        assert_eq!(out, b"a");
    }

    /// # Panics
    #[test]
    fn keyboard_kitty_report_all_and_standard_control_modes() {
        let mut kitty = modes();
        kitty.kitty_keyboard_flags = 9;
        let none = mods(false, false, false);
        assert_eq!(key_bytes("a", none, &kitty), b"\x1b[97u");
        assert_eq!(keystroke_bytes(&keystroke("a", Some("b"), none), &kitty), b"\x1b[98u");
        assert_eq!(key_bytes("z", mods(false, false, true), &kitty), b"\x1b[122;2u");
        assert_eq!(key_bytes("escape", none, &kitty), b"\x1b[27u");
        let plain = modes();
        assert_eq!(key_bytes("a", mods(true, false, false), &plain), vec![1]);
        assert_eq!(keystroke_bytes(&keystroke("a", Some("\x01"), mods(true, false, false)), &plain), vec![1]);
        assert_eq!(key_bytes("escape", none, &plain), vec![0x1b]);
    }

    /// # Panics
    #[test]
    fn mouse_sgr_coordinates_respect_screen_modes() {
        let mut on = modes();
        on.mouse = TerminalMouseModes { mouse_report_click: true, mouse_drag: true, mouse_motion: true };
        on.screen = TerminalScreenModes { sgr_mouse: true, sgr_pixels: false, alternate_screen: false };
        let input = MouseInput {
            kind: MouseKind::Press,
            button: MouseButton::Left,
            col: 4,
            row: 2,
            pixel_x: 40,
            pixel_y: 20,
            pixels: false,
        };
        assert_eq!(mouse_bytes(input, &on), Some(b"\x1b[<0;5;3M".to_vec()));
        let pixels = MouseInput { pixels: true, ..input };
        assert_eq!(mouse_bytes(pixels, &on), Some(b"\x1b[<0;5;3M".to_vec()), "1016 requires mode");
        let mut pixel_mode = on;
        pixel_mode.screen.sgr_pixels = true;
        assert_eq!(mouse_bytes(pixels, &pixel_mode), Some(b"\x1b[<0;41;21M".to_vec()));
        assert_eq!(mouse_bytes(input, &pixel_mode), Some(b"\x1b[<0;5;3M".to_vec()));
        let mut pixel_only = pixel_mode;
        pixel_only.screen.sgr_mouse = false;
        assert_eq!(mouse_bytes(pixels, &pixel_only), Some(b"\x1b[<0;41;21M".to_vec()));
        assert_eq!(mouse_bytes(input, &pixel_only), None);
    }

    /// # Panics
    #[test]
    fn mouse_sgr_button_drag_and_release_codes() {
        let mut on = modes();
        on.mouse = TerminalMouseModes { mouse_report_click: true, mouse_drag: true, mouse_motion: true };
        on.screen = TerminalScreenModes { sgr_mouse: true, sgr_pixels: false, alternate_screen: false };
        let input = MouseInput {
            kind: MouseKind::Press,
            button: MouseButton::Left,
            col: 4,
            row: 2,
            pixel_x: 40,
            pixel_y: 20,
            pixels: false,
        };
        for (button, expected) in [
            (MouseButton::Left, b"\x1b[<0;5;3M".to_vec()),
            (MouseButton::Middle, b"\x1b[<1;5;3M".to_vec()),
            (MouseButton::Right, b"\x1b[<2;5;3M".to_vec()),
            (MouseButton::None, b"\x1b[<35;5;3M".to_vec()),
        ] {
            assert_eq!(mouse_bytes(MouseInput { button, ..input }, &on), Some(expected));
        }
        assert_eq!(
            mouse_bytes(MouseInput { kind: MouseKind::Drag, ..input }, &on),
            Some(b"\x1b[<32;5;3M".to_vec())
        );
        for (button, expected) in [(MouseButton::Middle, 33), (MouseButton::Right, 34)] {
            let drag = MouseInput { kind: MouseKind::Drag, button, ..input };
            assert_eq!(mouse_bytes(drag, &on), Some(format!("\x1b[<{expected};5;3M").into_bytes()));
        }
        assert_eq!(
            mouse_bytes(MouseInput { kind: MouseKind::Release, ..input }, &on),
            Some(b"\x1b[<0;5;3m".to_vec())
        );
    }

    /// # Panics
    #[test]
    fn mouse_modes_gate_drag_motion_and_wheel() {
        let input = MouseInput {
            kind: MouseKind::Press,
            button: MouseButton::Left,
            col: 4,
            row: 2,
            pixel_x: 40,
            pixel_y: 20,
            pixels: false,
        };
        let mut on = modes();
        on.mouse = TerminalMouseModes { mouse_report_click: true, mouse_drag: true, mouse_motion: true };
        on.screen = TerminalScreenModes { sgr_mouse: true, sgr_pixels: false, alternate_screen: false };
        assert_eq!(
            mouse_bytes(MouseInput { kind: MouseKind::Motion, ..input }, &on),
            Some(b"\x1b[<35;5;3M".to_vec())
        );
        assert_eq!(
            mouse_bytes(MouseInput { kind: MouseKind::WheelUp, ..input }, &on),
            Some(b"\x1b[<64;5;3M".to_vec())
        );
        assert_eq!(
            mouse_bytes(MouseInput { kind: MouseKind::WheelDown, ..input }, &on),
            Some(b"\x1b[<65;5;3M".to_vec())
        );
        let mut click_only = on;
        click_only.mouse.mouse_drag = false;
        click_only.mouse.mouse_motion = false;
        assert_eq!(mouse_bytes(MouseInput { kind: MouseKind::Drag, ..input }, &click_only), None);
        assert_eq!(mouse_bytes(MouseInput { kind: MouseKind::Motion, ..input }, &click_only), None);
        let mut drag_only = click_only;
        drag_only.mouse.mouse_report_click = false;
        drag_only.mouse.mouse_drag = true;
        assert_eq!(mouse_bytes(input, &drag_only), None);
        assert_eq!(
            mouse_bytes(MouseInput { kind: MouseKind::Release, ..input }, &drag_only),
            Some(b"\x1b[<0;5;3m".to_vec())
        );
    }

    /// # Panics
    #[test]
    fn mouse_wheel_and_release_mode_edges() {
        let mut on = modes();
        on.mouse = TerminalMouseModes { mouse_report_click: true, mouse_drag: true, mouse_motion: true };
        on.screen = TerminalScreenModes { sgr_mouse: true, sgr_pixels: false, alternate_screen: false };
        let input = MouseInput {
            kind: MouseKind::WheelUp,
            button: MouseButton::None,
            col: 4,
            row: 2,
            pixel_x: 40,
            pixel_y: 20,
            pixels: false,
        };
        let mut click_only = on;
        click_only.mouse.mouse_drag = false;
        click_only.mouse.mouse_motion = false;
        assert_eq!(mouse_bytes(input, &click_only), Some(b"\x1b[<64;5;3M".to_vec()));
        let mut drag_only = click_only;
        drag_only.mouse.mouse_report_click = false;
        drag_only.mouse.mouse_drag = true;
        assert_eq!(mouse_bytes(input, &drag_only), Some(b"\x1b[<64;5;3M".to_vec()));
        let mut motion_only = drag_only;
        motion_only.mouse.mouse_drag = false;
        motion_only.mouse.mouse_motion = true;
        assert_eq!(mouse_bytes(input, &motion_only), Some(b"\x1b[<64;5;3M".to_vec()));
        let mut none = motion_only;
        none.mouse.mouse_motion = false;
        assert_eq!(mouse_bytes(input, &none), None);
    }

    /// # Panics
    #[test]
    fn paste_focus_and_selection_helpers() {
        let mut paste_modes = modes();
        assert_eq!(paste_bytes("hi", &paste_modes), b"hi");
        paste_modes.input =
            TerminalInputModes { application_cursor: false, bracketed_paste: true, focus_events: true };
        assert_eq!(paste_bytes("hi", &paste_modes), b"\x1b[200~hi\x1b[201~");
        assert_eq!(focus_bytes(true, &paste_modes), Some(b"\x1b[I".to_vec()));
        assert_eq!(focus_bytes(false, &paste_modes), Some(b"\x1b[O".to_vec()));
        assert_eq!(focus_bytes(true, &modes()), None);
        let snapshot = snapshot();
        assert_eq!(copy_selection(&snapshot, (0, 1), (1, 1)), "bc\nde");
        assert_eq!(copy_selection(&snapshot, (1, 1), (0, 1)), "bc\nde");
        assert_eq!(copy_selection(&snapshot, (0, 0), (0, 2)), "abc");
        assert_eq!(copy_selection(&snapshot, (2, 0), (2, 0)), "");
        assert_eq!(copy_selection(&snapshot, (0, 9), (0, 9)), "");
        let mut hidden = snapshot.clone();
        let line = hidden.lines.first_mut().expect("line");
        line.cells.first_mut().expect("first cell").layout.hidden = true;
        line.cells.get_mut(1).expect("second cell").layout.wide_spacer = true;
        assert_eq!(copy_selection(&hidden, (0, 0), (0, 2)), "c");
        let mut empty = snapshot;
        empty.lines.first_mut().expect("line").cells.clear();
        assert_eq!(copy_selection(&empty, (0, 0), (0, 0)), "");
    }
}

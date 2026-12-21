use super::*;
use crate::services::{
    TerminalCaps, TerminalFeatureCaps, TerminalInputModes, TerminalMouseModes, TerminalScreenModes,
};

fn reporting_snapshot() -> TerminalSnapshot {
    let mut snapshot = default_snapshot();
    snapshot.modes = TerminalModes {
        input: TerminalInputModes { application_cursor: false, bracketed_paste: true, focus_events: true },
        mouse: TerminalMouseModes { mouse_report_click: true, mouse_drag: true, mouse_motion: true },
        screen: TerminalScreenModes { sgr_mouse: true, sgr_pixels: true, alternate_screen: false },
        kitty_keyboard_flags: 1,
    };
    snapshot
}

fn down_event() -> MouseDownEvent {
    MouseDownEvent {
        button: MouseButton::Left,
        position: point(px(25.), px(25.)),
        modifiers: Default::default(),
        click_count: 1,
        first_mouse: false,
    }
}

fn move_event(pressed: bool) -> MouseMoveEvent {
    MouseMoveEvent {
        position: point(px(25.), px(25.)),
        pressed_button: pressed.then_some(MouseButton::Left),
        modifiers: Default::default(),
    }
}

fn up_event() -> MouseUpEvent {
    MouseUpEvent {
        button: MouseButton::Left,
        position: point(px(25.), px(25.)),
        modifiers: Default::default(),
        click_count: 1,
    }
}

fn wheel_event(delta: ScrollDelta) -> ScrollWheelEvent {
    ScrollWheelEvent {
        position: point(px(25.), px(25.)),
        delta,
        modifiers: Default::default(),
        touch_phase: Default::default(),
    }
}

fn pixel_caps() -> TerminalCaps {
    TerminalCaps {
        engine: TerminalEngineKind::Alacritty,
        features: TerminalFeatureCaps::default(),
        mouse_sgr_pixels: true,
        max_sessions: 4,
    }
}

#[gpui_kit::test]
fn keyboard_kitty_and_modified_keys_route_to_the_pty(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        fixture.set_snapshot(reporting_snapshot());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("open drawer view");
        handle.update(cx, |_, window, cx| view.update(cx, |v, cx| v.focus_here(window, cx))).unwrap();
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("a", cx);
        });
        cx.run_until_parked();
        assert_eq!(fixture.last_write(), Some(b"a".to_vec()), "plain printable key under Kitty flag 1");
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("cmd-b", cx);
        });
        cx.run_until_parked();
        assert_eq!(fixture.last_write(), Some(b"\x1b[98;9u".to_vec()), "modified key stays key");
    }
    run(cx);
}

fn fixed_geometry(view: &mut TerminalView) {
    view.geometry =
        crate::g2terminal::canvas::TerminalGeometry { cols: 80, rows: 24, cell_w_px: 10, cell_h_px: 20 };
}

#[gpui_kit::test]
fn bracketed_paste_focus_and_clipboard_copy_route_to_the_pty(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        fixture.set_snapshot(reporting_snapshot());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("open drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("hi".into())));
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("cmd-v", cx);
        });
        cx.run_until_parked();
        assert_eq!(fixture.last_write(), Some(b"\x1b[200~hi\x1b[201~".to_vec()), "bracketed paste");
        handle
            .update(cx, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.selection =
                        Some(crate::g2terminal::canvas::TerminalSelection { start: (0, 0), end: (0, 1) });
                    v.report_focus(true);
                    v.report_focus(false);
                });
            })
            .unwrap();
        let writes = fixture.writes();
        assert!(writes.iter().any(|(_, bytes)| bytes == b"\x1b[I"));
        assert!(writes.iter().any(|(_, bytes)| bytes == b"\x1b[O"));
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("cmd-c", cx);
        });
        assert_eq!(cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text())), Some("ab".into()));
    }
    run(cx);
}

#[gpui_kit::test]
fn mouse_reporting_encodes_sgr_pixels_wheel_motion_and_buttons(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        fixture.set_snapshot(reporting_snapshot());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("open drawer view");
        handle
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    fixed_geometry(v);
                    v.canvas_origin = (0., 0.);
                    v.caps = Some(pixel_caps());
                    v.mouse_down(&down_event(), window, cx);
                    v.mouse_move(&move_event(true), cx);
                    v.mouse_up(&up_event(), cx);
                    v.mouse_wheel(&wheel_event(ScrollDelta::Lines(point(0., 1.))), cx);
                    v.mouse_wheel(&wheel_event(ScrollDelta::Pixels(point(px(0.), px(-30.)))), cx);
                    v.mouse_wheel(&wheel_event(ScrollDelta::Lines(point(0., 0.))), cx);
                    v.mouse_move(&move_event(false), cx);
                });
            })
            .unwrap();
        assert_eq!(
            fixture.writes().into_iter().map(|(_, b)| b).collect::<Vec<_>>(),
            [
                b"\x1b[<0;21;21M".to_vec(),
                b"\x1b[<32;21;21M".to_vec(),
                b"\x1b[<0;21;21m".to_vec(),
                b"\x1b[<64;21;21M".to_vec(),
                b"\x1b[<65;21;21M".to_vec(),
                b"\x1b[<35;21;21M".to_vec(),
            ]
        );
    }
    run(cx);
}

#[gpui_kit::test]
fn mouse_reporting_off_keeps_selection_and_scrollback_local(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let mut local = reporting_snapshot();
        local.modes.screen.sgr_mouse = false;
        local.modes.screen.sgr_pixels = false;
        local.modes.mouse = TerminalMouseModes::default();
        local.modes.kitty_keyboard_flags = 0;
        local.modes.input.bracketed_paste = false;
        fixture.set_snapshot(local);
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("open drawer view");
        handle
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    v.snapshot = Some(Arc::new(reporting_snapshot_local()));
                    v.canvas_origin = (0., 0.);
                    v.mouse_down(&down_event(), window, cx);
                    v.mouse_move(&move_event(true), cx);
                    v.mouse_up(&up_event(), cx);
                    v.mouse_wheel(&wheel_event(ScrollDelta::Lines(point(0., 1.))), cx);
                    v.mouse_wheel(&wheel_event(ScrollDelta::Pixels(point(px(0.), px(-30.)))), cx);
                    for button in
                        [MouseButton::Navigate(Default::default()), MouseButton::Middle, MouseButton::Right]
                    {
                        v.mouse_down(&MouseDownEvent { button, ..down_event() }, window, cx);
                    }
                    assert!(v.selection.is_some(), "local selection owns press");
                    assert_eq!(v.scroll_offset, 1, "wheel down advances scrollback");
                });
            })
            .unwrap();
        assert!(fixture.writes().is_empty(), "reporting off keeps input local");
    }
    run(cx);
}

fn reporting_snapshot_local() -> TerminalSnapshot {
    let mut snapshot = reporting_snapshot();
    snapshot.modes.screen.sgr_mouse = false;
    snapshot.modes.screen.sgr_pixels = false;
    snapshot.modes.mouse = TerminalMouseModes::default();
    snapshot.modes.kitty_keyboard_flags = 0;
    snapshot.modes.input.bracketed_paste = false;
    snapshot
}

#[gpui_kit::test]
fn standard_key_path_without_kitty_mode_writes_plain_bytes(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        fixture.set_snapshot(reporting_snapshot_local());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("open drawer view");
        handle.update(cx, |_, window, cx| view.update(cx, |v, cx| v.focus_here(window, cx))).unwrap();
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("b", cx);
        });
        cx.run_until_parked();
        assert_eq!(fixture.last_write(), Some(b"b".to_vec()), "standard key path");
        assert!(view.read_with(cx, |v, _| v.key) > 0, "view key assigned");
    }
    run(cx);
}

#[gpui_kit::test]
fn terminal_focus_routes_control_alt_navigation_and_escape_to_pty(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let mut snapshot = reporting_snapshot_local();
        snapshot.modes.screen.sgr_mouse = true;
        fixture.set_snapshot(snapshot);
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("open drawer view");
        handle.update(cx, |_, window, cx| view.update(cx, |v, cx| v.focus_here(window, cx))).unwrap();
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        for (shortcut, expected) in [
            ("ctrl-w", vec![0x17]),
            ("ctrl-p", vec![0x10]),
            ("ctrl-k", vec![0x0b]),
            ("alt-x", b"\x1bx".to_vec()),
            ("escape", vec![0x1b]),
            ("tab", b"\t".to_vec()),
            ("enter", b"\r".to_vec()),
            ("a", b"a".to_vec()),
        ] {
            visual.update(|window, cx| {
                window.render_frame(cx);
                window.press(shortcut, cx);
            });
            cx.run_until_parked();
            assert_eq!(fixture.last_write(), Some(expected), "shortcut {shortcut}");
        }
        assert_eq!(handle.read_with(cx, |this, _| this.tabs.len()).unwrap(), 1, "ctrl-w did not close tab");
        assert!(handle.read_with(cx, |this, _| this.palette.is_none()).unwrap(), "ctrl-p stayed terminal");
    }
    run(cx);
}

#[gpui_kit::test]
fn terminal_focus_keeps_global_workspace_shortcuts(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("open drawer view");
        handle.update(cx, |_, window, cx| view.update(cx, |v, cx| v.focus_here(window, cx))).unwrap();
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        let writes = fixture.writes().len();
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("cmd-p", cx);
        });
        cx.run_until_parked();
        assert!(handle.read_with(cx, |this, _| this.palette.is_some()).unwrap(), "cmd-p opens palette");
        assert_eq!(fixture.writes().len(), writes, "global shortcut not written to PTY");
        handle
            .update(cx, |this, _, cx| {
                this.palette = None;
                cx.notify();
            })
            .unwrap();
        handle.update(cx, |_, window, cx| view.update(cx, |v, cx| v.focus_here(window, cx))).unwrap();
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("cmd-k", cx);
        });
        cx.run_until_parked();
        assert!(handle.read_with(cx, |this, _| this.menu.is_some()).unwrap(), "cmd-k opens commands");
        handle
            .update(cx, |this, window, cx| {
                this.menu = None;
                this.toggle_terminal_drawer(window, cx);
            })
            .unwrap();
        assert!(!handle.read_with(cx, |this, _| this.terminal.open).unwrap(), "drawer toggles closed");
    }
    run(cx);
}

#[gpui_kit::test]
fn mouse_reporting_reports_middle_right_and_navigation_buttons(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        fixture.set_snapshot(reporting_snapshot());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("open drawer view");
        handle
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| {
                    fixed_geometry(v);
                    v.canvas_origin = (0., 0.);
                    v.caps = Some(pixel_caps());
                    for button in
                        [MouseButton::Middle, MouseButton::Right, MouseButton::Navigate(Default::default())]
                    {
                        v.mouse_down(&MouseDownEvent { button, ..down_event() }, window, cx);
                    }
                });
            })
            .unwrap();
        assert_eq!(
            fixture.writes().into_iter().map(|(_, b)| b).collect::<Vec<_>>(),
            [b"\x1b[<1;21;21M".to_vec(), b"\x1b[<2;21;21M".to_vec(), b"\x1b[<35;21;21M".to_vec(),]
        );
    }
    run(cx);
}

#[gpui_kit::test]
fn bare_ctrl_c_writes_sigint_while_modified_copies_selection(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        fixture.set_snapshot(reporting_snapshot_local());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("open drawer view");
        handle.update(cx, |_, window, cx| view.update(cx, |v, cx| v.focus_here(window, cx))).unwrap();
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("ctrl-c", cx);
        });
        cx.run_until_parked();
        assert_eq!(fixture.last_write(), Some(vec![3]), "bare Ctrl+C sends SIGINT");
        handle
            .update(cx, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.selection =
                        Some(crate::g2terminal::canvas::TerminalSelection { start: (0, 0), end: (0, 1) });
                });
            })
            .unwrap();
        for shortcut in ["ctrl-shift-c", "cmd-c"] {
            cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("zz".into())));
            visual.update(|window, cx| {
                window.render_frame(cx);
                window.press(shortcut, cx);
            });
            assert_eq!(
                cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text())),
                Some("ab".into()),
                "{shortcut} copies selection"
            );
        }
    }
    run(cx);
}

use super::*;

#[gpui_kit::test]
fn promote_second_terminal_returns_previous_to_drawer_and_closes_promoted_slot(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let first = open_drawer(handle, cx).expect("drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("terminal-drawer-new", cx);
        });
        cx.run_until_parked();
        let second =
            handle.read_with(cx, |this, _| this.terminal.tabs.get(1).expect("second").clone()).unwrap();
        let second_key = second.read_with(cx, |v, _| v.key);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-promote", second_key), cx);
        });
        cx.run_until_parked();
        let promoted = handle.read_with(cx, |this, _| this.terminal.promoted.clone()).unwrap();
        assert_eq!(promoted, Some(second.clone()));
        let first_key = first.read_with(cx, |v, _| v.key);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-drawer-tab", 0usize), cx);
            window.render_frame(cx);
            window.click(("terminal-promote", first_key), cx);
        });
        cx.run_until_parked();
        let promoted = handle.read_with(cx, |this, _| this.terminal.promoted.clone()).unwrap();
        assert_eq!(promoted, Some(first));
        assert_eq!(second.read_with(cx, |v, _| v.location), TerminalLocation::Drawer);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-close", first_key), cx);
        });
        cx.run_until_parked();
        assert!(handle.read_with(cx, |this, _| this.terminal.promoted.is_none()).unwrap());
        assert_eq!(fixture.close_calls.lock().expect("closes").len(), 1);
    }
    run(cx);
}

#[gpui_kit::test]
fn empty_workspace_renders_promoted_terminal_and_restores_welcome(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        handle
            .update(cx, |this, _window, _cx| {
                this.tabs.clear();
                this.tab_order.clear();
                this.active = 0;
            })
            .unwrap();
        let view = open_drawer(handle, cx).expect("drawer view");
        let key = view.read_with(cx, |v, _| v.key);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-promote", key), cx);
        });
        cx.run_until_parked();
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(format!("terminal-view-{key}")).is_some(), "promoted terminal rendered");
            assert!(window.find("workspace-terminal-tab").label() == Some("Terminal"));
        });
        handle
            .update(cx, |this, _window, cx| {
                this.terminal.promoted = None;
                this.terminal.promoted_pane = None;
                this.terminal.tabs.clear();
                this.terminal.open = false;
                cx.notify();
            })
            .unwrap();
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(format!("terminal-view-{key}")).is_none(), "welcome shows no terminal");
        });
    }
    run(cx);
}

#[gpui_kit::test]
fn spawn_completed_while_hidden_does_not_poll_until_reopened(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        handle
            .update(cx, |this, window, cx| {
                this.toggle_terminal_drawer(window, cx);
                this.toggle_terminal_drawer(window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        let view = handle.read_with(cx, |this, _| this.terminal.tabs.first().expect("tab").clone()).unwrap();
        assert!(view.read_with(cx, |v, _| v.id.is_some() && !v.visible), "spawned hidden");
        assert_eq!(fixture.snapshot_calls.load(Ordering::SeqCst), 0, "hidden spawn does not poll");
        handle.update(cx, |this, window, cx| this.toggle_terminal_drawer(window, cx)).unwrap();
        cx.run_until_parked();
        assert!(fixture.snapshot_calls.load(Ordering::SeqCst) >= 1, "reopen polls");
        let first = fixture.snapshot_calls.load(Ordering::SeqCst);
        advance_poll(cx);
        assert!(fixture.snapshot_calls.load(Ordering::SeqCst) > first, "polling continues");
    }
    run(cx);
}

#[gpui_kit::test]
fn snapshot_error_sets_error_and_recovers_on_next_poll(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        *fixture.snapshot_error.lock().expect("error") = Some("snapshot failed".into());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        assert_eq!(view.read_with(cx, |v, _| v.error.clone()), Some("snapshot failed".into()));
        assert!(view.read_with(cx, |v, _| v.snapshot.is_none()));
        *fixture.snapshot_error.lock().expect("error") = None;
        advance_poll(cx);
        assert!(view.read_with(cx, |v, _| v.error.is_none() && v.snapshot.is_some()), "next poll recovers");
    }
    run(cx);
}

#[gpui_kit::test]
fn nu_missing_error_phrases_surface_install_button(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        for phrase in ["run `lapis terminal install-nu`", "nu was not found"] {
            let fixture = Arc::new(TerminalFixture::new());
            *fixture.spawn_error.lock().expect("error") = Some(phrase.into());
            let handle = setup(cx, &fixture);
            let view = open_drawer(handle, cx).expect("drawer view");
            assert!(view.read_with(cx, |v, _| v.needs_nu_install()), "phrase {phrase} surfaces install");
            assert_eq!(
                view.read_with(cx, |v, _| v.install_label()),
                Some("Install Nushell 0.118.0 (MIT)".into())
            );
        }
    }
    run(cx);
}

/// # Panics
#[test]
fn graphic_frame_rejects_zero_dimensions_and_bad_lengths() {
    assert!(crate::g2terminal::graphic_frame(&graphic(1, 1, 3, 2, 24)).is_some());
    assert!(crate::g2terminal::graphic_frame(&graphic(1, 1, 0, 2, 0)).is_none());
    assert!(crate::g2terminal::graphic_frame(&graphic(1, 1, 2, 0, 0)).is_none());
    assert!(crate::g2terminal::graphic_frame(&graphic(1, 1, 3, 2, 12)).is_none());
}

#[gpui_kit::test]
fn closing_nonpromoted_tab_keeps_drawer_open_with_promoted_terminal(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let first = open_drawer(handle, cx).expect("drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("terminal-drawer-new", cx);
        });
        cx.run_until_parked();
        let second =
            handle.read_with(cx, |this, _| this.terminal.tabs.get(1).expect("second").clone()).unwrap();
        let first_key = first.read_with(cx, |v, _| v.key);
        let second_key = second.read_with(cx, |v, _| v.key);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-drawer-tab", 0usize), cx);
        });
        cx.run_until_parked();
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-promote", first_key), cx);
        });
        cx.run_until_parked();
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-close", second_key), cx);
        });
        cx.run_until_parked();
        assert!(handle.read_with(cx, |this, _| this.terminal.open && this.terminal.tabs.is_empty()).unwrap());
    }
    run(cx);
}

#[gpui_kit::test]
fn paint_callbacks_execute_for_canvas_and_rows(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let _view = open_drawer(handle, cx).expect("drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert!(crate::g2terminal::canvas::PAINT_TERMINAL_CALLS.load(Ordering::Relaxed) > 0);
            assert!(crate::g2terminal::canvas::PAINT_GRAPHICS_CALLS.load(Ordering::Relaxed) > 0);
            assert!(crate::g2terminal::canvas::PAINT_BACKGROUND_CALLS.load(Ordering::Relaxed) > 0);
            assert!(crate::g2terminal::canvas::PAINT_ROW_CALLS.load(Ordering::Relaxed) > 0);
        });
    }
    run(cx);
}

#[gpui_kit::test]
fn canvas_paints_text_at_exact_column_offsets(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let mut snapshot = default_snapshot();
        snapshot.cols = 12;
        snapshot.rows = 1;
        snapshot.cursor.visible = false;
        let mut cells = vec![cell("a")];
        cells.extend((0..9).map(|_| cell("")));
        cells.push(cell("│"));
        snapshot.lines = vec![TerminalRow { cells, wrapped: false }];
        fixture.set_snapshot(snapshot);
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        let _ = crate::g2terminal::canvas::take_painted_glyphs();
        visual.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
        visual.update(|window, cx| window.render_frame(cx));
        let painted = crate::g2terminal::canvas::take_painted_glyphs();
        let (origin, geometry) = view.read_with(cx, |v, _| (v.canvas_origin, v.geometry));
        let bar_x = origin.0 + 10.0 * f32::from(geometry.cell_w_px);
        assert!(
            painted.iter().any(|(x, _)| (x - bar_x).abs() < 0.01),
            "box bar at col 10: {painted:?}, expected x {bar_x}"
        );
        assert!(
            painted.iter().any(|(x, _)| (x - origin.0).abs() < 0.01),
            "first glyph at col 0: {painted:?}, origin {origin:?}"
        );
    }
    run(cx);
}

#[gpui_kit::test]
fn default_drawer_and_new_tab_requests_use_herdr_mux(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let _view = open_drawer(handle, cx).expect("drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("terminal-drawer-new", cx);
        });
        cx.run_until_parked();
        let calls = fixture.spawn_calls.lock().expect("spawns");
        assert_eq!(calls.len(), 2);
        assert!(
            calls
                .iter()
                .all(|r| r.preset == TerminalLaunchPreset::DefaultShell && r.mux == TerminalMuxKind::Herdr),
            "default drawer launches Herdr mux"
        );
    }
    run(cx);
}

#[gpui_kit::test]
fn measured_cell_metrics_match_monospace_layout(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let _view = open_drawer(handle, cx).expect("drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, _| {
            let (cell_w, cell_h) = crate::g2terminal::canvas::measure_cell(window);
            assert!(cell_w > 1, "measured width {cell_w}");
            assert!(cell_h > 2, "measured height {cell_h}");
            let run = gpui_kit::TextRun {
                len: 1,
                font: gpui_kit::font(crate::theme::MONO),
                color: gpui_kit::rgb(0).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let layout = window.text_system().layout_line(
                "M",
                px(crate::g2terminal::canvas::TERMINAL_FONT_SIZE),
                std::slice::from_ref(&run),
                None,
            );
            let expected_w = u16::try_from(u32::from(layout.width.ceil().max(px(1.)))).unwrap_or(u16::MAX);
            let height_px = px(f32::from(layout.ascent) + f32::from(layout.descent)).ceil().max(px(1.));
            let expected_h = u16::try_from(u32::from(height_px)).unwrap_or(u16::MAX).saturating_add(2);
            assert_eq!((cell_w, cell_h), (expected_w, expected_h));
        });
    }
    run(cx);
}

#[gpui_kit::test]
fn focus_active_terminal_refocuses_drawer_and_promoted_views(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let key = view.read_with(cx, |v, _| v.key);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.render_frame(cx));
        handle.update(cx, |this, window, cx| this.focus.focus(window, cx)).unwrap();
        handle.update(cx, |this, window, cx| this.focus_active_terminal(window, cx)).unwrap();
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("a", cx);
        });
        cx.run_until_parked();
        assert_eq!(fixture.last_write(), Some(b"a".to_vec()), "drawer view focused");
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-promote", key), cx);
        });
        cx.run_until_parked();
        handle.update(cx, |this, window, cx| this.focus.focus(window, cx)).unwrap();
        handle.update(cx, |this, window, cx| this.focus_active_terminal(window, cx)).unwrap();
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("b", cx);
        });
        cx.run_until_parked();
        assert_eq!(fixture.last_write(), Some(b"b".to_vec()), "promoted view focused");
    }
    run(cx);
}

#[gpui_kit::test]
fn terminal_shortcuts_defer_to_workspace_when_drawer_not_focused(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let _view = open_drawer(handle, cx).expect("drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        handle.update(cx, |this, window, cx| this.focus_active(window, cx)).unwrap();
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("ctrl-w", cx);
        });
        cx.run_until_parked();
        assert_eq!(handle.read_with(cx, |this, _| this.tabs.len()).unwrap(), 0, "workspace closed tab");
    }
    run(cx);
}

#[gpui_kit::test]
fn pane_toolbar_shows_direct_osc_and_nu_install_controls(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let mut snapshot = default_snapshot();
        snapshot.osc7501 = Some(Osc7501State { kind: Osc7501Kind::Working, label: Some("build".into()) });
        fixture.set_snapshot(snapshot);
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let key = view.read_with(cx, |v, _| v.key);
        handle
            .update(cx, |_, _, cx| {
                view.update(cx, |v, cx| {
                    v.request.mux = TerminalMuxKind::None;
                    v.request.preset = TerminalLaunchPreset::Nushell;
                    cx.notify();
                });
            })
            .unwrap();
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-promote", key), cx);
        });
        cx.run_until_parked();
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("terminal-toolbar").is_some());
            assert_eq!(
                window.find(("terminal-osc-status", key)).label(),
                Some("Terminal status: working · build")
            );
            assert_eq!(
                window.find(("terminal-install-nu", key)).label(),
                Some("Install Nushell 0.118.0 (MIT)")
            );
            window.click(("terminal-install-nu", key), cx);
        });
        cx.run_until_parked();
        assert_eq!(fixture.install_calls.load(Ordering::SeqCst), 1, "pane install button requests nu");
    }
    run(cx);
}

#[gpui_kit::test]
fn terminal_global_shortcuts_toggle_drawer_directly(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        handle.update(cx, |_, window, cx| view.update(cx, |v, cx| v.focus_here(window, cx))).unwrap();
        visual.update(|window, cx| window.render_frame(cx));
        let press = |key: &str, modifiers: gpui_kit::Modifiers| gpui_kit::KeyDownEvent {
            keystroke: gpui_kit::Keystroke { key: key.into(), key_char: None, modifiers },
            is_held: false,
            prefer_character_input: false,
        };
        let cmd_j = press("j", gpui_kit::Modifiers { platform: true, ..Default::default() });
        handle.update(cx, |this, window, cx| this.dispatch_key(&cmd_j, window, cx)).unwrap();
        assert!(!handle.read_with(cx, |this, _| this.terminal.open).unwrap(), "cmd-j closes");
        handle.update(cx, |this, window, cx| this.toggle_terminal_drawer(window, cx)).unwrap();
        visual.update(|window, cx| window.render_frame(cx));
        let ctrl_backtick = press("`", gpui_kit::Modifiers { control: true, ..Default::default() });
        handle.update(cx, |this, window, cx| this.dispatch_key(&ctrl_backtick, window, cx)).unwrap();
        assert!(!handle.read_with(cx, |this, _| this.terminal.open).unwrap(), "ctrl-backtick closes");
    }
    run(cx);
}

#[gpui_kit::test]
fn terminal_global_quit_shortcut_keeps_dirty_workspace_open(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        handle.update(cx, |_, window, cx| view.update(cx, |v, cx| v.focus_here(window, cx))).unwrap();
        visual.update(|window, cx| window.render_frame(cx));
        handle
            .update(cx, |this, _, _| {
                if let Some(tab) = this.tabs.first_mut() {
                    tab.saving = true;
                }
            })
            .unwrap();
        let cmd_q = gpui_kit::KeyDownEvent {
            keystroke: gpui_kit::Keystroke {
                key: "q".into(),
                key_char: None,
                modifiers: gpui_kit::Modifiers { platform: true, ..Default::default() },
            },
            is_held: false,
            prefer_character_input: false,
        };
        handle.update(cx, |this, window, cx| this.dispatch_key(&cmd_q, window, cx)).unwrap();
        assert!(handle.read_with(cx, |this, _| this.status.contains("Unsaved changes retained")).unwrap());
    }
    run(cx);
}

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

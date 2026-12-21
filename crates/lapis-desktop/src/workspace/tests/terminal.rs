//! Headless GPUI terminal drawer, pane promotion, palette and lazy Nu tests.
mod fixture;
mod guards;
mod input;
mod terminal_more;
mod terminal_palette;
use super::*;
use crate::g2terminal::drawer::{
    DRAWER_DEFAULT_HEIGHT, DRAWER_MIN_HEIGHT, MOVE_TO_DRAWER_LABEL, NEW_TERMINAL_LABEL, PROMOTE_LABEL,
    max_height,
};
use crate::g2terminal::{
    InstallState, TerminalLocation, TerminalView, engine_label, mux_label, next_engine, osc_pill,
    preset_label,
};
use crate::services::{
    Osc7501Kind, Osc7501State, TerminalCell, TerminalCellLayout, TerminalColor, TerminalCursor,
    TerminalCursorShape, TerminalDecor, TerminalEngineKind, TerminalFont, TerminalGraphic,
    TerminalGraphicLayer, TerminalId, TerminalLaunchPreset, TerminalModes, TerminalMuxKind, TerminalRow,
    TerminalSnapshot,
};
use fixture::*;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    ClipboardItem, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollWheelEvent,
    TestAppContext, VisualTestContext, WindowHandle, point, px,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

#[gpui_kit::test]
fn drawer_toggles_with_cmd_j_and_ctrl_backtick_and_polls_only_while_visible(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("cmd-j", cx);
        });
        cx.run_until_parked();
        let (open, tabs) =
            handle.read_with(cx, |this, _| (this.terminal.open, this.terminal.tabs.len())).unwrap();
        assert!(open && tabs == 1, "cmd-j opens one drawer tab");
        let view = handle.read_with(cx, |this, _| this.terminal.tabs.first().expect("tab").clone()).unwrap();
        let (id, key, visible) = view.read_with(cx, |v, _| (v.id, v.key, v.visible));
        assert_eq!((id, visible), (Some(TerminalId(1)), true));
        assert!(
            view.read_with(cx, |v, _| v.snapshot.is_some())
                && fixture.snapshot_calls.load(Ordering::SeqCst) >= 1
        );
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("terminal-drawer").label(), Some("Terminal drawer"));
            assert!(window.try_find(format!("terminal-view-{key}")).is_some(), "view rendered");
            assert!(window.try_find(("terminal-canvas-host", key)).is_some(), "canvas host rendered");
            window.press("ctrl-`", cx);
        });
        cx.run_until_parked();
        assert!(!handle.read_with(cx, |this, _| this.terminal.open).unwrap(), "ctrl-backtick closes");
        assert!(!view.read_with(cx, |v, _| v.visible), "closed drawer view hidden");
        let polls = fixture.snapshot_calls.load(Ordering::SeqCst);
        advance_poll(cx);
        assert_eq!(fixture.snapshot_calls.load(Ordering::SeqCst), polls, "no polling while closed");
    }
    run(cx);
}

#[gpui_kit::test]
fn drawer_new_tab_and_selected_tab_visibility(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let first = open_drawer(handle, cx).expect("drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("terminal-drawer-new").label(), Some(NEW_TERMINAL_LABEL));
            window.click("terminal-drawer-new", cx);
        });
        cx.run_until_parked();
        let second =
            handle.read_with(cx, |this, _| this.terminal.tabs.get(1).expect("second").clone()).unwrap();
        assert_eq!(fixture.spawn_calls.lock().expect("spawns").len(), 2);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(("terminal-drawer-tab", 1usize)).selected(), Some(true));
            window.click(("terminal-drawer-tab", 0usize), cx);
            window.render_frame(cx);
            assert_eq!(window.find(("terminal-drawer-tab", 0usize)).selected(), Some(true));
        });
        cx.run_until_parked();
        assert_eq!(handle.read_with(cx, |this, _| this.terminal.active).unwrap(), 0);
        assert!(first.read_with(cx, |v, _| v.visible), "selected tab visible");
        assert!(!second.read_with(cx, |v, _| v.visible), "inactive tab hidden");
    }
    run(cx);
}

#[gpui_kit::test]
fn promote_and_move_back_share_entity_and_pty_without_respawn(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let view_key = view.read_with(cx, |v, _| v.key);
        let view_id = view.read_with(cx, |v, _| v.id);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(("terminal-promote", view_key)).label(), Some(PROMOTE_LABEL));
            window.click(("terminal-promote", view_key), cx);
        });
        cx.run_until_parked();
        assert_eq!(
            handle.read_with(cx, |this, _| this.terminal.promoted.clone()).unwrap(),
            Some(view.clone())
        );
        assert!(
            handle.read_with(cx, |this, _| this.terminal.tabs.is_empty() && !this.terminal.open).unwrap()
        );
        assert_eq!(view.read_with(cx, |v, _| (v.id, v.location)), (view_id, TerminalLocation::Pane));
        assert_eq!(fixture.spawn_calls.lock().expect("spawns").len(), 1, "promotion does not respawn");
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.find("workspace-terminal-tab").label() == Some("Terminal"));
            assert!(window.try_find(format!("terminal-view-{view_key}")).is_some(), "promoted pane view");
            assert_eq!(window.find(("terminal-promote", view_key)).label(), Some(MOVE_TO_DRAWER_LABEL));
            window.click(("terminal-promote", view_key), cx);
        });
        cx.run_until_parked();
        assert!(handle.read_with(cx, |this, _| this.terminal.promoted.is_none()).unwrap());
        assert_eq!(view.read_with(cx, |v, _| (v.id, v.location)), (view_id, TerminalLocation::Drawer));
        assert_eq!(fixture.spawn_calls.lock().expect("spawns").len(), 1, "move back does not respawn");
    }
    run(cx);
}

#[gpui_kit::test]
fn drawer_drag_resizes_and_clamps_height(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let _view = open_drawer(handle, cx).expect("drawer view");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.hover("terminal-drawer", cx);
            window.click("terminal-drawer-resize", cx);
        });
        handle
            .update(cx, |this, _window, _cx| {
                assert_eq!(this.terminal.height, DRAWER_DEFAULT_HEIGHT);
                this.drawer_drag_start(100.);
                this.drawer_drag_move(50., 1000.);
                assert_eq!(this.terminal.height, DRAWER_DEFAULT_HEIGHT + 50.);
                this.drawer_drag_move(900., 1000.);
                assert_eq!(this.terminal.height, DRAWER_MIN_HEIGHT);
                this.drawer_drag_move(-900., 1000.);
                assert_eq!(this.terminal.height, max_height(1000.));
                this.drawer_drag_end();
                assert!(this.terminal.drag.is_none());
            })
            .unwrap();
    }
    run(cx);
}

#[gpui_kit::test]
fn drawer_drag_tracks_pointer_across_root_surface(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let _view = open_drawer(handle, cx).expect("drawer view");
        handle.update(cx, |this, _window, _cx| this.drawer_drag_start(500.)).unwrap();
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.render_frame(cx));
        visual.simulate_mouse_move(point(px(100.), px(400.)), None, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        assert_eq!(
            handle.read_with(cx, |this, _| this.terminal.height).unwrap(),
            DRAWER_DEFAULT_HEIGHT + 100.
        );
        visual.simulate_mouse_up(
            point(px(100.), px(400.)),
            MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.run_until_parked();
        assert!(handle.read_with(cx, |this, _| this.terminal.drag.is_none()).unwrap());
    }
    run(cx);
}

#[gpui_kit::test]
fn drawer_maximize_restores_height_and_collapses_duplicate_toolbar(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let key = view.read_with(cx, |v, _| v.key);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        let mut expected_max = 0.;
        visual.update(|window, cx| {
            expected_max = max_height(f32::from(window.viewport_size().height));
            window.render_frame(cx);
            assert!(window.try_find("terminal-toolbar").is_none(), "drawer hides view toolbar");
            assert!(window.try_find(("terminal-engine-pill", key)).is_none());
            window.click("terminal-drawer-maximize", cx);
        });
        cx.run_until_parked();
        let (maximized, height) =
            handle.read_with(cx, |this, _| (this.terminal.maximized, this.terminal.height)).unwrap();
        assert!(maximized);
        assert_eq!(height, expected_max);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("terminal-drawer-maximize").label(), Some("Restore terminal drawer"));
            window.click("terminal-drawer-maximize", cx);
        });
        cx.run_until_parked();
        let (maximized, height) =
            handle.read_with(cx, |this, _| (this.terminal.maximized, this.terminal.height)).unwrap();
        assert!(!maximized);
        assert_eq!(height, DRAWER_DEFAULT_HEIGHT);
    }
    run(cx);
}

#[gpui_kit::test]
fn drawer_empty_body_collapse_and_nav_toggle(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let _view = open_drawer(handle, cx).expect("drawer view");
        handle
            .update(cx, |this, _window, cx| {
                this.terminal.open = true;
                this.terminal.tabs.clear();
                cx.notify();
            })
            .unwrap();
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("terminal-drawer-empty").label(), None);
            window.click("terminal-drawer-collapse", cx);
        });
        cx.run_until_parked();
        assert!(!handle.read_with(cx, |this, _| this.terminal.open).unwrap());
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("toggle-terminal-drawer", cx);
        });
        cx.run_until_parked();
        assert!(handle.read_with(cx, |this, _| this.terminal.open).unwrap(), "nav button reopens");
    }
    run(cx);
}

#[gpui_kit::test]
fn drawer_engine_pill_switches_engine_and_closes_old_session(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let key = view.read_with(cx, |v, _| v.key);
        handle
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.switch_engine(TerminalEngineKind::Auto, window, cx));
            })
            .unwrap();
        assert!(fixture.close_calls.lock().expect("closes").is_empty(), "same engine is a no-op");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("terminal-drawer-engine").label(), Some("Drawer engine: Auto"));
            assert!(window.try_find(("terminal-engine-pill", key)).is_none(), "drawer hides view toolbar");
            window.click("terminal-drawer-engine", cx);
        });
        cx.run_until_parked();
        assert_eq!(
            handle.read_with(cx, |this, _| this.terminal.engine).unwrap(),
            TerminalEngineKind::Ghostty
        );
        assert_eq!(view.read_with(cx, |v, _| v.request.engine), TerminalEngineKind::Ghostty);
        assert_eq!(fixture.close_calls.lock().expect("closes").len(), 1, "engine switch closes session");
    }
    run(cx);
}

#[gpui_kit::test]
fn promoted_toolbar_engine_pill_cycles_and_closes_session(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let key = view.read_with(cx, |v, _| v.key);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("terminal-drawer-engine", cx);
        });
        cx.run_until_parked();
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-promote", key), cx);
        });
        cx.run_until_parked();
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find(("terminal-engine-pill", key)).is_some(),
                "promoted view shows own toolbar"
            );
            assert!(window.try_find("terminal-toolbar").is_some());
            window.click(("terminal-engine-pill", key), cx);
        });
        cx.run_until_parked();
        assert_eq!(view.read_with(cx, |v, _| v.request.engine), TerminalEngineKind::Alacritty);
        assert_eq!(fixture.close_calls.lock().expect("closes").len(), 2, "engine switches close sessions");
    }
    run(cx);
}

#[gpui_kit::test]
fn lazy_nu_install_is_click_only_and_shows_installed_state(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        *fixture.spawn_error.lock().expect("error") =
            Some("nu was not found; install it with `lapis terminal install-nu`".into());
        let handle = setup(cx, &fixture);
        run_command(handle, cx, "terminal:nushell");
        let view = handle.read_with(cx, |this, _| this.terminal.tabs.first().expect("tab").clone()).unwrap();
        let key = view.read_with(cx, |v, _| v.key);
        assert_eq!(fixture.install_calls.load(Ordering::SeqCst), 0, "zero silent downloads");
        assert!(view.read_with(cx, |v, _| v.error.is_some()), "missing nu error shown");
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find(("terminal-install-nu", key)).label(),
                Some("Install Nushell 0.118.0 (MIT)")
            );
            window.click(("terminal-install-nu", key), cx);
        });
        handle
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.install_nu(window, cx));
            })
            .unwrap();
        assert!(matches!(view.read_with(cx, |v, _| v.install.clone()), InstallState::Installing));
        *fixture.spawn_error.lock().expect("error") = None;
        cx.run_until_parked();
        assert_eq!(fixture.install_calls.load(Ordering::SeqCst), 1, "one explicit install");
        assert!(view.read_with(cx, |v, _| v.error.is_none() && v.id.is_some()), "respawn after install");
        assert!(!view.read_with(cx, |v, _| v.needs_nu_install()), "installed nu satisfies preset");
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(("terminal-install-nu", key)).label(), Some("Installed Nushell 0.118.0"));
            window.click(("terminal-install-nu", key), cx);
        });
        cx.run_until_parked();
        assert_eq!(fixture.install_calls.load(Ordering::SeqCst), 1, "installed button is inert");
    }
    run(cx);
}

#[gpui_kit::test]
fn lazy_nu_install_failure_and_palette_retry(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        fixture.install_error.store(true, Ordering::SeqCst);
        let handle = setup(cx, &fixture);
        assert!(run_command(handle, cx, "terminal:nushell"));
        let view = handle.read_with(cx, |this, _| this.terminal.tabs.first().expect("tab").clone()).unwrap();
        handle
            .update(cx, |_, window, cx| {
                view.update(cx, |v, cx| v.install_nu(window, cx));
            })
            .unwrap();
        assert_eq!(view.read_with(cx, |v, _| v.install_label()), Some("Installing Nushell 0.118.0…".into()));
        assert!(view.read_with(cx, |v, _| v.needs_nu_install()), "nushell preset offers install");
        cx.run_until_parked();
        assert_eq!(fixture.install_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            view.read_with(cx, |v, _| v.install_label()),
            Some("Install failed: fixture install failed".into())
        );
        assert!(run_command(handle, cx, "terminal:install-nu"), "palette install retries");
        assert_eq!(fixture.install_calls.load(Ordering::SeqCst), 2);
    }
    run(cx);
}

#[gpui_kit::test]
fn install_palette_action_without_view_spawns_nushell_then_installs(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        assert!(run_command(handle, cx, "terminal:install-nu"));
        assert_eq!(fixture.install_calls.load(Ordering::SeqCst), 1);
        let calls = fixture.spawn_calls.lock().expect("spawns");
        assert_eq!(calls.last().map(|r| r.preset), Some(TerminalLaunchPreset::Nushell));
        assert_eq!(handle.read_with(cx, |this, _| this.terminal.tabs.len()).unwrap(), 1);
    }
    run(cx);
}

#[gpui_kit::test]
fn spawn_failure_shows_actionable_error_card_and_retry_recovers(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        *fixture.spawn_error.lock().expect("error") =
            Some("KittyBrowser (`kb`) was not found in PATH".into());
        let handle = setup(cx, &fixture);
        run_command(handle, cx, "terminal:kittybrowser");
        let view = handle.read_with(cx, |this, _| this.terminal.tabs.first().expect("tab").clone()).unwrap();
        let key = view.read_with(cx, |v, _| v.key);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.find(("terminal-error-card", key)).label().is_some_and(|l| l.contains("kb")));
            assert!(window.try_find(("terminal-starting", key)).is_some(), "starting placeholder shown");
            window.click(("terminal-retry", key), cx);
        });
        cx.run_until_parked();
        *fixture.spawn_error.lock().expect("error") = None;
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-retry", key), cx);
        });
        cx.run_until_parked();
        assert!(view.read_with(cx, |v, _| v.error.is_none() && v.id.is_some()), "retry recovers");
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("terminal-error-card", key)).is_none(), "error card clears");
        });
    }
    run(cx);
}

/// # Panics
#[test]
fn labels_and_osc_pill_cover_all_variants() {
    assert_eq!(engine_label(TerminalEngineKind::Auto), "Auto");
    assert_eq!(engine_label(TerminalEngineKind::Ghostty), "Ghostty");
    assert_eq!(engine_label(TerminalEngineKind::Alacritty), "Alacritty");
    assert_eq!(next_engine(TerminalEngineKind::Auto), TerminalEngineKind::Ghostty);
    assert_eq!(next_engine(TerminalEngineKind::Ghostty), TerminalEngineKind::Alacritty);
    assert_eq!(next_engine(TerminalEngineKind::Alacritty), TerminalEngineKind::Auto);
    assert_eq!(mux_label(TerminalMuxKind::Herdr), "Herdr");
    assert_eq!(mux_label(TerminalMuxKind::None), "Direct");
    assert_eq!(mux_label(TerminalMuxKind::Zellij), "Zellij");
    assert_eq!(mux_label(TerminalMuxKind::Rex), "Rex");
    for (preset, label) in [
        (TerminalLaunchPreset::DefaultShell, "Shell"),
        (TerminalLaunchPreset::Fish, "Fish"),
        (TerminalLaunchPreset::Nushell, "Nushell"),
        (TerminalLaunchPreset::Herdr, "Herdr"),
        (TerminalLaunchPreset::Zellij, "Zellij"),
        (TerminalLaunchPreset::Rex, "Rex"),
        (TerminalLaunchPreset::KittyBrowser, "KittyBrowser"),
    ] {
        assert_eq!(preset_label(preset), label);
    }
    let snapshot = default_snapshot();
    for (kind, expected) in [
        (Osc7501Kind::Idle, "idle"),
        (Osc7501Kind::Working, "working"),
        (Osc7501Kind::Blocked, "blocked"),
        (Osc7501Kind::Done, "done"),
        (Osc7501Kind::Failed, "failed"),
    ] {
        let mut snap = snapshot.clone();
        snap.osc7501 = Some(Osc7501State { kind, label: None });
        assert_eq!(osc_pill(Some(&snap), false), Some(expected.into()));
        snap.osc7501 = Some(Osc7501State { kind, label: Some(String::new()) });
        assert_eq!(osc_pill(Some(&snap), false), Some(expected.into()));
        assert_eq!(osc_pill(Some(&snap), true), None);
    }
    assert_eq!(osc_pill(None, false), None);
    let mut none = snapshot;
    none.osc7501 = None;
    assert_eq!(osc_pill(Some(&none), false), None);
}

#[gpui_kit::test]
fn osc_status_pill_shows_for_direct_pane_and_is_suppressed_for_herdr(cx: &mut TestAppContext) {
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
                    cx.notify();
                });
            })
            .unwrap();
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find(("terminal-osc-status", key)).label(),
                Some("Terminal status: working · build")
            );
        });
        handle
            .update(cx, |_, _, cx| {
                view.update(cx, |v, cx| {
                    v.request.mux = TerminalMuxKind::Herdr;
                    cx.notify();
                });
            })
            .unwrap();
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("terminal-osc-status", key)).is_none(), "Herdr suppresses OSC");
        });
    }
    run(cx);
}

#[gpui_kit::test]
fn kitty_graphics_cache_tracks_generations_and_drops_on_replace_and_remove(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let mut snapshot = default_snapshot();
        snapshot.graphics = vec![graphic(7, 1, 2, 2, 16), graphic(8, 1, 0, 2, 0), graphic(9, 1, 2, 2, 3)];
        fixture.set_snapshot(snapshot.clone());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        assert_eq!(view.read_with(cx, |v, _| v.images.len()), 1, "only valid graphic cached");
        assert!(view.read_with(cx, |v, _| v.images.contains_key(&(7, 1))));
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.render_frame(cx));
        snapshot.graphics = vec![graphic(7, 2, 2, 2, 16)];
        fixture.set_snapshot(snapshot);
        advance_poll(cx);
        assert!(view.read_with(cx, |v, _| v.images.contains_key(&(7, 2)) && !v.images.contains_key(&(7, 1))));
        visual.update(|window, cx| window.render_frame(cx));
        fixture.set_snapshot(default_snapshot());
        advance_poll(cx);
        assert!(view.read_with(cx, |v, _| v.images.is_empty()), "removed graphics dropped");
    }
    run(cx);
}

#[gpui_kit::test]
fn kitty_graphics_drop_textures_on_close_and_hide(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let mut snapshot = default_snapshot();
        snapshot.graphics = vec![graphic(11, 1, 2, 2, 16)];
        fixture.set_snapshot(snapshot);
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let key = view.read_with(cx, |v, _| v.key);
        assert_eq!(view.read_with(cx, |v, _| v.images.len()), 1);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click(("terminal-close", key), cx);
        });
        cx.run_until_parked();
        assert!(view.read_with(cx, |v, _| v.images.is_empty() && !v.visible), "close drops textures");
        let fixture2 = Arc::new(TerminalFixture::new());
        let mut snap2 = default_snapshot();
        snap2.graphics = vec![graphic(12, 1, 2, 2, 16)];
        fixture2.set_snapshot(snap2);
        let handle2 = setup(cx, &fixture2);
        let view2 = open_drawer(handle2, cx).expect("drawer view");
        handle2.update(cx, |this, window, cx| this.toggle_terminal_drawer(window, cx)).unwrap();
        cx.run_until_parked();
        assert!(view2.read_with(cx, |v, _| v.images.is_empty()), "hide drops textures");
    }
    run(cx);
}

#[gpui_kit::test]
fn live_gate_and_nu_install_label_states(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let (id, epoch) = view.read_with(cx, |v, _| (v.id.expect("session id"), v.poll_epoch));
        assert!(view.read_with(cx, |v, _| v.is_live(id, epoch)), "live while visible");
        assert!(!view.read_with(cx, |v, _| v.is_live(TerminalId(999), epoch)), "wrong id stops");
        assert!(!view.read_with(cx, |v, _| v.is_live(id, epoch + 1)), "wrong epoch stops");
        assert!(!view.read_with(cx, |v, _| v.needs_nu_install()), "shell needs no nu");
        assert_eq!(view.read_with(cx, |v, _| v.install_label()), None);
        handle
            .update(cx, |this, window, cx| {
                this.toggle_terminal_drawer(window, cx);
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
        assert!(!view.read_with(cx, |v, _| v.is_live(id, epoch)), "hidden stops polling");
        view.update(cx, |v, _| {
            v.install = InstallState::Installing;
            v.request.preset = TerminalLaunchPreset::Nushell;
        });
        assert_eq!(view.read_with(cx, |v, _| v.install_label()), Some("Installing Nushell 0.118.0…".into()));
        assert!(view.read_with(cx, |v, _| v.needs_nu_install()), "idle install still needed");
    }
    run(cx);
}

#[gpui_kit::test]
fn canvas_prepaint_updates_geometry_and_resizes_pty_only_on_change(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let view = open_drawer(handle, cx).expect("drawer view");
        let id = view.read_with(cx, |v, _| v.id.expect("session id"));
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
        let geometry = view.read_with(cx, |v, _| v.geometry);
        assert!(
            geometry.cols >= 1 && geometry.rows >= 1 && geometry.cell_w_px >= 1 && geometry.cell_h_px >= 1
        );
        assert_eq!(
            view.read_with(cx, |v, _| (v.request.cols, v.request.rows)),
            (geometry.cols, geometry.rows)
        );
        let calls = fixture.resize_calls.lock().expect("resizes").clone();
        assert_eq!(calls.len(), 1, "geometry change resizes once");
        assert_eq!(calls.first().map(|c| (c.0, c.1, c.2)), Some((id, geometry.cols, geometry.rows)));
        visual.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
        assert_eq!(fixture.resize_calls.lock().expect("resizes").len(), 1, "unchanged geometry skips resize");
    }
    run(cx);
}

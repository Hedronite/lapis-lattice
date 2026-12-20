use super::*;

#[gpui_kit::test]
fn palette_lists_terminal_actions_and_engine_command(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let entries = menu::command_entries();
        for expected in [
            "Terminal: Toggle Drawer",
            "Terminal: New Terminal",
            "Terminal: New Fish",
            "Terminal: New Nushell",
            "Terminal: Install Nushell 0.118.0 (MIT)",
            "Terminal: Attach Herdr",
            "Terminal: Attach Zellij",
            "Terminal: Attach Rex",
            "Terminal: Open KittyBrowser (kb)",
            "Terminal: Engine -> Auto",
            "Terminal: Engine -> Ghostty",
            "Terminal: Engine -> Alacritty",
        ] {
            assert!(entries.iter().any(|entry| entry.label == expected), "missing {expected}");
        }
        assert!(run_command(handle, cx, "terminal:engine-ghostty"), "engine command");
        assert_eq!(
            handle.read_with(cx, |this, _| this.terminal.engine).unwrap(),
            TerminalEngineKind::Ghostty
        );
    }
    run(cx);
}

#[gpui_kit::test]
fn palette_launches_presets_muxes_and_kittybrowser(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        run_command(handle, cx, "terminal:engine-ghostty");
        for id in [
            "terminal:new",
            "terminal:fish",
            "terminal:nushell",
            "terminal:herdr",
            "terminal:zellij",
            "terminal:rex",
            "terminal:kittybrowser",
        ] {
            assert!(run_command(handle, cx, id), "command {id}");
        }
        let calls = fixture.spawn_calls.lock().expect("spawns");
        let got: Vec<(TerminalLaunchPreset, TerminalMuxKind)> =
            calls.iter().map(|r| (r.preset, r.mux)).collect();
        assert_eq!(
            got,
            [
                (TerminalLaunchPreset::DefaultShell, TerminalMuxKind::None),
                (TerminalLaunchPreset::Fish, TerminalMuxKind::None),
                (TerminalLaunchPreset::Nushell, TerminalMuxKind::None),
                (TerminalLaunchPreset::DefaultShell, TerminalMuxKind::Herdr),
                (TerminalLaunchPreset::DefaultShell, TerminalMuxKind::Zellij),
                (TerminalLaunchPreset::DefaultShell, TerminalMuxKind::Rex),
                (TerminalLaunchPreset::KittyBrowser, TerminalMuxKind::None),
            ]
        );
        assert!(calls.iter().all(|r| r.vault_root == "/vault" && r.engine == TerminalEngineKind::Ghostty));
    }
    run(cx);
}

#[gpui_kit::test]
fn palette_engine_retargets_active_view_and_toggle_closes_and_opens(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        run_command(handle, cx, "terminal:new");
        assert_eq!(fixture.spawn_calls.lock().expect("spawns").len(), 1);
        run_command(handle, cx, "terminal:engine-alacritty");
        assert_eq!(
            fixture.spawn_calls.lock().expect("spawns").last().map(|r| r.engine),
            Some(TerminalEngineKind::Alacritty)
        );
        run_command(handle, cx, "terminal:toggle");
        assert!(!handle.read_with(cx, |this, _| this.terminal.open).unwrap(), "toggle closes");
        run_command(handle, cx, "terminal:toggle");
        assert!(handle.read_with(cx, |this, _| this.terminal.open).unwrap(), "toggle opens");
        assert_eq!(handle.read_with(cx, |this, _| this.terminal.tabs.len()).unwrap(), 1);
    }
    run(cx);
}

#[gpui_kit::test]
fn menu_enter_runs_terminal_command_and_regular_action(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        handle
            .update(cx, |this, window, cx| {
                this.open_menu(menu::Kind::Commands, window, cx);
                let index = this
                    .menu
                    .as_ref()
                    .and_then(|m| m.entries.iter().position(|entry| entry.id == "terminal:new"))
                    .expect("terminal entry");
                this.menu.as_mut().expect("menu").selected = index;
                assert!(this.menu_key("enter", window, cx), "enter consumed");
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(handle.read_with(cx, |this, _| this.terminal.tabs.len()).unwrap(), 1);
        handle
            .update(cx, |this, window, cx| {
                this.open_menu(menu::Kind::Commands, window, cx);
                let index = this
                    .menu
                    .as_ref()
                    .and_then(|m| m.entries.iter().position(|entry| entry.id == "newnote"))
                    .expect("note entry");
                this.menu.as_mut().expect("menu").selected = index;
                assert!(this.menu_key("enter", window, cx), "enter consumed");
            })
            .unwrap();
        assert!(handle.read_with(cx, |this, _| this.menu.is_some()).unwrap(), "note title prompt opens");
    }
    run(cx);
}

fn open_menu_kind(handle: WindowHandle<Workspace>, cx: &mut TestAppContext, kind: menu::Kind) -> bool {
    handle.update(cx, |this, window, cx| this.open_menu(kind, window, cx)).is_ok()
}

#[gpui_kit::test]
fn menu_enter_covers_empty_title_capture_and_loading_guard(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        let title = menu::Kind::NewNoteTitle { template: None };
        let result = handle.update(cx, |this, window, cx| {
            this.open_menu(title, window, cx);
            let title_enter = this.menu_key("enter", window, cx);
            this.open_menu(menu::Kind::CaptureText, window, cx);
            let capture_enter = this.menu_key("enter", window, cx);
            this.menu.as_mut().expect("menu").loading = true;
            let loading_enter = this.menu_key("enter", window, cx);
            (title_enter, capture_enter, loading_enter)
        });
        assert!(result.is_ok(), "menu keys handled");
        assert!(open_menu_kind(handle, cx, menu::Kind::Properties), "properties menu opens");
    }
    run(cx);
}

#[gpui_kit::test]
fn menu_open_covers_service_backed_kinds(cx: &mut TestAppContext) {
    /// # Panics
    fn run(cx: &mut TestAppContext) {
        let fixture = Arc::new(TerminalFixture::new());
        let handle = setup(cx, &fixture);
        for kind in [
            menu::Kind::Tags,
            menu::Kind::Templates,
            menu::Kind::Trash,
            menu::Kind::Tasks,
            menu::Kind::TagNotes("tag".into()),
        ] {
            assert!(open_menu_kind(handle, cx, kind), "service menu opens");
            cx.run_until_parked();
        }
        assert!(handle.read_with(cx, |this, _| this.menu.is_some()).unwrap());
    }
    run(cx);
}

/// # Panics
#[test]
fn menu_action_lookup_matches_builtin_ids() {
    assert_eq!(menu::action_by_id("newnote"), Some(menu::Action::NewNote));
    assert_eq!(menu::action_by_id("missing"), None);
}

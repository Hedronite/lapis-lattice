use super::*;

/// # Panics
///
/// Panics when reload_code mishandles unloaded, loaded, or empty registries.
#[gpui_kit::test]
fn code_reload_covers_unloaded_empty_and_loaded_repos(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        handle
            .update(cx, |root, window, cx| {
                root.switch_source(GraphSource::Code, window, cx);
                root.reload_code_for_test(window, cx);
            })
            .unwrap();
        park(cx);
        let before = services.graph_request_count();
        handle.update(cx, |root, window, cx| root.reload_code_for_test(window, cx)).unwrap();
        park(cx);
        assert_eq!(services.graph_request_count(), before + 1);
        let empty = scenario_services();
        empty.set_repos(Ok(vec![]));
        let empty_handle = setup_root(cx, Arc::clone(&empty), None);
        switch(empty_handle, cx, GraphSource::Code);
        empty_handle.update(cx, |root, window, cx| root.reload_code_for_test(window, cx)).unwrap();
        park(cx);
        assert_eq!(empty.graph_request_count(), 0);
    }
    run(cx);
}

/// # Panics
///
/// Panics when Notes open_note paths start calling code previews.
#[gpui_kit::test]
fn notes_open_note_paths_still_preview_and_never_call_code_services(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        handle
            .update(cx, |root, window, cx| {
                root.set_loading_for_test(true);
                root.open_note("fixture.md", window, cx);
            })
            .unwrap();
        park(cx);
        assert_eq!(services.notes_preview_calls.load(Ordering::SeqCst), 0);
        handle
            .update(cx, |root, window, cx| {
                root.set_loading_for_test(false);
                root.set_error_for_test(Some("hook failed".into()));
                root.open_note("fixture.md", window, cx);
            })
            .unwrap();
        park(cx);
        assert_eq!(services.notes_preview_calls.load(Ordering::SeqCst), 0);
        handle
            .update(cx, |root, window, cx| {
                root.set_error_for_test(None);
                root.open_note("fixture.md", window, cx);
            })
            .unwrap();
        park(cx);
        assert_eq!(services.notes_preview_calls.load(Ordering::SeqCst), 1);
        assert_eq!(services.repos_calls.load(Ordering::SeqCst), 0);
    }
    run(cx);
}

/// # Panics
///
/// Panics when an offline local Notes open fails to seed or reload.
#[gpui_kit::test]
fn notes_open_note_without_services_sets_seed_and_reloads_local(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        init_gpui(cx);
        let vault = std::env::temp_dir().join("lapis-code-graph-test-vault-none");
        std::fs::create_dir_all(&vault).unwrap();
        let root_vault = vault;
        let handle =
            cx.add_window(move |_window, cx| crate::window::Root::new(root_vault, None, None, None, cx));
        handle
            .update(cx, |root, window, cx| {
                root.set_local_layout_for_test();
                root.open_note("seed.md", window, cx);
            })
            .unwrap();
        park(cx);
        handle
            .read_with(cx, |root, _| {
                assert!(root.graph_peek().is_none(), "local reload clears the transient preview");
                assert_eq!(root.seed_for_test(), Some("seed.md"));
            })
            .unwrap();
    }
    run(cx);
}

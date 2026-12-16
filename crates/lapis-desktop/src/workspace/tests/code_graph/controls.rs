use super::*;

#[gpui_kit::test]
fn code_toolbar_query_typing_source_selection_and_reset(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services, None);
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.click("f-source-code", cx));
    park(cx);
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("f-source-code").label(), Some("Code"));
        assert_eq!(window.find("f-source-code").selected(), Some(true));
        assert_eq!(window.find("f-source-notes").selected(), Some(false));
        assert_eq!(window.find("f-query").label(), Some("Filter code  /"));
        assert_eq!(window.find("f-query").selected(), Some(false));
        assert!(window.try_find("code-hud").is_none(), "fresh replies omit the HUD");
        assert!(window.try_find("f-inspect-symbols").is_none());
        assert!(window.try_find("f-code-depth").is_none());
        let hint = window.find("code-preview-hint").label().unwrap_or_default().to_owned();
        assert!(hint.contains("Click a file to focus"), "{hint}");
        window.click("f-query", cx);
    });
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("f-query").label(), Some("▏"));
        assert_eq!(window.find("f-query").selected(), Some(true));
        window.press("a", cx);
    });
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("f-query").label(), Some("a▏"));
        window.click("f-query", cx);
    });
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("f-query").label(), Some("a"));
        assert_eq!(window.find("f-query").selected(), Some(false));
        window.click("graph-reset", cx);
    });
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("f-query").label(), Some("Filter code  /"));
        window.click("f-source-notes", cx);
    });
    park(cx);
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("f-source-notes").selected(), Some(true));
        assert_eq!(window.find("f-source-code").selected(), Some(false));
    });
}

#[gpui_kit::test]
fn quiet_status_legend_hides_language_and_dashed_keys(cx: &mut TestAppContext) {
    let services = scenario_services();
    services.set_graph_error(Some("socket unavailable"));
    let handle = setup_root(cx, services, None);
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.click("f-source-code", cx));
    park(cx);
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("graph-status-title").label(), Some("Code graph unavailable"));
        assert!(window.try_find("code-legend-dashed").is_none());
        assert!(window.try_find("code-legend-lang-0").is_none());
    });
}

#[gpui_kit::test]
fn stale_symbol_preview_is_dropped_when_a_newer_epoch_starts(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services, None);
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.click("f-source-code", cx));
    park(cx);
    visual.update(|window, cx| {
        window.render_frame(cx);
        window.click("f-granularity", cx);
    });
    park(cx);
    handle
        .update(cx, |root, window, cx| {
            root.preview_for_test(Some("src/a.rs::A".into()), window, cx);
            root.preview_for_test(None, window, cx);
        })
        .unwrap();
    park(cx);
    handle
        .read_with(cx, |root, _| {
            assert!(root.graph_peek().is_none(), "the stale symbol reply was dropped");
        })
        .unwrap();
}

#[gpui_kit::test]
fn granularity_on_a_focused_file_enters_the_b2_drilldown(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services.clone(), None);
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.click("f-source-code", cx));
    park(cx);
    handle.update(cx, |root, window, cx| root.open_note("src/a.rs", window, cx)).unwrap();
    park(cx);
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("f-inspect-symbols").label(), Some("Inspect symbols"));
        window.click("f-granularity", cx);
    });
    park(cx);
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.code_state().granularity, CodeGranularity::Symbols);
            assert_eq!(root.code_state().focus, None);
            assert_eq!(root.code_state().drilldown_file.as_deref(), Some("src/a.rs"));
        })
        .unwrap();
    let request = services.last_graph_request().unwrap();
    assert_eq!(request.granularity, CodeGranularity::Symbols);
    assert_eq!(request.focus, None);
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("f-inspect-symbols").is_none());
        assert!(window.find("f-code-depth").label().is_some());
    });
}

#[gpui_kit::test]
fn empty_registry_toolbar_names_no_repository(cx: &mut TestAppContext) {
    let services = scenario_services();
    services.set_repos(Ok(vec![]));
    let handle = setup_root(cx, services, None);
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.click("f-source-code", cx));
    park(cx);
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("f-repo").label(), Some("No repository"));
        assert_eq!(window.find("f-granularity").label(), Some("Files"));
    });
}

#[gpui_kit::test]
fn notes_summaries_cover_loading_error_empty_filtered_and_partial(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services, None);
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.summary_line_for_test(), "2 of 2 notes · 1 links");
        })
        .unwrap();
    handle
        .update(cx, |root, _, _| {
            root.set_unfolded_for_test(true);
            root.set_loading_for_test(true);
        })
        .unwrap();
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.summary_line_for_test(), "Laying out 2 notes · 1 links…");
        })
        .unwrap();
    handle
        .update(cx, |root, _, _| {
            root.set_unfolded_for_test(false);
            root.set_loading_for_test(true);
        })
        .unwrap();
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.summary_line_for_test(), "Loading graph… Notes remain available.");
        })
        .unwrap();
    handle
        .update(cx, |root, _, _| {
            root.set_loading_for_test(false);
            root.set_error_for_test(Some("boom".into()));
        })
        .unwrap();
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.summary_line_for_test(), "Graph unavailable: boom");
        })
        .unwrap();
    handle
        .update(cx, |root, _, _| {
            root.set_error_for_test(None);
            root.set_query_for_test("zzz");
        })
        .unwrap();
    handle
        .read_with(cx, |root, _| {
            assert_eq!(
                root.summary_line_for_test(),
                "No nodes match these filters. Reset filters to show the graph."
            );
        })
        .unwrap();

    let empty = scenario_services();
    {
        let mut snapshot = empty.notes_snapshot.lock().unwrap();
        snapshot.nodes.clear();
        snapshot.edges.clear();
    }
    let empty_handle = setup_root(cx, empty, None);
    empty_handle
        .read_with(cx, |root, _| {
            assert_eq!(
                root.summary_line_for_test(),
                "No indexed notes. Build the index from Find, then Refresh graph."
            );
        })
        .unwrap();

    let partial = scenario_services();
    partial.notes_snapshot.lock().unwrap().truncated = true;
    let partial_handle = setup_root(cx, partial, None);
    partial_handle
        .read_with(cx, |root, _| {
            assert!(root.summary_line_for_test().contains("partial snapshot"));
        })
        .unwrap();
}

#[gpui_kit::test]
fn layout_key_on_code_reloads_code_without_calling_notes(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services.clone(), None);
    switch(handle, cx, GraphSource::Code);
    let notes_before = services.notes_calls.load(Ordering::SeqCst);
    let graph_before = services.graph_request_count();
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.press("l", cx));
    park(cx);
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.graph_source(), GraphSource::Code);
        })
        .unwrap();
    assert_eq!(services.notes_calls.load(Ordering::SeqCst), notes_before);
    assert!(services.graph_request_count() > graph_before);
}

#[gpui_kit::test]
fn remember_on_code_clears_layout_dirty_without_saving_vault_memory(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services, None);
    switch(handle, cx, GraphSource::Code);
    let memory_before = handle.read_with(cx, |root, _| root.memory_present_for_test()).unwrap();
    handle.update(cx, |root, _, _| root.mark_layout_dirty_for_test()).unwrap();
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.render_frame(cx));
    handle
        .read_with(cx, |root, _| {
            assert!(!root.layout_dirty_for_test(), "code frames clear the dirty bit");
            assert_eq!(root.memory_present_for_test(), memory_before);
        })
        .unwrap();
}

#[gpui_kit::test]
fn source_switch_epochs_bump_even_when_code_registry_is_empty(cx: &mut TestAppContext) {
    let services = scenario_services();
    services.set_repos(Ok(vec![]));
    let handle = setup_root(cx, services, None);
    switch(handle, cx, GraphSource::Code);
    switch(handle, cx, GraphSource::Notes);
    let (load_before, preview_before) =
        handle.read_with(cx, |root, _| (root.graph_load_epoch(), root.graph_preview_epoch())).unwrap();
    let (load_after, preview_after) = handle
        .update(cx, |root, window, cx| {
            root.switch_source(GraphSource::Code, window, cx);
            (root.graph_load_epoch(), root.graph_preview_epoch())
        })
        .unwrap();
    assert!(load_after > load_before, "load epoch advances on switch");
    assert!(preview_after > preview_before, "preview epoch advances on switch");
}

#[gpui_kit::test]
fn refresh_code_bumps_both_epochs_for_repos_and_graph(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services.clone(), None);
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.click("f-source-code", cx));
    park(cx);
    let (load_before, preview_before) =
        handle.read_with(cx, |root, _| (root.graph_load_epoch(), root.graph_preview_epoch())).unwrap();
    let repos_before = services.repos_calls.load(Ordering::SeqCst);
    let graph_before = services.graph_request_count();
    visual.update(|window, cx| {
        window.render_frame(cx);
        window.click("graph-refresh", cx);
    });
    park(cx);
    let (load_after, preview_after) =
        handle.read_with(cx, |root, _| (root.graph_load_epoch(), root.graph_preview_epoch())).unwrap();
    assert!(load_after >= load_before + 2, "repos and graph loads each advance load_epoch");
    assert!(preview_after >= preview_before + 2, "repos and graph loads each advance preview_epoch");
    assert_eq!(services.repos_calls.load(Ordering::SeqCst), repos_before + 1);
    assert_eq!(services.graph_request_count(), graph_before + 1);
}

#[gpui_kit::test]
fn refresh_preserves_the_active_repo_and_an_empty_registry_clears_it(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services.clone(), None);
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.click("f-source-code", cx));
    park(cx);
    visual.update(|window, cx| {
        window.render_frame(cx);
        window.click("f-repo", cx);
    });
    park(cx);
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.code_state().active_repo().unwrap().key, "demo-ts-89abcdef");
        })
        .unwrap();
    visual.update(|window, cx| {
        window.render_frame(cx);
        window.click("graph-refresh", cx);
    });
    park(cx);
    handle
        .read_with(cx, |root, _| {
            assert_eq!(
                root.code_state().active_repo().unwrap().key,
                "demo-ts-89abcdef",
                "refresh keeps the selected repository"
            );
            assert_eq!(services.last_graph_request().unwrap().repo, "demo-ts-89abcdef");
        })
        .unwrap();
    services.set_repos(Ok(vec![]));
    visual.update(|window, cx| {
        window.render_frame(cx);
        window.click("graph-refresh", cx);
    });
    park(cx);
    handle
        .read_with(cx, |root, _| {
            assert!(root.code_state().loaded);
            assert!(root.code_state().repos.is_empty());
            assert_eq!(root.code_state().active, None, "empty refresh clears the active repo");
        })
        .unwrap();
}

#[gpui_kit::test]
fn reload_code_on_a_loaded_registry_reloads_the_graph_only(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services.clone(), None);
    switch(handle, cx, GraphSource::Code);
    let repos_before = services.repos_calls.load(Ordering::SeqCst);
    let graph_before = services.graph_request_count();
    handle.update(cx, |root, window, cx| root.reload_code_for_test(window, cx)).unwrap();
    park(cx);
    assert_eq!(services.repos_calls.load(Ordering::SeqCst), repos_before);
    assert_eq!(services.graph_request_count(), graph_before + 1);
}

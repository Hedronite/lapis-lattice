//! GPUI integration checks for the live code-graph source (`G2-1`..`G2-14`).
use super::*;
use crate::code_view::{CAPPED_NOTICE, DASHED_LEGEND, EMPTY_REPOS_MESSAGE, GraphSource};
use crate::services::{CodeGranularity, CodeGraphReply, CodeGraphRequest, CodeReason, CodeRepo};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext, WindowHandle};
use lapis_lattice::{GraphEdge, GraphNode, GraphSnapshot};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

mod controls;
mod notes;
mod support;
use support::*;

/// # Panics
///
/// Panics when the Notes defaults or service isolation drift.
#[gpui_kit::test]
fn code_source_defaults_to_notes_without_calling_code_services(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        let labels = note_labels(handle, cx);
        assert_eq!(labels, ["fixture.md", "second.md"]);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.graph_source(), GraphSource::Notes);
                assert!(root.graph_load_epoch() > 0);
            })
            .unwrap();
        assert_eq!(services.repos_calls.load(Ordering::SeqCst), 0, "Notes never asks for code repos");
        assert_eq!(services.graph_request_count(), 0);
    }
    run(cx);
}

/// # Panics
///
/// Panics when a Code round trip mutates the Notes snapshot.
#[gpui_kit::test]
fn code_source_round_trips_and_restores_notes_without_changing_them(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        let notes_before = note_labels(handle, cx);
        switch(handle, cx, GraphSource::Code);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.graph_source(), GraphSource::Code);
                assert_eq!(services.repos_calls.load(Ordering::SeqCst), 1);
                let req = services.last_graph_request().unwrap();
                assert_eq!(req.repo, "demo-rust-01234567");
                assert_eq!(req.granularity, CodeGranularity::Files);
                assert_eq!(req.focus, None);
                assert_eq!(req.depth, Some(2));
                assert_eq!(req.max_nodes, 2000);
                assert!(root.graph_scene().nodes.iter().any(|node| node.id == "src/a.rs"));
            })
            .unwrap();
        switch(handle, cx, GraphSource::Notes);
        let notes_after = note_labels(handle, cx);
        assert_eq!(notes_after, notes_before, "Notes snapshot stays untouched after a Code round trip");
        assert_eq!(services.preview_call_count(), 0);
        assert_eq!(services.notes_preview_calls.load(Ordering::SeqCst), 0);
    }
    run(cx);
}

/// # Panics
///
/// Panics when switching does not clear transient state and bump both epochs.
#[gpui_kit::test]
fn switching_sources_clears_transient_state_and_bumps_epochs(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let handle = setup_root(cx, scenario_services(), None);
        let (load_before, preview_before) =
            handle.read_with(cx, |root, _| (root.graph_load_epoch(), root.graph_preview_epoch())).unwrap();
        handle
            .update(cx, |root, window, cx| root.preview_for_test(Some("fixture.md".into()), window, cx))
            .unwrap();
        park(cx);
        handle
            .read_with(cx, |root, _| {
                assert!(!root.graph_scene().nodes.is_empty());
                assert!(root.graph_peek().is_some());
            })
            .unwrap();
        let (cleared_load, cleared_preview) = handle
            .update(cx, |root, window, cx| {
                root.switch_source(GraphSource::Code, window, cx);
                assert!(root.graph_scene().nodes.is_empty(), "switching clears the scene");
                assert!(root.graph_peek().is_none(), "switching clears the preview");
                assert_eq!(root.graph_error(), None, "switching clears errors");
                assert_eq!(root.graph_source(), GraphSource::Code);
                (root.graph_load_epoch(), root.graph_preview_epoch())
            })
            .unwrap();
        assert!(cleared_load > load_before, "load epoch bumps on switch");
        assert!(cleared_preview > preview_before, "preview epoch bumps on switch");
    }
    run(cx);
}

/// # Panics
///
/// Panics when a stale Code reply is applied or a same-source switch changes epochs.
#[gpui_kit::test]
fn stale_code_reply_is_dropped_and_same_source_switch_is_noop(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        handle.update(cx, |root, window, cx| root.switch_source(GraphSource::Code, window, cx)).unwrap();
        handle.update(cx, |root, window, cx| root.switch_source(GraphSource::Notes, window, cx)).unwrap();
        park(cx);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.graph_source(), GraphSource::Notes);
                assert!(!root.code_state().loaded, "stale Code reply was discarded");
                assert!(!root.graph_scene().nodes.is_empty(), "Notes reloaded");
            })
            .unwrap();
        assert_eq!(services.repos_calls.load(Ordering::SeqCst), 1);
        let before = handle.read_with(cx, |root, _| root.graph_load_epoch()).unwrap();
        handle.update(cx, |root, window, cx| root.switch_source(GraphSource::Notes, window, cx)).unwrap();
        let after = handle.read_with(cx, |root, _| root.graph_load_epoch()).unwrap();
        assert_eq!(before, after, "switching to the active source is a no-op");
    }
    run(cx);
}

/// # Panics
///
/// Panics when Code pins alias vault pins or mutate vault memory.
#[gpui_kit::test]
fn code_pins_stay_separate_from_vault_pins_and_memory(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let handle = setup_root(cx, scenario_services(), None);
        handle.update(cx, |root, _, _| root.pin_active_for_test("fixture.md", [1.0, 2.0])).unwrap();
        let memory_before = handle.read_with(cx, |root, _| root.memory_present_for_test()).unwrap();
        handle.update(cx, |root, window, cx| root.switch_source(GraphSource::Code, window, cx)).unwrap();
        park(cx);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.graph_source(), GraphSource::Code);
                assert_eq!(root.vault_pins().get("fixture.md"), Some(&[1.0, 2.0]));
                assert!(root.code_pins().is_empty());
                assert_eq!(root.memory_present_for_test(), memory_before);
            })
            .unwrap();
        handle.update(cx, |root, _, _| root.pin_active_for_test("src/a.rs", [3.0, 4.0])).unwrap();
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.code_pins().get("src/a.rs"), Some(&[3.0, 4.0]));
                assert_eq!(root.vault_pins().len(), 1, "vault pins are not clobbered by code pins");
                assert_eq!(root.memory_present_for_test(), memory_before);
            })
            .unwrap();
    }
    run(cx);
}

/// # Panics
///
/// Panics when vault invalidation reloads Code or loses pins across a switch.
#[gpui_kit::test]
fn invalidate_in_code_marks_notes_stale_without_reloading(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let handle = setup_root(cx, scenario_services(), None);
        handle.update(cx, |root, _, _| root.pin_active_for_test("fixture.md", [1.0, 2.0])).unwrap();
        handle.update(cx, |root, window, cx| root.switch_source(GraphSource::Code, window, cx)).unwrap();
        park(cx);
        handle.update(cx, |root, _, _| root.pin_active_for_test("src/a.rs", [3.0, 4.0])).unwrap();
        let (epoch_before, nodes_before) = handle
            .read_with(cx, |root, _| (root.graph_load_epoch(), root.graph_scene().nodes.len()))
            .unwrap();
        handle.update(cx, |root, window, cx| root.invalidate(window, cx)).unwrap();
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.graph_source(), GraphSource::Code);
                assert_eq!(root.graph_load_epoch(), epoch_before, "invalidate does not reload Code");
                assert_eq!(root.graph_scene().nodes.len(), nodes_before);
                assert!(root.notes_stale_for_test(), "Notes is marked stale instead");
                assert_eq!(root.vault_pins().get("fixture.md"), Some(&[1.0, 2.0]));
            })
            .unwrap();
        switch(handle, cx, GraphSource::Notes);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.vault_pins().get("fixture.md"), Some(&[1.0, 2.0]));
                assert_eq!(root.code_pins().get("src/a.rs"), Some(&[3.0, 4.0]));
                assert!(!root.notes_stale_for_test(), "switching back clears notes_stale");
            })
            .unwrap();
        switch(handle, cx, GraphSource::Code);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.code_pins().get("src/a.rs"), Some(&[3.0, 4.0]));
                assert_eq!(root.vault_pins().get("fixture.md"), Some(&[1.0, 2.0]));
            })
            .unwrap();
    }
    run(cx);
}

/// # Panics
///
/// Panics when the repo selector does not cycle repos and render stale labels.
#[gpui_kit::test]
fn repo_selector_cycles_repos_and_labels_stale(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.click("f-source-code", cx));
        park(cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("f-repo").label(), Some("demo-rust"));
            window.click("f-repo", cx);
        });
        park(cx);
        handle
            .read_with(cx, |root, _| {
                let req = services.last_graph_request().unwrap();
                assert_eq!(req.repo, "demo-ts-89abcdef");
                assert_eq!(req.granularity, CodeGranularity::Files);
                assert_eq!(root.code_state().active_repo().unwrap().key, "demo-ts-89abcdef");
            })
            .unwrap();
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("f-repo").label(), Some("demo-ts [stale]"));
            window.click("f-repo", cx);
        });
        park(cx);
        assert_eq!(services.last_graph_request().unwrap().repo, "demo-rust-01234567");
    }
    run(cx);
}

/// # Panics
///
/// Panics when Files focus, depth cycling, or Clear focus sends the wrong request.
#[gpui_kit::test]
fn files_focus_depth_cycle_and_clear_focus(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.click("f-source-code", cx));
        park(cx);
        handle.update(cx, |root, window, cx| root.open_note("src/a.rs", window, cx)).unwrap();
        park(cx);
        handle
            .read_with(cx, |root, _| {
                let req = services.last_graph_request().unwrap();
                assert_eq!(req.granularity, CodeGranularity::Files);
                assert_eq!(req.focus.as_deref(), Some("src/a.rs"));
                assert_eq!(req.depth, Some(2));
                assert_eq!(root.code_state().focus.as_deref(), Some("src/a.rs"));
            })
            .unwrap();
        let mut depths = Vec::new();
        for expected in [3, 4, 5, 1, 2] {
            visual.update(|window, cx| {
                window.render_frame(cx);
                window.click("f-code-depth", cx);
            });
            park(cx);
            let req = services.last_graph_request().unwrap();
            depths.push(req.depth);
            assert_eq!(req.depth, Some(expected));
        }
        assert_eq!(depths, [Some(3), Some(4), Some(5), Some(1), Some(2)]);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("f-clear-focus", cx);
        });
        park(cx);
        let cleared = services.last_graph_request().unwrap();
        assert_eq!(cleared.focus, None);
        assert_eq!(cleared.depth, Some(2));
    }
    run(cx);
}

/// # Panics
///
/// Panics when Inspect symbols fails to fetch unfocused symbols or filter the file.
#[gpui_kit::test]
fn inspect_symbols_drills_down_with_honest_capped_banner(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.click("f-source-code", cx));
        park(cx);
        handle.update(cx, |root, window, cx| root.open_note("src/a.rs", window, cx)).unwrap();
        park(cx);
        let before_drill = services.graph_request_count();
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("f-inspect-symbols", cx);
        });
        park(cx);
        let drill = services.last_graph_request().unwrap();
        assert_eq!(services.graph_request_count(), before_drill + 1);
        assert_eq!(drill.granularity, CodeGranularity::Symbols);
        assert_eq!(drill.focus, None, "B2 fetches unfocused symbols");
        assert_eq!(drill.max_nodes, 2000);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.code_state().focus, None);
                assert_eq!(root.code_state().drilldown_file.as_deref(), Some("src/a.rs"));
                let mut ids: Vec<String> =
                    root.graph_scene().nodes.iter().map(|node| node.id.clone()).collect();
                ids.sort();
                assert_eq!(ids, ["src/a.rs::A", "src/a.rs::B", "src/b.rs::C"]);
                assert_eq!(root.graph_scene().edges.len(), 2, "only retained edges remain");
                let hud = root.hud_line_for_test();
                assert!(
                    hud.contains(
                        "Showing symbols in src/a.rs from a 2,000-node capped snapshot — some symbols may be omitted"
                    ),
                    "{hud}"
                );
            })
            .unwrap();
    }
    run(cx);
}

/// # Panics
///
/// Panics when the capped B2 banner or dashed legend is not rendered.
#[gpui_kit::test]
fn inspect_symbols_renders_capped_hud_and_dashed_legend(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let handle = setup_root(cx, scenario_services(), None);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.click("f-source-code", cx));
        park(cx);
        handle.update(cx, |root, window, cx| root.open_note("src/a.rs", window, cx)).unwrap();
        park(cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("f-inspect-symbols", cx);
        });
        park(cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            let hud = window.find("code-hud").label().unwrap_or_default().to_owned();
            assert!(hud.contains("some symbols may be omitted"), "{hud}");
            assert_eq!(window.find("code-legend-dashed").label(), Some(DASHED_LEGEND));
        });
    }
    run(cx);
}

/// # Panics
///
/// Panics when Enter on a symbol does not focus its stable key server-side.
#[gpui_kit::test]
fn enter_on_symbol_focuses_it_server_side(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.click("f-source-code", cx));
        park(cx);
        handle.update(cx, |root, window, cx| root.open_note("src/a.rs", window, cx)).unwrap();
        park(cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("f-inspect-symbols", cx);
        });
        park(cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.press("tab", cx);
            window.press("enter", cx);
        });
        park(cx);
        let symbol_req = services.last_graph_request().unwrap();
        assert_eq!(symbol_req.granularity, CodeGranularity::Symbols);
        assert!(symbol_req.focus.as_deref().is_some_and(|id| id.starts_with("src/a.rs::")));
        assert_eq!(symbol_req.depth, Some(2));
        assert_eq!(symbol_req.max_nodes, 2000);
        handle.read_with(cx, |root, _| assert!(root.code_state().focus.is_some())).unwrap();
    }
    run(cx);
}

/// # Panics
///
/// Panics when a file preview calls the service or omits snapshot fields.
#[gpui_kit::test]
fn file_preview_is_local_with_zero_code_preview_calls(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.click("f-source-code", cx));
        park(cx);
        handle.update(cx, |root, window, cx| root.open_note("src/a.rs", window, cx)).unwrap();
        park(cx);
        assert_eq!(services.preview_call_count(), 0, "file preview never calls code_preview");
        handle
            .read_with(cx, |root, _| {
                let (path, text) = root.graph_peek().unwrap();
                assert_eq!(path, "src/a.rs");
                assert!(text.contains("path: src/a.rs"), "{text}");
                assert!(text.contains("lang: rust"), "{text}");
                assert!(text.contains("kind: file"), "{text}");
                assert!(text.contains("degree: 1"), "{text}");
                assert!(text.contains("connected: src/b.go"), "{text}");
            })
            .unwrap();
        visual.update(|window, cx| {
            window.render_frame(cx);
            let text = window.find("code-preview-text").label().unwrap_or_default().to_owned();
            assert!(text.contains("path: src/a.rs"), "{text}");
            assert!(window.find("code-preview-name").label().is_some());
        });
    }
    run(cx);
}

/// # Panics
///
/// Panics when symbol previews do not call the service or select the newest reply.
#[gpui_kit::test]
fn symbol_preview_calls_service_and_newest_wins(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.click("f-source-code", cx));
        park(cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("f-granularity", cx);
        });
        park(cx);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.code_state().granularity, CodeGranularity::Symbols);
                assert_eq!(root.code_state().focus, None);
            })
            .unwrap();
        let epoch_before = handle.read_with(cx, |root, _| root.graph_preview_epoch()).unwrap();
        handle
            .update(cx, |root, window, cx| {
                root.preview_for_test(Some("src/a.rs::A".into()), window, cx);
                root.preview_for_test(Some("src/a.rs::B".into()), window, cx);
            })
            .unwrap();
        park(cx);
        let epoch_after = handle.read_with(cx, |root, _| root.graph_preview_epoch()).unwrap();
        assert!(epoch_after >= epoch_before + 2, "each preview bumps the epoch");
        handle
            .read_with(cx, |root, _| {
                let (id, text) = root.graph_peek().unwrap();
                assert_eq!(id, "src/a.rs::B", "the newest symbol preview wins");
                assert_eq!(text, "demo-rust-01234567 src/a.rs::B preview");
            })
            .unwrap();
        let calls = services.preview_calls.lock().unwrap().clone();
        assert!(calls.iter().any(|(repo, id)| repo == "demo-rust-01234567" && id == "src/a.rs::B"));
    }
    run(cx);
}

/// # Panics
///
/// Panics when the preview card does not render the newest symbol reply.
#[gpui_kit::test]
fn symbol_preview_renders_newest_reply(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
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
                root.preview_for_test(Some("src/a.rs::B".into()), window, cx);
            })
            .unwrap();
        park(cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("code-preview-path").label(), Some("src/a.rs::B"));
            assert_eq!(
                window.find("code-preview-text").label(),
                Some("demo-rust-01234567 src/a.rs::B preview")
            );
        });
    }
    run(cx);
}

/// # Panics
///
/// Panics when preview errors are hidden or a stale preview crosses a source switch.
#[gpui_kit::test]
fn symbol_preview_error_and_source_switch_guard(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let handle = setup_root(cx, Arc::clone(&services), None);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.click("f-source-code", cx));
        park(cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("f-granularity", cx);
        });
        park(cx);
        services.set_preview_result(Err("symbol gone".into()));
        handle
            .update(cx, |root, window, cx| root.preview_for_test(Some("src/a.rs::A".into()), window, cx))
            .unwrap();
        park(cx);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.graph_peek().unwrap().1, "Preview unavailable: symbol gone");
            })
            .unwrap();
        services.set_preview_result(Ok("late preview".into()));
        handle
            .update(cx, |root, window, cx| {
                root.preview_for_test(Some("src/a.rs::A".into()), window, cx);
                root.switch_source(GraphSource::Notes, window, cx);
            })
            .unwrap();
        park(cx);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.graph_source(), GraphSource::Notes);
                assert!(root.graph_peek().is_none(), "stale symbol preview dropped on switch");
            })
            .unwrap();
    }
    run(cx);
}

/// # Panics
///
/// Panics when HUD badges, reasons, partial summary, or language legend drift.
#[gpui_kit::test]
fn honest_hud_and_language_legend_are_rendered(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        services.set_files_meta(noisy_files_meta());
        let handle = setup_root(cx, services, None);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.click("f-source-code", cx));
        park(cx);
        let hud = handle.read_with(cx, |root, _| root.hud_line_for_test()).unwrap();
        assert!(hud.contains("stale"), "{hud}");
        assert!(hud.contains("inexact"), "{hud}");
        assert!(hud.contains("Unresolved references (6486)"), "{hud}");
        assert!(hud.contains("Trait dispatch is heuristic"), "{hud}");
        assert!(hud.contains("truncated"), "{hud}");
        assert!(hud.contains(CAPPED_NOTICE), "{hud}");
        handle
            .read_with(cx, |root, _| assert!(root.summary_line_for_test().contains("partial snapshot")))
            .unwrap();
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("code-hud").label(), Some(hud.as_str()));
            let expected = ["Rust", "Go", "TypeScript", "Other"];
            for (index, label) in expected.iter().enumerate() {
                let found =
                    window.find(format!("code-legend-lang-{index}")).label().unwrap_or_default().to_owned();
                assert_eq!(found, *label);
            }
            assert_eq!(window.find("code-legend-dashed").label(), Some(DASHED_LEGEND));
        });
    }
    run(cx);
}

/// # Panics
///
/// Panics when the Lua graph_view hook does not run on Code snapshots.
#[gpui_kit::test]
fn lua_graph_view_hook_runs_on_code_snapshots(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let called = Arc::new(AtomicBool::new(false));
        let called_in = Arc::clone(&called);
        let hook: crate::GraphView = Arc::new(move |snap: &GraphSnapshot| {
            let mut edits = crate::ViewEdits::default();
            if snap.vault == "demo-rust-01234567" {
                called_in.store(true, Ordering::SeqCst);
                assert!(snap.nodes.iter().any(|node| node.id == "src/a.rs"));
                edits.hide.insert("src/b.go".into());
                edits.labels.insert("src/a.rs".into(), "renamed-a".into());
            }
            Ok(edits)
        });
        let handle = setup_root(cx, services, Some(hook));
        switch(handle, cx, GraphSource::Code);
        assert!(called.load(Ordering::SeqCst), "hook saw the Code snapshot");
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.graph_error(), None);
                let scene = root.graph_scene();
                assert_eq!(scene.nodes.len(), 3, "hidden node is gone");
                assert!(scene.nodes.iter().all(|n| n.id != "src/b.go"));
                assert!(scene.nodes.iter().any(|n| n.label == "renamed-a"), "label edit applied");
            })
            .unwrap();
    }
    run(cx);
}

/// # Panics
///
/// Panics when a failing graph_view hook hides the unfiltered graph or its line.
#[gpui_kit::test]
fn lua_graph_view_hook_failure_shows_one_line(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let bad_hook: crate::GraphView = Arc::new(|_: &GraphSnapshot| Err("lua hook exploded".into()));
        let handle = setup_root(cx, scenario_services(), Some(bad_hook));
        switch(handle, cx, GraphSource::Code);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.graph_error(), Some("lua hook exploded"));
                assert_eq!(root.graph_scene().nodes.len(), 4, "failed hook shows unfiltered graph");
                assert_eq!(root.summary_line_for_test(), "lua hook exploded");
            })
            .unwrap();
    }
    run(cx);
}

/// # Panics
///
/// Panics when absent Phantom does not render its install hint status card.
#[gpui_kit::test]
fn absent_phantom_shows_install_hint_status_card(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        services.set_repos(Err("Phantom not found".into()));
        let handle = setup_root(cx, services, None);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.click("f-source-code", cx));
        park(cx);
        handle
            .read_with(cx, |root, _| {
                let summary = root.summary_line_for_test();
                assert!(summary.contains("Phantom not found"), "{summary}");
                assert!(summary.contains("phantom-fractal"), "{summary}");
                assert!(summary.contains("install") || summary.contains("index"), "{summary}");
            })
            .unwrap();
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("graph-status-title").label(), Some("Code graph unavailable"));
            let summary = window.find("graph-status-summary").label().unwrap_or_default().to_owned();
            assert!(summary.contains("Phantom not found"), "{summary}");
            assert!(summary.contains("phantom-fractal"), "{summary}");
        });
    }
    run(cx);
}

/// # Panics
///
/// Panics when an empty repo registry does not show the exact empty message.
#[gpui_kit::test]
fn empty_repo_registry_shows_empty_status_card(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        services.set_repos(Ok(vec![]));
        let handle = setup_root(cx, services, None);
        switch(handle, cx, GraphSource::Code);
        handle
            .read_with(cx, |root, _| assert_eq!(root.summary_line_for_test(), EMPTY_REPOS_MESSAGE))
            .unwrap();
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("graph-status-title").label(), Some("No repositories"));
            assert_eq!(window.find("graph-status-summary").label(), Some(EMPTY_REPOS_MESSAGE));
        });
    }
    run(cx);
}

/// # Panics
///
/// Panics when a graph error does not show a status card or retry cleanly.
#[gpui_kit::test]
fn code_graph_error_shows_status_card_and_refresh_retries(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        services.set_graph_error(Some("socket unavailable"));
        let handle = setup_root(cx, Arc::clone(&services), None);
        let mut visual = VisualTestContext::from_window(handle.into(), cx);
        visual.update(|window, cx| window.click("f-source-code", cx));
        park(cx);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(
                    root.summary_line_for_test(),
                    "Code graph unavailable: socket unavailable. Refresh to retry."
                );
                assert!(root.graph_scene().nodes.is_empty());
            })
            .unwrap();
        visual.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("graph-status-title").label(), Some("Code graph unavailable"));
        });
        services.set_graph_error(None);
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.click("graph-refresh", cx);
        });
        park(cx);
        handle
            .read_with(cx, |root, _| {
                assert_eq!(root.graph_scene().nodes.len(), 4);
                assert!(root.summary_line_for_test().contains("4 of 4 code nodes"));
                assert_eq!(root.graph_error(), None);
            })
            .unwrap();
    }
    run(cx);
}

/// # Panics
///
/// Panics when the workspace graph fails to show or switch to Code.
fn workspace_graph(cx: &mut TestAppContext, services: Arc<CodeFixture>) -> WindowHandle<Workspace> {
    let workspace = workspace_with(cx, services);
    assert!(
        workspace.update(cx, |this, window, cx| this.show_graph(None, window, cx)).is_ok(),
        "show workspace graph"
    );
    park(cx);
    assert!(
        workspace
            .update(cx, |this, window, cx| {
                let graph = this.graph.as_ref();
                let Some(graph) = graph else {
                    return;
                };
                graph.update(cx, |root, cx| root.switch_source(GraphSource::Code, window, cx));
            })
            .is_ok(),
        "switch workspace graph to Code"
    );
    park(cx);
    workspace
}

/// # Panics
///
/// Panics when clicking a code node opens a note tab or loses file focus.
#[gpui_kit::test]
fn code_node_click_focuses_file_without_opening_note(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let workspace = workspace_graph(cx, Arc::clone(&services));
        let mut visual = VisualTestContext::from_window(workspace.into(), cx);
        let point = workspace
            .read_with(cx, |this, cx| {
                let graph = this.graph.as_ref().unwrap();
                graph.read(cx).node_screen_point_for_test("src/b.go")
            })
            .unwrap()
            .expect("code node has geometry");
        visual.update(|window, cx| {
            window.render_frame(cx);
            window.drag(point, point, cx);
        });
        park(cx);
        workspace
            .read_with(cx, |this, cx| {
                assert_eq!(this.tabs.len(), 1, "clicking a code node never opens a note tab");
                assert!(this.tabs.get(this.active).is_some_and(|tab| tab.document.path == "fixture.md"));
                assert!(this.graph_visible);
                let graph = this.graph.as_ref().unwrap();
                assert_eq!(graph.read(cx).code_state().focus.as_deref(), Some("src/b.go"));
            })
            .unwrap();
        assert_eq!(services.preview_call_count(), 0, "code file focus never calls symbol preview");
    }
    run(cx);
}

/// # Panics
///
/// Panics when Enter on a code node opens a note tab or fails to focus it.
#[gpui_kit::test]
fn code_node_enter_focuses_symbol_without_opening_note(cx: &mut TestAppContext) {
    /// # Panics
    ///
    /// Panics when assertions fail.
    fn run(cx: &mut TestAppContext) {
        let services = scenario_services();
        let workspace = workspace_graph(cx, Arc::clone(&services));
        let mut visual = VisualTestContext::from_window(workspace.into(), cx);
        visual.update(|window, cx| {
            window.press("tab", cx);
            window.press("enter", cx);
        });
        park(cx);
        workspace
            .read_with(cx, |this, cx| {
                assert_eq!(this.tabs.len(), 1);
                assert!(this.tabs.get(this.active).is_some_and(|tab| tab.document.path == "fixture.md"));
                assert!(this.graph_visible);
                let graph = this.graph.as_ref().unwrap();
                assert!(graph.read(cx).code_state().focus.is_some());
            })
            .unwrap();
    }
    run(cx);
}

/// # Panics
///
/// Panics when a code UI module contains forbidden process or gpui tokens.
#[test]
fn code_ui_modules_stay_process_free_and_gpui_free() {
    let pure = include_str!("../../../code_view.rs");
    let glue = include_str!("../../../window/code_graph.rs");
    let services = include_str!("../../../services.rs");
    for source in [pure, glue] {
        for forbidden in ["Command::new", "std::process", "File::open", "std::fs", "serde_json"] {
            assert!(!source.contains(forbidden), "forbidden token {forbidden}");
        }
    }
    for forbidden in ["Command::new", "std::process", "File::open", "std::fs"] {
        assert!(!services.contains(forbidden), "forbidden token {forbidden} in services");
    }
    assert!(!services.contains("use gpui") && !services.contains("gpui_kit::"));
    assert!(!glue.contains("graph_memory"), "code glue never touches vault graph memory");
    assert!(!glue.contains("OpenNote"), "code glue never emits vault OpenNote");
}

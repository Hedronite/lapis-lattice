#![expect(
    clippy::clone_on_ref_ptr,
    clippy::indexing_slicing,
    clippy::missing_panics_doc,
    clippy::redundant_clone,
    clippy::too_many_lines,
    clippy::unwrap_used,
    reason = "GPUI integration journeys share fixtures and panic on assertion failure"
)]
//! GPUI integration checks for the live code-graph source (`G2-1`..`G2-14`).
use super::*;
use crate::code_view::{CAPPED_NOTICE, DASHED_LEGEND, EMPTY_REPOS_MESSAGE, GraphSource};
use crate::services::{CodeGranularity, CodeGraphReply, CodeGraphRequest, CodeReason, CodeRepo};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext, WindowHandle};
use lapis_lattice::{GraphEdge, GraphNode, GraphSnapshot};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

mod notes;

#[derive(Clone)]
struct Meta {
    exact: bool,
    stale: bool,
    reasons: Vec<CodeReason>,
    truncated: bool,
}

impl Default for Meta {
    fn default() -> Self {
        Self { exact: true, stale: false, reasons: Vec::new(), truncated: false }
    }
}

struct CodeFixture {
    base: Fixture,
    repos: Mutex<Result<Vec<CodeRepo>, String>>,
    repos_calls: AtomicUsize,
    graph_calls: Mutex<Vec<CodeGraphRequest>>,
    files_snapshot: Mutex<GraphSnapshot>,
    files_meta: Mutex<Meta>,
    symbols_snapshot: Mutex<GraphSnapshot>,
    symbols_meta: Mutex<Meta>,
    graph_error: Mutex<Option<String>>,
    preview_calls: Mutex<Vec<(String, String)>>,
    preview_result: Mutex<Result<String, String>>,
    notes_snapshot: Mutex<GraphSnapshot>,
    notes_calls: AtomicUsize,
    notes_preview_calls: AtomicUsize,
}

impl CodeFixture {
    fn new() -> Self {
        Self {
            base: Fixture::new(false),
            repos: Mutex::new(Ok(vec![
                CodeRepo {
                    key: "demo-rust-01234567".into(),
                    name: "demo-rust".into(),
                    lang: "rust".into(),
                    files: 4,
                    symbols: 9,
                    stale: false,
                },
                CodeRepo {
                    key: "demo-ts-89abcdef".into(),
                    name: "demo-ts".into(),
                    lang: "ts".into(),
                    files: 2,
                    symbols: 4,
                    stale: true,
                },
            ])),
            repos_calls: AtomicUsize::new(0),
            graph_calls: Mutex::new(Vec::new()),
            files_snapshot: Mutex::new(files_snapshot()),
            files_meta: Mutex::new(Meta::default()),
            symbols_snapshot: Mutex::new(symbols_snapshot()),
            symbols_meta: Mutex::new(Meta {
                exact: false,
                stale: false,
                reasons: vec![CodeReason {
                    code: "truncated".into(),
                    message: "Snapshot was capped".into(),
                    count: Some(2000),
                }],
                truncated: true,
            }),
            graph_error: Mutex::new(None),
            preview_calls: Mutex::new(Vec::new()),
            preview_result: Mutex::new(Ok("preview placeholder".into())),
            notes_snapshot: Mutex::new(notes_snapshot()),
            notes_calls: AtomicUsize::new(0),
            notes_preview_calls: AtomicUsize::new(0),
        }
    }

    fn last_graph_request(&self) -> Option<CodeGraphRequest> {
        self.graph_calls.lock().unwrap().last().cloned()
    }

    fn graph_request_count(&self) -> usize {
        self.graph_calls.lock().unwrap().len()
    }

    fn preview_call_count(&self) -> usize {
        self.preview_calls.lock().unwrap().len()
    }

    fn set_repos(&self, result: Result<Vec<CodeRepo>, String>) {
        *self.repos.lock().unwrap() = result;
    }

    fn set_graph_error(&self, error: Option<&str>) {
        *self.graph_error.lock().unwrap() = error.map(str::to_owned);
    }

    fn set_files_meta(&self, meta: Meta) {
        *self.files_meta.lock().unwrap() = meta;
    }

    fn set_preview_result(&self, result: Result<String, String>) {
        *self.preview_result.lock().unwrap() = result;
    }
}

impl WorkspaceServices for CodeFixture {
    fn directory(&self, p: &str) -> Result<Vec<FileEntry>, String> {
        self.base.directory(p)
    }
    fn read(&self, p: &str) -> Result<Document, String> {
        self.base.read(p)
    }
    fn save(&self, d: &Document, t: &str) -> Result<Document, String> {
        self.base.save(d, t)
    }
    fn save_copy(&self, d: &Document, t: &str) -> Result<Document, String> {
        self.base.save_copy(d, t)
    }
    fn search(&self, q: &str) -> Result<SearchPage, String> {
        self.base.search(q)
    }
    fn reindex(&self, p: &str) -> Result<(), String> {
        self.base.reindex(p)
    }
    fn build_index(&self) -> Result<u64, String> {
        self.base.build_index()
    }
    fn graph_snapshot(&self) -> Result<GraphSnapshot, String> {
        self.notes_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.notes_snapshot.lock().unwrap().clone())
    }
    fn graph_preview(&self, p: &str) -> Result<String, String> {
        self.notes_preview_calls.fetch_add(1, Ordering::SeqCst);
        Ok(format!("Note preview: {p}"))
    }
    fn code_repos(&self) -> Result<Vec<CodeRepo>, String> {
        self.repos_calls.fetch_add(1, Ordering::SeqCst);
        self.repos.lock().unwrap().clone()
    }
    fn code_graph(&self, req: &CodeGraphRequest) -> Result<CodeGraphReply, String> {
        self.graph_calls.lock().unwrap().push(req.clone());
        if let Some(error) = self.graph_error.lock().unwrap().clone() {
            return Err(error);
        }
        let (mut snapshot, meta) = match req.granularity {
            CodeGranularity::Files => {
                (self.files_snapshot.lock().unwrap().clone(), self.files_meta.lock().unwrap().clone())
            }
            CodeGranularity::Symbols => {
                (self.symbols_snapshot.lock().unwrap().clone(), self.symbols_meta.lock().unwrap().clone())
            }
        };
        snapshot.truncated = meta.truncated;
        Ok(CodeGraphReply { snapshot, exact: meta.exact, stale: meta.stale, reasons: meta.reasons })
    }
    fn code_preview(&self, repo: &str, symbol_id: &str) -> Result<String, String> {
        self.preview_calls.lock().unwrap().push((repo.to_owned(), symbol_id.to_owned()));
        let result = self.preview_result.lock().unwrap().clone();
        result.map(
            |text| if text == "preview placeholder" { format!("{repo} {symbol_id} preview") } else { text },
        )
    }
}

fn gnode(
    id: &str,
    path: Option<&str>,
    kind: &str,
    lang: Option<&str>,
    degree: u32,
    rank: Option<f64>,
) -> GraphNode {
    GraphNode {
        id: id.into(),
        path: path.map(str::to_owned),
        title: path.unwrap_or(id).into(),
        domain: None,
        kind: Some(kind.into()),
        degree,
        dangling: false,
        x: None,
        y: None,
        lang: lang.map(str::to_owned),
        rank,
    }
}

fn gedge(src: &str, dst: &str, exact: Option<bool>) -> GraphEdge {
    GraphEdge {
        src: src.into(),
        dst: dst.into(),
        dst_raw: None,
        resolved: true,
        exact,
        confidence: None,
        reasons: None,
        weight: None,
    }
}

fn files_snapshot() -> GraphSnapshot {
    GraphSnapshot {
        generated_at: "fixture".into(),
        vault: "demo-rust-01234567".into(),
        truncated: false,
        nodes: vec![
            gnode("src/a.rs", Some("src/a.rs"), "file", Some("rust"), 1, Some(0.9)),
            gnode("src/b.go", Some("src/b.go"), "file", Some("go"), 1, Some(0.5)),
            gnode("src/legacy.ts", Some("src/legacy.ts"), "file", Some("ts"), 1, Some(0.3)),
            gnode("src/odd.zig", Some("src/odd.zig"), "file", Some("zig"), 0, None),
        ],
        edges: vec![
            gedge("src/a.rs", "src/b.go", Some(true)),
            gedge("src/b.go", "src/legacy.ts", Some(false)),
        ],
    }
}

fn symbols_snapshot() -> GraphSnapshot {
    GraphSnapshot {
        generated_at: "fixture".into(),
        vault: "demo-rust-01234567".into(),
        truncated: true,
        nodes: vec![
            gnode("src/a.rs::A", Some("src/a.rs"), "fn", Some("rust"), 2, Some(0.7)),
            gnode("src/a.rs::B", Some("src/a.rs"), "fn", Some("rust"), 1, Some(0.4)),
            gnode("src/b.rs::C", Some("src/b.rs"), "fn", Some("rust"), 2, Some(0.2)),
            gnode("src/c.rs::D", Some("src/c.rs"), "fn", Some("rust"), 1, None),
            gnode("src/z.rs::Z", Some("src/z.rs"), "fn", Some("rust"), 0, None),
        ],
        edges: vec![
            gedge("src/a.rs::A", "src/b.rs::C", Some(true)),
            gedge("src/b.rs::C", "src/c.rs::D", Some(false)),
            gedge("src/a.rs::A", "src/a.rs::B", Some(true)),
        ],
    }
}

fn notes_snapshot() -> GraphSnapshot {
    GraphSnapshot {
        generated_at: "fixture".into(),
        vault: "fixture".into(),
        truncated: false,
        nodes: vec![
            gnode("fixture.md", Some("fixture.md"), "markdown", None, 1, None),
            gnode("second.md", Some("second.md"), "markdown", None, 1, None),
        ],
        edges: vec![gedge("fixture.md", "second.md", Some(true))],
    }
}

fn scenario_services() -> Arc<CodeFixture> {
    Arc::new(CodeFixture::new())
}

fn init_gpui(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::base::init(cx);
        gpui_omarchy::Theme::tokyo_night().apply(cx);
    });
}

fn setup_root(
    cx: &mut TestAppContext,
    services: Arc<CodeFixture>,
    hook: Option<crate::GraphView>,
) -> WindowHandle<crate::window::Root> {
    init_gpui(cx);
    let vault = std::env::temp_dir().join("lapis-code-graph-test-vault");
    let handle =
        cx.add_window(move |_window, cx| crate::window::Root::new(vault, Some(services), None, hook, cx));
    handle.update(cx, |root, window, cx| root.show(None, window, cx)).unwrap();
    park(cx);
    handle
}

fn park(cx: &mut TestAppContext) {
    for _ in 0..4 {
        cx.run_until_parked();
    }
}

fn switch(handle: WindowHandle<crate::window::Root>, cx: &mut TestAppContext, source: GraphSource) {
    handle.update(cx, |root, window, cx| root.switch_source(source, window, cx)).unwrap();
    park(cx);
}

fn workspace_with(cx: &mut TestAppContext, services: Arc<dyn WorkspaceServices>) -> WindowHandle<Workspace> {
    init_gpui(cx);
    cx.update(init_workspace);
    let handle = cx.add_window(move |w, cx| Workspace::new(services, w, cx));
    handle.update(cx, |this, w, cx| this.open_file("fixture.md".into(), w, cx)).unwrap();
    park(cx);
    handle
}

#[gpui_kit::test]
fn code_source_defaults_notes_and_round_trips_without_changing_notes(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services.clone(), None);
    let notes_before = handle
        .read_with(cx, |root, _| {
            assert_eq!(root.graph_source(), GraphSource::Notes);
            assert!(root.graph_load_epoch() > 0);
            let mut labels: Vec<String> =
                root.graph_scene().nodes.iter().map(|node| node.label.clone()).collect();
            labels.sort();
            labels
        })
        .unwrap();
    assert_eq!(notes_before, ["fixture.md", "second.md"]);
    assert_eq!(services.repos_calls.load(Ordering::SeqCst), 0, "Notes never asks for code repos");
    assert_eq!(services.graph_request_count(), 0);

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
    let notes_after = handle
        .read_with(cx, |root, _| {
            assert_eq!(root.graph_source(), GraphSource::Notes);
            let mut labels: Vec<String> =
                root.graph_scene().nodes.iter().map(|node| node.label.clone()).collect();
            labels.sort();
            labels
        })
        .unwrap();
    assert_eq!(notes_after, notes_before, "Notes snapshot stays untouched after a Code round trip");
    assert_eq!(services.preview_call_count(), 0);
    assert_eq!(services.notes_preview_calls.load(Ordering::SeqCst), 0);
}

#[gpui_kit::test]
fn switching_sources_bumps_epochs_clears_state_and_drops_stale_replies(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services.clone(), None);
    let (load_before, preview_before) =
        handle.read_with(cx, |root, _| (root.graph_load_epoch(), root.graph_preview_epoch())).unwrap();
    handle
        .update(cx, |root, window, cx| {
            root.preview_for_test(Some("fixture.md".into()), window, cx);
        })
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
    // Switch back before the Code reply is applied: it must be dropped as stale.
    handle.update(cx, |root, window, cx| root.switch_source(GraphSource::Notes, window, cx)).unwrap();
    park(cx);
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.graph_source(), GraphSource::Notes);
            assert!(!root.code_state().loaded, "stale Code reply was discarded");
            assert!(!root.graph_scene().nodes.is_empty(), "Notes reloaded");
            let _ = root.graph_load_epoch();
        })
        .unwrap();
    assert_eq!(services.repos_calls.load(Ordering::SeqCst), 1);
    // Switching to the already active source is a no-op.
    let before = handle.read_with(cx, |root, _| root.graph_load_epoch()).unwrap();
    handle.update(cx, |root, window, cx| root.switch_source(GraphSource::Notes, window, cx)).unwrap();
    let after = handle.read_with(cx, |root, _| root.graph_load_epoch()).unwrap();
    assert_eq!(before, after);
}

#[gpui_kit::test]
fn code_pins_stay_separate_vault_memory_and_invalidate_is_a_noop(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services.clone(), None);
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
    let (epoch_before, nodes_before) = handle
        .read_with(cx, |root, _| {
            assert_eq!(root.code_pins().get("src/a.rs"), Some(&[3.0, 4.0]));
            assert_eq!(root.vault_pins().len(), 1, "vault pins are not clobbered by code pins");
            (root.graph_load_epoch(), root.graph_scene().nodes.len())
        })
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
            assert_eq!(root.memory_present_for_test(), memory_before);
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

#[gpui_kit::test]
fn code_toolbar_repo_granularity_focus_depth_and_b2_drilldown(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services.clone(), None);
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.click("f-source-code", cx));
    park(cx);
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.graph_source(), GraphSource::Code);
            assert_eq!(services.repos_calls.load(Ordering::SeqCst), 1);
        })
        .unwrap();
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("f-repo").label(), Some("demo-rust"));
    });

    // Repo selector cycles to the second (stale) repo and reloads it.
    visual.update(|window, cx| window.click("f-repo", cx));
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

    // Files focus sends --kind=file --focus=<path> --depth=N.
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
    // Depth cycles 1..=5 through the toolbar chip.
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
    // Clear focus resets focus and depth.
    visual.update(|window, cx| {
        window.render_frame(cx);
        window.click("f-clear-focus", cx);
    });
    park(cx);
    let cleared = services.last_graph_request().unwrap();
    assert_eq!(cleared.focus, None);
    assert_eq!(cleared.depth, Some(2));

    // Inspect symbols drills down: unfocused --kind=symbol --max-nodes=2000.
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
            let mut ids: Vec<(String, String)> =
                root.graph_scene().nodes.iter().map(|node| (node.id.clone(), node.label.clone())).collect();
            ids.sort();
            let node_ids: Vec<&str> = ids.iter().map(|(id, _)| id.as_str()).collect();
            assert_eq!(node_ids, ["src/a.rs::A", "src/a.rs::B", "src/b.rs::C"]);
            assert_eq!(root.graph_scene().edges.len(), 2, "only edges between retained nodes remain");
            assert!(root.graph_scene().nodes.iter().any(|n| n.id == "src/a.rs::A"));
            assert!(root.graph_scene().nodes.iter().all(|n| n.id != "src/c.rs::D"));
            let hud = root.hud_line_for_test();
            assert!(hud.contains(
                "Showing symbols in src/a.rs from a 2,000-node capped snapshot — some symbols may be omitted"
            ), "{hud}");
        })
        .unwrap();
    visual.update(|window, cx| {
        window.render_frame(cx);
        let hud = window.find("code-hud").label().unwrap_or_default().to_owned();
        assert!(hud.contains("some symbols may be omitted"), "{hud}");
        let dash = window.find("code-legend-dashed").label().unwrap_or_default().to_owned();
        assert_eq!(dash, DASHED_LEGEND);
    });

    // Enter on a symbol focuses it server-side with --kind=symbol --focus=<stable_key>.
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
    handle
        .read_with(cx, |root, _| {
            assert!(root.code_state().focus.is_some());
        })
        .unwrap();
}

#[gpui_kit::test]
fn file_preview_is_local_and_symbol_preview_is_guarded_by_preview_epoch(cx: &mut TestAppContext) {
    let services = scenario_services();
    let handle = setup_root(cx, services.clone(), None);
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.click("f-source-code", cx));
    park(cx);

    // File preview: local from the snapshot, zero code_preview calls.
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

    // Switch to Symbols (unfocused) and preview two symbols back-to-back.
    visual.update(|window, cx| {
        window.click("f-clear-focus", cx);
    });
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
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("code-preview-path").label(), Some("src/a.rs::B"));
        assert_eq!(window.find("code-preview-text").label(), Some("demo-rust-01234567 src/a.rs::B preview"));
    });

    // Service errors render cleanly in the preview card.
    services.set_preview_result(Err("symbol gone".into()));
    handle
        .update(cx, |root, window, cx| {
            root.preview_for_test(Some("src/a.rs::A".into()), window, cx);
        })
        .unwrap();
    park(cx);
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.graph_peek().unwrap().1, "Preview unavailable: symbol gone");
        })
        .unwrap();

    // A reply crossing a source switch is discarded by the epoch guard.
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

#[gpui_kit::test]
fn honest_hud_and_language_legend_are_rendered(cx: &mut TestAppContext) {
    let services = scenario_services();
    services.set_files_meta(Meta {
        exact: false,
        stale: true,
        reasons: vec![
            CodeReason {
                code: "unresolved_refs".into(),
                message: "Unresolved references".into(),
                count: Some(6486),
            },
            CodeReason {
                code: "trait_dispatch".into(),
                message: "Trait dispatch is heuristic".into(),
                count: None,
            },
        ],
        truncated: true,
    });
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
        .read_with(cx, |root, _| {
            assert!(root.summary_line_for_test().contains("partial snapshot"));
        })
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

#[gpui_kit::test]
fn lua_graph_view_hook_runs_on_code_and_failure_shows_one_line(cx: &mut TestAppContext) {
    let services = scenario_services();
    let called = Arc::new(AtomicBool::new(false));
    let called_in = called.clone();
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

    let services = scenario_services();
    let bad_hook: crate::GraphView = Arc::new(|_: &GraphSnapshot| Err("lua hook exploded".into()));
    let handle = setup_root(cx, services, Some(bad_hook));
    switch(handle, cx, GraphSource::Code);
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.graph_error(), Some("lua hook exploded"));
            assert_eq!(root.graph_scene().nodes.len(), 4, "failed hook shows unfiltered graph");
            assert!(!root.graph_scene().nodes.iter().any(|n| n.label == "renamed-a"));
            assert_eq!(root.summary_line_for_test(), "lua hook exploded");
        })
        .unwrap();
}

#[gpui_kit::test]
fn absent_phantom_empty_repos_and_graph_error_show_status_cards_with_retry(cx: &mut TestAppContext) {
    // Absent Phantom.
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

    // Empty repository registry.
    let services = scenario_services();
    services.set_repos(Ok(vec![]));
    let handle = setup_root(cx, services, None);
    switch(handle, cx, GraphSource::Code);
    handle
        .read_with(cx, |root, _| {
            assert_eq!(root.summary_line_for_test(), EMPTY_REPOS_MESSAGE);
        })
        .unwrap();
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("graph-status-title").label(), Some("No repositories"));
        assert_eq!(window.find("graph-status-summary").label(), Some(EMPTY_REPOS_MESSAGE));
    });

    // code_graph failure with a working Refresh retry.
    let services = scenario_services();
    services.set_graph_error(Some("socket unavailable"));
    let handle = setup_root(cx, services.clone(), None);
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

#[gpui_kit::test]
fn code_node_click_and_enter_never_emit_open_note(cx: &mut TestAppContext) {
    let services = scenario_services();
    let workspace = workspace_with(cx, services.clone());
    workspace.update(cx, |this, window, cx| this.show_graph(None, window, cx)).unwrap();
    park(cx);
    workspace
        .update(cx, |this, window, cx| {
            let graph = this.graph.as_ref().unwrap();
            graph.update(cx, |root, cx| {
                root.switch_source(GraphSource::Code, window, cx);
            })
        })
        .unwrap();
    park(cx);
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
            assert_eq!(this.tabs[this.active].document.path, "fixture.md");
            assert!(this.graph_visible);
            let graph = this.graph.as_ref().unwrap();
            assert_eq!(graph.read(cx).code_state().focus.as_deref(), Some("src/b.go"));
        })
        .unwrap();

    // Tab selects a code node and Enter focuses it without emitting OpenNote.
    visual.update(|window, cx| {
        window.press("tab", cx);
        window.press("enter", cx);
    });
    park(cx);
    workspace
        .read_with(cx, |this, cx| {
            assert_eq!(this.tabs.len(), 1);
            assert_eq!(this.tabs[this.active].document.path, "fixture.md");
            assert!(this.graph_visible);
            let graph = this.graph.as_ref().unwrap();
            let focus = graph.read(cx).code_state().focus.clone();
            assert!(focus.is_some());
        })
        .unwrap();
    assert_eq!(services.preview_call_count(), 0, "code file focus never calls symbol preview");
}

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

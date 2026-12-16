use super::*;
use std::sync::Mutex;

#[derive(Clone)]
pub(super) struct Meta {
    pub(super) exact: bool,
    pub(super) stale: bool,
    pub(super) reasons: Vec<CodeReason>,
    pub(super) truncated: bool,
}

impl Default for Meta {
    fn default() -> Self {
        Self { exact: true, stale: false, reasons: Vec::new(), truncated: false }
    }
}

pub(super) struct CodeFixture {
    base: Fixture,
    pub(super) repos: Mutex<Result<Vec<CodeRepo>, String>>,
    pub(super) repos_calls: AtomicUsize,
    pub(super) graph_calls: Mutex<Vec<CodeGraphRequest>>,
    files_snapshot: Mutex<GraphSnapshot>,
    files_meta: Mutex<Meta>,
    symbols_snapshot: Mutex<GraphSnapshot>,
    symbols_meta: Mutex<Meta>,
    graph_error: Mutex<Option<String>>,
    pub(super) preview_calls: Mutex<Vec<(String, String)>>,
    preview_result: Mutex<Result<String, String>>,
    pub(super) notes_snapshot: Mutex<GraphSnapshot>,
    pub(super) notes_calls: AtomicUsize,
    pub(super) notes_preview_calls: AtomicUsize,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn default_repos() -> Vec<CodeRepo> {
    vec![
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
    ]
}

fn symbols_meta() -> Meta {
    Meta {
        exact: false,
        stale: false,
        reasons: vec![CodeReason {
            code: "truncated".into(),
            message: "Snapshot was capped".into(),
            count: Some(2000),
        }],
        truncated: true,
    }
}

pub(super) fn noisy_files_meta() -> Meta {
    Meta {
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
    }
}

impl CodeFixture {
    fn new() -> Self {
        Self {
            base: Fixture::new(false),
            repos: Mutex::new(Ok(default_repos())),
            repos_calls: AtomicUsize::new(0),
            graph_calls: Mutex::new(Vec::new()),
            files_snapshot: Mutex::new(files_snapshot()),
            files_meta: Mutex::new(Meta::default()),
            symbols_snapshot: Mutex::new(symbols_snapshot()),
            symbols_meta: Mutex::new(symbols_meta()),
            graph_error: Mutex::new(None),
            preview_calls: Mutex::new(Vec::new()),
            preview_result: Mutex::new(Ok("preview placeholder".into())),
            notes_snapshot: Mutex::new(notes_snapshot()),
            notes_calls: AtomicUsize::new(0),
            notes_preview_calls: AtomicUsize::new(0),
        }
    }

    pub(super) fn last_graph_request(&self) -> Option<CodeGraphRequest> {
        lock(&self.graph_calls).last().cloned()
    }

    pub(super) fn graph_request_count(&self) -> usize {
        lock(&self.graph_calls).len()
    }

    pub(super) fn preview_call_count(&self) -> usize {
        lock(&self.preview_calls).len()
    }

    pub(super) fn set_repos(&self, result: Result<Vec<CodeRepo>, String>) {
        *lock(&self.repos) = result;
    }

    pub(super) fn set_graph_error(&self, error: Option<&str>) {
        *lock(&self.graph_error) = error.map(str::to_owned);
    }

    pub(super) fn set_files_meta(&self, meta: Meta) {
        *lock(&self.files_meta) = meta;
    }

    pub(super) fn set_preview_result(&self, result: Result<String, String>) {
        *lock(&self.preview_result) = result;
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
        Ok(lock(&self.notes_snapshot).clone())
    }
    fn graph_preview(&self, p: &str) -> Result<String, String> {
        self.notes_preview_calls.fetch_add(1, Ordering::SeqCst);
        Ok(format!("Note preview: {p}"))
    }
    fn code_repos(&self) -> Result<Vec<CodeRepo>, String> {
        self.repos_calls.fetch_add(1, Ordering::SeqCst);
        lock(&self.repos).clone()
    }
    fn code_graph(&self, req: &CodeGraphRequest) -> Result<CodeGraphReply, String> {
        lock(&self.graph_calls).push(req.clone());
        if let Some(error) = lock(&self.graph_error).clone() {
            return Err(error);
        }
        let (mut snapshot, meta) = match req.granularity {
            CodeGranularity::Files => (lock(&self.files_snapshot).clone(), lock(&self.files_meta).clone()),
            CodeGranularity::Symbols => {
                (lock(&self.symbols_snapshot).clone(), lock(&self.symbols_meta).clone())
            }
        };
        snapshot.truncated = meta.truncated;
        Ok(CodeGraphReply { snapshot, exact: meta.exact, stale: meta.stale, reasons: meta.reasons })
    }
    fn code_preview(&self, repo: &str, symbol_id: &str) -> Result<String, String> {
        lock(&self.preview_calls).push((repo.to_owned(), symbol_id.to_owned()));
        let result = lock(&self.preview_result).clone();
        result.map(
            |text| if text == "preview placeholder" { format!("{repo} {symbol_id} preview") } else { text },
        )
    }
}

pub(super) fn gnode(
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

pub(super) fn gedge(src: &str, dst: &str, exact: Option<bool>) -> GraphEdge {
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

pub(super) fn files_snapshot() -> GraphSnapshot {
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

pub(super) fn symbols_snapshot() -> GraphSnapshot {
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

pub(super) fn notes_snapshot() -> GraphSnapshot {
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

pub(super) fn scenario_services() -> Arc<CodeFixture> {
    Arc::new(CodeFixture::new())
}

pub(super) fn note_labels(handle: WindowHandle<crate::window::Root>, cx: &mut TestAppContext) -> Vec<String> {
    handle
        .read_with(cx, |root, _| {
            let mut labels: Vec<String> =
                root.graph_scene().nodes.iter().map(|node| node.label.clone()).collect();
            labels.sort();
            labels
        })
        .unwrap_or_default()
}

pub(super) fn init_gpui(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::base::init(cx);
        gpui_omarchy::Theme::tokyo_night().apply(cx);
    });
}

/// # Panics
///
/// Panics when the test window fails to show.
pub(super) fn setup_root(
    cx: &mut TestAppContext,
    services: Arc<CodeFixture>,
    hook: Option<crate::GraphView>,
) -> WindowHandle<crate::window::Root> {
    init_gpui(cx);
    let vault = std::env::temp_dir().join("lapis-code-graph-test-vault");
    let handle =
        cx.add_window(move |_window, cx| crate::window::Root::new(vault, Some(services), None, hook, cx));
    assert!(handle.update(cx, |root, window, cx| root.show(None, window, cx)).is_ok(), "show test window");
    park(cx);
    handle
}

pub(super) fn park(cx: &mut TestAppContext) {
    for _ in 0..4 {
        cx.run_until_parked();
    }
}

/// # Panics
///
/// Panics when the test window rejects a source switch.
pub(super) fn switch(
    handle: WindowHandle<crate::window::Root>,
    cx: &mut TestAppContext,
    source: GraphSource,
) {
    assert!(
        handle.update(cx, |root, window, cx| root.switch_source(source, window, cx)).is_ok(),
        "switch source"
    );
    park(cx);
}

/// # Panics
///
/// Panics when the fixture note fails to open.
pub(super) fn workspace_with(
    cx: &mut TestAppContext,
    services: Arc<dyn WorkspaceServices>,
) -> WindowHandle<Workspace> {
    init_gpui(cx);
    cx.update(init_workspace);
    let handle = cx.add_window(move |w, cx| Workspace::new(services, w, cx));
    assert!(
        handle.update(cx, |this, w, cx| this.open_file("fixture.md".into(), w, cx)).is_ok(),
        "open fixture note"
    );
    park(cx);
    handle
}

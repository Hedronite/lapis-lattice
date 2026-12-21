//! Lapis desktop (N23–N26).
//!
//! * [`html`]: an HTML **renderer** — HTML text → a block/inline layout tree
//!   → plain text or draw list. Not a browser, not a webview, no JS, no CSS
//!   engine, no network. It exists so notes and captured pages render inside
//!   the app's own surface.
//! * [`scene`]: the graph-canvas **data** layer — nodes, edges, positions.
//!   [`scene::draw`] is the paint list the window consumes.
//! * [`sim`]: the 2D force tick (center, repel, link, distance) that lays out
//!   the whole-vault snapshot. The default canvas positions come from here;
//!   the hop rings in [`scene::build`] are a debug view.
//! * [`view`]: the camera (pan, zoom), hit testing, hover neighbourhoods and
//!   the paint list of rim-terminated strokes and discs.
//! * [`run`]: opens the GPUI window when built with the `gpui` feature, else
//!   returns [`DesktopError::NotBuilt`]. Window code lives in `window.rs`.

mod code_graph;
pub(crate) mod code_view;
pub mod file_tree;
pub mod glide;
pub mod graph_data;
pub mod graph_memory;
pub mod graph_style;
pub mod html;
pub use code_graph::{CodeGraphOverlay, PHANTOM_NOT_FOUND};
#[cfg(feature = "gpui")]
#[path = "terminal_view/mod.rs"]
mod g2terminal;
#[cfg(feature = "gpui")]
mod image_viewer;
pub mod live;
mod motion;
pub mod panes;
#[cfg(feature = "gpui")]
mod pdf_reader;
mod quadtree;
pub mod scene;
pub mod services;
pub mod session;
pub mod sim;
pub mod strokes;
mod terminal_shortcut;
#[cfg(feature = "gpui")]
mod theme;
pub mod view;
pub mod vim;

#[cfg(feature = "gpui")]
mod window;

#[cfg(feature = "gpui")]
mod workspace;

pub fn run_workspace(
    opts: Options,
    services: std::sync::Arc<dyn services::WorkspaceServices>,
) -> Result<(), DesktopError> {
    #[cfg(feature = "gpui")]
    {
        workspace::open(opts, services)
    }
    #[cfg(not(feature = "gpui"))]
    {
        let _ = (opts, services);
        Err(DesktopError::NotBuilt(NOT_BUILT.into()))
    }
}

use std::path::PathBuf;

use serde::Serialize;

/// What a graph_view hook asked the desktop to change. Plain Rust, so the
/// hook itself can live outside this crate: nothing here knows about Lua.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewEdits {
    /// Node ids to leave out of the drawing.
    pub hide: std::collections::BTreeSet<String>,
    /// Replacement display text, by node id.
    pub labels: std::collections::BTreeMap<String, String>,
}

/// The seam: the desktop asks, another crate answers. A hook gets the snapshot
/// and returns edits, or one line saying why not.
pub type GraphView =
    std::sync::Arc<dyn Fn(&lapis_lattice::GraphSnapshot) -> Result<ViewEdits, String> + Send + Sync>;

/// Ask the hook, and nothing else: the edits it returned, or the one line that
/// says why there are none. Whatever needs a different representation — a
/// snapshot for the global and local layouts, a scene for the rings — applies
/// these edits itself, so every layout asks the same question once per load.
pub fn view_edits(
    snap: &lapis_lattice::GraphSnapshot,
    hook: Option<&GraphView>,
) -> (ViewEdits, Option<String>) {
    let Some(hook) = hook else {
        return (ViewEdits::default(), None);
    };
    match hook(snap) {
        Ok(edits) => (edits, None),
        Err(line) => (ViewEdits::default(), Some(line)),
    }
}

/// The scene after a hook's edits: hidden nodes and every edge that touched
/// them are gone, indices are remapped so the rest of the scene stays valid,
/// and relabelled nodes carry the hook's text. This is the rings path, which
/// lays out an ego ring rather than a snapshot; the global and local paths use
/// [`edited`], and both are fed by the same [`crate::view_edits`] answer.
pub fn edit_scene(scene: &crate::scene::Scene, edits: &ViewEdits) -> crate::scene::Scene {
    let mut moved: Vec<Option<usize>> = vec![None; scene.nodes.len()];
    let mut nodes: Vec<crate::scene::Node> = Vec::new();
    for (i, n) in scene.nodes.iter().enumerate() {
        if edits.hide.contains(&n.id) {
            continue;
        }
        moved[i] = Some(nodes.len());
        let mut node = n.clone();
        if let Some(label) = edits.labels.get(&n.id) {
            node.label = label.clone();
        }
        nodes.push(node);
    }
    let edges = scene
        .edges
        .iter()
        .filter_map(|e| {
            let (from, to) = (moved.get(e.from).copied().flatten()?, moved.get(e.to).copied().flatten()?);
            Some(crate::scene::Edge { from, to, ..e.clone() })
        })
        .collect();
    crate::scene::Scene { nodes, edges, truncated: scene.truncated }
}

/// Apply a hook to `snap`. An `Err` leaves the graph exactly as it was and
/// returns the one line to show: a plugin failure never breaks the graph.
pub fn viewed(
    snap: &lapis_lattice::GraphSnapshot,
    hook: Option<&GraphView>,
) -> (lapis_lattice::GraphSnapshot, Option<String>) {
    let (edits, line) = view_edits(snap, hook);
    (graph_data::edited(snap, &edits), line)
}

/// One graph load. The hook runs on the raw snapshot, never on its own output:
/// the caller caches `raw` and builds the drawing from `drawn`. A hook that
/// fails or is removed therefore shows the unfiltered graph on the next load,
/// and a label a hook appends is appended once, not once per reload.
pub fn load_view(
    raw: std::sync::Arc<lapis_lattice::GraphSnapshot>,
    hook: Option<&GraphView>,
) -> (std::sync::Arc<lapis_lattice::GraphSnapshot>, lapis_lattice::GraphSnapshot, ViewEdits, Option<String>) {
    let (edits, line) = view_edits(&raw, hook);
    let drawn = graph_data::edited(&raw, &edits);
    (raw, drawn, edits, line)
}

#[derive(Clone)]
pub struct Options {
    pub vault_root: PathBuf,
    pub lattice_url: String,
    /// The active note (`--path`). It marks a seed and gives local mode
    /// somewhere to start; it does **not** scope the graph. With or without
    /// it, the window opens on the whole indexed vault.
    pub seed: Option<String>,
    pub title: String,
    /// Phantom binary for the code graph. `None` is an empty overlay and the
    /// line [`PHANTOM_NOT_FOUND`], and does not start a process. `Some` is
    /// not executed here.
    pub phantom_binary: Option<PathBuf>,
    /// Display lines the parser already capped. Drawn as text. Not opened.
    pub phantom_rows: Vec<String>,
    /// The parser dropped further values, or marked the reply truncated.
    pub phantom_truncated: bool,
    /// The optional `graph_view` hook. `None` is the graph as it is today.
    pub graph_view: Option<GraphView>,
}

impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field("vault_root", &self.vault_root)
            .field("lattice_url", &self.lattice_url)
            .field("seed", &self.seed)
            .field("title", &self.title)
            .field("phantom_binary", &self.phantom_binary)
            .field("phantom_rows", &self.phantom_rows.len())
            .field("phantom_truncated", &self.phantom_truncated)
            .field("graph_view", &self.graph_view.is_some())
            .finish()
    }
}

#[derive(Debug)]
pub enum DesktopError {
    /// The binary was built without the `desktop` feature.
    NotBuilt(String),
    Runtime(String),
}

impl std::fmt::Display for DesktopError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DesktopError::NotBuilt(m) | DesktopError::Runtime(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for DesktopError {}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Preflight {
    pub gpui_available: bool,
    pub seed: Option<String>,
}

/// What `lapis desktop --check` reports.
pub fn preflight(opts: &Options) -> Preflight {
    Preflight { gpui_available: cfg!(feature = "gpui"), seed: opts.seed.clone() }
}

pub const NOT_BUILT: &str = "lapis desktop: this binary was built without the `desktop` feature \
(GPUI). Rebuild with `--features desktop`, or use `lapis tui`.";

#[cfg(not(feature = "gpui"))]
pub fn run(_opts: Options) -> Result<(), DesktopError> {
    Err(DesktopError::NotBuilt(NOT_BUILT.into()))
}

#[cfg(feature = "gpui")]
pub fn run(opts: Options) -> Result<(), DesktopError> {
    window::open(opts)
}

/// GPUI reports a frame it could not render, or a window it could not open,
/// through `log`, and nothing prints it unless a logger is installed. A board
/// that silently kept its last frame is how a too-large graph went unnoticed,
/// so warnings and errors go to stderr.
#[cfg(feature = "gpui")]
pub(crate) fn log_to_stderr() {
    struct Stderr;
    impl log::Log for Stderr {
        fn enabled(&self, meta: &log::Metadata) -> bool {
            meta.level() <= log::Level::Warn
        }
        fn log(&self, record: &log::Record) {
            if self.enabled(record.metadata()) {
                // A dependency's message can carry local paths; the home folder
                // shows as `~`, so a pasted log does not name the user's machine.
                let text = record.args().to_string();
                let text = match std::env::var("HOME") {
                    Ok(home) if home.len() > 1 => text.replace(&home, "~"),
                    _ => text,
                };
                eprintln!("lapis desktop: {} {}: {text}", record.level(), record.target());
            }
        }
        fn flush(&self) {}
    }
    static STDERR: Stderr = Stderr;
    if log::set_logger(&STDERR).is_ok() {
        log::set_max_level(log::LevelFilter::Warn);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_built_is_a_clear_error() {
        let o = Options {
            vault_root: std::env::temp_dir(),
            lattice_url: "http://127.0.0.1:8080".into(),
            seed: None,
            title: "t".into(),
            phantom_binary: None,
            phantom_rows: Vec::new(),
            phantom_truncated: false,
            graph_view: None,
        };
        let p = preflight(&o);
        assert_eq!(p.gpui_available, cfg!(feature = "gpui"));
        assert!(p.seed.is_none());
        if !cfg!(feature = "gpui") {
            match run(o) {
                Err(DesktopError::NotBuilt(m)) => assert!(m.contains("--features desktop")),
                other => panic!("expected NotBuilt, got {other:?}"),
            }
        }
    }

    #[test]
    fn window_paints_shipped_draw_on_gpui_omarchy() {
        let src = [
            include_str!("window.rs"),
            include_str!("window/lifecycle.rs"),
            include_str!("window/board.rs"),
            include_str!("window/render.rs"),
        ]
        .concat();
        assert!(src.contains("key_action, paint"), "window consumes the view paint list");
        assert!(src.contains("gpui_omarchy::init"), "window is gpui-omarchy, not Zed-gpui");
        assert!(src.contains("Prim::Stroke"), "edges are strokes, not dot runs");
        assert!(src.contains("push_triangle"), "hairlines are geometry, not dotted quads");
        assert!(src.contains("fn dashes"), "a dangling link is drawn dashed");
        assert!(src.contains("on_scroll_wheel"), "wheel zooms");
        assert!(src.contains("on_key_down"), "+/- zoom and arrows pan");
        assert!(src.contains("pan_by"), "drag on empty space pans the camera");
        assert!(src.contains("open_note"), "a short press still opens the note");
        assert!(src.contains("self.pins.insert"), "a dragged node pins where it is dropped");
        assert!(src.contains("f-unpin"), "pins can be released");
        assert!(src.contains("highlight"), "hover lights the neighbourhood");
        assert!(src.contains("show_dangling"), "dangling filter");
        assert!(src.contains("f-domain"), "domain filter");
        assert!(src.contains("graph_snapshot()"), "default layout is the whole-vault snapshot");
        assert!(src.contains("layout: Layout::Global"), "global is the opening mode, not an ego ring");
        assert!(src.contains("graph_data::within"), "local mode cuts the same snapshot");
        assert!(src.contains("f-layout") && src.contains("f-depth"), "layout and depth are reachable");
        assert!(src.contains("f-existing"), "existing-only filter");
        assert!(src.contains("f-orphans"), "orphans toggle");
        assert!(src.contains("f-query"), "query filter");
        assert!(src.contains("f-group") && src.contains("group_hsla"), "groups recolour by query");
        assert!(src.contains("request_animation_frame"), "the sim keeps running after the first frame");
        assert!(src.contains("LAPIS_GRAPH_DEBUG"), "the fps overlay is measurable, not a feeling");
        assert!(src.contains("camera.fit"), "reset frames the whole graph");
        assert!(src.contains("theme.background"), "the void is the Omarchy background");
        assert!(src.contains("f-theme"), "the live theme name is on screen");
        // A label is drawn in exactly the box the placer reserved for it.
        assert!(src.contains("view::label_width_px"), "the drawn width is the reserved width");
        assert!(src.contains("line_height(px(LABEL_H))"), "the line box is pinned, not gpui's default");
        assert!(src.contains("overflow_hidden"), "a label cannot grow past its box");
        assert!(src.contains("view::label_box"), "the debug overlay draws the reserved boxes");
        assert!(src.contains("is_running()"), "a pointer event does not book a second render");
        assert!(src.contains("FRAME_BUDGET_MS"), "a late frame skips physics rather than compounding");
        assert!(src.contains("board_px"), "the board reports its real size back to the camera");
        assert!(src.contains(".w_full()"), "the board fills the window, so no node is laid out off it");
        // Every colour on the board comes from the live Omarchy palette, so a
        // theme swap restyles the graph with no restart. The only literal is a
        // group's opt-in hex.
        for role in ["theme.border", "theme.foreground", "theme.accent", "theme.danger"] {
            assert!(src.contains(role), "{role} is read from cx.omarchy()");
        }
        // The needle is assembled at runtime so this assertion does not match
        // itself in the source it is reading.
        let literal_colour = format!("gpui{}rgb(", "_kit::");
        assert_eq!(
            src.matches(literal_colour.as_str()).count(),
            1,
            "the only literal colour in the window is a group's opt-in hex"
        );
        // The chrome's mode string comes from `Layout`, whose global variant
        // reads "global". Nothing in the default view can say hop-2 unless the
        // operator has cycled to the rings debug layout.
        assert!(src.contains("Layout::Global => \"global\""), "the default chrome says global");
        // Local mode puts its depth on a chip of its own, beside the layout.
        assert!(src.contains("format!(\"Depth {}\""), "local mode shows its depth");
        assert!(src.contains("if self.layout == Layout::Local"), "the depth chip belongs to local mode");
        let toml = include_str!("../Cargo.toml");
        assert!(toml.contains("gpui-omarchy"));
        assert!(!toml.contains("gpui = \"0.2"));
    }
}

#[cfg(test)]
mod view_tests {
    use crate::graph_data::edited;
    use crate::{Options, ViewEdits, viewed};
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    fn node(id: &str) -> lapis_lattice::GraphNode {
        lapis_lattice::GraphNode {
            id: id.into(),
            path: Some(format!("{id}.md")),
            title: id.to_uppercase(),
            domain: None,
            kind: Some("file".into()),
            degree: 1,
            dangling: false,
            x: None,
            y: None,
            lang: None,
            rank: None,
        }
    }

    fn edge(src: &str, dst: &str) -> lapis_lattice::GraphEdge {
        lapis_lattice::GraphEdge {
            src: src.into(),
            dst: dst.into(),
            dst_raw: None,
            resolved: true,
            exact: None,
            confidence: None,
            reasons: None,
            weight: None,
        }
    }

    fn with_x() -> lapis_lattice::GraphSnapshot {
        let mut snap = snapshot();
        let mut x = snap.nodes[0].clone();
        x.id = "x".into();
        x.path = Some("x.md".into());
        x.title = "X".into();
        snap.nodes.push(x);
        snap
    }

    fn snapshot() -> lapis_lattice::GraphSnapshot {
        lapis_lattice::GraphSnapshot {
            generated_at: "2026-12-01T00:00:00Z".into(),
            vault: "v".into(),
            truncated: false,
            nodes: vec![node("a"), node("b"), node("c")],
            edges: vec![edge("a", "b"), edge("b", "c")],
        }
    }

    #[test]
    fn a_hidden_node_takes_its_edges_with_it() {
        let snap = snapshot();
        let edits =
            ViewEdits { hide: ["b".to_string()].into_iter().collect::<BTreeSet<_>>(), ..Default::default() };
        let out = edited(&snap, &edits);
        assert_eq!(out.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        assert!(out.edges.is_empty(), "every edge that touched b is gone: {:?}", out.edges);
        assert_eq!(snap.nodes.len(), 3, "the snapshot is a copy's source and keeps its nodes");
    }

    #[test]
    fn labels_replace_titles() {
        let snap = snapshot();
        let edits = ViewEdits {
            labels: [("a".to_string(), "Alpha".to_string())].into_iter().collect::<BTreeMap<_, _>>(),
            ..Default::default()
        };
        let out = edited(&snap, &edits);
        assert_eq!(out.nodes[0].title, "Alpha");
        assert_eq!(snap.nodes[0].title, "A", "the original keeps its title");
    }

    #[test]
    fn a_hook_failure_draws_the_graph_unchanged_with_one_line() {
        let snap = snapshot();
        let hook: crate::GraphView =
            Arc::new(|_: &lapis_lattice::GraphSnapshot| Err("demo: kaboom".to_string()));
        let (out, line) = viewed(&snap, Some(&hook));
        assert_eq!(out, snap, "the graph is unfiltered");
        let line = line.expect("one line");
        assert_eq!(line.lines().count(), 1);
        assert!(line.contains("demo"), "{line}");
    }

    #[test]
    fn the_options_debug_shows_the_hook_without_running_it() {
        let mut opts = Options {
            vault_root: std::path::PathBuf::from("/v"),
            lattice_url: "http://127.0.0.1:8080".into(),
            seed: None,
            title: "t".into(),
            phantom_binary: None,
            phantom_rows: vec!["one".into(), "two".into()],
            phantom_truncated: false,
            graph_view: None,
        };
        let none = format!("{opts:?}");
        assert!(none.contains("graph_view: false"), "{none}");
        assert!(none.contains("phantom_rows: 2"), "{none}");
        opts.graph_view = Some(Arc::new(|_: &lapis_lattice::GraphSnapshot| Ok(ViewEdits::default())));
        let some = format!("{opts:?}");
        assert!(some.contains("graph_view: true"), "{some}");
    }

    #[test]
    fn a_hook_that_stops_between_loads_shows_the_unfiltered_graph() {
        // Load one: hook A hides x. Load two: hook A fails. The cache holds the
        // raw snapshot, so load two sees x again, plus the one line.
        let raw = std::sync::Arc::new(with_x());
        let hide: crate::GraphView = Arc::new(|_: &lapis_lattice::GraphSnapshot| {
            Ok(ViewEdits { hide: ["x".to_string()].into_iter().collect(), ..Default::default() })
        });
        let (cached, drawn, _edits, line) = crate::load_view(raw.clone(), Some(&hide));
        assert!(drawn.nodes.iter().all(|n| n.id != "x"), "x is hidden on the first load");
        assert_eq!(cached.nodes.len(), raw.nodes.len(), "the cache keeps every node");
        assert!(line.is_none());

        let failing: crate::GraphView =
            Arc::new(|_: &lapis_lattice::GraphSnapshot| Err("demo: kaboom".into()));
        let (_cached, drawn, _edits, line) = crate::load_view(cached, Some(&failing));
        assert!(
            drawn.nodes.iter().any(|n| n.id == "x"),
            "x is back, not the previous filter: {:?}",
            drawn.nodes
        );
        let line = line.expect("one line for the failure");
        assert_eq!(line.lines().count(), 1, "{line}");
    }

    #[test]
    fn a_label_appending_hook_appends_once_per_load_not_once_per_reload() {
        let raw = std::sync::Arc::new(snapshot());
        let star: crate::GraphView = Arc::new(|snap: &lapis_lattice::GraphSnapshot| {
            Ok(ViewEdits {
                labels: snap.nodes.iter().map(|n| (n.id.clone(), format!("{}*", n.title))).collect(),
                ..Default::default()
            })
        });
        let (cached, drawn, _edits, _line) = crate::load_view(raw, Some(&star));
        assert_eq!(drawn.nodes[0].title, "A*");
        let (_cached, drawn, _edits, _line) = crate::load_view(cached, Some(&star));
        assert_eq!(drawn.nodes[0].title, "A*", "the second load labels the raw title, not A**");
    }

    #[test]
    fn a_hidden_node_is_absent_from_a_ring_scene_and_a_label_applies_there() {
        // The rings layout lays out a scene rather than a snapshot; the same
        // edits must drop the node, its edges and the index shift with it.
        use crate::scene::{Edge, Node, Scene};
        let node = |id: &str| Node {
            id: id.into(),
            label: id.to_uppercase(),
            depth: 1,
            x: 0.,
            y: 0.,
            degree: 1,
            dangling: false,
            is_seed: false,
            kind: None,
            lang: None,
        };
        let scene = Scene {
            nodes: vec![node("a"), node("b"), node("c")],
            edges: vec![
                Edge { from: 0, to: 1, dir: "out".into(), exact: None },
                Edge { from: 1, to: 2, dir: "out".into(), exact: None },
            ],
            truncated: false,
        };
        let edits = ViewEdits {
            hide: ["b".to_string()].into_iter().collect(),
            labels: [("c".to_string(), "Gamma".to_string())].into_iter().collect(),
        };
        let out = crate::edit_scene(&scene, &edits);
        assert_eq!(out.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        assert!(out.edges.is_empty(), "both edges touched b: {:?}", out.edges);
        assert_eq!(out.nodes[1].label, "Gamma");
        assert_eq!(scene.nodes[1].label, "B", "the source scene keeps its label");
        // The one edge a, c would need if it existed is remapped, not left stale.
        let kept = Scene {
            nodes: scene.nodes.clone(),
            edges: vec![Edge { from: 0, to: 2, dir: "out".into(), exact: None }],
            truncated: false,
        };
        let out = crate::edit_scene(&kept, &edits);
        assert_eq!((out.edges[0].from, out.edges[0].to), (0, 1), "indices follow the nodes");
    }

    #[test]
    fn a_kept_edge_keeps_both_its_endpoints_after_a_node_before_them_is_hidden() {
        // The hidden node comes first, so every kept edge shifts down by one:
        // dropping `from` from the remap leaves it pointing at the wrong node
        // (or past the end), which the id pair catches and a bare index does not.
        use crate::scene::{Edge, Node, Scene};
        let node = |id: &str| Node {
            id: id.into(),
            label: id.to_uppercase(),
            depth: 1,
            x: 0.,
            y: 0.,
            degree: 1,
            dangling: false,
            is_seed: false,
            kind: None,
            lang: None,
        };
        let scene = Scene {
            nodes: vec![node("x"), node("a"), node("b"), node("c")],
            edges: vec![
                Edge { from: 1, to: 2, dir: "out".into(), exact: None },
                Edge { from: 2, to: 3, dir: "out".into(), exact: None },
            ],
            truncated: false,
        };
        let edits = ViewEdits { hide: ["x".to_string()].into_iter().collect(), ..Default::default() };
        let out = crate::edit_scene(&scene, &edits);
        assert_eq!(out.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["a", "b", "c"]);
        let mut pairs: Vec<(String, String)> = out
            .edges
            .iter()
            .map(|e| {
                assert!(e.from < out.nodes.len(), "from {} is inside {} nodes", e.from, out.nodes.len());
                assert!(e.to < out.nodes.len(), "to {} is inside {} nodes", e.to, out.nodes.len());
                (out.nodes[e.from].id.clone(), out.nodes[e.to].id.clone())
            })
            .collect();
        pairs.sort();
        assert_eq!(
            pairs,
            vec![("a".to_string(), "b".to_string()), ("b".to_string(), "c".to_string())],
            "each kept edge still points at the pair it started with"
        );
    }

    #[test]
    fn no_hook_is_the_snapshot_itself() {
        let snap = snapshot();
        let (out, line) = viewed(&snap, None);
        assert_eq!(out, snap);
        assert!(line.is_none());
        let hook: crate::GraphView = Arc::new(|_: &lapis_lattice::GraphSnapshot| Ok(ViewEdits::default()));
        let (out, line) = viewed(&snap, Some(&hook));
        assert_eq!(out, snap, "an empty edit set is the same graph");
        assert!(line.is_none());
    }
}

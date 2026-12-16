use super::*;
use crate::scene::Node;

fn repo(key: &str, stale: bool) -> CodeRepo {
    CodeRepo {
        key: key.into(),
        name: format!("name-{key}"),
        lang: "rust".into(),
        files: 2,
        symbols: 3,
        stale,
    }
}

fn gnode(id: &str, path: &str, kind: &str, lang: &str) -> GraphNode {
    GraphNode {
        id: id.into(),
        path: Some(path.into()),
        title: id.into(),
        domain: None,
        kind: Some(kind.into()),
        degree: 1,
        dangling: false,
        x: None,
        y: None,
        lang: Some(lang.into()),
        rank: Some(0.42),
    }
}

fn gedge(src: &str, dst: &str, exact: Option<bool>) -> lapis_lattice::GraphEdge {
    lapis_lattice::GraphEdge {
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

fn snapshot() -> GraphSnapshot {
    GraphSnapshot {
        generated_at: "now".into(),
        vault: "demo-rust-01234567".into(),
        truncated: false,
        nodes: vec![
            gnode("src/a.rs::A", "src/a.rs", "fn", "rust"),
            gnode("src/a.rs::B", "src/a.rs", "fn", "rust"),
            gnode("src/b.rs::C", "src/b.rs", "fn", "rust"),
            gnode("src/c.rs::D", "src/c.rs", "fn", "rust"),
        ],
        edges: vec![
            gedge("src/a.rs::A", "src/b.rs::C", Some(true)),
            gedge("src/b.rs::C", "src/c.rs::D", Some(false)),
            gedge("src/a.rs::B", "src/a.rs::A", Some(true)),
        ],
    }
}

/// # Panics
///
/// Panics when assertions fail.
#[test]
fn source_defaults_notes_and_toggles() {
    assert_eq!(GraphSource::default(), GraphSource::Notes);
    assert_eq!(GraphSource::Notes.toggled(), GraphSource::Code);
    assert_eq!(GraphSource::Code.toggled(), GraphSource::Notes);
}

/// # Panics
///
/// Panics when assertions fail.
#[test]
fn state_selection_and_cycling_isolate_focus() {
    let mut state = CodeState::default();
    assert_eq!(state.granularity, CodeGranularity::Files);
    assert_eq!(state.depth, 2);
    assert!(state.truth.exact);
    assert!(state.active_repo().is_none());
    assert!(!cycle_repo(&mut state), "no repositories is a no-op");
    assert!(!select_repo(&mut state, 3), "out-of-range repo is rejected");
    state.repos = vec![repo("demo-rust-01234567", false), repo("demo-ts-89abcdef", true)];
    assert!(select_repo(&mut state, 1));
    assert_eq!(state.active, Some(1));
    assert_eq!(state.active_repo().unwrap().key, "demo-ts-89abcdef");
    state.focus = Some("x".into());
    state.drilldown_file = Some("x".into());
    state.drilldown_capped = true;
    assert!(cycle_repo(&mut state));
    assert_eq!(state.active, Some(0));
    assert_eq!(state.granularity, CodeGranularity::Files);
    assert!(state.focus.is_none() && state.drilldown_file.is_none() && !state.drilldown_capped);
    assert!(cycle_repo(&mut state));
    assert_eq!(state.active, Some(1), "cycle wraps");
}

/// # Panics
///
/// Panics when assertions fail.
#[test]
fn granularity_focus_depth_clear_and_inspect_transitions() {
    let mut state = CodeState::default();
    let file = gnode("src/a.rs", "src/a.rs", "file", "rust");
    let symbol = gnode("src/a.rs::A", "src/a.rs", "fn", "rust");
    state.focus = Some("old".into());
    let toggled = toggle_granularity(&mut state);
    assert_eq!(toggled, CodeGranularity::Symbols);
    assert!(state.focus.is_none());
    assert!(inspect_symbols(&mut state).is_none(), "symbols mode cannot inspect symbols");
    assert_eq!(toggle_granularity(&mut state), CodeGranularity::Files);
    focus_node(&mut state, &file);
    assert_eq!(state.focus.as_deref(), Some("src/a.rs"));
    assert_eq!(inspect_symbols(&mut state).as_deref(), Some("src/a.rs"));
    assert_eq!(state.granularity, CodeGranularity::Symbols);
    assert_eq!(state.drilldown_file.as_deref(), Some("src/a.rs"));
    assert!(state.focus.is_none());
    focus_node(&mut state, &symbol);
    assert_eq!(state.focus.as_deref(), Some("src/a.rs::A"));
    assert!(state.drilldown_file.is_none());
    state.depth = 0;
    assert_eq!(cycle_depth(&mut state), 1);
    state.depth = 2;
    assert_eq!(cycle_depth(&mut state), 3);
    assert_eq!(state.depth, 3);
    state.depth = 5;
    assert_eq!(cycle_depth(&mut state), 1);
    assert_eq!(next_depth(3), 4);
    assert_eq!(clamp_depth(0), 1);
    assert_eq!(clamp_depth(99), 5);
    clear_focus(&mut state);
    assert!(state.focus.is_none() && state.drilldown_file.is_none());
    let mut no_path = symbol.clone();
    no_path.path = None;
    state.granularity = CodeGranularity::Files;
    focus_node(&mut state, &no_path);
    assert_eq!(state.focus.as_deref(), Some("src/a.rs::A"), "file focus falls back to id");
}

/// # Panics
///
/// Panics when assertions fail.
#[test]
fn request_builder_covers_repo_granularity_drilldown_and_clear() {
    let mut state = CodeState::default();
    assert!(request_for(&state).is_none());
    state.repos = vec![repo("demo-rust-01234567", false)];
    state.active = Some(0);
    let files = request_for(&state).unwrap();
    assert_eq!(files.repo, "demo-rust-01234567");
    assert_eq!(files.granularity, CodeGranularity::Files);
    assert_eq!(files.focus, None);
    assert_eq!(files.depth, Some(2));
    assert_eq!(files.max_nodes, 2000);
    state.focus = Some("src/a.rs".into());
    let focused = request_for(&state).unwrap();
    assert_eq!(focused.focus.as_deref(), Some("src/a.rs"));
    state.depth = 9;
    assert_eq!(request_for(&state).unwrap().depth, Some(5));
    assert_eq!(inspect_symbols(&mut state).as_deref(), Some("src/a.rs"));
    let drill = request_for(&state).unwrap();
    assert_eq!(drill.granularity, CodeGranularity::Symbols);
    assert_eq!(drill.focus, None, "B2 drill-down fetches unfiltered symbols");
    assert_eq!(drill.max_nodes, 2000);
    state.drilldown_file = None;
    state.focus = Some("src/a.rs::A".into());
    let symbol = request_for(&state).unwrap();
    assert_eq!(symbol.granularity, CodeGranularity::Symbols);
    assert_eq!(symbol.focus.as_deref(), Some("src/a.rs::A"));
    state.depth = 5;
    clear_focus(&mut state);
    assert_eq!(request_for(&state).unwrap().focus, None);
    assert_eq!(request_for(&state).unwrap().depth, Some(2), "clear focus resets depth");
    state.depth = 0;
    assert_eq!(request_for(&state).unwrap().depth, Some(1));
}

/// # Panics
///
/// Panics when assertions fail.
#[test]
fn b2_drilldown_keeps_file_symbols_neighbours_and_edges() {
    let roomy = snapshot();
    let filtered = drilldown_snapshot(&roomy, "src/a.rs");
    assert_eq!(
        filtered.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["src/a.rs::A", "src/a.rs::B", "src/b.rs::C"],
        "D is two hops away"
    );
    assert_eq!(filtered.edges.len(), 2);
    assert!(filtered.edges.iter().any(|e| e.src == "src/a.rs::B" && e.dst == "src/a.rs::A"));
    assert!(!filtered.edges.iter().any(|e| e.dst == "src/c.rs::D"));
    assert_eq!(filtered.vault, roomy.vault);
    assert_eq!(filtered.generated_at, roomy.generated_at);
    let empty = drilldown_snapshot(&roomy, "src/none.rs");
    assert!(empty.nodes.is_empty() && empty.edges.is_empty());
}

/// # Panics
///
/// Panics when assertions fail.
#[test]
fn capped_detection_and_reply_take_cover_truncation() {
    let reasons = vec![CodeReason { code: "truncated".into(), message: "cap".into(), count: None }];
    assert!(snapshot_capped(true, true, &[]));
    assert!(snapshot_capped(false, false, &reasons));
    assert!(!snapshot_capped(false, false, &[]));
    assert!(!snapshot_capped(false, true, &reasons));
    let mut state = CodeState::default();
    let reply = CodeGraphReply {
        snapshot: snapshot(),
        exact: false,
        stale: true,
        reasons: vec![CodeReason {
            code: "unresolved_refs".into(),
            message: "Unresolved references".into(),
            count: Some(7),
        }],
    };
    let out = take_reply(&mut state, reply);
    assert_eq!(out.nodes.len(), 4);
    assert!(!state.truth.exact && state.truth.stale && !state.truth.truncated && state.reasons.len() == 1);
    assert!(!state.drilldown_capped);
    let mut meta = CodeState::default();
    record_reply(
        &mut meta,
        &CodeGraphReply { snapshot: snapshot(), exact: false, stale: true, reasons: vec![] },
    );
    assert!(!meta.truth.exact && meta.truth.stale && !meta.drilldown_capped);
    let mut uncapped_drill = CodeState { drilldown_file: Some("src/a.rs".into()), ..CodeState::default() };
    record_reply(
        &mut uncapped_drill,
        &CodeGraphReply { snapshot: snapshot(), exact: true, stale: false, reasons: vec![] },
    );
    assert!(!uncapped_drill.drilldown_capped, "uncapped drill-down stays uncapped");
    state.drilldown_file = Some("src/a.rs".into());
    let mut truncated = snapshot();
    truncated.truncated = true;
    let reply = CodeGraphReply { snapshot: truncated, exact: false, stale: false, reasons: vec![] };
    let out = take_reply(&mut state, reply);
    assert_eq!(out.nodes.len(), 3);
    assert!(state.drilldown_capped && state.truth.truncated);
    assert!(!state.truth.stale);
}

/// # Panics
///
/// Panics when assertions fail.
#[test]
fn local_file_preview_uses_node_and_incident_edges_only() {
    let snap = snapshot();
    let preview = file_preview(&snap, "src/a.rs::A");
    assert!(preview.contains("src/a.rs::A\n"), "{preview}");
    assert!(preview.contains("path: src/a.rs"), "{preview}");
    assert!(preview.contains("lang: rust"), "{preview}");
    assert!(preview.contains("kind: fn"), "{preview}");
    assert!(preview.contains("degree: 1"), "{preview}");
    assert!(preview.contains("rank: 0.4200"), "{preview}");
    assert!(preview.contains("links: 1 incoming, 1 outgoing"), "{preview}");
    assert!(preview.contains("connected: src/a.rs, src/b.rs"), "{preview}");
    let mut empty = snapshot();
    empty.edges.clear();
    if let Some(node) = empty.nodes.first_mut() {
        node.rank = None;
        node.lang = None;
        node.kind = None;
        node.path = None;
    }
    let bare = file_preview(&empty, "src/a.rs::A");
    assert!(bare.contains("path: src/a.rs::A"), "{bare}");
    assert!(bare.contains("lang: unknown"), "{bare}");
    assert!(bare.contains("kind: file"), "{bare}");
    assert!(bare.contains("rank: n/a"), "{bare}");
    assert!(bare.contains("connected: none"), "{bare}");
    assert_eq!(file_preview(&empty, "missing"), "File is not in the current snapshot");
    assert!(is_file_node(&gnode("f", "f", "file", "rust")));
    assert!(is_file_node(&gnode("m", "m", "module", "rust")));
    assert!(is_file_node(&gnode("p", "p", "package", "rust")));
    assert!(!is_file_node(&gnode("s", "s", "fn", "rust")));
}

/// # Panics
///
/// Panics when assertions fail.
#[test]
fn legend_lists_present_languages_in_fixed_order() {
    let mut scene = Scene::default();
    let node = |lang: Option<&str>| Node {
        id: "n".into(),
        label: "n".into(),
        depth: 0,
        x: 0.,
        y: 0.,
        degree: 0,
        dangling: false,
        is_seed: false,
        kind: Some("file".into()),
        lang: lang.map(str::to_string),
    };
    scene.nodes.push(node(Some("ts")));
    scene.nodes.push(node(Some("rust")));
    scene.nodes.push(node(Some("python")));
    scene.nodes.push(node(None));
    assert_eq!(legend_languages(&scene), [CodeLang::Rust, CodeLang::TypeScript, CodeLang::Other]);
    assert_eq!(code_lang_label(CodeLang::Rust), "Rust");
    assert_eq!(code_lang_label(CodeLang::Go), "Go");
    assert_eq!(code_lang_label(CodeLang::TypeScript), "TypeScript");
    assert_eq!(code_lang_label(CodeLang::Other), "Other");
    assert_eq!(DASHED_LEGEND, "Dashed = inexact / heuristic link");
    let mut go_only = Scene::default();
    go_only.nodes.push(node(Some("go")));
    assert_eq!(legend_languages(&go_only), [CodeLang::Go]);
    assert!(legend_languages(&Scene::default()).is_empty());
}

/// # Panics
///
/// Panics when the HUD omits staleness or inexactness.
#[test]
fn hud_reports_stale_inexact_reasons_truncation_and_banner() {
    let mut state =
        CodeState { repos: vec![repo("demo-ts-89abcdef", true)], active: Some(0), ..CodeState::default() };
    let hud = code_hud(&state);
    assert!(hud.stale, "repository staleness is surfaced");
    assert!(!hud.inexact && !hud.truncated);
    assert!(hud.reasons.is_empty() && hud.line() == "stale");
    state.truth.stale = false;
    state.truth.exact = false;
    state.reasons = vec![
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
    ];
    state.truth.truncated = true;
    state.drilldown_file = Some("src/a.rs".into());
    state.drilldown_capped = true;
    let hud = code_hud(&state);
    assert!(hud.stale && hud.inexact && hud.truncated);
    assert_eq!(hud.reasons, ["Unresolved references (6486)", "Trait dispatch is heuristic"]);
    assert_eq!(hud.truncation_notice.as_deref(), Some(CAPPED_NOTICE));
    assert_eq!(
        hud.drilldown_banner.as_deref(),
        Some("Showing symbols in src/a.rs from a 2,000-node capped snapshot — some symbols may be omitted")
    );
    let line = hud.line();
    assert!(line.contains("stale") && line.contains("inexact"), "{line}");
    assert!(line.contains("Unresolved references (6486)"), "{line}");
    assert!(line.contains("truncated"), "{line}");
    assert!(line.contains("some symbols may be omitted"), "{line}");
}

/// # Panics
///
/// Panics when capped drill-down truth or reason formatting drifts.
#[test]
fn hud_caps_banner_reason_lines_and_truncation_notice() {
    let mut state =
        CodeState { repos: vec![repo("demo-ts-89abcdef", true)], active: Some(0), ..CodeState::default() };
    if let Some(repo) = state.repos.first_mut() {
        repo.stale = false;
    }
    state.truth.stale = true;
    let reply_stale = code_hud(&state);
    assert!(reply_stale.stale);
    assert!(reply_stale.truncation_notice.is_none() && reply_stale.drilldown_banner.is_none());
    assert!(!reply_stale.truncated);
    state.drilldown_file = None;
    state.drilldown_capped = true;
    assert!(code_hud(&state).truncated, "capped drill-down is surfaced even without raw truncation");
    assert_eq!(reason_line(&CodeReason { code: "x".into(), message: "short".into(), count: None }), "short");
    assert_eq!(
        reason_line(&CodeReason { code: "x".into(), message: "short".into(), count: Some(2) }),
        "short (2)"
    );
    assert_eq!(
        drilldown_banner("web/app.ts"),
        "Showing symbols in web/app.ts from a 2,000-node capped snapshot — some symbols may be omitted"
    );
}

/// # Panics
///
/// Panics when assertions fail.
#[test]
fn status_messages_cover_phantom_empty_and_graph_errors() {
    let mut state = CodeState::default();
    assert_eq!(code_status(&state), None);
    state.repos_error = Some("Phantom not found".into());
    assert!(is_phantom_missing("Phantom not found"));
    assert!(!is_phantom_missing("other"));
    assert_eq!(
        code_status(&state).unwrap(),
        "Phantom not found: install phantom-fractal and index a repository (phantom-fractal index <path>), then Refresh."
    );
    state.repos_error = Some("Phantom no_index (exit 2): no index".into());
    assert_eq!(
        code_status(&state).unwrap(),
        "Code graph unavailable: Phantom no_index (exit 2): no index. Refresh to retry."
    );
    state.repos_error = None;
    state.loaded = true;
    assert_eq!(code_status(&state).unwrap(), EMPTY_REPOS_MESSAGE);
    assert_eq!(
        EMPTY_REPOS_MESSAGE,
        "No indexed code repositories. Run phantom-fractal index <path>, then Refresh."
    );
    state.repos = vec![repo("demo-rust-01234567", false)];
    assert_eq!(code_status(&state), None);
    state.graph_error = Some("Phantom Remote (exit 2): failure".into());
    assert_eq!(
        code_status(&state).unwrap(),
        "Code graph unavailable: Phantom Remote (exit 2): failure. Refresh to retry."
    );
    state.repos_error = Some("Phantom not found".into());
    assert!(code_status(&state).unwrap().starts_with("Phantom not found:"));
    state.clear_errors();
    assert!(state.repos_error.is_none() && state.graph_error.is_none());
}

/// # Panics
///
/// Panics when assertions fail.
#[test]
fn summary_covers_every_board_state() {
    let mut state = CodeState::default();
    let base =
        SummaryInput { loading: false, unfolded: false, hook_error: None, shown: 2, total: 4, edges: 3 };
    let (line, quiet) = code_summary(&state, &base);
    assert_eq!(line, "2 of 4 code nodes · 3 links");
    assert!(!quiet);
    state.truth.truncated = true;
    assert_eq!(code_summary(&state, &base).0, "2 of 4 code nodes · 3 links · partial snapshot");
    state.truth.truncated = false;
    let loading = SummaryInput { loading: true, unfolded: true, ..base };
    assert_eq!(code_summary(&state, &loading), ("Laying out 4 code nodes · 3 links…".into(), false));
    let loading_plain = SummaryInput { loading: true, unfolded: false, ..base };
    assert_eq!(code_summary(&state, &loading_plain), ("Loading code graph…".into(), true));
    state.repos_error = Some("Phantom not found".into());
    assert_eq!(
        code_summary(&state, &base),
        (
            "Phantom not found: install phantom-fractal and index a repository (phantom-fractal index <path>), then Refresh.".into(),
            true
        )
    );
    state.repos_error = None;
    state.loaded = true;
    assert_eq!(code_summary(&state, &base), (EMPTY_REPOS_MESSAGE.into(), true));
    state.repos = vec![repo("demo-rust-01234567", false)];
    let hooked = SummaryInput { hook_error: Some("demo: kaboom"), ..base };
    assert_eq!(code_summary(&state, &hooked), ("demo: kaboom".into(), true));
    let no_total = SummaryInput { total: 0, shown: 0, ..base };
    assert_eq!(
        code_summary(&state, &no_total),
        ("No code graph nodes for this view. Refresh or clear focus.".into(), true)
    );
    let no_shown = SummaryInput { shown: 0, ..base };
    assert_eq!(
        code_summary(&state, &no_shown),
        ("No code nodes match these filters. Reset filters to show the graph.".into(), true)
    );
}

/// # Panics
///
/// Panics when assertions fail.
#[test]
fn repo_label_marks_stale_only() {
    assert_eq!(repo_label(&repo("demo-rust-01234567", false)), "name-demo-rust-01234567");
    assert_eq!(repo_label(&repo("demo-ts-89abcdef", true)), "name-demo-ts-89abcdef [stale]");
}

/// # Panics
///
/// Panics when Notes status-card titles or tones drift.
#[test]
fn notes_status_card_titles_cover_every_tone() {
    let state = CodeState::default();
    assert_eq!(
        status_card_title(GraphSource::Notes, true, false, &state, true),
        ("Laying out the graph", StatusTone::Accent)
    );
    assert_eq!(
        status_card_title(GraphSource::Notes, false, true, &state, false),
        ("The graph is unavailable", StatusTone::Danger)
    );
    assert_eq!(
        status_card_title(GraphSource::Notes, false, false, &state, false),
        ("Nothing to show", StatusTone::Secondary)
    );
}

/// # Panics
///
/// Panics when Code status-card titles or tones drift.
#[test]
fn code_status_card_titles_cover_every_tone() {
    let mut state = CodeState::default();
    assert_eq!(
        status_card_title(GraphSource::Code, true, false, &state, true),
        ("Loading code graph", StatusTone::Accent)
    );
    state.repos_error = Some("Phantom not found".into());
    assert_eq!(
        status_card_title(GraphSource::Code, false, false, &state, false),
        ("Code graph unavailable", StatusTone::Danger)
    );
    state.repos_error = None;
    state.loaded = true;
    assert_eq!(
        status_card_title(GraphSource::Code, false, false, &state, false),
        ("No repositories", StatusTone::Secondary)
    );
    state.repos = vec![repo("demo-rust-01234567", false)];
    state.graph_error = Some("boom".into());
    assert_eq!(
        status_card_title(GraphSource::Code, false, false, &state, false),
        ("Code graph unavailable", StatusTone::Danger)
    );
    state.graph_error = None;
    assert_eq!(
        status_card_title(GraphSource::Code, false, true, &state, false),
        ("Code graph unavailable", StatusTone::Danger)
    );
    assert_eq!(
        status_card_title(GraphSource::Code, false, false, &state, true),
        ("Nothing to show", StatusTone::Secondary)
    );
    assert_eq!(
        status_card_title(GraphSource::Code, false, false, &state, false),
        ("Code graph", StatusTone::Secondary)
    );
}

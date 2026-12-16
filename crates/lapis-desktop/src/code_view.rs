//! Pure code-graph state, requests, drill-down filtering, previews and HUD text.
//!
//! Nothing here touches GPUI, the filesystem or a process: the window turns
//! these decisions into elements and the host service bridge turns requests
//! into Phantom calls.

use crate::graph_style::{CodeLang, code_lang};
use crate::scene::Scene;
use crate::services::{CodeGranularity, CodeGraphReply, CodeGraphRequest, CodeReason, CodeRepo};
use lapis_lattice::{GraphEdge, GraphNode, GraphSnapshot};

/// Largest snapshot a code-graph request asks for.
pub(crate) const CODE_MAX_NODES: u32 = 2000;
/// Smallest focus depth a code-graph request asks for.
pub(crate) const CODE_MIN_DEPTH: u32 = 1;
/// Largest focus depth a code-graph request asks for.
pub(crate) const CODE_MAX_DEPTH: u32 = 5;
/// Default focus depth for a new code view.
pub(crate) const CODE_DEFAULT_DEPTH: u32 = 2;
/// Message shown when Phantom has indexed no repositories.
pub(crate) const EMPTY_REPOS_MESSAGE: &str =
    "No indexed code repositories. Run phantom-fractal index <path>, then Refresh.";
/// Notice shown when a symbol snapshot hit the 2,000-node cap.
pub(crate) const CAPPED_NOTICE: &str = "Showing a capped 2,000-node snapshot — some nodes may be omitted";
/// Legend key for heuristic links.
pub(crate) const DASHED_LEGEND: &str = "Dashed = inexact / heuristic link";

/// Which graph a window is showing. `Notes` is the default and stays untouched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum GraphSource {
    #[default]
    Notes,
    Code,
}

impl GraphSource {
    /// The other source, for the toolbar toggle.
    #[cfg(test)]
    pub(crate) fn toggled(self) -> Self {
        match self {
            GraphSource::Notes => GraphSource::Code,
            GraphSource::Code => GraphSource::Notes,
        }
    }
}

/// Honest reply flags copied from the latest code-graph reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReplyTruth {
    /// Whether the latest graph reply asserted exact links.
    pub(crate) exact: bool,
    /// Whether the latest graph reply reported stale index data.
    pub(crate) stale: bool,
    /// Whether the raw latest snapshot was truncated by Phantom.
    pub(crate) truncated: bool,
}

impl Default for ReplyTruth {
    fn default() -> Self {
        Self { exact: true, stale: false, truncated: false }
    }
}

/// Pure state of the code-graph source. Vault pins and vault memory live elsewhere.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CodeState {
    /// Repositories the host has listed.
    pub(crate) repos: Vec<CodeRepo>,
    /// Index into `repos` of the active repository.
    pub(crate) active: Option<usize>,
    /// True once `code_repos` returned a result (success or error).
    pub(crate) loaded: bool,
    /// Active granularity.
    pub(crate) granularity: CodeGranularity,
    /// Server-side focus key: a file path in `Files`, a stable key in `Symbols`.
    pub(crate) focus: Option<String>,
    /// Focus depth, 1..=5.
    pub(crate) depth: u32,
    /// Honest reply flags copied from the latest graph reply.
    pub(crate) truth: ReplyTruth,
    /// Why the latest reply was not exact.
    pub(crate) reasons: Vec<CodeReason>,
    /// File whose symbols are being shown through the client-side B2 filter.
    pub(crate) drilldown_file: Option<String>,
    /// True when the B2 drill-down ran on a capped symbol snapshot.
    pub(crate) drilldown_capped: bool,
    /// Raw failure from `code_repos`, if any.
    pub(crate) repos_error: Option<String>,
    /// Raw failure from `code_graph`, if any.
    pub(crate) graph_error: Option<String>,
}

impl Default for CodeState {
    fn default() -> Self {
        Self {
            repos: Vec::new(),
            active: None,
            loaded: false,
            granularity: CodeGranularity::Files,
            focus: None,
            depth: CODE_DEFAULT_DEPTH,
            truth: ReplyTruth::default(),
            reasons: Vec::new(),
            drilldown_file: None,
            drilldown_capped: false,
            repos_error: None,
            graph_error: None,
        }
    }
}

impl CodeState {
    /// The active repository row, if one is selected.
    pub(crate) fn active_repo(&self) -> Option<&CodeRepo> {
        self.active.and_then(|index| self.repos.get(index))
    }

    /// Forget phase-specific failures before a new fetch.
    pub(crate) fn clear_errors(&mut self) {
        self.repos_error = None;
        self.graph_error = None;
    }
}

/// Select repository `index`; resets focus, drill-down and granularity to Files.
pub(crate) fn select_repo(state: &mut CodeState, index: usize) -> bool {
    if index >= state.repos.len() {
        return false;
    }
    state.active = Some(index);
    state.granularity = CodeGranularity::Files;
    state.focus = None;
    state.drilldown_file = None;
    state.drilldown_capped = false;
    true
}

/// Advance to the next repository, wrapping after the last one.
pub(crate) fn cycle_repo(state: &mut CodeState) -> bool {
    if state.repos.is_empty() {
        return false;
    }
    let next = state.active.map_or(0, |index| (index + 1) % state.repos.len());
    select_repo(state, next)
}

/// Switch Files/Symbols, clearing focus and drill-down state.
pub(crate) fn toggle_granularity(state: &mut CodeState) -> CodeGranularity {
    state.granularity = match state.granularity {
        CodeGranularity::Files => CodeGranularity::Symbols,
        CodeGranularity::Symbols => CodeGranularity::Files,
    };
    clear_focus(state);
    state.granularity
}

/// Clear focus and any B2 drill-down, returning to the repo-wide view.
pub(crate) fn clear_focus(state: &mut CodeState) {
    state.focus = None;
    state.drilldown_file = None;
    state.drilldown_capped = false;
    state.depth = CODE_DEFAULT_DEPTH;
}

/// Clamp a depth into the code view's 1..=5 range.
pub(crate) fn clamp_depth(depth: u32) -> u32 {
    depth.clamp(CODE_MIN_DEPTH, CODE_MAX_DEPTH)
}

/// The next depth value, cycling 1..=5.
pub(crate) fn next_depth(depth: u32) -> u32 {
    if depth >= CODE_MAX_DEPTH { CODE_MIN_DEPTH } else { depth + 1 }
}

/// Cycle the active focus depth.
pub(crate) fn cycle_depth(state: &mut CodeState) -> u32 {
    state.depth = next_depth(state.depth);
    state.depth
}

/// Focus `node` for its active granularity. Files focus by path; symbols by id.
pub(crate) fn focus_node(state: &mut CodeState, node: &GraphNode) {
    match state.granularity {
        CodeGranularity::Files => {
            state.focus = Some(node.path.clone().unwrap_or_else(|| node.id.clone()));
        }
        CodeGranularity::Symbols => {
            state.focus = Some(node.id.clone());
            state.drilldown_file = None;
            state.drilldown_capped = false;
        }
    }
}

/// Enter the B2 file-to-symbols drill-down from a focused file.
pub(crate) fn inspect_symbols(state: &mut CodeState) -> Option<String> {
    if state.granularity != CodeGranularity::Files {
        return None;
    }
    let file = state.focus.clone()?;
    state.granularity = CodeGranularity::Symbols;
    state.drilldown_file = Some(file.clone());
    state.drilldown_capped = false;
    state.focus = None;
    Some(file)
}

/// The next request for the active repository, or `None` when none is selected.
pub(crate) fn request_for(state: &CodeState) -> Option<CodeGraphRequest> {
    let repo = state.active_repo()?.key.clone();
    let (granularity, focus) = if state.drilldown_file.is_some() {
        (CodeGranularity::Symbols, None)
    } else {
        (state.granularity, state.focus.clone())
    };
    Some(CodeGraphRequest {
        repo,
        granularity,
        focus,
        depth: Some(clamp_depth(state.depth)),
        max_nodes: CODE_MAX_NODES,
    })
}

/// True when a reply is truncated or carries a truncation reason.
pub(crate) fn snapshot_capped(truncated: bool, exact: bool, reasons: &[CodeReason]) -> bool {
    if truncated {
        return true;
    }
    !exact && reasons.iter().any(|reason| reason.code.to_ascii_lowercase().contains("truncat"))
}

/// Copy a reply's HUD truth into `state`.
pub(crate) fn record_reply(state: &mut CodeState, reply: &CodeGraphReply) {
    state.truth.exact = reply.exact;
    state.truth.stale = reply.stale;
    state.truth.truncated = reply.snapshot.truncated;
    state.reasons = reply.reasons.clone();
    state.graph_error = None;
    state.drilldown_capped = state.drilldown_file.is_some()
        && snapshot_capped(reply.snapshot.truncated, reply.exact, &state.reasons);
}

/// Take a graph reply into `state`, applying the B2 client filter during drill-down.
#[cfg(test)]
pub(crate) fn take_reply(state: &mut CodeState, reply: CodeGraphReply) -> GraphSnapshot {
    record_reply(state, &reply);
    match state.drilldown_file.clone() {
        Some(file) => drilldown_snapshot(&reply.snapshot, &file),
        None => reply.snapshot,
    }
}

/// Keep symbols in `file` plus their 1-hop neighbours, and every edge between retained nodes.
pub(crate) fn drilldown_snapshot(snapshot: &GraphSnapshot, file: &str) -> GraphSnapshot {
    let mut keep = std::collections::BTreeSet::new();
    for node in &snapshot.nodes {
        if node.path.as_deref() == Some(file) {
            keep.insert(node.id.as_str());
        }
    }
    add_one_hop(snapshot, &mut keep);
    let nodes: Vec<GraphNode> =
        snapshot.nodes.iter().filter(|node| keep.contains(node.id.as_str())).cloned().collect();
    let edges: Vec<lapis_lattice::GraphEdge> = snapshot
        .edges
        .iter()
        .filter(|edge| keep.contains(edge.src.as_str()) && keep.contains(edge.dst.as_str()))
        .cloned()
        .collect();
    GraphSnapshot {
        generated_at: snapshot.generated_at.clone(),
        vault: snapshot.vault.clone(),
        truncated: snapshot.truncated,
        nodes,
        edges,
    }
}

fn add_one_hop<'a>(snapshot: &'a GraphSnapshot, keep: &mut std::collections::BTreeSet<&'a str>) {
    let seeds: Vec<&str> = keep.iter().copied().collect();
    for edge in &snapshot.edges {
        if seeds.contains(&edge.src.as_str()) {
            keep.insert(edge.dst.as_str());
        }
        if seeds.contains(&edge.dst.as_str()) {
            keep.insert(edge.src.as_str());
        }
    }
}

/// Build a file preview locally from the loaded snapshot; never spawns Phantom.
pub(crate) fn file_preview(snapshot: &GraphSnapshot, node_id: &str) -> String {
    let Some(node) = snapshot.nodes.iter().find(|node| node.id == node_id) else {
        return "File is not in the current snapshot".to_owned();
    };
    let incoming = snapshot.edges.iter().filter(|edge| edge.dst == node_id).count();
    let outgoing = snapshot.edges.iter().filter(|edge| edge.src == node_id).count();
    let connected = connected_files(snapshot, node_id);
    format!(
        "{}\npath: {}\nlang: {}\nkind: {}\ndegree: {}\nrank: {}\nlinks: {incoming} incoming, {outgoing} outgoing\nconnected: {}",
        node.title,
        node.path.as_deref().unwrap_or(node.id.as_str()),
        node.lang.as_deref().unwrap_or("unknown"),
        node.kind.as_deref().unwrap_or("file"),
        node.degree,
        node.rank.map(|rank| format!("{rank:.4}")).unwrap_or_else(|| "n/a".to_owned()),
        if connected.is_empty() { "none".to_owned() } else { connected.join(", ") },
    )
}

fn connected_other<'a>(edge: &'a GraphEdge, node_id: &str) -> Option<&'a str> {
    if edge.src == node_id {
        Some(edge.dst.as_str())
    } else if edge.dst == node_id {
        Some(edge.src.as_str())
    } else {
        None
    }
}

fn connected_files(snapshot: &GraphSnapshot, node_id: &str) -> Vec<String> {
    let mut files: Vec<String> = snapshot
        .edges
        .iter()
        .filter_map(|edge| connected_other(edge, node_id))
        .filter_map(|other| snapshot.nodes.iter().find(|node| node.id == other))
        .map(|node| node.path.clone().unwrap_or_else(|| node.id.clone()))
        .collect();
    files.sort();
    files.dedup();
    files
}

/// True for nodes whose kind names a file rather than a symbol.
pub(crate) fn is_file_node(node: &GraphNode) -> bool {
    matches!(node.kind.as_deref(), Some("file" | "module" | "package"))
}

/// The language label used in the code legend.
pub(crate) fn code_lang_label(lang: CodeLang) -> &'static str {
    match lang {
        CodeLang::Rust => "Rust",
        CodeLang::Go => "Go",
        CodeLang::TypeScript => "TypeScript",
        CodeLang::Other => "Other",
    }
}

/// Languages present on the board, in the legend's fixed order.
pub(crate) fn legend_languages(scene: &Scene) -> Vec<CodeLang> {
    let present: Vec<CodeLang> =
        scene.nodes.iter().filter_map(|node| node.lang.as_deref().map(code_lang)).collect();
    [CodeLang::Rust, CodeLang::Go, CodeLang::TypeScript, CodeLang::Other]
        .into_iter()
        .filter(|lang| present.contains(lang))
        .collect()
}

/// Human-readable line for one inexactness reason, with an optional count.
pub(crate) fn reason_line(reason: &CodeReason) -> String {
    match reason.count {
        Some(count) => format!("{} ({count})", reason.message),
        None => reason.message.clone(),
    }
}

/// Notice shown above a B2 drill-down that ran on a capped snapshot.
pub(crate) fn drilldown_banner(file: &str) -> String {
    format!("Showing symbols in {file} from a 2,000-node capped snapshot — some symbols may be omitted")
}

/// Honest HUD data for the active reply and repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeHud {
    /// True when the reply or repository is stale.
    pub(crate) stale: bool,
    /// True when the reply says it is not exact.
    pub(crate) inexact: bool,
    /// Human-readable reasons for inexactness.
    pub(crate) reasons: Vec<String>,
    /// True when the raw snapshot is truncated.
    pub(crate) truncated: bool,
    /// Generic notice for a truncated snapshot.
    pub(crate) truncation_notice: Option<String>,
    /// Specific B2 banner for a capped drill-down.
    pub(crate) drilldown_banner: Option<String>,
}

impl CodeHud {
    /// All badges and notices joined as one line for the HUD status label.
    pub(crate) fn line(&self) -> String {
        let flags = [(self.stale, "stale"), (self.inexact, "inexact")]
            .into_iter()
            .filter(|(on, _)| *on)
            .map(|(_, label)| label.to_owned());
        let parts: Vec<String> = flags
            .chain(self.reasons.iter().cloned())
            .chain(self.truncated.then_some("truncated".to_owned()))
            .chain(self.truncation_notice.clone())
            .chain(self.drilldown_banner.clone())
            .collect();
        parts.join(" · ")
    }
}

/// Build the HUD from the active state and active repo.
pub(crate) fn code_hud(state: &CodeState) -> CodeHud {
    let repo_stale = state.active_repo().is_some_and(|repo| repo.stale);
    let drilldown_banner = match (&state.drilldown_file, state.drilldown_capped) {
        (Some(file), true) => Some(drilldown_banner(file)),
        _ => None,
    };
    CodeHud {
        stale: state.truth.stale || repo_stale,
        inexact: !state.truth.exact,
        reasons: state.reasons.iter().map(reason_line).collect(),
        truncated: state.truth.truncated || state.drilldown_capped,
        truncation_notice: state.truth.truncated.then(|| CAPPED_NOTICE.to_owned()),
        drilldown_banner,
    }
}

/// Label for the repository selector chip.
pub(crate) fn repo_label(repo: &CodeRepo) -> String {
    if repo.stale { format!("{} [stale]", repo.name) } else { repo.name.clone() }
}

/// True when an error says Phantom itself is absent.
pub(crate) fn is_phantom_missing(error: &str) -> bool {
    error.contains(crate::PHANTOM_NOT_FOUND)
}

/// Status message for a failed `code_repos` call.
pub(crate) fn repo_error_message(error: &str) -> String {
    if is_phantom_missing(error) {
        format!(
            "{}: install phantom-fractal and index a repository (phantom-fractal index <path>), then Refresh.",
            crate::PHANTOM_NOT_FOUND
        )
    } else {
        format!("Code graph unavailable: {error}. Refresh to retry.")
    }
}

/// Status message for a failed `code_graph` call.
pub(crate) fn graph_error_message(error: &str) -> String {
    format!("Code graph unavailable: {error}. Refresh to retry.")
}

/// The status line for repository/graph errors or an empty registry, if any.
pub(crate) fn code_status(state: &CodeState) -> Option<String> {
    if let Some(error) = &state.repos_error {
        return Some(repo_error_message(error));
    }
    if state.loaded && state.repos.is_empty() {
        return Some(EMPTY_REPOS_MESSAGE.to_owned());
    }
    state.graph_error.as_deref().map(graph_error_message)
}

/// Inputs for the code board's summary line.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SummaryInput<'a> {
    /// Acquisition in progress.
    pub(crate) loading: bool,
    /// Scene has unfolded at least once during acquisition.
    pub(crate) unfolded: bool,
    /// A graph_view hook failure line, if one occurred.
    pub(crate) hook_error: Option<&'a str>,
    /// Nodes drawn after filters.
    pub(crate) shown: usize,
    /// Nodes in the active scene.
    pub(crate) total: usize,
    /// Edges in the active scene.
    pub(crate) edges: usize,
}

fn code_loading_summary(input: &SummaryInput<'_>) -> Option<(String, bool)> {
    if input.loading && input.unfolded {
        Some((format!("Laying out {} code nodes · {} links…", input.total, input.edges), false))
    } else if input.loading {
        Some(("Loading code graph…".to_owned(), true))
    } else {
        None
    }
}

fn code_problem_summary(state: &CodeState, input: &SummaryInput<'_>) -> Option<(String, bool)> {
    if let Some(status) = code_status(state) {
        return Some((status, true));
    }
    if let Some(line) = input.hook_error {
        return Some((line.to_owned(), true));
    }
    if input.total == 0 {
        return Some(("No code graph nodes for this view. Refresh or clear focus.".to_owned(), true));
    }
    if input.shown == 0 {
        return Some((
            "No code nodes match these filters. Reset filters to show the graph.".to_owned(),
            true,
        ));
    }
    None
}

/// The code board's summary line and whether the centred card should replace the legend.
pub(crate) fn code_summary(state: &CodeState, input: &SummaryInput<'_>) -> (String, bool) {
    if let Some(summary) = code_loading_summary(input) {
        return summary;
    }
    if let Some(summary) = code_problem_summary(state, input) {
        return summary;
    }
    let partial = if state.truth.truncated { " · partial snapshot" } else { "" };
    (format!("{} of {} code nodes · {} links{partial}", input.shown, input.total, input.edges), false)
}

/// Tone of a status card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StatusTone {
    Accent,
    Danger,
    Secondary,
}

fn has_code_error(state: &CodeState, has_hook_error: bool) -> bool {
    state.repos_error.is_some() || state.graph_error.is_some() || has_hook_error
}

fn code_repos_empty(state: &CodeState) -> bool {
    state.loaded && state.repos.is_empty()
}

fn code_status_title(
    state: &CodeState,
    loading: bool,
    has_hook_error: bool,
    scene_empty: bool,
) -> (&'static str, StatusTone) {
    if loading {
        return ("Loading code graph", StatusTone::Accent);
    }
    if has_code_error(state, has_hook_error) {
        return ("Code graph unavailable", StatusTone::Danger);
    }
    if code_repos_empty(state) {
        return ("No repositories", StatusTone::Secondary);
    }
    if scene_empty {
        return ("Nothing to show", StatusTone::Secondary);
    }
    ("Code graph", StatusTone::Secondary)
}

fn notes_status_title(loading: bool, has_error: bool) -> (&'static str, StatusTone) {
    if loading {
        ("Laying out the graph", StatusTone::Accent)
    } else if has_error {
        ("The graph is unavailable", StatusTone::Danger)
    } else {
        ("Nothing to show", StatusTone::Secondary)
    }
}

/// Title and tone for either graph source's centred status card.
pub(crate) fn status_card_title(
    source: GraphSource,
    loading: bool,
    has_error: bool,
    state: &CodeState,
    scene_empty: bool,
) -> (&'static str, StatusTone) {
    match source {
        GraphSource::Notes => notes_status_title(loading, has_error),
        GraphSource::Code => code_status_title(state, loading, has_error, scene_empty),
    }
}

#[cfg(test)]
#[path = "code_view_tests.rs"]
mod tests;

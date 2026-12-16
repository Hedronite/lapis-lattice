// Typed Phantom v0.4.0 code-graph client (G1a).
//
// Wraps `phantom-fractal --json` for the code graph: `repos`, `graph`, and
// `show`, with strict argument validation, clamps, typed error mapping, and
// pure local preview formatters. Every value is display-only; nothing named
// in a reply is opened or followed.

use std::path::Path;

use lapis_lattice::{GraphNode, GraphSnapshot};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::envelope::Reply;
use super::run::{self, GRAPH_STDOUT_CAP, GRAPH_TIMEOUT, RunError};

/// One indexed repository row from `repos`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CodeRepo {
    pub key: String,
    pub name: String,
    pub stale: bool,
    pub files: u64,
    pub symbols: u64,
}

/// Graph granularity passed to `graph --kind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CodeGranularity {
    File,
    Symbol,
}

impl CodeGranularity {
    fn as_str(self) -> &'static str {
        match self {
            CodeGranularity::File => "file",
            CodeGranularity::Symbol => "symbol",
        }
    }
}

/// One validated, clamped `graph` request.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CodeGraphRequest {
    pub repo_key: String,
    pub kind: CodeGranularity,
    pub focus: Option<String>,
    pub depth: u8,
    pub max_nodes: usize,
}

/// One `exact: false` reason with an optional count.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CodeReason {
    pub reason: String,
    #[serde(default)]
    pub count: Option<u64>,
}

/// A typed `graph` result: the snapshot plus envelope-level truthfulness.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CodeGraphReply {
    pub snapshot: GraphSnapshot,
    pub exact: bool,
    pub stale: bool,
    pub reasons: Vec<CodeReason>,
}

/// A display-only summary of one `show` symbol result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CodeShowSummary {
    pub display: String,
    pub kind: String,
    pub path: String,
    pub line: u64,
    pub signature: Option<String>,
    pub doc_summary: Option<String>,
    pub callers: u64,
    pub callees: u64,
    pub unresolved_calls: u64,
    pub stale: bool,
}

/// A typed client failure: refused input, failed spawn/parse, remote envelope
/// error, or an unexpected reply shape.
#[derive(Debug)]
pub(crate) enum ClientError {
    InvalidArg(String),
    Run(RunError),
    Remote { kind: String, message: String, exit: i64 },
    Decode(String),
}

impl From<RunError> for ClientError {
    fn from(error: RunError) -> Self {
        ClientError::Run(error)
    }
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientError::InvalidArg(m) => write!(f, "invalid Phantom argument: {m}"),
            ClientError::Run(e) => e.fmt(f),
            ClientError::Remote { kind, message, exit } => {
                write!(f, "Phantom {kind} (exit {exit}): {message}")
            }
            ClientError::Decode(m) => write!(f, "could not decode Phantom reply: {m}"),
        }
    }
}

impl std::error::Error for ClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ClientError::Run(e) => Some(e),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct RawRepos {
    #[serde(default)]
    repos: Vec<RawRepo>,
}

#[derive(Deserialize)]
struct RawRepo {
    key: String,
    name: String,
    #[serde(default)]
    stale: Option<bool>,
    #[serde(default)]
    files: Option<u64>,
    #[serde(default)]
    symbols: Option<u64>,
}

#[derive(Deserialize)]
struct RawGraph {
    #[serde(flatten)]
    snapshot: GraphSnapshot,
    #[serde(default)]
    exact: bool,
    #[serde(default)]
    reasons: Vec<CodeReason>,
}

#[derive(Deserialize)]
struct RawShow {
    symbol: RawSymbol,
    callers: RawCount,
    callees: RawCallees,
}

#[derive(Deserialize)]
struct RawSymbol {
    name: String,
    #[serde(default)]
    qual_name: Option<String>,
    kind: String,
    path: String,
    line: u64,
    #[serde(default)]
    signature: Option<String>,
    #[serde(default)]
    doc_summary: Option<String>,
}

#[derive(Deserialize)]
struct RawCount {
    #[serde(default)]
    count: u64,
}

#[derive(Deserialize)]
struct RawCallees {
    #[serde(default)]
    count: u64,
    #[serde(default)]
    unresolved_calls: u64,
}

/// Validate a repository key: 1..=128 bytes, ASCII `[A-Za-z0-9._-]`, first
/// byte alphanumeric, and no `..` segment.
fn validate_repo_key(key: &str) -> Result<(), ClientError> {
    if !valid_repo_key(key) {
        return Err(ClientError::InvalidArg(format!("invalid repo_key: {key:?}")));
    }
    Ok(())
}

fn valid_repo_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    let Some(first) = bytes.first() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() || bytes.len() > 128 || key.contains("..") {
        return false;
    }
    bytes.iter().all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'-'))
}

/// Validate a focus or stable key: 1..=1024 bytes and no control characters.
fn validate_text(value: &str, what: &str) -> Result<(), ClientError> {
    if value.is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
        return Err(ClientError::InvalidArg(format!(
            "invalid {what}: must be 1..=1024 bytes with no control characters"
        )));
    }
    Ok(())
}

fn arg_refs(args: &[String]) -> Vec<&str> {
    args.iter().map(String::as_str).collect()
}

/// Reject an `ok: false` envelope as a typed remote error before data parsing.
fn check_reply(reply: &Reply) -> Result<(), ClientError> {
    if reply.envelope.ok {
        return Ok(());
    }
    match &reply.envelope.error {
        Some(e) => {
            Err(ClientError::Remote { kind: e.kind.clone(), message: e.message.clone(), exit: e.exit })
        }
        None => Err(ClientError::Decode("ok=false envelope has no error".to_owned())),
    }
}

fn decode<T: DeserializeOwned>(reply: Reply, what: &str) -> Result<T, ClientError> {
    let data = reply.envelope.data.ok_or_else(|| ClientError::Decode(format!("{what} reply has no data")))?;
    serde_json::from_value(data).map_err(|e| ClientError::Decode(e.to_string()))
}

/// List indexed repositories, keeping stale rows and dropping orphan rows
/// whose `files` or `symbols` is null/absent.
pub(crate) fn list_repos(bin: &Path) -> Result<Vec<CodeRepo>, ClientError> {
    let reply = run::run(bin, &["repos"])?;
    check_reply(&reply)?;
    let raw: RawRepos = decode(reply, "repos")?;
    Ok(raw.repos.into_iter().filter_map(repo_from_raw).collect())
}

fn repo_from_raw(raw: RawRepo) -> Option<CodeRepo> {
    let files = raw.files?;
    let symbols = raw.symbols?;
    Some(CodeRepo { key: raw.key, name: raw.name, stale: raw.stale.unwrap_or(false), files, symbols })
}

/// Fetch a file or symbol graph via `graph` with the 8 MiB / 15 s budget.
pub(crate) fn fetch_graph(bin: &Path, req: &CodeGraphRequest) -> Result<CodeGraphReply, ClientError> {
    let args = graph_args(req)?;
    let refs = arg_refs(&args);
    let reply = run::run_with_cap(bin, &refs, GRAPH_TIMEOUT, GRAPH_STDOUT_CAP)?;
    check_reply(&reply)?;
    let stale = reply.stale.unwrap_or(false);
    let raw: RawGraph = decode(reply, "graph")?;
    Ok(CodeGraphReply { snapshot: raw.snapshot, exact: raw.exact, stale, reasons: raw.reasons })
}

fn graph_args(req: &CodeGraphRequest) -> Result<Vec<String>, ClientError> {
    validate_repo_key(&req.repo_key)?;
    let mut args =
        vec!["graph".to_owned(), format!("--repo={}", req.repo_key), format!("--kind={}", req.kind.as_str())];
    if let Some(focus) = req.focus.as_deref() {
        validate_text(focus, "focus")?;
        args.push(format!("--focus={focus}"));
    }
    args.push(format!("--depth={}", req.depth.clamp(1, 5)));
    args.push(format!("--max-nodes={}", req.max_nodes.clamp(1, 2000)));
    Ok(args)
}

/// Fetch a symbol summary via `show --repo=... --id=...` (symbols only).
pub(crate) fn fetch_show(
    bin: &Path,
    repo_key: &str,
    stable_key: &str,
) -> Result<CodeShowSummary, ClientError> {
    let args = show_args(repo_key, stable_key)?;
    let refs = arg_refs(&args);
    let reply = run::run(bin, &refs)?;
    check_reply(&reply)?;
    let stale = reply.stale.unwrap_or(false);
    let raw: RawShow = decode(reply, "show")?;
    let symbol = raw.symbol;
    Ok(CodeShowSummary {
        display: display_name(&symbol.name, symbol.qual_name.as_deref()),
        kind: symbol.kind,
        path: symbol.path,
        line: symbol.line,
        signature: symbol.signature,
        doc_summary: symbol.doc_summary,
        callers: raw.callers.count,
        callees: raw.callees.count,
        unresolved_calls: raw.callees.unresolved_calls,
        stale,
    })
}

fn show_args(repo_key: &str, stable_key: &str) -> Result<Vec<String>, ClientError> {
    validate_repo_key(repo_key)?;
    validate_text(stable_key, "stable_key")?;
    Ok(vec!["show".to_owned(), format!("--repo={repo_key}"), format!("--id={stable_key}")])
}

fn display_name(name: &str, qual_name: Option<&str>) -> String {
    match qual_name {
        Some(q) if !q.is_empty() => q.to_owned(),
        _ => name.to_owned(),
    }
}

/// Build a display preview for a file node locally from the already-fetched
/// node; no subprocess is spawned.
pub(crate) fn format_file_preview(node: &GraphNode, incoming: usize, outgoing: usize) -> String {
    let path = node.path.as_deref().unwrap_or(node.id.as_str());
    let lang = node.lang.as_deref().unwrap_or("unknown");
    let kind = node.kind.as_deref().unwrap_or("file");
    let rank = node.rank.map(|r| format!("{r:.4}")).unwrap_or_else(|| "n/a".to_owned());
    format!(
        "{}\nkind: {kind}\npath: {path}\nlang: {lang}\ndegree: {}\nrank: {rank}\nlinks: {incoming} incoming, {outgoing} outgoing",
        node.title, node.degree
    )
}

/// Format a symbol summary as display-only text; paths are never opened.
pub(crate) fn format_show_preview(show: &CodeShowSummary) -> String {
    let mut lines = vec![format!("{} [{}]", show.display, show.kind), format!("{}:{}", show.path, show.line)];
    if let Some(signature) = &show.signature {
        lines.push(signature.clone());
    }
    if let Some(doc) = &show.doc_summary {
        lines.push(doc.clone());
    }
    lines.push(format!(
        "callers: {} callees: {} unresolved: {}",
        show.callers, show.callees, show.unresolved_calls
    ));
    if show.stale {
        lines.push("stale".to_owned());
    }
    lines.join("\n")
}

// Compile-time pin: every exported entry point, data field, variant, and the
// graph granularity values stay reachable from the binary without a dead-code
// suppression. The const pins fold away at compile time.
const _: fn(&Path) -> Result<Vec<CodeRepo>, ClientError> = list_repos;
const _: fn(&Path, &CodeGraphRequest) -> Result<CodeGraphReply, ClientError> = fetch_graph;
const _: fn(&Path, &str, &str) -> Result<CodeShowSummary, ClientError> = fetch_show;
const _: fn(&GraphNode, usize, usize) -> String = format_file_preview;
const _: fn(&CodeShowSummary) -> String = format_show_preview;
const _: [CodeGranularity; 2] = [CodeGranularity::File, CodeGranularity::Symbol];
const _: fn(&CodeRepo) -> (&str, &str, bool, u64, u64) =
    |r| (r.key.as_str(), r.name.as_str(), r.stale, r.files, r.symbols);
const _: fn(&CodeGraphRequest) -> &str = |r| r.repo_key.as_str();
const _: fn(&CodeGraphRequest) -> CodeGranularity = |r| r.kind;
const _: fn(&CodeGraphRequest) -> Option<&str> = |r| r.focus.as_deref();
const _: fn(&CodeGraphRequest) -> u8 = |r| r.depth;
const _: fn(&CodeGraphRequest) -> usize = |r| r.max_nodes;
const _: fn(&CodeReason) -> (&str, Option<u64>) = |r| (r.reason.as_str(), r.count);
const _: fn(&CodeGraphReply) -> (bool, bool, bool, usize) =
    |r| (r.snapshot.truncated, r.exact, r.stale, r.reasons.len());
const _: fn(&CodeShowSummary) -> (&str, &str, u64) = |s| (s.display.as_str(), s.kind.as_str(), s.line);
const _: fn(&CodeShowSummary) -> &str = |s| s.path.as_str();
const _: fn(&CodeShowSummary) -> Option<&str> = |s| s.signature.as_deref();
const _: fn(&CodeShowSummary) -> Option<&str> = |s| s.doc_summary.as_deref();
const _: fn(&CodeShowSummary) -> (u64, u64, u64, bool) =
    |s| (s.callers, s.callees, s.unresolved_calls, s.stale);
const _: fn(&ClientError) -> usize = |e| match e {
    ClientError::InvalidArg(m) => m.len(),
    ClientError::Run(_) => 0,
    ClientError::Remote { kind, message, exit } => kind.len() + message.len() + usize::from(*exit < 0),
    ClientError::Decode(m) => m.len(),
};

//! Adapter from the desktop's background requests to canonical product operations.

use crate::{hal, notes, ops, safe_file, tasks, templates, write};
use lapis_desktop::services::{
    CodeGranularity, CodeGraphReply, CodeGraphRequest, CodeReason, CodeRepo, Document, FileEntry, FileKind,
    Period, SearchPage, TaskRow, TemplateInfo, WorkspaceServices,
};
use notify::{RecursiveMode, Watcher};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Finder launches a native app without CLI arguments. Only an actual macOS
/// application bundle defaults to the workspace; bare CLI invocations keep TUI.
pub fn default_surface(mut cli: crate::cli::Cli, exe: &Path) -> crate::cli::Cli {
    let bundled = cfg!(all(target_os = "macos", feature = "desktop"))
        && exe.parent().is_some_and(|p| p.ends_with("Contents/MacOS"))
        && exe.ancestors().nth(3).is_some_and(|p| p.extension().is_some_and(|e| e == "app"));
    if bundled && cli.subcommand.is_none() {
        cli.subcommand =
            Some(crate::cli::Command::Desktop(crate::cli::DesktopArgs { path: None, check: false }));
    }
    cli
}

pub fn service(ctx: &ops::Ctx, phantom_binary: Option<PathBuf>) -> Arc<dyn WorkspaceServices> {
    Arc::new(Service {
        ctx: ctx.clone(),
        runtime: tokio::runtime::Handle::current(),
        pdf_gate: std::sync::Mutex::new(()),
        watcher: std::sync::Mutex::new(None),
        changes: Arc::new(std::sync::Mutex::new(Vec::new())),
        phantom_binary,
    })
}

struct Service {
    ctx: ops::Ctx,
    runtime: tokio::runtime::Handle,
    pdf_gate: std::sync::Mutex<()>,
    /// Started on the first `changed_paths` call, so CLI use never watches anything.
    watcher: std::sync::Mutex<Option<notify::RecommendedWatcher>>,
    changes: Arc<std::sync::Mutex<Vec<String>>>,
    phantom_binary: Option<PathBuf>,
}

impl Service {
    fn content(document: &Document, text: &str) -> String {
        write::editor_content(&document.path, &document.original, text)
    }

    fn saved(document: &Document, path: String, text: &str, original: String) -> Document {
        let mut saved = document.clone();
        saved.path = path;
        if saved.kind == FileKind::Markdown {
            let parsed = hal::parse(&original);
            if let Some(title) = hal::title_from_hal(&parsed.hal) {
                saved.title = title;
            }
            saved.properties = serde_json::Value::Object(parsed.hal);
        }
        saved.original = original;
        // Preserve the editor's exact text/undo history; the newline policy is on disk.
        saved.text = text.into();
        saved
    }

    fn search_with(&self, query: &str, embedder: Option<&str>) -> Result<SearchPage, String> {
        self.runtime.block_on(async {
            let backend = self.ctx.backend().map_err(|e| e.to_string())?;
            let health = backend.health().await.map_err(|e| e.to_string())?;
            let q = ops::SearchQuery {
                query: query.into(),
                limit: 30,
                embedder: embedder.map(str::to_string),
                ..Default::default()
            };
            let page = ops::search(&self.ctx, q).await.map_err(|e| e.to_string())?;
            Ok(SearchPage {
                hits: page.result.hits,
                modalities: page.result.modalities,
                indexed_documents: health.documents_indexed,
                can_build_index: backend.mode() == "embedded",
            })
        })
    }

    /// Status-bar text never shows where the vault lives on disk.
    fn vault_relative(&self, message: String) -> String {
        let mut message = message;
        for root in
            [self.ctx.vault.root.canonicalize().ok(), Some(self.ctx.vault.root.clone())].into_iter().flatten()
        {
            let root = root.to_string_lossy();
            message = message.replace(&format!("{root}/"), "").replace(root.as_ref(), "<vault>");
        }
        message
    }

    fn phantom(&self) -> Result<&Path, String> {
        self.phantom_binary.as_deref().ok_or_else(|| lapis_desktop::PHANTOM_NOT_FOUND.to_string())
    }

    fn contained(&self, rel: &str) -> Result<PathBuf, String> {
        let root = self.ctx.vault.root.canonicalize().map_err(|e| e.to_string())?;
        let path = if rel.is_empty() {
            root.clone()
        } else {
            root.join(notes::clean_rel(rel).map_err(|e| e.to_string())?)
                .canonicalize()
                .map_err(|e| format!("{rel}: {e}"))?
        };
        if !path.starts_with(&root) {
            return Err(format!("{rel}: target is outside the workspace"));
        }
        Ok(path)
    }

    fn contained_image(&self, candidate: &str) -> Option<String> {
        let root = self.ctx.vault.root.canonicalize().ok()?;
        let abs = self.contained(candidate).ok()?;
        if !abs.is_file() {
            return None;
        }
        let rel = abs.strip_prefix(&root).ok()?.to_string_lossy().replace('\\', "/");
        (notes::kind_of(&rel) == notes::Kind::Image).then_some(rel)
    }

    /// Resolves an image target relative to the note directory, then the vault root.
    ///
    /// # Errors
    /// Returns an error when a candidate path escapes the vault or is malformed.
    fn resolve_relative_image(&self, from_note: &str, target: &str) -> Result<Option<String>, String> {
        let note_candidate = note_relative(from_note, target)?;
        if let Some(rel) = self.contained_image(&note_candidate) {
            return Ok(Some(rel));
        }
        if let Ok(root_candidate) = normalize_relative(target)
            && let Some(rel) = self.contained_image(&root_candidate)
        {
            return Ok(Some(rel));
        }
        Ok(None)
    }

    /// Resolves an image by basename through the bounded vault walk.
    ///
    /// # Errors
    /// Returns an error when the vault root cannot be canonicalized or the walk fails.
    fn resolve_basename_image(&self, target: &str) -> Result<Option<String>, String> {
        let name = target.rsplit('/').next().unwrap_or(target);
        if name.is_empty() {
            return Ok(None);
        }
        let root = self.ctx.vault.root.canonicalize().map_err(|e| self.vault_relative(e.to_string()))?;
        let found = find_basename_images(&root, name, MAX_BASENAME_ENTRIES, MAX_BASENAME_DEPTH)?;
        match found.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(one.clone())),
            _ => Err(format!("{target} matches more than one image: {}", found.join(", "))),
        }
    }
}

fn repo_lang(row: &crate::phantom::client::CodeRepo) -> String {
    let name = format!("{} {}", row.name.to_ascii_lowercase(), row.key.to_ascii_lowercase());
    let tokens: Vec<&str> =
        name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|s| !s.is_empty()).collect();
    if tokens.iter().any(|t| *t == "rust" || *t == "rs") {
        "rust".into()
    } else if tokens.contains(&"go") {
        "go".into()
    } else if tokens.iter().any(|t| matches!(*t, "ts" | "typescript" | "tsx" | "js" | "javascript")) {
        "ts".into()
    } else {
        "other".into()
    }
}

fn repo_row(row: crate::phantom::client::CodeRepo) -> CodeRepo {
    CodeRepo {
        lang: repo_lang(&row),
        key: row.key,
        name: row.name,
        files: row.files,
        symbols: row.symbols,
        stale: row.stale,
    }
}

fn reason_message(code: &str) -> String {
    match code {
        "unresolved_refs" => "Unresolved references".into(),
        "trait_dispatch" => "Trait dispatch is heuristic".into(),
        "truncated" => "Snapshot was capped".into(),
        "typescript_dynamic_import" => "TypeScript dynamic imports".into(),
        other => other.replace('_', " "),
    }
}

fn reason_row(reason: crate::phantom::client::CodeReason) -> CodeReason {
    let message = reason_message(&reason.reason);
    CodeReason { code: reason.reason, message, count: reason.count }
}

fn client_request(request: &CodeGraphRequest) -> crate::phantom::client::CodeGraphRequest {
    crate::phantom::client::CodeGraphRequest {
        repo_key: request.repo.clone(),
        kind: if matches!(request.granularity, CodeGranularity::Symbols) {
            crate::phantom::client::CodeGranularity::Symbol
        } else {
            crate::phantom::client::CodeGranularity::File
        },
        focus: request.focus.clone(),
        depth: request.depth.unwrap_or(2).clamp(1, 5) as u8,
        max_nodes: request.max_nodes.clamp(1, 2000) as usize,
    }
}

const MAX_BASENAME_ENTRIES: usize = 50_000;
const MAX_BASENAME_DEPTH: usize = 32;

fn file_kind(rel: &str) -> FileKind {
    match notes::kind_of(rel) {
        notes::Kind::Markdown => FileKind::Markdown,
        notes::Kind::Yaml => FileKind::Yaml,
        notes::Kind::Html => FileKind::Html,
        notes::Kind::Pdf => FileKind::Pdf,
        notes::Kind::Image => FileKind::Image,
        notes::Kind::Source => FileKind::Source,
    }
}

fn stub_document(rel: &str, kind: FileKind) -> Document {
    let format = if kind == FileKind::Pdf { "PDF" } else { "Image" };
    Document {
        path: rel.into(),
        kind,
        title: Path::new(rel).file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        text: String::new(),
        original: String::new(),
        properties: serde_json::json!({ "format": format }),
        readonly: true,
    }
}

/// Builds the desktop document wrapper for text, HTML and Markdown content.
///
/// # Errors
/// Returns an error when the document payload cannot be represented.
fn read_document(rel: &str, kind: FileKind, original: String, readonly: bool) -> Result<Document, String> {
    let (text, properties, title) = if kind == FileKind::Markdown {
        let p = hal::parse(&original);
        let title = hal::title_from_hal(&p.hal);
        (hal::raw_parts(&original).1.to_string(), serde_json::Value::Object(p.hal), title)
    } else {
        (original.clone(), serde_json::json!({}), None)
    };
    Ok(Document {
        path: rel.into(),
        kind,
        text,
        original,
        properties,
        title: title
            .unwrap_or_else(|| Path::new(rel).file_stem().unwrap_or_default().to_string_lossy().into_owned()),
        readonly,
    })
}

fn preview_stub(kind: notes::Kind) -> Option<&'static str> {
    match kind {
        notes::Kind::Pdf => Some("PDF reference · Open to read"),
        notes::Kind::Image => Some("Image · Open to view"),
        _ => None,
    }
}

/// Rejects external URLs, `data:` URIs and absolute paths for image targets.
///
/// # Errors
/// Returns an error naming the target when it is not a vault-local path.
fn validate_image_target(target: &str) -> Result<(), String> {
    if is_external_target(target) || target.starts_with(['/', '\\']) {
        return Err(format!("{target}: images must be vault-local paths"));
    }
    Ok(())
}

fn is_external_target(target: &str) -> bool {
    let lower = target.to_ascii_lowercase();
    ["http:", "https:", "file:", "data:"].iter().any(|prefix| lower.starts_with(prefix))
}

/// Resolves `target` relative to the directory containing `from_note`.
///
/// # Errors
/// Returns an error when `..` escapes above the workspace root.
fn note_relative(from_note: &str, target: &str) -> Result<String, String> {
    let mut parts: Vec<String> = from_note.split('/').map(str::to_string).collect();
    parts.pop();
    join_parts(&mut parts, target)
}

/// Normalizes a vault-root-relative image target.
///
/// # Errors
/// Returns an error when `..` escapes above the vault root.
fn normalize_relative(target: &str) -> Result<String, String> {
    let mut parts: Vec<String> = Vec::new();
    join_parts(&mut parts, target)
}

/// Joins a path target onto `parts`, skipping empty and `.` segments.
///
/// # Errors
/// Returns an error when a `..` segment would remove the workspace root.
fn join_parts(parts: &mut Vec<String>, target: &str) -> Result<String, String> {
    for piece in target.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or_else(|| format!("{target}: target is outside the workspace"))?;
            }
            piece => parts.push(piece.to_string()),
        }
    }
    if parts.is_empty() {
        return Err(format!("{target}: empty image path"));
    }
    Ok(parts.join("/"))
}

struct ImageWalk {
    root: PathBuf,
    name: String,
    seen: usize,
    max_entries: usize,
    found: Vec<String>,
}

impl ImageWalk {
    fn visit_dir(&mut self, dir: &Path, depth: usize, max_depth: usize) {
        if depth > max_depth {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let children = self.children(entries);
        if self.seen > self.max_entries {
            return;
        }
        for path in children.into_iter().rev() {
            self.visit_path(&path, depth, max_depth);
        }
    }

    fn children(&mut self, entries: std::fs::ReadDir) -> Vec<PathBuf> {
        let mut children = Vec::new();
        for entry in entries.flatten() {
            self.seen += 1;
            let name_os = entry.file_name();
            let text = name_os.to_string_lossy();
            if skip_entry(&text) {
                continue;
            }
            children.push(entry.path());
        }
        children.sort();
        children
    }

    fn visit_path(&mut self, path: &Path, depth: usize, max_depth: usize) {
        let Ok(meta) = std::fs::symlink_metadata(path) else { return };
        if meta.is_dir() {
            self.visit_dir(path, depth + 1, max_depth);
            return;
        }
        if !meta.is_file() || path.file_name().and_then(|n| n.to_str()) != Some(self.name.as_str()) {
            return;
        }
        let Ok(abs) = path.canonicalize() else { return };
        let Ok(rel) = abs.strip_prefix(&self.root) else { return };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if notes::kind_of(&rel) == notes::Kind::Image {
            self.found.push(rel);
        }
    }
}

fn skip_entry(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "target" | "node_modules")
}

/// Walks bounded directories under `root` for files matching `name`.
///
/// # Errors
/// Returns an error when `root` cannot be canonicalized or reading a candidate directory fails.
pub(crate) fn find_basename_images(
    root: &Path,
    name: &str,
    max_entries: usize,
    max_depth: usize,
) -> Result<Vec<String>, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let mut walk = ImageWalk { root, name: name.to_string(), seen: 0, max_entries, found: Vec::new() };
    walk.visit_dir(walk.root.clone().as_path(), 0, max_depth);
    walk.found.sort();
    walk.found.dedup();
    Ok(walk.found)
}

impl WorkspaceServices for Service {
    fn load_session(&self) -> Result<Option<lapis_desktop::session::Session>, String> {
        let config = crate::config::config_path().ok_or("No configuration directory for workspace state")?;
        crate::desktop_session::load(&self.ctx.vault.root, config.parent().unwrap())
    }
    fn save_session(&self, session: &lapis_desktop::session::Session) -> Result<(), String> {
        let config = crate::config::config_path().ok_or("No configuration directory for workspace state")?;
        crate::desktop_session::save(&self.ctx.vault.root, config.parent().unwrap(), session)
    }

    fn directory(&self, rel: &str) -> Result<Vec<FileEntry>, String> {
        let directory = self.contained(rel)?;
        let mut entries = vec![];
        for entry in std::fs::read_dir(&directory).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || matches!(name.as_str(), "target" | "node_modules") {
                continue;
            }
            let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let Ok(abs) = self.contained(&path) else { continue };
            // A link back to this folder or one above it would nest forever in the tree.
            if abs.is_dir() && directory.starts_with(&abs) {
                continue;
            }
            let directory = abs.is_dir();
            entries.push(FileEntry { path, name, directory });
        }
        entries.sort_by(|a, b| {
            b.directory.cmp(&a.directory).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(entries)
    }

    fn read(&self, rel: &str) -> Result<Document, String> {
        let abs = self.contained(rel)?;
        let kind = file_kind(rel);
        if matches!(kind, FileKind::Pdf | FileKind::Image) {
            return Ok(stub_document(rel, kind));
        }
        if std::fs::metadata(&abs).map_err(|e| e.to_string())?.len() > 32 * 1024 * 1024 {
            return Err(format!("{rel}: text exceeds the 32 MiB editor limit; open externally"));
        }
        let original = std::fs::read_to_string(&abs).map_err(|e| format!("{rel}: {e}"))?;
        let readonly = kind == FileKind::Html
            || std::fs::metadata(&abs).map_err(|e| e.to_string())?.permissions().readonly();
        read_document(rel, kind, original, readonly)
    }

    fn save(&self, document: &Document, text: &str) -> Result<Document, String> {
        if document.readonly {
            return Err("This reference is read-only; buffer retained".into());
        }
        self.contained(&document.path)?;
        // Keep the lexical path so the common writer can reject replacing a symlink.
        let abs = self.ctx.vault.root.join(notes::clean_rel(&document.path).map_err(|e| e.to_string())?);
        let next = Self::content(document, text);
        safe_file::replace(&abs, next.as_bytes(), Some(document.original.as_bytes()))
            .map_err(|e| format!("{}: {e}; buffer retained", document.path))?;
        Ok(Self::saved(document, document.path.clone(), text, next))
    }

    fn save_copy(&self, document: &Document, text: &str) -> Result<Document, String> {
        if document.readonly {
            return Err("Read-only reference; copy selected text instead".into());
        }
        let clean = notes::clean_rel(&document.path).map_err(|e| e.to_string())?;
        let path = Path::new(&clean);
        let parent = path.parent().unwrap_or(Path::new(""));
        self.contained(&parent.to_string_lossy())?;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let extension = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let next = Self::content(document, text);
        for number in 1..=1000 {
            let path = parent
                .join(format!("{stem} (Lapis copy {number}){extension}"))
                .to_string_lossy()
                .into_owned();
            if std::fs::symlink_metadata(self.ctx.vault.root.join(&path)).is_ok() {
                continue;
            }
            let abs = notes::contained_new(&self.ctx.vault.root, &path)
                .map_err(|e| self.vault_relative(e.to_string()))?;
            match safe_file::create(&abs, next.as_bytes()) {
                Ok(()) => {
                    return Ok(Self::saved(document, path, text, next));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("Save copy failed: {e}; buffer retained")),
            }
        }
        Err("All copy names are in use; buffer retained".into())
    }

    fn search(&self, query: &str) -> Result<SearchPage, String> {
        self.search_with(query, None)
    }

    fn search_fast(&self, query: &str) -> Result<SearchPage, String> {
        // `none`: BM25 and titles only, with no embedder round trip.
        self.search_with(query, Some("none"))
    }

    fn reindex(&self, path: &str) -> Result<(), String> {
        self.runtime.block_on(ops::reindex(&self.ctx, path)).map(|_| ()).map_err(|e| e.to_string())
    }

    fn resolve_link(&self, target: &str) -> Result<Option<String>, String> {
        let root = self.ctx.vault.root.canonicalize().map_err(|e| self.vault_relative(e.to_string()))?;
        // Every answer, fast path or scan, must be a file that canonicalizes inside the vault,
        // so an in-vault symlink pointing out of it is not followed.
        let inside = |rel: &str| {
            self.contained(rel)
                .ok()
                .filter(|abs| abs.is_file())
                .and_then(|abs| abs.strip_prefix(&root).ok().map(|r| r.to_string_lossy().into_owned()))
        };
        // A link that already names a vault file skips the whole-vault scan.
        let bare = target.split(['#', '|']).next().unwrap_or(target).trim();
        if let Some(rel) = [bare.to_string(), format!("{bare}.md")].iter().find_map(|c| inside(c)) {
            return Ok(Some(rel));
        }
        let r = crate::resolve::resolve(&self.ctx.vault.root, target)
            .map_err(|e| self.vault_relative(e.to_string()))?;
        match (r.path, r.how) {
            (Some(path), _) => Ok(inside(&path)),
            (None, "collision") => {
                Err(format!("{target} matches more than one note: {}", r.candidates.join(", ")))
            }
            (None, _) => Ok(None),
        }
    }

    fn links(&self, path: &str) -> Result<Vec<lapis_desktop::services::ContextLink>, String> {
        self.runtime.block_on(async {
            let neighbors =
                ops::neighbors(&self.ctx, path, Some("both"), true, 1).await.map_err(|e| e.to_string())?;
            let ops::NeighborView::Direct(neighbors) = neighbors else {
                return Err("Expected direct links".into());
            };
            Ok(neighbors
                .neighbors
                .into_iter()
                .map(|n| {
                    let label = n.label().to_string();
                    lapis_desktop::services::ContextLink { path: n.path, label, direction: n.direction }
                })
                .collect())
        })
    }

    fn graph_snapshot(&self) -> Result<lapis_lattice::GraphSnapshot, String> {
        self.ctx.backend().and_then(|b| b.graph_snapshot()).map_err(|e| e.to_string())
    }
    fn graph_preview(&self, path: &str) -> Result<String, String> {
        use std::io::Read;
        let abs = self.contained(path)?;
        if let Some(label) = preview_stub(notes::kind_of(path)) {
            return Ok(label.into());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(abs)
            .map_err(|e| e.to_string())?
            .take(4096)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&bytes);
        let body =
            if notes::kind_of(path) == notes::Kind::Markdown { hal::raw_parts(&text).1 } else { &text };
        Ok(body.chars().take(600).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "))
    }
    fn code_repos(&self) -> Result<Vec<CodeRepo>, String> {
        let bin = self.phantom()?;
        let rows = crate::phantom::client::list_repos(bin).map_err(|e| e.to_string())?;
        Ok(rows.into_iter().map(repo_row).collect())
    }

    fn code_graph(&self, request: &CodeGraphRequest) -> Result<CodeGraphReply, String> {
        let bin = self.phantom()?;
        let reply =
            crate::phantom::client::fetch_graph(bin, &client_request(request)).map_err(|e| e.to_string())?;
        Ok(CodeGraphReply {
            snapshot: reply.snapshot,
            exact: reply.exact,
            stale: reply.stale,
            reasons: reply.reasons.into_iter().map(reason_row).collect(),
        })
    }

    fn code_preview(&self, repo: &str, symbol_id: &str) -> Result<String, String> {
        let bin = self.phantom()?;
        let show = crate::phantom::client::fetch_show(bin, repo, symbol_id).map_err(|e| e.to_string())?;
        Ok(crate::phantom::client::format_show_preview(&show))
    }

    fn tree(&self, path: &str) -> Result<lapis_desktop::services::ContextTree, String> {
        self.runtime.block_on(async {
            let tree = self
                .ctx
                .backend()
                .map_err(|e| e.to_string())?
                .tree(Some(path), None, 2, 50)
                .await
                .map_err(|e| e.to_string())?;
            Ok(lapis_desktop::services::ContextTree {
                seed: tree.seed,
                nodes: tree.nodes.into_iter().map(|n| (n.path, n.depth)).collect(),
                truncated: tree.truncated,
            })
        })
    }

    fn pdf_page(
        &self,
        path: &str,
        page: u32,
        width: u32,
        cancel: lapis_desktop::services::ArcCancel,
    ) -> Result<lapis_desktop::services::PdfPage, String> {
        let abs = self.contained(path)?;
        if notes::kind_of(path) != notes::Kind::Pdf {
            return Err("The selected file is not a PDF".into());
        }
        let _permit = self.pdf_gate.lock().map_err(|_| "PDF worker queue failed")?;
        self.runtime.block_on(crate::pdf_render::request(&abs, page, width, cancel))
    }

    fn read_image(
        &self,
        path: &str,
        target_width: u32,
    ) -> Result<lapis_desktop::services::ImageData, String> {
        let abs = self.contained(path)?;
        if notes::kind_of(path) != notes::Kind::Image {
            return Err("The selected file is not an image".into());
        }
        crate::image_decode::decode(&abs, target_width)
    }

    fn resolve_image(&self, from_note: &str, target: &str) -> Result<Option<String>, String> {
        let target = target.trim();
        if target.is_empty() {
            return Ok(None);
        }
        validate_image_target(target)?;
        if let Some(rel) = self.resolve_relative_image(from_note, target)? {
            return Ok(Some(rel));
        }
        self.resolve_basename_image(target)
    }

    fn build_index(&self) -> Result<u64, String> {
        self.runtime.block_on(async {
            // A build is one of the moments the embedder may be settled, as in the TUI.
            let (backend, _) = self.ctx.backend_with(None, true).map_err(|e| e.to_string())?;
            backend.reindex_all().await.map_err(|e| e.to_string())?;
            backend.health().await.map(|h| h.documents_indexed).map_err(|e| e.to_string())
        })
    }

    fn templates(&self) -> Result<Vec<TemplateInfo>, String> {
        Ok(templates::list(&self.ctx.vault.root)
            .into_iter()
            .map(|t| TemplateInfo { id: t.id, name: t.name })
            .collect())
    }
    fn create_note(&self, title: &str, folder: &str, template: Option<&str>) -> Result<String, String> {
        let folder = folder.trim_matches('/');
        let opts = write::CreateOpts {
            title: title.to_string(),
            path: (!folder.is_empty()).then(|| format!("{folder}/")),
            template: template.map(str::to_string),
            doc_type: None,
            domain: None,
            tags: vec![],
            body: None,
            operator: self.ctx.cfg.operator.name.clone(),
            inbox: self.ctx.inbox().unwrap_or_else(|_| "inbox".into()),
            director: None,
            template_date: None,
            dry_run: false,
        };
        let written = write::create(&self.ctx.vault.root, &opts).map_err(|e| e.to_string())?;
        self.index_quietly(&written.path);
        Ok(written.path)
    }
    fn periodic(&self, period: Period) -> Result<String, String> {
        let period = match period {
            Period::Daily => write::Period::Daily,
            Period::Weekly => write::Period::Weekly,
            Period::Monthly => write::Period::Monthly,
        };
        let note = write::periodic(&self.ctx.vault.root, period, None, self.ctx.cfg.operator.name.clone())
            .map_err(|e| e.to_string())?;
        if note.created {
            self.index_quietly(&note.path);
        }
        Ok(note.path)
    }
    fn capture(&self, text: &str) -> Result<String, String> {
        let inbox = self.ctx.inbox().unwrap_or_else(|_| "inbox".into());
        let written = write::capture(&self.ctx.vault.root, text, &inbox, self.ctx.cfg.operator.name.clone())
            .map_err(|e| e.to_string())?;
        self.index_quietly(&written.path);
        Ok(written.path)
    }
    fn tags(&self) -> Result<Vec<(String, u64)>, String> {
        let docs = self.documents(None)?;
        let mut counts = std::collections::BTreeMap::new();
        for d in docs {
            for tag in d.tags {
                *counts.entry(tag).or_insert(0u64) += 1;
            }
        }
        let mut out: Vec<(String, u64)> = counts.into_iter().collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(out)
    }
    fn tagged(&self, tag: &str) -> Result<Vec<String>, String> {
        Ok(self.documents(Some(tag))?.into_iter().map(|d| d.path).collect())
    }
    fn tasks(&self) -> Result<Vec<TaskRow>, String> {
        let filter = tasks::Filter { exclude: self.ctx.cfg.agent.task_exclude.clone(), ..Default::default() };
        Ok(tasks::list(&self.ctx.vault.root, &filter)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|t| !t.cancelled)
            .map(|t| TaskRow {
                id: t.id,
                path: t.source_path,
                line: t.line_number,
                content: t.content,
                checked: t.checked,
            })
            .collect())
    }
    fn toggle_task(&self, id: &str) -> Result<bool, String> {
        let task = tasks::toggle(&self.ctx.vault.root, id).map_err(|e| e.to_string())?;
        self.index_quietly(&task.source_path);
        Ok(task.checked)
    }
    fn trash(&self, path: &str) -> Result<String, String> {
        let bucket = ops::trash_bucket(&self.ctx);
        let trashed = write::trash(&self.ctx.vault.root, path, &bucket).map_err(|e| e.to_string())?;
        self.index_quietly(path);
        Ok(trashed.trashed_to)
    }
    fn trash_list(&self) -> Result<Vec<String>, String> {
        Ok(write::trash_list(&self.ctx.vault.root, &ops::trash_bucket(&self.ctx)))
    }
    fn restore(&self, trashed: &str) -> Result<String, String> {
        let bucket = ops::trash_bucket(&self.ctx);
        let restored = write::restore(&self.ctx.vault.root, trashed, &bucket).map_err(|e| e.to_string())?;
        self.index_quietly(&restored.path);
        Ok(restored.path)
    }
    fn changed_paths(&self) -> Vec<String> {
        self.ensure_watcher();
        let mut drained: Vec<String> =
            std::mem::take(&mut *self.changes.lock().unwrap_or_else(|p| p.into_inner()));
        drained.sort();
        drained.dedup();
        drained
    }
    fn terminal_caps(&self) -> Result<lapis_desktop::services::TerminalCaps, String> {
        crate::terminal::caps_for_setting(self.ctx.cfg.terminal.engine.into())
    }
    fn terminal_spawn(
        &self,
        req: &lapis_desktop::services::TerminalSpawnRequest,
    ) -> Result<lapis_desktop::services::TerminalId, String> {
        crate::terminal::with_manager(|manager| manager.spawn(req))
    }
    fn terminal_write(&self, id: lapis_desktop::services::TerminalId, bytes: &[u8]) -> Result<(), String> {
        crate::terminal::with_manager(|manager| manager.write(id, bytes))
    }
    fn terminal_resize(
        &self,
        id: lapis_desktop::services::TerminalId,
        cols: u16,
        rows: u16,
        cell_w_px: u16,
        cell_h_px: u16,
    ) -> Result<(), String> {
        crate::terminal::with_manager(|manager| manager.resize(id, cols, rows, cell_w_px, cell_h_px))
    }
    fn terminal_snapshot(
        &self,
        id: lapis_desktop::services::TerminalId,
    ) -> Result<lapis_desktop::services::TerminalSnapshot, String> {
        crate::terminal::with_manager(|manager| manager.snapshot(id))
    }
    fn terminal_close(&self, id: lapis_desktop::services::TerminalId) -> Result<(), String> {
        crate::terminal::with_manager(|manager| manager.close(id))
    }
    fn terminal_install_nu(&self) -> Result<lapis_desktop::services::NuInstallResult, String> {
        crate::terminal::install_nu::install_nu(&crate::terminal::install_nu::NuInstallOptions::default())
    }
}

impl Service {
    /// One-path index update after a workflow write; the file is already the truth,
    /// so a failure only means search lags until the next build.
    fn index_quietly(&self, path: &str) {
        let _ = self.runtime.block_on(ops::reindex(&self.ctx, path));
    }
    fn documents(&self, tag: Option<&str>) -> Result<Vec<crate::http::Document>, String> {
        self.runtime.block_on(async {
            let backend = self.ctx.backend().map_err(|e| e.to_string())?;
            backend
                .documents(&crate::http::ListParams {
                    domain: None,
                    doc_type: None,
                    status: None,
                    tag: tag.map(str::to_string),
                    prefix: None,
                    limit: 5000,
                    offset: 0,
                    include_archives: false,
                })
                .await
                .map_err(|e| e.to_string())
        })
    }
    /// Recursive vault watch (FSEvents on macOS, inotify directories on Linux).
    /// Access notifications and the index directory are ignored.
    fn ensure_watcher(&self) {
        let mut slot = self.watcher.lock().unwrap_or_else(|p| p.into_inner());
        if slot.is_some() {
            return;
        }
        // Events carry the resolved path (macOS reports /private/var for /var), so
        // strip the canonical root, not the configured spelling.
        let root = self.ctx.vault.root.canonicalize().unwrap_or_else(|_| self.ctx.vault.root.clone());
        let changes = self.changes.clone();
        let watch_root = root.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(event) = res else { return };
            if matches!(event.kind, notify::EventKind::Access(_)) {
                return;
            }
            let mut changes = changes.lock().unwrap_or_else(|p| p.into_inner());
            for path in event.paths {
                let Ok(rel) = path.strip_prefix(&root) else { continue };
                let rel = rel.to_string_lossy().replace('\\', "/");
                if rel.starts_with(".lapis") || rel.is_empty() {
                    continue;
                }
                changes.push(rel);
            }
        });
        if let Ok(mut watcher) = watcher
            && watcher.watch(&watch_root, RecursiveMode::Recursive).is_ok()
        {
            *slot = Some(watcher);
        }
    }
}

#[cfg(test)]
#[path = "desktop_services_tests.rs"]
mod tests;

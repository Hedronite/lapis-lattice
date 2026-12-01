//! The sandboxed Lua plugin host (L1).
//!
//! One Luau state per plugin, and a state is never reused: a chunk that hits a
//! memory or time limit leaves that state behind. Before `sandbox(true)` the
//! host removes `require`, `loadstring`, `getfenv`, `setfenv` and `print`,
//! because the
//! Luau sandbox makes the global table read-only but keeps `require` able to
//! read `.luau` files relative to the chunk name. Plugin files are read as text
//! and loaded with [`ChunkMode::Text`]: Luau does not verify bytecode, so a
//! binary chunk is refused rather than run.
//!
//! There is no host surface yet. A plugin can compute, and nothing it computes
//! reaches the filesystem, a process, the network, the environment or a secret.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mlua::chunk::ChunkMode;
use mlua::{Lua, VmState};
use serde::Serialize;

pub mod manifest;
pub mod snapshot;
pub mod view;

/// Most memory one plugin's state may allocate.
pub const MEMORY_BYTES: usize = 16 * 1024 * 1024;
/// Longest a plugin's top-level chunk may run.
pub const WALL_BUDGET: Duration = Duration::from_millis(300);
/// Interrupt checks allowed before the chunk is stopped. Luau calls the
/// interrupt on every function call and loop back-edge, so this bounds work as
/// well as time.
pub const INSTRUCTIONS: u64 = 4_000_000;

/// Most a plugin file may weigh. Read from metadata before the bytes are read,
/// so a huge file costs a stat, not a heap.
pub const MAX_PLUGIN_BYTES: u64 = 1024 * 1024;

/// The limits a plugin ran under, reported so a failure can be read in context.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Limits {
    pub memory_bytes: usize,
    pub instructions: u64,
    pub wall_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            memory_bytes: MEMORY_BYTES,
            instructions: INSTRUCTIONS,
            wall_ms: WALL_BUDGET.as_millis() as u64,
        }
    }
}

impl Limits {
    fn wall(&self) -> Duration {
        Duration::from_millis(self.wall_ms)
    }
}

/// What became of one plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Status {
    /// The chunk ran to the end inside its limits.
    Ok,
    /// The plugin was refused or failed; `message` is one short line.
    Error { message: String },
}

impl Status {
    pub fn is_ok(&self) -> bool {
        matches!(self, Status::Ok)
    }
}

/// One plugin as `list` and `check` report it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    /// File stem, which is the plugin's name.
    pub name: String,
    pub path: String,
    pub limits: Limits,
    /// The plugin's manifest, when it ships one.
    pub manifest: manifest::Validity,
    #[serde(flatten)]
    pub status: Status,
}

impl Report {
    /// The one human line for this report. Every plugin-supplied string goes
    /// through [`crate::stale::printable`]: a manifest can carry ESC and BEL, and a
    /// plugin can raise an error that does, so a terminal only ever sees text.
    pub fn human_line(&self) -> String {
        let name = crate::stale::printable(&self.name);
        let path = crate::stale::printable(&self.path);
        let manifest = match &self.manifest {
            manifest::Validity::Absent => String::new(),
            manifest::Validity::Valid(m) => format!(
                ", manifest {} {} ({} command(s))",
                crate::stale::printable(&m.name),
                crate::stale::printable(&m.version),
                m.commands.len()
            ),
            manifest::Validity::Invalid { message } => {
                format!(", manifest refused: {}", crate::stale::printable(message))
            }
        };
        match &self.status {
            Status::Ok => format!("ok      {name}  {path}{manifest}"),
            Status::Error { message } => {
                format!("error   {name}  {path}: {}{manifest}", crate::stale::printable(message))
            }
        }
    }
}

/// A plugin file `list` found, before anything is run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub name: String,
    pub path: String,
}

/// Where plugins live: `<config dir>/lapis/plugins`, beside `config.toml`.
/// Never the vault.
pub fn plugins_dir() -> Option<PathBuf> {
    crate::config::config_path().and_then(|p| p.parent().map(|d| d.join("plugins")))
}

/// Every `*.luau` file directly in `dir`, by name. The directory is not walked
/// further: a plugin is a file a person put there.
pub fn discover(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("luau")))
        .filter(|p| p.is_file())
        .collect();
    out.sort();
    out
}

/// [`discover`] as reports `list` prints.
pub fn found(dir: &Path) -> Vec<Found> {
    discover(dir).into_iter().map(|p| Found { name: name_of(&p), path: p.display().to_string() }).collect()
}

fn name_of(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// One line about a plugin, with both the plugin's name and its message
/// escaped: a refusal names a file that may carry ESC or BEL, and a message may
/// come from a plugin. Every refusal, every `Outcome::Failed` line and every
/// stderr line about a plugin is built here.
pub(crate) fn plugin_line(name: &str, message: &str) -> String {
    format!("{}: {}", crate::stale::printable(name), crate::stale::printable(message))
}

/// One short line from an error, so a report stays readable.
pub(crate) fn one_line(error: &mlua::Error) -> String {
    let text = error.to_string();
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("failed").trim();
    let mut out: String = line.chars().take(200).collect();
    if line.chars().count() > 200 {
        out.push('…');
    }
    out
}

/// Whether `path` may be loaded at all: a regular file with extension `ext`
/// whose parent is `dir` itself, or a symlink that resolves to one. A link out
/// of the plugins directory is refused, so `check` cannot be pointed at any
/// file on the machine; a directory, a FIFO or any other non-file is refused
/// before it is read, so a named pipe cannot hang the host; and a file over
/// [`MAX_PLUGIN_BYTES`] is refused from its metadata.
pub(crate) fn allowed(path: &Path, dir: &Path, ext: &str) -> Result<(), String> {
    let plugins = dir.canonicalize().map_err(|e| format!("plugins directory: {e}"))?;
    let link = std::fs::symlink_metadata(path).map(|m| m.file_type().is_symlink()).unwrap_or(false);
    let resolved = path.canonicalize().map_err(|e| format!("cannot resolve the plugin: {e}"))?;
    if !resolved.starts_with(&plugins) {
        return Err(if link {
            "refused: the link resolves outside the plugins directory".into()
        } else {
            "refused: the path is outside the plugins directory".into()
        });
    }
    if resolved.parent() != Some(plugins.as_path()) {
        return Err("refused: plugins live directly in the plugins directory".into());
    }
    if resolved.extension().is_none_or(|e| !e.eq_ignore_ascii_case(ext)) {
        return Err(if ext == "luau" {
            "refused: a plugin is a .luau file".into()
        } else {
            format!("refused: the file is not a .{ext} file")
        });
    }
    let meta = std::fs::metadata(&resolved).map_err(|e| format!("cannot stat the plugin: {e}"))?;
    if !meta.is_file() {
        return Err("refused: the plugin is not a regular file".into());
    }
    if meta.len() > MAX_PLUGIN_BYTES {
        return Err(format!("refused: the plugin is larger than {MAX_PLUGIN_BYTES} bytes"));
    }
    Ok(())
}

/// The one way a file in the plugins directory is read: the guards of
/// [`allowed`] first, then its bytes as UTF-8 text. Nothing reads a plugin file
/// without going through here, so no caller can run, or even see, a file the
/// guards refuse.
pub(crate) fn load_source(path: &Path, dir: &Path, ext: &str) -> Result<String, String> {
    allowed(path, dir, ext)?;
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read the plugin: {e}"))?;
    String::from_utf8(bytes).map_err(|_| "refused: the plugin is not UTF-8 text".to_string())
}

/// Load and run one plugin under `limits`, in its own state.
pub fn check_one(path: &Path, dir: &Path, limits: Limits) -> Report {
    let name = name_of(path);
    let shown = path.display().to_string();
    let manifest = manifest_of(path, dir);
    let error = |message: String| Report {
        name: name.clone(),
        path: shown.clone(),
        limits,
        manifest: manifest.clone(),
        status: Status::Error { message },
    };

    let source = match load_source(path, dir, "luau") {
        Ok(source) => source,
        Err(message) => return error(message),
    };

    let message = |e: mlua::Error| Status::Error { message: one_line(&e) };
    let lua = match sandbox_state(limits) {
        Ok(lua) => lua,
        Err(e) => return Report { name, path: shown, limits, manifest, status: message(e) },
    };

    let chunk = lua.load(&source).set_name(format!("@{}", path.display())).set_mode(ChunkMode::Text);
    let status = match chunk.exec() {
        Ok(()) => Status::Ok,
        Err(e) => message(e),
    };
    // The state is dropped here whatever happened: a state that hit a limit is
    // never reused.
    Report { name, path: shown, limits, manifest, status }
}

/// The manifest beside `path`, validated. `dir` is the plugins directory, so
/// the same guards apply to a manifest as to a plugin.
fn manifest_of(path: &Path, dir: &Path) -> manifest::Validity {
    match manifest::load(path, dir) {
        Ok(None) => manifest::Validity::Absent,
        Ok(Some(m)) => manifest::Validity::Valid(m),
        Err(message) => manifest::Validity::Invalid { message },
    }
}

/// A fresh state under `limits`: the loader globals removed, the global table
/// frozen, the memory cap set and the interrupt armed. The caller keeps the
/// state for one job and drops it.
pub(crate) fn sandbox_state(limits: Limits) -> mlua::Result<Lua> {
    let lua = Lua::new();
    prepare(&lua)?;
    lua.set_memory_limit(limits.memory_bytes)?;
    let started = Instant::now();
    let ticks = Cell::new(0u64);
    let wall = limits.wall();
    let budget = limits.instructions;
    lua.set_interrupt(move |_| {
        let n = ticks.get() + 1;
        ticks.set(n);
        if n > budget {
            return Err(mlua::Error::RuntimeError("plugin stopped: it passed its step budget".into()));
        }
        if started.elapsed() > wall {
            return Err(mlua::Error::RuntimeError("plugin stopped: it passed its time budget".into()));
        }
        Ok(VmState::Continue)
    });
    Ok(lua)
}

/// The globals the sandbox keeps but plugins do not need, removed before
/// `sandbox(true)` freezes the global table.
fn prepare(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    for name in ["require", "loadstring", "getfenv", "setfenv", "print"] {
        globals.set(name, mlua::Value::Nil)?;
    }
    lua.sandbox(true)
}

/// Run every plugin in `dir`, or only `path` (which must sit inside `dir`).
/// Errors in one plugin never stop the next.
pub fn check(dir: &Path, only: Option<&Path>, limits: Limits) -> Vec<Report> {
    match only {
        Some(path) => vec![check_one(path, dir, limits)],
        None => discover(dir).into_iter().map(|p| check_one(&p, dir, limits)).collect(),
    }
}

/// `true` when every report ran cleanly.
pub fn all_ok(reports: &[Report]) -> bool {
    reports.iter().all(|r| r.status.is_ok())
}

#[cfg(test)]
mod tests;

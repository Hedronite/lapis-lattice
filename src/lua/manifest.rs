//! The plugin manifest (L2): declared, validated, never executed.
//!
//! A plugin may ship `<name>.manifest.json` beside `<name>.luau`. The file says
//! what the plugin is called, which app it targets and which commands it maps
//! to a pane, an action or a status line. It is read and validated against this
//! struct and the committed JSON schema; nothing in it is run. `argv` is data:
//! no process is spawned, no binary is resolved, and a path in it is never
//! opened.
//!
//! The loader gets the same guards as the plugin loader: a regular file,
//! directly in the plugins directory, under the 1 MiB cap, and a symlink that
//! resolves outside the directory is refused.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A plugin's declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub app: App,
    pub commands: Vec<Command>,
}

/// The app a manifest targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum App {
    Lapis,
    Phantom,
    Geode,
    Facet,
    Bezel,
    Tops,
}

/// One command the plugin declares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub name: String,
    /// Data only. Never spawned, never resolved.
    pub argv: Vec<String>,
    pub surface: Surface,
}

/// Where a command appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    Pane,
    Action,
    Status,
}

/// What `check` found about a plugin's manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Validity {
    /// No `<name>.manifest.json` beside the plugin.
    Absent,
    Valid(Manifest),
    Invalid {
        message: String,
    },
}

/// `plugins/<name>.manifest.json` for the plugin at `plugin`.
pub fn path_for(plugin: &Path) -> PathBuf {
    let name = plugin.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    plugin.with_file_name(format!("{name}.manifest.json"))
}

/// Load and validate `plugin`'s manifest. `None` when there is no such file;
/// `Some(Err)` when there is one and it is refused.
pub fn load(plugin: &Path, dir: &Path) -> Result<Option<Manifest>, String> {
    let path = path_for(plugin);
    if !path.exists() && std::fs::symlink_metadata(&path).is_err() {
        return Ok(None);
    }
    super::allowed(&path, dir, "json")?;
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read the manifest: {e}"))?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| "refused: the manifest is not UTF-8 text".to_string())?;
    serde_json::from_str::<Manifest>(text).map(Some).map_err(|e| format!("invalid manifest: {e}"))
}

/// The manifest schema, as the committed file carries it. Test-only: the
/// committed file is the artifact, and the test is what keeps them equal.
#[cfg(test)]
pub fn schema() -> String {
    let mut out =
        serde_json::to_string_pretty(&schemars::schema_for!(Manifest)).unwrap_or_else(|_| "{}".to_string());
    out.push('\n');
    out
}

/// Where the committed schema lives, from the crate root.
#[cfg(test)]
pub const SCHEMA_PATH: &str = "schema/plugin-manifest.schema.json";

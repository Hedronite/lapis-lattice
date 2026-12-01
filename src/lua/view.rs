//! The `graph_view` hook (L2): one plugin filters the desktop graph.
//!
//! A plugin may define `graph_view(snapshot)` and return
//! `{ hide = { "<node id>", ... }, labels = { ["<node id>"] = "<text>" } }`.
//! Rust validates the result and turns it into [`Edits`]; the plugin never sees
//! the host's snapshot type and never touches the desktop.
//!
//! One plugin applies: the first in sorted name order that defines the hook.
//! Plugins are not composed, so two hooks cannot fight over a node, and the
//! lookup stops at the first definition whether it succeeds or fails: a plugin
//! that defines `graph_view` owns the view, and its failure leaves the graph
//! unfiltered rather than handing the view to the next plugin.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use lapis_lattice::GraphSnapshot;
use mlua::Value;

use super::{Limits, discover, name_of, sandbox_state};

/// Longest label a hook may set. Longer ones are cut here, not by the font.
pub const MAX_LABEL_CHARS: usize = 120;

/// What a hook asked the desktop to change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edits {
    /// Node ids to leave out of the drawing.
    pub hide: BTreeSet<String>,
    /// Replacement display text, by node id.
    pub labels: BTreeMap<String, String>,
}

/// What running the hook came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// No plugin in the directory defines `graph_view`.
    NoHook,
    /// The hook ran and its answer validated.
    Edits(Edits),
    /// The hook was defined and could not be used; the line names the plugin.
    Failed(String),
}

/// Run `plugin`'s `graph_view` against `snap`, in its own state, under
/// `limits`. The file is read through the guarded loader, so a plugin outside
/// the directory, a link that resolves out of it, a non-`.luau` name or a file
/// over the cap is refused here exactly as `check` refuses it, and is never
/// run. The state is dropped whatever the outcome.
pub fn graph_view(plugin: &Path, dir: &Path, snap: &GraphSnapshot, limits: Limits) -> Outcome {
    let source = match super::load_source(plugin, dir, "luau") {
        Ok(source) => source,
        Err(message) => return Outcome::Failed(super::plugin_line(&name_of(plugin), &message)),
    };
    let lua = match sandbox_state(limits) {
        Ok(lua) => lua,
        Err(e) => return Outcome::Failed(super::plugin_line(&name_of(plugin), &super::one_line(&e))),
    };
    let run = (|| -> mlua::Result<Result<Outcome, String>> {
        lua.load(&source)
            .set_name(format!("@{}", plugin.display()))
            .set_mode(mlua::chunk::ChunkMode::Text)
            .exec()?;
        let hook: Value = lua.globals().get("graph_view")?;
        match hook {
            Value::Nil => Ok(Ok(Outcome::NoHook)),
            Value::Function(f) => {
                let table = super::snapshot::table(&lua, snap)?;
                let returned: Value = f.call(table)?;
                match read_edits(returned, snap)? {
                    Ok(edits) => Ok(Ok(Outcome::Edits(edits))),
                    Err(message) => Ok(Err(super::plugin_line(&name_of(plugin), &message))),
                }
            }
            _ => Ok(Err(super::plugin_line(
                &name_of(plugin),
                &format!("graph_view is {}, not a function", type_name(&hook)),
            ))),
        }
    })();
    match run {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(message)) => Outcome::Failed(message),
        Err(e) => Outcome::Failed(super::plugin_line(&name_of(plugin), &super::one_line(&e))),
    }
}

/// The first plugin in `dir`, sorted by file name, that defines `graph_view`.
///
/// A file the guards refuse is skipped, never run, and never owns the view: the
/// view goes to the first allowed plugin after it. Its refusal is reported — as
/// the outcome when nothing else defines the hook, and on stderr when something
/// does — so a refused file cannot silently change the graph or vanish.
pub fn first(dir: &Path, snap: &GraphSnapshot, limits: Limits) -> Outcome {
    let plugins: Vec<PathBuf> = discover(dir);
    let mut refused: Option<String> = None;
    for plugin in plugins {
        match graph_view(&plugin, dir, snap, limits) {
            Outcome::NoHook => continue,
            Outcome::Edits(edits) => {
                if let Some(line) = refused.take() {
                    eprintln!("lapis plugins: {line}");
                }
                return Outcome::Edits(edits);
            }
            Outcome::Failed(line) => {
                if super::allowed(&plugin, dir, "luau").is_err() {
                    // Refused by the loader: report it and let an allowed plugin own the view.
                    eprintln!("lapis plugins: {line}");
                    refused.get_or_insert(line);
                    continue;
                }
                return Outcome::Failed(line);
            }
        }
    }
    match refused {
        Some(line) => Outcome::Failed(line),
        None => Outcome::NoHook,
    }
}

/// Validate what the hook returned. Unknown ids are dropped, labels are
/// trimmed of control characters and cut to [`MAX_LABEL_CHARS`], and any wrong
/// type is an error naming the field.
fn read_edits(value: Value, snap: &GraphSnapshot) -> mlua::Result<Result<Edits, String>> {
    let known: BTreeSet<&str> = snap.nodes.iter().map(|n| n.id.as_str()).collect();
    let mut edits = Edits::default();
    match value {
        Value::Nil => return Ok(Ok(edits)),
        Value::Table(t) => {
            match t.get::<Value>("hide")? {
                Value::Nil => {}
                Value::Table(list) => {
                    for (i, item) in list.sequence_values::<Value>().enumerate() {
                        match item? {
                            Value::String(s) => {
                                let id = s.to_str()?.to_string();
                                if known.contains(id.as_str()) {
                                    edits.hide.insert(id);
                                }
                            }
                            other => {
                                return Ok(Err(format!(
                                    "graph_view: hide[{i}] is {}, not a node id",
                                    type_name(&other)
                                )));
                            }
                        }
                    }
                }
                other => return Ok(Err(format!("graph_view: hide is {}, not a table", type_name(&other)))),
            }
            match t.get::<Value>("labels")? {
                Value::Nil => {}
                Value::Table(map) => {
                    for pair in map.pairs::<Value, Value>() {
                        let (k, v) = pair?;
                        let Value::String(key) = k else {
                            return Ok(Err(format!(
                                "graph_view: a label key is {}, not a node id",
                                type_name(&k)
                            )));
                        };
                        let Value::String(text) = v else {
                            return Ok(Err(format!(
                                "graph_view: the label for '{}' is {}, not a string",
                                key.to_str()?,
                                type_name(&v)
                            )));
                        };
                        let id = key.to_str()?.to_string();
                        if !known.contains(id.as_str()) {
                            continue;
                        }
                        let label = clean_label(&text.to_str()?);
                        if !label.is_empty() {
                            edits.labels.insert(id, label);
                        }
                    }
                }
                other => return Ok(Err(format!("graph_view: labels is {}, not a table", type_name(&other)))),
            }
        }
        other => return Ok(Err(format!("graph_view: returned {}, not a table", type_name(&other)))),
    }
    Ok(Ok(edits))
}

/// Control characters out, edges trimmed, and a hard cut at
/// [`MAX_LABEL_CHARS`] characters.
pub fn clean_label(text: &str) -> String {
    let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
    let trimmed = filtered.trim();
    let mut out: String = trimmed.chars().take(MAX_LABEL_CHARS).collect();
    if trimmed.chars().count() > MAX_LABEL_CHARS {
        out.push('…');
    }
    out
}

/// The value's own type name, from the engine rather than a match of our own:
/// every arm a hand-written match adds is one more thing to keep true.
fn type_name(v: &Value) -> &'static str {
    v.type_name()
}

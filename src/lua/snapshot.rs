//! A `GraphSnapshot` as a read-only Lua table (L2).
//!
//! The table is a copy: every field is read out of the Rust snapshot and set
//! again, so the snapshot itself is never reachable from Lua. Nothing here
//! hands a userdata or a registry value to the plugin, which is also why a
//! write cannot reach the host even if the freeze were bypassed.
//!
//! The copy is frozen with Luau's `table.freeze`, table by table, so a write to
//! the root or to any nested table raises instead of silently landing somewhere
//! the plugin could read back.

use lapis_lattice::GraphSnapshot;
use mlua::{Lua, Table, Value};

/// Field names, unchanged from the snapshot: a plugin sees the same names the
/// JSON uses.
pub fn table(lua: &Lua, snap: &GraphSnapshot) -> mlua::Result<Table> {
    let root = lua.create_table()?;
    root.set("generated_at", snap.generated_at.as_str())?;
    root.set("vault", snap.vault.as_str())?;
    root.set("truncated", snap.truncated)?;

    let nodes = lua.create_table()?;
    for (i, n) in snap.nodes.iter().enumerate() {
        let t = lua.create_table()?;
        t.set("id", n.id.as_str())?;
        set_opt(&t, "path", n.path.as_deref())?;
        t.set("title", n.title.as_str())?;
        set_opt(&t, "domain", n.domain.as_deref())?;
        set_opt(&t, "kind", n.kind.as_deref())?;
        t.set("degree", n.degree)?;
        t.set("dangling", n.dangling)?;
        set_opt_num(&t, "x", n.x.map(f64::from))?;
        set_opt_num(&t, "y", n.y.map(f64::from))?;
        set_opt(&t, "lang", n.lang.as_deref())?;
        set_opt_num(&t, "rank", n.rank)?;
        nodes.set(i + 1, t)?;
    }
    root.set("nodes", nodes)?;

    let edges = lua.create_table()?;
    for (i, e) in snap.edges.iter().enumerate() {
        let t = lua.create_table()?;
        t.set("src", e.src.as_str())?;
        t.set("dst", e.dst.as_str())?;
        set_opt(&t, "dst_raw", e.dst_raw.as_deref())?;
        t.set("resolved", e.resolved)?;
        t.set(
            "exact",
            match e.exact {
                Some(v) => Value::Boolean(v),
                None => Value::Nil,
            },
        )?;
        set_opt_num(&t, "confidence", e.confidence)?;
        match &e.reasons {
            Some(rs) => {
                let list = lua.create_table()?;
                for (j, r) in rs.iter().enumerate() {
                    list.set(j + 1, r.as_str())?;
                }
                t.set("reasons", list)?;
            }
            None => t.set("reasons", Value::Nil)?,
        }
        set_opt_num(&t, "weight", e.weight.map(f64::from))?;
        edges.set(i + 1, t)?;
    }
    root.set("edges", edges)?;

    freeze(lua, &root)?;
    Ok(root)
}

/// `nil` for `None`, the string otherwise.
fn set_opt(t: &Table, key: &str, value: Option<&str>) -> mlua::Result<()> {
    t.set(key, value)
}

fn set_opt_num(t: &Table, key: &str, value: Option<f64>) -> mlua::Result<()> {
    t.set(key, value)
}

/// Luau's `table.freeze` is shallow, so walk the copy and freeze each table.
/// A frozen table refuses `__newindex`, so a write anywhere raises.
fn freeze(lua: &Lua, root: &Table) -> mlua::Result<()> {
    let globals = lua.globals();
    let table_lib: Table = globals.get("table")?;
    let freeze: mlua::Function = table_lib.get("freeze")?;
    let is_frozen: mlua::Function = table_lib.get("isfrozen")?;
    deep_freeze(&freeze, &is_frozen, root)?;
    Ok(())
}

fn deep_freeze(freeze: &mlua::Function, is_frozen: &mlua::Function, t: &Table) -> mlua::Result<()> {
    let frozen: bool = is_frozen.call(t.clone())?;
    if frozen {
        return Ok(());
    }
    freeze.call::<()>(t.clone())?;
    for pair in t.pairs::<Value, Value>() {
        let (_, v) = pair?;
        if let Value::Table(nested) = v {
            deep_freeze(freeze, is_frozen, &nested)?;
        }
    }
    Ok(())
}

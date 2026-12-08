#![expect(clippy::expect_used, reason = "the index write path operates on a validated schema connection")]
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use regex::Regex;
use rusqlite::{Connection, params};

use crate::graph::parse_wikilinks;
use crate::kinds;
use crate::scope::{self, Scope};
use crate::{Error, IndexReport, Result};

const SKIP: &[&str] = &[".lapis", ".git", ".obsidian", "node_modules", ".venv", "target"];

/// One external-content FTS row, for the 'delete' command in [`forget_path`].
struct FtsRow {
    id: i64,
    text: String,
    path: String,
    heading: Option<String>,
    title: Option<String>,
}

/// Full rebuild, calling `progress(files indexed, files total)` after the walk and
/// after each file, so an interactive caller can show a nonblocking build.
pub fn reindex(conn: &Connection, vault: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<IndexReport> {
    // The vector table carries no foreign key, so nothing cascades when the
    // chunk rows go. Clearing it here is what stops KNN from returning ids that
    // no longer name a chunk.
    crate::sqlite::clear_vectors(conn)?;
    conn.execute_batch("DELETE FROM edges; DELETE FROM chunks; DELETE FROM documents;")?;
    // chunks_fts is an external-content table; the cheapest way to clear it in
    // bulk is to drop and recreate. Single-path updates use the 'delete'
    // command instead (see `forget_path`), which is O(chunks in that file).
    conn.execute_batch("DROP TABLE IF EXISTS chunks_fts;")?;
    crate::sqlite::create_chunks_fts(conn)?;

    let found = walk_checked(vault)?;
    let total = found.len() as u64;
    progress(0, total);
    let mut chunks_n = 0u64;
    for (done, (rel, abs)) in found.iter().enumerate() {
        chunks_n += index_one(conn, abs, rel)?;
        progress(done as u64 + 1, total);
    }
    let files: Vec<String> = found.into_iter().map(|(rel, _)| rel).collect();
    resolve_edges(conn, &files)?;
    crate::sqlite::meta_set(conn, "graph_built", "1")?;
    let documents: u64 =
        conn.query_row("SELECT COUNT(*) FROM documents", [], |r| r.get::<_, i64>(0)).map(|n| n as u64)?;
    let edges: u64 =
        conn.query_row("SELECT COUNT(*) FROM edges", [], |r| r.get::<_, i64>(0)).map(|n| n as u64)?;
    Ok(IndexReport { documents, chunks: chunks_n, edges, embedded: 0, embed_error: None })
}

/// How many indexed paths likely drifted from disk. Zero before the first build.
pub fn stale_count(conn: &Connection, vault: &Path) -> Result<u64> {
    if crate::sqlite::meta_get(conn, "graph_built").as_deref() != Some("1") {
        return Ok(0);
    }
    let on_disk = walk(vault)?;
    let in_scope: HashSet<&str> = on_disk.iter().map(String::as_str).collect();
    let mut indexed = HashSet::new();
    let mut stale = 0u64;
    let mut stmt = conn.prepare("SELECT path, mtime FROM documents")?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .filter_map(|r| r.ok())
        .collect::<Vec<_>>();
    for (rel, stored_mtime) in rows {
        indexed.insert(rel.clone());
        let abs = vault.join(&rel);
        // Gone from disk, or still on disk but now out of scope (a new ignore
        // rule, a folder that became its own vault): stale until a full reindex.
        if !abs.is_file() || !in_scope.contains(rel.as_str()) {
            stale += 1;
            continue;
        }
        let disk_mtime = fs::metadata(&abs)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        if disk_mtime != stored_mtime {
            stale += 1;
        }
    }
    for rel in &on_disk {
        if !indexed.contains(rel) {
            stale += 1;
        }
    }
    Ok(stale)
}

/// Reindex exactly one vault-relative path. A file that no longer exists is
/// dropped from the index. Edge resolution reruns across the vault file list so
/// a new note can satisfy someone else's dangling link, but nothing else is
/// re-read or re-chunked.
pub fn reindex_path(conn: &Connection, vault: &Path, rel: &str) -> Result<IndexReport> {
    let rel = clean_rel(rel)?;
    forget_path(conn, &rel)?;
    let abs = vault.join(&rel);
    let mut documents = 0u64;
    let mut chunks_n = 0u64;
    // A path the index does not cover is only forgotten: saving a file inside an
    // ignored folder or a nested vault must not pull it back in. The read opens
    // the canonical path the check returned.
    if abs.is_file()
        && Scope::load(vault).covers(vault, &rel)
        && let Some(target) = scope::resolves_inside(vault, &abs)
    {
        chunks_n = index_one(conn, &target, &rel)?;
        documents = 1;
    }
    let files = walk(vault)?;
    resolve_edges(conn, &files)?;
    crate::sqlite::meta_set(conn, "graph_built", "1")?;
    let edges: u64 = conn
        .query_row("SELECT COUNT(*) FROM edges WHERE src = ?1", params![rel], |r| r.get::<_, i64>(0))
        .map(|n| n as u64)?;
    Ok(IndexReport { documents, chunks: chunks_n, edges, embedded: 0, embed_error: None })
}

/// Normalize a vault-relative path: `/` separators, no `.` parts. A `..` part
/// or an absolute path is a usage error, so it never reaches the index or a join.
fn clean_rel(rel: &str) -> Result<String> {
    let rel = rel.trim().replace('\\', "/");
    if rel.starts_with('/') || Path::new(&rel).is_absolute() {
        return Err(Error::Usage(format!("path must be vault-relative: {rel}")));
    }
    let mut parts = Vec::new();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(Error::Usage(format!("path escapes the vault: {rel}"))),
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return Err(Error::Usage(format!("path names no file: {rel}")));
    }
    Ok(parts.join("/"))
}

/// Remove one path from documents, chunks, chunks_fts and edges. The FTS rows
/// must be retired with the external-content 'delete' command *before* the
/// chunk rows go, or the index keeps stale postings.
pub(crate) fn forget_path(conn: &Connection, rel: &str) -> Result<()> {
    // Same reason as the full reindex: `vec0` has no cascade of its own, and the
    // chunk ids have to go before the chunks do.
    crate::sqlite::forget_vectors_for_path(conn, rel)?;
    let mut stmt = conn.prepare("SELECT chunk_id, text, path, heading, title FROM chunks WHERE path = ?1")?;
    let rows: Vec<FtsRow> = stmt
        .query_map(params![rel], |r| {
            Ok(FtsRow {
                id: r.get(0)?,
                text: r.get(1)?,
                path: r.get(2)?,
                heading: r.get(3)?,
                title: r.get(4)?,
            })
        })?
        .filter_map(|r| r.ok())
        .collect();
    for row in rows {
        conn.execute(
            "INSERT INTO chunks_fts(chunks_fts, rowid, text, path, heading, title) \
             VALUES('delete',?1,?2,?3,?4,?5)",
            params![row.id, row.text, row.path, row.heading, row.title],
        )?;
    }
    conn.execute("DELETE FROM chunks WHERE path = ?1", params![rel])?;
    conn.execute("DELETE FROM edges WHERE src = ?1", params![rel])?;
    conn.execute("DELETE FROM documents WHERE path = ?1", params![rel])?;
    Ok(())
}

/// Index one file, stored as `rel` and read from `abs`, the path its caller
/// already checked: document row, chunk rows, matching FTS rows, outbound edges.
/// Returns the number of chunks written.
pub(crate) fn index_one(conn: &Connection, abs: &Path, rel: &str) -> Result<u64> {
    let meta = fs::metadata(abs)?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let text = read_lossy(abs);
    let kind = kinds::kind_for(rel).unwrap_or(kinds::MARKDOWN);
    // Markdown keeps its frontmatter split; HTML and YAML each know how to give
    // up a title, metadata and heading-shaped chunks of their own.
    let (fm, body, chunks) = match kind {
        kinds::HTML => {
            let e = kinds::extract_html(&text);
            let mut m = e.meta;
            if let Some(t) = e.title.clone() {
                m.insert("title".into(), t);
            }
            (m, e.body, e.chunks)
        }
        kinds::YAML => {
            let e = kinds::extract_yaml(&text);
            (e.meta, e.body, e.chunks)
        }
        _ => {
            let (fm, body) = split_frontmatter(&text);
            let chunks = chunk_body(&body);
            (fm, body, chunks)
        }
    };
    let title = fm.get("name").or_else(|| fm.get("title")).cloned().or_else(|| h1(&body));
    let domain = rel.split('/').next().filter(|s| *s != rel).map(str::to_string);
    let doc_type = fm.get("type").cloned().or_else(|| fm.get("doc_type").cloned());
    let status = fm.get("status").cloned();
    let priority = fm.get("priority").cloned();
    let tags_json = tags_json(fm.get("tags"));
    conn.execute(
        "INSERT OR REPLACE INTO documents(path,title,domain,doc_type,status,priority,tags_json,mtime,hash,kind,size)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![rel, title, domain, doc_type, status, priority, tags_json, mtime, hash(&text), kind, meta.len() as i64],
    )?;
    let mut n = 0u64;
    for (i, (heading, chunk)) in chunks.into_iter().enumerate() {
        conn.execute(
            "INSERT INTO chunks(path, chunk_index, heading, text, title) VALUES(?1,?2,?3,?4,?5)",
            params![rel, i as i64, heading, chunk, title],
        )?;
        let id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO chunks_fts(rowid, text, path, heading, title) VALUES(?1,?2,?3,?4,?5)",
            params![id, chunk, rel, heading, title],
        )?;
        n += 1;
    }
    for link in parse_wikilinks(&body) {
        conn.execute(
            "INSERT INTO edges(src, dst_raw, dst_path, alias, anchor, resolved) VALUES(?1,?2,NULL,?3,?4,0)",
            params![rel, link.target, link.alias, link.anchor],
        )?;
    }
    Ok(n)
}

fn walk(root: &Path) -> Result<Vec<String>> {
    Ok(walk_checked(root)?.into_iter().map(|(rel, _)| rel).collect())
}

/// Every indexable file with the path the walk checked: a linked file's
/// canonical target, or the entry itself.
pub(crate) fn walk_checked(root: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    // If the root cannot be canonicalized, the raw root stands in. That fails
    // closed: a link's canonical target never `starts_with` a lexical root, so
    // linked files are dropped, not let through.
    let canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    walk_inner(root, root, &canon, &Scope::load(root), &mut out)?;
    out.sort();
    Ok(out)
}

fn walk_inner(
    root: &Path,
    dir: &Path,
    canon: &Path,
    scope: &Scope,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<()> {
    for ent in fs::read_dir(dir)? {
        let ent = ent?;
        let name = ent.file_name();
        let name = name.to_string_lossy();
        if SKIP.iter().any(|s| *s == name.as_ref()) {
            continue;
        }
        let path = ent.path();
        let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        // The entry itself, not what a link points at. A linked folder is never
        // walked: its notes are indexed where they really live, and it can neither
        // lead out of the vault nor loop back on itself. A linked file is indexed
        // only when it resolves inside the vault.
        if ent.file_type()?.is_symlink() {
            let Ok(target) = path.canonicalize() else { continue };
            if target.is_file()
                && target.starts_with(canon)
                && kinds::kind_for(&name).is_some()
                && !scope.ignores(&rel, false)
            {
                out.push((rel, target));
            }
            continue;
        }
        if path.is_dir() {
            // Pruned whole: a nested vault keeps its own index, and an ignored
            // folder is not read at all.
            if SKIP.iter().any(|s| path.ends_with(s))
                || scope::is_nested_vault(&path)
                || scope.ignores(&rel, true)
            {
                continue;
            }
            walk_inner(root, &path, canon, scope, out)?;
        } else if kinds::kind_for(&name).is_some() && !scope.ignores(&rel, false) {
            out.push((rel, path));
        }
    }
    Ok(())
}

fn read_lossy(p: &Path) -> String {
    let mut f = match fs::File::open(p) {
        Ok(f) => f,
        Err(_) => return String::new(),
    };
    let mut b = Vec::new();
    let _ = f.read_to_end(&mut b);
    String::from_utf8_lossy(&b).into_owned()
}

fn split_frontmatter(text: &str) -> (std::collections::BTreeMap<String, String>, String) {
    let mut map = std::collections::BTreeMap::new();
    let t = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"));
    let Some(rest) = t else { return (map, text.to_string()) };
    let Some(end) = rest.find("\n---") else { return (map, text.to_string()) };
    let yaml = &rest[..end];
    let body = rest[end + 4..].trim_start_matches('\n').to_string();
    for line in yaml.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let v = v.trim().trim_matches('"').trim_matches('\'').to_string();
            if !k.trim().is_empty() {
                map.insert(k.trim().to_string(), v);
            }
        }
    }
    (map, body)
}

fn tags_json(raw: Option<&String>) -> String {
    let Some(raw) = raw else { return "[]".into() };
    let s = raw.trim();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(s)
        && v.is_array()
    {
        return serde_json::to_string(&v).unwrap_or_else(|_| "[]".into());
    }
    let inner = s.trim().trim_start_matches('[').trim_end_matches(']');
    let tags: Vec<String> = inner
        .split(',')
        .map(|t| t.trim().trim_matches('"').trim_matches('\'').to_string())
        .filter(|t| !t.is_empty())
        .collect();
    serde_json::to_string(&tags).unwrap_or_else(|_| "[]".into())
}

fn h1(body: &str) -> Option<String> {
    body.lines().find_map(|l| l.strip_prefix("# ").map(|s| s.trim().to_string()))
}

fn hash(text: &str) -> String {
    // cheap stable fingerprint; not a crypto hash
    format!(
        "{:016x}",
        (text.len() as u64).wrapping_mul(0x9E37)
            ^ text.bytes().fold(0u64, |a, b| a.rotate_left(5) ^ u64::from(b))
    )
}

fn chunk_body(body: &str) -> Vec<(Option<String>, String)> {
    let mut chunks = Vec::new();
    let mut heading: Option<String> = None;
    let mut buf = String::new();
    for line in body.lines() {
        if let Some(h) = line.strip_prefix("# ") {
            if !buf.trim().is_empty() {
                chunks.push((heading.take(), std::mem::take(&mut buf)));
            }
            heading = Some(h.trim().to_string());
            buf.push_str(line);
            buf.push('\n');
        } else {
            buf.push_str(line);
            buf.push('\n');
        }
    }
    if !buf.trim().is_empty() {
        chunks.push((heading, buf));
    }
    if chunks.is_empty() {
        chunks.push((None, body.to_string()));
    }
    chunks
}

pub(crate) fn resolve_edges(conn: &Connection, files: &[String]) -> Result<()> {
    let re = Regex::new(r"(?i)^(?:.*/)?([^/]+?)(?:\.md)?$").expect("stem");
    let mut upd = conn.prepare("UPDATE edges SET dst_path = ?1, resolved = 1 WHERE rowid = ?2")?;
    let mut sel = conn.prepare("SELECT rowid, dst_raw FROM edges WHERE resolved = 0")?;
    let rows: Vec<(i64, String)> =
        sel.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|r| r.ok()).collect();
    for (id, raw) in rows {
        let want = raw.trim().trim_end_matches(".md");
        let exact = format!("{want}.md");
        let hit =
            files.iter().find(|f| f.as_str() == exact || f.trim_end_matches(".md") == want).cloned().or_else(
                || {
                    let stem = re.captures(want).and_then(|c| c.get(1)).map(|m| m.as_str().to_string());
                    let stem = stem.unwrap_or_else(|| want.to_string());
                    let matches: Vec<_> = files
                        .iter()
                        .filter(|f| {
                            PathBuf::from(*f)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .is_some_and(|s| s.eq_ignore_ascii_case(&stem))
                        })
                        .cloned()
                        .collect();
                    if matches.len() == 1 { matches.into_iter().next() } else { None }
                },
            );
        if let Some(path) = hit {
            upd.execute(params![path, id])?;
        }
    }
    Ok(())
}

#![expect(clippy::expect_used, reason = "test fixtures operate on known-good graph data")]
//! The serialized whole-vault snapshot must stay byte-identical to the base
//! commit's. The golden file is generated from this same fixture vault at the
//! commit before the shared graph crate moved out.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

fn unique_dir(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("lapis-graph-golden-{tag}-{}-{n}-{seq}", std::process::id()))
}

/// Replace a string-valued field's contents, leaving every other byte alone.
fn mask(text: &str, key: &str, value: &str) -> String {
    let needle = format!("\"{key}\": \"");
    let start = text.find(&needle).unwrap_or_else(|| panic!("no `{key}` field")) + needle.len();
    let end = start + text[start..].find('"').expect("closing quote");
    let mut out = String::with_capacity(text.len() + value.len());
    out.push_str(&text[..start]);
    out.push_str(value);
    out.push_str(&text[end..]);
    out
}

fn normalize(text: &str) -> String {
    // The clock and the checkout path are the only machine-dependent fields.
    mask(&mask(text, "generated_at", "1970-01-01T00:00:00Z"), "vault", "<vault>")
}

#[test]
fn snapshot_serializes_byte_identically_to_the_base_golden() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let vault = crate_dir.join("../../testdata/vault");
    let index = unique_dir("index");
    let mut engine = lapis_lattice::Engine::open_in(&vault, &index, None).unwrap();
    engine.reindex().unwrap();
    let snap = engine.graph_snapshot().unwrap();

    let got = normalize(&serde_json::to_string_pretty(&snap).unwrap());
    let golden_path = crate_dir.join("testdata/graph-snapshot.golden.json");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&golden_path, format!("{got}\n")).unwrap();
    }
    let want = std::fs::read_to_string(&golden_path).unwrap();
    assert_eq!(got.trim_end(), want.trim_end(), "the snapshot wire shape changed");
    let _ = std::fs::remove_dir_all(&index);
}

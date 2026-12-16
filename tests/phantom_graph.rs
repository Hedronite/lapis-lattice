//! G1a (G1-1 through G1-12): typed Phantom v0.4.0 code-graph client tests.
//! Phantom runs as stub scripts; fixtures under testdata/phantom-v040 are
//! sanitized v0.4.0 envelopes with synthetic repository keys.

#![cfg(unix)]

#[path = "../src/phantom/discover.rs"]
pub mod discover;
#[path = "../src/phantom/envelope.rs"]
pub mod envelope;
#[path = "../src/phantom/run.rs"]
pub mod run;
pub mod client {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/phantom/client.rs"));
}

use std::error::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use client::{
    ClientError, CodeGranularity, CodeGraphRequest, fetch_graph, fetch_show, format_file_preview,
    format_show_preview, list_repos,
};
use envelope::ParseError;
use lapis_lattice::GraphNode;
use run::RunError;
use serde_json::{Value, json};

fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn temp_dir(name: &str) -> PathBuf {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("lapis-phantom-graph-{name}-{}-{seq}", std::process::id()));
    drop(std::fs::remove_dir_all(&d));
    std::fs::create_dir_all(&d).expect("create temp dir");
    d.canonicalize().expect("canonical temp dir")
}

fn script(name: &str, body: &str) -> PathBuf {
    let bin = temp_dir(name).join(discover::BINARY);
    std::fs::write(&bin, format!("#!/bin/sh\n[ \"$1\" = --warm ] && exit 0\n{body}\n")).expect("write stub");
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod stub");
    bin
}

fn stub(name: &str, stdout: &str) -> PathBuf {
    assert!(!stdout.contains('\''), "fixture must not contain a single quote");
    script(name, &format!("printf '%s' '{stdout}'"))
}

fn logged(name: &str, stdout: &str) -> (PathBuf, PathBuf) {
    assert!(!stdout.contains('\''), "fixture must not contain a single quote");
    let dir = temp_dir(name);
    let bin = dir.join(discover::BINARY);
    let log = dir.join("calls");
    let body = format!(
        "#!/bin/sh\n[ \"$1\" = --warm ] && exit 0\nprintf '%s\\n' \"$*\" >> '{}'\nprintf '%s' '{stdout}'\n",
        log.display()
    );
    std::fs::write(&bin, body).expect("write stub");
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod stub");
    (bin, log)
}

fn calls(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log).map(|s| s.lines().map(str::to_owned).collect()).unwrap_or_default()
}

fn warm(bin: &Path) {
    let status = std::process::Command::new(bin).arg("--warm").status().expect("warm stub");
    assert!(status.success(), "warming stub failed: {status}");
}

fn req(repo_key: &str, kind: CodeGranularity) -> CodeGraphRequest {
    CodeGraphRequest { repo_key: repo_key.to_owned(), kind, focus: None, depth: 2, max_nodes: 100 }
}

// ------------------------------------------------------------------ G1-1

#[test]
fn g1_1_list_repos_keeps_stale_and_filters_orphans() {
    let _guard = serial();
    let (bin, log) = logged("g1-1", include_str!("../testdata/phantom-v040/repos.json"));
    warm(&bin);
    let repos = list_repos(&bin).expect("repos parse");
    let keys: Vec<&str> = repos.iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["demo-rust-01234567", "demo-ts-89abcdef", "demo-empty-33333333"]);
    let rust = repos.first().expect("first repo");
    assert_eq!((rust.stale, rust.files, rust.symbols), (false, 12, 345));
    let ts = repos.get(1).expect("second repo");
    assert_eq!((ts.stale, ts.files, ts.symbols), (true, 48, 1112));
    let empty = repos.get(2).expect("third repo");
    assert_eq!((empty.stale, empty.files, empty.symbols), (false, 0, 0));
    assert_eq!(calls(&log), ["--json repos"]);
}

#[test]
fn g1_1b_list_repos_maps_remote_and_decode_errors() {
    let _guard = serial();
    let not_found =
        r#"{"ok":false,"data":null,"error":{"kind":"no_index","message":"no index","exit":2},"schema":1}"#;
    let bin = stub("g1-1-err", not_found);
    warm(&bin);
    let err = list_repos(&bin).expect_err("remote error");
    assert!(matches!(err, ClientError::Remote { exit: 2, .. }), "unexpected {err:?}");

    for (name, raw) in [
        ("g1-1-nodata", r#"{"ok":true,"data":null,"error":null,"schema":1}"#),
        ("g1-1-badshape", r#"{"ok":true,"data":{"repos":{}},"error":null,"schema":1}"#),
        ("g1-1-badrow", r#"{"ok":true,"data":{"repos":[{"key":"x"}]},"error":null,"schema":1}"#),
    ] {
        let bin = stub(name, raw);
        warm(&bin);
        let err = list_repos(&bin).expect_err("decode error");
        assert!(matches!(err, ClientError::Decode(_)), "{name}: unexpected {err:?}");
    }
}

// ------------------------------------------------------------------ G1-2

#[test]
fn g1_2_fetch_graph_parses_file_fixture() {
    let _guard = serial();
    let (bin, log) = logged("g1-2-file", include_str!("../testdata/phantom-v040/graph-file.json"));
    warm(&bin);
    let reply = fetch_graph(&bin, &req("demo-rust-01234567", CodeGranularity::File)).expect("graph parse");
    assert_eq!(reply.snapshot.nodes.len(), 2);
    assert_eq!(reply.snapshot.vault, "demo-rust-01234567");
    let first = reply.snapshot.nodes.first().expect("first node");
    assert_eq!(first.lang.as_deref(), Some("rust"));
    assert_eq!(first.rank, Some(0.42));
    assert_eq!(reply.snapshot.edges.len(), 1);
    assert!(!reply.exact);
    assert!(reply.stale);
    let reasons: Vec<(&str, Option<u64>)> =
        reply.reasons.iter().map(|r| (r.reason.as_str(), r.count)).collect();
    assert_eq!(reasons, [("unresolved_refs", Some(6486)), ("trait_dispatch", None)]);
    assert_eq!(calls(&log), ["--json graph --repo=demo-rust-01234567 --kind=file --depth=2 --max-nodes=100"]);
}

#[test]
fn g1_2b_fetch_graph_parses_symbol_fixture_langs_ranks_and_edges() {
    let _guard = serial();
    let (bin, log) = logged("g1-2-sym", include_str!("../testdata/phantom-v040/graph-symbol.json"));
    warm(&bin);
    let mut request = req("demo-rust-01234567", CodeGranularity::Symbol);
    request.depth = 1;
    request.max_nodes = 2000;
    let reply = fetch_graph(&bin, &request).expect("symbol graph parse");
    let nodes: Vec<(&str, Option<&str>, Option<f64>)> =
        reply.snapshot.nodes.iter().map(|n| (n.id.as_str(), n.lang.as_deref(), n.rank)).collect();
    assert_eq!(
        nodes,
        [
            ("crates/core/src/lib.rs#Gate#struct#0", Some("rust"), Some(0.75)),
            ("cmd/serve/main.go#Serve#function#0", Some("go"), Some(0.3)),
            ("web/src/app.ts#render#function#0", Some("ts"), Some(0.2)),
        ]
    );
    let first = reply.snapshot.edges.first().expect("exact edge");
    assert_eq!((first.exact, first.confidence, first.weight), (Some(true), Some(1.0), Some(4)));
    assert_eq!(first.reasons, None);
    let second = reply.snapshot.edges.get(1).expect("inexact edge");
    assert_eq!((second.exact, second.confidence, second.weight), (Some(false), Some(0.65), Some(2)));
    assert_eq!(
        second.reasons.as_deref(),
        Some(["trait_dispatch".to_owned(), "unresolved_refs".to_owned()].as_slice())
    );
    assert!(reply.exact);
    assert!(!reply.stale);
    assert!(reply.reasons.is_empty());
    assert_eq!(
        calls(&log),
        ["--json graph --repo=demo-rust-01234567 --kind=symbol --depth=1 --max-nodes=2000"]
    );
}

#[test]
fn g1_2c_fetch_graph_defaults_missing_exact_reasons_and_stale() {
    let _guard = serial();
    let raw = r#"{"ok":true,"data":{"generated_at":"2026-11-30T00:00:00Z","vault":"demo-rust-01234567","truncated":false,"nodes":[],"edges":[]},"error":null,"schema":1}"#;
    let bin = stub("g1-2c", raw);
    warm(&bin);
    let reply = fetch_graph(&bin, &req("demo-rust-01234567", CodeGranularity::File)).expect("minimal graph");
    assert!(!reply.exact);
    assert!(!reply.stale);
    assert!(reply.reasons.is_empty());
    assert!(reply.snapshot.nodes.is_empty());
    assert!(reply.snapshot.edges.is_empty());
}

// ------------------------------------------------------------------ G1-3

#[test]
fn g1_3_fetch_graph_tolerates_null_counts_unknown_reasons_and_truncation() {
    let _guard = serial();
    let (bin, _) = logged("g1-3", include_str!("../testdata/phantom-v040/graph-truncated.json"));
    warm(&bin);
    let reply = fetch_graph(&bin, &req("demo-ts-89abcdef", CodeGranularity::Symbol)).expect("graph parse");
    assert!(reply.snapshot.truncated);
    assert!(!reply.exact);
    assert!(reply.stale);
    let reasons: Vec<(&str, Option<u64>)> =
        reply.reasons.iter().map(|r| (r.reason.as_str(), r.count)).collect();
    assert_eq!(
        reasons,
        [("truncated", None), ("typescript_dynamic_import", None), ("future_reason_not_in_v040", Some(7)),]
    );
    let node = reply.snapshot.nodes.first().expect("truncated node");
    assert_eq!(node.lang.as_deref(), Some("ts"));
}

// ------------------------------------------------------------------ G1-4

#[test]
fn g1_4_fetch_graph_ok_false_is_a_typed_remote_error() {
    let _guard = serial();
    for exit in 2..=6i64 {
        for (shape, data) in [("null", json!(null)), ("dym", json!({"did_you_mean": []}))] {
            let kind = format!("kind{exit}");
            let raw = json!({
                "schema": 1, "ok": false, "data": data,
                "error": {"kind": kind, "message": "boom", "exit": exit}
            })
            .to_string();
            let bin = stub(&format!("g1-4-{exit}-{shape}"), &raw);
            warm(&bin);
            let err =
                fetch_graph(&bin, &req("demo-rust-01234567", CodeGranularity::File)).expect_err("remote");
            assert!(
                matches!(&err, ClientError::Remote { kind: got_kind, message, exit: got_exit }
                    if got_kind == &kind && message == "boom" && *got_exit == exit),
                "unexpected {err:?}"
            );
        }
    }
}

#[test]
fn g1_4b_fetch_graph_rejects_bad_data_as_a_typed_decode_error() {
    let _guard = serial();
    let cases = [
        ("g1-4-nodata", r#"{"ok":true,"data":null,"error":null,"schema":1}"#),
        (
            "g1-4-partial",
            r#"{"ok":true,"data":{"generated_at":"2026-11-30T00:00:00Z"},"error":null,"schema":1}"#,
        ),
        (
            "g1-4-badreasons",
            r#"{"ok":true,"data":{"generated_at":"x","vault":"demo-rust-01234567","truncated":false,"nodes":[],"edges":[],"reasons":[{"reason":"x","count":"many"}]},"error":null,"schema":1}"#,
        ),
    ];
    for (name, raw) in cases {
        let bin = stub(name, raw);
        warm(&bin);
        let err = fetch_graph(&bin, &req("demo-rust-01234567", CodeGranularity::File)).expect_err("decode");
        assert!(matches!(err, ClientError::Decode(_)), "{name}: unexpected {err:?}");
    }
}

// ------------------------------------------------------------------ G1-5

#[test]
fn g1_5_fetch_show_uses_id_flag_and_formats_preview() {
    let _guard = serial();
    let (bin, log) = logged("g1-5", include_str!("../testdata/phantom-v040/show-symbol.json"));
    warm(&bin);
    let key = "crates/core/src/lib.rs#Gate#struct#0";
    let show = fetch_show(&bin, "demo-rust-01234567", key).expect("show parse");
    assert_eq!(show.display, "crates/core/src/lib.rs::Gate");
    assert_eq!(show.kind, "struct");
    assert_eq!(show.path, "crates/core/src/lib.rs");
    assert_eq!(show.line, 42);
    assert_eq!(show.signature.as_deref(), Some("pub struct Gate { threshold: f64 }"));
    assert_eq!(show.doc_summary, None);
    assert_eq!((show.callers, show.callees, show.unresolved_calls), (3, 5, 2));
    assert!(show.stale);
    assert_eq!(calls(&log), [format!("--json show --repo=demo-rust-01234567 --id={key}")]);
    assert_eq!(
        format_show_preview(&show),
        "crates/core/src/lib.rs::Gate [struct]\ncrates/core/src/lib.rs:42\npub struct Gate { threshold: f64 }\ncallers: 3 callees: 5 unresolved: 2\nstale"
    );
}

#[test]
fn g1_5b_fetch_show_tolerates_missing_optionals_and_formats_doc() {
    let _guard = serial();
    let raw = json!({
        "schema": 1, "ok": true, "error": null, "meta": {"stale": false},
        "data": {
            "symbol": {
                "name": "tiny", "qual_name": "", "kind": "function",
                "path": "src/tiny.rs", "line": 7, "doc_summary": "Does one thing."
            },
            "members": {"hits": []},
            "callers": {"count": 1},
            "callees": {"count": 0, "hits": []}
        }
    })
    .to_string();
    let bin = stub("g1-5b", &raw);
    warm(&bin);
    let show = fetch_show(&bin, "demo-rust-01234567", "src/tiny.rs#tiny#function#0").expect("show parse");
    assert_eq!(show.display, "tiny");
    assert_eq!(show.signature, None);
    assert_eq!(show.doc_summary.as_deref(), Some("Does one thing."));
    assert_eq!((show.callers, show.callees, show.unresolved_calls), (1, 0, 0));
    assert!(!show.stale);
    assert_eq!(
        format_show_preview(&show),
        "tiny [function]\nsrc/tiny.rs:7\nDoes one thing.\ncallers: 1 callees: 0 unresolved: 0"
    );
}

#[test]
fn g1_5c_fetch_show_maps_remote_and_decode_errors() {
    let _guard = serial();
    let raw = json!({
        "schema": 1, "ok": false, "data": {"did_you_mean": []},
        "error": {"kind": "not_found", "message": "no symbol", "exit": 3}
    })
    .to_string();
    let bin = stub("g1-5c-remote", &raw);
    warm(&bin);
    let err = fetch_show(&bin, "demo-rust-01234567", "missing").expect_err("remote");
    assert!(matches!(err, ClientError::Remote { exit: 3, .. }), "unexpected {err:?}");

    let bin = stub("g1-5c-decode", r#"{"ok":true,"data":{"symbol":{}},"error":null,"schema":1}"#);
    warm(&bin);
    let err = fetch_show(&bin, "demo-rust-01234567", "missing").expect_err("decode");
    assert!(matches!(err, ClientError::Decode(_)), "unexpected {err:?}");
}

#[test]
fn g1_5d_fetch_show_uses_name_when_qual_name_absent_and_defaults_counts() {
    let _guard = serial();
    let raw = json!({
        "schema": 1, "ok": true, "error": null,
        "data": {
            "symbol": {"name": "bare", "kind": "function", "path": "src/bare.rs", "line": 1},
            "callers": {},
            "callees": {}
        }
    })
    .to_string();
    let bin = stub("g1-5d", &raw);
    warm(&bin);
    let show = fetch_show(&bin, "demo-rust-01234567", "src/bare.rs#bare#function#0").expect("bare show");
    assert_eq!(show.display, "bare");
    assert_eq!(show.signature, None);
    assert_eq!(show.doc_summary, None);
    assert_eq!((show.callers, show.callees, show.unresolved_calls), (0, 0, 0));
    assert!(!show.stale);
    assert_eq!(
        format_show_preview(&show),
        "bare [function]\nsrc/bare.rs:1\ncallers: 0 callees: 0 unresolved: 0"
    );
}

// ------------------------------------------------------------------ G1-6

#[test]
fn g1_6_format_file_preview_is_local_and_complete() {
    let node = GraphNode {
        id: "crates/core/src/lib.rs".to_owned(),
        path: Some("crates/core/src/lib.rs".to_owned()),
        title: "crates/core/src/lib.rs".to_owned(),
        domain: None,
        kind: Some("file".to_owned()),
        degree: 4,
        dangling: false,
        x: None,
        y: None,
        lang: Some("rust".to_owned()),
        rank: Some(0.125),
    };
    let text = format_file_preview(&node, 3, 7);
    assert_eq!(
        text,
        "crates/core/src/lib.rs\nkind: file\npath: crates/core/src/lib.rs\nlang: rust\ndegree: 4\nrank: 0.1250\nlinks: 3 incoming, 7 outgoing"
    );
}

#[test]
fn g1_6b_format_file_preview_handles_missing_optionals() {
    let node = GraphNode {
        id: "vendor/x".to_owned(),
        path: None,
        title: "vendor/x".to_owned(),
        domain: None,
        kind: None,
        degree: 0,
        dangling: true,
        x: None,
        y: None,
        lang: None,
        rank: None,
    };
    let text = format_file_preview(&node, 0, 0);
    assert_eq!(
        text,
        "vendor/x\nkind: file\npath: vendor/x\nlang: unknown\ndegree: 0\nrank: n/a\nlinks: 0 incoming, 0 outgoing"
    );
}

// ------------------------------------------------------------------ G1-7

#[test]
fn g1_7_invalid_repo_keys_are_refused_before_spawn() {
    let _guard = serial();
    let (bin, log) = logged("g1-7", include_str!("../testdata/phantom-v040/graph-file.json"));
    warm(&bin);
    let long = "a".repeat(129);
    let mut bad: Vec<String> =
        ["-evil", "../x", "a/b", "a\\b", "a\0b", "a\nb", "a..b", "", ".hidden", "bad key", "é"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
    bad.push(long);
    for key in &bad {
        let err = fetch_graph(&bin, &req(key, CodeGranularity::File)).expect_err("invalid repo key");
        assert!(matches!(err, ClientError::InvalidArg(_)), "{key:?}: unexpected {err:?}");
        let err = fetch_show(&bin, key, "ok").expect_err("invalid repo key");
        assert!(matches!(err, ClientError::InvalidArg(_)), "{key:?}: unexpected {err:?}");
    }
    assert!(calls(&log).is_empty(), "invalid repo keys must not spawn");
}

#[test]
fn g1_7b_invalid_focus_and_stable_key_are_refused_before_spawn() {
    let _guard = serial();
    let (bin, log) = logged("g1-7b", include_str!("../testdata/phantom-v040/graph-file.json"));
    warm(&bin);
    let long = "x".repeat(1025);
    let mut bad_focus: Vec<String> =
        ["", "a\0b", "a\nb", "a\rb", "a\u{1}b"].iter().map(|s| (*s).to_owned()).collect();
    bad_focus.push(long);
    for focus in &bad_focus {
        let mut request = req("demo-rust-01234567", CodeGranularity::Symbol);
        request.focus = Some(focus.to_owned());
        let err = fetch_graph(&bin, &request).expect_err("invalid focus");
        assert!(matches!(err, ClientError::InvalidArg(_)), "{focus:?}: unexpected {err:?}");
    }
    for key in &bad_focus {
        let err = fetch_show(&bin, "demo-rust-01234567", key).expect_err("invalid stable key");
        assert!(matches!(err, ClientError::InvalidArg(_)), "{key:?}: unexpected {err:?}");
    }
    assert!(calls(&log).is_empty(), "invalid focus/stable keys must not spawn");
}

#[test]
fn g1_7c_leading_dash_focus_and_id_travel_as_equals_flags() {
    let _guard = serial();
    let (bin, log) = logged("g1-7c-graph", include_str!("../testdata/phantom-v040/graph-file.json"));
    warm(&bin);
    let mut request = req("demo-rust-01234567", CodeGranularity::File);
    request.focus = Some("-bad".to_owned());
    fetch_graph(&bin, &request).expect("leading-dash focus");
    assert_eq!(
        calls(&log),
        ["--json graph --repo=demo-rust-01234567 --kind=file --focus=-bad --depth=2 --max-nodes=100"]
    );

    let (show_bin, show_log) =
        logged("g1-7c-show", include_str!("../testdata/phantom-v040/show-symbol.json"));
    warm(&show_bin);
    fetch_show(&show_bin, "demo-rust-01234567", "-bad").expect("leading-dash id");
    assert_eq!(calls(&show_log), ["--json show --repo=demo-rust-01234567 --id=-bad"]);
}

#[test]
fn g1_7d_max_length_repo_key_focus_and_id_are_accepted() {
    let _guard = serial();
    let key = "a".repeat(128);
    let text = "x".repeat(1024);
    let (bin, log) = logged("g1-7d-graph", include_str!("../testdata/phantom-v040/graph-file.json"));
    warm(&bin);
    let mut request = req(&key, CodeGranularity::File);
    request.focus = Some(text.clone());
    fetch_graph(&bin, &request).expect("max-length graph args");
    assert_eq!(
        calls(&log),
        [format!("--json graph --repo={key} --kind=file --focus={text} --depth=2 --max-nodes=100")]
    );
    let (show_bin, show_log) =
        logged("g1-7d-show", include_str!("../testdata/phantom-v040/show-symbol.json"));
    warm(&show_bin);
    fetch_show(&show_bin, &key, &text).expect("max-length show args");
    assert_eq!(calls(&show_log), [format!("--json show --repo={key} --id={text}")]);
}

// ------------------------------------------------------------------ G1-8

#[test]
fn g1_8_depth_and_max_nodes_are_clamped_before_spawn() {
    let _guard = serial();
    let (bin, log) = logged("g1-8", include_str!("../testdata/phantom-v040/graph-file.json"));
    warm(&bin);
    let cases = [
        (0u8, 0usize, 1u8, 1usize),
        (1, 1, 1, 1),
        (5, 2000, 5, 2000),
        (6, 2001, 5, 2000),
        (255, usize::MAX, 5, 2000),
    ];
    for &(depth, max_nodes, _, _) in &cases {
        let mut request = req("demo-rust-01234567", CodeGranularity::File);
        request.depth = depth;
        request.max_nodes = max_nodes;
        fetch_graph(&bin, &request).expect("clamped graph");
    }
    let lines = calls(&log);
    assert_eq!(lines.len(), cases.len(), "one spawn per clamped request");
    for (line, &(_, _, want_depth, want_max)) in lines.iter().zip(cases.iter()) {
        let expected = format!(
            "--json graph --repo=demo-rust-01234567 --kind=file --depth={want_depth} --max-nodes={want_max}"
        );
        assert_eq!(line, &expected);
    }
}

// ------------------------------------------------------------------ G1-9

#[test]
fn g1_9_graph_caps_and_timeouts_are_explicit() {
    assert_eq!(run::STDOUT_CAP, 1 << 20);
    assert_eq!(run::STDERR_CAP, 64 << 10);
    assert_eq!(run::TIMEOUT, Duration::from_secs(5));
    assert_eq!(run::GRAPH_STDOUT_CAP, 8 << 20);
    assert_eq!(run::GRAPH_STDOUT_CAP, 8 * 1024 * 1024);
    assert_eq!(run::GRAPH_TIMEOUT, Duration::from_secs(15));
}

#[test]
fn g1_9b_overflow_reports_the_actual_cap_for_both_streams() {
    let _guard = serial();
    let flood = script("g1-9-flood", "while :; do printf '%s' 0123456789abcdef0123456789abcdef; done");
    warm(&flood);
    let small = run::run_with_cap(&flood, &["graph"], Duration::from_secs(20), 64);
    assert!(matches!(&small, Err(RunError::Overflow { stream: "stdout", cap }) if *cap == 64), "{small:?}");
    let one_mib = run::run_within(&flood, &["version"], Duration::from_secs(20));
    assert!(
        matches!(&one_mib, Err(RunError::Overflow { stream: "stdout", cap }) if *cap == run::STDOUT_CAP),
        "{one_mib:?}"
    );
    let graph = run::run_with_cap(&flood, &["graph"], run::GRAPH_TIMEOUT, run::GRAPH_STDOUT_CAP);
    assert!(
        matches!(&graph, Err(RunError::Overflow { stream: "stdout", cap }) if *cap == 8 << 20),
        "{graph:?}"
    );
    let flood_err = script("g1-9-flood-err", "while :; do printf '%s' 0123456789abcdef >&2; done");
    warm(&flood_err);
    let err = run::run_with_cap(&flood_err, &["graph"], Duration::from_secs(20), 1024);
    assert!(
        matches!(&err, Err(RunError::Overflow { stream: "stderr", cap }) if *cap == run::STDERR_CAP),
        "{err:?}"
    );
}

#[test]
fn g1_9c_exact_cap_is_not_overflow() {
    let _guard = serial();
    let base = r#"{"ok":true,"data":[],"error":null,"schema":1}"#;
    let payload = format!("{base}{}", " ".repeat(128));
    assert_eq!(payload.len(), base.len() + 128);
    let bin = stub("g1-9-exact", &payload);
    warm(&bin);
    let reply = run::run_with_cap(&bin, &["repos"], Duration::from_secs(5), payload.len())
        .expect("exactly cap bytes must fit");
    assert!(reply.envelope.ok);
    let short = run::run_with_cap(&bin, &["repos"], Duration::from_secs(5), payload.len() - 1);
    assert!(
        matches!(&short, Err(RunError::Overflow { stream: "stdout", cap }) if *cap == payload.len() - 1),
        "{short:?}"
    );
}

// ------------------------------------------------------------------ G1-10

#[test]
fn g1_10_run_with_cap_timeout_kills_child_process_group() {
    let _guard = serial();
    let dir = temp_dir("g1-10");
    let pidfile = dir.join("sleep.pid");
    let body = format!("sleep 30 &\necho $! > '{}'\nwait", pidfile.display());
    let bin = script("g1-10-bin", &body);
    warm(&bin);
    let t0 = Instant::now();
    let result = run::run_with_cap(&bin, &["graph"], Duration::from_millis(300), run::GRAPH_STDOUT_CAP);
    assert!(
        matches!(&result, Err(RunError::Timeout { after }) if *after == Duration::from_millis(300)),
        "{result:?}"
    );
    assert!(t0.elapsed() < Duration::from_secs(5), "stopped near the limit");
    let pid: libc::pid_t = std::fs::read_to_string(&pidfile).expect("pidfile").trim().parse().expect("pid");
    let gone = (0..200).any(|_| {
        // SAFETY: signal 0 only asks whether the pid exists.
        let alive = unsafe { libc::kill(pid, 0) } == 0;
        if alive {
            std::thread::sleep(Duration::from_millis(10));
        }
        !alive
    });
    assert!(gone, "grandchild {pid} outlived the stopped graph call");
}

#[test]
fn g1_10b_run_with_cap_times_out_after_streams_close() {
    let _guard = serial();
    let bin = script("g1-10b-bin", "exec >/dev/null 2>&1\nsleep 30");
    warm(&bin);
    let t0 = Instant::now();
    let result = run::run_with_cap(&bin, &["graph"], Duration::from_millis(300), run::GRAPH_STDOUT_CAP);
    assert!(
        matches!(&result, Err(RunError::Timeout { after }) if *after == Duration::from_millis(300)),
        "{result:?}"
    );
    assert!(t0.elapsed() < Duration::from_secs(5), "stopped near the limit");
}

#[test]
fn g1_10c_spawn_failure_is_a_typed_run_error() {
    let _guard = serial();
    let dir = temp_dir("g1-10c");
    let bin = dir.join(discover::BINARY);
    std::fs::write(&bin, b"#!/no/such/interpreter\n").expect("write bad binary");
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("chmod bad binary");
    let result = run::run_with_cap(&bin, &["version"], Duration::from_secs(1), run::STDOUT_CAP);
    assert!(matches!(&result, Err(RunError::Spawn { .. })), "{result:?}");
}

// ------------------------------------------------------------------ G1-11

#[test]
fn g1_11_schema_is_refused_before_data_and_meta_and_next_is_not_followed() {
    let _guard = serial();
    let raw = json!({
        "schema": 2, "ok": true, "data": {"not": "a graph"},
        "error": null, "meta": {"stale": true, "next": "cursor-2"}
    })
    .to_string();
    let (bin, log) = logged("g1-11-schema", &raw);
    warm(&bin);
    let err = fetch_graph(&bin, &req("demo-rust-01234567", CodeGranularity::File)).expect_err("schema error");
    assert!(
        matches!(&err, ClientError::Run(RunError::Envelope(ParseError::Schema(_)))),
        "unexpected {err:?}"
    );
    assert_eq!(calls(&log).len(), 1, "meta.next must not be followed");
    let msg = envelope::parse(raw.as_bytes()).expect_err("schema refused").to_string();
    assert!(msg.contains("schema 2"), "{msg}");
}

#[test]
fn g1_11b_meta_stale_is_optional_and_next_is_not_followed() {
    let _guard = serial();
    let mut value: Value =
        serde_json::from_str(include_str!("../testdata/phantom-v040/graph-file.json")).expect("json");
    if let Some(obj) = value.as_object_mut() {
        obj.insert("meta".to_owned(), json!({"stale": true, "next": "cursor-2"}));
    }
    let (bin, log) = logged("g1-11b", &value.to_string());
    warm(&bin);
    let reply = fetch_graph(&bin, &req("demo-rust-01234567", CodeGranularity::File)).expect("graph");
    assert!(reply.stale);
    assert_eq!(calls(&log).len(), 1, "meta.next must not be followed");

    if let Some(obj) = value.as_object_mut() {
        obj.remove("meta");
    }
    let (bin2, log2) = logged("g1-11b-nometa", &value.to_string());
    warm(&bin2);
    let reply = fetch_graph(&bin2, &req("demo-rust-01234567", CodeGranularity::File)).expect("graph");
    assert!(!reply.stale, "missing meta is not stale");
    assert_eq!(calls(&log2).len(), 1);
}

#[test]
fn g1_11c_run_with_cap_keeps_phantom_data_and_strips_secrets() {
    let _guard = serial();
    let dir = temp_dir("g1-11c");
    let seen = dir.join("seen");
    let raw = include_str!("../testdata/phantom-v040/graph-file.json");
    let body = format!(
        "printf '%s|%s|%s' \"$LAPIS_TEST_SECRET\" \"$PHANTOM_FRACTAL_DATA\" \"$PHANTOM_FAKE_TOKEN\" > '{}'\nprintf '%s' '{raw}'",
        seen.display()
    );
    let bin = script("g1-11c-bin", &body);
    warm(&bin);
    // SAFETY: tests hold `serial()`, so no other test thread reads the environment.
    unsafe {
        std::env::set_var("LAPIS_TEST_SECRET", "secret-should-not-pass");
    }
    // SAFETY: the serial guard is held until after all three variables are restored.
    unsafe {
        std::env::set_var("PHANTOM_FAKE_TOKEN", "token-should-not-pass");
    }
    // SAFETY: the serial guard is held until after all three variables are restored.
    unsafe {
        std::env::set_var("PHANTOM_FRACTAL_DATA", "/data/dir");
    }
    let result = run::run_with_cap(&bin, &["graph"], Duration::from_secs(5), run::GRAPH_STDOUT_CAP);
    // SAFETY: the serial guard is still held; values are restored before asserts.
    unsafe {
        std::env::remove_var("LAPIS_TEST_SECRET");
    }
    // SAFETY: the serial guard is still held; values are restored before asserts.
    unsafe {
        std::env::remove_var("PHANTOM_FAKE_TOKEN");
    }
    // SAFETY: the serial guard is still held; values are restored before asserts.
    unsafe {
        std::env::remove_var("PHANTOM_FRACTAL_DATA");
    }
    assert!(result.expect("run ok").envelope.ok, "graph envelope ok");
    let seen = std::fs::read_to_string(&seen).expect("seen file");
    assert_eq!(seen, "|/data/dir|", "PHANTOM_FRACTAL_DATA passes; secret and token are cleared");
}

// ------------------------------------------------------------------ G1-12

#[test]
fn g1_12_client_source_opens_nothing_and_names_no_root_crate() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/phantom/client.rs"))
        .expect("client source");
    for banned in [
        "File::open",
        "OpenOptions",
        "Connection::open",
        "rusqlite",
        "fs::read(",
        "read_to_string",
        "read_dir",
        "crate::",
    ] {
        assert!(!src.contains(banned), "client.rs contains {banned}");
    }
}

#[test]
fn client_error_display_and_source_cover_every_variant() {
    let invalid = ClientError::InvalidArg("x".to_owned());
    assert!(invalid.to_string().contains("invalid Phantom argument"), "display");
    assert!(invalid.source().is_none(), "invalid has no source");
    let run_error: ClientError = RunError::Timeout { after: Duration::from_secs(5) }.into();
    assert!(run_error.to_string().contains("did not finish"), "run display");
    assert!(run_error.source().is_some(), "run wraps RunError as source");
    let remote = ClientError::Remote { kind: "not_found".to_owned(), message: "missing".to_owned(), exit: 3 };
    assert_eq!(remote.to_string(), "Phantom not_found (exit 3): missing");
    assert!(remote.source().is_none(), "remote has no source");
    let decode = ClientError::Decode("bad".to_owned());
    assert_eq!(decode.to_string(), "could not decode Phantom reply: bad");
    assert!(decode.source().is_none(), "decode has no source");
}

#[test]
fn code_types_round_trip_through_serde() {
    let repo = client::CodeRepo {
        key: "demo-rust-01234567".to_owned(),
        name: "demo-rust".to_owned(),
        stale: false,
        files: 1,
        symbols: 2,
    };
    let text = serde_json::to_string(&repo).expect("serialize repo");
    assert!(text.contains("\"key\":\"demo-rust-01234567\""), "{text}");
    let back: client::CodeRepo = serde_json::from_str(&text).expect("deserialize repo");
    assert_eq!(back, repo);
    let request = req("demo-rust-01234567", CodeGranularity::Symbol);
    let request_text = serde_json::to_string(&request).expect("serialize request");
    assert!(request_text.contains("\"kind\":\"symbol\""), "{request_text}");
}

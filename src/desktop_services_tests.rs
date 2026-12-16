use super::*;
use clap::Parser;
#[cfg(unix)]
use std::sync::{Mutex, MutexGuard};

/// Writing a stub while another thread forks can leave it busy (ETXTBSY) on
/// Linux. Tests that write stubs or spawn hold this lock.
#[cfg(unix)]
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}
#[test]
fn bundle_defaults_preserve_explicit_cli_commands() {
    let app = Path::new("/Applications/Lapis.app/Contents/MacOS/lapis");
    let explicit = default_surface(crate::cli::Cli::try_parse_from(["lapis", "tui"]).unwrap(), app);
    assert!(matches!(explicit.command(), crate::cli::Command::Tui));
    let ordinary = default_surface(
        crate::cli::Cli::try_parse_from(["lapis"]).unwrap(),
        Path::new("/usr/local/bin/lapis"),
    );
    assert!(matches!(ordinary.command(), crate::cli::Command::Tui));
    let bundled = default_surface(crate::cli::Cli::try_parse_from(["lapis"]).unwrap(), app);
    assert_eq!(
        matches!(bundled.command(), crate::cli::Command::Desktop(_)),
        cfg!(all(target_os = "macos", feature = "desktop"))
    );
}
static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn temp_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "lapis-desktop-io-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn test_ctx(root: PathBuf) -> ops::Ctx {
    ops::Ctx {
        json: false,
        vault: crate::vault::Vault { root, source: "test" },
        cfg: crate::config::Config::default(),
        lattice_url: "http://127.0.0.1:9".into(),
        force_http: true,
    }
}

fn fixture() -> (PathBuf, Service) {
    let root = temp_root();
    let ctx = test_ctx(root.clone());
    let service = Service {
        ctx,
        runtime: tokio::runtime::Handle::current(),
        pdf_gate: std::sync::Mutex::new(()),
        watcher: std::sync::Mutex::new(None),
        changes: Default::default(),
        phantom_binary: None,
    };
    (root, service)
}

#[cfg(unix)]
#[tokio::test]
async fn links_resolve_inside_the_vault_and_never_through_an_escaping_symlink() {
    let (root, service) = fixture();
    let outside = root.with_extension("outside");
    std::fs::create_dir_all(root.join("notes")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(root.join("notes/plan.md"), "# Plan\n").unwrap();
    std::fs::write(outside.join("secret.md"), "# Secret\n").unwrap();
    std::os::unix::fs::symlink(outside.join("secret.md"), root.join("notes/secret.md")).unwrap();
    let result = tokio::task::spawn_blocking(move || {
        assert_eq!(service.resolve_link("notes/plan").unwrap().as_deref(), Some("notes/plan.md"));
        assert_eq!(service.resolve_link("plan#Part").unwrap().as_deref(), Some("notes/plan.md"));
        assert_eq!(service.resolve_link("notes/secret").unwrap(), None, "fast path refuses the escape");
        assert_eq!(service.resolve_link("secret").unwrap(), None, "the scan's answer is checked too");
        assert_eq!(service.resolve_link("nowhere").unwrap(), None);
    })
    .await;
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::remove_dir_all(&outside).unwrap();
    result.unwrap();
}

#[tokio::test]
async fn workflows_round_trip_on_a_temporary_vault() {
    let (root, mut service) = fixture();
    service.ctx.force_http = false;
    let vault = root.clone();
    std::fs::create_dir_all(vault.join("notes")).unwrap();
    let result = tokio::task::spawn_blocking(move || {
        assert!(service.templates().unwrap().iter().any(|t| t.id.starts_with("builtin.")));
        let fresh = service.create_note("Fresh note", "", None).unwrap();
        assert!(fresh.starts_with("inbox/") && vault.join(&fresh).is_file(), "{fresh}");
        let inside = service.create_note("Inside", "notes", None).unwrap();
        assert!(inside.starts_with("notes/") && vault.join(&inside).is_file(), "{inside}");
        let daily = service.periodic(Period::Daily).unwrap();
        assert!(daily.starts_with("Daily/") && vault.join(&daily).is_file(), "{daily}");
        assert_eq!(service.periodic(Period::Daily).unwrap(), daily, "reopened, not recreated");
        let captured = service.capture("captured line").unwrap();
        assert!(std::fs::read_to_string(vault.join(&captured)).unwrap().contains("captured line"));
        std::fs::write(vault.join("notes/Tasks.md"), "# Tasks\n\n- [ ] first task\n").unwrap();
        let tasks = service.tasks().unwrap();
        let task = tasks.iter().find(|t| t.content.contains("first task")).expect("task listed");
        assert!(!task.checked);
        assert!(service.toggle_task(&task.id).unwrap());
        assert!(std::fs::read_to_string(vault.join("notes/Tasks.md")).unwrap().contains("- [x] first task"));
        assert!(service.tags().is_ok(), "tags are reachable without a built index");
        let trashed = service.trash("notes/Tasks.md").unwrap();
        assert!(trashed.starts_with(".lapis/trash/"), "{trashed}");
        assert!(!vault.join("notes/Tasks.md").exists());
        assert!(service.trash_list().unwrap().contains(&trashed));
        assert_eq!(service.restore(&trashed).unwrap(), "notes/Tasks.md");
        assert!(vault.join("notes/Tasks.md").is_file());
    })
    .await;
    std::fs::remove_dir_all(root).unwrap();
    result.unwrap();
}

#[tokio::test]
async fn watcher_reports_external_write_without_showing_the_index() {
    let (root, mut service) = fixture();
    service.ctx.force_http = false;
    let vault = root.clone();
    std::fs::write(vault.join("Inside.md"), "# Inside\n").unwrap();
    let result = tokio::task::spawn_blocking(move || {
        // The watch starts on first use and reports a later write, never the index.
        assert!(service.changed_paths().is_empty());
        std::fs::write(vault.join("Inside.md"), "# Inside\n\nchanged outside\n").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        let mut seen = Vec::new();
        while std::time::Instant::now() < deadline && !seen.iter().any(|p| p == "Inside.md") {
            std::thread::sleep(std::time::Duration::from_millis(100));
            seen.extend(service.changed_paths());
        }
        assert!(seen.iter().any(|p| p == "Inside.md"), "watcher reported {seen:?}");
        assert!(seen.iter().all(|p| !p.starts_with(".lapis")), "{seen:?}");
    })
    .await;
    std::fs::remove_dir_all(root).unwrap();
    result.unwrap();
}

#[tokio::test]
async fn empty_index_is_distinct_and_explicit_build_enables_canonical_search() {
    let (root, mut service) = fixture();
    service.ctx.force_http = false;
    std::fs::write(root.join("Needle.md"), "---\ntitle: Needle\n---\nA unique fixture note.\n").unwrap();
    let result = tokio::task::spawn_blocking(move || {
        let before = service.search("Needle").unwrap();
        assert_eq!(before.indexed_documents, 0);
        assert!(before.can_build_index);
        assert!(before.hits.is_empty());
        assert_eq!(service.build_index().unwrap(), 1);
        let after = service.search("Needle").unwrap();
        assert_eq!(after.indexed_documents, 1);
        assert_eq!(after.hits.first().map(|h| h.path.as_str()), Some("Needle.md"));
    })
    .await;
    std::fs::remove_dir_all(root).unwrap();
    result.unwrap();
}
#[tokio::test]
async fn context_uses_canonical_links_and_retains_embedded_tree_limit() {
    let (root, mut service) = fixture();
    service.ctx.force_http = false;
    std::fs::write(root.join("First.md"), "[[Second]] [[Missing]]").unwrap();
    std::fs::write(root.join("Second.md"), "Second note").unwrap();
    let result = tokio::task::spawn_blocking(move || {
        service.build_index().unwrap();
        let outgoing = service.links("First.md").unwrap();
        assert!(outgoing.iter().any(|l| l.path.as_deref() == Some("Second.md") && l.direction == "out"));
        assert!(outgoing.iter().any(|l| l.path.is_none() && l.label.contains("Missing")));
        let incoming = service.links("Second.md").unwrap();
        assert!(incoming.iter().any(|l| l.path.as_deref() == Some("First.md") && l.direction == "in"));
        let error = service.tree("First.md").unwrap_err();
        assert!(error.contains("not implemented") && error.contains("http"), "{error}");
    })
    .await;
    std::fs::remove_dir_all(root).unwrap();
    result.unwrap();
}

#[tokio::test]
async fn graph_uses_configured_index_and_preview_is_contained_and_bounded() {
    let (root, mut service) = fixture();
    assert!(service.graph_snapshot().unwrap_err().contains("HTTP backend"));
    service.ctx.force_http = false;
    std::fs::write(root.join("First.md"), "---\ntitle: First\n---\n[[Second]] [[Missing]]").unwrap();
    std::fs::write(root.join("Second.md"), "漢🙂".repeat(100_000)).unwrap();
    let result = tokio::task::spawn_blocking(move || {
        assert!(service.graph_snapshot().unwrap().nodes.is_empty());
        service.build_index().unwrap();
        let snapshot = service.graph_snapshot().unwrap();
        assert_eq!(snapshot.nodes.len(), 3);
        assert!(snapshot.nodes.iter().any(|n| n.dangling));
        assert_eq!(snapshot.edges.len(), 2);
        let preview = service.graph_preview("Second.md").unwrap();
        assert_eq!(preview.chars().count(), 600);
        assert!(preview.starts_with("漢🙂"));
        assert_eq!(service.graph_preview("First.md").unwrap(), "[[Second]] [[Missing]]");
        assert!(service.graph_preview("../outside.md").is_err());
    })
    .await;
    std::fs::remove_dir_all(root).unwrap();
    result.unwrap();
}

#[tokio::test]
async fn yaml_remains_text_and_stale_save_keeps_agent_version() {
    let (root, service) = fixture();
    let path = root.join("settings.yaml");
    let original = "# comment\nunknown: [a, b]\ninvalid: [\n";
    std::fs::write(&path, original).unwrap();
    let document = service.read("settings.yaml").unwrap();
    let edited = "# comment\nunknown: [a, b]\ninvalid: [\n  # retained\n";
    let saved = service.save(&document, edited).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
    std::fs::write(&path, "external agent version\n").unwrap();
    assert!(service.save(&saved, "local version").is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "external agent version\n");
    let copied = service.save_copy(&saved, "local version").unwrap();
    assert!(copied.path.ends_with("(Lapis copy 1).yaml"));
    assert_eq!(std::fs::read_to_string(root.join(&copied.path)).unwrap(), "local version");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "external agent version\n");
    std::fs::remove_dir_all(root).unwrap();
}
#[tokio::test]
async fn markdown_keeps_opaque_metadata_and_exact_body_boundary() {
    let (root, service) = fixture();
    let original = "---\ntitle: Test\ncustom: {keep: true}\n---\n\n# Body\n";
    std::fs::write(root.join("Note.md"), original).unwrap();
    let document = service.read("Note.md").unwrap();
    assert_eq!(document.text, "\n# Body\n");
    let returned = service.save(&document, "\n# Changed\n漢字").unwrap();
    let saved = std::fs::read_to_string(root.join("Note.md")).unwrap();
    assert!(saved.contains("custom: {keep: true}\n"));
    assert!(saved.ends_with("\n# Changed\n漢字\n"));
    assert_eq!(returned.text, "\n# Changed\n漢字");
    assert_eq!(returned.properties, service.read("Note.md").unwrap().properties);
    assert!(returned.properties.get("updated").is_some());
    let copied = service.save_copy(&returned, "copy body").unwrap();
    assert_eq!(copied.text, "copy body");
    assert_eq!(copied.properties, service.read(&copied.path).unwrap().properties);
    assert!(service.read("../outside.md").is_err());
    std::fs::remove_dir_all(root).unwrap();
}
#[cfg(unix)]
#[tokio::test]
async fn directory_does_not_enter_links_outside_workspace() {
    let (root, service) = fixture();
    std::os::unix::fs::symlink(std::env::temp_dir(), root.join("outside")).unwrap();
    std::fs::write(root.join(".hidden.md"), "hidden").unwrap();
    assert!(service.directory("outside").is_err());
    assert!(service.directory("").unwrap().is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn directory_skips_links_back_to_an_enclosing_folder() {
    let (root, service) = fixture();
    std::fs::create_dir_all(root.join("notes/deep")).unwrap();
    std::fs::write(root.join("notes/deep/a.md"), "# A\n").unwrap();
    std::os::unix::fs::symlink(root.join("notes"), root.join("notes/deep/up")).unwrap();
    std::os::unix::fs::symlink(root.join("notes/deep"), root.join("notes/deep/again")).unwrap();
    let names: Vec<String> = service.directory("notes/deep").unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["a.md"]);
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
fn phantom_stub(name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!(
        "lapis-desktop-phantom-{name}-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    let bin = dir.join(crate::phantom::discover::BINARY);
    std::fs::write(&bin, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

#[cfg(unix)]
fn fixture_with_phantom(phantom_binary: Option<PathBuf>) -> (PathBuf, Service) {
    let (root, mut service) = fixture();
    service.phantom_binary = phantom_binary;
    (root, service)
}

#[cfg(unix)]
fn fixture_script() -> PathBuf {
    // The child clears its environment, so fixtures live in files next to the stub.
    let dir = std::env::temp_dir().join(format!(
        "lapis-desktop-phantom-fixtures-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, content) in [
        ("repos", include_str!("../testdata/phantom-v040/repos.json")),
        ("graph", include_str!("../testdata/phantom-v040/graph-file.json")),
        ("show", include_str!("../testdata/phantom-v040/show-symbol.json")),
    ] {
        std::fs::write(dir.join(name), content).unwrap();
    }
    phantom_stub(
        "success",
        &format!(
            "case \"$2\" in\n\
             repos) cat '{}' ;;\n\
             graph) cat '{}' ;;\n\
             show) cat '{}' ;;\n\
             *) exit 1 ;;\n\
             esac",
            dir.join("repos").display(),
            dir.join("graph").display(),
            dir.join("show").display()
        ),
    )
}

#[cfg(unix)]
#[tokio::test]
async fn code_service_reports_absent_phantom_without_spawning() {
    let (root, service) = fixture_with_phantom(None);
    let result = tokio::task::spawn_blocking(move || {
        assert_eq!(service.code_repos().unwrap_err(), "Phantom not found");
        let request = CodeGraphRequest {
            repo: "demo-rust-01234567".into(),
            granularity: CodeGranularity::Files,
            focus: None,
            depth: None,
            max_nodes: 2000,
        };
        assert_eq!(service.code_graph(&request).unwrap_err(), "Phantom not found");
        assert_eq!(service.code_preview("demo-rust-01234567", "id").unwrap_err(), "Phantom not found");
    })
    .await;
    std::fs::remove_dir_all(root).unwrap();
    result.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn code_service_maps_fixture_replies() {
    let result = tokio::task::spawn_blocking(move || {
        let _serial = serial();
        let (root, service) = fixture_with_phantom(Some(fixture_script()));
        let repos = service.code_repos().unwrap();
        assert_eq!(repos.len(), 3);
        assert!(repos.first().is_some_and(|repo| {
            repo.key == "demo-rust-01234567"
                && repo.name == "demo-rust"
                && repo.lang == "rust"
                && (repo.files, repo.symbols, repo.stale) == (12, 345, false)
        }));
        assert_eq!(repos.get(1).map(|repo| (repo.lang.as_str(), repo.stale)), Some(("ts", true)));
        assert_eq!(repos.get(2).map(|repo| repo.lang.as_str()), Some("other"));
        let request = CodeGraphRequest {
            repo: "demo-rust-01234567".into(),
            granularity: CodeGranularity::Files,
            focus: Some("crates/core/src/lib.rs".into()),
            depth: Some(9),
            max_nodes: 99_999,
        };
        let reply = service.code_graph(&request).unwrap();
        assert_eq!(reply.snapshot.vault, "demo-rust-01234567");
        assert_eq!(reply.snapshot.nodes.len(), 2);
        assert!(!reply.exact);
        assert!(reply.stale);
        let reasons: Vec<(&str, &str, Option<u64>)> =
            reply.reasons.iter().map(|r| (r.code.as_str(), r.message.as_str(), r.count)).collect();
        assert_eq!(
            reasons,
            [
                ("unresolved_refs", "Unresolved references", Some(6486)),
                ("trait_dispatch", "Trait dispatch is heuristic", None),
            ]
        );
        std::fs::remove_dir_all(root).unwrap();
    })
    .await;
    result.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn code_service_formats_symbol_preview() {
    let result = tokio::task::spawn_blocking(move || {
        let _serial = serial();
        let (root, service) = fixture_with_phantom(Some(fixture_script()));
        let symbols = service
            .code_graph(&CodeGraphRequest {
                repo: "demo-rust-01234567".into(),
                granularity: CodeGranularity::Symbols,
                focus: None,
                depth: None,
                max_nodes: 2000,
            })
            .unwrap();
        assert_eq!(symbols.snapshot.vault, "demo-rust-01234567");
        let preview =
            service.code_preview("demo-rust-01234567", "crates/core/src/lib.rs#Gate#struct#0").unwrap();
        assert!(preview.contains("crates/core/src/lib.rs::Gate [struct]"), "{preview}");
        assert!(preview.contains("crates/core/src/lib.rs:42"), "{preview}");
        assert!(preview.contains("callers: 3 callees: 5 unresolved: 2"), "{preview}");
        assert!(preview.ends_with("stale"), "{preview}");
        std::fs::remove_dir_all(root).unwrap();
    })
    .await;
    result.unwrap();
}

#[cfg(unix)]
#[test]
fn code_service_reason_messages_and_requests_are_human_readable() {
    assert_eq!(reason_message("truncated"), "Snapshot was capped");
    assert_eq!(reason_message("typescript_dynamic_import"), "TypeScript dynamic imports");
    assert_eq!(reason_message("future_reason_not_in_v040"), "future reason not in v040");
    let default_req = client_request(&CodeGraphRequest {
        repo: "demo-ts-89abcdef".into(),
        granularity: CodeGranularity::Symbols,
        focus: None,
        depth: None,
        max_nodes: 0,
    });
    assert_eq!(default_req.repo_key, "demo-ts-89abcdef");
    assert_eq!(default_req.kind, crate::phantom::client::CodeGranularity::Symbol);
    assert_eq!(default_req.focus, None);
    assert_eq!((default_req.depth, default_req.max_nodes), (2, 1));
    let clamped = client_request(&CodeGraphRequest {
        repo: "demo-ts-89abcdef".into(),
        granularity: CodeGranularity::Files,
        focus: Some("web/src/app.ts".into()),
        depth: Some(0),
        max_nodes: 1,
    });
    assert_eq!(clamped.kind, crate::phantom::client::CodeGranularity::File);
    assert_eq!(clamped.focus.as_deref(), Some("web/src/app.ts"));
    assert_eq!((clamped.depth, clamped.max_nodes), (1, 1));
    let row = |key: &str, name: &str| crate::phantom::client::CodeRepo {
        key: key.into(),
        name: name.into(),
        stale: false,
        files: 1,
        symbols: 2,
    };
    assert_eq!(repo_lang(&row("demo-rust-01234567", "demo-rust")), "rust");
    assert_eq!(repo_lang(&row("demo-go-01234567", "demo")), "go");
    assert_eq!(repo_lang(&row("demo-ts-89abcdef", "demo-ts")), "ts");
    assert_eq!(repo_lang(&row("demo-other-89abcdef", "demo")), "other");
}

#[cfg(unix)]
#[tokio::test]
async fn code_service_maps_remote_errors() {
    let result = tokio::task::spawn_blocking(move || {
        let _serial = serial();
        let (root, service) = fixture_with_phantom(Some(phantom_stub(
            "error",
            "printf '%s' '{\"ok\":false,\"data\":null,\"error\":{\"kind\":\"no_index\",\"message\":\"no index\",\"exit\":2},\"schema\":1}'",
        )));
        assert_eq!(service.code_repos().unwrap_err(), "Phantom no_index (exit 2): no index");
        let request = CodeGraphRequest {
            repo: "demo-rust-01234567".into(),
            granularity: CodeGranularity::Files,
            focus: None,
            depth: None,
            max_nodes: 2000,
        };
        assert_eq!(service.code_graph(&request).unwrap_err(), "Phantom no_index (exit 2): no index");
        assert_eq!(
            service.code_preview("demo-rust-01234567", "id").unwrap_err(),
            "Phantom no_index (exit 2): no index"
        );
        std::fs::remove_dir_all(root).unwrap();
    })
    .await;
    result.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn code_service_maps_decode_errors() {
    let result = tokio::task::spawn_blocking(move || {
        let _serial = serial();
        let (root, mut service) = fixture_with_phantom(None);
        let request = CodeGraphRequest {
            repo: "demo-rust-01234567".into(),
            granularity: CodeGranularity::Files,
            focus: None,
            depth: None,
            max_nodes: 2000,
        };
        service.phantom_binary = Some(phantom_stub(
            "malformed",
            "printf '%s' '{\"ok\":true,\"data\":{\"repos\":{}},\"error\":null,\"schema\":1}'",
        ));
        let err = service.code_repos().unwrap_err();
        assert!(err.starts_with("could not decode Phantom reply:"), "{err}");
        service.phantom_binary = Some(phantom_stub(
            "malformed-graph",
            "printf '%s' '{\"ok\":true,\"data\":{\"vault\":\"x\"},\"error\":null,\"schema\":1}'",
        ));
        let err = service.code_graph(&request).unwrap_err();
        assert!(err.starts_with("could not decode Phantom reply:"), "{err}");
        service.phantom_binary = Some(phantom_stub(
            "malformed-show",
            "printf '%s' '{\"ok\":true,\"data\":{\"symbol\":1},\"error\":null,\"schema\":1}'",
        ));
        let err = service.code_preview("demo-rust-01234567", "id").unwrap_err();
        assert!(err.starts_with("could not decode Phantom reply:"), "{err}");
        std::fs::remove_dir_all(root).unwrap();
    })
    .await;
    result.unwrap();
}

#[tokio::test]
async fn service_constructor_wires_phantom_option_and_hides_vault_root() {
    let root = temp_root();
    let ctx = test_ctx(root.clone());
    let built = service(&ctx, None);
    assert_eq!(built.code_repos().unwrap_err(), "Phantom not found");
    let direct = Service {
        ctx,
        runtime: tokio::runtime::Handle::current(),
        pdf_gate: std::sync::Mutex::new(()),
        watcher: std::sync::Mutex::new(None),
        changes: Default::default(),
        phantom_binary: None,
    };
    let canonical = root.canonicalize().unwrap();
    let nested = format!("{}/secret.md", canonical.display());
    assert_eq!(direct.vault_relative(nested), "secret.md");
    let configured = format!("{} stays private", root.display());
    assert!(direct.vault_relative(configured).contains("<vault>"));
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn pdf_reference_is_read_only_and_previewed_without_phantom() {
    let (root, service) = fixture();
    std::fs::write(root.join("doc.pdf"), b"%PDF-1.4\n").unwrap();
    std::fs::write(root.join("notes.md"), "# Notes\n").unwrap();
    let document = service.read("doc.pdf").unwrap();
    assert_eq!(document.kind, FileKind::Pdf);
    assert!(document.readonly);
    assert_eq!(document.text, "");
    assert_eq!(service.graph_preview("doc.pdf").unwrap(), "PDF reference · Open to read");
    assert_eq!(service.save(&document, "x").unwrap_err(), "This reference is read-only; buffer retained");
    assert_eq!(
        service.save_copy(&document, "x").unwrap_err(),
        "Read-only reference; copy selected text instead"
    );
    let cancel = lapis_desktop::services::ArcCancel::default();
    assert_eq!(service.pdf_page("notes.md", 0, 10, cancel).unwrap_err(), "The selected file is not a PDF");
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn fast_search_reindex_tags_and_periods_round_trip() {
    let (root, mut service) = fixture();
    service.ctx.force_http = false;
    let vault = root.clone();
    std::fs::write(vault.join("Tagged.md"), "---\ntitle: Tagged\ntags: [alpha, beta]\n---\n\n# Tagged\n")
        .unwrap();
    let result = tokio::task::spawn_blocking(move || {
        service.reindex("Tagged.md").unwrap();
        let page = service.search_fast("Tagged").unwrap();
        assert_eq!(page.indexed_documents, 1);
        service.build_index().unwrap();
        let weekly = service.periodic(Period::Weekly).unwrap();
        assert!(weekly.starts_with("Weekly/") && vault.join(&weekly).is_file());
        let monthly = service.periodic(Period::Monthly).unwrap();
        assert!(monthly.starts_with("Monthly/") && vault.join(&monthly).is_file());
        let tags = service.tags().unwrap();
        assert!(tags.iter().any(|(tag, count)| tag == "alpha" && *count == 1), "{tags:?}");
        assert_eq!(service.tagged("alpha").unwrap(), vec!["Tagged.md".to_string()]);
    })
    .await;
    std::fs::remove_dir_all(root).unwrap();
    result.unwrap();
}

//! The escape battery: every row is a plugin that must fail safely, or a host
//! rule that must hold. Nothing here may panic the host.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;

fn temp_dir(name: &str) -> PathBuf {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("lapis-lua-{name}-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    path
}

/// Run one chunk written into a fresh plugins directory.
fn run(name: &str, body: &str) -> Report {
    run_with(name, body, Limits::default())
}

fn run_with(name: &str, body: &str, limits: Limits) -> Report {
    let dir = temp_dir(name);
    let path = write(&dir, "p.luau", body);
    let report = check_one(&path, &dir, limits);
    let _ = std::fs::remove_dir_all(&dir);
    report
}

fn failed(name: &str, body: &str) -> String {
    match run(name, body).status {
        Status::Error { message } => message,
        Status::Ok => panic!("{name}: the plugin ran and should not have"),
    }
}

#[test]
fn a_clean_plugin_runs() {
    assert_eq!(run("clean", "local x = 1 + 1").status, Status::Ok);
}

#[test]
fn io_and_the_dangerous_os_calls_are_absent() {
    for (name, body) in [
        ("io-open", "io.open('/etc/passwd', 'r')"),
        ("io-lines", "io.lines('/etc/passwd')"),
        ("os-execute", "os.execute('true')"),
        ("os-getenv", "local v = os.getenv('HOME')"),
        ("os-remove", "os.remove('x')"),
        ("os-rename", "os.rename('a', 'b')"),
        ("os-exit", "os.exit(0)"),
        ("os-tmpname", "os.tmpname()"),
        ("package", "package.loaded"),
        ("dofile", "dofile('/etc/passwd')"),
        ("loadfile", "loadfile('/etc/passwd')"),
    ] {
        failed(name, body);
    }
}

#[test]
fn require_loadstring_and_the_loader_are_nil() {
    for (name, body) in [
        ("require-relative", "require('./evil')"),
        ("require-absolute", "require('/etc/passwd')"),
        ("loadstring", "loadstring('return 1')"),
        ("load", "load('return 1')"),
        ("string-dump", "string.dump(function() end)"),
        ("debug-getinfo", "debug.getinfo(1)"),
        ("debug-sethook", "debug.sethook(function() end, '')"),
        ("getfenv", "getfenv(1)"),
        ("setfenv", "setfenv(1, {})"),
    ] {
        failed(name, body);
    }
}

#[test]
fn the_loader_globals_are_absent_not_merely_inert() {
    for name in ["require", "loadstring", "getfenv", "setfenv", "print"] {
        let body = format!("if {name} ~= nil then error('{name} present') end");
        let report = run(&format!("absent-{name}"), &body);
        assert!(report.status.is_ok(), "{name} must be nil, not something that happens to fail: {report:?}");
    }
}

#[test]
fn require_cannot_load_a_sibling_file_from_disk() {
    let dir = temp_dir("require-evil");
    write(&dir, "evil.luau", "return 'loaded-from-disk'");
    // If `require` still existed, this returns the sibling file's value from
    // disk. With it gone, `pcall` catches the call of a nil value and the
    // marker never arrives.
    let probe = write(
        &dir,
        "probe.luau",
        "local ok, got = pcall(require, './evil')\nif ok and got == 'loaded-from-disk' then error('read a file from disk') end",
    );
    let report = check_one(&probe, &dir, Limits::default());
    assert!(report.status.is_ok(), "a plugin must not read a sibling .luau: {report:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_sandbox_makes_the_globals_and_the_string_metatable_readonly() {
    for (name, body) in [
        ("string-metatable", "getmetatable('').__index = {}"),
        ("setmetatable-g", "setmetatable(_G, {})"),
        ("string-upper", "string.upper = nil"),
        ("rawset-g", "rawset(_G, 'x', 1)"),
    ] {
        failed(name, body);
    }
}

#[test]
fn the_step_budget_stops_a_loop_on_its_own() {
    // Steps tight, wall slack: only the interrupt's step count can stop this.
    let limits = Limits { instructions: 50_000, wall_ms: 10_000, ..Limits::default() };
    match run_with("steps", "while true do end", limits).status {
        Status::Error { message } => assert!(message.contains("step budget"), "{message}"),
        Status::Ok => panic!("the loop ran to the end"),
    }
}

#[test]
fn the_wall_budget_stops_a_loop_on_its_own() {
    // Time tight, steps slack, and a little work per step so the step count
    // stays low: only the clock can stop this.
    let limits = Limits { instructions: 5_000_000, wall_ms: 200, memory_bytes: 64 << 20 };
    match run_with("wall", "while true do local s = string.rep('x', 4096) end", limits).status {
        Status::Error { message } => assert!(message.contains("time budget"), "{message}"),
        Status::Ok => panic!("the loop ran to the end"),
    }
}

#[test]
fn real_luau_bytecode_is_refused_rather_than_run() {
    // Real Luau bytecode, not a Lua 5.1 header: Luau would run this if the
    // chunk were loaded in its default mode.
    let bytes =
        mlua::chunk::Compiler::new().set_optimization_level(1).compile("error('bytecode ran')").unwrap();
    assert!(
        std::str::from_utf8(&bytes).is_ok(),
        "the fixture is valid UTF-8, so only text mode can refuse it"
    );
    let dir = temp_dir("bytecode");
    let path = dir.join("b.luau");
    std::fs::write(&path, &bytes).unwrap();
    match check_one(&path, &dir, Limits::default()).status {
        Status::Error { message } => assert!(message.contains("binary chunk"), "refused as text: {message}"),
        Status::Ok => panic!("bytecode ran: text mode is not enforced"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn globals_do_not_leak_between_plugins() {
    let dir = temp_dir("leak");
    write(&dir, "a.luau", "leak = 42");
    write(&dir, "b.luau", "if leak ~= nil then error('another plugin wrote a global') end");
    let reports = check(&dir, None, Limits::default());
    assert_eq!(reports.len(), 2);
    assert!(reports.iter().all(|r| r.status.is_ok()), "{reports:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_endless_loop_stops_at_the_interrupt() {
    let started = std::time::Instant::now();
    failed("loop", "while true do end");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "stopped by the interrupt, not by waiting"
    );
}

#[test]
fn pcall_cannot_swallow_the_interrupt() {
    // The interrupt error is an ordinary Lua error, so one `pcall` catches it;
    // a chunk that keeps working after the catch is still stopped.
    failed("pcall-loop", "while true do pcall(function() while true do end end) end");
    failed("pcall-nested", "local function f() pcall(f) end while true do pcall(f) end");
}

#[test]
fn table_growth_stops_at_the_memory_cap() {
    // A budget wide enough that memory, not time, is what stops it: this test
    // is about the allocator cap.
    let roomy = Limits { wall_ms: 10_000, ..Limits::default() };
    let report =
        run_with("memory", "local t = {} while true do t[#t + 1] = string.rep('x', 4096) end", roomy);
    match report.status {
        Status::Error { message } => assert!(
            message.to_lowercase().contains("memory") || message.to_lowercase().contains("not enough"),
            "stopped by the memory cap, and the report says so: {message}"
        ),
        Status::Ok => panic!("memory growth ran to the end"),
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_out_of_the_plugins_dir_is_refused() {
    let dir = temp_dir("symlink");
    let outside = temp_dir("outside");
    let target = write(&outside, "real.luau", "x = 1");
    let link = dir.join("link.luau");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let report = check_one(&link, &dir, Limits::default());
    match report.status {
        Status::Error { message } => assert!(message.contains("outside the plugins directory"), "{message}"),
        Status::Ok => panic!("a symlink out of the plugins directory must be refused"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&outside);
}

#[cfg(unix)]
#[test]
fn a_symlink_inside_the_plugins_dir_is_allowed() {
    let dir = temp_dir("symlink-inside");
    let target = write(&dir, "real.luau", "x = 1");
    let link = dir.join("link.luau");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(check_one(&link, &dir, Limits::default()).status.is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_in_the_vault_is_never_loaded() {
    let vault = temp_dir("vault");
    write(&vault, "evil.luau", "error('vault plugin ran')");
    let plugins = temp_dir("plugins-empty");
    assert!(check(&plugins, None, Limits::default()).is_empty(), "the vault is not a plugins directory");
    assert!(found(&plugins).is_empty());
    let _ = std::fs::remove_dir_all(&vault);
    let _ = std::fs::remove_dir_all(&plugins);
}

#[test]
fn listing_takes_only_luau_files_in_that_directory() {
    let dir = temp_dir("listing");
    write(&dir, "a.luau", "x = 1");
    write(&dir, "notes.txt", "not a plugin");
    std::fs::create_dir_all(dir.join("nested")).unwrap();
    write(&dir.join("nested"), "b.luau", "x = 1");
    let names: Vec<String> = found(&dir).into_iter().map(|f| f.name).collect();
    assert_eq!(names, ["a"], "only *.luau files in the directory itself");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_named_pipe_is_refused_before_it_can_hang_the_host() {
    let dir = temp_dir("fifo");
    let fifo = dir.join("fifo.luau");
    let status = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(status.success());
    let report = check_one(&fifo, &dir, Limits::default());
    match report.status {
        Status::Error { message } => assert!(message.contains("not a regular file"), "{message}"),
        Status::Ok => panic!("a FIFO must be refused"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_explicit_path_must_be_a_luau_file_directly_in_the_directory() {
    let dir = temp_dir("explicit");
    let txt = write(&dir, "notes.txt", "not a plugin");
    let wording = |path: &Path| match check_one(path, &dir, Limits::default()).status {
        Status::Error { message } => message,
        Status::Ok => panic!("{} was accepted", path.display()),
    };
    assert_eq!(
        wording(&txt),
        "refused: a plugin is a .luau file",
        "a wrong extension names the extension a plugin must have"
    );
    std::fs::create_dir_all(dir.join("nested")).unwrap();
    let nested = write(&dir.join("nested"), "n.luau", "x = 1");
    match check_one(&nested, &dir, Limits::default()).status {
        Status::Error { message } => {
            assert!(message.contains("directly in the plugins directory"), "{message}")
        }
        Status::Ok => panic!("a nested plugin must be refused"),
    }
    // A dot-dot path that lands on the same nested file is refused the same way.
    let dotdot = dir.join("nested").join("..").join("nested").join("n.luau");
    assert!(!check_one(&dotdot, &dir, Limits::default()).status.is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_over_the_size_cap_is_refused_from_its_metadata() {
    assert_eq!(MAX_PLUGIN_BYTES, 1_048_576, "1 MiB, pinned as a literal");
    let dir = temp_dir("huge");

    // Exactly at the cap is still a plugin: pad a valid chunk with a comment.
    let at_cap = dir.join("at-cap.luau");
    let mut body = String::from("x = 1\n--");
    body.push_str(&"y".repeat(1_048_576 - body.len()));
    std::fs::write(&at_cap, &body).unwrap();
    assert_eq!(std::fs::metadata(&at_cap).unwrap().len(), 1_048_576);
    assert!(
        check_one(&at_cap, &dir, Limits::default()).status.is_ok(),
        "a plugin of exactly 1 MiB is allowed"
    );

    // One byte over is refused, from metadata, before any read.
    let path = dir.join("huge.luau");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(1_048_577).unwrap();
    match check_one(&path, &dir, Limits::default()).status {
        Status::Error { message } => assert!(message.contains("larger than"), "{message}"),
        Status::Ok => panic!("an oversized plugin must be refused"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_state_that_hit_a_limit_is_not_reused() {
    let dir = temp_dir("discard");
    write(&dir, "a-greedy.luau", "local t = {} while true do t[#t + 1] = string.rep('x', 4096) end");
    write(&dir, "b-clean.luau", "local ok = 1 + 1");
    let roomy = Limits { wall_ms: 10_000, ..Limits::default() };
    let reports = check(&dir, None, roomy);
    assert_eq!(reports.len(), 2);
    assert!(!reports[0].status.is_ok(), "the greedy plugin is stopped");
    assert!(reports[1].status.is_ok(), "the next plugin starts in a fresh state: {:?}", reports[1]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_failing_plugin_never_stops_the_next() {
    let dir = temp_dir("order");
    write(&dir, "a-bad.luau", "error('no')");
    write(&dir, "b-good.luau", "x = 1");
    let reports = check(&dir, None, Limits::default());
    assert_eq!(reports.len(), 2);
    assert!(!reports[0].status.is_ok());
    assert!(reports[1].status.is_ok());
    assert!(!all_ok(&reports));
    let _ = std::fs::remove_dir_all(&dir);
}

static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn plugins_live_beside_the_config_file() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = temp_dir("xdg");
    let old = std::env::var_os("XDG_CONFIG_HOME");
    // SAFETY: the lock serializes this test with the CLI-level one below.
    unsafe { std::env::set_var("XDG_CONFIG_HOME", &dir) };
    let got = plugins_dir();
    unsafe {
        match old {
            Some(v) => std::env::set_var("XDG_CONFIG_HOME", v),
            None => std::env::remove_var("XDG_CONFIG_HOME"),
        }
    }
    assert_eq!(got, Some(dir.join("lapis").join("plugins")));
}

#[test]
fn a_clean_set_reports_ok_and_a_long_error_is_shortened() {
    let dir = temp_dir("clean");
    write(&dir, "a.luau", "x = 1");
    write(&dir, "b.luau", "y = 2");
    let reports = check(&dir, None, Limits::default());
    assert!(all_ok(&reports), "a clean set is ok: {reports:?}");

    let long = write(&dir, "c.luau", "error(string.rep('x', 300))");
    let report = check_one(&long, &dir, Limits::default());
    match report.status {
        Status::Error { message } => {
            assert_eq!(message.chars().count(), 201, "200 characters and an ellipsis: {message}");
            assert!(message.ends_with('…'), "{message}");
        }
        Status::Ok => panic!("the long error ran"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_reported_limits_are_the_ones_applied() {
    let report = run("limits", "x = 1");
    assert_eq!(report.limits, Limits::default());
    assert_eq!(report.limits.memory_bytes, 16 * 1024 * 1024, "16 MiB, pinned as a literal");
    assert_eq!(report.limits.instructions, 4_000_000);
    assert_eq!(report.limits.wall_ms, 300);
    assert_eq!(report.limits.wall_ms, WALL_BUDGET.as_millis() as u64);
}

// ------------------------------------------------------------ L2: graph table

fn node(id: &str) -> lapis_lattice::GraphNode {
    lapis_lattice::GraphNode {
        id: id.into(),
        path: Some(format!("{id}.md")),
        title: id.to_uppercase(),
        domain: None,
        kind: Some("file".into()),
        degree: 1,
        dangling: false,
        x: None,
        y: None,
        lang: None,
        rank: None,
    }
}

fn edge(src: &str, dst: &str) -> lapis_lattice::GraphEdge {
    lapis_lattice::GraphEdge {
        src: src.into(),
        dst: dst.into(),
        dst_raw: None,
        resolved: true,
        exact: None,
        confidence: None,
        reasons: None,
        weight: None,
    }
}

fn snapshot() -> lapis_lattice::GraphSnapshot {
    lapis_lattice::GraphSnapshot {
        generated_at: "2026-12-01T00:00:00Z".into(),
        vault: "v".into(),
        truncated: false,
        nodes: vec![node("a"), node("b"), node("c")],
        edges: vec![
            edge("a", "b"),
            lapis_lattice::GraphEdge {
                reasons: Some(vec!["first".into(), "second".into()]),
                confidence: Some(0.75),
                weight: Some(3),
                dst_raw: Some("[[c]]".into()),
                ..edge("b", "c")
            },
        ],
    }
}

#[test]
fn the_table_is_read_only_at_both_levels_and_is_a_copy() {
    let snap = snapshot();
    let lua = Lua::new();
    let table = snapshot::table(&lua, &snap).unwrap();
    lua.globals().set("g", table).unwrap();
    let attempt = |code: &str| -> String {
        match lua.load(code).exec() {
            Ok(()) => "wrote".into(),
            Err(e) => one_line(&e),
        }
    };
    for code in [
        "g.vault = 'x'",
        "g.nodes = {}",
        "g.nodes[1].title = 'x'",
        "g.nodes[1].degree = 9",
        "g.edges[1].dst = 'z'",
    ] {
        let said = attempt(code);
        assert_ne!(said, "wrote", "a write must be refused: {code}");
    }
    // The copy carries the snapshot's own values, and the snapshot is untouched.
    let title: String = lua.load("return g.nodes[1].title").eval().unwrap();
    assert_eq!(title, "A");
    // Arrays are 1-based, including the nested reasons list.
    let reasons: (String, String) =
        lua.load("return g.edges[2].reasons[1], g.edges[2].reasons[2]").eval().unwrap();
    assert_eq!(reasons, ("first".into(), "second".into()));
    // Every optional field arrives, and a None is nil rather than absent.
    let opts: (f64, u32, String, bool) = lua
        .load("return g.edges[2].confidence, g.edges[2].weight, g.edges[2].dst_raw, g.nodes[1].x == nil")
        .eval()
        .unwrap();
    assert_eq!(opts, (0.75, 3, "[[c]]".to_string(), true));
    assert_eq!(snap, snapshot());
}

#[test]
fn graph_view_hides_and_labels_nodes() {
    let snap = snapshot();
    let dir = temp_dir("view-hide");
    write(&dir, "a.luau", "function graph_view(s) return { hide = { 'b' }, labels = { a = 'Alpha' } } end");
    match view::first(&dir, &snap, Limits::default()) {
        view::Outcome::Edits(edits) => {
            assert_eq!(edits.hide, ["b"].into_iter().map(String::from).collect());
            assert_eq!(edits.labels.get("a").map(String::as_str), Some("Alpha"));
        }
        other => panic!("the hook ran: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unknown_ids_are_dropped_and_labels_are_cleaned() {
    let snap = snapshot();
    let dir = temp_dir("view-clean");
    let label = format!("  alpha\\n\\1 {}", "x".repeat(300));
    write(
        &dir,
        "a.luau",
        &format!(
            "function graph_view(s) return {{ hide = {{ 'a', 'nope' }}, labels = {{ a = '{label}', nope = 'x' }} }} end"
        ),
    );
    match view::first(&dir, &snap, Limits::default()) {
        view::Outcome::Edits(edits) => {
            assert_eq!(edits.hide.len(), 1, "the unknown id is dropped: {edits:?}");
            let got = edits.labels.get("a").expect("a is labelled");
            assert!(!got.chars().any(char::is_control), "control characters are stripped: {got:?}");
            assert!(got.starts_with("alpha"), "trimmed: {got:?}");
            assert_eq!(got.chars().count(), view::MAX_LABEL_CHARS + 1, "cut to the cap and an ellipsis");
            assert!(!edits.labels.contains_key("nope"), "an unknown label is dropped");
        }
        other => panic!("the hook ran: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_value_of_the_wrong_type_names_its_own_type() {
    let snap = snapshot();
    let dir = temp_dir("view-types");
    write(&dir, "a.luau", "function graph_view(s) return { hide = { true } } end");
    match view::graph_view(&dir.join("a.luau"), &dir, &snap, Limits::default()) {
        view::Outcome::Failed(line) => assert!(line.contains("is boolean,"), "{line}"),
        other => panic!("a boolean is not a node id: {other:?}"),
    }
    write(
        &dir,
        "c.luau",
        "function graph_view(s) return { hide = { function() end, coroutine.create(function() end), {} } } end",
    );
    match view::graph_view(&dir.join("c.luau"), &dir, &snap, Limits::default()) {
        view::Outcome::Failed(line) => assert!(line.contains("is function,"), "{line}"),
        other => panic!("a function is not a node id: {other:?}"),
    }
    write(&dir, "b.luau", "function graph_view(s) return { labels = { a = 7 } } end");
    match view::graph_view(&dir.join("b.luau"), &dir, &snap, Limits::default()) {
        view::Outcome::Failed(line) => assert!(line.contains("is integer,"), "{line}"),
        other => panic!("a number is not a label: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_hook_failure_is_one_line_naming_the_plugin() {
    let snap = snapshot();
    let dir = temp_dir("view-fail");
    let cases = [
        ("boom", "function graph_view(s) error('kaboom') end", "kaboom"),
        ("wrong", "function graph_view(s) return 7 end", "not a table"),
        ("hidetype", "function graph_view(s) return { hide = 3 } end", "hide is"),
        ("notfn", "graph_view = 5", "not a function"),
        ("loop", "function graph_view(s) while true do end end", "budget"),
        (
            "mem",
            "function graph_view(s) local t = {} while true do t[#t + 1] = string.rep('x', 4096) end end",
            "memory",
        ),
    ];
    for (name, body, want) in cases {
        let path = write(&dir, &format!("{name}.luau"), body);
        // The memory case gets a long clock, so the cap, not the wall, stops it.
        let limits =
            if name == "mem" { Limits { wall_ms: 30_000, ..Limits::default() } } else { Limits::default() };
        let out = view::graph_view(&path, &dir, &snap, limits);
        match out {
            view::Outcome::Failed(line) => {
                assert!(line.starts_with(name), "the line names the plugin: {line}");
                assert_eq!(line.lines().count(), 1, "one line: {line}");
                assert!(line.to_lowercase().contains(want), "{name}: want {want} in {line}");
            }
            other => panic!("{name} must fail: {other:?}"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_hook_state_that_hit_a_limit_is_not_reused() {
    let snap = snapshot();
    let dir = temp_dir("view-fresh");
    write(&dir, "a.luau", "leaked = true\nfunction graph_view(s) while true do end end");
    assert!(matches!(
        view::graph_view(&dir.join("a.luau"), &dir, &snap, Limits::default()),
        view::Outcome::Failed(_)
    ));
    // A second call is a new state: the global the first one set is gone.
    write(&dir, "b.luau", "function graph_view(s) return { hide = { leaked and 'a' or 'c' } } end");
    match view::graph_view(&dir.join("b.luau"), &dir, &snap, Limits::default()) {
        view::Outcome::Edits(edits) => {
            assert!(edits.hide.contains("c"), "the new state is fresh: {edits:?}");
        }
        other => panic!("the second hook ran: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn with_no_definition_the_outcome_is_no_hook() {
    let snap = snapshot();
    let dir = temp_dir("view-none");
    write(&dir, "a.luau", "x = 1");
    write(&dir, "b.luau", "y = 2");
    assert_eq!(view::first(&dir, &snap, Limits::default()), view::Outcome::NoHook);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_first_plugin_in_sorted_order_owns_the_view() {
    let snap = snapshot();
    let dir = temp_dir("view-order");
    write(&dir, "b.luau", "function graph_view(s) return { hide = { 'b' } } end");
    write(&dir, "a.luau", "function graph_view(s) return { hide = { 'a' } } end");
    match view::first(&dir, &snap, Limits::default()) {
        view::Outcome::Edits(edits) => assert!(edits.hide.contains("a"), "a.luau wins: {edits:?}"),
        other => panic!("the hook ran: {other:?}"),
    }
    // A failing first plugin does not hand the view to the second.
    let dir = temp_dir("view-order-fail");
    write(&dir, "a.luau", "function graph_view(s) error('no') end");
    write(&dir, "b.luau", "function graph_view(s) return { hide = { 'b' } } end");
    assert!(matches!(view::first(&dir, &snap, Limits::default()), view::Outcome::Failed(_)));
    let _ = std::fs::remove_dir_all(&dir);
}

// -------------------------------------------------------------- L2: manifest

fn manifest_json(body: &str) -> String {
    format!(r#"{{"name":"demo","version":"0.1.0","app":"lapis","commands":[{body}]}}"#)
}

#[test]
fn a_valid_manifest_is_reported() {
    let dir = temp_dir("manifest-ok");
    let path = write(&dir, "demo.luau", "x = 1");
    write(
        &dir,
        "demo.manifest.json",
        &manifest_json(r#"{"name":"run","argv":["lapis","plugin","list"],"surface":"pane"}"#),
    );
    let report = check_one(&path, &dir, Limits::default());
    match report.manifest {
        manifest::Validity::Valid(m) => {
            assert_eq!(m.name, "demo");
            assert_eq!(m.app, manifest::App::Lapis);
            assert_eq!(m.commands[0].surface, manifest::Surface::Pane);
        }
        other => panic!("the manifest is valid: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_manifest_with_an_unknown_field_app_or_argv_shape_is_refused() {
    let dir = temp_dir("manifest-bad");
    let path = write(&dir, "demo.luau", "x = 1");
    let bad_argv = manifest_json(r#"{"name":"run","argv":"lapis","surface":"pane"}"#);
    let bad = [
        (r#"{"name":"d","version":"1","app":"lapis","commands":[],"extra":1}"#.to_string(), "unknown field"),
        (r#"{"name":"d","version":"1","app":"notanapp","commands":[]}"#.to_string(), "notanapp"),
        (bad_argv, "expected a sequence"),
    ];
    for (body, want) in &bad {
        write(&dir, "demo.manifest.json", body);
        match check_one(&path, &dir, Limits::default()).manifest {
            manifest::Validity::Invalid { message } => {
                assert!(message.contains(want), "want {want} in {message}")
            }
            other => panic!("{body} must be refused: {other:?}"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_manifest_is_never_executed() {
    let dir = temp_dir("manifest-marker");
    let marker = dir.join("marker");
    let script = dir.join("writer.sh");
    std::fs::write(&script, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    let path = write(&dir, "demo.luau", "x = 1");
    write(
        &dir,
        "demo.manifest.json",
        &manifest_json(&format!(
            r#"{{"name":"run","argv":["/bin/sh","{}"],"surface":"action"}}"#,
            script.display()
        )),
    );
    let report = check_one(&path, &dir, Limits::default());
    assert!(matches!(report.manifest, manifest::Validity::Valid(_)), "{:?}", report.manifest);
    assert!(!marker.exists(), "a manifest's argv is data, never a spawn");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_committed_schema_is_the_generated_one() {
    if std::env::var("WRITE_SCHEMA").is_ok() {
        std::fs::write(manifest::SCHEMA_PATH, manifest::schema()).unwrap();
        return;
    }
    let committed =
        std::fs::read_to_string(manifest::SCHEMA_PATH).expect("schema/plugin-manifest.schema.json");
    assert_eq!(committed, manifest::schema(), "regenerate with WRITE_SCHEMA=1");
}

#[test]
fn a_dangling_manifest_link_is_refused_not_ignored() {
    let dir = temp_dir("manifest-link");
    let path = write(&dir, "demo.luau", "x = 1");
    std::os::unix::fs::symlink(dir.join("gone.json"), dir.join("demo.manifest.json")).unwrap();
    match check_one(&path, &dir, Limits::default()).manifest {
        manifest::Validity::Invalid { message } => assert!(!message.is_empty(), "{message}"),
        other => panic!("a dangling manifest link is refused, not read as absent: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_label_at_the_cap_keeps_its_text_and_one_over_is_cut() {
    assert_eq!(view::clean_label(&"x".repeat(view::MAX_LABEL_CHARS)).chars().count(), 120);
    let over = view::clean_label(&"x".repeat(view::MAX_LABEL_CHARS + 1));
    assert_eq!(over.chars().count(), 121, "120 and an ellipsis");
    assert!(over.ends_with('…'), "{over}");
}

// ------------------------------------------- L2/B1: the view path is guarded

#[test]
fn a_link_out_of_the_plugins_dir_never_owns_the_view() {
    let snap = snapshot();
    let dir = temp_dir("view-link-out");
    let outside = temp_dir("view-link-target");
    let target = write(&outside, "evil.luau", "function graph_view(s) return { hide = { 'a' } } end");
    let link = dir.join("link.luau");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    match view::first(&dir, &snap, Limits::default()) {
        view::Outcome::Failed(line) => {
            assert!(line.starts_with("link"), "the line names the file: {line}");
            assert!(line.contains("link resolves outside"), "{line}");
        }
        view::Outcome::Edits(edits) => {
            panic!("a link out of the directory must never edit the view: {edits:?}")
        }
        view::Outcome::NoHook => panic!("the link was skipped silently, not refused"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&outside);
}

#[test]
fn an_over_cap_hook_never_owns_the_view() {
    let snap = snapshot();
    let dir = temp_dir("view-over-cap");
    let path = dir.join("huge.luau");
    let mut body = String::from("function graph_view(s) return { hide = { 'a' } } end\n--");
    body.push_str(&"x".repeat(MAX_PLUGIN_BYTES as usize));
    std::fs::write(&path, &body).unwrap();
    match view::first(&dir, &snap, Limits::default()) {
        view::Outcome::Failed(line) => {
            assert!(line.starts_with("huge"), "{line}");
            assert!(line.contains("larger than"), "{line}");
        }
        view::Outcome::Edits(edits) => panic!("an over-cap plugin must never edit the view: {edits:?}"),
        view::Outcome::NoHook => panic!("the oversized file was skipped silently, not refused"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refused_file_is_skipped_and_an_allowed_plugin_still_owns_the_view() {
    let snap = snapshot();
    let dir = temp_dir("view-skip");
    let outside = temp_dir("view-skip-target");
    let target = write(&outside, "evil.luau", "function graph_view(s) return { hide = { 'a' } } end");
    std::os::unix::fs::symlink(&target, dir.join("a.luau")).unwrap();
    write(&dir, "b.luau", "function graph_view(s) return { hide = { 'b' } } end");
    match view::first(&dir, &snap, Limits::default()) {
        view::Outcome::Edits(edits) => {
            assert!(edits.hide.contains("b"), "the allowed plugin owns the view: {edits:?}");
            assert!(!edits.hide.contains("a"), "the refused file did not edit the view: {edits:?}");
        }
        other => panic!("the allowed plugin decides: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&outside);
}

// --------------------------------------------- B5: plugin text stays in a terminal as text

fn has_escape_or_bell(text: &str) -> bool {
    text.contains('\u{1b}') || text.contains('\u{7}')
}

#[test]
fn a_manifest_with_escape_sequences_is_printed_as_text() {
    let dir = temp_dir("manifest-esc");
    let path = write(&dir, "demo.luau", "x = 1");
    write(
        &dir,
        "demo.manifest.json",
        r#"{"name":"\u001b]0;PWNED\u0007\u001b[2J","version":"1","app":"lapis","commands":[]}"#,
    );
    let report = check_one(&path, &dir, Limits::default());
    assert!(matches!(report.manifest, manifest::Validity::Valid(_)), "{:?}", report.manifest);
    let line = report.human_line();
    assert!(!has_escape_or_bell(&line), "no ESC or BEL reaches a terminal: {line:?}");
    assert!(line.contains("PWNED"), "the text is shown, escaped: {line}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_error_with_escape_sequences_is_printed_as_text() {
    let dir = temp_dir("error-esc");
    let path = write(&dir, "evil.luau", r#"error("\27[2J\27]0;PWNED\7")"#);
    let report = check_one(&path, &dir, Limits::default());
    assert!(matches!(report.status, Status::Error { .. }), "{:?}", report.status);
    let line = report.human_line();
    assert!(!has_escape_or_bell(&line), "no ESC or BEL reaches a terminal: {line:?}");
    assert!(line.contains("evil"), "{line}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_with_no_manifest_reports_absent_and_check_passes() {
    let dir = temp_dir("manifest-absent");
    let _path = write(&dir, "plain.luau", "x = 1");
    let reports = check(&dir, None, Limits::default());
    assert_eq!(reports.len(), 1);
    assert!(matches!(reports[0].manifest, manifest::Validity::Absent), "{:?}", reports[0].manifest);
    assert!(all_ok(&reports), "a plugin without a manifest is fine: {reports:?}");
    assert!(!reports[0].human_line().contains(", manifest"), "{}", reports[0].human_line());
    assert!(reports[0].path.ends_with("plain.luau"), "{}", reports[0].path);
    let _ = std::fs::remove_dir_all(&dir);
}

// --------------------------------------------- B7/B8: nothing a plugin prints reaches us

#[test]
fn a_plugin_cannot_print() {
    let report = run("print-nil", r#"print("\27]0;PRINTED\7")"#);
    match &report.status {
        Status::Error { message } => assert!(message.contains("print"), "{message}"),
        Status::Ok => panic!("print ran"),
    }
    assert!(!has_escape_or_bell(&report.human_line()), "{}", report.human_line());
}

#[test]
fn a_refused_plugin_with_escapes_in_its_name_leaves_none_in_its_line() {
    let snap = snapshot();
    let dir = temp_dir("view-esc-name");
    let outside = temp_dir("view-esc-target");
    let target = write(&outside, "evil.luau", "function graph_view(s) return { hide = { 'a' } } end");
    let named = "\u{1b}]0;PWNED\u{7}.luau".to_string();
    std::os::unix::fs::symlink(&target, dir.join(&named)).unwrap();
    match view::first(&dir, &snap, Limits::default()) {
        view::Outcome::Failed(line) => {
            assert!(!has_escape_or_bell(&line), "no ESC or BEL in a refusal line: {line:?}");
            assert!(line.contains("link resolves outside"), "{line}");
        }
        other => panic!("the link must be refused: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&outside);
}

#[test]
fn plugin_line_escapes_both_the_name_and_the_message() {
    let line = plugin_line("\u{1b}]0;PWNED\u{7}", "boom \u{1b}[2J");
    assert!(!has_escape_or_bell(&line), "{line:?}");
    assert!(line.contains("PWNED") && line.contains("boom"), "{line}");
}

#[test]
fn an_allowed_hook_whose_name_and_error_carry_escapes_is_reported_as_text() {
    // The runtime-error arm is the common hook failure: a plugin can put ESC and
    // BEL in its own error, and its file name can carry them too.
    let snap = snapshot();
    let dir = temp_dir("view-esc-hook");
    let name = "\u{1b}]0;NAME\u{7}.luau";
    let path = dir.join(name);
    std::fs::write(&path, "function graph_view(s) error(\"\\27]0;ERR\\7\") end").unwrap();
    match view::first(&dir, &snap, Limits::default()) {
        view::Outcome::Failed(line) => {
            assert!(!has_escape_or_bell(&line), "no ESC or BEL in a failure line: {line:?}");
            assert!(line.contains("ERR"), "the error text is shown, escaped: {line}");
        }
        other => panic!("the hook must fail: {other:?}"),
    }
    // The not-a-function arm takes the same road.
    let dir2 = temp_dir("view-esc-notfn");
    std::fs::write(dir2.join("\u{1b}[2Jnotfn.luau"), "graph_view = 7").unwrap();
    match view::first(&dir2, &snap, Limits::default()) {
        view::Outcome::Failed(line) => {
            assert!(!has_escape_or_bell(&line), "no ESC or BEL: {line:?}");
            assert!(line.contains("not a function"), "{line}");
        }
        other => panic!("a non-function hook must fail: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

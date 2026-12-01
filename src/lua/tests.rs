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
    let report = check_one(&path, Some(&dir), limits);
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
    for name in ["require", "loadstring", "getfenv", "setfenv"] {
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
    let report = check_one(&probe, Some(&dir), Limits::default());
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
    match check_one(&path, Some(&dir), Limits::default()).status {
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
    let report = check_one(&link, Some(&dir), Limits::default());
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
    assert!(check_one(&link, Some(&dir), Limits::default()).status.is_ok());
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
    let report = check_one(&fifo, Some(&dir), Limits::default());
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
    match check_one(&txt, Some(&dir), Limits::default()).status {
        Status::Error { message } => assert!(message.contains(".luau"), "{message}"),
        Status::Ok => panic!("a .txt file must be refused"),
    }
    std::fs::create_dir_all(dir.join("nested")).unwrap();
    let nested = write(&dir.join("nested"), "n.luau", "x = 1");
    match check_one(&nested, Some(&dir), Limits::default()).status {
        Status::Error { message } => {
            assert!(message.contains("directly in the plugins directory"), "{message}")
        }
        Status::Ok => panic!("a nested plugin must be refused"),
    }
    // A dot-dot path that lands on the same nested file is refused the same way.
    let dotdot = dir.join("nested").join("..").join("nested").join("n.luau");
    assert!(!check_one(&dotdot, Some(&dir), Limits::default()).status.is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_plugin_over_the_size_cap_is_refused_from_its_metadata() {
    let dir = temp_dir("huge");
    let path = dir.join("huge.luau");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(MAX_PLUGIN_BYTES + 1).unwrap();
    let report = check_one(&path, Some(&dir), Limits::default());
    match report.status {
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

/// The `lapis` binary the test run built, beside the test binaries' `deps`
/// directory (unit tests do not get `CARGO_BIN_EXE_*`).
fn lapis_binary() -> PathBuf {
    let exe = std::env::current_exe().expect("current test binary");
    let target = exe.parent().and_then(|deps| deps.parent()).expect("target directory");
    let lapis = target.join("lapis");
    assert!(lapis.is_file(), "the lapis binary is beside the test deps directory: {}", lapis.display());
    lapis
}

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
fn the_cli_reads_plugins_only_from_the_config_directory() {
    let lapis = lapis_binary();
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let vault = temp_dir("cli-vault");
    write(&vault, "evil.luau", "error('vault plugin ran')");
    let xdg = temp_dir("cli-xdg");
    std::fs::create_dir_all(xdg.join("lapis").join("plugins")).unwrap();
    let run = |args: &[&str]| {
        std::process::Command::new(&lapis)
            .arg("--vault")
            .arg(&vault)
            .args(args)
            .env("XDG_CONFIG_HOME", &xdg)
            .output()
            .unwrap()
    };
    let listed = run(&["--json", "plugin", "list"]);
    assert!(listed.status.success(), "{}", String::from_utf8_lossy(&listed.stderr));
    let text = String::from_utf8_lossy(&listed.stdout);
    assert!(!text.contains("evil"), "the vault is not a plugin source: {text}");
    let checked = run(&["--json", "plugin", "check"]);
    assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
    let text = String::from_utf8_lossy(&checked.stdout);
    assert!(!text.contains("evil"), "the vault is not a plugin source: {text}");
    let _ = std::fs::remove_dir_all(&vault);
    let _ = std::fs::remove_dir_all(&xdg);
}

#[test]
fn a_clean_set_reports_ok_and_a_long_error_is_shortened() {
    let dir = temp_dir("clean");
    write(&dir, "a.luau", "x = 1");
    write(&dir, "b.luau", "y = 2");
    let reports = check(&dir, None, Limits::default());
    assert!(all_ok(&reports), "a clean set is ok: {reports:?}");

    let long = write(&dir, "c.luau", "error(string.rep('x', 300))");
    let report = check_one(&long, Some(&dir), Limits::default());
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

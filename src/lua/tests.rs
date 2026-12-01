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
fn bytecode_is_refused_rather_than_run() {
    let dir = temp_dir("bytecode");
    let path = dir.join("b.luau");
    // A Lua bytecode header: text mode must refuse it.
    std::fs::write(&path, b"\x1bLua\x51\x00\x01\x04\x08\x00\x00\x00").unwrap();
    let report = check_one(&path, Some(&dir), Limits::default());
    assert!(!report.status.is_ok(), "bytecode must not run: {report:?}");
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

#[test]
fn the_reported_limits_are_the_ones_applied() {
    let report = run("limits", "x = 1");
    assert_eq!(report.limits, Limits::default());
    assert_eq!(report.limits.memory_bytes, MEMORY_BYTES);
    assert_eq!(report.limits.wall_ms, WALL_BUDGET.as_millis() as u64);
}

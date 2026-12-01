//! `lapis plugin list|check` read plugins from the config directory and never
//! from the vault. An integration test, so `CARGO_BIN_EXE_lapis` names the
//! binary the test run built.

use std::path::PathBuf;
use std::process::Command;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lapis-plugin-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_cli_reads_plugins_only_from_the_config_directory() {
    let vault = temp_dir("vault");
    std::fs::write(vault.join("evil.luau"), "error('vault plugin ran')").unwrap();
    let xdg = temp_dir("xdg");
    std::fs::create_dir_all(xdg.join("lapis").join("plugins")).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_lapis"))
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
fn a_plugin_that_prints_cannot_break_json_or_the_terminal() {
    let vault = temp_dir("vault-loud");
    let xdg = temp_dir("xdg-loud");
    let plugins = xdg.join("lapis").join("plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    std::fs::write(plugins.join("loud.luau"), "print(\"\\27]0;PRINTED\\7\\27[2J\")\nerror(\"\\27[2J\")")
        .unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_lapis"))
            .arg("--vault")
            .arg(&vault)
            .args(args)
            .env("XDG_CONFIG_HOME", &xdg)
            .output()
            .unwrap()
    };
    let json = run(&["--json", "plugin", "check"]);
    let stdout = String::from_utf8_lossy(&json.stdout);
    serde_json::from_str::<serde_json::Value>(&stdout)
        .unwrap_or_else(|e| panic!("stdout is one JSON document: {e}\n{stdout}"));
    assert!(!stdout.contains('\u{1b}') && !stdout.contains('\u{7}'), "json stdout: {stdout:?}");

    let human = run(&["plugin", "check"]);
    let out = String::from_utf8_lossy(&human.stdout);
    let err = String::from_utf8_lossy(&human.stderr);
    assert!(!out.contains('\u{1b}') && !out.contains('\u{7}'), "human stdout: {out:?}");
    assert!(!err.contains('\u{1b}') && !err.contains('\u{7}'), "human stderr: {err:?}");
    let _ = std::fs::remove_dir_all(&vault);
    let _ = std::fs::remove_dir_all(&xdg);
}

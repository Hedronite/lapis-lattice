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

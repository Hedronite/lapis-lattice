//! G2, G0a and G4.2: discovery finds `phantom-fractal` only, stores it absolute,
//! refuses a relative configured path,
//! absence is quiet, and no Phantom crate is linked. No Phantom install is
//! needed; binaries here are stub files.

#[allow(dead_code)]
#[path = "../src/phantom/mod.rs"]
mod phantom;

use phantom::discover;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};

/// Writing a stub while another thread forks can leave it busy (ETXTBSY) on
/// Linux. Tests that write stubs or spawn hold this lock.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Owns a test temp directory and removes it even when a test panics.
struct TempDir(PathBuf);

impl TempDir {
    fn path_buf(&self) -> PathBuf {
        self.0.clone()
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<std::ffi::OsStr> for TempDir {
    fn as_ref(&self) -> &std::ffi::OsStr {
        self.0.as_os_str()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

/// Creates a uniquely named temporary directory removed on drop.
///
/// # Panics
/// Panics if the directory cannot be created.
fn temp_dir(name: &str) -> TempDir {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("lapis-phantom-{name}-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TempDir(d)
}

/// Place the built binary at `dst` without copying it on APFS; a cross-device
/// fallback keeps the test working when the target and temp dirs differ.
#[cfg(target_os = "macos")]
/// Places the built binary with a hard link and a cross-device copy fallback.
///
/// # Errors
/// Returns an I/O error when the source cannot be hard-linked or copied.
fn link_or_copy(src: &Path, dst: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => std::fs::copy(src, dst).map(|_| ()),
        Err(e) => Err(e),
    }
}

/// A stub executable. Its body exits 1, so running it would be visible.
fn stub(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&p, "#!/bin/sh\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    p
}

/// Where discovery reports `name` in `dir`: the canonical directory.
fn found(dir: &Path, name: &str) -> PathBuf {
    dir.canonicalize().unwrap().join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

fn path_of(dirs: &[&Path]) -> std::ffi::OsString {
    std::env::join_paths(dirs).unwrap()
}

#[test]
fn finds_phantom_fractal_on_path() {
    let _g = serial();
    let empty = temp_dir("path-empty");
    let bin = temp_dir("path-bin");
    stub(&bin, discover::BINARY);
    let path = path_of(&[&empty, &bin]);
    assert_eq!(discover::discover(Some(&path), None), Some(found(&bin, discover::BINARY)));
}

#[test]
fn finds_configured_path_named_phantom_fractal() {
    let _g = serial();
    let empty = temp_dir("cfg-empty");
    let bin = temp_dir("cfg-bin");
    let configured = stub(&bin, discover::BINARY);
    let want = found(&bin, discover::BINARY);
    let path = path_of(&[&empty]);
    assert_eq!(discover::discover(Some(&path), Some(&configured)), Some(want.clone()));
    assert_eq!(discover::discover(None, Some(&configured)), Some(want));
}

/// #59: a configured binary wins over one on `PATH`, and a configured path that
/// fails its checks does not fall back to `PATH`.
#[test]
fn configured_path_takes_precedence_over_path() {
    let _g = serial();
    let early = temp_dir("prec-path");
    let chosen = temp_dir("prec-cfg");
    stub(&early, discover::BINARY);
    let configured = stub(&chosen, discover::BINARY);
    let path = path_of(&[&early]);
    assert_eq!(discover::discover(Some(&path), Some(&configured)), Some(found(&chosen, discover::BINARY)));
    let missing = chosen.join("gone").join(discover::BINARY);
    assert_eq!(discover::discover(Some(&path), Some(&missing)), None, "no fallback to PATH");
    let wrong_name = stub(&chosen, "fract");
    assert_eq!(discover::discover(Some(&path), Some(&wrong_name)), None, "no fallback to PATH");
}

#[test]
fn configured_path_with_another_name_is_ignored() {
    let _g = serial();
    let bin = temp_dir("cfg-other");
    let fract = stub(&bin, "fract");
    let other = stub(&bin, "phantom");
    assert_eq!(discover::discover(None, Some(&fract)), None);
    assert_eq!(discover::discover(None, Some(&other)), None);
}

#[cfg(unix)]
#[test]
fn non_executable_file_is_not_found() {
    use std::os::unix::fs::PermissionsExt;
    let _g = serial();
    let bin = temp_dir("noexec");
    let p = stub(&bin, discover::BINARY);
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(discover::discover(Some(&path_of(&[&bin])), Some(&p)), None);
}

#[test]
fn no_binary_is_none() {
    let empty = temp_dir("none");
    assert_eq!(discover::discover(Some(&path_of(&[&empty])), None), None);
    assert_eq!(discover::discover(None, None), None);
}

#[test]
fn fract_on_path_is_never_found() {
    let _g = serial();
    let bin = temp_dir("fract-only");
    stub(&bin, "fract");
    assert_eq!(discover::discover(Some(&path_of(&[&bin])), None), None);
}

#[test]
fn earlier_fract_does_not_win() {
    let _g = serial();
    let early = temp_dir("fract-early");
    let late = temp_dir("fract-late");
    stub(&early, "fract");
    stub(&late, discover::BINARY);
    assert_eq!(
        discover::discover(Some(&path_of(&[&early, &late])), None),
        Some(found(&late, discover::BINARY))
    );
}

/// G0a: a relative `PATH` entry is joined to the current directory and stored
/// absolute, with `..` gone.
#[test]
fn relative_path_entry_is_stored_absolute() {
    let _g = serial();
    let cwd = temp_dir("rel-path");
    std::fs::create_dir_all(cwd.join("bin")).unwrap();
    std::fs::create_dir_all(cwd.join("other")).unwrap();
    stub(&cwd.join("bin"), discover::BINARY);
    let want = found(&cwd.join("bin"), discover::BINARY);
    for entry in ["bin", "./bin", "other/../bin"] {
        let got = discover::discover_from(Some(&cwd), Some(entry.as_ref()), None).unwrap();
        assert!(got.is_absolute(), "{entry}: {}", got.display());
        assert!(!got.components().any(|c| c == std::path::Component::ParentDir), "{}", got.display());
        assert_eq!(got, want, "{entry}");
    }
    // Without a current directory a relative entry cannot be made absolute.
    assert_eq!(discover::discover_from(None, Some("bin".as_ref()), None), None);
}

/// G0a: an empty entry is still skipped, even when the current directory holds
/// a `phantom-fractal`.
#[test]
fn empty_path_entry_is_still_skipped() {
    let _g = serial();
    let cwd = temp_dir("empty-entry");
    stub(&cwd, discover::BINARY);
    let sep = if cfg!(windows) { ";" } else { ":" };
    for var in ["", sep] {
        assert_eq!(discover::discover_from(Some(&cwd), Some(var.as_ref()), None), None, "{var:?}");
    }
}

/// G4.2: a relative `$LAPIS_PHANTOM_BINARY` is refused. A valid stub sits at
/// that path under the current directory and another is on `PATH`; neither is
/// returned.
#[test]
fn relative_configured_path_is_refused() {
    let _g = serial();
    let cwd = temp_dir("rel-cfg");
    let other = temp_dir("rel-cfg-path");
    std::fs::create_dir_all(cwd.join("bin")).unwrap();
    stub(&cwd.join("bin"), discover::BINARY);
    stub(&other, discover::BINARY);
    let path = path_of(&[&other]);
    for rel in ["bin", "./bin", "bin/../bin"] {
        let rel = PathBuf::from(rel).join(discover::BINARY);
        assert!(cwd.join(&rel).is_file(), "the stub is really there");
        assert_eq!(discover::discover_from(Some(&cwd), Some(&path), Some(&rel)), None, "{}", rel.display());
        assert_eq!(discover::discover_from(None, Some(&path), Some(&rel)), None, "{}", rel.display());
    }
    // The same stub named absolutely is found, so only the relative form is refused.
    let abs = cwd.join("bin").join(discover::BINARY);
    let want = found(&cwd.join("bin"), discover::BINARY);
    assert_eq!(discover::discover_from(Some(&cwd), Some(&path), Some(&abs)), Some(want));
}

/// `lapis desktop --check` with nothing on `PATH` but `fract`: exit 0 and a
/// `Phantom not found` line, no dialog, no panic.
#[test]
fn desktop_check_without_phantom_exits_zero() {
    let _g = serial();
    let vault = temp_dir("check-vault");
    let config = temp_dir("check-config");
    let bin = temp_dir("check-path");
    stub(&bin, "fract");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_lapis"))
        .args(["--vault"])
        .arg(&vault)
        .args(["desktop", "--check"])
        .env("PATH", path_of(&[&bin]))
        .env("XDG_CONFIG_HOME", &config)
        .env_remove(discover::ENV)
        .env_remove("LAPIS_VAULT")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "exit {:?}\n{stdout}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.lines().any(|l| l == "Phantom not found"), "{stdout}");
}

/// G2c: no Phantom crate in the dependency graph, under any feature.
#[test]
fn cargo_tree_has_no_phantom_crate() {
    let _g = serial();
    let out = std::process::Command::new(env!("CARGO"))
        .args(["tree", "-p", "lapis", "--all-features", "--prefix", "none", "--manifest-path"])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let tree = String::from_utf8_lossy(&out.stdout);
    assert!(tree.lines().any(|l| l.starts_with("lapis v")), "{tree}");
    let phantom: Vec<_> = tree.lines().filter(|l| l.to_ascii_lowercase().starts_with("phantom")).collect();
    assert!(phantom.is_empty(), "Phantom crate(s) in `cargo tree -p lapis`: {phantom:?}");
}

/// G5d (E-1): the warning for a relative `$LAPIS_PHANTOM_BINARY` names the
/// variable and never its value. An absolute or unset path gets none.
#[test]
fn relative_configured_path_warns_without_its_value() {
    let rel = Path::new("private-dir-e1/phantom-fractal");
    let w = discover::warning(Some(rel)).expect("a warning");
    assert!(w.contains(discover::ENV), "{w}");
    assert!(!w.contains("private-dir-e1"), "{w}");
    assert_eq!(discover::warning(Some(Path::new("/abs/phantom-fractal"))), None);
    assert_eq!(discover::warning(None), None);
}

/// G5d end to end: a relative configured binary is still refused (G4.2), and
/// `desktop --check` prints the warning once on stderr, without the value.
#[test]
fn desktop_check_warns_once_on_a_relative_configured_path() {
    let _g = serial();
    let cwd = temp_dir("warn-cwd");
    let vault = temp_dir("warn-vault");
    let config = temp_dir("warn-config");
    let other = temp_dir("warn-path");
    std::fs::create_dir_all(cwd.join("private-dir-e1")).unwrap();
    stub(&cwd.join("private-dir-e1"), discover::BINARY);
    stub(&other, discover::BINARY);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_lapis"))
        .args(["--vault"])
        .arg(&vault)
        .args(["desktop", "--check"])
        .current_dir(&cwd)
        .env(discover::ENV, PathBuf::from("private-dir-e1").join(discover::BINARY))
        .env("PATH", path_of(&[&other]))
        .env("XDG_CONFIG_HOME", &config)
        .env_remove("LAPIS_VAULT")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "exit {:?}\n{stdout}\n{stderr}", out.status);
    assert!(stdout.contains("Phantom not found"), "{stdout}");
    assert_eq!(stderr.matches(discover::RELATIVE_WARNING).count(), 1, "{stderr}");
    assert!(stderr.contains("LAPIS_PHANTOM_BINARY"), "{stderr}");
    assert!(!stderr.contains("private-dir-e1") && !stdout.contains("private-dir-e1"), "{stdout}\n{stderr}");
}

/// B5 / G1-13: `[phantom] binary` and the macOS `.app` fallback follow the
/// total precedence without ever overriding a configured invalid path.
#[test]
/// Checks configured binaries precede PATH and bundle fallback without refusing invalid values.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn config_precedes_path_and_bundle_without_fallback() {
    let _g = serial();
    let chosen = temp_dir("cfg-choose");
    let path_bin = temp_dir("cfg-path");
    let bundle_dir = temp_dir("cfg-bundle");
    let configured = stub(&chosen, discover::BINARY);
    stub(&path_bin, discover::BINARY);
    stub(&bundle_dir, discover::BINARY);
    let path = path_of(&[&path_bin]);
    let bundles = vec![bundle_dir.path_buf()];
    assert_eq!(
        discover::discover_with_config(None, Some(&path), None, Some(&configured), &bundles),
        Some(found(&chosen, discover::BINARY))
    );

    // Invalid config values (relative, missing, wrong name) refuse with no PATH or bundle fallback.
    let missing = chosen.join("gone").join(discover::BINARY);
    let wrong = stub(&chosen, "phantom");
    let exec = stub(&chosen, discover::BINARY);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exec, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    for bad in [PathBuf::from("relative").join(discover::BINARY), missing, wrong, exec] {
        assert_eq!(
            discover::discover_with_config(None, Some(&path), None, Some(&bad), &bundles),
            None,
            "{}",
            bad.display()
        );
    }
}

#[test]
/// Checks PATH precedence over bundle fallback directories.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn path_precedes_bundle_fallback() {
    let _g = serial();
    let path_bin = temp_dir("cfg-path2");
    let bundle_dir = temp_dir("cfg-bundle2");
    let empty = temp_dir("cfg-empty2");
    stub(&path_bin, discover::BINARY);
    stub(&bundle_dir, discover::BINARY);
    let path = path_of(&[&path_bin]);
    let empty_path = path_of(&[&empty]);
    let bundles = vec![bundle_dir.path_buf()];
    assert_eq!(
        discover::discover_with_config(None, Some(&path), None, None, &bundles),
        Some(found(&path_bin, discover::BINARY))
    );
    assert_eq!(
        discover::discover_with_config(None, Some(&empty_path), None, None, &bundles),
        Some(found(&bundle_dir, discover::BINARY))
    );
    assert_eq!(
        discover::discover_with_config(None, None, None, None, &bundles),
        Some(found(&bundle_dir, discover::BINARY))
    );
    assert_eq!(discover::discover_with_config(None, Some(&empty_path), None, None, &[]), None);
}

/// G1-13: env is exclusive above config; invalid env refuses with no fallback.
#[test]
/// Checks environment precedence over config and its no-fallback refusal.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn env_precedes_config_and_refuses_without_fallback() {
    let _g = serial();
    let env_dir = temp_dir("env-choose");
    let cfg_dir = temp_dir("env-cfg");
    let path_dir = temp_dir("env-path");
    let env_bin = stub(&env_dir, discover::BINARY);
    let cfg_bin = stub(&cfg_dir, discover::BINARY);
    stub(&path_dir, discover::BINARY);
    let path = path_of(&[&path_dir]);
    let bundles = vec![path_dir.path_buf()];
    assert_eq!(
        discover::discover_with_config(None, Some(&path), Some(&env_bin), Some(&cfg_bin), &bundles),
        Some(found(&env_dir, discover::BINARY))
    );
    let rel = PathBuf::from("relative").join(discover::BINARY);
    assert_eq!(
        discover::discover_with_config(None, Some(&path), Some(&rel), Some(&cfg_bin), &bundles),
        None,
        "invalid env never falls back to config, PATH or bundle"
    );
    let wrong = stub(&env_dir, "phantom");
    assert_eq!(
        discover::discover_with_config(None, Some(&path), Some(&wrong), Some(&cfg_bin), &bundles),
        None
    );
}

/// G4.2/G1-13: warnings name only the source, never a configured value.
#[test]
/// Checks configured-path warnings name only the source and never the value.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn configured_warnings_name_only_the_source() {
    let rel_env = Path::new("secret-env-dir/phantom-fractal");
    let w = discover::configured_warning(Some(rel_env), None).expect("relative env warning");
    assert_eq!(w, discover::RELATIVE_WARNING);
    assert!(!w.contains("secret-env-dir"));
    let abs_bad_env = Path::new("/secret-env-dir/phantom");
    let w = discover::configured_warning(Some(abs_bad_env), None).expect("invalid env warning");
    assert_eq!(w, discover::ENV_INVALID_WARNING);
    assert!(w.contains(discover::ENV));
    assert!(!w.contains("secret-env-dir"));

    let bad_cfg = Path::new("secret-cfg-dir/phantom-fractal");
    let w = discover::configured_warning(None, Some(bad_cfg)).expect("config warning");
    assert_eq!(w, discover::CONFIG_INVALID_WARNING);
    assert!(w.contains("[phantom] binary"));
    assert!(!w.contains("secret-cfg-dir"));
    let value = discover::configured_warning(Some(rel_env), Some(bad_cfg)).expect("env wins");
    assert_eq!(value, discover::RELATIVE_WARNING, "env warning precedes config");
    assert_eq!(discover::configured_warning(None, None), None);
}

/// B5: bundle fallback exists only for macOS `.app/Contents/MacOS` executables.
#[test]
/// Checks bundle fallback directories exist only for macOS app executables.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn bundle_fallback_is_macos_app_only() {
    let app_exe = Path::new("/Applications/Lapis.app/Contents/MacOS/lapis");
    let cli_exe = Path::new("/usr/local/bin/lapis");
    let home = Path::new("/home/people");
    assert!(discover::is_app_bundle_exe(app_exe));
    assert!(!discover::is_app_bundle_exe(cli_exe));
    assert_eq!(
        discover::app_bundle_dirs_for(app_exe, Some(home), true),
        vec![PathBuf::from("/home/people/.local/bin"), PathBuf::from("/opt/homebrew/bin")]
    );
    assert_eq!(discover::app_bundle_dirs_for(app_exe, None, true), vec![PathBuf::from("/opt/homebrew/bin")]);
    assert_eq!(
        discover::app_bundle_dirs_for(app_exe, Some(Path::new("relative-home")), true),
        vec![PathBuf::from("/opt/homebrew/bin")]
    );
    assert!(discover::app_bundle_dirs_for(app_exe, Some(home), false).is_empty());
    assert!(discover::app_bundle_dirs_for(cli_exe, Some(home), true).is_empty());
}

/// G1-13 end to end: an invalid `[phantom] binary` in config warns once with
/// the key only and still reports Phantom not found without falling back.
#[test]
/// Checks invalid config binaries warn once with the key only and no fallback.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn desktop_check_warns_once_for_invalid_config_binary() {
    let _g = serial();
    let vault = temp_dir("cfg-warn-vault");
    let config = temp_dir("cfg-warn-config");
    let dir = config.join("lapis");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), "[phantom]\nbinary = \"secret-cfg-dir/phantom-fractal\"\n")
        .unwrap();
    let path_bin = temp_dir("cfg-warn-path");
    stub(&path_bin, discover::BINARY);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_lapis"))
        .args(["--vault"])
        .arg(&vault)
        .args(["desktop", "--check"])
        .env("PATH", path_of(&[&path_bin]))
        .env("XDG_CONFIG_HOME", &config)
        .env_remove(discover::ENV)
        .env_remove("LAPIS_VAULT")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "exit {:?}\n{stdout}\n{stderr}", out.status);
    assert!(stdout.contains("Phantom not found"), "{stdout}\n{stderr}");
    assert_eq!(stderr.matches(discover::CONFIG_INVALID_WARNING).count(), 1, "{stderr}");
    assert!(stderr.contains("[phantom] binary"), "{stderr}");
    assert!(!stderr.contains("secret-cfg-dir") && !stdout.contains("secret-cfg-dir"), "{stdout}\n{stderr}");
}

/// Writes an executable stub that prints a successful phantom version envelope.
///
/// # Panics
/// Panics if the stub file or permissions cannot be written.
fn version_stub(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let body = r#"#!/bin/sh
printf '%s' '{"ok":true,"data":{"name":"phantom-fractal","version":"0.9.0","git_sha":null,"extractor_version":5,"store_schema":3},"error":null,"schema":1}'
exit 0
"#;
    std::fs::write(&p, body).expect("phantom test setup");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("phantom test setup");
    }
    p
}

/// Runs `lapis desktop --check` with explicit vault, config, PATH and optional env inputs.
///
/// # Panics
/// Panics when the child process cannot be spawned.
fn check_with(
    exe: &Path,
    vault: &Path,
    config: &Path,
    path: &OsString,
    env: Option<&Path>,
    home: Option<&Path>,
) -> std::process::Output {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["--vault"]).arg(vault).args(["desktop", "--check"]);
    cmd.env("PATH", path).env("XDG_CONFIG_HOME", config).env_remove("LAPIS_VAULT");
    if let Some(home) = home {
        cmd.env("HOME", home);
    }
    match env {
        Some(env) => {
            cmd.env(discover::ENV, env);
        }
        None => {
            cmd.env_remove(discover::ENV);
        }
    }
    cmd.output().expect("phantom test setup")
}

/// Writes `[phantom] binary` into an isolated config directory.
///
/// # Panics
/// Panics if the config directory or file cannot be written.
fn write_config(config: &Path, value: &str) {
    let dir = config.join("lapis");
    std::fs::create_dir_all(&dir).expect("phantom test setup");
    std::fs::write(dir.join("config.toml"), format!("[phantom]\nbinary = \"{value}\"\n"))
        .expect("phantom test setup");
}

#[test]
/// Checks a valid config binary is used when the environment variable is unset.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn desktop_check_uses_valid_config_binary_when_env_is_unset() {
    let _g = serial();
    let (vault, config, bin_dir, path_bin) =
        (temp_dir("cv-vault"), temp_dir("cv-config"), temp_dir("cv-bin"), temp_dir("cv-path"));
    version_stub(&bin_dir, discover::BINARY);
    write_config(&config, &bin_dir.join(discover::BINARY).display().to_string());
    let out = check_with(
        Path::new(env!("CARGO_BIN_EXE_lapis")),
        &vault,
        &config,
        &path_of(&[&path_bin]),
        None,
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "exit {:?}\n{stdout}\n{stderr}", out.status);
    let want = found(&bin_dir, discover::BINARY);
    assert!(stdout.contains(&format!("phantom: {}", want.display())), "{stdout}\n{stderr}");
    assert!(stdout.contains("phantom version: ok"), "{stdout}");
}

#[test]
/// Checks a valid environment binary wins over a configured binary.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn desktop_check_env_wins_over_valid_config_binary() {
    let _g = serial();
    let (vault, config, env_dir, path_bin) =
        (temp_dir("ce-vault"), temp_dir("ce-config"), temp_dir("ce-bin"), temp_dir("ce-path"));
    version_stub(&env_dir, discover::BINARY);
    write_config(&config, "/missing/phantom-fractal");
    let phantom = env_dir.join(discover::BINARY);
    let out = check_with(
        Path::new(env!("CARGO_BIN_EXE_lapis")),
        &vault,
        &config,
        &path_of(&[&path_bin]),
        Some(&phantom),
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "exit {:?}\n{stdout}\n{stderr}", out.status);
    let want = found(&env_dir, discover::BINARY);
    assert!(stdout.contains(&format!("phantom: {}", want.display())), "{stdout}\n{stderr}");
    assert!(!stderr.contains("[phantom] binary"), "{stderr}");
}

#[test]
/// Checks a valid environment binary is used when config is unset.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn desktop_check_uses_valid_env_binary_when_config_is_unset() {
    let _g = serial();
    let (vault, config, env_dir, path_bin) =
        (temp_dir("ev-vault"), temp_dir("ev-config"), temp_dir("ev-bin"), temp_dir("ev-path"));
    version_stub(&env_dir, discover::BINARY);
    let phantom = env_dir.join(discover::BINARY);
    let out = check_with(
        Path::new(env!("CARGO_BIN_EXE_lapis")),
        &vault,
        &config,
        &path_of(&[&path_bin]),
        Some(&phantom),
        None,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "exit {:?}\n{stdout}\n{stderr}", out.status);
    let want = found(&env_dir, discover::BINARY);
    assert!(stdout.contains(&format!("phantom: {}", want.display())), "{stdout}\n{stderr}");
    assert!(stdout.contains("phantom version: ok"), "{stdout}");
}

#[cfg(target_os = "macos")]
#[test]
/// Checks macOS .app launch discovers HOME local bin while a CLI binary does not.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn app_bundle_fallback_finds_home_local_bin_only_inside_macos_app() {
    let _g = serial();
    let (vault, config, home) = (temp_dir("ab-vault"), temp_dir("ab-config"), temp_dir("ab-home"));
    let local_bin = home.join(".local/bin");
    std::fs::create_dir_all(&local_bin).expect("phantom test setup");
    version_stub(&local_bin, discover::BINARY);
    let app_root = temp_dir("ab-root");
    let app_exe_dir = app_root.join("Lapis.app/Contents/MacOS");
    std::fs::create_dir_all(&app_exe_dir).expect("phantom test setup");
    let app_exe = app_exe_dir.join("lapis");
    link_or_copy(Path::new(env!("CARGO_BIN_EXE_lapis")), &app_exe).expect("phantom test setup");
    let empty_path = temp_dir("ab-empty-path");
    let path = path_of(&[&empty_path]);
    let out = check_with(&app_exe, &vault, &config, &path, None, Some(&home));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "exit {:?}\n{stdout}\n{stderr}", out.status);
    let want = found(&local_bin, discover::BINARY);
    assert!(stdout.contains(&format!("phantom: {}", want.display())), "{stdout}\n{stderr}");
    let cli_root = temp_dir("ab-cli");
    let cli_exe = cli_root.join("lapis");
    link_or_copy(Path::new(env!("CARGO_BIN_EXE_lapis")), &cli_exe).expect("phantom test setup");
    let outside = check_with(&cli_exe, &vault, &config, &path, None, Some(&home));
    let stdout = String::from_utf8_lossy(&outside.stdout);
    assert!(outside.status.success(), "{stdout}");
    assert!(
        stdout.contains("Phantom not found") && !stdout.contains(&want.display().to_string()),
        "{stdout}"
    );
}

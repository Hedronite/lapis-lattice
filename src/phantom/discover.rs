//! Find the Phantom code-graph binary (D1).
//!
//! Only an executable named `phantom-fractal` counts. Precedence is total:
//! `$LAPIS_PHANTOM_BINARY` (exclusive when set), then `[phantom] binary` in the
//! config (exclusive when set), then `PATH`, then on macOS a trailing fallback
//! for a binary launched inside a `*.app/Contents/MacOS` bundle. A configured
//! path that is relative or invalid is refused with no fallback, so a writable
//! folder early on `PATH` cannot override the operator's choice. A relative
//! path is never joined to the current directory, and the warning names the
//! variable or config key, never its value.
//!
//! Std only, so the `tests/phantom_*.rs` files can include this module directly.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The executable name Lapis looks for, and the only one.
pub(crate) const BINARY: &str = "phantom-fractal";

/// Environment variable naming a configured `phantom-fractal` path.
pub(crate) const ENV: &str = "LAPIS_PHANTOM_BINARY";

/// Printed once when `$LAPIS_PHANTOM_BINARY` is relative (G5d, E-1). It names
/// the variable and never its value.
pub(crate) const RELATIVE_WARNING: &str =
    "lapis: warning: LAPIS_PHANTOM_BINARY is not an absolute path, so Lapis ignores it";

/// Printed once when `$LAPIS_PHANTOM_BINARY` is absolute but not a usable binary.
pub const ENV_INVALID_WARNING: &str =
    "lapis: warning: LAPIS_PHANTOM_BINARY is not an absolute executable phantom-fractal, so Lapis ignores it";

/// Printed once when `[phantom] binary` is not an absolute usable binary.
pub const CONFIG_INVALID_WARNING: &str =
    "lapis: warning: [phantom] binary is not an absolute executable phantom-fractal, so Lapis ignores it";

/// Discovery against this process's `PATH`, `$LAPIS_PHANTOM_BINARY`, and
/// current directory, without a configurator value.
pub(crate) fn from_env() -> Option<PathBuf> {
    let configured = std::env::var_os(ENV).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(warning) = configured_warning(configured.as_deref(), None) {
        eprintln!("{warning}");
    }
    let path_var = std::env::var_os("PATH");
    if configured.is_some() {
        return discover(path_var.as_deref(), configured.as_deref());
    }
    if let Some(found) = discover(path_var.as_deref(), None) {
        return Some(found);
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let bundle = app_bundle_dirs_for(&exe, home.as_deref(), cfg!(target_os = "macos"));
    bundle.iter().find_map(|dir| configured_path(&dir.join(file_name())))
}

/// Discovery with an optional `[phantom] binary` value from the config.
/// `$LAPIS_PHANTOM_BINARY` still wins exclusively and refuses without fallback.
pub fn from_env_and_config(config_binary: Option<&str>) -> Option<PathBuf> {
    let config_value = config_binary.map(str::trim).filter(|v| !v.is_empty()).map(PathBuf::from);
    if config_value.is_none() {
        return from_env();
    }
    let env_value = std::env::var_os(ENV).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(warning) = configured_warning(env_value.as_deref(), config_value.as_deref()) {
        eprintln!("{warning}");
    }
    let cwd = std::env::current_dir().ok();
    let path_var = std::env::var_os("PATH");
    let exe = std::env::current_exe().unwrap_or_default();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let bundle = app_bundle_dirs_for(&exe, home.as_deref(), cfg!(target_os = "macos"));
    discover_with_config(
        cwd.as_deref(),
        path_var.as_deref(),
        env_value.as_deref(),
        config_value.as_deref(),
        &bundle,
    )
}

/// Warning for the first configured source, naming only the variable or key.
pub fn configured_warning(
    env_configured: Option<&Path>,
    config_configured: Option<&Path>,
) -> Option<&'static str> {
    if let Some(configured) = env_configured {
        if let Some(warning) = warning(Some(configured)) {
            return Some(warning);
        }
        return configured_path(configured).is_none().then_some(ENV_INVALID_WARNING);
    }
    config_configured
        .filter(|configured| configured_path(configured).is_none())
        .map(|_| CONFIG_INVALID_WARNING)
}

/// Total precedence with explicit inputs for tests.
pub fn discover_with_config(
    cwd: Option<&Path>,
    path_var: Option<&OsStr>,
    env_configured: Option<&Path>,
    config_configured: Option<&Path>,
    bundle_dirs: &[PathBuf],
) -> Option<PathBuf> {
    if let Some(configured) = env_configured.or(config_configured) {
        return configured_path(configured);
    }
    if let Some(found) = discover_from(cwd, path_var, None) {
        return Some(found);
    }
    bundle_dirs.iter().find_map(|dir| configured_path(&dir.join(file_name())))
}

/// [`RELATIVE_WARNING`] when a configured path is set and relative.
pub(crate) fn warning(configured: Option<&Path>) -> Option<&'static str> {
    configured.is_some_and(|p| !p.is_absolute()).then_some(RELATIVE_WARNING)
}

/// [`discover_from`] with relative paths resolved against the current directory.
pub(crate) fn discover(path_var: Option<&OsStr>, configured: Option<&Path>) -> Option<PathBuf> {
    discover_from(std::env::current_dir().ok().as_deref(), path_var, configured)
}

/// `configured` when set, if it is absolute, its file name is `phantom-fractal`
/// and it is an executable file; otherwise, with nothing configured,
/// `phantom-fractal` on `path_var` (a `PATH`-style list). A configured path
/// that fails its checks, a relative one included, is `None`: it never falls
/// back to `PATH`. Relative `PATH` entries are joined to `cwd`; with no `cwd`
/// they are skipped.
pub(crate) fn discover_from(
    cwd: Option<&Path>,
    path_var: Option<&OsStr>,
    configured: Option<&Path>,
) -> Option<PathBuf> {
    let Some(configured) = configured else { return on_path(cwd, path_var) };
    configured_path(configured)
}

fn configured_path(configured: &Path) -> Option<PathBuf> {
    if !configured.is_absolute() || !named(configured) {
        return None;
    }
    settle(configured).filter(|p| is_executable(p))
}

fn on_path(cwd: Option<&Path>, path_var: Option<&OsStr>) -> Option<PathBuf> {
    // An empty entry would mean the current directory; skip it rather than
    // pick up a binary from wherever `lapis` happens to be run.
    std::env::split_paths(path_var?)
        .filter(|dir| !dir.as_os_str().is_empty())
        .filter_map(|dir| absolute(cwd, &dir.join(file_name())))
        .filter_map(|p| settle(&p))
        .find(|p| is_executable(p))
}

fn absolute(cwd: Option<&Path>, p: &Path) -> Option<PathBuf> {
    if p.is_absolute() { Some(p.to_path_buf()) } else { cwd.map(|c| c.join(p)) }
}

/// Canonical parent joined with the original file name. `None` when the
/// parent does not exist.
fn settle(p: &Path) -> Option<PathBuf> {
    let name = p.file_name()?;
    let parent = p.parent().filter(|d| !d.as_os_str().is_empty())?;
    Some(parent.canonicalize().ok()?.join(name))
}

/// Whether `exe` sits inside a macOS `*.app/Contents/MacOS` bundle.
pub fn is_app_bundle_exe(exe: &Path) -> bool {
    exe.parent().is_some_and(|p| p.ends_with("Contents/MacOS"))
        && exe.ancestors().nth(3).is_some_and(|p| p.extension().is_some_and(|e| e == "app"))
}

/// Trailing bundle-only fallback dirs: `$HOME/.local/bin` (when absolute) and
/// `/opt/homebrew/bin`. Empty unless macOS and launched from a `.app`.
pub(crate) fn app_bundle_dirs_for(exe: &Path, home: Option<&Path>, macos: bool) -> Vec<PathBuf> {
    if !macos || !is_app_bundle_exe(exe) {
        return Vec::new();
    }
    let mut dirs = Vec::new();
    if let Some(home) = home.filter(|home| home.is_absolute()) {
        dirs.push(home.join(".local/bin"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs
}

pub(crate) fn file_name() -> String {
    format!("{BINARY}{}", std::env::consts::EXE_SUFFIX)
}

pub(crate) fn named(p: &Path) -> bool {
    p.file_name().is_some_and(|n| n == OsStr::new(&file_name()))
}

#[cfg(unix)]
pub(crate) fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(crate) fn is_executable(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Creates a uniquely named temporary directory for discovery unit tests.
    ///
    /// # Panics
    /// Panics if the directory cannot be created.
    fn temp_dir(name: &str) -> PathBuf {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("lapis-discover-unit-{name}-{}-{seq}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Writes a failing executable stub named `name` inside `dir`.
    ///
    /// # Panics
    /// Panics if the stub file or permissions cannot be written.
    fn stub(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&path, "#!/bin/sh\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    /// Returns the canonical directory path joined with the executable name.
    ///
    /// # Panics
    /// Panics if the directory cannot be canonicalized.
    fn canonical(dir: &Path, name: &str) -> PathBuf {
        dir.canonicalize().unwrap().join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }

    #[test]
    /// Covers pure precedence checks and every bundle fallback branch.
    ///
    /// # Panics
    /// Panics when a discovery assertion fails.
    fn pure_discovery_precedence_and_bundle_fallback_are_covered() {
        let empty = temp_dir("empty");
        let bundle = temp_dir("bundle");
        let chosen = temp_dir("chosen");
        let path_bin = stub(&bundle, BINARY);
        let configured = stub(&chosen, BINARY);
        let want_bin = canonical(&bundle, BINARY);
        let want_cfg = canonical(&chosen, BINARY);
        let empty_path = std::env::join_paths([&empty]).unwrap();
        let bundles = vec![bundle.clone()];
        assert_eq!(
            discover_with_config(None, Some(&empty_path), None, None, &bundles),
            Some(want_bin.clone())
        );
        let parent = path_bin.ancestors().nth(1).unwrap();
        let parent_path = std::env::join_paths([parent]).unwrap();
        assert_eq!(
            discover_with_config(None, Some(parent_path.as_os_str()), None, None, &bundles),
            Some(want_bin.clone())
        );
        assert_eq!(discover_with_config(None, None, None, None, &bundles), Some(want_bin));
        assert_eq!(discover_with_config(None, Some(&empty_path), None, None, &[]), None);
        assert_eq!(
            discover_with_config(None, Some(&empty_path), Some(&configured), None, &bundles),
            Some(want_cfg.clone())
        );
        assert_eq!(
            discover_with_config(None, Some(&empty_path), None, Some(&configured), &bundles),
            Some(want_cfg)
        );
        let bad = Path::new("relative/phantom-fractal");
        assert_eq!(
            discover_with_config(None, Some(&empty_path), Some(bad), Some(&configured), &bundles),
            None
        );
        assert_eq!(discover_with_config(None, Some(&empty_path), None, Some(bad), &bundles), None);
        std::fs::remove_dir_all(empty).ok();
        std::fs::remove_dir_all(bundle).ok();
        std::fs::remove_dir_all(chosen).ok();
    }

    #[test]
    /// Covers warning messages and all bundle platform helper branches.
    ///
    /// # Panics
    /// Panics when a warning or platform assertion fails.
    fn warning_and_bundle_helpers_cover_every_branch() {
        let rel = Path::new("rel/phantom-fractal");
        assert_eq!(configured_warning(Some(rel), None), Some(RELATIVE_WARNING));
        assert_eq!(configured_warning(Some(Path::new("/x/phantom")), None), Some(ENV_INVALID_WARNING));
        assert_eq!(configured_warning(None, Some(Path::new("/x/phantom"))), Some(CONFIG_INVALID_WARNING));
        let chosen = temp_dir("warn");
        let good = stub(&chosen, BINARY);
        assert_eq!(configured_warning(Some(&good), None), None);
        assert_eq!(configured_warning(None, Some(&good)), None);
        assert_eq!(configured_warning(None, None), None);
        std::fs::remove_dir_all(chosen).ok();

        let app = Path::new("/Applications/Lapis.app/Contents/MacOS/lapis");
        let cli = Path::new("/usr/local/bin/lapis");
        let home = Path::new("/home/people");
        assert!(is_app_bundle_exe(app));
        assert!(!is_app_bundle_exe(cli));
        assert!(!is_app_bundle_exe(Path::new("/tmp/Lapis.app/lapis")));
        assert!(!is_app_bundle_exe(Path::new("/tmp/Contents/MacOS/lapis")));
        assert!(!is_app_bundle_exe(Path::new("/tmp/Lapis.app/Contents/Sub/lapis")));
        assert_eq!(
            app_bundle_dirs_for(app, Some(home), true),
            vec![PathBuf::from("/home/people/.local/bin"), PathBuf::from("/opt/homebrew/bin")]
        );
        assert_eq!(app_bundle_dirs_for(app, None, true), vec![PathBuf::from("/opt/homebrew/bin")]);
        assert_eq!(
            app_bundle_dirs_for(app, Some(Path::new("relative-home")), true),
            vec![PathBuf::from("/opt/homebrew/bin")]
        );
        assert!(app_bundle_dirs_for(app, Some(home), false).is_empty());
        assert!(app_bundle_dirs_for(cli, Some(home), true).is_empty());
    }
}

//! Finder-safe executable discovery and child environment sanitization.
//!
//! GUI apps start with a minimal `PATH` and no shell startup files, so probes
//! look at `$PATH`, the macOS Homebrew/local `.app` fallbacks, and the Lapis
//! data `bin` directory without ever asking a shell.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use lapis_desktop::services::TerminalMuxKind;

/// Tools discovered for terminal launch and palette actions.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Discoveries {
    /// Fish shell executable.
    pub fish: Option<PathBuf>,
    /// Nushell executable (system or lazily installed under the data dir).
    pub nu: Option<PathBuf>,
    /// Herdr multiplexer executable.
    pub herdr: Option<PathBuf>,
    /// Zellij multiplexer executable.
    pub zellij: Option<PathBuf>,
    /// Rex session executable.
    pub rex: Option<PathBuf>,
    /// KittyBrowser (`kb`) executable.
    pub kb: Option<PathBuf>,
}

/// Child terminal type. Alacritty and direct shells get xterm-256color;
/// Ghostty-specific TERM advertising belongs to G3.
pub const CHILD_TERM: &str = "xterm-256color";
/// Child color capability advertised to every spawned program.
pub const CHILD_COLORTERM: &str = "truecolor";
/// Locale used when the parent has no non-empty LANG.
pub const DEFAULT_LANG: &str = "en_US.UTF-8";
/// Herdr's pane variables that must never leak into a child.
pub const HERDR_ENV_KEYS: [&str; 6] = [
    "HERDR_ENV",
    "HERDR_PANE_ID",
    "HERDR_TAB_ID",
    "HERDR_WORKSPACE_ID",
    "HERDR_SOCKET_PATH",
    "HERDR_BIN_PATH",
];

/// Platform data directory for Lapis: macOS Application Support, or XDG data home.
pub fn data_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let xdg = std::env::var_os("XDG_DATA_HOME");
    data_dir_from(home.as_deref(), xdg.as_deref(), cfg!(target_os = "macos"))
}

/// Pure data-dir calculation with explicit inputs.
fn data_dir_from(home: Option<&Path>, xdg_data_home: Option<&OsStr>, macos: bool) -> Option<PathBuf> {
    if macos {
        return home.map(|h| h.join("Library").join("Application Support").join("lapis"));
    }
    match xdg_data_home.filter(|value| !value.is_empty()) {
        Some(xdg) => Some(PathBuf::from(xdg).join("lapis")),
        None => home.map(|h| h.join(".local").join("share").join("lapis")),
    }
}

/// True when `path` is a regular executable file.
pub fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Build the search directory list: inherited PATH first, then macOS Homebrew
/// and user-local fallbacks. The `nu` data fallback is appended by the caller.
fn search_dirs_from(
    env_path: Option<&OsStr>,
    home: Option<&Path>,
    macos: bool,
    data_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = env_path
        .map(|value| std::env::split_paths(value).filter(|p| !p.as_os_str().is_empty()).collect())
        .unwrap_or_default();
    if macos {
        push_unique(&mut dirs, PathBuf::from("/opt/homebrew/bin"));
    }
    push_unique(&mut dirs, PathBuf::from("/usr/local/bin"));
    if let Some(home) = home {
        push_unique(&mut dirs, home.join(".local").join("bin"));
    }
    for standard in ["/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
        push_unique(&mut dirs, PathBuf::from(standard));
    }
    if let Some(data) = data_dir {
        dirs.push(data.join("bin"));
    }
    dirs
}

fn push_unique(dirs: &mut Vec<PathBuf>, dir: PathBuf) {
    if !dirs.contains(&dir) {
        dirs.push(dir);
    }
}

/// Find one executable in explicit directories.
pub fn find_in(dirs: &[PathBuf], program: &str) -> Option<PathBuf> {
    dirs.iter().map(|dir| dir.join(program)).find(|candidate| is_executable(candidate))
}

/// Discover all supported terminal tools under explicit directories. `nu` uses
/// the trailing `<data_dir>/lapis/bin` directory only as its last fallback.
pub fn discover_in(dirs: &[PathBuf], data_dir: Option<&Path>) -> Discoveries {
    let nu = find_in(dirs, "nu")
        .or_else(|| data_dir.map(|d| d.join("bin").join("nu")).filter(|p| is_executable(p)));
    Discoveries {
        fish: find_in(dirs, "fish"),
        nu,
        herdr: find_in(dirs, "herdr"),
        zellij: find_in(dirs, "zellij"),
        rex: find_in(dirs, "rex"),
        kb: find_in(dirs, "kb"),
    }
}

/// Discover tools against this process's environment.
pub fn discover_all() -> Discoveries {
    let env_path = std::env::var_os("PATH");
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let data = data_dir();
    let dirs =
        search_dirs_from(env_path.as_deref(), home.as_deref(), cfg!(target_os = "macos"), data.as_deref());
    discover_in(&dirs, data.as_deref())
}

/// Choose a direct shell program for `None`/`auto`, named shells, or a
/// validated absolute executable path. Order is fish -> nu -> `$SHELL` -> `/bin/sh`.
///
/// # Errors
/// Returns an error when a named shell is unavailable or a configured path is
/// not an absolute executable, or when no shell fallback can be found.
pub fn choose_shell(
    shell: Option<&str>,
    discoveries: &Discoveries,
    env_shell: Option<&OsStr>,
) -> Result<PathBuf, String> {
    match shell.map(str::trim) {
        None | Some("") | Some("auto") => auto_shell(discoveries, env_shell),
        Some("fish") => discoveries.fish.clone().ok_or_else(|| "fish was not found in PATH".into()),
        Some("nu") => discoveries
            .nu
            .clone()
            .ok_or_else(|| "nu was not found; install it with `lapis terminal install-nu`".into()),
        Some(path) => configured_shell(Path::new(path)),
    }
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn auto_shell(discoveries: &Discoveries, env_shell: Option<&OsStr>) -> Result<PathBuf, String> {
    if let Some(fish) = &discoveries.fish {
        return Ok(fish.clone());
    }
    if let Some(nu) = &discoveries.nu {
        return Ok(nu.clone());
    }
    if let Some(shell) = env_shell.map(PathBuf::from).filter(|p| is_executable(p)) {
        return Ok(shell);
    }
    let fallback = PathBuf::from("/bin/sh");
    if is_executable(&fallback) {
        Ok(fallback)
    } else {
        Err("no usable shell found (fish, nu, $SHELL, /bin/sh)".into())
    }
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn configured_shell(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(format!("terminal.shell must be an absolute path: {}", path.display()));
    }
    if !is_executable(path) {
        return Err(format!("terminal.shell is not executable: {}", path.display()));
    }
    Ok(path.to_path_buf())
}

/// Map a vault path to a Herdr session name `lapis-<slug>-<hash8>` using only
/// ASCII `[A-Za-z0-9._-]`, non-empty and never `.` or `..`.
pub fn herdr_session_slug(vault: &Path) -> String {
    let raw = vault.to_string_lossy();
    let basis = vault.file_name().map(|name| name.to_string_lossy()).unwrap_or_else(|| raw.clone());
    format!("lapis-{}-{}", slug_text(&basis), hash8(&raw))
}

fn slug_text(basis: &str) -> String {
    let mut slug = String::new();
    for ch in basis.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            slug.push(ch);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let trimmed: String = slug.trim_matches(['.', '-', '_']).chars().take(32).collect();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." { "vault".into() } else { trimmed }
}

fn hash8(raw: &str) -> String {
    let digest = Sha256::digest(raw.as_bytes());
    let mut hash = String::new();
    for byte in digest.iter().take(4) {
        hash.push_str(&format!("{byte:02x}"));
    }
    hash
}

/// True when `key` is any inherited Herdr pane/session variable.
pub fn is_herdr_env_key(key: &OsStr) -> bool {
    key.to_string_lossy().starts_with("HERDR_")
}

/// Collect every `HERDR_*` key from a captured environment snapshot.
pub fn herdr_keys<'a>(inherited: impl IntoIterator<Item = (&'a OsStr, &'a OsStr)>) -> Vec<OsString> {
    inherited
        .into_iter()
        .filter(|(key, _)| is_herdr_env_key(key))
        .map(|(key, _)| key.to_os_string())
        .collect()
}

fn inherited_value<'a>(inherited: &'a [(OsString, OsString)], key: &str) -> Option<&'a OsStr> {
    inherited.iter().rev().find(|(name, _)| name == key).map(|(_, value)| value.as_os_str())
}

/// Build the child PATH: inherited PATH, Finder fallbacks, and the data `bin`
/// directory strictly trailing.
fn child_path(
    inherited: &[(OsString, OsString)],
    home: Option<&Path>,
    macos: bool,
    data_dir: Option<&Path>,
) -> OsString {
    let env_path = inherited_value(inherited, "PATH");
    let mut dirs: Vec<PathBuf> = env_path
        .map(|value| std::env::split_paths(value).filter(|p| !p.as_os_str().is_empty()).collect())
        .unwrap_or_default();
    if macos {
        push_unique(&mut dirs, PathBuf::from("/opt/homebrew/bin"));
    }
    push_unique(&mut dirs, PathBuf::from("/usr/local/bin"));
    if let Some(home) = home {
        push_unique(&mut dirs, home.join(".local").join("bin"));
    }
    for standard in ["/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
        push_unique(&mut dirs, PathBuf::from(standard));
    }
    if let Some(data) = data_dir {
        let bin = data.join("bin");
        dirs.retain(|dir| dir != &bin);
        dirs.push(bin);
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

/// The private temp dir exported as `TMPDIR` to child programs.
pub fn child_tmpdir(data_dir: Option<&Path>) -> PathBuf {
    data_dir.map(|dir| dir.join("tmp")).unwrap_or_else(std::env::temp_dir)
}

#[cfg(feature = "desktop")]
pub use command_env::apply_child_env;

#[cfg(feature = "desktop")]
mod command_env {
    use super::{
        CHILD_COLORTERM, CHILD_TERM, DEFAULT_LANG, HERDR_ENV_KEYS, child_path, child_tmpdir, herdr_keys,
        inherited_value,
    };
    use portable_pty::CommandBuilder;
    use std::ffi::{OsStr, OsString};
    use std::path::{Path, PathBuf};

    /// Strip ALL inherited `HERDR_*` keys, then set a clean `TERM`,
    /// `COLORTERM=truecolor`, `LANG`, `TMPDIR`, and trailing data-bin `PATH`.
    pub fn apply_child_env(
        cmd: &mut CommandBuilder,
        inherited: &[(OsString, OsString)],
        data_dir: Option<&Path>,
        macos: bool,
    ) {
        for key in herdr_keys(inherited.iter().map(|(k, v)| (k.as_os_str(), v.as_os_str()))) {
            cmd.env_remove(key);
        }
        for key in HERDR_ENV_KEYS {
            cmd.env_remove(key);
        }
        cmd.env("TERM", CHILD_TERM);
        cmd.env("COLORTERM", CHILD_COLORTERM);
        let lang = inherited_value(inherited, "LANG")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| OsStr::new(DEFAULT_LANG));
        cmd.env("LANG", lang);
        let home = inherited_value(inherited, "HOME").map(PathBuf::from);
        cmd.env("PATH", child_path(inherited, home.as_deref(), macos, data_dir));
        cmd.env("TMPDIR", child_tmpdir(data_dir));
    }
}

/// Resolve the mux command for a preset/mux setting. `None` means use a direct
/// shell; missing mux binaries degrade cleanly only for the default preset.
pub fn mux_command(
    preset: lapis_desktop::services::TerminalLaunchPreset,
    mux: TerminalMuxKind,
    discoveries: &Discoveries,
    slug: &str,
) -> Option<(PathBuf, Vec<String>)> {
    use lapis_desktop::services::TerminalLaunchPreset as Preset;
    if preset == Preset::DefaultShell {
        return default_mux(mux, discoveries, slug);
    }
    if preset == Preset::Herdr {
        return discoveries.herdr.clone().map(|bin| (bin, vec!["--session".into(), slug.into()]));
    }
    if preset == Preset::Zellij {
        return discoveries.zellij.clone().map(|bin| (bin, vec!["--session".into(), slug.into()]));
    }
    if preset == Preset::Rex {
        return discoveries.rex.clone().map(|bin| (bin, vec!["attach".into(), slug.into()]));
    }
    None
}

fn default_mux(
    mux: TerminalMuxKind,
    discoveries: &Discoveries,
    slug: &str,
) -> Option<(PathBuf, Vec<String>)> {
    let (bin, args) = if mux == TerminalMuxKind::Herdr {
        (discoveries.herdr.as_ref(), vec!["--session".into(), slug.into()])
    } else if mux == TerminalMuxKind::Zellij {
        (discoveries.zellij.as_ref(), vec!["--session".into(), slug.into()])
    } else if mux == TerminalMuxKind::Rex {
        (discoveries.rex.as_ref(), vec!["attach".into(), slug.into()])
    } else {
        (None, Vec::new())
    };
    bin.map(|path| (path.clone(), args))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    fn temp_dir(label: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("lapis-discover-{label}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir created");
        dir
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[cfg(unix)]
    fn write_exe(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent dir");
        }
        std::fs::write(path, body).expect("stub written");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod stub");
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn data_dir_uses_platform_rules() {
        let home = Path::new("/home/operator");
        assert_eq!(
            data_dir_from(Some(home), None, true),
            Some(PathBuf::from("/home/operator/Library/Application Support/lapis"))
        );
        assert_eq!(
            data_dir_from(Some(home), None, false),
            Some(PathBuf::from("/home/operator/.local/share/lapis"))
        );
        assert_eq!(
            data_dir_from(Some(home), Some(OsStr::new("/xdg/data")), false),
            Some(PathBuf::from("/xdg/data/lapis"))
        );
        assert_eq!(
            data_dir_from(Some(home), Some(OsStr::new("")), false),
            Some(home.join(".local/share/lapis"))
        );
        assert_eq!(data_dir_from(None, None, true), None);
        assert_eq!(data_dir_from(None, None, false), None);
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn search_dirs_keep_path_order_and_append_fallbacks() {
        let home = Path::new("/home/me");
        let data = PathBuf::from("/data/lapis");
        let dirs = search_dirs_from(Some(OsStr::new("/a:/b:/a")), Some(home), true, Some(&data));
        assert_eq!(dirs.first(), Some(&PathBuf::from("/a")));
        assert!(dirs.contains(&PathBuf::from("/b")));
        assert!(dirs.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert!(dirs.contains(&home.join(".local/bin")));
        assert_eq!(dirs.last(), Some(&data.join("bin")));
        let linux = search_dirs_from(None, None, false, None);
        assert!(!linux.contains(&PathBuf::from("/opt/homebrew/bin")));
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[cfg(unix)]
    #[test]
    fn discover_reads_executables_and_nu_data_fallback() {
        let root = temp_dir("tools");
        let bin = root.join("path");
        let data = root.join("data");
        write_exe(&bin.join("fish"), "#!/bin/sh\n");
        write_exe(&bin.join("herdr"), "#!/bin/sh\n");
        write_exe(&bin.join("zellij"), "#!/bin/sh\n");
        write_exe(&bin.join("rex"), "#!/bin/sh\n");
        write_exe(&bin.join("kb"), "#!/bin/sh\n");
        write_exe(&data.join("bin").join("nu"), "#!/bin/sh\n");
        std::fs::write(bin.join("not-exec"), "x").expect("file");
        let dirs = vec![bin.clone()];
        let found = discover_in(&dirs, Some(&data));
        assert_eq!(found.fish.as_deref(), Some(bin.join("fish").as_path()));
        assert_eq!(found.nu.as_deref(), Some(data.join("bin").join("nu").as_path()));
        assert_eq!(found.herdr, Some(bin.join("herdr")));
        assert_eq!(found.zellij, Some(bin.join("zellij")));
        assert_eq!(found.rex, Some(bin.join("rex")));
        assert_eq!(found.kb, Some(bin.join("kb")));
        assert!(!is_executable(&bin.join("not-exec")));
        assert!(find_in(&dirs, "absent").is_none());
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn choose_shell_precedes_fish_nu_shell_then_sh() {
        let mut d = Discoveries::default();
        let fish = PathBuf::from("/opt/fish");
        let nu = PathBuf::from("/opt/nu");
        assert_eq!(
            choose_shell(None, &d, Some(OsStr::new("/bin/sh"))).expect("fallback sh"),
            PathBuf::from("/bin/sh")
        );
        d.fish = Some(fish.clone());
        d.nu = Some(nu.clone());
        assert_eq!(choose_shell(Some("auto"), &d, None).expect("fish wins"), fish);
        d.fish = None;
        assert_eq!(choose_shell(None, &d, None).expect("nu wins"), nu);
        assert_eq!(choose_shell(Some("nu"), &d, None).expect("named nu"), nu);
        assert!(choose_shell(Some("fish"), &d, None).expect_err("fish missing").contains("fish"));
        d.nu = None;
        assert!(choose_shell(Some("nu"), &d, None).expect_err("nu missing").contains("install-nu"));
        assert_eq!(
            choose_shell(None, &d, Some(OsStr::new("/bin/sh"))).expect("env shell"),
            PathBuf::from("/bin/sh")
        );
        assert!(
            choose_shell(None, &d, Some(OsStr::new("/no/such/shell"))).expect("sh fallback").is_absolute()
        );
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[cfg(unix)]
    #[test]
    fn choose_shell_checks_absolute_config_paths() {
        let root = temp_dir("shell");
        let exe = root.join("myshell");
        write_exe(&exe, "#!/bin/sh\n");
        let d = Discoveries::default();
        assert_eq!(choose_shell(Some(&exe.to_string_lossy()), &d, None).expect("absolute"), exe);
        let relative = choose_shell(Some("relative/shell"), &d, None).expect_err("relative refused");
        assert!(relative.contains("absolute path"), "{relative}");
        let missing = choose_shell(Some("/no/such/shell"), &d, None).expect_err("missing refused");
        assert!(missing.contains("not executable"), "{missing}");
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn herdr_session_slug_is_safe_for_arbitrary_paths() {
        let cases = [
            "/vaults/Notes",
            "/vaults/with spaces/My Vault",
            "/vaults/日本/ノート",
            "/vaults/...",
            "/",
            &format!("/vaults/{}", "a".repeat(300)),
        ];
        for case in cases {
            let slug = herdr_session_slug(Path::new(case));
            assert!(slug.starts_with("lapis-"), "{slug}");
            assert!(slug.len() <= 47, "{slug}");
            assert_ne!(slug, ".", "{slug}");
            assert_ne!(slug, "..", "{slug}");
            assert!(
                slug.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')),
                "{slug}"
            );
            let last = slug.rsplit('-').next().expect("hash part");
            assert_eq!(last.len(), 8, "{slug}");
            assert!(last.bytes().all(|b| b.is_ascii_hexdigit()), "{slug}");
        }
        assert_ne!(herdr_session_slug(Path::new("/a/one")), herdr_session_slug(Path::new("/b/two")));
        assert_eq!(
            herdr_session_slug(Path::new("/vaults/Notes")),
            herdr_session_slug(Path::new("/vaults/Notes"))
        );
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn herdr_keys_find_every_prefix_and_children_path_is_trailing() {
        let inherited = vec![
            (OsString::from("PATH"), OsString::from("/usr/bin:/bin")),
            (OsString::from("HERDR_ENV"), OsString::from("1")),
            (OsString::from("HERDR_CUSTOM"), OsString::from("x")),
            (OsString::from("KEEP"), OsString::from("1")),
        ];
        let keys = herdr_keys(inherited.iter().map(|(k, v)| (k.as_os_str(), v.as_os_str())));
        assert_eq!(keys, vec![OsString::from("HERDR_ENV"), OsString::from("HERDR_CUSTOM")]);
        assert!(is_herdr_env_key(OsStr::new("HERDR_ENV")));
        assert!(!is_herdr_env_key(OsStr::new("HEDRON")));
        let data = Path::new("/data/lapis");
        let path = child_path(&inherited, Some(Path::new("/home/u")), true, Some(data));
        let list: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(list.first(), Some(&PathBuf::from("/usr/bin")));
        assert_eq!(list.last(), Some(&data.join("bin")));
        assert!(list.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert_eq!(child_tmpdir(Some(data)), data.join("tmp"));
        assert_eq!(child_tmpdir(None), std::env::temp_dir());
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn mux_command_maps_presets_and_falls_back_when_missing() {
        use lapis_desktop::services::TerminalLaunchPreset as Preset;
        let mut d = Discoveries::default();
        assert!(mux_command(Preset::DefaultShell, TerminalMuxKind::Herdr, &d, "lapis-v-12345678").is_none());
        assert!(mux_command(Preset::Herdr, TerminalMuxKind::None, &d, "s").is_none());
        d.herdr = Some(PathBuf::from("/bin/herdr"));
        d.zellij = Some(PathBuf::from("/bin/zellij"));
        d.rex = Some(PathBuf::from("/bin/rex"));
        let slug = "lapis-v-12345678";
        let (program, args) =
            mux_command(Preset::DefaultShell, TerminalMuxKind::Herdr, &d, slug).expect("herdr");
        assert_eq!(program, PathBuf::from("/bin/herdr"));
        assert_eq!(args, vec!["--session".to_string(), slug.to_string()]);
        assert_eq!(mux_command(Preset::Herdr, TerminalMuxKind::None, &d, slug).expect("herdr").1, args);
        assert_eq!(
            mux_command(Preset::Zellij, TerminalMuxKind::None, &d, slug).expect("zellij").0,
            PathBuf::from("/bin/zellij")
        );
        assert_eq!(mux_command(Preset::Rex, TerminalMuxKind::None, &d, slug).expect("rex").1[0], "attach");
        assert!(mux_command(Preset::DefaultShell, TerminalMuxKind::None, &d, slug).is_none());
        assert!(mux_command(Preset::Fish, TerminalMuxKind::Herdr, &d, slug).is_none());
        assert!(mux_command(Preset::KittyBrowser, TerminalMuxKind::Herdr, &d, slug).is_none());
        assert!(mux_command(Preset::DefaultShell, TerminalMuxKind::Zellij, &d, slug).is_some());
        assert!(mux_command(Preset::DefaultShell, TerminalMuxKind::Rex, &d, slug).is_some());
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[cfg(feature = "desktop")]
    #[test]
    fn apply_child_env_strips_all_herdr_and_sets_clean_fields() {
        let inherited = vec![
            (OsString::from("PATH"), OsString::from("/usr/bin:/bin")),
            (OsString::from("HOME"), OsString::from("/home/u")),
            (OsString::from("LANG"), OsString::from("")),
            (OsString::from("HERDR_ENV"), OsString::from("1")),
            (OsString::from("HERDR_PANE_ID"), OsString::from("w1:p1")),
            (OsString::from("HERDR_TAB_ID"), OsString::from("t1")),
            (OsString::from("HERDR_WORKSPACE_ID"), OsString::from("w1")),
            (OsString::from("HERDR_SOCKET_PATH"), OsString::from("/tmp/sock")),
            (OsString::from("HERDR_BIN_PATH"), OsString::from("/bin/herdr")),
            (OsString::from("HERDR_EXTRA"), OsString::from("leak")),
        ];
        let mut cmd = portable_pty::CommandBuilder::new("/bin/sh");
        for (key, value) in &inherited {
            cmd.env(key, value);
        }
        let data = Path::new("/data/lapis");
        apply_child_env(&mut cmd, &inherited, Some(data), true);
        for (key, _) in &inherited {
            if is_herdr_env_key(key) || key == "HERDR_EXTRA" {
                assert_eq!(cmd.get_env(key), None, "should strip {}", key.to_string_lossy());
            }
        }
        assert_eq!(cmd.get_env("TERM"), Some(OsStr::new(CHILD_TERM)));
        assert_eq!(cmd.get_env("COLORTERM"), Some(OsStr::new(CHILD_COLORTERM)));
        assert_eq!(cmd.get_env("LANG"), Some(OsStr::new(DEFAULT_LANG)));
        assert_eq!(cmd.get_env("TMPDIR"), Some(data.join("tmp").as_os_str()));
        let path = cmd.get_env("PATH").expect("PATH set");
        let last = std::env::split_paths(path).last().expect("last path");
        assert_eq!(last, data.join("bin"));
        // A second call with a non-empty LANG preserves it.
        let inherited = vec![(OsString::from("LANG"), OsString::from("fr_FR.UTF-8"))];
        apply_child_env(&mut cmd, &inherited, None, false);
        assert_eq!(cmd.get_env("LANG"), Some(OsStr::new("fr_FR.UTF-8")));
    }
}

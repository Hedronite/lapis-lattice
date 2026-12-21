//! Finder-safe executable discovery and child environment sanitization.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use lapis_desktop::services::TerminalMuxKind;

/// Tools discovered for terminal launch and palette actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Discoveries {
    /// Fish shell executable.
    pub(crate) fish: Option<PathBuf>,
    /// Nushell executable (system or lazily installed under the data dir).
    pub(crate) nu: Option<PathBuf>,
    /// Herdr multiplexer executable.
    pub(crate) herdr: Option<PathBuf>,
    /// Zellij multiplexer executable.
    pub(crate) zellij: Option<PathBuf>,
    /// Rex session executable.
    pub(crate) rex: Option<PathBuf>,
    /// KittyBrowser (`kb`) executable.
    pub(crate) kb: Option<PathBuf>,
}

/// Child terminal type for direct shells.
pub(crate) const CHILD_TERM: &str = "xterm-256color";
/// Child color capability advertised to every spawned program.
pub(crate) const CHILD_COLORTERM: &str = "truecolor";
/// Locale used when the parent has no non-empty LANG.
pub(crate) const DEFAULT_LANG: &str = "en_US.UTF-8";
/// Herdr's pane variables that must never leak into a child.
pub(crate) const HERDR_ENV_KEYS: [&str; 6] = [
    "HERDR_ENV",
    "HERDR_PANE_ID",
    "HERDR_TAB_ID",
    "HERDR_WORKSPACE_ID",
    "HERDR_SOCKET_PATH",
    "HERDR_BIN_PATH",
];

/// Platform data directory for Lapis: macOS Application Support, or XDG data home.
pub(crate) fn data_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let xdg = std::env::var_os("XDG_DATA_HOME");
    data_dir_from(home.as_deref(), xdg.as_deref(), cfg!(target_os = "macos"))
}

fn data_dir_from(home: Option<&Path>, xdg: Option<&OsStr>, macos: bool) -> Option<PathBuf> {
    if macos {
        return home.map(|h| h.join("Library").join("Application Support").join("lapis"));
    }
    match xdg.filter(|value| !value.is_empty()) {
        Some(xdg) => Some(PathBuf::from(xdg).join("lapis")),
        None => home.map(|h| h.join(".local").join("share").join("lapis")),
    }
}

/// True when `path` is a regular executable file.
pub(crate) fn is_executable(path: &Path) -> bool {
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

fn search_dirs(path_var: Option<&OsStr>, home: Option<&Path>, macos: bool) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = path_var
        .map(|value| std::env::split_paths(value).filter(|p| !p.as_os_str().is_empty()).collect())
        .unwrap_or_default();
    let mut fallbacks = vec![PathBuf::from("/usr/local/bin")];
    if macos {
        fallbacks.insert(0, PathBuf::from("/opt/homebrew/bin"));
    }
    if let Some(home) = home {
        fallbacks.push(home.join(".local").join("bin"));
    }
    for standard in ["/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
        fallbacks.push(PathBuf::from(standard));
    }
    for dir in fallbacks {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// Discover all supported terminal tools under explicit directories. `nu` uses
/// the trailing `<data_dir>/lapis/bin` directory only as its last fallback.
pub(crate) fn discover_in(dirs: &[PathBuf], data_dir: Option<&Path>) -> Discoveries {
    let find = |program: &str| dirs.iter().map(|dir| dir.join(program)).find(|p| is_executable(p));
    let nu = find("nu").or_else(|| data_dir.map(|d| d.join("bin").join("nu")).filter(|p| is_executable(p)));
    Discoveries {
        fish: find("fish"),
        nu,
        herdr: find("herdr"),
        zellij: find("zellij"),
        rex: find("rex"),
        kb: find("kb"),
    }
}

/// Discover tools against this process's environment.
pub(crate) fn discover_all() -> Discoveries {
    let env_path = std::env::var_os("PATH");
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let data = data_dir();
    let dirs = search_dirs(env_path.as_deref(), home.as_deref(), cfg!(target_os = "macos"));
    discover_in(&dirs, data.as_deref())
}

/// Choose a direct shell program for `None`/`auto`, named shells, or a
/// validated absolute executable path. Order is fish -> nu -> `$SHELL` -> `/bin/sh`.
///
/// # Errors
/// Returns an error when a named shell is unavailable, a configured path is not
/// an absolute executable, or no shell fallback can be found.
pub(crate) fn choose_shell(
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
        Some(path) => {
            let configured = Path::new(path);
            let usable = configured.is_absolute() && is_executable(configured);
            if usable {
                Ok(configured.to_path_buf())
            } else {
                Err(format!("terminal.shell must be an absolute executable path: {path}"))
            }
        }
    }
}

/// # Errors
/// Returns an error when validation, I/O, or an external command fails.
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

/// Map a vault path to a Herdr session name `lapis-<slug>-<hash8>` using only
/// ASCII `[A-Za-z0-9._-]`, non-empty and never `.` or `..`.
pub(crate) fn herdr_session_slug(vault: &Path) -> String {
    let raw = vault.to_string_lossy();
    let basis = vault.file_name().map(|name| name.to_string_lossy()).unwrap_or_else(|| raw.clone());
    let mut slug = String::new();
    for ch in basis.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            slug.push(ch);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let mut trimmed: String = slug.trim_matches(['.', '-', '_']).chars().take(32).collect();
    if trimmed.is_empty() {
        trimmed = "vault".into();
    }
    let mut hash = String::new();
    for byte in Sha256::digest(raw.as_bytes()).iter().take(4) {
        hash.push_str(&format!("{byte:02x}"));
    }
    format!("lapis-{trimmed}-{hash}")
}

fn inherited_value<'a>(inherited: &'a [(OsString, OsString)], key: &str) -> Option<&'a OsStr> {
    inherited.iter().rev().find(|(name, _)| name == key).map(|(_, value)| value.as_os_str())
}

fn child_path(inherited: &[(OsString, OsString)], data_dir: Option<&Path>) -> OsString {
    let home = inherited_value(inherited, "HOME").map(PathBuf::from);
    let mut dirs =
        search_dirs(inherited_value(inherited, "PATH"), home.as_deref(), cfg!(target_os = "macos"));
    if let Some(data) = data_dir {
        let bin = data.join("bin");
        dirs.retain(|dir| dir != &bin);
        dirs.push(bin);
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

/// Temporary directory shared by the child TMPDIR and Kitty temp-file medium.
pub(crate) fn child_tmpdir(data_dir: Option<&Path>) -> PathBuf {
    let dir = data_dir.map(|dir| dir.join("tmp")).unwrap_or_else(std::env::temp_dir);
    std::fs::canonicalize(&dir).unwrap_or(dir)
}

#[cfg(feature = "desktop")]
pub(crate) use command_env::apply_child_env;

#[cfg(feature = "desktop")]
mod command_env {
    use super::{CHILD_COLORTERM, CHILD_TERM, DEFAULT_LANG, HERDR_ENV_KEYS, child_path, inherited_value};
    use portable_pty::CommandBuilder;
    use std::ffi::{OsStr, OsString};
    use std::path::Path;

    /// Strip ALL inherited `HERDR_*` keys, then set a clean `TERM`,
    /// `COLORTERM=truecolor`, `LANG`, `TMPDIR`, and trailing data-bin `PATH`.
    pub(crate) fn apply_child_env(
        cmd: &mut CommandBuilder,
        inherited: &[(OsString, OsString)],
        data_dir: Option<&Path>,
    ) {
        for (key, _) in inherited {
            if key.to_string_lossy().starts_with("HERDR_") {
                cmd.env_remove(key);
            }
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
        cmd.env("PATH", child_path(inherited, data_dir));
        cmd.env("TMPDIR", super::child_tmpdir(data_dir));
    }
}

/// Resolve the mux command for a preset/mux setting. `None` means use a direct
/// shell; missing mux binaries degrade cleanly only for the default preset.
#[derive(Debug)]
pub(crate) struct MuxLaunch {
    /// Multiplexer executable path.
    pub(crate) program: PathBuf,
    /// Multiplexer command arguments.
    pub(crate) args: Vec<String>,
}

pub(crate) fn mux_command(
    preset: lapis_desktop::services::TerminalLaunchPreset,
    mux: TerminalMuxKind,
    discoveries: &Discoveries,
    slug: &str,
) -> Option<MuxLaunch> {
    use lapis_desktop::services::TerminalLaunchPreset as Preset;
    let (bin, attach): (Option<&PathBuf>, bool) = if preset == Preset::DefaultShell {
        let mux_bin = if mux == TerminalMuxKind::Herdr {
            discoveries.herdr.as_ref()
        } else if mux == TerminalMuxKind::Zellij {
            discoveries.zellij.as_ref()
        } else if mux == TerminalMuxKind::Rex {
            discoveries.rex.as_ref()
        } else {
            None
        };
        (mux_bin, mux == TerminalMuxKind::Rex)
    } else if preset == Preset::Herdr {
        (discoveries.herdr.as_ref(), false)
    } else if preset == Preset::Zellij {
        (discoveries.zellij.as_ref(), false)
    } else if preset == Preset::Rex {
        (discoveries.rex.as_ref(), true)
    } else {
        (None, false)
    };
    let flags = ["--session", "attach"];
    let flag = flags.get(usize::from(attach)).copied().unwrap_or("--session");
    bin.map(|path| MuxLaunch { program: path.clone(), args: vec![flag.to_string(), slug.to_string()] })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_tools() -> Discoveries {
        Discoveries { fish: None, nu: None, herdr: None, zellij: None, rex: None, kb: None }
    }

    /// # Panics
    /// Panics when a test assertion fails.
    fn temp_dir(label: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("lapis-discover-{label}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir created");
        dir
    }

    #[cfg(unix)]
    /// # Panics
    /// Panics when a test assertion fails.
    fn write_exe(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent dir");
        }
        std::fs::write(path, body).expect("stub written");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod stub");
    }

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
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

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn search_dirs_keep_path_order_and_append_fallbacks() {
        let home = Path::new("/home/me");
        let dirs = search_dirs(Some(OsStr::new("/a:/b:/a")), Some(home), true);
        assert_eq!(dirs.first(), Some(&PathBuf::from("/a")));
        assert!(dirs.contains(&PathBuf::from("/b")));
        assert!(dirs.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert!(dirs.contains(&home.join(".local/bin")));
        assert!(!search_dirs(None, None, false).contains(&PathBuf::from("/opt/homebrew/bin")));
        let deduped = search_dirs(Some(OsStr::new("/usr/bin:/usr/local/bin:/a::/b:")), None, false);
        assert_eq!(deduped.iter().filter(|dir| *dir == &PathBuf::from("/usr/bin")).count(), 1);
        assert!(deduped.iter().all(|dir| !dir.as_os_str().is_empty()));
    }

    #[cfg(unix)]
    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn discover_reads_executables_and_nu_data_fallback() {
        let root = temp_dir("tools");
        let bin = root.join("path");
        let data = root.join("data");
        for tool in ["fish", "herdr", "zellij", "rex", "kb"] {
            write_exe(&bin.join(tool), "#!/bin/sh\n");
        }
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
        let empty: Vec<PathBuf> = Vec::new();
        assert!(discover_in(&empty, None).kb.is_none());
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn choose_shell_precedes_fish_nu_shell_then_sh() {
        let mut d = no_tools();
        let fish = PathBuf::from("/opt/fish");
        let nu = PathBuf::from("/opt/nu");
        assert_eq!(
            choose_shell(None, &d, Some(OsStr::new("/bin/sh"))).expect("fallback"),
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

    #[cfg(unix)]
    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn choose_shell_checks_absolute_config_paths() {
        let root = temp_dir("shell");
        let exe = root.join("myshell");
        write_exe(&exe, "#!/bin/sh\n");
        let d = no_tools();
        assert_eq!(choose_shell(Some(&exe.to_string_lossy()), &d, None).expect("absolute"), exe);
        assert!(choose_shell(Some("relative/shell"), &d, None).expect_err("relative").contains("absolute"));
        assert!(
            choose_shell(Some("/no/such/shell"), &d, None)
                .expect_err("missing")
                .contains("absolute executable")
        );
        let relative = PathBuf::from(format!("lapis-relative-shell-{}", std::process::id()));
        write_exe(&relative, "#!/bin/sh\n");
        let relative_error =
            choose_shell(Some(&relative.to_string_lossy()), &d, None).expect_err("relative existing");
        let _ignored = std::fs::remove_file(&relative);
        assert!(relative_error.contains("absolute"), "{relative_error}");
        std::fs::remove_dir_all(root).expect("cleanup");
    }

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn herdr_session_slug_is_safe_for_arbitrary_paths() {
        let long = format!("/vaults/{}", "a".repeat(300));
        for case in [
            "/vaults/Notes",
            "/vaults/with spaces/My Vault",
            "/vaults/日本/ノート",
            "/vaults/...",
            "/",
            &long,
        ] {
            let slug = herdr_session_slug(Path::new(case));
            assert!(slug.starts_with("lapis-"), "{slug}");
            assert!(slug.len() <= 47, "{slug}");
            assert_ne!(slug, ".");
            assert_ne!(slug, "..");
            assert!(
                slug.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')),
                "{slug}"
            );
            let last = slug.rsplit('-').next().expect("hash part");
            assert_eq!(last.len(), 8, "{slug}");
            assert!(last.bytes().all(|b| b.is_ascii_hexdigit()), "{slug}");
        }
        assert_eq!(
            herdr_session_slug(Path::new("/vaults/Notes")),
            herdr_session_slug(Path::new("/vaults/Notes"))
        );
        assert!(
            herdr_session_slug(Path::new("/vaults/My.Vault_Name-2")).starts_with("lapis-My.Vault_Name-2-")
        );
        assert!(herdr_session_slug(Path::new("/vaults/a  b")).starts_with("lapis-a-b-"));
    }

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn herdr_keys_and_child_path_and_tmpdir() {
        let inherited = vec![
            (OsString::from("PATH"), OsString::from("/usr/bin:/bin")),
            (OsString::from("HOME"), OsString::from("/home/u")),
            (OsString::from("HERDR_ENV"), OsString::from("1")),
            (OsString::from("HERDR_CUSTOM"), OsString::from("x")),
        ];
        let data = Path::new("/data/lapis");
        let path = child_path(&inherited, Some(data));
        let list: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(list.first(), Some(&PathBuf::from("/usr/bin")));
        assert_eq!(list.last(), Some(&data.join("bin")));
        assert!(list.contains(&PathBuf::from("/opt/homebrew/bin")) || !cfg!(target_os = "macos"));
    }

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn mux_command_maps_presets_and_falls_back_when_missing() {
        use lapis_desktop::services::TerminalLaunchPreset as Preset;
        let mut d = no_tools();
        assert!(mux_command(Preset::DefaultShell, TerminalMuxKind::Herdr, &d, "lapis-v-12345678").is_none());
        assert!(mux_command(Preset::Herdr, TerminalMuxKind::None, &d, "s").is_none());
        d.herdr = Some(PathBuf::from("/bin/herdr"));
        d.zellij = Some(PathBuf::from("/bin/zellij"));
        d.rex = Some(PathBuf::from("/bin/rex"));
        let slug = "lapis-v-12345678";
        let launch = mux_command(Preset::DefaultShell, TerminalMuxKind::Herdr, &d, slug).expect("herdr");
        assert_eq!(launch.program, PathBuf::from("/bin/herdr"));
        assert_eq!(launch.args, vec!["--session".to_string(), slug.to_string()]);
        let args = launch.args;
        assert_eq!(mux_command(Preset::Herdr, TerminalMuxKind::None, &d, slug).expect("herdr").args, args);
        assert_eq!(
            mux_command(Preset::Zellij, TerminalMuxKind::None, &d, slug).expect("zellij").program,
            PathBuf::from("/bin/zellij")
        );
        assert_eq!(
            mux_command(Preset::Rex, TerminalMuxKind::None, &d, slug)
                .expect("rex")
                .args
                .first()
                .expect("arg"),
            "attach"
        );
        assert!(mux_command(Preset::DefaultShell, TerminalMuxKind::None, &d, slug).is_none());
        assert!(mux_command(Preset::Fish, TerminalMuxKind::Herdr, &d, slug).is_none());
        assert!(mux_command(Preset::KittyBrowser, TerminalMuxKind::Herdr, &d, slug).is_none());
        assert!(mux_command(Preset::DefaultShell, TerminalMuxKind::Zellij, &d, slug).is_some());
        assert!(mux_command(Preset::DefaultShell, TerminalMuxKind::Rex, &d, slug).is_some());
    }

    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
    fn data_dir_and_discover_all_match_process_environment() {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let xdg = std::env::var_os("XDG_DATA_HOME");
        let expected_dir = data_dir_from(home.as_deref(), xdg.as_deref(), cfg!(target_os = "macos"));
        assert_eq!(data_dir(), expected_dir);
        let dirs =
            search_dirs(std::env::var_os("PATH").as_deref(), home.as_deref(), cfg!(target_os = "macos"));
        assert_eq!(discover_all(), discover_in(&dirs, data_dir().as_deref()));
    }

    #[cfg(feature = "desktop")]
    #[test]
    /// # Panics
    /// Panics when a test assertion fails.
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
            cmd.env(key.as_os_str(), value.as_os_str());
        }
        let data = Path::new("/data/lapis");
        apply_child_env(&mut cmd, &inherited, Some(data));
        for (key, _) in &inherited {
            if key.to_string_lossy().starts_with("HERDR_") {
                assert_eq!(cmd.get_env(key), None, "should strip {}", key.to_string_lossy());
            }
        }
        assert_eq!(cmd.get_env("TERM"), Some(OsStr::new(CHILD_TERM)));
        assert_eq!(cmd.get_env("COLORTERM"), Some(OsStr::new(CHILD_COLORTERM)));
        assert_eq!(cmd.get_env("LANG"), Some(OsStr::new(DEFAULT_LANG)));
        assert_eq!(cmd.get_env("TMPDIR"), Some(data.join("tmp").as_os_str()));
        let path = cmd.get_env("PATH").expect("PATH set");
        assert_eq!(std::env::split_paths(path).last().expect("last"), data.join("bin"));
        let inherited = vec![(OsString::from("LANG"), OsString::from("fr_FR.UTF-8"))];
        apply_child_env(&mut cmd, &inherited, None);
        assert_eq!(cmd.get_env("LANG"), Some(OsStr::new("fr_FR.UTF-8")));
        let expected = std::fs::canonicalize(std::env::temp_dir()).unwrap_or_else(|_| std::env::temp_dir());
        assert_eq!(cmd.get_env("TMPDIR"), Some(expected.as_os_str()));
    }
}

//! Explicit lazy Nushell 0.118.0 (MIT) installer.
//!
//! Zero startup/background network: only `lapis terminal install-nu` or the
//! explicit UI action calls this. The archive SHA-256 is checked before any
//! destination or staging work, the tar listing is validated with system `tar
//! -tvzf`/`-tzf`, and only the allowlisted `nu` + `LICENSE` members are
//! extracted into a staging directory, signed on macOS, smoke-run, and renamed.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use lapis_desktop::services::NuInstallResult;
use sha2::{Digest, Sha256};

use super::discover;

/// Pinned Nushell release used by every platform branch.
pub const NU_VERSION: &str = "0.118.0";
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_STDERR_CHARS: usize = 240;
const MAX_VERSION_CHARS: usize = 120;

/// One pinned platform asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NuPin {
    /// Target label.
    pub platform: &'static str,
    /// Official release URL.
    pub url: &'static str,
    /// Pinned tarball SHA-256.
    pub sha256: &'static str,
}

/// macOS arm64 official archive.
pub const PIN_MACOS_AARCH64: NuPin = NuPin {
    platform: "macos-aarch64",
    url: "https://github.com/nushell/nushell/releases/download/0.118.0/nu-0.118.0-aarch64-apple-darwin.tar.gz",
    sha256: "c5068c9eb4f4d78504ac8acf5899655964db42ee6aa443256970bf02e89a046c",
};

/// Linux x86-64 official archive.
pub const PIN_LINUX_X86_64: NuPin = NuPin {
    platform: "linux-x86_64",
    url: "https://github.com/nushell/nushell/releases/download/0.118.0/nu-0.118.0-x86_64-unknown-linux-gnu.tar.gz",
    sha256: "914a5c3ba77a5c9395400247fd132de523b94026c16ff26921434a7ecd67c010",
};

/// Options for one explicit install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NuInstallOptions {
    /// Destination directory; defaults to `<app_data>/lapis`.
    pub dest_dir: Option<PathBuf>,
    /// Existing local archive (offline/tests); otherwise downloaded with system curl.
    pub archive_file: Option<PathBuf>,
}

/// Pin for an explicit platform label.
///
/// # Errors
/// Returns an unsupported-platform error for any other label.
pub fn pin_for_platform(platform: &str) -> Result<NuPin, String> {
    match platform {
        "macos-aarch64" => Ok(PIN_MACOS_AARCH64),
        "linux-x86_64" => Ok(PIN_LINUX_X86_64),
        other => Err(format!("Nushell {NU_VERSION} auto-install is unsupported on {other}")),
    }
}

/// Host platform label for the pinned asset.
///
/// # Errors
/// Returns an error on unsupported host targets.
fn current_platform() -> Result<&'static str, String> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Ok("macos-aarch64")
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Ok("linux-x86_64")
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64")
    )))]
    {
        Err(format!(
            "Nushell {NU_VERSION} auto-install is unsupported on {}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ))
    }
}

/// Current platform pin.
///
/// # Errors
/// Returns an unsupported-platform error on other targets.
pub fn current_pin() -> Result<NuPin, String> {
    pin_for_platform(current_platform()?)
}

/// Default application data destination for the lazy install.
///
/// # Errors
/// Returns an error when no application data directory is available.
fn default_dest_dir() -> Result<PathBuf, String> {
    discover::data_dir().ok_or_else(|| "no application data directory for nu".into())
}

/// Install the pinned Nushell release explicitly.
///
/// # Errors
/// Returns an error when the platform is unsupported, curl or the SHA-256
/// check fails, the archive is unsafe or incomplete, signing fails, or the
/// `nu --version` smoke does not report the pinned version.
pub fn install_nu(options: &NuInstallOptions) -> Result<NuInstallResult, String> {
    let pin = current_pin()?;
    let dest = match &options.dest_dir {
        Some(dir) => dir.clone(),
        None => default_dest_dir()?,
    };
    let source = acquire_archive(&pin, options)?;
    install_from_archive(&source.archive, &dest, pin.sha256, NU_VERSION, cfg!(target_os = "macos"))
}

#[derive(Debug)]
struct ArchiveSource {
    archive: PathBuf,
    _guard: Option<TempDirGuard>,
}

/// Fetch or reuse the archive using system curl.
///
/// # Errors
/// Returns an error when the download or local archive check fails.
fn acquire_archive(pin: &NuPin, options: &NuInstallOptions) -> Result<ArchiveSource, String> {
    acquire_archive_with(Path::new("curl"), pin, options)
}

/// Fetch or reuse the archive with an explicit curl program for tests.
///
/// # Errors
/// Returns an error when the temp dir, download, or file reuse fails.
fn acquire_archive_with(
    curl: &Path,
    pin: &NuPin,
    options: &NuInstallOptions,
) -> Result<ArchiveSource, String> {
    if let Some(file) = &options.archive_file {
        return Ok(ArchiveSource { archive: file.clone(), _guard: None });
    }
    let guard = TempDirGuard::new("lapis-nu-download")?;
    let archive = guard.path().join("nu.tar.gz");
    run_curl(curl, pin.url, &archive)?;
    Ok(ArchiveSource { archive, _guard: Some(guard) })
}

#[derive(Debug)]
struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    /// # Errors
    /// Returns an error when the staging directory cannot be created.
    fn new(prefix: &str) -> Result<Self, String> {
        Self::new_in(&std::env::temp_dir(), prefix)
    }

    /// # Errors
    /// Returns an error when the staging directory cannot be created.
    fn new_in(parent: &Path, prefix: &str) -> Result<Self, String> {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = parent.join(format!("{prefix}{}-{n}", std::process::id()));
        fs::create_dir(&path).map_err(|e| format!("create staging dir {}: {e}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// # Errors
/// Returns an error when the staging directory cannot be created.
fn install_from_archive(
    archive: &Path,
    dest: &Path,
    expected_sha256: &str,
    expected_version: &str,
    macos_sign: bool,
) -> Result<NuInstallResult, String> {
    let digest = verify_sha256(archive, expected_sha256)?;
    let plan = validate_archive(archive)?;
    let (stage, staged_nu) = stage_archive(archive, &plan, dest)?;
    let version = finish_staged(&staged_nu, macos_sign, expected_version)?;
    publish_result(stage.path(), dest, digest, version, macos_sign)
}

/// # Errors
/// Returns an error when destination creation, extraction, or chmod fails.
fn stage_archive(archive: &Path, plan: &ArchivePlan, dest: &Path) -> Result<(TempDirGuard, PathBuf), String> {
    fs::create_dir_all(dest).map_err(|e| format!("create {}: {e}", dest.display()))?;
    let stage = TempDirGuard::new_in(dest, ".nu-stage-")?;
    extract_allowlisted(archive, plan, stage.path())?;
    let staged_nu = stage.path().join("nu");
    set_executable(&staged_nu)?;
    Ok((stage, staged_nu))
}

/// # Errors
/// Returns an error when signing, verification, or the version smoke fails.
fn finish_staged(staged_nu: &Path, macos_sign: bool, expected_version: &str) -> Result<String, String> {
    if macos_sign {
        sign_macos(staged_nu)?;
    }
    smoke_version(staged_nu, expected_version)
}

/// # Errors
/// Returns an error when the final renames fail.
fn publish_result(
    stage: &Path,
    dest: &Path,
    digest: String,
    version: String,
    macos_sign: bool,
) -> Result<NuInstallResult, String> {
    let (path, _license) = publish(stage, dest)?;
    Ok(NuInstallResult { path: path.display().to_string(), version, sha256: digest, signed: macos_sign })
}

/// # Errors
/// Returns an error when the archive cannot be opened, read, or has the wrong digest.
fn verify_sha256(path: &Path, expected: &str) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let meta = file.metadata().map_err(|e| format!("stat {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{}: archive is not a regular file", path.display()));
    }
    if meta.len() > MAX_ARCHIVE_BYTES {
        return Err(format!("{}: archive exceeds {MAX_ARCHIVE_BYTES} bytes", path.display()));
    }
    let actual = sha256_hex(file)?;
    if actual != expected {
        return Err(format!(
            "nu archive SHA-256 mismatch for {}: expected {expected}, got {actual}",
            path.display()
        ));
    }
    Ok(actual)
}

/// # Errors
/// Returns an error when the archive cannot be read.
fn sha256_hex(mut reader: impl Read) -> Result<String, String> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("read archive: {e}"))?;
        if n == 0 {
            break;
        }
        let chunk = buf.get(..n).ok_or_else(|| "archive read length out of range".to_string())?;
        hasher.update(chunk);
    }
    Ok(hex_lower(&hasher.finalize()))
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// # Errors
/// Returns an error when curl cannot be started or exits non-zero.
fn run_curl(curl: &Path, url: &str, output: &Path) -> Result<(), String> {
    let result = Command::new(curl)
        .args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--tlsv1.2"])
        .arg("--output")
        .arg(output)
        .arg(url)
        .output()
        .map_err(|e| format!("run {}: {e}", curl.display()))?;
    if result.status.success() {
        return Ok(());
    }
    Err(format!("curl failed ({}): {}", result.status, tail(&result.stderr)))
}

fn tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.trim().chars().rev().take(MAX_STDERR_CHARS).collect::<String>().chars().rev().collect()
}

#[derive(Debug)]
struct ArchivePlan {
    root: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    Regular,
    Directory,
}

/// # Errors
/// Returns an error when the archive cannot be listed or has a non-regular/hardlink entry.
fn tar_listing(archive: &Path, flag: &str) -> Result<String, String> {
    let output =
        Command::new("tar").arg(flag).arg(archive).output().map_err(|e| format!("run tar {flag}: {e}"))?;
    if !output.status.success() {
        return Err(format!("tar {flag} failed ({}): {}", output.status, tail(&output.stderr)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// # Errors
/// Returns an error when the archive listing is malformed, unsafe, or misses nu/LICENSE.
fn validate_archive(path: &Path) -> Result<ArchivePlan, String> {
    let names = tar_listing(path, "-tzf")?;
    let verbose = tar_listing(path, "-tvzf")?;
    let names: Vec<&str> = names.lines().collect();
    let verbose: Vec<&str> = verbose.lines().collect();
    if names.is_empty() || names.len() != verbose.len() {
        return Err(format!("tar listing mismatch for {}", path.display()));
    }
    let mut state = PlanState::default();
    for (index, name) in names.iter().enumerate() {
        let line = verbose.get(index).copied().unwrap_or_default();
        state.visit(name, verbose_kind(line)?)?;
    }
    state.finish()
}

/// # Errors
/// Returns an error for symlinks, hardlinks, or unsupported tar entry types.
fn verbose_kind(line: &str) -> Result<EntryKind, String> {
    if line.contains(" -> ") || line.contains(" link to ") {
        return Err("tar symlink/hardlink entry refused".into());
    }
    match line.as_bytes().first().copied() {
        Some(b'-') => Ok(EntryKind::Regular),
        Some(b'd') => Ok(EntryKind::Directory),
        Some(b'l' | b'h') => Err("tar symlink/hardlink entry refused".into()),
        Some(other) => Err(format!("tar entry has unsupported type {other}")),
        None => Err("empty tar verbose entry".into()),
    }
}

#[derive(Default)]
struct PlanState {
    root: Option<String>,
    nu: bool,
    license: bool,
}

impl PlanState {
    /// # Errors
    /// Returns an error when the path is unsafe or outside the archive root.
    fn visit(&mut self, name: &str, kind: EntryKind) -> Result<(), String> {
        let clean = validate_path(name)?;
        match kind {
            EntryKind::Directory => self.visit_directory(&clean),
            EntryKind::Regular => self.visit_regular(&clean),
        }
    }

    /// # Errors
    /// Returns an error when the directory is nested or another root was seen.
    fn visit_directory(&mut self, path: &str) -> Result<(), String> {
        if path.contains('/') {
            return Err(format!("tar directory entry is not allowlisted: {path}"));
        }
        self.set_root(path)
    }

    /// # Errors
    /// Returns an error when the path is not `<root>/<file>`, another root appears, or nu/LICENSE duplicates.
    fn visit_regular(&mut self, path: &str) -> Result<(), String> {
        let Some((root, file)) = path.split_once('/') else {
            return Err(format!("tar entry is not allowlisted: {path}"));
        };
        if file.contains('/') {
            return Err(format!("tar entry is not allowlisted: {path}"));
        }
        self.set_root(root)?;
        match file {
            "nu" => self.mark_nu(),
            "LICENSE" => self.mark_license(),
            _ => Ok(()),
        }
    }

    /// # Errors
    /// Returns an error when the root is unsafe or differs from the first root.
    fn set_root(&mut self, root: &str) -> Result<(), String> {
        if !is_safe_root(root) {
            return Err(format!("unsafe tar root: {root:?}"));
        }
        match &self.root {
            None => {
                self.root = Some(root.to_string());
                Ok(())
            }
            Some(existing) if existing == root => Ok(()),
            Some(existing) => Err(format!("tar entry root {root} is outside root {existing}")),
        }
    }

    /// Mark the single `nu` member as present.
    ///
    /// # Errors
    /// Returns an error when `nu` appears twice.
    fn mark_nu(&mut self) -> Result<(), String> {
        if self.nu {
            return Err("tar archive contains duplicate nu".into());
        }
        self.nu = true;
        Ok(())
    }

    /// Mark the single `LICENSE` member as present.
    ///
    /// # Errors
    /// Returns an error when `LICENSE` appears twice.
    fn mark_license(&mut self) -> Result<(), String> {
        if self.license {
            return Err("tar archive contains duplicate LICENSE".into());
        }
        self.license = true;
        Ok(())
    }

    /// Finish a validated archive plan.
    ///
    /// # Errors
    /// Returns an error when the archive is empty or misses nu/LICENSE.
    fn finish(self) -> Result<ArchivePlan, String> {
        let root = self.root.ok_or_else(|| "tar archive is empty".to_string())?;
        if !self.nu || !self.license {
            return Err("tar archive is missing nu or LICENSE".into());
        }
        Ok(ArchivePlan { root })
    }
}

/// # Errors
/// Returns an error for empty/absolute/parent/backslash/NUL paths.
fn validate_path(name: &str) -> Result<String, String> {
    let clean = name.trim_end_matches('/');
    if clean.is_empty() || name.starts_with('/') || name.contains('\\') || name.contains('\0') {
        return Err(format!("unsafe tar path: {name:?}"));
    }
    if !clean.split('/').all(is_safe_component) {
        return Err(format!("unsafe tar path: {name:?}"));
    }
    Ok(clean.to_string())
}

fn is_safe_component(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".."
}

fn is_safe_root(root: &str) -> bool {
    !root.is_empty()
        && root != "."
        && root != ".."
        && root.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// # Errors
/// Returns an error when tar extraction fails or the allowlisted members are absent.
fn extract_allowlisted(archive: &Path, plan: &ArchivePlan, stage: &Path) -> Result<(), String> {
    let nu = format!("{}/nu", plan.root);
    let license = format!("{}/LICENSE", plan.root);
    let output = Command::new("tar")
        .args(["-xzf"])
        .arg(archive)
        .arg("-C")
        .arg(stage)
        .arg("--strip-components=1")
        .arg("--")
        .arg(&nu)
        .arg(&license)
        .output()
        .map_err(|e| format!("run tar extract: {e}"))?;
    if !output.status.success() {
        return Err(format!("tar extract failed ({}): {}", output.status, tail(&output.stderr)));
    }
    if !stage.join("nu").is_file() || !stage.join("LICENSE").is_file() {
        return Err("tar extraction did not produce nu and LICENSE".into());
    }
    Ok(())
}

/// # Errors
/// Returns an error when chmod fails.
fn set_executable(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod {}: {e}", path.display()))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// # Errors
/// Returns an error when the tool cannot start or exits non-zero.
fn run_tool(program: &str, args: &[&std::ffi::OsStr], label: &str) -> Result<String, String> {
    let output = Command::new(program).args(args).output().map_err(|e| format!("{label}: {e}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    Err(format!("{label} failed ({}): {}", output.status, tail(&output.stderr)))
}

/// # Errors
/// Returns an error when codesign fails.
fn sign_macos(nu: &Path) -> Result<(), String> {
    let sign = [
        std::ffi::OsStr::new("--force"),
        std::ffi::OsStr::new("--sign"),
        std::ffi::OsStr::new("-"),
        nu.as_os_str(),
    ];
    run_tool("codesign", &sign, "codesign --force --sign -")?;
    let verify = [std::ffi::OsStr::new("--verify"), std::ffi::OsStr::new("--strict"), nu.as_os_str()];
    run_tool("codesign", &verify, "codesign --verify --strict")?;
    Ok(())
}

/// # Errors
/// Returns an error when the binary cannot run or does not report the pinned version.
fn smoke_version(nu: &Path, expected: &str) -> Result<String, String> {
    let output = Command::new(nu)
        .arg("--version")
        .output()
        .map_err(|e| format!("run {} --version: {e}", nu.display()))?;
    if !output.status.success() {
        return Err(format!("{} --version failed ({})", nu.display(), output.status));
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let line = raw.lines().next().unwrap_or_default().trim();
    if !line.contains(expected) {
        return Err(format!("{} --version did not report {expected}: {line}", nu.display()));
    }
    Ok(line.chars().take(MAX_VERSION_CHARS).collect())
}

/// # Errors
/// Returns an error when the final rename fails.
fn publish(stage: &Path, dest: &Path) -> Result<(PathBuf, PathBuf), String> {
    let bin_dir = dest.join("bin");
    let license_dir = dest.join("nu");
    fs::create_dir_all(&bin_dir).map_err(|e| format!("create {}: {e}", bin_dir.display()))?;
    fs::create_dir_all(&license_dir).map_err(|e| format!("create {}: {e}", license_dir.display()))?;
    let final_nu = bin_dir.join("nu");
    let final_license = license_dir.join("LICENSE");
    fs::rename(stage.join("nu"), &final_nu).map_err(|e| format!("install {}: {e}", final_nu.display()))?;
    if let Err(e) = fs::rename(stage.join("LICENSE"), &final_license) {
        let _ = fs::remove_file(&final_nu);
        return Err(format!("install {}: {e}", final_license.display()));
    }
    Ok((final_nu, final_license))
}

#[cfg(test)]
#[path = "install_nu_tests.rs"]
mod tests;

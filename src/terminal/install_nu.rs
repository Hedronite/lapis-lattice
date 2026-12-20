//! Explicit lazy Nushell 0.118.0 (MIT) installer.
//!
//! Nothing runs at startup or during ordinary terminal use. The archive is
//! SHA-256 verified before any destination or staging work, its tar listing is
//! validated with system `tar -tzf`/`-tvzf`, and only `nu` + `LICENSE` are
//! extracted into a staging dir, signed on macOS, smoke-run, and renamed.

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
const ERRORS_CAP: usize = 240;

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

/// Current platform pin.
///
/// # Errors
/// Returns an unsupported-platform error on other targets.
pub fn current_pin() -> Result<NuPin, String> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        Ok(PIN_MACOS_AARCH64)
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Ok(PIN_LINUX_X86_64)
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
        None => discover::data_dir().ok_or("no application data directory for nu")?,
    };
    let (archive, _guard) = acquire_archive_with(Path::new("curl"), &pin, options)?;
    install_from_archive(&archive, &dest, pin.sha256)
}

/// Internal helper with an explicit expected digest for tests; never a CLI flag.
///
/// # Errors
/// Returns an error when the checksum, tar validation, extraction, signing, smoke, or publish fails.
pub(crate) fn install_from_archive(
    archive: &Path,
    dest: &Path,
    expected_sha256: &str,
) -> Result<NuInstallResult, String> {
    let digest = verify_sha256(archive, expected_sha256)?;
    let root = validate_archive(archive)?;
    let stage = Stage::new(dest, ".nu-stage-")?;
    let output = Command::new("tar")
        .args(["-xzf"])
        .arg(archive)
        .arg("-C")
        .arg(&stage.0)
        .args(["--strip-components=1", "--"])
        .arg(format!("{root}/nu"))
        .arg(format!("{root}/LICENSE"))
        .output()
        .map_err(|e| format!("run tar extract: {e}"))?;
    if !output.status.success() {
        return Err(format!("tar extract failed ({}): {}", output.status, short(&output.stderr)));
    }
    let staged_nu = stage.0.join("nu");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staged_nu, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("chmod {}: {e}", staged_nu.display()))?;
    }
    let macos = cfg!(target_os = "macos");
    if macos {
        sign_macos(&staged_nu)?;
    }
    let version = smoke_version(&staged_nu)?;
    let bin_dir = dest.join("bin");
    let license_dir = dest.join("nu");
    fs::create_dir_all(&bin_dir).map_err(|e| format!("create {}: {e}", bin_dir.display()))?;
    fs::create_dir_all(&license_dir).map_err(|e| format!("create {}: {e}", license_dir.display()))?;
    let final_nu = bin_dir.join("nu");
    let final_license = license_dir.join("LICENSE");
    fs::rename(&staged_nu, &final_nu).map_err(|e| format!("install {}: {e}", final_nu.display()))?;
    if let Err(e) = fs::rename(stage.0.join("LICENSE"), &final_license) {
        let _ = fs::remove_file(&final_nu);
        return Err(format!("install {}: {e}", final_license.display()));
    }
    Ok(NuInstallResult { path: final_nu.display().to_string(), version, sha256: digest, signed: macos })
}

/// # Errors
/// Returns an error when validation, I/O, or an external command fails.
fn acquire_archive_with(
    curl: &Path,
    pin: &NuPin,
    options: &NuInstallOptions,
) -> Result<(PathBuf, Option<Stage>), String> {
    if let Some(file) = &options.archive_file {
        return Ok((file.clone(), None));
    }
    let guard = Stage::new(&std::env::temp_dir(), "lapis-nu-download-")?;
    let archive = guard.0.join("nu.tar.gz");
    let output = Command::new(curl)
        .args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--tlsv1.2"])
        .arg("--output")
        .arg(&archive)
        .arg(pin.url)
        .output()
        .map_err(|e| format!("run curl: {e}"))?;
    if !output.status.success() {
        return Err(format!("curl failed ({}): {}", output.status, short(&output.stderr)));
    }
    Ok((archive, Some(guard)))
}

#[derive(Debug)]
struct Stage(PathBuf);

impl Stage {
    /// # Errors
    /// Returns an error when validation, I/O, or an external command fails.
    fn new(parent: &Path, prefix: &str) -> Result<Self, String> {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = parent.join(format!("{prefix}{}-{n}", std::process::id()));
        fs::create_dir_all(&path).map_err(|e| format!("create staging dir {}: {e}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// # Errors
/// Returns an error when validation, I/O, or an external command fails.
fn verify_sha256(path: &Path, expected: &str) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let meta = file.metadata().map_err(|e| format!("stat {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{}: archive is not a regular file", path.display()));
    }
    if meta.len() > MAX_ARCHIVE_BYTES {
        return Err(format!("{}: archive exceeds {MAX_ARCHIVE_BYTES} bytes", path.display()));
    }
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("read archive: {e}"))?;
        if n == 0 {
            break;
        }
        if let Some(chunk) = buf.get(..n) {
            hasher.update(chunk);
        }
    }
    let mut actual = String::new();
    for byte in hasher.finalize() {
        actual.push_str(&format!("{byte:02x}"));
    }
    if actual != expected {
        return Err(format!(
            "nu archive SHA-256 mismatch for {}: expected {expected}, got {actual}",
            path.display()
        ));
    }
    Ok(actual)
}

fn short(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.trim().chars().rev().take(ERRORS_CAP).collect::<String>().chars().rev().collect()
}

/// # Errors
/// Returns an error when the archive cannot be listed, has unsafe entries, or lacks nu/LICENSE.
fn validate_archive(path: &Path) -> Result<String, String> {
    let names = list_tar(path, "-tzf")?;
    let verbose = list_tar(path, "-tvzf")?;
    let names: Vec<&str> = names.lines().collect();
    let verbose: Vec<&str> = verbose.lines().collect();
    if names.is_empty() || names.len() != verbose.len() {
        return Err(format!("tar listing mismatch for {}", path.display()));
    }
    let mut root: Option<String> = None;
    let (mut has_nu, mut has_license) = (false, false);
    for (index, raw) in names.iter().enumerate() {
        let line = verbose.get(index).copied().unwrap_or_default();
        let kind = tar_kind(line)?;
        let name = validate_name(raw)?;
        let file = if kind == b'd' {
            if name.contains('/') {
                return Err(format!("tar directory entry is not allowlisted: {name}"));
            }
            set_tar_root(&mut root, name)?;
            continue;
        };
        let Some((entry_root, base)) = name.split_once('/') else {
            return Err(format!("tar entry is not allowlisted: {name}"));
        };
        if base.contains('/') {
            return Err(format!("tar entry is not allowlisted: {name}"));
        }
        set_tar_root(&mut root, entry_root)?;
        match base {
            "nu" if !has_nu => has_nu = true,
            "LICENSE" if !has_license => has_license = true,
            "nu" | "LICENSE" => return Err(format!("tar archive contains duplicate {base}")),
            _ => {}
        }
    }
    let root = root.ok_or("tar archive is empty")?;
    if !(has_nu && has_license) {
        return Err("tar archive is missing nu or LICENSE".into());
    }
    Ok(root)
}

/// # Errors
/// Returns an error when validation, I/O, or an external command fails.
fn list_tar(path: &Path, flag: &str) -> Result<String, String> {
    let output =
        Command::new("tar").arg(flag).arg(path).output().map_err(|e| format!("run tar {flag}: {e}"))?;
    if !output.status.success() {
        return Err(format!("tar {flag} failed ({}): {}", output.status, short(&output.stderr)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// # Errors
/// Returns an error when validation, I/O, or an external command fails.
fn tar_kind(line: &str) -> Result<u8, String> {
    if line.contains(" -> ") || line.contains(" link to ") {
        return Err("tar symlink/hardlink entry refused".into());
    }
    let kind = line.as_bytes().first().copied().ok_or("empty tar verbose entry")?;
    match kind {
        b'-' | b'd' => Ok(kind),
        b'l' | b'h' => Err("tar symlink/hardlink entry refused".into()),
        other => Err(format!("tar entry has unsupported type {other}")),
    }
}

/// # Errors
/// Returns an error when validation, I/O, or an external command fails.
fn validate_name(name: &str) -> Result<&str, String> {
    let clean = name.trim_end_matches('/');
    let safe = !clean.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && clean.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
    if safe { Ok(clean) } else { Err(format!("unsafe tar path: {name:?}")) }
}

/// # Errors
/// Returns an error when validation, I/O, or an external command fails.
fn set_tar_root(root: &mut Option<String>, candidate: &str) -> Result<(), String> {
    let safe = !candidate.is_empty()
        && candidate != "."
        && candidate != ".."
        && candidate.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !safe {
        return Err(format!("unsafe tar root: {candidate:?}"));
    }
    match root {
        None => {
            *root = Some(candidate.to_string());
            Ok(())
        }
        Some(existing) if existing == candidate => Ok(()),
        Some(existing) => Err(format!("tar entry root {candidate} is outside root {existing}")),
    }
}

/// # Errors
/// Returns an error when validation, I/O, or an external command fails.
fn run_tool(program: &str, args: &[&std::ffi::OsStr], label: &str) -> Result<String, String> {
    let output = Command::new(program).args(args).output().map_err(|e| format!("{label}: {e}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    Err(format!("{label} failed ({}): {}", output.status, short(&output.stderr)))
}

/// # Errors
/// Returns an error when validation, I/O, or an external command fails.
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
/// Returns an error when validation, I/O, or an external command fails.
fn smoke_version(nu: &Path) -> Result<String, String> {
    let output = Command::new(nu)
        .arg("--version")
        .output()
        .map_err(|e| format!("run {} --version: {e}", nu.display()))?;
    if !output.status.success() {
        return Err(format!("{} --version failed ({})", nu.display(), output.status));
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let line = raw.lines().next().unwrap_or_default().trim();
    if !line.contains(NU_VERSION) {
        return Err(format!("{} --version did not report {NU_VERSION}: {line}", nu.display()));
    }
    Ok(line.chars().take(120).collect())
}

#[cfg(test)]
#[path = "install_nu_tests.rs"]
mod tests;

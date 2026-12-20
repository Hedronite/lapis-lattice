//! Explicit lazy Nushell 0.118.0 (MIT) installer.
//!
//! Nothing here runs at startup or during ordinary terminal use. The operator
//! invokes `lapis terminal install-nu` or the UI's install button. The archive
//! is SHA-256 verified before any destination directory or staging file is
//! created, then its tar listing is validated before only `nu` and `LICENSE`
//! are extracted into a staged directory, signed on macOS, smoke-run, and
//! renamed into place.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use flate2::read::GzDecoder;
use lapis_desktop::services::NuInstallResult;
use sha2::{Digest, Sha256};

use super::discover;

/// Pinned Nushell release used by every platform branch.
pub const NU_VERSION: &str = "0.118.0";
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_NU_BYTES: u64 = 160 * 1024 * 1024;
const MAX_LICENSE_BYTES: u64 = 1024 * 1024;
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

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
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

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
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
    let archive = acquire_archive(&pin, options)?;
    install_from_archive(&archive.archive, &dest, pin.sha256, NU_VERSION, cfg!(target_os = "macos"))
}

/// Fetch or reuse the archive. Downloads land in a private temp dir and are
/// removed when dropped; a local archive is never copied or modified.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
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

struct ArchiveSource {
    archive: PathBuf,
    _guard: Option<TempDirGuard>,
}

/// Internal helper with an explicit expected digest, used by tests and by the
/// production wrapper above. The CLI never exposes an expected-sha override.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
pub(crate) fn install_from_archive(
    archive: &Path,
    dest: &Path,
    expected_sha256: &str,
    expected_version: &str,
    macos_sign: bool,
) -> Result<NuInstallResult, String> {
    let digest = verify_sha256(archive, expected_sha256)?;
    let plan = validate_archive(archive)?;
    install_verified(archive, &plan, dest, digest, expected_version, macos_sign)
}

/// Stage, sign, smoke, and publish an already verified archive.
///
/// # Errors
/// Returns an error on staging, extraction, signing, smoke, or publish failure.
fn install_verified(
    archive: &Path,
    plan: &ArchivePlan,
    dest: &Path,
    digest: String,
    expected_version: &str,
    macos_sign: bool,
) -> Result<NuInstallResult, String> {
    let (stage, staged_nu) = stage_archive(archive, plan, dest)?;
    let version = finish_staged(&staged_nu, macos_sign, expected_version)?;
    publish_result(stage.path(), dest, digest, version, macos_sign)
}

/// Create the destination staging directory and extract the allowlisted files.
///
/// # Errors
/// Returns an error when destination creation, staging, extraction, or chmod fails.
fn stage_archive(archive: &Path, plan: &ArchivePlan, dest: &Path) -> Result<(TempDirGuard, PathBuf), String> {
    fs::create_dir_all(dest).map_err(|e| format!("create {}: {e}", dest.display()))?;
    let stage = TempDirGuard::new_in(dest, ".nu-stage-")?;
    extract_allowlisted(archive, plan, stage.path())?;
    let staged_nu = stage.path().join("nu");
    set_executable(&staged_nu)?;
    Ok((stage, staged_nu))
}

/// Optionally sign and always smoke-check the staged binary.
///
/// # Errors
/// Returns an error when signing, verification, or the version smoke fails.
fn finish_staged(staged_nu: &Path, macos_sign: bool, expected_version: &str) -> Result<String, String> {
    if macos_sign {
        sign_macos(staged_nu)?;
    }
    smoke_version(staged_nu, expected_version)
}

/// Publish the staged files and build the install result.
///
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

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    /// Helper documentation.
    ///
    /// # Errors
    /// Returns an error when validation, I/O, or a child command fails.
    fn new(prefix: &str) -> Result<Self, String> {
        Self::new_in(&std::env::temp_dir(), prefix)
    }

    /// Helper documentation.
    ///
    /// # Errors
    /// Returns an error when validation, I/O, or a child command fails.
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

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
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

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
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

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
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
    let trimmed = text.trim();
    trimmed.chars().rev().take(MAX_STDERR_CHARS).collect::<String>().chars().rev().collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ArchivePlan {
    root: String,
    nu_size: u64,
    license_size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    Regular,
    Directory,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TarEntry {
    path: String,
    kind: EntryKind,
    size: u64,
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn open_tar(path: &Path) -> Result<GzDecoder<BufReader<File>>, String> {
    let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    Ok(GzDecoder::new(BufReader::new(file)))
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn validate_archive(path: &Path) -> Result<ArchivePlan, String> {
    let mut reader = open_tar(path)?;
    let mut state = PlanState::default();
    while let Some(entry) = next_entry(&mut reader)? {
        state.visit(&entry)?;
        skip_data(&mut reader, entry.size)?;
    }
    state.finish()
}

#[derive(Default)]
struct PlanState {
    root: Option<String>,
    nu_size: Option<u64>,
    license_size: Option<u64>,
}

impl PlanState {
    /// Helper documentation.
    ///
    /// # Errors
    /// Returns an error when validation, I/O, or a child command fails.
    fn visit(&mut self, entry: &TarEntry) -> Result<(), String> {
        validate_components(&entry.path)?;
        match entry.kind {
            EntryKind::Directory => self.visit_directory(entry),
            EntryKind::Regular => self.visit_regular(entry),
        }
    }

    /// Helper documentation.
    ///
    /// # Errors
    /// Returns an error when validation, I/O, or a child command fails.
    fn visit_directory(&mut self, entry: &TarEntry) -> Result<(), String> {
        if entry.size != 0 || entry.path.contains('/') {
            return Err(format!("tar directory entry is not allowlisted: {}", entry.path));
        }
        self.set_root(&entry.path)
    }

    /// Record or verify the single archive root directory.
    ///
    /// # Errors
    /// Returns an error when another root directory was already recorded.
    fn set_root(&mut self, root: &str) -> Result<(), String> {
        match &self.root {
            None => {
                self.root = Some(root.to_string());
                Ok(())
            }
            Some(existing) if existing == root => Ok(()),
            Some(existing) => Err(format!("tar entry {root} is outside root {existing}")),
        }
    }

    /// Helper documentation.
    ///
    /// # Errors
    /// Returns an error when validation, I/O, or a child command fails.
    fn visit_regular(&mut self, entry: &TarEntry) -> Result<(), String> {
        let (root, file) =
            split_root(&entry.path).ok_or_else(|| format!("tar entry is not allowlisted: {}", entry.path))?;
        self.set_root(root)?;
        match file {
            "nu" => put_size(file, entry.size, MAX_NU_BYTES, &mut self.nu_size),
            "LICENSE" => put_size(file, entry.size, MAX_LICENSE_BYTES, &mut self.license_size),
            _ => Ok(()),
        }
    }
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn put_size(name: &str, size: u64, max: u64, slot: &mut Option<u64>) -> Result<(), String> {
    if size == 0 || size > max {
        return Err(format!("tar entry {name} has invalid size {size}"));
    }
    if slot.is_some() {
        return Err(format!("tar archive contains duplicate {name}"));
    }
    *slot = Some(size);
    Ok(())
}

impl PlanState {
    /// Helper documentation.
    ///
    /// # Errors
    /// Returns an error when validation, I/O, or a child command fails.
    fn finish(self) -> Result<ArchivePlan, String> {
        let root = self.root.ok_or_else(|| "tar archive is empty".to_string())?;
        Ok(ArchivePlan {
            root,
            nu_size: self.nu_size.ok_or_else(|| "tar archive is missing nu".to_string())?,
            license_size: self.license_size.ok_or_else(|| "tar archive is missing LICENSE".to_string())?,
        })
    }
}

fn split_root(path: &str) -> Option<(&str, &str)> {
    let (root, file) = path.split_once('/')?;
    (!root.is_empty() && !file.is_empty() && !file.contains('/')).then_some((root, file))
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn validate_components(path: &str) -> Result<(), String> {
    if path.is_empty() || path.starts_with('/') || !path.split('/').all(is_safe_component) {
        return Err(format!("unsafe tar path: {path:?}"));
    }
    Ok(())
}

fn is_safe_component(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".." && !part.contains('\\') && !part.contains('\0')
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn next_entry<R: Read>(reader: &mut R) -> Result<Option<TarEntry>, String> {
    let Some(block) = read_block(reader)? else { return Ok(None) };
    if block.iter().all(|b| *b == 0) {
        return Ok(None);
    }
    let path = entry_path(&block)?;
    let kind = entry_kind(&block, &path)?;
    let size = parse_octal(block.get(124..136).unwrap_or_default())?;
    Ok(Some(TarEntry { path, kind, size }))
}

/// Decode and combine the tar entry name and prefix.
///
/// # Errors
/// Returns an error when either header field is malformed or not UTF-8.
fn entry_path(block: &[u8; 512]) -> Result<String, String> {
    let name = header_text(block, 0..100)?;
    let prefix = header_text(block, 345..500)?;
    let raw_path = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
    Ok(raw_path.trim_end_matches('/').to_string())
}

/// Classify a tar entry type, refusing links and unsupported types.
///
/// # Errors
/// Returns an error for symlinks, hardlinks, or unknown type flags.
fn entry_kind(block: &[u8; 512], path: &str) -> Result<EntryKind, String> {
    match block.get(156).copied().unwrap_or(0) {
        b'0' | 0 => Ok(EntryKind::Regular),
        b'5' => Ok(EntryKind::Directory),
        b'1' | b'2' => Err(format!("tar symlink/hardlink entry refused: {path}")),
        other => Err(format!("tar entry {path} has unsupported type {other}")),
    }
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn header_text(block: &[u8], range: std::ops::Range<usize>) -> Result<String, String> {
    let raw = block.get(range).unwrap_or_default();
    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
    let text = raw.get(..end).ok_or_else(|| "tar header slice out of range".to_string())?;
    let tail = raw.get(end..).unwrap_or_default();
    if tail.iter().any(|b| *b != 0) {
        return Err("tar header contains bytes after NUL".into());
    }
    String::from_utf8(text.to_vec()).map_err(|_| "tar header path is not UTF-8".into())
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn parse_octal(field: &[u8]) -> Result<u64, String> {
    let text = field.iter().copied().take_while(|b| *b != 0 && *b != b' ').collect::<Vec<_>>();
    if text.is_empty() {
        return Ok(0);
    }
    if text.first().is_some_and(|b| b & 0x80 != 0) {
        return Err("tar base-256 size is unsupported".into());
    }
    let mut value: u64 = 0;
    for byte in text {
        if !(b'0'..=b'7').contains(&byte) {
            return Err(format!("tar size is not octal: {byte}"));
        }
        value = value
            .checked_mul(8)
            .and_then(|v| v.checked_add(u64::from(byte - b'0')))
            .ok_or("tar size overflow")?;
    }
    Ok(value)
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn read_block<R: Read>(reader: &mut R) -> Result<Option<[u8; 512]>, String> {
    let mut block = [0u8; 512];
    let mut filled = 0;
    while filled < block.len() {
        let Some(rest) = block.get_mut(filled..) else { break };
        let n = reader.read(rest).map_err(|e| format!("read tar: {e}"))?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    match filled {
        0 => Ok(None),
        512 => Ok(Some(block)),
        _ => Err(format!("truncated tar header ({filled} bytes)")),
    }
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn skip_data<R: Read>(reader: &mut R, size: u64) -> Result<(), String> {
    let total = padded(size);
    let mut remaining = total;
    let mut buf = [0u8; 8192];
    while remaining > 0 {
        let want = usize::try_from(remaining.min(buf.len() as u64)).unwrap_or(buf.len());
        let Some(slot) = buf.get_mut(..want) else { break };
        let n = reader.read(slot).map_err(|e| format!("read tar data: {e}"))?;
        if n == 0 {
            return Err("truncated tar entry data".into());
        }
        remaining -= n as u64;
    }
    Ok(())
}

fn padded(size: u64) -> u64 {
    let rem = size % 512;
    if rem == 0 { size } else { size.saturating_add(512 - rem) }
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
#[derive(Default)]
struct ExtractState {
    wrote_nu: bool,
    wrote_license: bool,
}

/// Second pass: extract only the planned `nu` and `LICENSE` regular files.
///
/// # Errors
/// Returns an error on read, size mismatch, duplicate, or missing members.
fn extract_allowlisted(path: &Path, plan: &ArchivePlan, stage: &Path) -> Result<(), String> {
    let mut reader = open_tar(path)?;
    let mut state = ExtractState::default();
    while let Some(entry) = next_entry(&mut reader)? {
        extract_entry(&mut reader, &entry, plan, stage, &mut state)?;
    }
    if state.wrote_nu && state.wrote_license {
        Ok(())
    } else {
        Err("tar archive is missing nu or LICENSE during extraction".into())
    }
}

/// Extract one allowlisted entry or skip a non-allowlisted safe entry.
///
/// # Errors
/// Returns an error when an allowlisted entry changed or writing fails.
fn extract_entry<R: Read>(
    reader: &mut R,
    entry: &TarEntry,
    plan: &ArchivePlan,
    stage: &Path,
    state: &mut ExtractState,
) -> Result<(), String> {
    let Some((name, expected, is_nu)) = allowed_target(entry, plan) else {
        return skip_data(reader, entry.size);
    };
    let already = if is_nu { state.wrote_nu } else { state.wrote_license };
    if already || entry.size != expected {
        return Err(format!("tar entry {} changed between validation and extraction", entry.path));
    }
    write_entry(reader, &stage.join(name), entry.size)?;
    if is_nu {
        state.wrote_nu = true;
    } else {
        state.wrote_license = true;
    }
    Ok(())
}

fn allowed_target(entry: &TarEntry, plan: &ArchivePlan) -> Option<(&'static str, u64, bool)> {
    if entry.kind != EntryKind::Regular {
        return None;
    }
    if entry.path == format!("{}/nu", plan.root) {
        return Some(("nu", plan.nu_size, true));
    }
    if entry.path == format!("{}/LICENSE", plan.root) {
        return Some(("LICENSE", plan.license_size, false));
    }
    None
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn write_entry<R: Read>(reader: &mut R, path: &Path, size: u64) -> Result<(), String> {
    let mut file = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut limited = reader.take(size);
    let copied = io::copy(&mut limited, &mut file).map_err(|e| format!("extract {}: {e}", path.display()))?;
    if copied != size {
        return Err(format!("truncated tar entry for {}", path.display()));
    }
    let pad = padded(size) - size;
    skip_exact(reader, pad)
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn skip_exact<R: Read>(reader: &mut R, len: u64) -> Result<(), String> {
    let mut remaining = len;
    let mut buf = [0u8; 512];
    while remaining > 0 {
        let want = usize::try_from(remaining.min(512)).unwrap_or(0);
        let Some(slot) = buf.get_mut(..want) else { break };
        let n = reader.read(slot).map_err(|e| format!("read tar padding: {e}"))?;
        if n == 0 {
            return Err("truncated tar padding".into());
        }
        remaining -= n as u64;
    }
    Ok(())
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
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

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn run_tool(program: &str, args: &[&OsStr], label: &str) -> Result<String, String> {
    let output = Command::new(program).args(args).output().map_err(|e| format!("{label}: {e}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    Err(format!("{label} failed ({}): {}", output.status, tail(&output.stderr)))
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
fn sign_macos(nu: &Path) -> Result<(), String> {
    let sign = [OsStr::new("--force"), OsStr::new("--sign"), OsStr::new("-"), nu.as_os_str()];
    run_tool("codesign", &sign, "codesign --force --sign -")?;
    let verify = [OsStr::new("--verify"), OsStr::new("--strict"), nu.as_os_str()];
    run_tool("codesign", &verify, "codesign --verify --strict")?;
    Ok(())
}

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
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

/// Helper documentation.
///
/// # Errors
/// Returns an error when validation, I/O, or a child command fails.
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

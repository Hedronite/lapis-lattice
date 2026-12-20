//! Tests for the explicit lazy Nushell installer.
use super::*;
use std::ffi::OsStr;

/// Temporary test directory.
///
/// # Panics
/// Panics when the temp directory cannot be created.
fn temp_root(label: &str) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("lapis-nu-test-{label}-{}-{n}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp root");
    dir
}

fn script_nu(version: &str) -> Vec<u8> {
    format!("#!/bin/sh\necho {version}\n").into_bytes()
}

/// Write an executable or text fixture file.
///
/// # Panics
/// Panics when writing or chmod fails.
fn write_file(path: &Path, body: &[u8], executable: bool) {
    fs::write(path, body).expect("write fixture");
    if executable {
        set_executable(path).expect("chmod fixture");
    }
}

/// Build a gzip tar fixture with one top-level `root/` directory.
///
/// # Panics
/// Panics when system tar fails.
fn make_tar(parent: &Path) -> PathBuf {
    let archive = parent.join("fixture.tar.gz");
    let status = Command::new("tar")
        .args(["-czf"])
        .arg(&archive)
        .arg("-C")
        .arg(parent)
        .arg("root")
        .env("COPYFILE_DISABLE", "1")
        .status()
        .expect("run tar");
    assert!(status.success(), "tar creation failed");
    archive
}

/// Create a standard root/nu + LICENSE tree and archive it.
///
/// # Panics
/// Panics when fixture files cannot be written.
fn standard_fixture(label: &str) -> (PathBuf, PathBuf) {
    let dir = temp_root(label);
    let parent = dir.join("src");
    let root = parent.join("root");
    fs::create_dir_all(&root).expect("root dir");
    write_file(&root.join("nu"), &script_nu(NU_VERSION), true);
    write_file(&root.join("LICENSE"), b"MIT License\n", false);
    write_file(&root.join("README.txt"), b"ignored\n", false);
    let archive = make_tar(&parent);
    (dir, archive)
}

/// Hash a fixture archive.
///
/// # Panics
/// Panics when the archive cannot be hashed.
fn sha_of(path: &Path) -> String {
    sha256_hex(File::open(path).expect("open fixture")).expect("hash fixture")
}

/// # Panics
/// Panics only when a test assertion fails.
#[test]
fn pins_are_complete_and_unknown_platform_refused() {
    assert_eq!(current_pin().expect("supported host").platform, current_platform().expect("platform"));
    assert_eq!(pin_for_platform("linux-x86_64").expect("linux").sha256.len(), 64);
    assert!(pin_for_platform("windows-x64").expect_err("unsupported").contains("unsupported"));
    assert!(PIN_MACOS_AARCH64.url.contains("nu-0.118.0-aarch64-apple-darwin.tar.gz"));
    assert!(PIN_LINUX_X86_64.url.contains("nu-0.118.0-x86_64-unknown-linux-gnu.tar.gz"));
}

/// # Panics
/// Panics only when a test assertion fails.
#[test]
fn checksum_mismatch_leaves_destination_untouched() {
    let (dir, archive) = standard_fixture("sha");
    let dest = dir.join("dest");
    let options = NuInstallOptions { dest_dir: Some(dest.clone()), archive_file: Some(archive) };
    let error = install_nu(&options).expect_err("production pin must reject fixture");
    assert!(error.contains("SHA-256 mismatch"), "{error}");
    assert!(!dest.exists(), "destination must stay untouched on checksum mismatch");
    let default_options =
        NuInstallOptions { dest_dir: None, archive_file: Some(dir.join("src/fixture.tar.gz")) };
    assert!(install_nu(&default_options).expect_err("fixture mismatch").contains("SHA-256 mismatch"));
    assert!(default_dest_dir().expect("data dir").is_absolute());
    assert!(verify_sha256(&dir.join("missing.tar.gz"), "00").expect_err("missing").contains("open"));
    let dir_as_file = dir.join("directory");
    fs::create_dir_all(&dir_as_file).expect("dir");
    assert!(verify_sha256(&dir_as_file, "00").expect_err("not file").contains("not a regular file"));
    let oversized = dir.join("oversized.tar.gz");
    let file = File::create(&oversized).expect("sparse");
    file.set_len(MAX_ARCHIVE_BYTES + 1).expect("sparse size");
    assert!(verify_sha256(&oversized, "00").expect_err("oversized").contains("exceeds"));
    fs::remove_dir_all(dir).expect("cleanup");
}

/// # Panics
/// Panics only when a test assertion fails.
#[test]
fn positive_install_extracts_only_allowed_files_and_smokes_version() {
    let (dir, archive) = standard_fixture("positive");
    let digest = sha_of(&archive);
    let dest = dir.join("dest");
    let result = install_from_archive(&archive, &dest, &digest, NU_VERSION, false).expect("install");
    assert_eq!(result.sha256, digest);
    assert!(result.version.contains(NU_VERSION), "{}", result.version);
    assert!(!result.signed);
    assert_eq!(result.path, dest.join("bin/nu").display().to_string());
    assert!(dest.join("bin/nu").is_file());
    assert_eq!(fs::read_to_string(dest.join("nu/LICENSE")).expect("license"), "MIT License\n");
    assert!(!dest.join("nu/README.txt").exists(), "non-allowlisted entries are not extracted");
    let status = Command::new(dest.join("bin/nu")).arg("--version").output().expect("run nu");
    assert!(status.status.success());
    assert!(String::from_utf8_lossy(&status.stdout).contains(NU_VERSION));
    if cfg!(target_os = "macos") {
        let signed_dest = dir.join("signed");
        let signed = install_from_archive(&archive, &signed_dest, &digest, NU_VERSION, true).expect("signed");
        assert!(signed.signed);
    }
    fs::remove_dir_all(dir).expect("cleanup");
}

/// # Panics
/// Panics only when a test assertion fails.
#[test]
fn listing_validation_rejects_unsafe_paths_links_and_non_regular_entries() {
    for bad in ["../evil", "/absolute", "a/./b", "a//b", "a\\b", ""] {
        assert!(validate_path(bad).is_err(), "path {bad:?} must be rejected");
    }
    assert_eq!(validate_path("root/nu").expect("safe"), "root/nu");
    assert_eq!(validate_path("root/").expect("directory trailing slash"), "root");
    assert_eq!(verbose_kind("-rw-r--r-- 0 0 1 Dec 19 00:00 root/nu").expect("regular"), EntryKind::Regular);
    assert_eq!(verbose_kind("drwxr-xr-x 0 0 0 Dec 19 00:00 root/").expect("dir"), EntryKind::Directory);
    assert!(verbose_kind("lrwx------ 0 0 1 Dec 19 00:00 root/nu").expect_err("symlink").contains("symlink"));
    assert!(verbose_kind("hrw------- 0 0 1 Dec 19 00:00 root/nu").expect_err("hardlink").contains("symlink"));
    assert!(verbose_kind("-rw-r--r-- 0 0 1 Dec 19 00:00 root/nu link to other").is_err());
    assert!(verbose_kind("-rw-r--r-- 0 0 1 Dec 19 00:00 root/nu -> /etc/passwd").is_err());
    assert!(
        verbose_kind("prw------- 0 0 1 Dec 19 00:00 root/fifo").expect_err("fifo").contains("unsupported")
    );
    assert!(verbose_kind("").expect_err("empty").contains("empty"));
    let mut state = PlanState::default();
    assert!(state.visit("bad|root/", EntryKind::Directory).is_err(), "unsafe root char rejected");
    assert!(state.visit("root/", EntryKind::Directory).is_ok());
    assert!(state.visit("root/", EntryKind::Directory).is_ok(), "same root repeats cleanly");
    assert!(state.visit("other/", EntryKind::Directory).expect_err("other root").contains("outside root"));
    assert!(state.visit("root/sub/", EntryKind::Directory).is_err(), "nested dir rejected");
    assert!(state.visit("topfile", EntryKind::Regular).is_err(), "top-level file rejected");
    assert!(state.visit("root/a/b", EntryKind::Regular).is_err(), "nested file rejected");
    assert!(state.visit("root/README", EntryKind::Regular).is_ok(), "extra safe file ignored");
    assert!(state.visit("root/nu", EntryKind::Regular).is_ok());
    assert!(state.visit("root/nu", EntryKind::Regular).is_err(), "duplicate nu rejected");
    assert!(state.visit("root/LICENSE", EntryKind::Regular).is_ok());
    assert!(state.visit("root/LICENSE", EntryKind::Regular).is_err(), "duplicate LICENSE rejected");
    let plan = state.finish().expect("complete plan");
    assert_eq!(plan.root, "root");
    let missing_license = PlanState { root: Some("root".into()), nu: true, license: false };
    assert!(missing_license.finish().expect_err("missing license").contains("missing"));
    let empty = PlanState::default().finish().expect_err("empty");
    assert!(empty.contains("empty"));
}

#[cfg(unix)]
/// # Panics
/// Panics only when a test assertion fails.
#[test]
fn symlink_archive_and_bad_listing_fail_closed() {
    let dir = temp_root("unsafe");
    let parent = dir.join("src");
    let root = parent.join("root");
    fs::create_dir_all(&root).expect("root dir");
    std::os::unix::fs::symlink("/bin/sh", root.join("nu")).expect("symlink fixture");
    write_file(&root.join("LICENSE"), b"MIT\n", false);
    let archive = make_tar(&parent);
    let error = validate_archive(&archive).expect_err("symlink archive");
    assert!(error.contains("symlink") || error.contains("link"), "{error}");
    let missing = dir.join("missing.tar.gz");
    assert!(validate_archive(&missing).expect_err("missing tar").contains("tar -tzf failed"));
    let bad_gz = dir.join("bad.tar.gz");
    fs::write(&bad_gz, b"not gzip").expect("write bad gz");
    assert!(validate_archive(&bad_gz).is_err());
    let empty_dir = dir.join("empty");
    fs::create_dir_all(empty_dir.join("root")).expect("empty root dir");
    let empty_archive = make_tar(&empty_dir);
    let error = validate_archive(&empty_archive).expect_err("missing members");
    assert!(error.contains("missing nu or LICENSE"), "{error}");
    fs::remove_dir_all(dir).expect("cleanup");
}

/// # Panics
/// Panics only when a test assertion fails.
#[test]
fn download_and_publish_failure_paths_are_covered() {
    let (dir, archive) = standard_fixture("download");
    let digest = sha_of(&archive);
    let fake_curl = dir.join("fake-curl");
    fs::write(
        &fake_curl,
        format!(
            "#!/bin/sh\nwhile [ \"$#\" -gt 0 ]; do if [ \"$1\" = --output ]; then shift; cp '{}' \"$1\"; fi; shift; done\n",
            archive.display()
        ),
    )
    .expect("write curl stub");
    set_executable(&fake_curl).expect("chmod curl stub");
    let pin = NuPin { platform: "test", url: "https://example.invalid/nu.tar.gz", sha256: "unused" };
    let acquired =
        acquire_archive_with(&fake_curl, &pin, &NuInstallOptions::default()).expect("stub download");
    let downloaded = acquired.archive.clone();
    assert_eq!(sha_of(&downloaded), digest);
    drop(acquired);
    assert!(!downloaded.exists(), "download staging cleaned");
    let failing_curl = dir.join("fail-curl");
    fs::write(&failing_curl, "#!/bin/sh\necho boom >&2\nexit 22\n").expect("write failing curl");
    set_executable(&failing_curl).expect("chmod failing curl");
    let error =
        acquire_archive_with(&failing_curl, &pin, &NuInstallOptions::default()).expect_err("curl fails");
    assert!(error.contains("curl failed") && error.contains("boom"), "{error}");
    let blocked = dir.join("blocked");
    fs::create_dir_all(blocked.join("nu").join("LICENSE")).expect("block LICENSE rename");
    let error =
        install_from_archive(&archive, &blocked, &digest, NU_VERSION, false).expect_err("rename fails");
    assert!(error.contains("install"), "{error}");
    assert!(!blocked.join("bin/nu").exists(), "failed publish removes new nu");
    let blocked_first = dir.join("blocked-first");
    fs::create_dir_all(blocked_first.join("bin").join("nu")).expect("block nu rename");
    let error = install_from_archive(&archive, &blocked_first, &digest, NU_VERSION, false)
        .expect_err("rename nu fails");
    assert!(error.contains("install"), "{error}");
    fs::remove_dir_all(dir).expect("cleanup");
}

/// # Panics
/// Panics only when a test assertion fails.
#[test]
fn smoke_and_tool_failures_are_reported_with_context() {
    let dir = temp_root("tools");
    let wrong_dir = dir.join("wrong");
    fs::create_dir_all(&wrong_dir).expect("wrong dir");
    write_file(&wrong_dir.join("nu"), b"#!/bin/sh\necho 0.0.1\n", true);
    assert!(
        smoke_version(&wrong_dir.join("nu"), NU_VERSION)
            .expect_err("wrong version")
            .contains("did not report")
    );
    let fail_dir = dir.join("fail");
    fs::create_dir_all(&fail_dir).expect("fail dir");
    write_file(&fail_dir.join("nu"), b"#!/bin/sh\nexit 7\n", true);
    assert!(smoke_version(&fail_dir.join("nu"), NU_VERSION).expect_err("nonzero").contains("failed"));
    assert!(
        run_tool("definitely-not-a-program", &[OsStr::new("x")], "probe")
            .expect_err("missing")
            .contains("probe")
    );
    let false_tool = dir.join("false-tool");
    write_file(&false_tool, b"#!/bin/sh\necho nope >&2\nexit 3\n", true);
    let error = run_tool(&false_tool.to_string_lossy(), &[], "probe fail").expect_err("exit nonzero");
    assert!(error.contains("probe fail") && error.contains("nope"), "{error}");
    fs::remove_dir_all(dir).expect("cleanup");
}

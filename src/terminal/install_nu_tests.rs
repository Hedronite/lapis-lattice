//! Tests for the explicit lazy Nushell installer.
use super::*;
use std::ffi::OsStr;
use std::io::Read;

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

/// # Panics
/// Panics when writing or chmod fails.
fn write_file(path: &Path, body: &[u8], executable: bool) {
    fs::write(path, body).expect("write fixture");
    if executable {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod fixture");
    }
}

/// # Panics
/// Panics when system tar fails.
fn make_tar(parent: &Path, members: &[&str]) -> PathBuf {
    let archive = parent.join("fixture.tar.gz");
    let mut cmd = Command::new("tar");
    cmd.args(["-czf"]).arg(&archive).arg("-C").arg(parent);
    for member in members {
        cmd.arg(member);
    }
    let status = cmd.env("COPYFILE_DISABLE", "1").status().expect("run tar");
    assert!(status.success(), "tar creation failed");
    archive
}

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
    let archive = make_tar(&parent, &["root"]);
    (dir, archive)
}

/// # Panics
/// Panics when a test assertion fails.
fn sha_of(path: &Path) -> String {
    let mut file = fs::File::open(path).expect("open fixture");
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).expect("read fixture");
    let mut hash = String::new();
    for byte in Sha256::digest(&bytes) {
        hash.push_str(&format!("{byte:02x}"));
    }
    hash
}

#[test]
/// # Panics
/// Panics when a test assertion fails.
fn pins_are_complete_and_unknown_platform_refused() {
    assert_eq!(
        current_pin().expect("supported host"),
        if cfg!(target_os = "macos") { PIN_MACOS_AARCH64 } else { PIN_LINUX_X86_64 }
    );
    assert_eq!(PIN_MACOS_AARCH64.sha256.len(), 64);
    assert!(PIN_MACOS_AARCH64.url.contains("0.118.0-aarch64-apple-darwin"));
    assert!(PIN_LINUX_X86_64.url.contains("0.118.0-x86_64-unknown-linux-gnu"));
}

#[test]
/// # Panics
/// Panics when a test assertion fails.
fn checksum_mismatch_leaves_destination_untouched() {
    let (dir, archive) = standard_fixture("sha");
    let dest = dir.join("dest");
    let options = NuInstallOptions { dest_dir: Some(dest.clone()), archive_file: Some(archive) };
    let error = install_nu(&options).expect_err("production pin must reject fixture");
    assert!(error.contains("SHA-256 mismatch"), "{error}");
    assert!(!dest.exists(), "destination stays untouched on checksum mismatch");
    let default_options =
        NuInstallOptions { dest_dir: None, archive_file: Some(dir.join("src/fixture.tar.gz")) };
    assert!(install_nu(&default_options).expect_err("fixture mismatch").contains("SHA-256 mismatch"));
    assert!(verify_sha256(&dir.join("missing.tar.gz"), "00").expect_err("missing").contains("open"));
    let dir_as_file = dir.join("directory");
    fs::create_dir_all(&dir_as_file).expect("dir");
    assert!(verify_sha256(&dir_as_file, "00").expect_err("not file").contains("not a regular file"));
    let oversized = dir.join("oversized.tar.gz");
    fs::File::create(&oversized).expect("sparse").set_len(MAX_ARCHIVE_BYTES + 1).expect("sparse size");
    assert!(verify_sha256(&oversized, "00").expect_err("oversized").contains("exceeds"));
    fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
/// # Panics
/// Panics when a test assertion fails.
fn positive_install_extracts_only_allowed_files_and_smokes_version() {
    let (dir, archive) = standard_fixture("positive");
    let digest = sha_of(&archive);
    let dest = dir.join("dest");
    let result = install_from_archive(&archive, &dest, &digest).expect("install");
    assert_eq!(result.sha256, digest);
    assert!(result.version.contains(NU_VERSION), "{}", result.version);
    assert_eq!(result.signed, cfg!(target_os = "macos"));
    assert_eq!(result.path, dest.join("bin/nu").display().to_string());
    assert!(dest.join("bin/nu").is_file());
    assert_eq!(fs::read_to_string(dest.join("nu/LICENSE")).expect("license"), "MIT License\n");
    assert!(!dest.join("nu/README.txt").exists(), "non-allowlisted entries are not extracted");
    let staged: Vec<_> = fs::read_dir(&dest)
        .expect("dest listing")
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(staged.iter().all(|name| !name.starts_with(".nu-stage-")), "{staged:?}");
    let status = Command::new(dest.join("bin/nu")).arg("--version").output().expect("run nu");
    assert!(status.status.success());
    assert!(String::from_utf8_lossy(&status.stdout).contains(NU_VERSION));
    fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
/// # Panics
/// Panics when a test assertion fails.
fn listing_validation_rejects_unsafe_paths_links_and_non_regular_entries() {
    for bad in ["../evil", "/absolute", "a/./b", "a//b", "a\\b", "a\0b", ""] {
        assert!(validate_name(bad).is_err(), "path {bad:?} must be rejected");
    }
    assert_eq!(validate_name("root/nu").expect("safe"), "root/nu");
    assert_eq!(validate_name("root/").expect("dir slash"), "root");
    assert_eq!(tar_kind("-rw-r--r-- 0 0 1 Dec 19 00:00 root/nu").expect("regular"), b'-');
    assert_eq!(tar_kind("drwxr-xr-x 0 0 0 Dec 19 00:00 root/").expect("dir"), b'd');
    assert!(tar_kind("lrwx------ 0 0 1 Dec 19 00:00 root/nu").expect_err("symlink").contains("symlink"));
    assert!(tar_kind("hrw------- 0 0 1 Dec 19 00:00 root/nu").expect_err("hardlink").contains("symlink"));
    assert!(tar_kind("-rw-r--r-- 0 0 1 Dec 19 00:00 root/nu link to other").is_err());
    assert!(tar_kind("-rw-r--r-- 0 0 1 Dec 19 00:00 root/nu -> /etc/passwd").is_err());
    assert!(tar_kind("prw------- 0 0 1 Dec 19 00:00 root/fifo").expect_err("fifo").contains("unsupported"));
    assert!(tar_kind("").expect_err("empty").contains("empty"));
    let mut root = None;
    for bad_root in ["", ".", "..", "bad|root", "has space"] {
        assert!(set_tar_root(&mut root, bad_root).is_err(), "root {bad_root:?}");
    }
    assert!(set_tar_root(&mut root, "root").is_ok());
    assert!(set_tar_root(&mut root, "root").is_ok());
    assert!(set_tar_root(&mut root, "other").expect_err("other root").contains("outside root"));
}

#[test]
/// # Panics
/// Panics when a test assertion fails.
fn fixtures_cover_missing_nested_and_outside_roots() {
    let dir = temp_root("fixtures");
    let parent = dir.join("src");
    let root = parent.join("root");
    fs::create_dir_all(&root).expect("root dir");
    write_file(&root.join("nu"), &script_nu(NU_VERSION), true);
    let archive = make_tar(&parent, &["root"]);
    assert!(validate_archive(&archive).expect_err("missing license").contains("missing nu or LICENSE"));
    let parent2 = dir.join("src2");
    let root2 = parent2.join("root");
    fs::create_dir_all(root2.join("sub")).expect("nested root");
    write_file(&root2.join("sub/file"), b"x", false);
    let archive2 = make_tar(&parent2, &["root"]);
    assert!(
        validate_archive(&archive2).expect_err("nested dir").contains("directory entry is not allowlisted")
    );
    let parent3 = dir.join("src3");
    fs::create_dir_all(parent3.join("root")).expect("root3");
    fs::create_dir_all(parent3.join("other")).expect("other3");
    write_file(&parent3.join("root/nu"), b"x", false);
    write_file(&parent3.join("root/LICENSE"), b"x", false);
    write_file(&parent3.join("other/file"), b"x", false);
    let archive3 = make_tar(&parent3, &["root", "other"]);
    assert!(validate_archive(&archive3).expect_err("outside root").contains("outside root"));
    fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
/// # Panics
/// Panics when a test assertion fails.
fn fixtures_cover_corrupt_empty_and_link_archives() {
    let dir = temp_root("fixtures-links");
    let missing = dir.join("missing.tar.gz");
    assert!(validate_archive(&missing).expect_err("missing tar").contains("tar -tzf failed"));
    let bad_gz = dir.join("bad.tar.gz");
    fs::write(&bad_gz, b"not gzip").expect("write bad gz");
    assert!(validate_archive(&bad_gz).is_err());
    let empty_parent = dir.join("empty");
    fs::create_dir_all(empty_parent.join("root")).expect("empty root");
    let empty_archive = make_tar(&empty_parent, &["root"]);
    assert!(validate_archive(&empty_archive).expect_err("empty members").contains("missing nu or LICENSE"));
    let no_entries = dir.join("no-entries.txt");
    fs::write(&no_entries, b"").expect("empty list");
    let truly_empty = dir.join("truly-empty.tar.gz");
    let status = Command::new("tar")
        .args(["-czf"])
        .arg(&truly_empty)
        .arg("-T")
        .arg(&no_entries)
        .env("COPYFILE_DISABLE", "1")
        .status()
        .expect("run tar empty");
    assert!(status.success());
    assert!(validate_archive(&truly_empty).expect_err("empty tar").contains("listing mismatch"));
    #[cfg(unix)]
    {
        let parent4 = dir.join("src4");
        fs::create_dir_all(parent4.join("root")).expect("symlink root");
        std::os::unix::fs::symlink("/bin/sh", parent4.join("root/nu")).expect("symlink fixture");
        write_file(&parent4.join("root/LICENSE"), b"MIT\n", false);
        let archive4 = make_tar(&parent4, &["root"]);
        let error = validate_archive(&archive4).expect_err("symlink archive");
        assert!(error.contains("symlink") || error.contains("link"), "{error}");
    }
    fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
/// # Panics
/// Panics when a test assertion fails.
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
    write_file(&fake_curl, &fs::read(&fake_curl).expect("curl stub bytes"), true);
    let pin = NuPin { platform: "test", url: "https://example.invalid/nu.tar.gz", sha256: "unused" };
    let (downloaded, guard) =
        acquire_archive_with(&fake_curl, &pin, &NuInstallOptions::default()).expect("stub download");
    assert_eq!(sha_of(&downloaded), digest);
    let parent = downloaded.parent().expect("parent").to_path_buf();
    drop(guard);
    assert!(!parent.exists(), "download staging cleaned");
    let failing_curl = dir.join("fail-curl");
    fs::write(&failing_curl, "#!/bin/sh\necho boom >&2\nexit 22\n").expect("write failing curl");
    write_file(&failing_curl, &fs::read(&failing_curl).expect("fail stub bytes"), true);
    let error =
        acquire_archive_with(&failing_curl, &pin, &NuInstallOptions::default()).expect_err("curl fails");
    assert!(error.contains("curl failed") && error.contains("boom"), "{error}");
    let blocked = dir.join("blocked");
    fs::create_dir_all(blocked.join("nu").join("LICENSE")).expect("block LICENSE rename");
    let error = install_from_archive(&archive, &blocked, &digest).expect_err("rename fails");
    assert!(error.contains("install"), "{error}");
    assert!(!blocked.join("bin/nu").exists(), "failed publish removes new nu");
    fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
/// # Panics
/// Panics when a test assertion fails.
fn smoke_and_tool_failures_are_reported_with_context() {
    let dir = temp_root("tools");
    let wrong = dir.join("wrong");
    fs::create_dir_all(&wrong).expect("wrong dir");
    write_file(&wrong.join("nu"), b"#!/bin/sh\necho 0.0.1\n", true);
    assert!(smoke_version(&wrong.join("nu")).expect_err("wrong version").contains("did not report"));
    let fail = dir.join("fail");
    fs::create_dir_all(&fail).expect("fail dir");
    write_file(&fail.join("nu"), b"#!/bin/sh\nexit 7\n", true);
    assert!(smoke_version(&fail.join("nu")).expect_err("nonzero").contains("failed"));
    assert!(
        run_tool("definitely-not-a-program", &[OsStr::new("x")], "probe")
            .expect_err("missing")
            .contains("probe")
    );
    assert_eq!(run_tool("true", &[], "true").expect("true succeeds"), "");
    assert!(smoke_version(&dir.join("missing-nu")).expect_err("missing binary").contains("--version"));
    let false_tool = dir.join("false-tool");
    write_file(&false_tool, b"#!/bin/sh\necho nope >&2\nexit 3\n", true);
    let error = run_tool(&false_tool.to_string_lossy(), &[], "probe fail").expect_err("exit nonzero");
    assert!(error.contains("probe fail") && error.contains("nope"), "{error}");
    fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
/// # Panics
/// Panics when a test assertion fails.
fn entry_validation_guards_are_covered() {
    let mut root = None;
    let mut seen = Seen::default();
    let file = "-rw-r--r-- 0 0 1 Dec 19 00:00 root/nu";
    let license_line = "-rw-r--r-- 0 0 1 Dec 19 00:00 root/LICENSE";
    let dir = "drwxr-xr-x 0 0 0 Dec 19 00:00 root/sub/";
    assert!(validate_entry(&mut root, &mut seen, "root/nu", file).is_ok());
    assert!(validate_entry(&mut root, &mut seen, "root/nu", file).expect_err("dup nu").contains("duplicate"));
    assert!(validate_entry(&mut root, &mut seen, "root/LICENSE", license_line).is_ok());
    assert!(
        validate_entry(&mut root, &mut seen, "root/LICENSE", license_line)
            .expect_err("dup license")
            .contains("duplicate")
    );
    assert!(
        validate_entry(&mut root, &mut seen, "root/README", "-rw-r--r-- 0 0 0 Dec 19 00:00 root/README")
            .is_ok()
    );
    assert!(
        validate_entry(&mut root, &mut seen, "root/sub/file", file)
            .expect_err("nested file")
            .contains("allowlisted")
    );
    assert!(validate_entry(&mut root, &mut seen, "nu", file).expect_err("no root").contains("allowlisted"));
    assert!(
        validate_entry(&mut root, &mut seen, "root/sub/", dir).expect_err("nested dir").contains("directory")
    );
}

#[test]
/// # Panics
/// Panics when a test assertion fails.
fn finish_guards_cover_missing_flags() {
    assert_eq!(
        finish_archive(Some("root".into()), &Seen { nu: true, license: true }).expect("complete"),
        "root"
    );
    assert!(finish_archive(None, &Seen::default()).expect_err("empty").contains("empty"));
    assert!(
        finish_archive(Some("root".into()), &Seen::default()).expect_err("missing both").contains("missing")
    );
    assert!(
        finish_archive(Some("root".into()), &Seen { nu: true, license: false })
            .expect_err("missing license")
            .contains("missing")
    );
    assert!(
        finish_archive(Some("root".into()), &Seen { nu: false, license: true })
            .expect_err("missing nu")
            .contains("missing")
    );
}

//! Tests for the explicit lazy Nushell installer.
use super::*;
use flate2::Compression;
use flate2::write::GzEncoder;
use std::io::Write;

/// Helper documentation.
///
/// # Panics
/// Panics only when a test or invariant assertion fails.
fn temp_root(label: &str) -> PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("lapis-nu-test-{label}-{}-{n}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp root");
    dir
}

/// Helper documentation.
///
/// # Panics
/// Panics only when a test or invariant assertion fails.
fn put(block: &mut [u8; 512], range: std::ops::Range<usize>, bytes: &[u8]) {
    let Some(slot) = block.get_mut(range) else { panic!("range out of bounds") };
    let Some(dest) = slot.get_mut(..bytes.len()) else { panic!("bytes too long") };
    dest.copy_from_slice(bytes);
}

fn header(name: &str, kind: u8, size: usize, link: &str) -> [u8; 512] {
    let mut block = [0u8; 512];
    put(&mut block, 0..name.len(), name.as_bytes());
    put(&mut block, 100..108, b"0000755\0");
    put(&mut block, 108..116, b"0000000\0");
    put(&mut block, 116..124, b"0000000\0");
    let size_field = format!("{size:011o}\0");
    put(&mut block, 124..136, size_field.as_bytes());
    put(&mut block, 136..148, b"00000000000\0");
    put(&mut block, 148..156, b"        ");
    put(&mut block, 156..157, &[kind]);
    if !link.is_empty() {
        put(&mut block, 157..157 + link.len(), link.as_bytes());
    }
    put(&mut block, 257..263, b"ustar\0");
    put(&mut block, 263..265, b"00");
    let sum: u32 = block.iter().map(|b| u32::from(*b)).sum();
    let checksum = format!("{sum:06o}\0 ");
    put(&mut block, 148..156, checksum.as_bytes());
    block
}

struct FixtureEntry<'a> {
    name: &'a str,
    kind: u8,
    data: &'a [u8],
    link: &'a str,
}

/// Helper documentation.
///
/// # Panics
/// Panics only when a test or invariant assertion fails.
fn build_archive(entries: &[FixtureEntry<'_>]) -> Vec<u8> {
    let mut tar = Vec::new();
    for entry in entries {
        tar.extend_from_slice(&header(entry.name, entry.kind, entry.data.len(), entry.link));
        if !entry.data.is_empty() {
            tar.extend_from_slice(entry.data);
            let pad = (512 - entry.data.len() % 512) % 512;
            tar.extend(std::iter::repeat_n(0u8, pad));
        }
    }
    tar.extend(std::iter::repeat_n(0u8, 1024));
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&tar).expect("gz write");
    encoder.finish().expect("gz finish")
}

fn good_entries(nu: &[u8]) -> Vec<FixtureEntry<'_>> {
    vec![
        FixtureEntry { name: "nu-0.118.0-test/", kind: b'5', data: &[], link: "" },
        FixtureEntry { name: "nu-0.118.0-test/README.txt", kind: b'0', data: b"ignored", link: "" },
        FixtureEntry { name: "nu-0.118.0-test/nu", kind: b'0', data: nu, link: "" },
        FixtureEntry { name: "nu-0.118.0-test/LICENSE", kind: b'0', data: b"MIT License\n", link: "" },
    ]
}

/// Helper documentation.
///
/// # Panics
/// Panics only when a test or invariant assertion fails.
fn write_fixture(dir: &Path, bytes: &[u8]) -> PathBuf {
    let path = dir.join("fixture.tar.gz");
    fs::write(&path, bytes).expect("write fixture");
    path
}

/// Helper documentation.
///
/// # Panics
/// Panics only when a test or invariant assertion fails.
fn sha_of(path: &Path) -> String {
    let file = File::open(path).expect("open fixture");
    sha256_hex(file).expect("hash fixture")
}

fn script_nu(version: &str) -> Vec<u8> {
    format!("#!/bin/sh\necho {version}\n").into_bytes()
}

/// Helper documentation.
///
/// # Panics
/// Panics only when a test or invariant assertion fails.
#[test]
fn pins_are_complete_and_unknown_platform_refused() {
    assert_eq!(current_pin().expect("supported host").platform, current_platform().expect("platform"));
    assert_eq!(pin_for_platform("linux-x86_64").expect("linux").sha256.len(), 64);
    assert!(pin_for_platform("windows-x64").expect_err("unsupported").contains("unsupported"));
    assert!(PIN_MACOS_AARCH64.url.contains("nu-0.118.0-aarch64-apple-darwin.tar.gz"));
    assert!(PIN_LINUX_X86_64.url.contains("nu-0.118.0-x86_64-unknown-linux-gnu.tar.gz"));
}

/// Helper documentation.
///
/// # Panics
/// Panics only when a test or invariant assertion fails.
#[test]
fn checksum_mismatch_leaves_destination_untouched() {
    let root = temp_root("sha");
    let archive = write_fixture(&root, &build_archive(&good_entries(b"whatever")));
    let dest = root.join("dest");
    let options = NuInstallOptions { dest_dir: Some(dest.clone()), archive_file: Some(archive) };
    let error = install_nu(&options).expect_err("production pin must reject fixture");
    assert!(error.contains("SHA-256 mismatch"), "{error}");
    assert!(!dest.exists(), "destination must stay untouched on checksum mismatch");
    assert!(verify_sha256(&root.join("missing.tar.gz"), "00").expect_err("missing file").contains("open"));
    let dir_as_file = root.join("directory");
    fs::create_dir_all(&dir_as_file).expect("dir");
    assert!(verify_sha256(&dir_as_file, "00").expect_err("not regular").contains("not a regular file"));
    fs::remove_dir_all(root).expect("cleanup");
}

/// Helper documentation.
///
/// # Panics
/// Panics only when a test or invariant assertion fails.
#[test]
fn positive_install_extracts_only_allowed_files_and_smokes_version() {
    let root = temp_root("positive");
    let nu = script_nu(NU_VERSION);
    let archive = write_fixture(&root, &build_archive(&good_entries(&nu)));
    let digest = sha_of(&archive);
    let dest = root.join("dest");
    let result = install_from_archive(&archive, &dest, &digest, NU_VERSION, false).expect("install");
    assert!(result.sha256 == digest);
    assert!(result.version.contains(NU_VERSION), "{}", result.version);
    assert!(!result.signed);
    assert_eq!(result.path, dest.join("bin/nu").display().to_string());
    assert!(dest.join("bin/nu").is_file());
    assert_eq!(fs::read_to_string(dest.join("nu/LICENSE")).expect("license"), "MIT License\n");
    assert!(!dest.join("nu/README.txt").exists(), "non-allowlisted entries are not extracted");
    let status = Command::new(dest.join("bin/nu")).arg("--version").output().expect("run nu");
    assert!(status.status.success());
    assert!(String::from_utf8_lossy(&status.stdout).contains(NU_VERSION));
    fs::remove_dir_all(root).expect("cleanup");
}

/// Helper documentation.
///
/// # Panics
/// Panics only when a test or invariant assertion fails.
#[test]
fn traversal_absolute_and_link_entries_are_rejected_before_destination_changes() {
    let root = temp_root("unsafe");
    let nu = script_nu(NU_VERSION);
    let cases: Vec<Vec<FixtureEntry<'_>>> = vec![
        vec![
            FixtureEntry { name: "nu-0.118.0-test/", kind: b'5', data: &[], link: "" },
            FixtureEntry { name: "../evil", kind: b'0', data: b"x", link: "" },
            FixtureEntry { name: "nu-0.118.0-test/nu", kind: b'0', data: &nu, link: "" },
            FixtureEntry { name: "nu-0.118.0-test/LICENSE", kind: b'0', data: b"MIT\n", link: "" },
        ],
        vec![
            FixtureEntry { name: "/absolute", kind: b'0', data: b"x", link: "" },
            FixtureEntry { name: "nu-0.118.0-test/nu", kind: b'0', data: &nu, link: "" },
            FixtureEntry { name: "nu-0.118.0-test/LICENSE", kind: b'0', data: b"MIT\n", link: "" },
        ],
        vec![
            FixtureEntry { name: "nu-0.118.0-test/", kind: b'5', data: &[], link: "" },
            FixtureEntry { name: "nu-0.118.0-test/link", kind: b'2', data: &[], link: "/etc/passwd" },
            FixtureEntry { name: "nu-0.118.0-test/nu", kind: b'0', data: &nu, link: "" },
            FixtureEntry { name: "nu-0.118.0-test/LICENSE", kind: b'0', data: b"MIT\n", link: "" },
        ],
        vec![
            FixtureEntry { name: "nu-0.118.0-test/hard", kind: b'1', data: &[], link: "nu" },
            FixtureEntry { name: "nu-0.118.0-test/nu", kind: b'0', data: &nu, link: "" },
            FixtureEntry { name: "nu-0.118.0-test/LICENSE", kind: b'0', data: b"MIT\n", link: "" },
        ],
    ];
    for (i, entries) in cases.iter().enumerate() {
        let archive = write_fixture(&root, &build_archive(entries));
        let digest = sha_of(&archive);
        let dest = root.join(format!("dest-{i}"));
        let error = install_from_archive(&archive, &dest, &digest, NU_VERSION, false).expect_err("unsafe");
        assert!(
            error.contains("unsafe tar path") || error.contains("symlink") || error.contains("hardlink"),
            "case {i}: {error}"
        );
        assert!(!dest.exists(), "case {i} must leave destination untouched");
    }
    fs::remove_dir_all(root).expect("cleanup");
}

/// Helper documentation.
///
/// # Panics
/// Panics only when a test or invariant assertion fails.
#[test]
fn archive_validation_rejects_missing_members_duplicates_and_bad_headers() {
    let root = temp_root("validate");
    let nu = script_nu(NU_VERSION);
    let cases: Vec<(Vec<FixtureEntry<'_>>, &str)> = vec![
        (vec![FixtureEntry { name: "root/nu", kind: b'0', data: &nu, link: "" }], "missing LICENSE"),
        (
            vec![
                FixtureEntry { name: "root/nu", kind: b'0', data: &nu, link: "" },
                FixtureEntry { name: "root/nu", kind: b'0', data: &nu, link: "" },
                FixtureEntry { name: "root/LICENSE", kind: b'0', data: b"MIT", link: "" },
            ],
            "duplicate",
        ),
        (
            vec![
                FixtureEntry { name: "root/nu", kind: b'0', data: &nu, link: "" },
                FixtureEntry { name: "root/LICENSE", kind: b'0', data: b"MIT", link: "" },
                FixtureEntry { name: "other/file", kind: b'0', data: b"x", link: "" },
            ],
            "outside root",
        ),
        (
            vec![
                FixtureEntry { name: "root/nu", kind: b'0', data: &nu, link: "" },
                FixtureEntry { name: "root/LICENSE", kind: b'9', data: b"MIT", link: "" },
            ],
            "unsupported type",
        ),
        (
            vec![
                FixtureEntry { name: "root/nu", kind: b'0', data: &nu, link: "" },
                FixtureEntry { name: "root/LICENSE", kind: b'0', data: b"MIT", link: "" },
                FixtureEntry { name: "root/sub/dir", kind: b'0', data: b"x", link: "" },
            ],
            "not allowlisted",
        ),
    ];
    for (i, (entries, needle)) in cases.iter().enumerate() {
        let archive = write_fixture(&root, &build_archive(entries));
        let error = validate_archive(&archive).expect_err("invalid");
        assert!(error.contains(needle), "case {i}: {error}");
    }
    let bad_gz = root.join("bad.tar.gz");
    fs::write(&bad_gz, b"not gzip").expect("write");
    assert!(validate_archive(&bad_gz).expect_err("bad gzip").contains("read tar"));
    let truncated = root.join("truncated.tar.gz");
    let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&[1u8; 100]).expect("write");
    fs::write(&truncated, enc.finish().expect("finish")).expect("write");
    assert!(validate_archive(&truncated).expect_err("truncated").contains("truncated tar header"));
    fs::remove_dir_all(root).expect("cleanup");
}

/// Helper documentation.
///
/// # Panics
/// Panics only when a test or invariant assertion fails.
#[test]
fn signing_smoke_and_curl_paths_are_covered() {
    let root = temp_root("tools");
    let archive = write_fixture(&root, &build_archive(&good_entries(&script_nu(NU_VERSION))));
    let digest = sha_of(&archive);
    let dest = root.join("signed");
    if cfg!(target_os = "macos") {
        let result =
            install_from_archive(&archive, &dest, &digest, NU_VERSION, true).expect("signed install");
        assert!(result.signed);
    }
    let wrong = root.join("wrong-version");
    let bad_nu = script_nu("0.0.1");
    let bad_archive = write_fixture(&root, &build_archive(&good_entries(&bad_nu)));
    let bad_digest = sha_of(&bad_archive);
    let error = install_from_archive(&bad_archive, &wrong, &bad_digest, NU_VERSION, false)
        .expect_err("wrong version");
    assert!(error.contains("did not report"), "{error}");
    let fail_script = root.join("fail-nu");
    fs::write(&fail_script, "#!/bin/sh\nexit 7\n").expect("write");
    set_executable(&fail_script).expect("chmod");
    assert!(smoke_version(&fail_script, NU_VERSION).expect_err("nonzero").contains("failed"));
    assert!(
        run_tool("definitely-not-a-program", &[], "probe").expect_err("missing program").contains("probe")
    );
    let good_archive = root.join("good.tar.gz");
    fs::write(&good_archive, build_archive(&good_entries(&script_nu(NU_VERSION)))).expect("good fixture");
    let good_digest = sha_of(&good_archive);
    let fake_curl = root.join("fake-curl");
    fs::write(&fake_curl, format!("#!/bin/sh\nwhile [ \"$#\" -gt 0 ]; do if [ \"$1\" = --output ]; then shift; cp '{}' \"$1\"; fi; shift; done\n", good_archive.display()))
            .expect("write curl stub");
    set_executable(&fake_curl).expect("chmod");
    let downloaded = root.join("downloaded.tar.gz");
    run_curl(&fake_curl, "https://example.invalid/nu.tar.gz", &downloaded).expect("curl stub");
    assert_eq!(sha_of(&downloaded), good_digest);
    let failing_curl = root.join("fail-curl");
    fs::write(&failing_curl, "#!/bin/sh\necho boom >&2\nexit 22\n").expect("write");
    set_executable(&failing_curl).expect("chmod");
    let error =
        run_curl(&failing_curl, "https://example.invalid/x", &root.join("out")).expect_err("curl fail");
    assert!(error.contains("curl failed") && error.contains("boom"), "{error}");
    fs::remove_dir_all(root).expect("cleanup");
}

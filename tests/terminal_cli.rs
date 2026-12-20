//! CLI integration coverage for pre-config terminal and PDF worker dispatch.

use std::process::Command;

/// # Panics
/// Panics when the binary cannot be spawned or does not reject the missing input.
#[test]
fn terminal_install_nu_and_pdf_worker_fail_closed_before_config() {
    let missing =
        std::env::temp_dir().join(format!("lapis-terminal-cli-missing-{}.tar.gz", std::process::id()));
    let terminal = Command::new(env!("CARGO_BIN_EXE_lapis"))
        .args(["terminal", "install-nu", "--archive-file"])
        .arg(&missing)
        .output()
        .expect("spawn lapis terminal");
    assert!(!terminal.status.success(), "missing archive must fail");
    assert!(
        String::from_utf8_lossy(&terminal.stderr).contains("lapis:"),
        "stderr: {}",
        String::from_utf8_lossy(&terminal.stderr)
    );
    let pdf = Command::new(env!("CARGO_BIN_EXE_lapis"))
        .args(["__pdf-render", "/definitely/not/a/real/document.pdf"])
        .output()
        .expect("spawn lapis pdf worker");
    assert!(!pdf.status.success(), "missing PDF must fail");
    let stderr = String::from_utf8_lossy(&pdf.stderr);
    assert!(!stderr.is_empty(), "pdf failure explains itself");
}

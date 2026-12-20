//! Clap arguments and runner for `lapis terminal ...`.
//!
//! `install-nu` is the only explicit network surface. No `--expected-sha256`
//! flag exists; production always uses the pinned release digest.

use std::path::PathBuf;

use clap::{Args, Subcommand};
use lapis_desktop::services::NuInstallResult;

use crate::error::{LapisError, Result};
use crate::terminal::install_nu::{NuInstallOptions, install_nu};

/// Arguments for `lapis terminal`. The terminal is handled before vault/config resolution.
#[derive(Debug, Args)]
pub struct TerminalArgs {
    #[command(subcommand)]
    pub command: TerminalCommand,
}

/// Supported terminal maintenance actions.
#[derive(Debug, Subcommand)]
pub enum TerminalCommand {
    /// Install pinned Nushell 0.118.0 (MIT) explicitly: verifies SHA-256, signs on macOS, smoke-tests it.
    #[command(name = "install-nu")]
    InstallNu(TerminalInstallNuArgs),
}

/// Arguments for `lapis terminal install-nu`.
#[derive(Debug, Args)]
pub struct TerminalInstallNuArgs {
    /// Destination directory (default: `<app_data>/lapis`).
    #[arg(long, value_name = "DIR")]
    pub dest_dir: Option<PathBuf>,
    /// Use an already-downloaded official archive instead of running curl.
    #[arg(long, value_name = "PATH")]
    pub archive_file: Option<PathBuf>,
}

/// Run the selected terminal maintenance command.
///
/// # Errors
/// Returns a usage error when the explicit install fails.
pub(crate) fn run(args: &TerminalArgs) -> Result<()> {
    match &args.command {
        TerminalCommand::InstallNu(install) => run_install(install),
    }
}

/// Install with the explicit CLI options.
///
/// # Errors
/// Returns a usage error when the install fails.
fn run_install(args: &TerminalInstallNuArgs) -> Result<()> {
    let options =
        NuInstallOptions { dest_dir: args.dest_dir.clone(), archive_file: args.archive_file.clone() };
    let installed = install_nu(&options).map_err(LapisError::Usage)?;
    print_result(&installed);
    Ok(())
}

fn print_result(installed: &NuInstallResult) {
    println!("installed nu {} at {}", installed.version, installed.path);
    println!("sha256: {}", installed.sha256);
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    /// # Panics
    /// Panics only when a CLI parse assertion fails.
    #[test]
    fn parses_terminal_install_nu_through_cli() {
        let cli = crate::cli::Cli::try_parse_from([
            "lapis",
            "terminal",
            "install-nu",
            "--dest-dir",
            "/tmp/dest",
            "--archive-file",
            "/tmp/nu.tar.gz",
        ])
        .expect("parse terminal install-nu");
        let crate::cli::Command::Terminal(args) = cli.command() else { panic!("terminal command") };
        let TerminalCommand::InstallNu(install) = args.command;
        assert_eq!(install.dest_dir.as_deref(), Some(std::path::Path::new("/tmp/dest")));
        assert_eq!(install.archive_file.as_deref(), Some(std::path::Path::new("/tmp/nu.tar.gz")));
        assert!(
            crate::cli::Cli::try_parse_from(["lapis", "terminal", "install-nu", "--expected-sha256", "00"])
                .is_err()
        );
        assert!(crate::cli::Cli::try_parse_from(["lapis", "terminal"]).is_err());
        assert!(crate::cli::Cli::try_parse_from(["lapis", "terminal", "other"]).is_err());
    }

    /// # Panics
    /// Panics only when a CLI result assertion fails.
    #[test]
    fn missing_archive_fails_closed_and_prints_results() {
        let root = std::env::temp_dir().join(format!("lapis-terminal-args-{}-missing", std::process::id()));
        let args = TerminalInstallNuArgs {
            dest_dir: Some(root.clone()),
            archive_file: Some(root.join("absent.tar.gz")),
        };
        assert_eq!(run_install(&args).expect_err("missing archive").exit_code(), 1);
        assert!(!root.exists());
        print_result(&NuInstallResult {
            path: "/tmp/nu".into(),
            version: "0.118.0".into(),
            sha256: "abc".into(),
            signed: false,
        });
    }
}

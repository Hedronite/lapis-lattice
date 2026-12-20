//! Clap arguments for `lapis terminal ...`, split out of `cli` so that file
//! stays under the 1000-line cap and no baselined dispatch function gains a branch.
//!
//! `install-nu` is the only explicit network surface. No `--expected-sha256`
//! flag exists; production always uses the pinned release digest.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use lapis_desktop::services::NuInstallResult;

use crate::terminal::install_nu::{NuInstallOptions, install_nu};

/// `lapis terminal` subcommands.
#[derive(Debug, Parser)]
#[command(name = "lapis terminal", about = "Explicit terminal maintenance actions")]
struct TerminalCli {
    #[command(subcommand)]
    command: TerminalCommand,
}

/// Supported terminal maintenance actions.
#[derive(Debug, Subcommand)]
pub enum TerminalCommand {
    /// Install pinned Nushell 0.118.0 (MIT) explicitly. Verifies SHA-256, signs on macOS, and smoke-tests it.
    #[command(name = "install-nu")]
    InstallNu(TerminalInstallNuArgs),
}

/// Arguments for `lapis terminal install-nu`.
#[derive(Debug, Args)]
pub struct TerminalInstallNuArgs {
    /// Destination directory (default: application data directory `<app_data>/lapis`).
    #[arg(long, value_name = "DIR")]
    pub dest_dir: Option<PathBuf>,
    /// Use an already-downloaded official archive instead of running curl.
    #[arg(long, value_name = "PATH")]
    pub archive_file: Option<PathBuf>,
}

/// Intercept `lapis terminal ...` before the main CLI parser, returning the exit
/// code when the invocation starts with `terminal`.
pub fn run_from_env() -> Option<u8> {
    let mut args = std::env::args_os();
    let _program = args.next()?;
    if args.next().as_deref() != Some(OsStr::new("terminal")) {
        return None;
    }
    Some(run_args(args.collect()))
}

/// Parse and run terminal subcommand arguments (without the program/`terminal` tokens).
pub(crate) fn run_args(rest: Vec<OsString>) -> u8 {
    let argv = std::iter::once(OsString::from("lapis terminal")).chain(rest);
    match TerminalCli::try_parse_from(argv) {
        Ok(cli) => match cli.command {
            TerminalCommand::InstallNu(args) => run_install(&args),
        },
        Err(error) => {
            let code = if matches!(
                error.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) {
                0
            } else {
                1
            };
            if let Err(print_error) = error.print() {
                eprintln!("lapis: {print_error}");
            }
            code
        }
    }
}

fn run_install(args: &TerminalInstallNuArgs) -> u8 {
    let options =
        NuInstallOptions { dest_dir: args.dest_dir.clone(), archive_file: args.archive_file.clone() };
    finish(install_nu(&options))
}

fn finish(result: Result<NuInstallResult, String>) -> u8 {
    match result {
        Ok(installed) => {
            let signed = if installed.signed { " (ad-hoc signed)" } else { "" };
            println!("installed nu {} at {}{signed}", installed.version, installed.path);
            println!("sha256: {}", installed.sha256);
            0
        }
        Err(error) => {
            eprintln!("lapis: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn parses_install_nu_options_and_help() {
        let code = run_args(vec![OsString::from("install-nu"), OsString::from("--help")]);
        assert_eq!(code, 0);
        let error = run_args(vec![OsString::from("bogus")]);
        assert_eq!(error, 1);
        let args = TerminalCli::try_parse_from([
            "lapis terminal",
            "install-nu",
            "--dest-dir",
            "/tmp/dest",
            "--archive-file",
            "/tmp/nu.tar.gz",
        ])
        .expect("parse install-nu");
        let TerminalCommand::InstallNu(args) = args.command;
        assert_eq!(args.dest_dir.as_deref(), Some(std::path::Path::new("/tmp/dest")));
        assert_eq!(args.archive_file.as_deref(), Some(std::path::Path::new("/tmp/nu.tar.gz")));
        assert!(
            TerminalCli::try_parse_from(["lapis terminal", "install-nu", "--expected-sha256", "00"]).is_err()
        );
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn missing_archive_fails_closed_without_network() {
        let dest =
            std::env::temp_dir().join(format!("lapis-terminal-args-{}-missing-dest", std::process::id()));
        let args = TerminalInstallNuArgs {
            dest_dir: Some(dest.clone()),
            archive_file: Some(dest.join("absent.tar.gz")),
        };
        assert_eq!(run_install(&args), 1);
        assert!(!dest.exists(), "failed install leaves no destination");
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn finish_prints_success_and_error() {
        let result = NuInstallResult {
            path: "/tmp/nu/bin/nu".into(),
            version: "0.118.0".into(),
            sha256: "abc".into(),
            signed: true,
        };
        assert_eq!(finish(Ok(result.clone())), 0);
        assert_eq!(finish(Ok(NuInstallResult { signed: false, ..result })), 0);
        assert_eq!(finish(Err("boom".into())), 1);
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn run_from_env_returns_none_for_normal_commands() {
        // The test harness argv does not start with `terminal`.
        assert!(run_from_env().is_none());
    }
}

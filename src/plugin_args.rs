//! Clap args for `plugin list|check`. Split out of `cli` so that file stays
//! under the source line cap.

use clap::{Args, Subcommand};

#[derive(Debug, Subcommand)]
pub enum PluginCommand {
    /// List the `*.luau` plugins in `<config dir>/lapis/plugins`.
    List(PluginListArgs),
    /// Load and run each plugin (or one file inside the plugins directory) under the Lua limits.
    Check(PluginCheckArgs),
}

#[derive(Debug, Args)]
pub struct PluginListArgs {
    /// Read the limits the host applies, without running anything.
    #[arg(long)]
    pub limits: bool,
}

#[derive(Debug, Args)]
pub struct PluginCheckArgs {
    /// One plugin file inside the plugins directory; omitted means all of them.
    pub path: Option<String>,
}

//! Terminal palette action table and command dispatch.
use super::Workspace;
use crate::services::{TerminalEngineKind, TerminalLaunchPreset, TerminalMuxKind};
use gpui_kit::{Context, Window};

#[derive(Debug, Clone, Copy)]
enum Directive {
    ToggleDrawer,
    InstallNu,
    Launch { preset: TerminalLaunchPreset, mux: TerminalMuxKind },
    Engine(TerminalEngineKind),
}

struct ActionDef {
    id: &'static str,
    label: &'static str,
    detail: &'static str,
    directive: Directive,
}

const ACTION_DEFS: &[ActionDef] = &[
    ActionDef {
        id: "terminal:toggle",
        label: "Terminal: Toggle Drawer",
        detail: "Show or hide the bottom terminal drawer",
        directive: Directive::ToggleDrawer,
    },
    ActionDef {
        id: "terminal:new",
        label: "Terminal: New Terminal",
        detail: "Open a new shell tab in the terminal drawer",
        directive: Directive::Launch {
            preset: TerminalLaunchPreset::DefaultShell,
            mux: TerminalMuxKind::None,
        },
    },
    ActionDef {
        id: "terminal:fish",
        label: "Terminal: New Fish",
        detail: "Open a fish shell tab",
        directive: Directive::Launch { preset: TerminalLaunchPreset::Fish, mux: TerminalMuxKind::None },
    },
    ActionDef {
        id: "terminal:nushell",
        label: "Terminal: New Nushell",
        detail: "Open a Nushell tab; install it explicitly if missing",
        directive: Directive::Launch { preset: TerminalLaunchPreset::Nushell, mux: TerminalMuxKind::None },
    },
    ActionDef {
        id: "terminal:install-nu",
        label: "Terminal: Install Nushell 0.118.0 (MIT)",
        detail: "Download and verify the pinned Nushell release after explicit confirmation",
        directive: Directive::InstallNu,
    },
    ActionDef {
        id: "terminal:herdr",
        label: "Terminal: Attach Herdr",
        detail: "Open a terminal attached to this vault's Herdr session",
        directive: Directive::Launch {
            preset: TerminalLaunchPreset::DefaultShell,
            mux: TerminalMuxKind::Herdr,
        },
    },
    ActionDef {
        id: "terminal:zellij",
        label: "Terminal: Attach Zellij",
        detail: "Open a terminal attached to a Zellij session",
        directive: Directive::Launch {
            preset: TerminalLaunchPreset::DefaultShell,
            mux: TerminalMuxKind::Zellij,
        },
    },
    ActionDef {
        id: "terminal:rex",
        label: "Terminal: Attach Rex",
        detail: "Open a terminal attached to a Rex session",
        directive: Directive::Launch {
            preset: TerminalLaunchPreset::DefaultShell,
            mux: TerminalMuxKind::Rex,
        },
    },
    ActionDef {
        id: "terminal:kittybrowser",
        label: "Terminal: Open KittyBrowser (kb)",
        detail: "Run KittyBrowser inside the terminal; needs kb and the Ghostty engine",
        directive: Directive::Launch {
            preset: TerminalLaunchPreset::KittyBrowser,
            mux: TerminalMuxKind::None,
        },
    },
    ActionDef {
        id: "terminal:engine-auto",
        label: "Terminal: Engine -> Auto",
        detail: "Let the host pick Ghostty when present, otherwise Alacritty",
        directive: Directive::Engine(TerminalEngineKind::Auto),
    },
    ActionDef {
        id: "terminal:engine-ghostty",
        label: "Terminal: Engine -> Ghostty",
        detail: "Select the Ghostty terminal engine",
        directive: Directive::Engine(TerminalEngineKind::Ghostty),
    },
    ActionDef {
        id: "terminal:engine-alacritty",
        label: "Terminal: Engine -> Alacritty",
        detail: "Select the pure-Rust Alacritty terminal engine",
        directive: Directive::Engine(TerminalEngineKind::Alacritty),
    },
];

/// Menu entries for the command palette.
pub(crate) fn action_entries() -> Vec<crate::workspace::menu::Entry> {
    ACTION_DEFS
        .iter()
        .map(|def| crate::workspace::menu::Entry {
            label: def.label.into(),
            detail: def.detail.into(),
            id: def.id.into(),
        })
        .collect()
}

fn directive_for(id: &str) -> Option<Directive> {
    ACTION_DEFS.iter().find(|def| def.id == id).map(|def| def.directive)
}

fn run_directive(
    workspace: &mut Workspace,
    directive: Directive,
    window: &mut Window,
    cx: &mut Context<'_, Workspace>,
) {
    match directive {
        Directive::ToggleDrawer => workspace.toggle_terminal_drawer(window, cx),
        Directive::InstallNu => workspace.install_nu_action(window, cx),
        Directive::Engine(engine) => workspace.apply_terminal_engine(engine, window, cx),
        Directive::Launch { preset, mux } => workspace.launch_terminal(preset, mux, window, cx),
    }
}

pub(super) fn run_entry(
    workspace: &mut Workspace,
    entry: &crate::workspace::menu::Entry,
    window: &mut Window,
    cx: &mut Context<'_, Workspace>,
) {
    if let Some(directive) = directive_for(&entry.id) {
        run_directive(workspace, directive, window, cx);
        return;
    }
    if let Some(action) = crate::workspace::menu::action_by_id(&entry.id) {
        workspace.run_action(action, window, cx);
    }
}

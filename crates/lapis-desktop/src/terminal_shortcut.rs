//! Pure classification of workspace-global keys kept active while a terminal is focused.

/// Workspace-level action retained while a terminal view has keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GlobalShortcut {
    /// Toggle the bottom terminal drawer.
    ToggleDrawer,
    /// Open the note search palette.
    Palette,
    /// Open the command menu.
    Commands,
    /// Quit the workspace.
    Quit,
}

fn platform_shortcut(key: &str) -> Option<GlobalShortcut> {
    match key {
        "j" => Some(GlobalShortcut::ToggleDrawer),
        "p" => Some(GlobalShortcut::Palette),
        "k" => Some(GlobalShortcut::Commands),
        "q" => Some(GlobalShortcut::Quit),
        _ => None,
    }
}

/// Classify a key as a global workspace shortcut that stays active over a focused terminal.
pub(crate) fn global_shortcut(key: &str, platform: bool, control: bool) -> Option<GlobalShortcut> {
    if platform {
        return platform_shortcut(key);
    }
    if control && matches!(key, "`" | "backtick") {
        return Some(GlobalShortcut::ToggleDrawer);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// # Panics
    #[test]
    fn classifies_platform_and_control_shortcuts() {
        let platform = [
            ("j", GlobalShortcut::ToggleDrawer),
            ("p", GlobalShortcut::Palette),
            ("k", GlobalShortcut::Commands),
            ("q", GlobalShortcut::Quit),
        ];
        for (key, expected) in platform {
            assert_eq!(global_shortcut(key, true, false), Some(expected));
            assert_eq!(global_shortcut(key, true, true), Some(expected));
        }
        for key in ["j", "p", "k", "q", "x", "J"] {
            assert_eq!(global_shortcut(key, false, false), None);
        }
        assert_eq!(global_shortcut("`", false, true), Some(GlobalShortcut::ToggleDrawer));
        assert_eq!(global_shortcut("backtick", false, true), Some(GlobalShortcut::ToggleDrawer));
        for key in ["j", "p", "k", "q", "x"] {
            assert_eq!(global_shortcut(key, false, true), None);
        }
        assert_eq!(global_shortcut("`", false, false), None);
    }
}

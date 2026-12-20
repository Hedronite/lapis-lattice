const ALLOWED_ICONS: &[&str] = &[
    "SquareTerminal",
    "Cpu",
    "ArrowDown",
    "Close",
    "PanelRight",
    "PanelBottom",
    "ChevronDown",
    "Plus",
    "TriangleAlert",
];

const SOURCES: &[&str] = &[
    include_str!("../../terminal_view/mod.rs"),
    include_str!("../../terminal_view/canvas.rs"),
    include_str!("../../terminal_view/input.rs"),
    include_str!("../../terminal_view/drawer.rs"),
    include_str!("../../terminal_view/label.rs"),
    include_str!("../../terminal_view/pointer.rs"),
    include_str!("../../terminal_view/ui.rs"),
    include_str!("../terminal.rs"),
    include_str!("../terminal/commands.rs"),
];

/// # Panics
#[test]
fn terminal_source_guards_forbid_process_fs_unsafe_and_catalog_icons() {
    let forbidden = [
        ["Command::", "new"].concat(),
        ["std::", "process"].concat(),
        ["std::", "fs"].concat(),
        ["File::", "open"].concat(),
    ];
    for &source in SOURCES {
        for token in &forbidden {
            assert!(!source.contains(token.as_str()), "forbidden token {token}");
        }
        assert!(!source.contains("unsafe "), "unsafe policy is forbid");
        let mut rest = source;
        while let Some(index) = rest.find("IconName::") {
            let after = &rest[index + "IconName::".len()..];
            let name: String = after.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            assert!(ALLOWED_ICONS.contains(&name.as_str()), "catalog-only icon {name}");
            rest = after;
        }
    }
}

/// # Panics
#[test]
fn terminal_source_guards_keep_canvas_drop_image_and_hooks() {
    let mod_src = include_str!("../../terminal_view/mod.rs");
    let pointer_src = include_str!("../../terminal_view/pointer.rs");
    assert!(mod_src.contains("cx.drop_image"), "drop_image lifecycle present");
    assert!(include_str!("../../terminal_view/canvas.rs").contains("layout_line"), "text layout_line used");
    assert!(include_str!("../../terminal_view/canvas.rs").contains("paint_quad"));
    assert!(include_str!("../../terminal_view/input.rs").contains("\\x1b[200~"));
    let commands = include_str!("../terminal/commands.rs");
    assert!(commands.contains("Install Nushell 0.118.0 (MIT)"));
    assert!(commands.contains("Terminal: Open KittyBrowser (kb)"));
    assert!(commands.contains("terminal:engine-alacritty"));
    assert!(include_str!("../render.rs").contains("render_terminal_drawer"));
    assert!(include_str!("../menu.rs").contains("command_entries"));
    assert!(include_str!("../palette.rs").contains("terminal_command_entries"));
    assert!(include_str!("../pane_view.rs").contains("terminal_pane"));
    assert!(include_str!("../panes.rs").contains("pane_element"));
    assert!(pointer_src.contains("fn update_bounds") || mod_src.contains("fn update_bounds"));
}

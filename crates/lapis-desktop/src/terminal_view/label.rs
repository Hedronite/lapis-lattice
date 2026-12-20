//! Pure terminal labels, status pill formatting and pointer-cell math.
use super::canvas::TerminalGeometry;
use crate::services::{
    Osc7501Kind, TerminalEngineKind, TerminalLaunchPreset, TerminalMuxKind, TerminalSnapshot,
    TerminalSpawnRequest,
};

/// Human label for an engine setting.
pub(crate) fn engine_label(engine: TerminalEngineKind) -> &'static str {
    match engine {
        TerminalEngineKind::Auto => "Auto",
        TerminalEngineKind::Ghostty => "Ghostty",
        TerminalEngineKind::Alacritty => "Alacritty",
    }
}

/// Human label for a launch preset.
pub(crate) fn preset_label(preset: TerminalLaunchPreset) -> &'static str {
    const LABELS: [&str; 7] = ["Shell", "Fish", "Nushell", "Herdr", "Zellij", "Rex", "KittyBrowser"];
    LABELS.get(preset as usize).copied().unwrap_or("Shell")
}

/// Human label for a multiplexer selection.
pub(crate) fn mux_label(mux: TerminalMuxKind) -> &'static str {
    match mux {
        TerminalMuxKind::Herdr => "Herdr",
        TerminalMuxKind::None => "Direct",
        TerminalMuxKind::Zellij => "Zellij",
        TerminalMuxKind::Rex => "Rex",
    }
}

/// Next engine in the Auto -> Ghostty -> Alacritty pill cycle.
pub(crate) fn next_engine(engine: TerminalEngineKind) -> TerminalEngineKind {
    match engine {
        TerminalEngineKind::Auto => TerminalEngineKind::Ghostty,
        TerminalEngineKind::Ghostty => TerminalEngineKind::Alacritty,
        TerminalEngineKind::Alacritty => TerminalEngineKind::Auto,
    }
}

/// True when a terminal is running inside a multiplexer and must not show raw OSC status.
pub(crate) fn muxed(request: &TerminalSpawnRequest) -> bool {
    request.mux != TerminalMuxKind::None
        || matches!(
            request.preset,
            TerminalLaunchPreset::Herdr | TerminalLaunchPreset::Zellij | TerminalLaunchPreset::Rex
        )
}

fn osc_kind_label(kind: Osc7501Kind) -> &'static str {
    match kind {
        Osc7501Kind::Idle => "idle",
        Osc7501Kind::Working => "working",
        Osc7501Kind::Blocked => "blocked",
        Osc7501Kind::Done => "done",
        Osc7501Kind::Failed => "failed",
    }
}

/// Human label for the direct-pane OSC 7501 pill, when it should be shown.
pub(crate) fn osc_pill(snapshot: Option<&TerminalSnapshot>, muxed: bool) -> Option<String> {
    if muxed {
        return None;
    }
    let state = snapshot?.osc7501.as_ref()?;
    let kind = osc_kind_label(state.kind);
    let label = state.label.as_deref().filter(|text| !text.is_empty());
    Some(match label {
        Some(text) => format!("{kind} · {text}"),
        None => kind.to_string(),
    })
}

fn cell_axis(position: f32, cell: u16, limit: u16) -> Option<u16> {
    let step = f32::from(cell);
    for index in 0..limit {
        let start = f32::from(index) * step;
        if position >= start && position < start + step {
            return Some(index);
        }
    }
    None
}

/// Convert window-space pointer coordinates into a viewport cell.
pub(crate) fn cell_at(
    position: (f32, f32),
    origin: (f32, f32),
    geometry: TerminalGeometry,
) -> Option<(u16, u16)> {
    let col = cell_axis(position.0 - origin.0, geometry.cell_w_px, geometry.cols)?;
    let row = cell_axis(position.1 - origin.1, geometry.cell_h_px, geometry.rows)?;
    Some((row, col))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::TerminalModes;

    /// # Panics
    #[test]
    fn cell_axis_boundaries_clamp_and_reject_outside_coordinates() {
        assert_eq!(cell_axis(0.0, 10, 3), Some(0));
        assert_eq!(cell_axis(9.99, 10, 3), Some(0));
        assert_eq!(cell_axis(10.0, 10, 3), Some(1));
        assert_eq!(cell_axis(29.9, 10, 3), Some(2));
        assert_eq!(cell_axis(30.0, 10, 3), None);
        assert_eq!(cell_axis(-0.1, 10, 3), None);
        assert_eq!(cell_axis(f32::NAN, 10, 3), None);
        assert_eq!(cell_axis(f32::INFINITY, 10, 3), None);
    }

    /// # Panics
    #[test]
    fn cell_at_offsets_origin_and_rejects_negative_or_overflow() {
        let geometry = TerminalGeometry { cols: 3, rows: 2, cell_w_px: 10, cell_h_px: 20 };
        assert_eq!(cell_at((25.0, 25.0), (0.0, 0.0), geometry), Some((1, 2)));
        assert_eq!(cell_at((25.0, 25.0), (0.0, 8.0), geometry), Some((0, 2)));
        assert_eq!(cell_at((25.0, 5.0), (15.0, 5.0), geometry), Some((0, 1)));
        assert_eq!(cell_at((5.0, 5.0), (10.0, 10.0), geometry), None);
        assert_eq!(cell_at((5.0, 100.0), (0.0, 0.0), geometry), None);
    }

    /// # Panics
    #[test]
    fn muxed_flags_mux_or_mux_presets() {
        let mut request = crate::services::TerminalSpawnRequest::default();
        assert!(!muxed(&request));
        request.mux = TerminalMuxKind::Herdr;
        assert!(muxed(&request));
        request.mux = TerminalMuxKind::None;
        for preset in [TerminalLaunchPreset::Herdr, TerminalLaunchPreset::Zellij, TerminalLaunchPreset::Rex] {
            request.preset = preset;
            assert!(muxed(&request));
        }
        request.preset = TerminalLaunchPreset::DefaultShell;
        assert!(!muxed(&request));
        let _ = TerminalModes::default();
    }
}

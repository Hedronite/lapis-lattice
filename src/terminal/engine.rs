//! Terminal engine abstraction shared by the pure-Rust Alacritty engine and,
//! later, the Ghostty VT engine.

use lapis_desktop::services::{TerminalCaps, TerminalEngineKind, TerminalSnapshot};

/// One terminal emulation backend. All methods are called by the PTY session
/// or its owner; the engine itself never performs I/O.
pub trait TerminalEngine: Send {
    /// Feed PTY output bytes into the terminal parser.
    fn feed(&mut self, bytes: &[u8]);
    /// Resize the grid and report the cell pixel metrics.
    fn resize(&mut self, cols: u16, rows: u16, cell_w_px: u16, cell_h_px: u16);
    /// Capture the current viewport, modes, and status.
    fn snapshot(&mut self) -> TerminalSnapshot;
    /// Drain VT responses generated since the last call, in order.
    fn take_responses(&mut self) -> Vec<Vec<u8>>;
    /// Advance animations to `now_ms`; returns the next due time when one plays.
    fn tick_animations(&mut self, now_ms: u64) -> Option<u64>;
    /// Capabilities of this concrete backend.
    fn capabilities(&self) -> TerminalCaps;
    /// Concrete backend kind.
    fn engine_kind(&self) -> TerminalEngineKind;
}

/// Choose the concrete engine for this build. G1a ships Alacritty only;
/// `Auto` falls back to it and an explicit Ghostty request is refused clearly.
///
/// # Errors
/// Returns an error when Ghostty is requested before the G3a engine is wired.
pub fn resolve_engine(requested: TerminalEngineKind) -> Result<TerminalEngineKind, String> {
    if requested == TerminalEngineKind::Auto || requested == TerminalEngineKind::Alacritty {
        return Ok(TerminalEngineKind::Alacritty);
    }
    Err("Ghostty engine is not available in this build; use engine = \"auto\" or \"alacritty\"".into())
}

/// Capabilities of the Alacritty engine.
pub fn alacritty_caps(max_sessions: usize) -> TerminalCaps {
    TerminalCaps {
        engine: TerminalEngineKind::Alacritty,
        kitty_graphics: false,
        kitty_keyboard: true,
        osc7501: true,
        mouse_sgr_pixels: false,
        max_sessions,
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
    fn auto_and_alacritty_resolve_to_alacritty() {
        assert_eq!(resolve_engine(TerminalEngineKind::Auto), Ok(TerminalEngineKind::Alacritty));
        assert_eq!(resolve_engine(TerminalEngineKind::Alacritty), Ok(TerminalEngineKind::Alacritty));
        let error = resolve_engine(TerminalEngineKind::Ghostty).unwrap_err();
        assert!(error.contains("Ghostty engine is not available"), "{error}");
    }

    /// Helper documentation.
    ///
    /// # Panics
    /// Panics only when a test or invariant assertion fails.
    #[test]
    fn alacritty_caps_report_text_engine() {
        let caps = alacritty_caps(16);
        assert_eq!(caps.engine, TerminalEngineKind::Alacritty);
        assert!(!caps.kitty_graphics);
        assert!(caps.osc7501);
        assert_eq!(caps.max_sessions, 16);
    }
}

//! Terminal engine abstraction shared by the pure-Rust Alacritty engine and,
//! later, the Ghostty VT engine.

use std::path::Path;

use lapis_desktop::services::{TerminalCaps, TerminalEngineKind, TerminalSnapshot};

/// One terminal emulation backend. All methods are called by the PTY session
/// or its owner; the engine itself never performs I/O.
pub(crate) trait TerminalEngine: Send {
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
pub(crate) fn resolve_engine(requested: TerminalEngineKind) -> Result<TerminalEngineKind, String> {
    #[cfg(not(feature = "desktop"))]
    {
        let _ignored = requested;
        Ok(TerminalEngineKind::Alacritty)
    }
    #[cfg(feature = "desktop")]
    {
        resolve_engine_with(requested, crate::terminal::ghostty::available)
    }
}

#[cfg(feature = "desktop")]
/// Resolve an engine using a testable availability probe.
///
/// # Errors
/// Returns probe errors and unavailable explicit Ghostty requests.
fn resolve_engine_with(
    requested: TerminalEngineKind,
    probe: impl FnOnce() -> Result<bool, String>,
) -> Result<TerminalEngineKind, String> {
    match requested {
        TerminalEngineKind::Ghostty => resolve_from(TerminalEngineKind::Ghostty, probe()?),
        TerminalEngineKind::Auto => resolve_from(TerminalEngineKind::Auto, probe()?),
        _ => resolve_from(requested, false),
    }
}

/// Pure engine-choice matrix.
///
/// # Errors
/// Returns a clear error for an unavailable explicit Ghostty request.
fn resolve_from(
    requested: TerminalEngineKind,
    ghostty_available: bool,
) -> Result<TerminalEngineKind, String> {
    match (requested, ghostty_available) {
        (TerminalEngineKind::Alacritty, _) => Ok(TerminalEngineKind::Alacritty),
        (TerminalEngineKind::Auto, true) | (TerminalEngineKind::Ghostty, true) => {
            Ok(TerminalEngineKind::Ghostty)
        }
        (TerminalEngineKind::Auto, false) => Ok(TerminalEngineKind::Alacritty),
        (TerminalEngineKind::Ghostty, false) => {
            Err("Ghostty engine is not available in this build; use engine = \"auto\" or \"alacritty\""
                .into())
        }
        _ => Err("unsupported terminal engine".into()),
    }
}

#[cfg(feature = "desktop")]
pub(crate) fn clamp_scrollback(scrollback: usize) -> usize {
    scrollback.clamp(100, 50_000)
}

#[cfg(feature = "desktop")]
/// Construct the selected terminal backend.
///
/// # Errors
/// Returns an error when Ghostty is selected but cannot initialize.
pub(crate) fn make_worker(
    kind: TerminalEngineKind,
    dims: (u16, u16, u16, u16),
    scrollback: usize,
    temp_dir: &Path,
) -> Result<Box<dyn TerminalEngine + Send>, String> {
    let (cols, rows, cell_w, cell_h) = dims;
    let history = clamp_scrollback(scrollback);
    if kind == TerminalEngineKind::Ghostty {
        return Ok(Box::new(crate::terminal::ghostty::GhosttyEngine::new(
            cols, rows, cell_w, cell_h, history, temp_dir,
        )?));
    }
    Ok(Box::new(crate::terminal::alacritty::AlacrittyEngine::new(cols, rows, history)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// # Panics
    /// Panics when a resolution assertion fails.
    #[test]
    fn resolve_from_covers_all_engine_and_availability_pairs() {
        assert_eq!(resolve_from(TerminalEngineKind::Auto, true), Ok(TerminalEngineKind::Ghostty));
        assert_eq!(resolve_from(TerminalEngineKind::Auto, false), Ok(TerminalEngineKind::Alacritty));
        assert_eq!(resolve_from(TerminalEngineKind::Ghostty, true), Ok(TerminalEngineKind::Ghostty));
        assert_eq!(resolve_from(TerminalEngineKind::Alacritty, true), Ok(TerminalEngineKind::Alacritty));
        assert_eq!(resolve_from(TerminalEngineKind::Alacritty, false), Ok(TerminalEngineKind::Alacritty));
        let error = resolve_from(TerminalEngineKind::Ghostty, false).expect_err("ghostty unavailable");
        assert!(error.contains("Ghostty engine is not available"), "{error}");
    }

    /// # Panics
    /// Panics when a resolution or probe assertion fails.
    #[cfg(feature = "desktop")]
    #[test]
    fn resolve_engine_with_probes_only_auto_and_ghostty() {
        assert_eq!(
            resolve_engine_with(TerminalEngineKind::Auto, || Ok(true)),
            Ok(TerminalEngineKind::Ghostty)
        );
        assert_eq!(
            resolve_engine_with(TerminalEngineKind::Auto, || Ok(false)),
            Ok(TerminalEngineKind::Alacritty)
        );
        assert_eq!(
            resolve_engine_with(TerminalEngineKind::Ghostty, || Ok(true)),
            Ok(TerminalEngineKind::Ghostty)
        );
        assert_eq!(
            resolve_engine_with(TerminalEngineKind::Alacritty, || Err("must not probe".into())),
            Ok(TerminalEngineKind::Alacritty)
        );
        assert_eq!(
            resolve_engine_with(TerminalEngineKind::Auto, || Err("strict override".into()))
                .expect_err("strict"),
            "strict override"
        );
        assert_eq!(
            resolve_engine_with(TerminalEngineKind::Ghostty, || Err("strict override".into()))
                .expect_err("strict"),
            "strict override"
        );
        assert_eq!(clamp_scrollback(0), 100);
        assert_eq!(clamp_scrollback(99), 100);
        assert_eq!(clamp_scrollback(100), 100);
        assert_eq!(clamp_scrollback(101), 101);
        assert_eq!(clamp_scrollback(50_000), 50_000);
        assert_eq!(clamp_scrollback(60_000), 50_000);
    }
}

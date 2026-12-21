//! Bottom terminal drawer state: tabs, promotion slot and drag-resize geometry.
use crate::g2terminal::TerminalView;
use crate::services::TerminalEngineKind;
use gpui_kit::{Entity, Subscription};

/// Shortest expanded drawer height in pixels.
pub(crate) const DRAWER_MIN_HEIGHT: f32 = 120.0;
/// Initial expanded drawer height in pixels.
pub(crate) const DRAWER_DEFAULT_HEIGHT: f32 = 320.0;
/// Label for the drawer's new-tab button.
pub(crate) const NEW_TERMINAL_LABEL: &str = "New Terminal";
/// Label for promoting a live terminal into a workspace pane.
pub(crate) const PROMOTE_LABEL: &str = "Promote to Pane";
/// Label for moving a promoted terminal back into the drawer.
pub(crate) const MOVE_TO_DRAWER_LABEL: &str = "Move to Drawer";

/// Compute the drawer's window-relative maximum height.
pub(crate) fn max_height(window_height: f32) -> f32 {
    let desired = (window_height * 0.85).max(480.0);
    desired.min(window_height - 80.0).max(DRAWER_MIN_HEIGHT)
}

/// Compute the drawer height after dragging its top edge.
pub(crate) fn resize_drawer_height(
    start_height: f32,
    start_y: f32,
    current_y: f32,
    window_height: f32,
) -> f32 {
    let height = start_height + (start_y - current_y);
    height.clamp(DRAWER_MIN_HEIGHT, max_height(window_height))
}

/// Drawer tabs, active selection, promotion slot and visibility state.
pub(crate) struct TerminalDrawer {
    /// Whether the bottom drawer is expanded.
    pub(crate) open: bool,
    /// Current drawer height in pixels.
    pub(crate) height: f32,
    /// Terminal tabs hosted in the drawer.
    pub(crate) tabs: Vec<Entity<TerminalView>>,
    /// Active drawer tab index.
    pub(crate) active: usize,
    /// Optional live terminal promoted into the workspace.
    pub(crate) promoted: Option<Entity<TerminalView>>,
    /// Pane hosting the promoted terminal.
    pub(crate) promoted_pane: Option<usize>,
    /// Entity subscriptions that keep terminal events wired.
    pub(crate) subscriptions: Vec<Subscription>,
    /// Drag origin and starting height while resizing.
    pub(crate) drag: Option<(f32, f32)>,
    /// Whether the drawer is maximized to its window-relative height.
    pub(crate) maximized: bool,
    /// Height restored when leaving the maximized state.
    pub(crate) restore_height: f32,
    /// Engine requested for the next spawned terminal.
    pub(crate) engine: TerminalEngineKind,
}

impl Default for TerminalDrawer {
    fn default() -> Self {
        Self {
            open: false,
            height: DRAWER_DEFAULT_HEIGHT,
            tabs: Vec::new(),
            active: 0,
            promoted: None,
            promoted_pane: None,
            subscriptions: Vec::new(),
            drag: None,
            maximized: false,
            restore_height: DRAWER_DEFAULT_HEIGHT,
            engine: TerminalEngineKind::Auto,
        }
    }
}

impl TerminalDrawer {
    /// Toggle between the window-relative maximum height and the previous height.
    pub(crate) fn toggle_maximized(&mut self, window_height: f32) {
        if self.maximized {
            self.height = self.restore_height.clamp(DRAWER_MIN_HEIGHT, max_height(window_height));
            self.maximized = false;
        } else {
            self.restore_height = self.height;
            self.height = max_height(window_height);
            self.maximized = true;
        }
    }

    /// True when the view is currently visible either in the drawer or a pane.
    pub(crate) fn is_visible(&self, view: &Entity<TerminalView>) -> bool {
        self.promoted.as_ref() == Some(view) || (self.open && self.tabs.get(self.active) == Some(view))
    }

    /// Insert a terminal tab and make it active.
    pub(crate) fn insert(&mut self, view: Entity<TerminalView>) {
        self.tabs.retain(|existing| existing != &view);
        self.tabs.push(view);
        self.active = self.tabs.len().saturating_sub(1);
        self.open = true;
    }

    /// Remove a view from the drawer, keeping the active index in range.
    pub(crate) fn remove(&mut self, view: &Entity<TerminalView>) {
        self.tabs.retain(|existing| existing != view);
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
    }

    /// Move a live terminal from the drawer into a workspace pane without respawning it,
    /// returning a previously promoted view that moves back to the drawer.
    pub(crate) fn promote(
        &mut self,
        view: Entity<TerminalView>,
        pane: usize,
    ) -> Option<Entity<TerminalView>> {
        self.remove(&view);
        let previous = self.promoted.replace(view);
        if let Some(previous) = previous.as_ref() {
            self.tabs.push(previous.clone());
            self.active = self.tabs.len().saturating_sub(1);
        }
        self.promoted_pane = Some(pane);
        self.open = !self.tabs.is_empty();
        if self.tabs.is_empty() {
            self.active = 0;
        }
        previous
    }

    /// Move a promoted terminal back into the drawer.
    pub(crate) fn move_to_drawer(&mut self, view: Entity<TerminalView>) -> bool {
        if self.promoted.as_ref() != Some(&view) {
            return false;
        }
        self.promoted = None;
        self.promoted_pane = None;
        self.insert(view);
        true
    }

    /// Remove a closed terminal wherever it lives.
    pub(crate) fn close(&mut self, view: &Entity<TerminalView>) {
        self.remove(view);
        if self.promoted.as_ref() == Some(view) {
            self.promoted = None;
            self.promoted_pane = None;
        }
        if self.tabs.is_empty() && self.promoted.is_none() {
            self.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// # Panics
    #[test]
    fn drawer_resize_clamps_and_tracks_drag_direction() {
        assert_eq!(resize_drawer_height(320., 500., 480., 1000.), 340.);
        assert_eq!(resize_drawer_height(320., 500., 520., 1000.), 300.);
        assert_eq!(resize_drawer_height(120., 500., 900., 1000.), DRAWER_MIN_HEIGHT);
        assert_eq!(resize_drawer_height(480., 500., 0., 1000.), 850.);
        assert_eq!(max_height(1000.), 850.);
        assert_eq!(max_height(500.), 420.);
        assert_eq!(max_height(400.), 320.);
        assert_eq!(DRAWER_DEFAULT_HEIGHT, 320.);
        assert_eq!(NEW_TERMINAL_LABEL, "New Terminal");
        assert_eq!(PROMOTE_LABEL, "Promote to Pane");
        assert_eq!(MOVE_TO_DRAWER_LABEL, "Move to Drawer");
    }

    /// # Panics
    #[test]
    fn maximize_toggles_between_window_height_and_restore_height() {
        let mut drawer = TerminalDrawer { height: 360., ..TerminalDrawer::default() };
        drawer.toggle_maximized(1000.);
        assert!(drawer.maximized);
        assert_eq!(drawer.height, 850.);
        drawer.toggle_maximized(1000.);
        assert!(!drawer.maximized);
        assert_eq!(drawer.height, 360.);
        drawer.height = 700.;
        drawer.toggle_maximized(800.);
        assert_eq!(drawer.height, 680.);
        drawer.toggle_maximized(800.);
        assert_eq!(drawer.height, 680.);
    }
}

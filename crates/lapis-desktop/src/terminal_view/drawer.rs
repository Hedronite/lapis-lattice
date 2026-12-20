//! Bottom terminal drawer state: tabs, promotion slot and drag-resize geometry.
use crate::g2terminal::TerminalView;
use crate::services::TerminalEngineKind;
use gpui_kit::{Entity, Subscription};

/// Shortest expanded drawer height in pixels.
pub(crate) const DRAWER_MIN_HEIGHT: f32 = 120.0;
/// Tallest expanded drawer height in pixels.
pub(crate) const DRAWER_MAX_HEIGHT: f32 = 480.0;
/// Initial expanded drawer height in pixels.
pub(crate) const DRAWER_DEFAULT_HEIGHT: f32 = 220.0;
/// Label for the drawer's new-tab button.
pub(crate) const NEW_TERMINAL_LABEL: &str = "New Terminal";
/// Label for promoting a live terminal into a workspace pane.
pub(crate) const PROMOTE_LABEL: &str = "Promote to Pane";
/// Label for moving a promoted terminal back into the drawer.
pub(crate) const MOVE_TO_DRAWER_LABEL: &str = "Move to Drawer";

/// Compute the drawer height after dragging its top edge.
pub(crate) fn resize_drawer_height(start_height: f32, start_y: f32, current_y: f32) -> f32 {
    let height = start_height + (start_y - current_y);
    height.clamp(DRAWER_MIN_HEIGHT, DRAWER_MAX_HEIGHT)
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
            engine: TerminalEngineKind::Auto,
        }
    }
}

impl TerminalDrawer {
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
        assert_eq!(resize_drawer_height(220., 500., 480.), 240.);
        assert_eq!(resize_drawer_height(220., 500., 520.), 200.);
        assert_eq!(resize_drawer_height(120., 500., 900.), DRAWER_MIN_HEIGHT);
        assert_eq!(resize_drawer_height(480., 500., 0.), DRAWER_MAX_HEIGHT);
        assert_eq!(DRAWER_DEFAULT_HEIGHT, 220.);
        assert_eq!(NEW_TERMINAL_LABEL, "New Terminal");
        assert_eq!(PROMOTE_LABEL, "Promote to Pane");
        assert_eq!(MOVE_TO_DRAWER_LABEL, "Move to Drawer");
    }
}

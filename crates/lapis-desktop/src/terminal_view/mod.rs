//! GPUI terminal view: state, session lifecycle, input routing and texture cache.
mod label;
mod pointer;
mod ui;

pub(crate) mod canvas;
pub(crate) mod drawer;
pub(crate) mod input;

pub(crate) use label::{cell_at, engine_label, mux_label, muxed, next_engine, osc_pill, preset_label};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::services::{
    ImageFrame, NuInstallResult, TerminalCaps, TerminalEngineKind, TerminalGraphic, TerminalId,
    TerminalLaunchPreset, TerminalModes, TerminalSnapshot, TerminalSpawnRequest, WorkspaceServices,
};
use canvas::{TerminalGeometry, TerminalSelection};
use gpui_kit::{App, Context, EventEmitter, FocusHandle, KeyDownEvent, RenderImage, Subscription, Window};
use input::MouseButton as TerminalMouseButton;

/// Cached Kitty graphics textures keyed by `(image_id, generation)`.
pub(crate) type ImageCache = BTreeMap<(u32, u64), Arc<RenderImage>>;

/// Events emitted by a terminal view to its workspace host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TerminalEvent {
    /// Close the terminal and release its session.
    Close,
    /// Promote the live entity into a workspace pane.
    Promote,
    /// Move a promoted terminal back into the drawer.
    MoveToDrawer,
    /// Retry spawn after a failure.
    Retry,
}

/// Where a live terminal view is currently mounted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TerminalLocation {
    /// Hosted in the bottom drawer.
    #[default]
    Drawer,
    /// Promoted into a workspace pane.
    Pane,
}

/// Explicit lazy Nushell install UI state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum InstallState {
    /// No install requested yet.
    #[default]
    Idle,
    /// Explicit install is in flight.
    Installing,
    /// Install finished and reported its version.
    Installed(NuInstallResult),
    /// Install failed with an actionable error.
    Failed(String),
}

/// Stateful terminal view backed by one PTY session.
pub(crate) struct TerminalView {
    pub(crate) services: Arc<dyn WorkspaceServices>,
    pub(crate) request: TerminalSpawnRequest,
    pub(crate) id: Option<TerminalId>,
    pub(crate) snapshot: Option<Arc<TerminalSnapshot>>,
    pub(crate) caps: Option<TerminalCaps>,
    pub(crate) error: Option<String>,
    pub(crate) install: InstallState,
    pub(crate) location: TerminalLocation,
    pub(crate) visible: bool,
    pub(crate) geometry: TerminalGeometry,
    pub(crate) selection: Option<TerminalSelection>,
    pub(crate) images: ImageCache,
    pub(crate) key: u64,
    pub(crate) spawning: bool,
    pub(crate) pressed: Option<TerminalMouseButton>,
    pub(crate) scroll_offset: usize,
    pub(crate) canvas_origin: (f32, f32),
    pub(crate) poll_epoch: u64,
    focus: FocusHandle,
    _focus: Vec<Subscription>,
}

static NEXT_KEY: AtomicU64 = AtomicU64::new(1);

impl TerminalView {
    /// Construct a view without spawning until [`Self::start`] is called.
    pub(crate) fn new(
        services: Arc<dyn WorkspaceServices>,
        mut request: TerminalSpawnRequest,
        location: TerminalLocation,
        visible: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let (cell_w_px, cell_h_px) = canvas::measure_cell(window);
        request.cell_width_px = cell_w_px;
        request.cell_height_px = cell_h_px;
        let geometry = TerminalGeometry::bounded(
            request.cols,
            request.rows,
            request.cell_width_px,
            request.cell_height_px,
        );
        let focus = cx.focus_handle();
        let focus_in = cx.on_focus_in(&focus, window, |this, _, _| this.report_focus(true));
        let focus_out = cx.on_blur(&focus, window, |this, _, _| this.report_focus(false));
        cx.on_release(|this, cx| {
            this.visible = false;
            this.poll_epoch = this.poll_epoch.saturating_add(1);
            drop_images(&mut this.images, None, cx);
        })
        .detach();
        Self {
            services,
            request,
            id: None,
            snapshot: None,
            caps: None,
            error: None,
            install: InstallState::Idle,
            location,
            visible,
            geometry,
            selection: None,
            images: ImageCache::new(),
            key: NEXT_KEY.fetch_add(1, Ordering::Relaxed),
            spawning: false,
            pressed: None,
            scroll_offset: 0,
            canvas_origin: (0.0, 0.0),
            poll_epoch: 0,
            focus,
            _focus: vec![focus_in, focus_out],
        }
    }

    /// Move keyboard focus to this terminal's view.
    pub(crate) fn focus_here(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.focus.focus(window, cx);
    }

    /// True when this terminal view currently owns keyboard focus.
    pub(crate) fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// Start the blocking spawn on the background executor.
    pub(crate) fn start(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.start_spawn(window, cx);
    }

    fn start_spawn(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.spawning {
            return;
        }
        self.spawning = true;
        self.error = None;
        self.id = None;
        self.snapshot = None;
        self.poll_epoch = self.poll_epoch.saturating_add(1);
        let services = Arc::clone(&self.services);
        let request = self.request.clone();
        let task = cx.background_executor().spawn(async move {
            let spawned = services.terminal_spawn(&request);
            let caps = if spawned.is_ok() { services.terminal_caps().ok() } else { None };
            (spawned, caps)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (spawned, caps) = task.await;
            drop(this.update_in(cx, |view, window, cx| {
                view.spawning = false;
                match spawned {
                    Ok(id) => {
                        view.id = Some(id);
                        view.caps = caps;
                        view.start_polling(window, cx);
                    }
                    Err(error) => view.error = Some(error),
                }
                cx.notify();
            }));
        })
        .detach();
        cx.notify();
    }

    fn start_polling(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(id) = self.id else { return };
        if !self.visible {
            return;
        }
        self.poll_epoch = self.poll_epoch.saturating_add(1);
        let epoch = self.poll_epoch;
        let services = Arc::clone(&self.services);
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let live = this.read_with(cx, |view, _| view.is_live(id, epoch)).unwrap_or(false);
                if !live {
                    break;
                }
                let service = Arc::clone(&services);
                let snapshot =
                    cx.background_executor().spawn(async move { service.terminal_snapshot(id) }).await;
                let keep = this
                    .update_in(cx, |view, window, cx| view.poll_update(id, epoch, snapshot, window, cx))
                    .unwrap_or(false);
                if !keep {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(40)).await;
            }
        })
        .detach();
    }

    pub(crate) fn is_live(&self, id: TerminalId, epoch: u64) -> bool {
        self.visible && self.id == Some(id) && self.poll_epoch == epoch
    }

    fn poll_update(
        &mut self,
        id: TerminalId,
        epoch: u64,
        result: Result<TerminalSnapshot, String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        if !self.is_live(id, epoch) {
            return false;
        }
        match result {
            Ok(snapshot) => self.apply_snapshot(snapshot, window, cx),
            Err(error) => self.error = Some(error),
        }
        cx.notify();
        true
    }

    fn apply_snapshot(
        &mut self,
        snapshot: TerminalSnapshot,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.error = None;
        let snapshot = Arc::new(snapshot);
        self.snapshot = Some(Arc::clone(&snapshot));
        self.sync_images(&snapshot, window, cx);
    }

    fn sync_images(&mut self, snapshot: &TerminalSnapshot, window: &mut Window, cx: &mut Context<'_, Self>) {
        let wanted: BTreeSet<(u32, u64)> =
            snapshot.graphics.iter().map(|g| (g.image_id, g.generation)).collect();
        let stale: Vec<(u32, u64)> =
            self.images.keys().filter(|key| !wanted.contains(key)).copied().collect();
        for key in stale {
            drop_key(&mut self.images, key, Some(window), cx);
        }
        for graphic in &snapshot.graphics {
            self.ensure_graphic(graphic, window, cx);
        }
    }

    fn ensure_graphic(&mut self, graphic: &TerminalGraphic, window: &mut Window, cx: &mut Context<'_, Self>) {
        let key = (graphic.image_id, graphic.generation);
        if self.images.contains_key(&key) {
            return;
        }
        let older: Vec<(u32, u64)> =
            self.images.keys().filter(|(id, _)| *id == graphic.image_id).copied().collect();
        for old in older {
            drop_key(&mut self.images, old, Some(window), cx);
        }
        if let Some(image) = image_from_graphic(graphic) {
            self.images.insert(key, Arc::new(image));
        }
    }

    /// Update visibility, starting polling only when visible and dropping textures on hide.
    pub(crate) fn set_visible(&mut self, visible: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.visible = visible;
        if visible {
            if self.id.is_some() {
                self.start_polling(window, cx);
            }
        } else {
            self.poll_epoch = self.poll_epoch.saturating_add(1);
            drop_images(&mut self.images, Some(window), cx);
            self.selection = None;
            self.pressed = None;
        }
        cx.notify();
    }

    /// Set the view location and refresh the promote/drawer controls.
    pub(crate) fn set_location(&mut self, location: TerminalLocation, cx: &mut Context<'_, Self>) {
        self.location = location;
        cx.notify();
    }

    fn close_session(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(id) = self.id.take() else { return };
        let service = Arc::clone(&self.services);
        let task = cx.background_executor().spawn(async move { service.terminal_close(id) });
        cx.spawn_in(window, async move |_this, _cx| {
            let _close = task.await;
        })
        .detach();
    }

    /// Close the PTY session and release cached textures.
    pub(crate) fn shutdown(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.visible = false;
        self.poll_epoch = self.poll_epoch.saturating_add(1);
        drop_images(&mut self.images, Some(window), cx);
        self.close_session(window, cx);
        self.selection = None;
        self.pressed = None;
        cx.notify();
    }

    /// Switch engine and restart the session on the same view entity.
    pub(crate) fn switch_engine(
        &mut self,
        engine: TerminalEngineKind,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.request.engine == engine {
            return;
        }
        drop_images(&mut self.images, Some(window), cx);
        self.close_session(window, cx);
        self.request.engine = engine;
        self.snapshot = None;
        self.caps = None;
        self.install = InstallState::Idle;
        self.start_spawn(window, cx);
    }

    /// Cycle the engine pill in Auto -> Ghostty -> Alacritty order.
    pub(crate) fn cycle_engine(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.switch_engine(next_engine(self.request.engine), window, cx);
    }

    /// Retry spawning after a failure.
    pub(crate) fn retry(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.start_spawn(window, cx);
    }

    pub(crate) fn needs_nu_install(&self) -> bool {
        if matches!(self.install, InstallState::Installed(_)) {
            return false;
        }
        self.request.preset == TerminalLaunchPreset::Nushell
            || self
                .error
                .as_deref()
                .is_some_and(|error| error.contains("install-nu") || error.contains("nu was not found"))
    }

    /// Human label for the lazy Nu install button, or `None` when hidden.
    pub(crate) fn install_label(&self) -> Option<String> {
        match &self.install {
            InstallState::Installing => Some("Installing Nushell 0.118.0…".into()),
            InstallState::Installed(result) => Some(format!("Installed Nushell {}", result.version)),
            InstallState::Failed(error) => Some(format!("Install failed: {error}")),
            InstallState::Idle => self.needs_nu_install().then_some("Install Nushell 0.118.0 (MIT)".into()),
        }
    }

    /// Explicitly install pinned Nushell through the background service.
    pub(crate) fn install_nu(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if matches!(self.install, InstallState::Installing | InstallState::Installed(_)) {
            return;
        }
        self.install = InstallState::Installing;
        let services = Arc::clone(&self.services);
        let task = cx.background_executor().spawn(async move { services.terminal_install_nu() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            drop(this.update_in(cx, |view, window, cx| {
                view.install = match result {
                    Ok(result) => {
                        let state = InstallState::Installed(result);
                        view.start_spawn(window, cx);
                        state
                    }
                    Err(error) => InstallState::Failed(error),
                };
                cx.notify();
            }));
        })
        .detach();
        cx.notify();
    }

    /// Emit a view action to the workspace host.
    pub(crate) fn emit_event(&mut self, event: TerminalEvent, cx: &mut Context<'_, Self>) {
        cx.emit(event);
    }

    fn modes(&self) -> TerminalModes {
        self.snapshot.as_ref().map(|s| s.modes).unwrap_or_default()
    }

    fn send_bytes(&mut self, bytes: &[u8]) {
        let Some(id) = self.id else { return };
        let _write = self.services.terminal_write(id, bytes);
    }

    /// Send one key to the PTY using the current terminal modes.
    pub(crate) fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if clipboard_shortcut(key, modifiers) {
            if key == "c" {
                self.copy_selection(cx);
            } else {
                self.paste_clipboard(cx);
            }
            cx.stop_propagation();
            return;
        }
        let mut bytes = Vec::new();
        input::encode_key(key, event.keystroke.key_char.as_deref(), modifiers, &self.modes(), &mut bytes);
        if !bytes.is_empty() {
            self.send_bytes(&bytes);
        }
        cx.stop_propagation();
    }

    /// Copy the current cell selection to the clipboard.
    pub(crate) fn copy_selection(&mut self, cx: &mut Context<'_, Self>) {
        let Some(snapshot) = &self.snapshot else { return };
        let Some(selection) = self.selection else { return };
        let text = input::copy_selection(snapshot, selection.start, selection.end);
        if !text.is_empty() {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
        }
    }

    /// Paste clipboard text using bracketed-paste mode when negotiated.
    pub(crate) fn paste_clipboard(&mut self, cx: &mut Context<'_, Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else { return };
        let mut bytes = Vec::new();
        input::append_paste(&text, &self.modes(), &mut bytes);
        self.send_bytes(&bytes);
    }

    /// Emit focus-in/focus-out reports when the child enabled focus reporting.
    pub(crate) fn report_focus(&mut self, focused: bool) {
        let mut bytes = Vec::new();
        if let Some(snapshot) = self.snapshot.as_ref() {
            input::append_focus(focused, &snapshot.modes, &mut bytes);
        }
        if !bytes.is_empty() {
            self.send_bytes(&bytes);
        }
    }
}

fn expected_bytes(width: u32, height: u32) -> Option<usize> {
    usize::try_from(width).ok()?.checked_mul(usize::try_from(height).ok()?)?.checked_mul(4)
}

pub(crate) fn graphic_frame(graphic: &TerminalGraphic) -> Option<ImageFrame> {
    let expected = expected_bytes(graphic.width, graphic.height)?;
    if graphic.width == 0 || graphic.height == 0 || graphic.bgra.len() != expected {
        return None;
    }
    Some(ImageFrame {
        width: graphic.width,
        height: graphic.height,
        delay_ms: 100,
        bgra: graphic.bgra.clone(),
    })
}

fn image_from_graphic(graphic: &TerminalGraphic) -> Option<RenderImage> {
    crate::image_viewer::frames::render_image(vec![graphic_frame(graphic)?]).ok()
}

fn drop_key(images: &mut ImageCache, key: (u32, u64), window: Option<&mut Window>, cx: &mut App) {
    if let Some(image) = images.remove(&key) {
        cx.drop_image(image, window);
    }
}

fn drop_images(images: &mut ImageCache, mut window: Option<&mut Window>, cx: &mut App) {
    for (_, image) in std::mem::take(images) {
        cx.drop_image(image, window.as_deref_mut());
    }
}

fn clipboard_shortcut(key: &str, modifiers: gpui_kit::Modifiers) -> bool {
    let leader = modifiers.platform || (modifiers.control && modifiers.shift);
    leader && matches!(key, "c" | "v")
}

impl EventEmitter<TerminalEvent> for TerminalView {}

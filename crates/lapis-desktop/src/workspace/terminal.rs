//! Workspace integration for the terminal drawer, pane promotion and palette actions.
use super::Workspace;
use crate::g2terminal::TerminalEvent;
use crate::g2terminal::TerminalLocation;
use crate::g2terminal::TerminalView;
use crate::g2terminal::drawer::{TerminalDrawer, max_height, resize_drawer_height};
use crate::g2terminal::{engine_label, muxed, next_engine, osc_pill};
use crate::services::{TerminalEngineKind, TerminalLaunchPreset, TerminalMuxKind, TerminalSpawnRequest};
use crate::terminal_shortcut::{GlobalShortcut, global_shortcut};
use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, Role, StatefulInteractiveElement, Styled, TestSupportExt, Window, div, px,
};
use gpui_omarchy::{ActiveTheme, IconName, Theme, icon};
use std::sync::Arc;

mod commands;
pub(super) use commands::action_entries;

impl Workspace {
    pub(super) fn run_command_entry(
        &mut self,
        entry: &super::menu::Entry,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        commands::run_entry(self, entry, window, cx);
    }

    fn terminal_request(&self, preset: TerminalLaunchPreset, mux: TerminalMuxKind) -> TerminalSpawnRequest {
        TerminalSpawnRequest {
            vault_root: self.vault_root.to_string_lossy().into_owned(),
            preset,
            engine: self.terminal.engine,
            mux,
            ..TerminalSpawnRequest::default()
        }
    }

    fn spawn_terminal(
        &mut self,
        request: TerminalSpawnRequest,
        location: TerminalLocation,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Entity<TerminalView> {
        let services = Arc::clone(&self.services);
        let view = cx.new(|cx| {
            let mut view = TerminalView::new(services, request, location, true, window, cx);
            view.start(window, cx);
            view
        });
        let subscription =
            cx.subscribe_in(&view, &*window, |this, view, event: &TerminalEvent, window, cx| {
                this.on_terminal_event(view, *event, window, cx);
            });
        self.terminal.subscriptions.push(subscription);
        view
    }

    pub(super) fn launch_terminal(
        &mut self,
        preset: TerminalLaunchPreset,
        mux: TerminalMuxKind,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let request = self.terminal_request(preset, mux);
        let view = self.spawn_terminal(request, TerminalLocation::Drawer, window, cx);
        self.terminal.insert(view.clone());
        self.sync_terminal_visibility(window, cx);
        view.update(cx, |view, cx| view.focus_here(window, cx));
        cx.notify();
    }

    pub(super) fn toggle_terminal_drawer(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.terminal.open = !self.terminal.open;
        if self.terminal.open && self.terminal.tabs.is_empty() {
            self.launch_terminal(TerminalLaunchPreset::DefaultShell, TerminalMuxKind::Herdr, window, cx);
            return;
        }
        self.sync_terminal_visibility(window, cx);
        if self.terminal.open {
            self.focus_active_terminal(window, cx);
        }
        cx.notify();
    }

    fn active_terminal(&self) -> Option<Entity<TerminalView>> {
        if self.terminal.open
            && let Some(view) = self.terminal.tabs.get(self.terminal.active)
        {
            return Some(view.clone());
        }
        self.terminal.promoted.clone()
    }

    fn is_terminal_focused(&self, window: &Window, cx: &mut Context<'_, Self>) -> bool {
        let drawer = self.terminal.open.then(|| self.terminal.tabs.get(self.terminal.active)).flatten();
        drawer.into_iter().chain(self.terminal.promoted.as_ref()).any(|view| view.read(cx).is_focused(window))
    }

    pub(super) fn focus_active_terminal(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(view) = self.active_terminal() {
            view.update(cx, |view, cx| view.focus_here(window, cx));
        }
    }

    fn terminal_global_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let modifiers = event.keystroke.modifiers;
        let Some(shortcut) =
            global_shortcut(event.keystroke.key.as_str(), modifiers.platform, modifiers.control)
        else {
            return false;
        };
        self.run_global_shortcut(shortcut, window, cx);
        true
    }

    fn run_global_shortcut(
        &mut self,
        shortcut: GlobalShortcut,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match shortcut {
            GlobalShortcut::ToggleDrawer => self.toggle_terminal_drawer(window, cx),
            GlobalShortcut::Palette => self.open_palette(window, cx),
            GlobalShortcut::Commands => self.open_menu(super::menu::Kind::Commands, window, cx),
            GlobalShortcut::Quit => self.quit_shortcut(cx),
        }
    }

    fn quit_shortcut(&mut self, cx: &mut Context<'_, Self>) {
        if self.may_close(cx) {
            cx.quit();
        }
    }

    /// Route key events so a focused terminal receives every key except explicit global shortcuts.
    pub(super) fn dispatch_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.is_terminal_focused(window, cx) {
            if self.terminal_global_shortcut(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        self.key(event, window, cx);
    }

    pub(super) fn root_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.terminal.drag.is_some() {
            let window_height = f32::from(window.viewport_size().height);
            self.drawer_drag_move(f32::from(event.position.y), window_height);
            cx.notify();
        }
    }

    pub(super) fn root_mouse_up(&mut self, cx: &mut Context<'_, Self>) {
        if self.terminal.drag.is_some() {
            self.drawer_drag_end();
            cx.notify();
        }
    }

    pub(super) fn sync_terminal_visibility(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let views: Vec<Entity<TerminalView>> =
            self.terminal.tabs.iter().cloned().chain(self.terminal.promoted.iter().cloned()).collect();
        for view in views {
            let visible = self.terminal.is_visible(&view);
            view.update(cx, |view, cx| view.set_visible(visible, window, cx));
        }
    }

    fn on_terminal_event(
        &mut self,
        view: &Entity<TerminalView>,
        event: TerminalEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match event {
            TerminalEvent::Close => self.close_terminal(view, window, cx),
            TerminalEvent::MoveToDrawer => self.move_terminal_to_drawer(view, window, cx),
            TerminalEvent::Retry => self.sync_terminal_visibility(window, cx),
        }
    }

    fn close_terminal(
        &mut self,
        view: &Entity<TerminalView>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.terminal.close(view);
        view.update(cx, |view, cx| view.shutdown(window, cx));
        self.sync_terminal_visibility(window, cx);
        cx.notify();
    }

    fn promote_terminal(
        &mut self,
        view: &Entity<TerminalView>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let pane = self.panes.focused.min(self.panes.paths.len().saturating_sub(1));
        if let Some(previous) = self.terminal.promote(view.clone(), pane) {
            previous.update(cx, |view, cx| view.set_location(TerminalLocation::Drawer, cx));
        }
        view.update(cx, |view, cx| {
            view.set_location(TerminalLocation::Pane, cx);
            view.focus_here(window, cx);
        });
        self.sync_terminal_visibility(window, cx);
        cx.notify();
    }

    fn move_terminal_to_drawer(
        &mut self,
        view: &Entity<TerminalView>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.terminal.move_to_drawer(view.clone()) {
            return;
        }
        view.update(cx, |view, cx| {
            view.set_location(TerminalLocation::Drawer, cx);
            view.focus_here(window, cx);
        });
        self.sync_terminal_visibility(window, cx);
        cx.notify();
    }

    fn install_nu_action(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let active = self.terminal.promoted.as_ref().or_else(|| self.terminal.tabs.get(self.terminal.active));
        let view = match active {
            Some(view) => view.clone(),
            None => {
                let request = self.terminal_request(TerminalLaunchPreset::Nushell, TerminalMuxKind::None);
                let view = self.spawn_terminal(request, TerminalLocation::Drawer, window, cx);
                self.terminal.insert(view.clone());
                self.sync_terminal_visibility(window, cx);
                view
            }
        };
        view.update(cx, |view, cx| view.install_nu(window, cx));
        cx.notify();
    }

    fn apply_terminal_engine(
        &mut self,
        engine: TerminalEngineKind,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.terminal.engine = engine;
        if let Some(view) =
            self.terminal.promoted.as_ref().or_else(|| self.terminal.tabs.get(self.terminal.active))
        {
            view.update(cx, |view, cx| view.switch_engine(engine, window, cx));
        }
        cx.notify();
    }

    pub(super) fn drawer_drag_start(&mut self, y: f32) {
        self.terminal.maximized = false;
        self.terminal.drag = Some((self.terminal.height, y));
    }

    pub(super) fn drawer_drag_move(&mut self, y: f32, window_height: f32) {
        if let Some((start_height, start_y)) = self.terminal.drag {
            self.terminal.height = resize_drawer_height(start_height, start_y, y, window_height);
        }
    }

    pub(super) fn drawer_drag_end(&mut self) {
        self.terminal.drag = None;
    }

    pub(super) fn toggle_drawer_maximize(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let window_height = f32::from(window.viewport_size().height);
        self.terminal.toggle_maximized(window_height);
        cx.notify();
    }

    pub(super) fn select_drawer_tab(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if index >= self.terminal.tabs.len() {
            return;
        }
        self.terminal.active = index;
        self.terminal.open = true;
        self.sync_terminal_visibility(window, cx);
        self.focus_active_terminal(window, cx);
        cx.notify();
    }

    pub(super) fn cycle_drawer_engine(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let next = next_engine(self.terminal.engine);
        self.apply_terminal_engine(next, window, cx);
    }

    pub(super) fn render_empty_area(&mut self, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        if let Some(view) = self.terminal.promoted.clone() {
            return div().flex_1().min_h_0().min_w_0().child(view).into_any_element();
        }
        self.render_welcome(cx).into_any_element()
    }

    pub(super) fn pane_element(
        &mut self,
        pane: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        if self.terminal.promoted_pane == Some(pane)
            && let Some(view) = self.terminal.promoted.clone()
        {
            return super::pane_view::terminal_pane(view);
        }
        self.document_view(index, window, cx)
    }

    pub(super) fn terminal_tab(&self, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        if self.terminal.promoted.is_none() {
            return div().into_any_element();
        }
        let theme = cx.omarchy().clone();
        div()
            .id("workspace-terminal-tab")
            .role(Role::Tab)
            .aria_label("Terminal")
            .aria_selected(true)
            .test_support()
            .flex()
            .gap_2()
            .items_center()
            .flex_shrink_0()
            .h_full()
            .px_3()
            .border_r_1()
            .border_color(theme.border)
            .bg(theme.background)
            .text_color(theme.bright)
            .text_sm()
            .child(icon(IconName::SquareTerminal).size(px(13.)).text_color(theme.accent))
            .child("Terminal")
            .into_any_element()
    }

    pub(super) fn terminal_nav_button(&self, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let theme = cx.omarchy().clone();
        super::chrome::icon_button(
            "toggle-terminal-drawer",
            IconName::SquareTerminal,
            "Toggle terminal drawer",
            self.terminal.open,
            true,
            &theme,
        )
        .on_click(cx.listener(|this, _, window, cx| this.toggle_terminal_drawer(window, cx)))
        .test_support()
        .into_any_element()
    }

    pub(super) fn render_terminal_drawer(
        &self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        if !self.terminal.open {
            return div().into_any_element();
        }
        let theme = cx.omarchy().clone();
        let height = self.terminal.height.min(max_height(f32::from(window.viewport_size().height)));
        div()
            .id("terminal-drawer")
            .role(Role::Group)
            .aria_label("Terminal drawer")
            .test_support()
            .flex()
            .flex_col()
            .flex_none()
            .h(px(height))
            .bg(theme.background)
            .border_t_1()
            .border_color(theme.border)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.focus_active_terminal(window, cx)),
            )
            .child(self.drawer_resize_handle(&theme, cx))
            .child(self.drawer_bar(&theme, cx))
            .child(self.drawer_body(cx))
            .into_any_element()
    }

    fn drawer_resize_handle(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        div()
            .id("terminal-drawer-resize")
            .role(Role::Button)
            .aria_label("Resize terminal drawer")
            .test_support()
            .flex()
            .items_center()
            .justify_center()
            .h(px(5.))
            .w_full()
            .cursor_pointer()
            .bg(theme.inset)
            .hover(|s| s.bg(theme.accent.opacity(0.4)))
            .child(div().w(px(36.)).h(px(1.)).bg(theme.border))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.drawer_drag_start(f32::from(event.position.y));
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    fn drawer_bar(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        div()
            .id("terminal-drawer-bar")
            .test_support()
            .flex()
            .items_center()
            .gap_2()
            .h(px(32.))
            .px_2()
            .bg(theme.inset)
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .child(self.drawer_collapse_button(theme, cx))
            .child(self.drawer_tabs(theme, cx))
            .child(div().flex_1())
            .children(self.drawer_terminal_controls(theme, cx))
            .child(self.drawer_engine_pill(theme, cx))
            .child(self.drawer_maximize_button(theme, cx))
            .child(self.drawer_new_button(theme, cx))
            .into_any_element()
    }

    fn drawer_terminal_controls(
        &self,
        theme: &Theme,
        cx: &mut Context<'_, Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        let Some(view) = self.terminal.tabs.get(self.terminal.active).cloned() else {
            return Vec::new();
        };
        let key = view.read(cx).key;
        let mut controls = Vec::new();
        let osc = {
            let view = view.read(cx);
            osc_pill(view.snapshot.as_deref(), muxed(&view.request))
        };
        if let Some(label) = osc {
            controls.push(Self::drawer_osc_pill(theme, key, label));
        }
        if let Some(label) = view.read(cx).install_label() {
            controls.push(Self::drawer_install_button(theme, key, label, cx));
        }
        controls.push(Self::drawer_promote_button(theme, key, view.clone(), cx));
        controls.push(Self::drawer_close_button(theme, key, view, cx));
        controls
    }

    fn drawer_osc_pill(theme: &Theme, key: u64, label: String) -> gpui_kit::AnyElement {
        div()
            .id(("terminal-osc-status", key))
            .aria_label(format!("Terminal status: {label}"))
            .test_support()
            .px_1p5()
            .rounded(px(4.))
            .bg(theme.accent.opacity(0.15))
            .text_color(theme.accent)
            .child(label)
            .into_any_element()
    }

    fn drawer_install_button(
        theme: &Theme,
        key: u64,
        label: String,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        div()
            .id(("terminal-install-nu", key))
            .role(Role::Button)
            .aria_label(label.clone())
            .test_support()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .h(px(22.))
            .rounded(px(5.))
            .cursor_pointer()
            .bg(theme.accent.opacity(0.16))
            .text_color(theme.accent)
            .hover(|s| s.bg(theme.accent.opacity(0.26)))
            .child(icon(IconName::ArrowDown).size(px(12.)))
            .child(label)
            .on_click(cx.listener(|this, _, window, cx| this.install_nu_action(window, cx)))
            .into_any_element()
    }

    fn drawer_promote_button(
        theme: &Theme,
        key: u64,
        view: Entity<TerminalView>,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        div()
            .id(("terminal-promote", key))
            .role(Role::Button)
            .aria_label(crate::g2terminal::drawer::PROMOTE_LABEL)
            .test_support()
            .flex()
            .items_center()
            .gap_1()
            .px_1p5()
            .h(px(22.))
            .rounded(px(5.))
            .cursor_pointer()
            .text_color(theme.secondary)
            .hover(|s| s.bg(theme.hover_fill()).text_color(theme.bright))
            .child(icon(IconName::PanelRight).size(px(12.)))
            .child(crate::g2terminal::drawer::PROMOTE_LABEL)
            .on_click(cx.listener(move |this, _, window, cx| this.promote_terminal(&view, window, cx)))
            .into_any_element()
    }

    fn drawer_close_button(
        theme: &Theme,
        key: u64,
        view: Entity<TerminalView>,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        div()
            .id(("terminal-close", key))
            .role(Role::Button)
            .aria_label("Close terminal")
            .test_support()
            .flex()
            .items_center()
            .justify_center()
            .size(px(22.))
            .rounded(px(5.))
            .cursor_pointer()
            .text_color(theme.secondary)
            .hover(|s| s.bg(theme.hover_fill()).text_color(theme.danger))
            .child(icon(IconName::Close).size(px(12.)))
            .on_click(cx.listener(move |this, _, window, cx| this.close_terminal(&view, window, cx)))
            .into_any_element()
    }

    fn drawer_maximize_button(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let (label, aria) = if self.terminal.maximized {
            ("Restore", "Restore terminal drawer")
        } else {
            ("Maximize", "Maximize terminal drawer")
        };
        div()
            .id("terminal-drawer-maximize")
            .role(Role::Button)
            .aria_label(aria)
            .test_support()
            .flex()
            .items_center()
            .px_1p5()
            .h(px(22.))
            .rounded(px(5.))
            .cursor_pointer()
            .border_1()
            .border_color(theme.border)
            .text_color(theme.foreground)
            .hover(|s| s.bg(theme.hover_fill()))
            .child(label)
            .on_click(cx.listener(|this, _, window, cx| this.toggle_drawer_maximize(window, cx)))
            .into_any_element()
    }

    fn drawer_collapse_button(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        div()
            .id("terminal-drawer-collapse")
            .role(Role::Button)
            .aria_label("Collapse terminal drawer")
            .test_support()
            .flex()
            .items_center()
            .gap_1()
            .px_1p5()
            .h(px(22.))
            .rounded(px(5.))
            .cursor_pointer()
            .text_color(theme.secondary)
            .hover(|s| s.bg(theme.hover_fill()).text_color(theme.bright))
            .child(icon(IconName::ChevronDown).size(px(11.)))
            .child("Collapse")
            .on_click(cx.listener(|this, _, window, cx| this.toggle_terminal_drawer(window, cx)))
            .into_any_element()
    }

    fn drawer_new_button(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        div()
            .id("terminal-drawer-new")
            .role(Role::Button)
            .aria_label(crate::g2terminal::drawer::NEW_TERMINAL_LABEL)
            .test_support()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .h(px(22.))
            .rounded(px(5.))
            .cursor_pointer()
            .bg(theme.accent.opacity(0.16))
            .text_color(theme.accent)
            .hover(|s| s.bg(theme.accent.opacity(0.26)))
            .child(icon(IconName::Plus).size(px(11.)))
            .child(crate::g2terminal::drawer::NEW_TERMINAL_LABEL)
            .on_click(cx.listener(|this, _, window, cx| {
                this.launch_terminal(TerminalLaunchPreset::DefaultShell, TerminalMuxKind::Herdr, window, cx);
            }))
            .into_any_element()
    }

    fn drawer_engine_pill(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let label = engine_label(self.terminal.engine);
        div()
            .id("terminal-drawer-engine")
            .role(Role::Button)
            .aria_label(format!("Drawer engine: {label}"))
            .test_support()
            .flex()
            .items_center()
            .gap_1()
            .px_1p5()
            .h(px(22.))
            .rounded(px(5.))
            .cursor_pointer()
            .border_1()
            .border_color(theme.border)
            .text_color(theme.foreground)
            .hover(|s| s.bg(theme.hover_fill()))
            .child(icon(IconName::Cpu).size(px(11.)).text_color(theme.accent))
            .child(label)
            .on_click(cx.listener(|this, _, window, cx| this.cycle_drawer_engine(window, cx)))
            .into_any_element()
    }

    fn drawer_tabs(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let mut strip =
            div().id("terminal-drawer-tabs").role(Role::TabList).test_support().flex().items_center().gap_1();
        for index in 0..self.terminal.tabs.len() {
            let selected = index == self.terminal.active;
            let label = format!("Terminal {}", index + 1);
            let tab = div()
                .id(("terminal-drawer-tab", index))
                .role(Role::Tab)
                .aria_label(label.clone())
                .aria_selected(selected)
                .test_support()
                .px_2()
                .h(px(22.))
                .flex()
                .items_center()
                .rounded(px(5.))
                .cursor_pointer()
                .child(label);
            let styled = if selected {
                tab.bg(theme.surface).text_color(theme.bright)
            } else {
                tab.text_color(theme.secondary).hover(|s| s.text_color(theme.foreground))
            };
            strip = strip.child(styled.on_click(cx.listener(move |this, _, window, cx| {
                this.select_drawer_tab(index, window, cx);
            })));
        }
        strip.into_any_element()
    }

    fn drawer_body(&self, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let Some(view) = self.terminal.tabs.get(self.terminal.active).cloned() else {
            let theme = cx.omarchy().clone();
            return div()
                .id("terminal-drawer-empty")
                .test_support()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.secondary)
                .child("No terminal open")
                .into_any_element();
        };
        div().id("terminal-drawer-body").test_support().flex_1().min_h_0().child(view).into_any_element()
    }
}

/// Drawer state stored on the workspace.
pub(super) type WorkspaceTerminal = TerminalDrawer;

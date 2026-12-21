//! Terminal view rendering: toolbar pills, error card and batched canvas host.
use super::canvas::{CanvasStyle, TerminalPaint, paint_terminal};
use super::{
    TerminalEvent, TerminalLocation, TerminalView, drawer, engine_label, mux_label, muxed, osc_pill,
    preset_label,
};
use crate::services::TerminalEngineKind;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window, canvas, div, px,
};
use gpui_omarchy::{ActiveTheme, IconName, Theme, icon};

impl TerminalView {
    fn active_engine(&self) -> TerminalEngineKind {
        self.snapshot.as_ref().map(|s| s.engine).unwrap_or(self.request.engine)
    }

    fn engine_pill(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let active = self.active_engine();
        div()
            .id(("terminal-engine-pill", self.key))
            .role(Role::Button)
            .aria_label(format!("Terminal engine: {}", engine_label(active)))
            .test_support()
            .flex()
            .items_center()
            .gap_1()
            .h(px(24.))
            .px_2()
            .rounded(px(6.))
            .border_1()
            .border_color(theme.border)
            .cursor_pointer()
            .text_xs()
            .text_color(theme.foreground)
            .hover(|s| s.bg(theme.hover_fill()))
            .child(icon(IconName::Cpu).size(px(12.)).text_color(theme.accent))
            .child(engine_label(active))
            .on_click(cx.listener(|this, _, window, cx| this.cycle_engine(window, cx)))
            .into_any_element()
    }

    fn osc_element(&self, theme: &Theme) -> Option<gpui_kit::AnyElement> {
        let label = osc_pill(self.snapshot.as_deref(), muxed(&self.request))?;
        Some(
            div()
                .id(("terminal-osc-status", self.key))
                .aria_label(format!("Terminal status: {label}"))
                .test_support()
                .px_1p5()
                .rounded(px(4.))
                .bg(theme.accent.opacity(0.15))
                .text_color(theme.accent)
                .child(label)
                .into_any_element(),
        )
    }

    fn install_button(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> Option<gpui_kit::AnyElement> {
        let label = self.install_label()?;
        Some(
            div()
                .id(("terminal-install-nu", self.key))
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
                .on_click(cx.listener(|this, _, window, cx| this.install_nu(window, cx)))
                .into_any_element(),
        )
    }

    fn promote_button(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let (action, label, glyph) = match self.location {
            TerminalLocation::Drawer => (TerminalEvent::Promote, drawer::PROMOTE_LABEL, IconName::PanelRight),
            TerminalLocation::Pane => {
                (TerminalEvent::MoveToDrawer, drawer::MOVE_TO_DRAWER_LABEL, IconName::PanelBottom)
            }
        };
        div()
            .id(("terminal-promote", self.key))
            .role(Role::Button)
            .aria_label(label)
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
            .child(icon(glyph).size(px(12.)))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| this.emit_event(action, cx)))
            .into_any_element()
    }

    fn close_button(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        div()
            .id(("terminal-close", self.key))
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
            .on_click(cx.listener(|this, _, _, cx| this.emit_event(TerminalEvent::Close, cx)))
            .into_any_element()
    }

    fn render_controls(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let mut row =
            div()
                .id("terminal-toolbar")
                .test_support()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .h(px(32.))
                .px_2()
                .bg(theme.inset)
                .border_b_1()
                .border_color(theme.border)
                .text_xs()
                .child(icon(IconName::SquareTerminal).size(px(13.)).text_color(theme.accent))
                .child(self.engine_pill(theme, cx))
                .child(div().id(("terminal-launch-badge", self.key)).text_color(theme.secondary).child(
                    format!("{} · {}", preset_label(self.request.preset), mux_label(self.request.mux)),
                ));
        if let Some(pill) = self.osc_element(theme) {
            row = row.child(pill);
        }
        row = row.child(div().flex_1());
        if let Some(button) = self.install_button(theme, cx) {
            row = row.child(button);
        }
        row.child(self.promote_button(theme, cx)).child(self.close_button(theme, cx)).into_any_element()
    }

    fn render_error(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let Some(error) = &self.error else { return div().into_any_element() };
        div()
            .id(("terminal-error-card", self.key))
            .role(Role::Alert)
            .aria_label(error.clone())
            .test_support()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .bg(theme.danger.opacity(0.12))
            .text_color(theme.danger)
            .child(icon(IconName::TriangleAlert).size(px(14.)))
            .child(div().flex_1().child(error.clone()))
            .child(
                div()
                    .id(("terminal-retry", self.key))
                    .role(Role::Button)
                    .aria_label("Retry terminal")
                    .test_support()
                    .px_2()
                    .py_1()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(theme.danger)
                    .child("Retry")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.retry(window, cx);
                        this.emit_event(TerminalEvent::Retry, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_starting(&self, theme: &Theme) -> gpui_kit::AnyElement {
        div()
            .id(("terminal-starting", self.key))
            .test_support()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_color(theme.secondary)
            .child("Starting terminal…")
            .into_any_element()
    }

    fn render_canvas(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let Some(snapshot) = self.snapshot.clone() else {
            return self.render_starting(theme);
        };
        let monitor = cx.entity();
        let geometry = self.geometry;
        let selection = self.selection;
        let images = self.images.clone();
        let theme_canvas = theme.clone();
        div()
            .id(("terminal-canvas-host", self.key))
            .test_support()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        monitor.update(cx, |view, cx| view.update_bounds(bounds, window, cx));
                    },
                    move |bounds, (), window, _| {
                        paint_terminal(
                            window,
                            &TerminalPaint {
                                bounds,
                                snapshot: &snapshot,
                                geometry,
                                style: CanvasStyle { theme: &theme_canvas, selection },
                                images: &images,
                            },
                        );
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let theme = cx.omarchy().clone();
        let label = format!("Terminal {} ({})", self.key, engine_label(self.active_engine()));
        let mut view = div()
            .id(SharedString::from(format!("terminal-view-{}", self.key)))
            .role(Role::Group)
            .aria_label(label)
            .test_support()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _, cx| this.handle_key(event, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| this.mouse_down(event, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event, window, cx| this.mouse_down(event, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event, window, cx| this.mouse_down(event, window, cx)),
            )
            .on_mouse_move(cx.listener(|this, event, _, cx| this.mouse_move(event, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, event, _, cx| this.mouse_up(event, cx)))
            .on_scroll_wheel(cx.listener(|this, event, _, cx| this.mouse_wheel(event, cx)));
        if self.location == TerminalLocation::Pane {
            view = view.child(self.render_controls(&theme, cx));
        }
        view.child(self.render_error(&theme, cx)).child(self.render_canvas(&theme, cx))
    }
}

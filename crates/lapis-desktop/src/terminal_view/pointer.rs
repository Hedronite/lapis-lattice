//! Terminal pointer routing, scrollback offset and viewport geometry resize.
use super::canvas::TerminalSelection;
use super::input::{MouseButton as TerminalMouseButton, MouseInput, MouseKind};
use super::{TerminalView, canvas, cell_at, input};
use gpui_kit::{
    Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollWheelEvent, Window, px,
};
use std::sync::Arc;

fn mouse_button(button: MouseButton) -> TerminalMouseButton {
    match button {
        MouseButton::Left => TerminalMouseButton::Left,
        MouseButton::Middle => TerminalMouseButton::Middle,
        MouseButton::Right => TerminalMouseButton::Right,
        _ => TerminalMouseButton::None,
    }
}

impl TerminalView {
    fn mouse_input(&self, kind: MouseKind, button: TerminalMouseButton, cell: (u16, u16)) -> MouseInput {
        let pixels = self.modes().screen.sgr_pixels;
        MouseInput {
            kind,
            button,
            col: cell.1,
            row: cell.0,
            pixel_x: u32::from(cell.1) * u32::from(self.geometry.cell_w_px),
            pixel_y: u32::from(cell.0) * u32::from(self.geometry.cell_h_px),
            pixels,
        }
    }

    fn report_mouse(&mut self, kind: MouseKind, button: TerminalMouseButton, cell: (u16, u16)) -> bool {
        let input = self.mouse_input(kind, button, cell);
        let mut bytes = Vec::new();
        if !input::encode_mouse(input, &self.modes(), &mut bytes) {
            return false;
        }
        self.send_bytes(&bytes);
        true
    }

    /// Handle a pointer press: report it or begin a local selection.
    pub(crate) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.focus.focus(window, cx);
        let position = (f32::from(event.position.x), f32::from(event.position.y));
        let Some(cell) = cell_at(position, self.canvas_origin, self.geometry) else { return };
        let button = mouse_button(event.button);
        self.pressed = Some(button);
        if self.report_mouse(MouseKind::Press, button, cell) {
            self.selection = None;
        } else {
            self.selection = Some(TerminalSelection { start: cell, end: cell });
        }
        cx.notify();
    }

    /// Handle pointer movement for mouse reporting or local drag selection.
    pub(crate) fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<'_, Self>) {
        let position = (f32::from(event.position.x), f32::from(event.position.y));
        let Some(cell) = cell_at(position, self.canvas_origin, self.geometry) else { return };
        if let Some(selection) = self.selection.as_mut() {
            selection.end = cell;
        }
        if let Some(button) = self.pressed {
            self.report_mouse(MouseKind::Drag, button, cell);
        } else {
            self.report_mouse(MouseKind::Motion, TerminalMouseButton::None, cell);
        }
        cx.notify();
    }

    /// Handle pointer release for SGR release reports and selectable drags.
    pub(crate) fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<'_, Self>) {
        let position = (f32::from(event.position.x), f32::from(event.position.y));
        let Some(cell) = cell_at(position, self.canvas_origin, self.geometry) else { return };
        let button = mouse_button(event.button);
        self.pressed = None;
        self.report_mouse(MouseKind::Release, button, cell);
        cx.notify();
    }

    /// Handle a scroll wheel: report to the PTY or keep local scrollback offset.
    pub(crate) fn mouse_wheel(&mut self, event: &ScrollWheelEvent, cx: &mut Context<'_, Self>) {
        let dy = f32::from(event.delta.pixel_delta(px(22.)).y);
        if dy == 0.0 {
            return;
        }
        let position = (f32::from(event.position.x), f32::from(event.position.y));
        let cell = cell_at(position, self.canvas_origin, self.geometry).unwrap_or((0, 0));
        let up = dy.is_sign_positive();
        let kind = if up { MouseKind::WheelUp } else { MouseKind::WheelDown };
        if !self.report_mouse(kind, TerminalMouseButton::None, cell) {
            self.scroll_offset =
                if up { self.scroll_offset.saturating_sub(1) } else { self.scroll_offset.saturating_add(1) };
        }
        cx.notify();
    }

    pub(super) fn update_bounds(
        &mut self,
        bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.canvas_origin = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        let (cell_w_px, cell_h_px) = canvas::measure_cell(window);
        let next = canvas::fit_geometry(
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
            cell_w_px,
            cell_h_px,
        );
        if next == self.geometry {
            return;
        }
        self.geometry = next;
        self.request.cols = next.cols;
        self.request.rows = next.rows;
        self.request.cell_width_px = next.cell_w_px;
        self.request.cell_height_px = next.cell_h_px;
        if let Some(id) = self.id {
            let service = Arc::clone(&self.services);
            let task = cx.background_executor().spawn(async move {
                service.terminal_resize(id, next.cols, next.rows, next.cell_w_px, next.cell_h_px)
            });
            cx.spawn_in(window, async move |_this, _cx| {
                let _resize = task.await;
            })
            .detach();
        }
        cx.notify();
    }
}

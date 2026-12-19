//! Native GPUI image viewer: bounded async decode, fit/zoom controls,
//! theme-safe checkerboard backdrop and SVG crisp re-rasterization.
pub(crate) mod frames;
pub(crate) mod geometry;
mod inline;
pub(crate) use inline::InlineImageCard;

use crate::services::{ImageData, ImageFormat, WorkspaceServices};
use frames::render_image;
use gpui_kit::{
    Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, RenderImage,
    Role, StatefulInteractiveElement, Styled, TestSupportExt, Window, canvas, div, img, point, px,
};
use gpui_omarchy::{ActiveTheme, IconName, Theme, icon};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

const DEFAULT_VIEWPORT: (f32, f32) = (800., 600.);
const LINE_STEP: f32 = 64.;
const CHECKER_SIZE: f32 = 16.;

#[derive(Clone, Copy)]
enum Backdrop {
    Plain,
    Checker,
}

pub(crate) struct ImageViewer {
    services: Arc<dyn WorkspaceServices>,
    path: String,
    visible: bool,
    epoch: u64,
    cancel: Arc<AtomicBool>,
    inflight_width: Option<u32>,
    image: Option<Arc<RenderImage>>,
    generation: u64,
    shape: Option<(u32, u32)>,
    format: Option<ImageFormat>,
    byte_len: u64,
    frames: usize,
    truncated: bool,
    error: Option<String>,
    fit: bool,
    zoom: f32,
    backdrop: Backdrop,
    viewport: (f32, f32),
    scale: f32,
    requested_width: u32,
    svg_width: f32,
    focus: FocusHandle,
    scroll: gpui_kit::ScrollHandle,
}

impl ImageViewer {
    pub(crate) fn new(
        path: String,
        services: Arc<dyn WorkspaceServices>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        cx.on_release(|this, cx| {
            this.cancel.store(true, Ordering::Relaxed);
            if let Some(image) = this.image.take() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        Self {
            services,
            path,
            visible: false,
            epoch: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            inflight_width: None,
            image: None,
            generation: 0,
            shape: None,
            format: None,
            byte_len: 0,
            frames: 0,
            truncated: false,
            error: None,
            fit: true,
            zoom: 1.,
            backdrop: Backdrop::Plain,
            viewport: DEFAULT_VIEWPORT,
            scale: window.scale_factor(),
            requested_width: 0,
            svg_width: 0.,
            focus: cx.focus_handle(),
            scroll: gpui_kit::ScrollHandle::new(),
        }
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.focus.focus(window, cx);
    }

    pub(crate) fn set_visible(&mut self, visible: bool, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible {
            self.pump(window, cx);
        } else {
            self.stop();
            self.clear_image(window, cx);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn is_fit(&self) -> bool {
        self.fit
    }

    fn checker_enabled(&self) -> bool {
        matches!(self.backdrop, Backdrop::Checker)
    }

    #[cfg(test)]
    pub(crate) fn checkerboard_enabled(&self) -> bool {
        self.checker_enabled()
    }

    #[cfg(test)]
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    #[cfg(test)]
    pub(crate) fn svg_width(&self) -> f32 {
        self.svg_width
    }

    #[cfg(test)]
    pub(crate) fn viewport(&self) -> (f32, f32) {
        self.viewport
    }

    #[cfg(test)]
    pub(crate) fn scale_factor(&self) -> f32 {
        self.scale
    }

    #[cfg(test)]
    pub(crate) fn pump_after_scale_change_for_test(
        &mut self,
        requested_width: u32,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.requested_width = requested_width;
        self.inflight_width = None;
        self.after_scale_change(window, cx);
    }

    #[cfg(test)]
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    #[cfg(test)]
    pub(crate) fn requested_width(&self) -> u32 {
        self.requested_width
    }

    #[cfg(test)]
    pub(crate) fn image_loaded(&self) -> bool {
        self.image.is_some()
    }

    #[cfg(test)]
    pub(crate) fn dimensions(&self) -> Option<(u32, u32)> {
        self.shape
    }

    #[cfg(test)]
    pub(crate) fn format(&self) -> Option<ImageFormat> {
        self.format
    }

    #[cfg(test)]
    pub(crate) fn byte_len(&self) -> u64 {
        self.byte_len
    }

    #[cfg(test)]
    pub(crate) fn frame_count(&self) -> usize {
        self.frames
    }

    #[cfg(test)]
    pub(crate) fn truncated(&self) -> bool {
        self.truncated
    }

    #[cfg(test)]
    pub(crate) fn error_text(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn zoom_scale(&self) -> f32 {
        self.display_scale()
    }

    #[cfg(test)]
    pub(crate) fn scroll_offset(&self) -> (f32, f32) {
        (f32::from(self.scroll.offset().x), f32::from(self.scroll.offset().y))
    }

    fn display_scale(&self) -> f32 {
        if self.fit {
            if self.format == Some(ImageFormat::Svg) {
                let Some(shape) = self.shape else { return 1.0 };
                geometry::fit_svg_width(shape, self.viewport) / self.svg_width.max(1.0)
            } else {
                self.shape.map_or(1.0, |shape| geometry::fit_scale(shape, self.viewport))
            }
        } else {
            self.zoom
        }
    }

    fn display_width(&self) -> f32 {
        if self.format == Some(ImageFormat::Svg) {
            if self.fit {
                self.shape.map_or(self.viewport.0, |shape| geometry::fit_svg_width(shape, self.viewport))
            } else {
                self.svg_width * self.zoom
            }
        } else {
            self.shape.map_or(self.viewport.0, |(width, _)| width as f32 * self.display_scale())
        }
    }

    fn initial_width(&self) -> u32 {
        geometry::svg_raster_width(self.viewport.0, self.scale)
    }

    fn stop(&mut self) {
        self.epoch += 1;
        self.cancel.store(true, Ordering::Relaxed);
        self.inflight_width = None;
    }

    fn clear_image(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(image) = self.image.take() {
            cx.drop_image(image, Some(window));
        }
        self.shape = None;
        self.format = None;
        self.byte_len = 0;
        self.frames = 0;
        self.truncated = false;
        self.requested_width = 0;
        self.svg_width = 0.;
        self.inflight_width = None;
    }

    fn pump(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.visible || self.error.is_some() {
            return;
        }
        if self.image.is_none() {
            self.pump_initial(window, cx);
        } else {
            self.pump_svg(window, cx);
        }
    }

    fn pump_initial(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let width = self.initial_width();
        if self.inflight_width != Some(width) {
            self.start_load(width, window, cx);
        }
    }

    fn pump_svg(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.format != Some(ImageFormat::Svg) {
            return;
        }
        let desired = geometry::svg_raster_width(self.display_width(), self.scale);
        if geometry::should_reload_svg(self.requested_width, desired, self.inflight_width) {
            self.start_load(desired, window, cx);
        }
    }

    fn start_load(&mut self, target_width: u32, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.epoch += 1;
        let epoch = self.epoch;
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&self.cancel);
        self.inflight_width = Some(target_width);
        self.requested_width = target_width;
        let services = Arc::clone(&self.services);
        let path = self.path.clone();
        let task = cx.background_executor().spawn(async move {
            if cancel.load(Ordering::Relaxed) {
                return Err("Image loading cancelled".into());
            }
            services.read_image(&path, target_width)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                if this.epoch != epoch || !this.visible {
                    return;
                }
                this.inflight_width = None;
                match result {
                    Ok(data) => this.install(data, window, cx),
                    Err(error) => this.error = Some(error),
                }
                this.pump(window, cx);
                cx.notify();
            })
            .unwrap_or_default();
        })
        .detach();
    }

    fn install(&mut self, data: ImageData, window: &mut Window, cx: &mut Context<'_, Self>) {
        let frame_count = data.frames.len();
        let ImageData { width, height, format, byte_len, frames, truncated_frames, revision: _ } = data;
        match render_image(frames) {
            Ok(render) => {
                let image = Arc::new(render);
                if let Some(old) = self.image.replace(image) {
                    cx.drop_image(old, Some(window));
                }
                if format == ImageFormat::Svg && self.svg_width == 0.0 {
                    self.svg_width = width as f32;
                }
                self.shape = Some((width, height));
                self.format = Some(format);
                self.byte_len = byte_len;
                self.frames = frame_count;
                self.truncated = truncated_frames;
                self.generation += 1;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub(crate) fn reload(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.stop();
        self.error = None;
        self.clear_image(window, cx);
        self.pump(window, cx);
        cx.notify();
    }

    fn after_scale_change(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.pump(window, cx);
        cx.notify();
    }

    fn zoom_in(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let base = self.display_scale();
        self.fit = false;
        self.zoom = geometry::clamp_zoom(base + geometry::ZOOM_STEP);
        self.after_scale_change(window, cx);
    }

    fn zoom_out(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let base = self.display_scale();
        self.fit = false;
        self.zoom = geometry::clamp_zoom(base - geometry::ZOOM_STEP);
        self.after_scale_change(window, cx);
    }

    fn actual_size(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.fit = false;
        self.zoom = 1.0;
        self.after_scale_change(window, cx);
    }

    fn set_fit(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.fit = true;
        self.after_scale_change(window, cx);
    }

    fn toggle_checkerboard(&mut self, cx: &mut Context<'_, Self>) {
        self.backdrop = match self.backdrop {
            Backdrop::Plain => Backdrop::Checker,
            Backdrop::Checker => Backdrop::Plain,
        };
        cx.notify();
    }

    pub(crate) fn set_viewport(&mut self, width: f32, height: f32, scale: f32) {
        self.viewport = (width, height);
        self.scale = scale;
    }

    fn scroll_by(&mut self, dx: f32, dy: f32, cx: &mut Context<'_, Self>) {
        let offset = self.scroll.offset();
        let max = self.scroll.max_offset();
        let (x, y) = geometry::scrolled_offset(
            (f32::from(offset.x), f32::from(offset.y)),
            (f32::from(max.x), f32::from(max.y)),
            dx,
            dy,
        );
        self.scroll.set_offset(point(px(x), px(y)));
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.key_modifiers_ok(event, window) {
            return;
        }
        let key = event.keystroke.key.as_str();
        let handled =
            self.zoom_key(key, window, cx) || self.navigation_key(key, cx) || self.mode_key(key, cx);
        if handled {
            cx.stop_propagation();
        }
    }

    fn key_modifiers_ok(&self, event: &KeyDownEvent, window: &Window) -> bool {
        let modifiers = &event.keystroke.modifiers;
        if !self.focus.is_focused(window) {
            return false;
        }
        !modifiers.control && !modifiers.platform && !modifiers.alt
    }

    fn zoom_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<'_, Self>) -> bool {
        match key {
            "+" | "=" => {
                self.zoom_in(window, cx);
                true
            }
            "-" => {
                self.zoom_out(window, cx);
                true
            }
            "0" => {
                self.actual_size(window, cx);
                true
            }
            "f" => {
                self.set_fit(window, cx);
                true
            }
            _ => false,
        }
    }

    fn navigation_key(&mut self, key: &str, cx: &mut Context<'_, Self>) -> bool {
        match key {
            "left" => {
                self.scroll_by(-LINE_STEP, 0., cx);
                true
            }
            "right" => {
                self.scroll_by(LINE_STEP, 0., cx);
                true
            }
            "up" => {
                self.scroll_by(0., -LINE_STEP, cx);
                true
            }
            "down" => {
                self.scroll_by(0., LINE_STEP, cx);
                true
            }
            _ => false,
        }
    }

    fn mode_key(&mut self, key: &str, cx: &mut Context<'_, Self>) -> bool {
        if key == "b" {
            self.toggle_checkerboard(cx);
            true
        } else {
            false
        }
    }

    fn meta_text(id: &'static str, label: String, theme: &Theme) -> impl IntoElement {
        div().id(id).aria_label(label.clone()).text_color(theme.secondary).child(label).test_support()
    }

    fn toolbar_button(
        id: &'static str,
        label: &'static str,
        aria: &'static str,
        icon_name: IconName,
        theme: &Theme,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let hover = theme.hover_fill();
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(aria)
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .h(px(26.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_color(theme.foreground)
            .hover(move |style| style.bg(hover))
            .child(icon(icon_name).size(px(13.)).text_color(theme.secondary))
            .child(label)
    }

    fn metadata(&self, theme: &Theme) -> gpui_kit::AnyElement {
        let format = self.format.map(geometry::format_badge).unwrap_or("IMAGE");
        let dims = self.shape.map_or_else(|| "…".to_string(), |(w, h)| format!("{w} × {h}"));
        let size = if self.byte_len > 0 { geometry::human_bytes(self.byte_len) } else { "…".into() };
        let mut row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("image-format")
                    .aria_label(format)
                    .px_1p5()
                    .rounded(px(4.))
                    .bg(theme.accent.opacity(0.14))
                    .text_color(theme.accent)
                    .child(format)
                    .test_support(),
            )
            .child(Self::meta_text("image-dimensions", dims, theme))
            .child(Self::meta_text("image-size", size, theme));
        if self.format == Some(ImageFormat::Gif) {
            row = row.child(Self::meta_text("image-frames", format!("{} frames", self.frames), theme));
            if self.truncated {
                row = row.child(Self::meta_text("image-capped", "capped".into(), theme));
            }
        }
        row.into_any_element()
    }

    fn zoom_controls(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let label = geometry::zoom_percent_label(self.display_scale());
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Self::toolbar_button("image-zoom-out", "−", "Zoom out", IconName::Minus, theme)
                    .on_click(cx.listener(|this, _, w, cx| this.zoom_out(w, cx)))
                    .test_support(),
            )
            .child(Self::meta_text("image-zoom-label", label, theme))
            .child(
                Self::toolbar_button("image-zoom-in", "+", "Zoom in", IconName::Plus, theme)
                    .on_click(cx.listener(|this, _, w, cx| this.zoom_in(w, cx)))
                    .test_support(),
            )
            .child(
                Self::toolbar_button("image-fit", "Fit", "Fit image", IconName::Maximize, theme)
                    .on_click(cx.listener(|this, _, w, cx| this.set_fit(w, cx)))
                    .test_support(),
            )
            .child(
                Self::toolbar_button("image-actual", "100%", "Actual size", IconName::Minimize, theme)
                    .on_click(cx.listener(|this, _, w, cx| this.actual_size(w, cx)))
                    .test_support(),
            )
            .into_any_element()
    }

    fn view_controls(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let backdrop_icon = if self.checker_enabled() { IconName::Eye } else { IconName::EyeOff };
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Self::toolbar_button(
                    "image-checkerboard",
                    "Checkerboard",
                    "Toggle checkerboard backdrop",
                    backdrop_icon,
                    theme,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_checkerboard(cx)))
                .test_support(),
            )
            .child(
                Self::toolbar_button("image-reload", "Reload", "Reload image", IconName::RotateCw, theme)
                    .on_click(cx.listener(|this, _, w, cx| this.reload(w, cx)))
                    .test_support(),
            )
            .into_any_element()
    }

    fn toolbar(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .px_4()
            .py_2()
            .text_sm()
            .border_b_1()
            .border_color(theme.border)
            .child(self.metadata(theme))
            .child(div().flex_1())
            .child(self.zoom_controls(theme, cx))
            .child(self.view_controls(theme, cx))
            .into_any_element()
    }

    fn body(&self, theme: &Theme, cx: &mut Context<'_, Self>) -> gpui_kit::AnyElement {
        let backdrop = if self.checker_enabled() {
            gpui_kit::checkerboard(theme.inset, CHECKER_SIZE)
        } else {
            gpui_kit::solid_background(theme.inset)
        };
        let body =
            div().id("image-scroll").track_scroll(&self.scroll).size_full().overflow_scroll().bg(backdrop);
        if let Some(error) = &self.error {
            return body.child(Self::error_element(error, &self.path, theme, cx)).into_any_element();
        }
        if let Some(image) = &self.image {
            return body.child(self.image_element(image)).into_any_element();
        }
        body.child(Self::loading_element(theme)).into_any_element()
    }

    fn error_element(
        error: &str,
        path: &str,
        theme: &Theme,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        let message = format!("{path}: {error}");
        div()
            .id("image-error")
            .aria_label(message.clone())
            .flex()
            .items_center()
            .gap_3()
            .p_4()
            .text_color(theme.danger)
            .child(message)
            .child(
                Self::toolbar_button("image-retry", "Retry", "Retry image", IconName::RotateCw, theme)
                    .on_click(cx.listener(|this, _, w, cx| this.reload(w, cx)))
                    .test_support(),
            )
            .test_support()
            .into_any_element()
    }

    fn loading_element(theme: &Theme) -> gpui_kit::AnyElement {
        div()
            .id("image-loading")
            .aria_label("Loading image…")
            .p_6()
            .text_color(theme.secondary)
            .child("Loading image…")
            .test_support()
            .into_any_element()
    }

    fn image_element(&self, image: &Arc<RenderImage>) -> impl IntoElement + use<> {
        let (width, height, content_w, content_h) =
            geometry::image_layout(self.display_width(), self.shape, self.viewport);
        div().flex().items_center().justify_center().w(px(content_w)).h(px(content_h)).child(
            img(Arc::clone(image)).id(("image-viewer-canvas", self.generation)).w(px(width)).h(px(height)),
        )
    }
}

impl Render for ImageViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        self.pump(window, cx);
        let theme = cx.omarchy().clone();
        let monitor = cx.entity();
        div()
            .id("image-viewer")
            .role(Role::Group)
            .aria_label(format!("Image viewer: {}", self.path))
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, event, window, cx| this.key(event, window, cx)))
            .test_support()
            .child(self.toolbar(&theme, cx))
            .child(
                div().relative().flex_1().min_h_0().child(self.body(&theme, cx)).child(
                    canvas(
                        move |bounds, window, cx| {
                            monitor.update(cx, |this, cx| {
                                let old_scale = this.zoom_scale();
                                this.set_viewport(
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height),
                                    window.scale_factor(),
                                );
                                if geometry::svg_zoom_changed(this.format, old_scale, this.zoom_scale()) {
                                    cx.notify();
                                }
                            });
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    /// # Panics
    #[test]
    fn image_viewer_source_guards_enforce_icons_stable_id_and_no_fs_leaks() {
        let viewer = include_str!("image_viewer.rs");
        let inline = include_str!("image_viewer/inline.rs");
        assert!(viewer.contains(".id((\"image-viewer-canvas\", self.generation))"), "stable GIF id");
        assert!(viewer.contains("checkerboard"), "checkerboard backdrop");
        assert!(!viewer.contains(concat!("gpui_kit::", "rgb(")), "no literal colours");
        let forbidden = ["Image", "FileImage", "ZoomIn", "ZoomOut"];
        for name in forbidden {
            assert!(!viewer.contains(&format!(concat!("IconName", "::{}"), name)), "forbidden icon {name}");
            assert!(!inline.contains(&format!(concat!("IconName", "::{}"), name)), "forbidden icon {name}");
        }
        let allowed = [
            "File",
            "FileText",
            "Eye",
            "EyeOff",
            "Plus",
            "Minus",
            "RotateCw",
            "Maximize",
            "Minimize",
            "ExternalLink",
        ];
        for source in [viewer, inline] {
            for line in source.lines() {
                if let Some(start) = line.find(concat!("IconName", "::")) {
                    let rest = &line[start + concat!("IconName", "::").len()..];
                    let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                    assert!(allowed.contains(&name.as_str()), "non-default icon {name}");
                }
            }
        }
        let render = include_str!("workspace/render.rs");
        assert!(!render.contains("std::fs") && !render.contains("File::open"));
    }
}

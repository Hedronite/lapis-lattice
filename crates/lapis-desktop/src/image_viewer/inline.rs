//! Cached inline image card for local images embedded in Reading view.
use super::frames::render_image;
use super::geometry::inline_width;
use crate::services::{ImageData, WorkspaceServices};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, RenderImage, StatefulInteractiveElement,
    Styled, TestSupportExt, Window, div, img, px,
};
use gpui_omarchy::ActiveTheme;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(crate) struct InlineImageCard {
    services: Arc<dyn WorkspaceServices>,
    from_note: String,
    target: String,
    width: u32,
    path: Option<String>,
    image: Option<Arc<RenderImage>>,
    error: Option<String>,
    epoch: u64,
    generation: u64,
    cancel: Arc<AtomicBool>,
}

impl InlineImageCard {
    /// Starts resolving and decoding one inline image on the background executor.
    pub(crate) fn new(
        from_note: String,
        target: String,
        width_hint: Option<u32>,
        services: Arc<dyn WorkspaceServices>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let width = inline_width(width_hint);
        let mut card = Self {
            services,
            from_note,
            target,
            width,
            path: None,
            image: None,
            error: None,
            epoch: 0,
            generation: 0,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        cx.on_release(|this, cx| {
            this.cancel.store(true, Ordering::Relaxed);
            if let Some(image) = this.image.take() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        card.start_load(window, cx);
        card
    }

    fn start_load(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.epoch += 1;
        let epoch = self.epoch;
        self.cancel = Arc::new(AtomicBool::new(false));
        self.error = None;
        let services = Arc::clone(&self.services);
        let from_note = self.from_note.clone();
        let target = self.target.clone();
        let width = self.width;
        let task = cx.background_executor().spawn(async move {
            let Some(path) = services.resolve_image(&from_note, &target)? else {
                return Err(format!("Image not found: {target}"));
            };
            let data = services.read_image(&path, width)?;
            Ok((path, data))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                if this.epoch != epoch {
                    return;
                }
                match result {
                    Ok((path, data)) => this.install(path, data, window, cx),
                    Err(error) => {
                        this.error = Some(error);
                        cx.notify();
                    }
                }
            })
            .unwrap_or_default();
        })
        .detach();
    }

    fn install(&mut self, path: String, data: ImageData, window: &mut Window, cx: &mut Context<'_, Self>) {
        match render_image(data.frames) {
            Ok(render) => {
                let image = Arc::new(render);
                if let Some(old) = self.image.replace(image) {
                    cx.drop_image(old, Some(window));
                }
                self.path = Some(path);
                self.generation += 1;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    /// The resolved vault path once loading succeeds.
    #[cfg(test)]
    pub(crate) fn resolved_path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    /// Whether a decoded bitmap is ready to paint.
    #[cfg(test)]
    pub(crate) fn has_image(&self) -> bool {
        self.image.is_some()
    }

    /// The last load error, if any.
    #[cfg(test)]
    pub(crate) fn error_text(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Current load epoch, for verifying stale results are ignored.
    #[cfg(test)]
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Current image generation, changed on every successful install.
    #[cfg(test)]
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }
}

impl Render for InlineImageCard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let theme = cx.omarchy().clone();
        if let Some(error) = &self.error {
            return div()
                .id(("inline-image-error", self.generation))
                .aria_label(format!("Image unavailable: {} ({error})", self.target))
                .text_sm()
                .text_color(theme.danger)
                .child(format!("Image unavailable: {} ({error})", self.target))
                .test_support()
                .into_any_element();
        }
        if let Some(image) = &self.image {
            let width = self.width as f32;
            return div()
                .rounded(px(8.))
                .overflow_hidden()
                .border_1()
                .border_color(theme.border)
                .bg(theme.inset)
                .child(
                    img(Arc::clone(image))
                        .id(("inline-image-canvas", self.generation))
                        .w(px(width))
                        .test_support(),
                )
                .into_any_element();
        }
        div()
            .id(("inline-image-loading", self.generation))
            .aria_label(format!("Loading image {}…", self.target))
            .text_sm()
            .text_color(theme.secondary)
            .child(format!("Loading image {}…", self.target))
            .test_support()
            .into_any_element()
    }
}

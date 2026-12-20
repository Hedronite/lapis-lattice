//! Independent document surfaces share the existing editors and reader caches.
use super::*;
use crate::image_viewer::InlineImageCard;
use crate::live::embeds::{self, ReadingPart};
use gpui_kit::base::{h_resizable, resizable_panel};
use gpui_kit::{
    InteractiveElement, IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt, div, px,
};
use gpui_omarchy::ActiveTheme;

/// Whether the Save button should take its enabled accent style.
pub(super) fn save_button_enabled(dirty: bool, readonly: bool) -> bool {
    dirty && !readonly
}

/// Whether Reading view should show the Markdown properties card.
pub(super) fn shows_reading_card(kind: FileKind) -> bool {
    kind == FileKind::Markdown
}

/// Host a promoted terminal entity inside a workspace pane.
pub(super) fn terminal_pane(view: gpui_kit::Entity<crate::g2terminal::TerminalView>) -> gpui_kit::AnyElement {
    div().flex_1().min_h_0().min_w_0().child(view).into_any_element()
}

impl Workspace {
    pub(super) fn document_view(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        let theme = cx.omarchy().clone();
        let (pdf, image, editor, kind, view, dirty, saving, readonly, split_state, live) = {
            let Some(tab) = self.tabs.get(index) else { return div().into_any_element() };
            (
                tab.pdf.clone(),
                tab.image.clone(),
                tab.editor.clone(),
                tab.document.kind,
                tab.view,
                Self::dirty(tab, cx),
                tab.saving,
                tab.document.readonly,
                tab.split.clone(),
                tab.live.clone(),
            )
        };
        let mut content = div().size_full().flex().flex_col().min_h_0().min_w_0();
        if let Some(pdf) = pdf {
            content = content.child(div().flex_1().min_h_0().min_w_0().child(pdf));
        } else if let Some(image) = image {
            content = content.child(div().flex_1().min_h_0().min_w_0().child(image));
        } else {
            let source = editor.read(cx).value();
            let mut views = div()
                .flex()
                .flex_none()
                .items_center()
                .gap_0p5()
                .p_0p5()
                .rounded(px(7.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.inset);
            for (label, choice) in [
                ("Live", View::Live),
                ("Source", View::Source),
                ("Reading", View::Reading),
                ("Split", View::Split),
            ] {
                if choice == View::Live && kind != FileKind::Markdown {
                    continue;
                }
                let selected = view == choice;
                let mut segment = div()
                    .id(label)
                    .role(Role::Button)
                    .aria_label(format!("{label} view"))
                    .px_2p5()
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .child(label);
                segment = if selected {
                    segment.bg(theme.surface).text_color(theme.bright)
                } else {
                    segment.text_color(theme.secondary).hover(|s| s.text_color(theme.foreground))
                };
                views = views.child(segment.on_click(cx.listener(move |this, _, window, cx| {
                    this.select_document(index, window, cx);
                    this.set_view(index, choice, cx);
                    this.focus_active(window, cx);
                    cx.notify();
                })));
            }
            let mut save = div()
                .id("save")
                .role(Role::Button)
                .aria_label("Save document")
                .flex()
                .items_center()
                .h(px(24.))
                .px_2p5()
                .rounded(px(6.))
                .cursor_pointer()
                .child(if saving {
                    "Saving…"
                } else if dirty {
                    "Save"
                } else {
                    "Saved"
                });
            save = if save_button_enabled(dirty, readonly) {
                save.bg(theme.accent).text_color(theme.on_accent).hover(|s| s.bg(theme.accent.opacity(0.85)))
            } else {
                save.text_color(theme.secondary).hover(|s| s.bg(theme.hover_fill()))
            };
            let toolbar = div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .px_4()
                .h(px(40.))
                .border_b_1()
                .border_color(theme.border)
                .text_sm()
                .child(views)
                .child(div().flex_1())
                .child(save.on_click(cx.listener(move |this, _, w, cx| {
                    this.select_document(index, w, cx);
                    this.save(w, cx);
                })))
                .child(
                    super::chrome::text_button("save-copy", None, "Save copy", &theme)
                        .aria_label("Save a copy")
                        .h(px(24.))
                        .text_color(theme.secondary)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.select_document(index, w, cx);
                            this.save_to(true, w, cx);
                        })),
                );
            content = content.child(toolbar);
            let mut working = div().flex().flex_1().min_h_0().min_w_0();
            let mut split = h_resizable(("source-reading-split", index)).with_state(&split_state);
            if view == View::Live {
                editor.update(cx, |s, _| s.set_editor_style(crate::theme::source_style(&theme)));
                working = working.child(div().flex_1().min_w_0().h_full().child(live));
            }
            if matches!(view, View::Source | View::Split) {
                editor.update(cx, |s, _| s.set_editor_style(crate::theme::source_style(&theme)));
                let pane =
                    div().flex_1().min_w_0().h_full().p_5().child(gpui_kit::base::Textarea::new(&editor));
                if view == View::Split {
                    let panel = resizable_panel().child(pane);
                    split =
                        split.child(if let Some(width) = self.tabs.get(index).and_then(|t| t.split_width) {
                            panel.size(px(width))
                        } else {
                            panel
                        });
                } else {
                    working = working.child(pane);
                }
            }
            if matches!(view, View::Reading | View::Split) {
                let pane = self.reading_pane(index, &source, window, cx);
                if view == View::Split {
                    split = split.child(resizable_panel().child(pane));
                } else {
                    working = working.child(pane);
                }
            }
            if view == View::Split {
                working = working.child(split);
            }
            content = content.child(working);
        }
        content.into_any_element()
    }

    fn reading_pane(
        &mut self,
        index: usize,
        source: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        let is_markdown = self.tabs.get(index).is_some_and(|t| shows_reading_card(t.document.kind));
        let card = is_markdown.then(|| self.reading_card(index, cx)).flatten();
        let reader = self.reading_body(index, source, window, cx);
        let Some(tab) = self.tabs.get(index) else { return div().into_any_element() };
        div()
            .id(("reading-scroll", index))
            .track_scroll(&tab.reading_scroll)
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .px_8()
            .py_8()
            .child(
                div()
                    .flex()
                    .justify_center()
                    .child(div().w_full().max_w(px(720.)).children(card).child(reader)),
            )
            .into_any_element()
    }

    fn reading_body(
        &mut self,
        index: usize,
        source: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        if self.tabs.get(index).is_some_and(|t| t.document.kind == FileKind::Html) {
            return gpui_omarchy::html("reading", source.to_string(), window, cx)
                .text_size(px(16.))
                .into_any_element();
        }
        self.reading_parts_view(index, source, window, cx)
    }

    fn reading_parts_view(
        &mut self,
        index: usize,
        source: &str,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        let parts = embeds::reading_parts(source);
        let mut list = div().flex().flex_col().gap_4().text_size(px(16.));
        for (ordinal, part) in parts.into_iter().enumerate() {
            match part {
                ReadingPart::Markdown(text) => {
                    let workspace = cx.entity().downgrade();
                    let converted = crate::live::wiki::to_markdown_links(&text);
                    let id = SharedString::from(format!("reading-md-{index}-{ordinal}"));
                    let rendered = gpui_omarchy::markdown(id, converted, window, cx)
                        .on_link_click(move |url, _, window, cx| {
                            workspace
                                .update(cx, |this, cx| this.follow_reading_link(url, window, cx))
                                .unwrap_or_default();
                        })
                        .text_size(px(16.));
                    list = list.child(rendered);
                }
                ReadingPart::ImageBlock { target, alt, width_hint, wiki: _ } => {
                    list = list.child(self.inline_image_card(
                        index,
                        ordinal,
                        (target, alt, width_hint),
                        window,
                        cx,
                    ));
                }
            }
        }
        list.into_any_element()
    }

    fn inline_image_card(
        &mut self,
        index: usize,
        ordinal: usize,
        spec: (String, String, Option<u32>),
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> gpui_kit::AnyElement {
        let (target, alt, width_hint) = spec;
        let key = format!("{target}|{alt}|{width_hint:?}");
        let card = match self.tabs.get(index).and_then(|tab| tab.inline_images.get(&key)) {
            Some(card) => gpui_kit::Entity::clone(card),
            None => {
                let services = Arc::clone(&self.services);
                let from_note = self.tabs.get(index).map(|tab| tab.document.path.clone()).unwrap_or_default();
                let card = cx.new(|cx| {
                    InlineImageCard::new(from_note, target.clone(), width_hint, services, window, cx)
                });
                if let Some(tab) = self.tabs.get_mut(index) {
                    tab.inline_images.insert(key, gpui_kit::Entity::clone(&card));
                }
                card
            }
        };
        let from_note = self.tabs.get(index).map(|tab| tab.document.path.clone()).unwrap_or_default();
        let click_target = target.clone();
        let label =
            if alt.trim().is_empty() { format!("Open image {target}") } else { format!("Open image {alt}") };
        div()
            .id(SharedString::from(format!("inline-image-card-{index}-{ordinal}")))
            .role(Role::Button)
            .aria_label(label)
            .cursor_pointer()
            .child(card)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.follow_image(from_note.clone(), click_target.clone(), window, cx);
            }))
            .test_support()
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// # Panics
    #[test]
    fn pane_helpers_gate_save_style_and_reading_card() {
        assert!(save_button_enabled(true, false));
        assert!(!save_button_enabled(false, false));
        assert!(!save_button_enabled(true, true));
        assert!(!save_button_enabled(false, true));
        assert!(shows_reading_card(FileKind::Markdown));
        assert!(!shows_reading_card(FileKind::Html));
        assert!(!shows_reading_card(FileKind::Source));
    }
}

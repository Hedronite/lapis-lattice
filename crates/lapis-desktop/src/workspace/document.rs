//! One editor entity per file, shared by tabs, panes and history.
use super::*;

pub(crate) fn initial_view(kind: FileKind) -> View {
    match kind {
        FileKind::Markdown => View::Live,
        FileKind::Html | FileKind::Pdf | FileKind::Image => View::Reading,
        _ => View::Source,
    }
}

pub(crate) fn restored_view(kind: FileKind, saved: View) -> View {
    match kind {
        FileKind::Pdf | FileKind::Html | FileKind::Image => View::Reading,
        FileKind::Markdown => saved,
        _ if saved == View::Live => View::Source,
        _ => saved,
    }
}

fn make_pdf(
    document: &Document,
    services: &Arc<dyn WorkspaceServices>,
    window: &mut Window,
    cx: &mut Context<'_, Workspace>,
) -> Option<Entity<crate::pdf_reader::PdfReader>> {
    (document.kind == FileKind::Pdf).then(|| {
        cx.new(|cx| {
            crate::pdf_reader::PdfReader::new(document.path.clone(), Arc::clone(services), window, cx)
        })
    })
}

fn make_image_viewer(
    document: &Document,
    services: &Arc<dyn WorkspaceServices>,
    window: &mut Window,
    cx: &mut Context<'_, Workspace>,
) -> Option<Entity<crate::image_viewer::ImageViewer>> {
    (document.kind == FileKind::Image).then(|| {
        cx.new(|cx| {
            crate::image_viewer::ImageViewer::new(document.path.clone(), Arc::clone(services), window, cx)
        })
    })
}

impl Workspace {
    pub(super) fn install_document(
        &mut self,
        document: Document,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> usize {
        if let Some(index) = self.tabs.iter().position(|t| t.document.path == document.path) {
            return index;
        }
        self.pane_errors.remove(&document.path);
        let restored = self.restored.iter().find(|t| t.path == document.path).cloned();
        let editor = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx).default_value(document.text.clone()).rows(30);
            input.set_readonly(document.readonly, cx);
            input
        });
        let events = cx.subscribe(&editor, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let mut view = initial_view(document.kind);
        let pdf = make_pdf(&document, &self.services, window, cx);
        let image_viewer = make_image_viewer(&document, &self.services, window, cx);
        let reading_scroll = gpui_kit::ScrollHandle::new();
        if let Some(saved) = &restored {
            view = restored_view(document.kind, saved.view);
            editor.update(cx, |s, cx| {
                s.set_selected_range(saved.selection[0]..saved.selection[1], cx);
                s.set_scroll_offset(
                    gpui_kit::point(
                        gpui_kit::px(saved.source_scroll[0]),
                        gpui_kit::px(saved.source_scroll[1]),
                    ),
                    cx,
                );
            });
            reading_scroll.set_offset(gpui_kit::point(
                gpui_kit::px(saved.reading_scroll[0]),
                gpui_kit::px(saved.reading_scroll[1]),
            ));
            if let Some(pdf) = &pdf {
                pdf.update(cx, |s, cx| s.restore_position(saved.pdf_page, saved.pdf_zoom, window, cx));
            }
        }
        let live = cx.new(|cx| {
            let mut live = crate::live::LiveEditor::new(editor.clone(), cx);
            live.set_properties(document.properties.clone(), cx);
            live
        });
        let follow = cx.subscribe_in(&live, window, |this, _, event: &crate::live::LiveEvent, window, cx| {
            let crate::live::LiveEvent::Follow { target, wiki } = event;
            this.follow_link(target.clone(), *wiki, window, cx);
        });
        editor.update(cx, |s, cx| s.set_cursor_blink(view != View::Live, cx));
        if let Some(saved) = &restored {
            live.update(cx, |s, cx| s.restore_scroll(saved.live_scroll, cx));
        }
        if !self.tab_order.contains(&document.path) {
            self.tab_order.push(document.path.clone());
        }
        self.restored.retain(|t| t.path != document.path);
        self.tabs.push(Tab {
            document,
            editor,
            live,
            pdf,
            image: image_viewer,
            inline_images: Default::default(),
            _events: events,
            _follow: follow,
            split_width: restored.and_then(|t| t.split_width),
            reading_scroll,
            view,
            split: cx.new(|_| gpui_kit::base::ResizableState::default()),
            vim: crate::vim::Vim::default(),
            close_after_save: false,
            saving: false,
        });
        self.tabs.len() - 1
    }

    /// Switch a tab's view. Only Live hides the shared source widget behind its own
    /// steady caret, so only Live keeps the widget blink off; visible source blinks.
    pub(super) fn set_view(&mut self, index: usize, view: View, cx: &mut Context<'_, Self>) {
        let tab = &mut self.tabs[index];
        tab.view = view;
        tab.editor.update(cx, |s, cx| s.set_cursor_blink(view != View::Live, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// # Panics
    #[test]
    fn document_view_helpers_cover_every_kind_and_restored_view() {
        assert_eq!(initial_view(FileKind::Markdown), View::Live);
        assert_eq!(initial_view(FileKind::Html), View::Reading);
        assert_eq!(initial_view(FileKind::Pdf), View::Reading);
        assert_eq!(initial_view(FileKind::Image), View::Reading);
        assert_eq!(initial_view(FileKind::Yaml), View::Source);
        assert_eq!(initial_view(FileKind::Source), View::Source);
        for kind in [FileKind::Pdf, FileKind::Html, FileKind::Image] {
            assert_eq!(restored_view(kind, View::Source), View::Reading);
        }
        for saved in [View::Live, View::Source, View::Reading, View::Split] {
            assert_eq!(restored_view(FileKind::Markdown, saved), saved);
        }
        assert_eq!(restored_view(FileKind::Source, View::Live), View::Source);
        assert_eq!(restored_view(FileKind::Source, View::Split), View::Split);
    }
}

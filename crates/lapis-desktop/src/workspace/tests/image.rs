#![cfg(feature = "gui-tests")]
//! Headless GPUI image viewer, inline card and Reading-view embed tests.
use super::*;
use crate::image_viewer::{ImageViewer, geometry};
use crate::services::{FileEntry, ImageData, ImageFormat, ImageFrame, SearchPage, WorkspaceServices};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{TestAppContext, VisualTestContext, WindowHandle};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
struct ImageFixture {
    markdown: Mutex<String>,
    fail_image: AtomicBool,
    empty_frames: AtomicBool,
    large_frame: AtomicBool,
    huge_frame: AtomicBool,
    truncated: AtomicBool,
    resolve_none: AtomicBool,
    resolve_error: AtomicBool,
    resolve_link_error: AtomicBool,
    resolve_calls: Mutex<Vec<(String, String)>>,
    read_image_calls: Mutex<Vec<(String, u32)>>,
    read_calls: Mutex<Vec<String>>,
}
impl ImageFixture {
    fn new(markdown: &str) -> Self {
        Self {
            markdown: Mutex::new(markdown.to_string()),
            fail_image: AtomicBool::new(false),
            empty_frames: AtomicBool::new(false),
            large_frame: AtomicBool::new(false),
            huge_frame: AtomicBool::new(false),
            truncated: AtomicBool::new(false),
            resolve_none: AtomicBool::new(false),
            resolve_error: AtomicBool::new(false),
            resolve_link_error: AtomicBool::new(false),
            resolve_calls: Default::default(),
            read_image_calls: Default::default(),
            read_calls: Default::default(),
        }
    }
}
fn image_format(path: &str) -> ImageFormat {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        ImageFormat::Jpeg
    } else if lower.ends_with(".webp") {
        ImageFormat::Webp
    } else if lower.ends_with(".gif") {
        ImageFormat::Gif
    } else if lower.ends_with(".svg") {
        ImageFormat::Svg
    } else {
        ImageFormat::Png
    }
}
/// Builds a solid BGRA test frame for a fixture image.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn frame(width: u32, height: u32, delay_ms: u32, fill: u8) -> ImageFrame {
    let len = usize::try_from(width * height * 4).expect("fixture assertion");
    ImageFrame { width, height, delay_ms, bgra: vec![fill; len] }
}
fn fixture_frames(fixture: &ImageFixture, path: &str, target_width: u32) -> Vec<ImageFrame> {
    if path.to_ascii_lowercase().ends_with(".svg") {
        let _ = target_width;
        vec![frame(800, 800, 100, 10)]
    } else if fixture.huge_frame.load(Ordering::SeqCst) {
        vec![frame(4000, 3000, 100, 20)]
    } else if fixture.large_frame.load(Ordering::SeqCst) {
        vec![frame(400, 300, 100, 20)]
    } else if path.to_ascii_lowercase().ends_with(".gif") {
        vec![frame(2, 2, 100, 30), frame(2, 2, 20, 60)]
    } else {
        vec![frame(2, 1, 100, 40)]
    }
}
impl WorkspaceServices for ImageFixture {
    fn directory(&self, _: &str) -> Result<Vec<FileEntry>, String> {
        Ok(vec![])
    }
    fn read(&self, path: &str) -> Result<Document, String> {
        self.read_calls.lock().expect("fixture assertion").push(path.to_string());
        let lower = path.to_ascii_lowercase();
        let kind = if lower.ends_with(".md") {
            FileKind::Markdown
        } else if lower.ends_with(".html") {
            FileKind::Html
        } else if lower.ends_with(".pdf") {
            FileKind::Pdf
        } else if [".png", ".jpg", ".jpeg", ".webp", ".gif", ".svg"].iter().any(|e| lower.ends_with(e)) {
            FileKind::Image
        } else {
            FileKind::Source
        };
        let title = path.rsplit('/').next().unwrap_or(path).rsplit('.').next().unwrap_or(path).to_string();
        let text = match kind {
            FileKind::Markdown => self.markdown.lock().expect("fixture assertion").clone(),
            FileKind::Html => "<h1>Page</h1><p>Body</p>".into(),
            FileKind::Source => "plain source".into(),
            _ => String::new(),
        };
        Ok(Document {
            path: path.into(),
            kind,
            title,
            original: text.clone(),
            text,
            properties: serde_json::json!({}),
            readonly: matches!(kind, FileKind::Image | FileKind::Html | FileKind::Pdf),
        })
    }
    fn save(&self, document: &Document, text: &str) -> Result<Document, String> {
        let mut next = document.clone();
        next.text = text.into();
        next.original = text.into();
        Ok(next)
    }
    fn save_copy(&self, document: &Document, text: &str) -> Result<Document, String> {
        self.save(document, text)
    }
    fn search(&self, _: &str) -> Result<SearchPage, String> {
        Err("offline fixture".into())
    }
    fn resolve_link(&self, _: &str) -> Result<Option<String>, String> {
        if self.resolve_link_error.load(Ordering::SeqCst) {
            return Err("fixture link failure".into());
        }
        Ok(None)
    }
    fn resolve_image(&self, from_note: &str, target: &str) -> Result<Option<String>, String> {
        self.resolve_calls.lock().expect("fixture assertion").push((from_note.into(), target.into()));
        if self.resolve_error.load(Ordering::SeqCst) {
            return Err("ambiguous image target".into());
        }
        if self.resolve_none.load(Ordering::SeqCst) || target.contains("missing") {
            return Ok(None);
        }
        Ok(Some(target.to_string()))
    }
    fn read_image(&self, path: &str, target_width: u32) -> Result<ImageData, String> {
        self.read_image_calls.lock().expect("fixture assertion").push((path.into(), target_width));
        if self.fail_image.load(Ordering::SeqCst) {
            return Err("fixture decode failed".into());
        }
        let frames = if self.empty_frames.load(Ordering::SeqCst) {
            vec![]
        } else {
            fixture_frames(self, path, target_width)
        };
        let (width, height) = frames.first().map_or((0, 0), |f| (f.width, f.height));
        Ok(ImageData {
            width,
            height,
            format: image_format(path),
            byte_len: 2048,
            frames,
            truncated_frames: self.truncated.load(Ordering::SeqCst),
            revision: "fixture-rev".into(),
        })
    }
    fn reindex(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn build_index(&self) -> Result<u64, String> {
        Ok(0)
    }
}
fn init_app(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::base::init(cx);
        init_workspace(cx);
        gpui_omarchy::Theme::tokyo_night().apply(cx);
    });
}
fn settle(cx: &mut TestAppContext) {
    for _ in 0..6 {
        cx.run_until_parked();
    }
}
/// Opens a headless workspace on `path` and settles its fixture work.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn launch(cx: &mut TestAppContext, fixture: &Arc<ImageFixture>, path: &str) -> WindowHandle<Workspace> {
    init_app(cx);
    let concrete: Arc<ImageFixture> = Arc::clone(fixture);
    let services: Arc<dyn WorkspaceServices> = concrete;
    let handle = cx.add_window(move |window, cx| Workspace::new(services, window, cx));
    handle.update(cx, |this, window, cx| this.open_file(path.into(), window, cx)).expect("fixture assertion");
    settle(cx);
    handle
}
/// Returns the active tab's image viewer entity.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
fn viewer(handle: WindowHandle<Workspace>, cx: &TestAppContext) -> gpui_kit::Entity<ImageViewer> {
    handle
        .read_with(cx, |this, _| {
            this.tabs.get(this.active).and_then(|t| t.image.clone()).expect("fixture assertion")
        })
        .expect("fixture assertion")
}
fn draw(visual: &mut VisualTestContext, cx: &mut TestAppContext) {
    visual.update(|window, cx| window.render_frame(cx));
    settle(cx);
    visual.update(|window, cx| window.render_frame(cx));
}
/// Checks every document kind maps to its initial and restored view.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[test]
fn document_view_helpers_cover_every_kind_and_restored_view() {
    assert_eq!(super::document::initial_view(FileKind::Markdown), View::Live);
    assert_eq!(super::document::initial_view(FileKind::Html), View::Reading);
    assert_eq!(super::document::initial_view(FileKind::Pdf), View::Reading);
    assert_eq!(super::document::initial_view(FileKind::Image), View::Reading);
    assert_eq!(super::document::initial_view(FileKind::Yaml), View::Source);
    assert_eq!(super::document::initial_view(FileKind::Source), View::Source);
    for kind in [FileKind::Pdf, FileKind::Html, FileKind::Image] {
        assert_eq!(super::document::restored_view(kind, View::Source), View::Reading);
    }
    for saved in [View::Live, View::Source, View::Reading, View::Split] {
        assert_eq!(super::document::restored_view(FileKind::Markdown, saved), saved);
    }
    assert_eq!(super::document::restored_view(FileKind::Source, View::Live), View::Source);
    assert_eq!(super::document::restored_view(FileKind::Source, View::Split), View::Split);
}
#[gpui_kit::test]
fn image_tab_loads_metadata_is_readonly_and_clears_on_hide(cx: &mut TestAppContext) {
    image_tab_metadata_body(cx);
}
/// # Panics
fn image_tab_metadata_body(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    fixture.truncated.store(true, Ordering::SeqCst);
    let handle = launch(cx, &fixture, "anim.gif");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let id = viewer(handle, cx);
    image_tab_assert_loaded(cx, &id);
    image_tab_assert_tab(cx, handle);
    image_tab_assert_surface(&mut visual);
    let calls_before = image_tab_hide_clears(cx, handle, &fixture, &id);
    image_tab_show_reloads(cx, handle, &fixture, &id, calls_before);
}
/// # Panics
fn image_tab_assert_loaded(cx: &TestAppContext, id: &Entity<ImageViewer>) {
    let state = id.read_with(cx, |viewer, _| {
        (
            viewer.image_loaded(),
            viewer.dimensions(),
            viewer.format(),
            viewer.byte_len(),
            viewer.frame_count(),
            viewer.truncated(),
            viewer.error_text().map(str::to_string),
            viewer.generation(),
            viewer.is_fit(),
            viewer.checkerboard_enabled(),
            viewer.requested_width(),
        )
    });
    assert_eq!(
        state,
        (true, Some((2, 2)), Some(ImageFormat::Gif), 2048, 2, true, None, 1, true, false, state.10)
    );
    assert!((320..=2400).contains(&state.10), "{}", state.10);
    assert_eq!(id.read_with(cx, |viewer, _| viewer.svg_width()), 0.0);
}
/// # Panics
fn image_tab_assert_tab(cx: &TestAppContext, handle: WindowHandle<Workspace>) {
    handle
        .read_with(cx, |this, _| {
            let tab = this.tabs.get(this.active).expect("active tab");
            assert_eq!(tab.document.kind, FileKind::Image);
            assert!(tab.document.readonly);
            assert!(tab.view == View::Reading);
            assert!(tab.document.text.is_empty());
        })
        .expect("fixture assertion");
}
/// # Panics
fn image_tab_assert_surface(visual: &mut VisualTestContext) {
    visual.update(|window, _cx| {
        assert_eq!(window.find("image-format").label(), Some("GIF"));
        assert_eq!(window.find("image-dimensions").label(), Some("2 × 2"));
        assert_eq!(window.find("image-size").label(), Some("2.0 KB"));
        assert_eq!(window.find("image-frames").label(), Some("2 frames"));
        assert_eq!(window.find("image-capped").label(), Some("capped"));
        assert_eq!(window.find("image-zoom-label").label(), Some("100%"));
        let status = window.find("workspace-status").label().unwrap_or_default().to_string();
        assert!(status.contains("READ ONLY"), "{status}");
        assert!(!status.contains("word"), "{status}");
    });
}
/// # Panics
fn image_tab_hide_clears(
    cx: &mut TestAppContext,
    handle: WindowHandle<Workspace>,
    fixture: &Arc<ImageFixture>,
    id: &Entity<ImageViewer>,
) -> usize {
    let calls_before = fixture.read_image_calls.lock().expect("fixture assertion").len();
    handle
        .update(cx, |_, window, cx| {
            id.update(cx, |viewer, cx| {
                viewer.set_visible(false, window, cx);
                viewer.set_visible(false, window, cx);
            });
        })
        .expect("fixture assertion");
    let cleared = id.read_with(cx, |viewer, _| {
        (
            viewer.image_loaded(),
            viewer.dimensions(),
            viewer.format(),
            viewer.byte_len(),
            viewer.frame_count(),
            viewer.truncated(),
            viewer.requested_width(),
        )
    });
    assert_eq!(cleared, (false, None, None, 0, 0, false, 0));
    assert_eq!(
        fixture.read_image_calls.lock().expect("fixture assertion").len(),
        calls_before,
        "hidden viewer never reloads"
    );
    calls_before
}
/// # Panics
fn image_tab_show_reloads(
    cx: &mut TestAppContext,
    handle: WindowHandle<Workspace>,
    fixture: &Arc<ImageFixture>,
    id: &Entity<ImageViewer>,
    calls_before: usize,
) {
    handle
        .update(cx, |_, window, cx| {
            id.update(cx, |viewer, cx| {
                viewer.set_visible(true, window, cx);
                viewer.set_visible(true, window, cx);
            });
        })
        .expect("fixture assertion");
    settle(cx);
    let reloaded = id.read_with(cx, |viewer, _| (viewer.image_loaded(), viewer.generation()));
    assert_eq!(reloaded, (true, 2));
    assert_eq!(fixture.read_image_calls.lock().expect("fixture assertion").len(), calls_before + 1);
}
#[gpui_kit::test]
fn image_viewer_keys_toolbar_backdrop_reload_and_scroll(cx: &mut TestAppContext) {
    keys_body(cx);
}
/// # Panics
fn keys_body(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    fixture.large_frame.store(true, Ordering::SeqCst);
    let handle = launch(cx, &fixture, "pic.png");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let id = viewer(handle, cx);
    let before = fixture.read_image_calls.lock().expect("fixture assertion").len();
    toolbar_and_backdrop(cx, &mut visual, &id);
    reload_and_fit_keys(cx, &fixture, &mut visual, &id, before);
    zoom_keys_clamp_to_bounds(cx, &mut visual, &id);
    modifiers_keep_min_and_return_to_max(cx, &mut visual, &id);
    scroll_navigation_moves_both_axes(cx, &mut visual, &id);
}
/// # Panics
fn toolbar_and_backdrop(cx: &mut TestAppContext, visual: &mut VisualTestContext, id: &Entity<ImageViewer>) {
    visual.update(|window, cx| {
        assert_eq!(window.find("image-format").label(), Some("PNG"));
        assert_eq!(window.find("image-dimensions").label(), Some("400 × 300"));
        assert!(window.try_find("image-frames").is_none());
        window.click("image-zoom-in", cx);
    });
    assert!(id.read_with(cx, |viewer, _| !viewer.is_fit() && viewer.zoom_scale() > 1.0));
    visual.update(|window, cx| window.click("image-zoom-out", cx));
    assert!(id.read_with(cx, |viewer, _| !viewer.is_fit() && (viewer.zoom_scale() - 1.0).abs() < 0.0001));
    visual.update(|window, cx| window.click("image-fit", cx));
    assert!(id.read_with(cx, |viewer, _| viewer.is_fit()));
    visual.update(|window, cx| window.click("image-actual", cx));
    assert!(id.read_with(cx, |viewer, _| !viewer.is_fit() && viewer.zoom_scale() == 1.0));
    visual.update(|window, cx| window.click("image-checkerboard", cx));
    assert!(id.read_with(cx, |viewer, _| viewer.checkerboard_enabled()));
    draw(visual, cx);
    visual.update(|window, cx| window.press("b", cx));
    assert!(!id.read_with(cx, |viewer, _| viewer.checkerboard_enabled()));
}
/// # Panics
fn reload_and_fit_keys(
    cx: &mut TestAppContext,
    fixture: &ImageFixture,
    visual: &mut VisualTestContext,
    id: &Entity<ImageViewer>,
    before: usize,
) {
    visual.update(|window, cx| window.click("image-reload", cx));
    settle(cx);
    assert_eq!(fixture.read_image_calls.lock().expect("fixture assertion").len(), before + 1);
    assert!(id.read_with(cx, |viewer, _| viewer.generation() >= 1));
    visual.update(|window, cx| window.press("f", cx));
    assert!(id.read_with(cx, |viewer, _| viewer.is_fit()));
    visual.update(|window, cx| window.press("0", cx));
    assert!(id.read_with(cx, |viewer, _| viewer.zoom_scale() == 1.0));
    visual.update(|window, cx| window.press("=", cx));
    assert!(id.read_with(cx, |viewer, _| viewer.zoom_scale() > 1.0));
    visual.update(|window, cx| window.press("-", cx));
}
/// # Panics
fn zoom_keys_clamp_to_bounds(
    cx: &mut TestAppContext,
    visual: &mut VisualTestContext,
    id: &Entity<ImageViewer>,
) {
    for _ in 0..40 {
        visual.update(|window, cx| window.press("+", cx));
    }
    assert_eq!(id.read_with(cx, |viewer, _| viewer.zoom_scale()), geometry::MAX_ZOOM);
    for _ in 0..40 {
        visual.update(|window, cx| window.press("-", cx));
    }
    assert_eq!(id.read_with(cx, |viewer, _| viewer.zoom_scale()), geometry::MIN_ZOOM);
}
/// # Panics
fn modifiers_keep_min_and_return_to_max(
    cx: &mut TestAppContext,
    visual: &mut VisualTestContext,
    id: &Entity<ImageViewer>,
) {
    visual.update(|window, cx| window.press("z", cx));
    visual.update(|window, cx| window.press("cmd-+", cx));
    visual.update(|window, cx| window.press("ctrl-+", cx));
    visual.update(|window, cx| window.press("alt-+", cx));
    assert_eq!(id.read_with(cx, |viewer, _| viewer.zoom_scale()), geometry::MIN_ZOOM);
    for _ in 0..40 {
        visual.update(|window, cx| window.press("+", cx));
    }
    draw(visual, cx);
}
/// # Panics
fn scroll_navigation_moves_both_axes(
    cx: &mut TestAppContext,
    visual: &mut VisualTestContext,
    id: &Entity<ImageViewer>,
) {
    let offset_before = id.read_with(cx, |viewer, _| viewer.scroll_offset());
    visual.update(|window, cx| window.press("right", cx));
    let after_right = id.read_with(cx, |viewer, _| viewer.scroll_offset());
    assert!(after_right.0 < offset_before.0, "{offset_before:?} -> {after_right:?}");
    visual.update(|window, cx| window.press("left", cx));
    let after_left = id.read_with(cx, |viewer, _| viewer.scroll_offset());
    assert!(after_left.0 > after_right.0, "{after_right:?} -> {after_left:?}");
    visual.update(|window, cx| window.press("down", cx));
    let after_down = id.read_with(cx, |viewer, _| viewer.scroll_offset());
    assert!(after_down.1 < offset_before.1, "{offset_before:?} -> {after_down:?}");
    visual.update(|window, cx| window.press("up", cx));
    let after_up = id.read_with(cx, |viewer, _| viewer.scroll_offset());
    assert!(after_up.1 > after_down.1, "{after_down:?} -> {after_up:?}");
}
#[gpui_kit::test]
fn svg_viewer_rerasterizes_when_width_changes_and_clamps(cx: &mut TestAppContext) {
    svg_body(cx);
}
/// # Panics
fn svg_body(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    let handle = launch(cx, &fixture, "vector.svg");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let id = viewer(handle, cx);
    svg_zoom_pumps_before_repaint(cx, &fixture, &mut visual, &id);
    svg_small_change_is_throttled(cx, &fixture, &mut visual);
    svg_widths_clamp(cx, &fixture, &mut visual, &id);
}
/// # Panics
fn svg_zoom_pumps_before_repaint(
    cx: &mut TestAppContext,
    fixture: &ImageFixture,
    visual: &mut VisualTestContext,
    id: &Entity<ImageViewer>,
) {
    let first = id.read_with(cx, |viewer, _| (viewer.format(), viewer.requested_width(), viewer.is_fit()));
    assert_eq!(first.0, Some(ImageFormat::Svg));
    assert!(first.2);
    assert!((320..=2400).contains(&first.1), "{}", first.1);
    let calls_after_first = fixture.read_image_calls.lock().expect("fixture assertion").len();
    visual.update(|window, cx| window.press("+", cx));
    settle(cx);
    let immediate = id.read_with(cx, |viewer, _| viewer.requested_width());
    let immediate_calls = fixture.read_image_calls.lock().expect("fixture assertion").len();
    assert!(
        immediate_calls > calls_after_first,
        "zoom key pumps SVG reload before repaint: first={first:?} immediate={immediate}"
    );
    draw(visual, cx);
    let after_zoom = id.read_with(cx, |viewer, _| viewer.requested_width());
    let scale_after = id.read_with(cx, |viewer, _| viewer.zoom_scale());
    let calls_now = fixture.read_image_calls.lock().expect("fixture assertion").clone();
    assert!(
        calls_now.len() > calls_after_first,
        "first={first:?} after={after_zoom} scale={scale_after} calls={calls_now:?}"
    );
    assert_ne!(after_zoom, first.1);
}
/// # Panics
fn svg_small_change_is_throttled(
    cx: &mut TestAppContext,
    fixture: &ImageFixture,
    visual: &mut VisualTestContext,
) {
    let stable_calls = fixture.read_image_calls.lock().expect("fixture assertion").len();
    draw(visual, cx);
    settle(cx);
    assert_eq!(
        fixture.read_image_calls.lock().expect("fixture assertion").len(),
        stable_calls,
        "width change <= 32px is throttled"
    );
}
/// # Panics
fn svg_widths_clamp(
    cx: &mut TestAppContext,
    fixture: &ImageFixture,
    visual: &mut VisualTestContext,
    id: &Entity<ImageViewer>,
) {
    for _ in 0..40 {
        visual.update(|window, cx| window.press("+", cx));
    }
    settle(cx);
    draw(visual, cx);
    assert_eq!(id.read_with(cx, |viewer, _| viewer.requested_width()), geometry::MAX_SVG_WIDTH);
    for _ in 0..80 {
        visual.update(|window, cx| window.press("-", cx));
    }
    settle(cx);
    draw(visual, cx);
    let after_out = id.read_with(cx, |viewer, _| viewer.requested_width());
    assert!((geometry::MIN_SVG_WIDTH..geometry::MAX_SVG_WIDTH).contains(&after_out), "after_out={after_out}");
    let calls = fixture.read_image_calls.lock().expect("fixture assertion").clone();
    assert!(calls.iter().any(|(path, width)| path == "vector.svg" && *width == geometry::MAX_SVG_WIDTH));
    assert!(calls.iter().any(|(path, width)| path == "vector.svg" && *width == after_out));
}
#[gpui_kit::test]
fn image_errors_retry_and_invalid_frames_are_clean(cx: &mut TestAppContext) {
    image_errors_body(cx);
}
/// # Panics
fn image_errors_body(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    fixture.fail_image.store(true, Ordering::SeqCst);
    let handle = launch(cx, &fixture, "bad.png");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let id = viewer(handle, cx);
    assert_eq!(
        id.read_with(cx, |viewer, _| viewer.error_text().map(str::to_string)),
        Some("fixture decode failed".into())
    );
    assert!(!id.read_with(cx, |viewer, _| viewer.image_loaded()));
    visual.update(|window, _cx| {
        let error = window.find("image-error").label().unwrap_or_default().to_string();
        assert!(error.contains("bad.png: fixture decode failed"), "{error}");
    });
    fixture.fail_image.store(false, Ordering::SeqCst);
    visual.update(|window, cx| window.click("image-retry", cx));
    settle(cx);
    assert!(id.read_with(cx, |viewer, _| viewer.image_loaded() && viewer.error_text().is_none()));
    fixture.empty_frames.store(true, Ordering::SeqCst);
    visual.update(|window, cx| window.click("image-reload", cx));
    settle(cx);
    let empty =
        id.read_with(cx, |viewer, _| (viewer.image_loaded(), viewer.error_text().map(str::to_string)));
    assert_eq!(empty, (false, Some("Image has no frames".into())));
    fixture.empty_frames.store(false, Ordering::SeqCst);
    handle
        .update(cx, |_, window, cx| id.update(cx, |viewer, cx| viewer.reload(window, cx)))
        .expect("fixture assertion");
    settle(cx);
    assert!(id.read_with(cx, |viewer, _| viewer.image_loaded()));
}
#[gpui_kit::test]
fn image_pane_visibility_follows_tab_focus_and_reloads_when_shown_again(cx: &mut TestAppContext) {
    image_pane_visibility_body(cx);
}
/// # Panics
fn image_pane_visibility_body(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    let handle = launch(cx, &fixture, "pic.png");
    let id = viewer(handle, cx);
    let first_calls = fixture.read_image_calls.lock().expect("fixture assertion").len();
    handle
        .update(cx, |this, window, cx| this.open_file("doc.md".into(), window, cx))
        .expect("fixture assertion");
    settle(cx);
    assert!(!id.read_with(cx, |viewer, _| viewer.image_loaded()));
    assert_eq!(fixture.read_image_calls.lock().expect("fixture assertion").len(), first_calls);
    handle
        .update(cx, |this, window, cx| this.open_file("pic.png".into(), window, cx))
        .expect("fixture assertion");
    settle(cx);
    assert!(id.read_with(cx, |viewer, _| viewer.image_loaded()));
    assert_eq!(fixture.read_image_calls.lock().expect("fixture assertion").len(), first_calls + 1);
}
#[gpui_kit::test]
fn reader_kinds_render_html_pdf_and_source_without_image_leaks(cx: &mut TestAppContext) {
    reader_kinds_body(cx);
}
/// # Panics
fn reader_kinds_body(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    let handle = launch(cx, &fixture, "page.html");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    assert_active_tab(cx, handle, FileKind::Html, View::Reading, false, false);
    open_reader_tab(cx, handle, "doc.pdf");
    assert_active_tab(cx, handle, FileKind::Pdf, View::Reading, true, false);
    open_reader_tab(cx, handle, "read.txt");
    assert_active_tab(cx, handle, FileKind::Source, View::Source, false, false);
    open_reader_tab(cx, handle, "doc.md");
    assert_active_tab(cx, handle, FileKind::Markdown, View::Live, false, false);
}
/// # Panics
fn open_reader_tab(cx: &mut TestAppContext, handle: WindowHandle<Workspace>, path: &str) {
    handle.update(cx, |this, window, cx| this.open_file(path.into(), window, cx)).expect("fixture assertion");
    settle(cx);
}
/// # Panics
fn assert_active_tab(
    cx: &TestAppContext,
    handle: WindowHandle<Workspace>,
    kind: FileKind,
    view: View,
    pdf: bool,
    image: bool,
) {
    handle
        .read_with(cx, |this, _| {
            let tab = this.tabs.get(this.active).expect("active tab");
            assert_eq!(tab.document.kind, kind);
            assert!(tab.view == view);
            assert_eq!(tab.pdf.is_some(), pdf);
            assert_eq!(tab.image.is_some(), image);
        })
        .expect("fixture assertion");
}
#[gpui_kit::test]
fn reading_view_renders_embeds_caches_inline_card_and_opens_viewer(cx: &mut TestAppContext) {
    reading_embeds_body(cx);
}
/// # Panics
fn reading_embeds_body(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new(
        "Intro paragraph.\n\n![[pic.png|240]]\n\nInline ![alt](https://tracker.invalid/a.png) and [[note]].\n",
    ));
    let handle = open_reading_view(cx, &fixture, "doc.md");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let card = first_inline_card(cx, handle);
    assert_inline_card_loaded(cx, &card);
    assert_inline_card_cached_and_clicked(cx, &fixture, &mut visual, handle);
}
/// # Panics
fn open_reading_view(
    cx: &mut TestAppContext,
    fixture: &Arc<ImageFixture>,
    path: &str,
) -> WindowHandle<Workspace> {
    let handle = launch(cx, fixture, path);
    handle
        .update(cx, |this, _window, cx| {
            this.set_view(0, View::Reading, cx);
            cx.notify();
        })
        .expect("fixture assertion");
    handle
}
/// # Panics
fn first_inline_card(
    cx: &TestAppContext,
    handle: WindowHandle<Workspace>,
) -> Entity<crate::image_viewer::InlineImageCard> {
    handle
        .read_with(cx, |this, _| this.tabs.first().expect("first tab").inline_images.values().next().cloned())
        .expect("workspace read")
        .expect("inline card")
}
/// # Panics
fn assert_inline_card_loaded(cx: &TestAppContext, card: &Entity<crate::image_viewer::InlineImageCard>) {
    assert_eq!(
        card.read_with(cx, |card, _| card.resolved_path().map(str::to_string)),
        Some("pic.png".into())
    );
    assert!(card.read_with(cx, |card, _| card.has_image() && card.error_text().is_none()));
    assert_eq!(card.read_with(cx, |card, _| (card.epoch(), card.generation())), (1, 1));
}
/// # Panics
fn assert_inline_card_cached_and_clicked(
    cx: &mut TestAppContext,
    fixture: &Arc<ImageFixture>,
    visual: &mut VisualTestContext,
    handle: WindowHandle<Workspace>,
) {
    let resolves = fixture.resolve_calls.lock().expect("fixture assertion").len();
    assert_eq!(resolves, 1);
    draw(visual, cx);
    assert_eq!(
        fixture.resolve_calls.lock().expect("fixture assertion").len(),
        resolves,
        "inline card is cached across frames"
    );
    let widths: Vec<u32> =
        fixture.read_image_calls.lock().expect("fixture assertion").iter().map(|(_, w)| *w).collect();
    assert!(widths.iter().all(|w| (64..=720).contains(w)), "{widths:?}");
    visual.update(|window, cx| window.click("inline-image-card-0-1", cx));
    settle(cx);
    handle
        .read_with(cx, |this, _| {
            assert_eq!(this.tabs.len(), 2);
            assert_eq!(this.tabs.get(this.active).expect("active tab").document.path, "pic.png");
            assert!(this.tabs.get(this.active).expect("active tab").image.is_some());
        })
        .expect("fixture assertion");
}
#[gpui_kit::test]
fn reading_view_missing_and_corrupt_inline_images_render_error_captions(cx: &mut TestAppContext) {
    reading_missing_body(cx);
}
/// # Panics
fn reading_missing_body(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("![[missing.png]]\n\n![[corrupt.png]]\n"));
    fixture.empty_frames.store(true, Ordering::SeqCst);
    let handle = open_reading_view(cx, &fixture, "doc.md");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let cards = handle
        .read_with(cx, |this, _| {
            this.tabs.first().expect("first tab").inline_images.values().cloned().collect::<Vec<_>>()
        })
        .expect("workspace read");
    assert_eq!(cards.len(), 2);
    let texts: Vec<_> = cards
        .iter()
        .map(|card| card.read_with(cx, |card, _| card.error_text().map(str::to_string)))
        .collect();
    assert!(
        texts.iter().any(|text| text.as_deref().unwrap_or_default().contains("Image not found: missing.png")),
        "{texts:?}"
    );
    assert!(texts.iter().all(|text| text.is_some()), "{texts:?}");
    visual.update(|window, cx| window.render_frame(cx));
}
#[gpui_kit::test]
fn image_scheme_click_and_live_pill_fallback_open_the_viewer(cx: &mut TestAppContext) {
    scheme_click_body(cx);
}
/// # Panics
fn scheme_click_body(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("![[pic.png]]\n"));
    let handle = launch(cx, &fixture, "doc.md");
    scheme_click_opens_viewer(cx, handle);
    live_pill_fallback_opens_viewer(cx);
    follow_image_errors(cx, handle, &fixture);
    follow_link_missing_note(cx, handle, &fixture);
    follow_link_service_error(cx, handle, &fixture);
    follow_link_outside_and_web(cx, handle);
}
/// # Panics
fn scheme_click_opens_viewer(cx: &mut TestAppContext, handle: WindowHandle<Workspace>) {
    handle
        .update(cx, |this, window, cx| this.follow_reading_link("lapis-image:pic.png", window, cx))
        .expect("fixture assertion");
    settle(cx);
    assert_eq!(
        handle
            .read_with(cx, |this, _| this.tabs.get(this.active).expect("active tab").document.path.clone())
            .expect("workspace read"),
        "pic.png"
    );
}
/// # Panics
fn live_pill_fallback_opens_viewer(cx: &mut TestAppContext) {
    let fixture_pill = Arc::new(ImageFixture::new("![[pill.png]]\n"));
    let pill = launch(cx, &fixture_pill, "note.md");
    pill.update(cx, |this, window, cx| this.follow_link("pill.png".into(), true, window, cx))
        .expect("fixture assertion");
    settle(cx);
    assert_eq!(
        pill.read_with(cx, |this, _| this.tabs.get(this.active).expect("active tab").document.path.clone())
            .expect("workspace read"),
        "pill.png"
    );
    assert!(
        fixture_pill
            .resolve_calls
            .lock()
            .expect("fixture assertion")
            .iter()
            .any(|(from, target)| from == "note.md" && target == "pill.png")
    );
}
/// # Panics
fn follow_image_errors(
    cx: &mut TestAppContext,
    handle: WindowHandle<Workspace>,
    fixture: &Arc<ImageFixture>,
) {
    fixture.resolve_none.store(true, Ordering::SeqCst);
    handle
        .update(cx, |this, window, cx| this.follow_image("doc.md".into(), "gone.png".into(), window, cx))
        .expect("fixture assertion");
    settle(cx);
    assert!(
        handle
            .read_with(cx, |this, _| this.error && this.status.contains("No image matches gone.png"))
            .expect("fixture assertion")
    );
    fixture.resolve_error.store(true, Ordering::SeqCst);
    handle
        .update(cx, |this, window, cx| this.follow_image("doc.md".into(), "bad.png".into(), window, cx))
        .expect("fixture assertion");
    settle(cx);
    assert!(
        handle
            .read_with(cx, |this, _| this.error && this.status.contains("ambiguous image target"))
            .expect("fixture assertion")
    );
}
/// # Panics
fn follow_link_missing_note(
    cx: &mut TestAppContext,
    handle: WindowHandle<Workspace>,
    fixture: &Arc<ImageFixture>,
) {
    fixture.resolve_error.store(false, Ordering::SeqCst);
    fixture.resolve_none.store(true, Ordering::SeqCst);
    handle
        .update(cx, |this, window, cx| this.follow_link("gone.png".into(), true, window, cx))
        .expect("fixture assertion");
    settle(cx);
    assert!(
        handle
            .read_with(cx, |this, _| this.error && this.status.contains("No note matches gone.png"))
            .expect("fixture assertion")
    );
}
/// # Panics
fn follow_link_service_error(
    cx: &mut TestAppContext,
    handle: WindowHandle<Workspace>,
    fixture: &Arc<ImageFixture>,
) {
    fixture.resolve_link_error.store(true, Ordering::SeqCst);
    handle
        .update(cx, |this, window, cx| this.follow_link("gone.png".into(), true, window, cx))
        .expect("fixture assertion");
    settle(cx);
    assert!(
        handle
            .read_with(cx, |this, _| this.error && this.status.contains("fixture link failure"))
            .expect("fixture assertion")
    );
}
/// # Panics
fn follow_link_outside_and_web(cx: &mut TestAppContext, handle: WindowHandle<Workspace>) {
    handle
        .update(cx, |this, window, cx| this.follow_link("../../outside.md".into(), false, window, cx))
        .expect("fixture assertion");
    assert!(
        handle
            .read_with(cx, |this, _| this.error && this.status.contains("points outside the vault"))
            .expect("fixture assertion")
    );
    handle
        .update(cx, |this, window, cx| {
            this.follow_link("https://example.invalid/page".into(), false, window, cx)
        })
        .expect("fixture assertion");
    assert!(
        handle
            .read_with(cx, |this, _| !this.error && this.status.starts_with("Opened "))
            .expect("fixture assertion")
    );
}
#[gpui_kit::test]
fn standalone_viewer_loading_state_and_unfocused_key_guard(cx: &mut TestAppContext) {
    standalone_loading_body(cx);
}
/// # Panics
fn standalone_loading_body(cx: &mut TestAppContext) {
    init_app(cx);
    let fixture = Arc::new(ImageFixture::new("unused"));
    let concrete: Arc<ImageFixture> = Arc::clone(&fixture);
    let services: Arc<dyn WorkspaceServices> = concrete;
    let handle = cx.add_window(move |window, cx| ImageViewer::new("pic.png".into(), services, window, cx));
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.update(|window, cx| window.render_frame(cx));
    visual.update(|window, _cx| {
        let loading = window.find("image-loading").label().unwrap_or_default().to_string();
        assert!(loading.contains("Loading image"), "{loading}");
        assert_eq!(window.find("image-format").label(), Some("IMAGE"));
        assert_eq!(window.find("image-dimensions").label(), Some("…"));
        assert_eq!(window.find("image-size").label(), Some("…"));
    });
    visual.update(|window, cx| window.press("+", cx));
    handle
        .read_with(cx, |viewer, _| {
            assert!(viewer.is_fit());
            assert!(!viewer.image_loaded());
        })
        .expect("viewer state");
}
#[gpui_kit::test]
fn viewer_viewport_svg_fit_scale_and_stop_epoch_are_observable(cx: &mut TestAppContext) {
    viewport_body(cx);
}
/// # Panics
fn viewport_body(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    let handle = launch(cx, &fixture, "vector.svg");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let id = viewer(handle, cx);
    handle
        .update(cx, |_, window, cx| {
            id.update(cx, |viewer, cx| {
                viewer.set_viewport(800., 600., 1.0);
                assert_eq!(viewer.viewport(), (800., 600.));
                assert_eq!(viewer.scale_factor(), 1.0);
                assert_eq!(viewer.svg_width(), 800.0);
                let expected = geometry::fit_svg_width((800, 800), (800., 600.)) / 800.0;
                assert!(
                    (viewer.zoom_scale() - expected).abs() < 0.0001,
                    "expected fit scale {expected}, got {}",
                    viewer.zoom_scale()
                );
                let scale_epoch = viewer.epoch();
                viewer.pump_after_scale_change_for_test(1000, window, cx);
                assert_eq!(viewer.requested_width(), 552);
                assert_eq!(viewer.epoch(), scale_epoch + 1);
                let before = viewer.epoch();
                viewer.set_visible(false, window, cx);
                assert_eq!(viewer.epoch(), before + 1);
                assert_eq!(viewer.svg_width(), 0.0);
            });
        })
        .expect("fixture assertion");
}
#[gpui_kit::test]
fn actual_size_resets_fitted_large_image_to_100_percent(cx: &mut TestAppContext) {
    actual_size_body(cx);
}
/// # Panics
fn actual_size_body(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    fixture.huge_frame.store(true, Ordering::SeqCst);
    let handle = launch(cx, &fixture, "huge.png");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let id = viewer(handle, cx);
    visual.update(|window, cx| window.press("f", cx));
    assert!(
        id.read_with(cx, |viewer, _| viewer.is_fit() && viewer.zoom_scale() < 0.5),
        "fit mode downscales oversized image"
    );
    visual.update(|window, cx| window.press("0", cx));
    assert!(
        id.read_with(cx, |viewer, _| !viewer.is_fit() && viewer.zoom_scale() == 1.0),
        "actual size resets fit zoom to 100%"
    );
}

//! Headless GPUI image viewer, inline card and Reading-view embed tests.
use super::*;
use crate::image_viewer::{ImageViewer, frames, geometry};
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

/// Checks zoom, fit, SVG width, inline width and scroll math bounds.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[test]
fn zoom_fit_svg_and_scroll_math_are_bounded() {
    assert_eq!(geometry::clamp_zoom(0.1), geometry::MIN_ZOOM);
    assert_eq!(geometry::clamp_zoom(99.0), geometry::MAX_ZOOM);
    assert_eq!(geometry::clamp_zoom(f32::NAN), 1.0);
    assert_eq!(geometry::clamp_zoom(2.5), 2.5);
    assert_eq!(geometry::fit_scale((10, 10), (800., 600.)), 1.0);
    let fitted = geometry::fit_scale((2000, 1000), (1000., 800.));
    assert!((fitted - 0.476).abs() < 0.002, "{fitted}");
    assert_eq!(geometry::fit_scale((0, 10), (800., 600.)), 1.0);
    assert_eq!(geometry::fit_svg_width((100, 100), (800., 600.)), 552.0);
    assert_eq!(geometry::fit_svg_width((100, 1), (800., 600.)), 752.0);
    assert_eq!(geometry::fit_svg_width((0, 1), (800., 600.)), 1.0);
    assert_eq!(geometry::svg_raster_width(10., 1.), geometry::MIN_SVG_WIDTH);
    assert_eq!(geometry::svg_raster_width(9000., 1.), geometry::MAX_SVG_WIDTH);
    assert_eq!(geometry::svg_raster_width(800., 1.5), 1200);
    assert_eq!(geometry::svg_raster_width(f32::NAN, 1.), geometry::MIN_SVG_WIDTH);
    assert_eq!(geometry::inline_width(None), geometry::INLINE_MAX_WIDTH);
    assert_eq!(geometry::inline_width(Some(1)), geometry::INLINE_MIN_WIDTH);
    assert_eq!(geometry::inline_width(Some(9999)), geometry::INLINE_MAX_WIDTH);
    assert_eq!(geometry::inline_width(Some(320)), 320);
    assert_eq!(geometry::scrolled_offset((-50., -80.), (200., 100.), 20., -10.), (-70., -70.));
    assert_eq!(geometry::scrolled_offset((0., 0.), (100., 100.), -50., -50.), (0., 0.));
    assert_eq!(geometry::scrolled_offset((-200., -200.), (-50., -50.), -10., 10.), (-50., -50.));
    assert_eq!(geometry::zoom_percent_label(1.0), "100%");
    assert_eq!(geometry::zoom_percent_label(0.5), "50%");
}

/// Checks format badges and human-readable byte ranges.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[test]
fn format_badges_and_human_bytes_cover_all_ranges() {
    let cases = [
        (ImageFormat::Jpeg, "JPG"),
        (ImageFormat::Png, "PNG"),
        (ImageFormat::Webp, "WEBP"),
        (ImageFormat::Gif, "GIF"),
        (ImageFormat::Svg, "SVG"),
    ];
    for (format, badge) in cases {
        assert_eq!(geometry::format_badge(format), badge);
    }
    assert_eq!(geometry::human_bytes(0), "0 B");
    assert_eq!(geometry::human_bytes(1023), "1023 B");
    assert_eq!(geometry::human_bytes(1024), "1.0 KB");
    assert_eq!(geometry::human_bytes(1536), "1.5 KB");
    assert_eq!(geometry::human_bytes(1024 * 1024), "1.0 MB");
    assert_eq!(geometry::human_bytes(1024 * 1024 + 512 * 1024), "1.5 MB");
    assert_eq!(geometry::human_bytes(1024 * 1024 * 1024), "1.0 GB");
    assert_eq!(geometry::human_bytes(1024 * 1024 * 1024 + 512 * 1024 * 1024), "1.5 GB");
}

/// Checks BGRA frame conversion preserves bytes and delays and rejects bad frames.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[test]
fn frame_conversion_preserves_bytes_delays_and_rejects_bad_frames() {
    let first = ImageFrame { width: 2, height: 1, delay_ms: 100, bgra: vec![1, 2, 3, 4, 5, 6, 7, 8] };
    let second = ImageFrame { width: 2, height: 1, delay_ms: 20, bgra: vec![9, 10, 11, 12, 13, 14, 15, 16] };
    let image = frames::render_image(vec![first, second]).expect("valid frames");
    assert_eq!(image.frame_count(), 2);
    assert_eq!(image.size(0).width, gpui_kit::DevicePixels(2));
    assert_eq!(image.as_bytes(0), Some([1u8, 2, 3, 4, 5, 6, 7, 8].as_slice()));
    assert_eq!(image.as_bytes(1), Some([9u8, 10, 11, 12, 13, 14, 15, 16].as_slice()));
    assert_eq!(image.delay(0), image::Delay::from_numer_denom_ms(100, 1));
    assert_eq!(image.delay(1), image::Delay::from_numer_denom_ms(20, 1));
    let empty = frames::render_image(vec![]);
    assert_eq!(empty.err().as_deref(), Some("Image has no frames"));
    let bad = frames::render_image(vec![ImageFrame { width: 2, height: 2, delay_ms: 1, bgra: vec![0; 4] }]);
    assert_eq!(bad.err().as_deref(), Some("Invalid image frame dimensions"));
}

/// Checks an image tab loads GIF metadata, stays read-only and clears on hide.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[gpui_kit::test]
fn image_tab_loads_metadata_is_readonly_and_clears_on_hide(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    fixture.truncated.store(true, Ordering::SeqCst);
    let handle = launch(cx, &fixture, "anim.gif");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let id = viewer(handle, cx);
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
    handle
        .read_with(cx, |this, _| {
            let tab = this.tabs.get(this.active).expect("active tab");
            assert_eq!(tab.document.kind, FileKind::Image);
            assert!(tab.document.readonly);
            assert!(tab.view == View::Reading);
            assert!(tab.document.text.is_empty());
        })
        .expect("fixture assertion");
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

/// Checks viewer toolbar controls, keyboard zoom, backdrop, reload and scrolling.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[gpui_kit::test]
fn image_viewer_keys_toolbar_backdrop_reload_and_scroll(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    fixture.large_frame.store(true, Ordering::SeqCst);
    let handle = launch(cx, &fixture, "pic.png");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let id = viewer(handle, cx);
    let calls = || fixture.read_image_calls.lock().expect("fixture assertion").len();
    let before = calls();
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
    draw(&mut visual, cx);
    visual.update(|window, cx| window.press("b", cx));
    assert!(!id.read_with(cx, |viewer, _| viewer.checkerboard_enabled()));
    visual.update(|window, cx| window.click("image-reload", cx));
    settle(cx);
    assert_eq!(calls(), before + 1);
    assert!(id.read_with(cx, |viewer, _| viewer.generation() >= 1));
    visual.update(|window, cx| window.press("f", cx));
    assert!(id.read_with(cx, |viewer, _| viewer.is_fit()));
    visual.update(|window, cx| window.press("0", cx));
    assert!(id.read_with(cx, |viewer, _| viewer.zoom_scale() == 1.0));
    visual.update(|window, cx| window.press("=", cx));
    assert!(id.read_with(cx, |viewer, _| viewer.zoom_scale() > 1.0));
    visual.update(|window, cx| window.press("-", cx));
    for _ in 0..40 {
        visual.update(|window, cx| window.press("+", cx));
    }
    assert_eq!(id.read_with(cx, |viewer, _| viewer.zoom_scale()), geometry::MAX_ZOOM);
    for _ in 0..40 {
        visual.update(|window, cx| window.press("-", cx));
    }
    assert_eq!(id.read_with(cx, |viewer, _| viewer.zoom_scale()), geometry::MIN_ZOOM);
    visual.update(|window, cx| window.press("z", cx));
    visual.update(|window, cx| window.press("cmd-+", cx));
    visual.update(|window, cx| window.press("ctrl-+", cx));
    visual.update(|window, cx| window.press("alt-+", cx));
    assert_eq!(id.read_with(cx, |viewer, _| viewer.zoom_scale()), geometry::MIN_ZOOM);
    for _ in 0..40 {
        visual.update(|window, cx| window.press("+", cx));
    }
    draw(&mut visual, cx);
    let offset_before = id.read_with(cx, |viewer, _| viewer.scroll_offset());
    visual.update(|window, cx| window.press("right", cx));
    let offset_after = id.read_with(cx, |viewer, _| viewer.scroll_offset());
    assert!(offset_after.0 < offset_before.0, "{offset_before:?} -> {offset_after:?}");
    visual.update(|window, cx| window.press("left", cx));
    visual.update(|window, cx| window.press("down", cx));
    visual.update(|window, cx| window.press("up", cx));
}

/// Checks SVG re-rasterization on width changes, throttling and width clamps.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[gpui_kit::test]
fn svg_viewer_rerasterizes_when_width_changes_and_clamps(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    let handle = launch(cx, &fixture, "vector.svg");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let id = viewer(handle, cx);
    let first = id.read_with(cx, |viewer, _| (viewer.format(), viewer.requested_width(), viewer.is_fit()));
    assert_eq!(first.0, Some(ImageFormat::Svg));
    assert!(first.2);
    assert!((320..=2400).contains(&first.1), "{}", first.1);
    let calls_after_first = fixture.read_image_calls.lock().expect("fixture assertion").len();
    visual.update(|window, cx| window.press("+", cx));
    settle(cx);
    draw(&mut visual, cx);
    let after_zoom = id.read_with(cx, |viewer, _| viewer.requested_width());
    let scale_after = id.read_with(cx, |viewer, _| viewer.zoom_scale());
    let calls_now = fixture.read_image_calls.lock().expect("fixture assertion").clone();
    assert!(
        calls_now.len() > calls_after_first,
        "first={first:?} after={after_zoom} scale={scale_after} calls={calls_now:?}"
    );
    assert_ne!(after_zoom, first.1);
    let stable_calls = fixture.read_image_calls.lock().expect("fixture assertion").len();
    draw(&mut visual, cx);
    settle(cx);
    assert_eq!(
        fixture.read_image_calls.lock().expect("fixture assertion").len(),
        stable_calls,
        "width change <= 32px is throttled"
    );
    for _ in 0..40 {
        visual.update(|window, cx| window.press("+", cx));
    }
    settle(cx);
    draw(&mut visual, cx);
    assert_eq!(id.read_with(cx, |viewer, _| viewer.requested_width()), geometry::MAX_SVG_WIDTH);
    for _ in 0..80 {
        visual.update(|window, cx| window.press("-", cx));
    }
    settle(cx);
    draw(&mut visual, cx);
    let after_out = id.read_with(cx, |viewer, _| viewer.requested_width());
    assert!((geometry::MIN_SVG_WIDTH..geometry::MAX_SVG_WIDTH).contains(&after_out), "after_out={after_out}");
    let calls = fixture.read_image_calls.lock().expect("fixture assertion").clone();
    assert!(calls.iter().any(|(path, width)| path == "vector.svg" && *width == geometry::MAX_SVG_WIDTH));
    assert!(calls.iter().any(|(path, width)| path == "vector.svg" && *width == after_out));
}

/// Checks decode and invalid-frame errors render cleanly and retry recovers.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[gpui_kit::test]
fn image_errors_retry_and_invalid_frames_are_clean(cx: &mut TestAppContext) {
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

/// Checks image pane visibility follows active tabs and reloads when shown again.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[gpui_kit::test]
fn image_pane_visibility_follows_tab_focus_and_reloads_when_shown_again(cx: &mut TestAppContext) {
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

/// Checks HTML, PDF, source and Markdown tabs keep their expected reader surfaces.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[gpui_kit::test]
fn reader_kinds_render_html_pdf_and_source_without_image_leaks(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("unused"));
    let handle = launch(cx, &fixture, "page.html");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    handle
        .read_with(cx, |this, _| {
            let tab = this.tabs.get(this.active).expect("active tab");
            assert_eq!(tab.document.kind, FileKind::Html);
            assert!(tab.view == View::Reading);
            assert!(tab.image.is_none());
        })
        .expect("fixture assertion");
    handle
        .update(cx, |this, window, cx| this.open_file("doc.pdf".into(), window, cx))
        .expect("fixture assertion");
    settle(cx);
    handle
        .read_with(cx, |this, _| {
            let tab = this.tabs.get(this.active).expect("active tab");
            assert_eq!(tab.document.kind, FileKind::Pdf);
            assert!(tab.view == View::Reading);
            assert!(tab.pdf.is_some());
            assert!(tab.image.is_none());
        })
        .expect("fixture assertion");
    handle
        .update(cx, |this, window, cx| this.open_file("read.txt".into(), window, cx))
        .expect("fixture assertion");
    settle(cx);
    handle
        .read_with(cx, |this, _| {
            let tab = this.tabs.get(this.active).expect("active tab");
            assert_eq!(tab.document.kind, FileKind::Source);
            assert!(tab.view == View::Source);
        })
        .expect("fixture assertion");
    handle
        .update(cx, |this, window, cx| this.open_file("doc.md".into(), window, cx))
        .expect("fixture assertion");
    settle(cx);
    handle
        .read_with(cx, |this, _| {
            assert_eq!(this.tabs.get(this.active).expect("active tab").document.kind, FileKind::Markdown);
            assert!(this.tabs.get(this.active).expect("active tab").view == View::Live);
        })
        .expect("fixture assertion");
}

/// Checks Reading view sanitizes embeds, caches inline cards and opens the viewer.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[gpui_kit::test]
fn reading_view_renders_embeds_caches_inline_card_and_opens_viewer(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new(
        "Intro paragraph.\n\n![[pic.png|240]]\n\nInline ![alt](https://tracker.invalid/a.png) and [[note]].\n",
    ));
    let handle = launch(cx, &fixture, "doc.md");
    handle
        .update(cx, |this, _window, cx| {
            this.set_view(0, View::Reading, cx);
            cx.notify();
        })
        .expect("fixture assertion");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual, cx);
    let card = handle
        .read_with(cx, |this, _| this.tabs.first().expect("first tab").inline_images.values().next().cloned())
        .expect("workspace read")
        .expect("inline card");
    assert_eq!(
        card.read_with(cx, |card, _| card.resolved_path().map(str::to_string)),
        Some("pic.png".into())
    );
    assert!(card.read_with(cx, |card, _| card.has_image() && card.error_text().is_none()));
    let resolves = fixture.resolve_calls.lock().expect("fixture assertion").len();
    assert_eq!(resolves, 1);
    draw(&mut visual, cx);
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

/// Checks missing and corrupt inline images produce clean error captions.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[gpui_kit::test]
fn reading_view_missing_and_corrupt_inline_images_render_error_captions(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("![[missing.png]]\n\n![[corrupt.png]]\n"));
    fixture.empty_frames.store(true, Ordering::SeqCst);
    let handle = launch(cx, &fixture, "doc.md");
    handle
        .update(cx, |this, _window, cx| {
            this.set_view(0, View::Reading, cx);
            cx.notify();
        })
        .expect("fixture assertion");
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

/// Checks image scheme clicks and Live pill fallback open the standalone viewer.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[gpui_kit::test]
fn image_scheme_click_and_live_pill_fallback_open_the_viewer(cx: &mut TestAppContext) {
    let fixture = Arc::new(ImageFixture::new("![[pic.png]]\n"));
    let handle = launch(cx, &fixture, "doc.md");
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

/// Checks a direct viewer shows its loading state and ignores unfocused keys.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[gpui_kit::test]
fn standalone_viewer_loading_state_and_unfocused_key_guard(cx: &mut TestAppContext) {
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
    });
    visual.update(|window, cx| window.press("+", cx));
    handle
        .read_with(cx, |viewer, _| {
            assert!(viewer.is_fit());
            assert!(!viewer.image_loaded());
        })
        .expect("viewer state");
}

/// Checks viewer source guards for stable IDs, default icons and no fs access.
///
/// # Panics
/// Panics when fixture setup or assertions fail.
#[test]
fn image_viewer_source_guards_enforce_icons_stable_id_and_no_fs_leaks() {
    let viewer = include_str!("../../image_viewer.rs");
    let inline = include_str!("../../image_viewer/inline.rs");
    assert!(viewer.contains(".id((\"image-viewer-canvas\", self.generation))"), "stable GIF id");
    assert!(viewer.contains("checkerboard"), "checkerboard backdrop");
    assert!(!viewer.contains("gpui_kit::rgb("), "no literal colours");
    let forbidden = ["Image", "FileImage", "ZoomIn", "ZoomOut"];
    for name in forbidden {
        assert!(!viewer.contains(&format!("IconName::{name}")), "forbidden icon {name}");
        assert!(!inline.contains(&format!("IconName::{name}")), "forbidden icon {name}");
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
            if let Some(start) = line.find("IconName::") {
                let rest = &line[start + "IconName::".len()..];
                let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                assert!(allowed.contains(&name.as_str()), "non-default icon {name}");
            }
        }
    }
    let render = include_str!("../render.rs");
    assert!(!render.contains("std::fs") && !render.contains("File::open"));
}

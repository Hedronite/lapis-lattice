//! Pure viewport, zoom and label math for the image viewer and inline cards.
use crate::services::ImageFormat;

/// Smallest manual zoom factor.
pub(crate) const MIN_ZOOM: f32 = 0.25;
/// Largest manual zoom factor.
pub(crate) const MAX_ZOOM: f32 = 8.0;
/// Manual zoom step for the keyboard and toolbar buttons.
pub(crate) const ZOOM_STEP: f32 = 0.25;
/// Smallest SVG raster width requested from the host decoder.
pub(crate) const MIN_SVG_WIDTH: u32 = 320;
/// Largest SVG raster width requested from the host decoder.
pub(crate) const MAX_SVG_WIDTH: u32 = 2400;
/// A rendered-width change larger than this re-rasters an SVG.
pub(crate) const SVG_RELOAD_DELTA: u32 = 32;
/// Inline card width bounds in logical pixels.
pub(crate) const INLINE_MIN_WIDTH: u32 = 64;
/// Largest inline card width in logical pixels.
pub(crate) const INLINE_MAX_WIDTH: u32 = 720;
/// Space kept between the image and the viewport edges in Fit mode.
pub(crate) const FIT_PADDING: f32 = 48.0;

/// Clamps a manual zoom factor to `[0.25, 8.0]`, mapping non-finite input to 100%.
pub(crate) fn clamp_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() { zoom.clamp(MIN_ZOOM, MAX_ZOOM) } else { 1.0 }
}

/// Fits an image inside the viewport while preserving aspect ratio and never
/// upscaling a tiny image above 100%.
pub(crate) fn fit_scale(image: (u32, u32), viewport: (f32, f32)) -> f32 {
    if image.0 == 0 || image.1 == 0 {
        return 1.0;
    }
    let avail_w = (viewport.0 - FIT_PADDING).max(1.0);
    let avail_h = (viewport.1 - FIT_PADDING).max(1.0);
    let scale = (avail_w / image.0 as f32).min(avail_h / image.1 as f32).min(1.0);
    if scale.is_finite() && scale > 0.0 { scale } else { 1.0 }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the rounded width is clamped to 320..=2400 first"
)]
fn rounded_width(value: f32) -> u32 {
    value as u32
}

/// Converts a logical rendered width and display scale into the clamped SVG
/// raster width requested from the host decoder.
pub(crate) fn svg_raster_width(rendered_width: f32, scale_factor: f32) -> u32 {
    let px = rendered_width * scale_factor;
    if !px.is_finite() {
        return MIN_SVG_WIDTH;
    }
    rounded_width(px.round().clamp(MIN_SVG_WIDTH as f32, MAX_SVG_WIDTH as f32))
}

/// Fits an SVG's aspect box inside the viewport without a native-size cap.
pub(crate) fn fit_svg_width(image: (u32, u32), viewport: (f32, f32)) -> f32 {
    if image.0 == 0 || image.1 == 0 {
        return 1.0;
    }
    let avail_w = (viewport.0 - FIT_PADDING).max(1.0);
    let avail_h = (viewport.1 - FIT_PADDING).max(1.0);
    let aspect = image.0 as f32 / image.1 as f32;
    let width = avail_w.min(avail_h * aspect);
    if width.is_finite() && width > 0.0 { width.max(1.0) } else { 1.0 }
}

/// Clamps a scroll offset after applying a positive-screen-direction delta.
pub(crate) fn scrolled_offset(offset: (f32, f32), max: (f32, f32), dx: f32, dy: f32) -> (f32, f32) {
    let max_x = max.0.abs();
    let max_y = max.1.abs();
    let x = (offset.0 - dx).clamp(-max_x, 0.);
    let y = (offset.1 - dy).clamp(-max_y, 0.);
    (x, y)
}

/// Clamps an optional inline width hint to the card's 64..=720 pixel bounds.
pub(crate) fn inline_width(hint: Option<u32>) -> u32 {
    hint.unwrap_or(INLINE_MAX_WIDTH).clamp(INLINE_MIN_WIDTH, INLINE_MAX_WIDTH)
}

/// Toolbar badge text for a decoded image format.
pub(crate) fn format_badge(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Jpeg => "JPG",
        ImageFormat::Png => "PNG",
        ImageFormat::Webp => "WEBP",
        ImageFormat::Gif => "GIF",
        ImageFormat::Svg => "SVG",
    }
}

/// Format label shared by toolbar metadata and accessible names.
pub(crate) fn zoom_percent_label(scale: f32) -> String {
    format!("{:.0}%", scale * 100.0)
}

/// Human-readable file size with one decimal for KB, MB and GB.
pub(crate) fn human_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;
    if bytes < KB {
        format!("{bytes} B")
    } else if bytes < MB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else if bytes < GB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    }
}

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
    (avail_w / image.0 as f32).min(avail_h / image.1 as f32).min(1.0)
}

fn rounded_width(value: f32) -> u32 {
    format!("{:.0}", value.round()).parse().unwrap_or(MIN_SVG_WIDTH)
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
    avail_w.min(avail_h * aspect).max(1.0)
}

/// Whether an SVG should be re-rasterized for the desired width.
pub(crate) fn should_reload_svg(requested: u32, desired: u32, inflight: Option<u32>) -> bool {
    requested.abs_diff(desired) > SVG_RELOAD_DELTA && inflight != Some(desired)
}

/// Whether a viewport update changes the displayed SVG zoom enough to repaint.
pub(crate) fn svg_zoom_changed(format: Option<ImageFormat>, old_scale: f32, new_scale: f32) -> bool {
    format == Some(ImageFormat::Svg) && (new_scale - old_scale).abs() > 0.001
}

/// Computes image display width, height and centered scroll content dimensions.
pub(crate) fn image_layout(
    display_width: f32,
    shape: Option<(u32, u32)>,
    viewport: (f32, f32),
) -> (f32, f32, f32, f32) {
    let width = display_width.max(1.);
    let aspect = shape.map_or(1.0, |(w, h)| if w == 0 { 1.0 } else { h as f32 / w as f32 });
    let height = (width * aspect).max(1.);
    let content_w = (width + FIT_PADDING).max(viewport.0);
    let content_h = (height + FIT_PADDING).max(viewport.1);
    (width, height, content_w, content_h)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// # Panics
    #[test]
    fn fit_and_raster_math_are_bounded() {
        assert_eq!(clamp_zoom(0.1), MIN_ZOOM);
        assert_eq!(clamp_zoom(99.0), MAX_ZOOM);
        assert_eq!(clamp_zoom(f32::NAN), 1.0);
        assert_eq!(clamp_zoom(2.5), 2.5);
        assert_eq!(fit_scale((10, 10), (800., 600.)), 1.0);
        let fitted = fit_scale((2000, 1000), (1000., 800.));
        assert!((fitted - 0.476).abs() < 0.002, "{fitted}");
        let tall = fit_scale((1000, 2000), (800., 600.));
        assert!((tall - 552.0 / 2000.0).abs() < 0.0001, "{tall}");
        assert_eq!(fit_scale((0, 10000), (800., 600.)), 1.0);
        assert_eq!(fit_scale((10000, 0), (800., 600.)), 1.0);
        assert_eq!(fit_scale((0, 10), (800., 600.)), 1.0);
        assert_eq!(fit_svg_width((100, 100), (800., 600.)), 552.0);
        assert_eq!(fit_svg_width((100, 1), (800., 600.)), 752.0);
        assert_eq!(fit_svg_width((0, 1), (800., 600.)), 1.0);
        assert_eq!(fit_svg_width((100, 0), (800., 600.)), 1.0);
        assert_eq!(svg_raster_width(10., 1.), MIN_SVG_WIDTH);
        assert_eq!(svg_raster_width(9000., 1.), MAX_SVG_WIDTH);
        assert_eq!(svg_raster_width(800., 1.5), 1200);
        assert_eq!(svg_raster_width(800.4, 1.0), 800);
        assert_eq!(svg_raster_width(800.6, 1.0), 801);
        assert_eq!(svg_raster_width(f32::NAN, 1.), MIN_SVG_WIDTH);
    }

    /// # Panics
    #[test]
    fn layout_and_svg_decisions_are_bounded() {
        assert!(!should_reload_svg(800, 832, None));
        assert!(should_reload_svg(800, 833, None));
        assert!(!should_reload_svg(800, 833, Some(833)));
        assert!(should_reload_svg(800, 833, Some(800)));
        assert!(svg_zoom_changed(Some(ImageFormat::Svg), 0.0, 0.002));
        assert!(!svg_zoom_changed(Some(ImageFormat::Svg), 0.0, 0.001));
        assert!(!svg_zoom_changed(Some(ImageFormat::Svg), 0.0, 0.0005));
        assert!(!svg_zoom_changed(Some(ImageFormat::Svg), 1.0, 1.0));
        assert!(!svg_zoom_changed(Some(ImageFormat::Png), 0.0, 1.0));
        assert!(!svg_zoom_changed(None, 0.0, 1.0));
        assert_eq!(image_layout(800., Some((400, 300)), (600., 600.)), (800., 600., 848., 648.));
        assert_eq!(image_layout(400., None, (800., 600.)), (400., 400., 800., 600.));
        let degenerate = image_layout(100., Some((0, 300)), (800., 600.));
        assert_eq!((degenerate.0, degenerate.1), (100., 100.));
    }

    /// # Panics
    #[test]
    fn inline_scroll_and_label_math_are_bounded() {
        assert_eq!(inline_width(None), INLINE_MAX_WIDTH);
        assert_eq!(inline_width(Some(1)), INLINE_MIN_WIDTH);
        assert_eq!(inline_width(Some(9999)), INLINE_MAX_WIDTH);
        assert_eq!(inline_width(Some(320)), 320);
        assert_eq!(scrolled_offset((-50., -80.), (200., 100.), 20., -10.), (-70., -70.));
        assert_eq!(scrolled_offset((0., 0.), (100., 100.), -50., -50.), (0., 0.));
        assert_eq!(scrolled_offset((-200., -200.), (-50., -50.), -10., 10.), (-50., -50.));
        assert_eq!(zoom_percent_label(1.0), "100%");
        assert_eq!(zoom_percent_label(0.5), "50%");
    }

    /// # Panics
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
            assert_eq!(format_badge(format), badge);
        }
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1023), "1023 B");
        assert_eq!(human_bytes(1024), "1.0 KB");
        assert_eq!(human_bytes(1536), "1.5 KB");
        assert_eq!(human_bytes(1024 * 1024), "1.0 MB");
        assert_eq!(human_bytes(1024 * 1024 + 512 * 1024), "1.5 MB");
        assert_eq!(human_bytes(1024 * 1024 * 1024), "1.0 GB");
        assert_eq!(human_bytes(1024 * 1024 * 1024 + 512 * 1024 * 1024), "1.5 GB");
    }
}

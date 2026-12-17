//! Bounded, offline image decoder for the desktop shell.
//!
//! Reads no more than `MAX_FILE_BYTES`, checks raster dimensions before
//! decoding, caps animated GIF frames incrementally, and parses SVG with both
//! `usvg` image href resolvers disabled. Output frames are straight-alpha BGRA
//! (`RenderImage` order).

use lapis_desktop::services::ImageData;
use std::path::Path;

type DecodeFn = fn(&Path, u32) -> Result<ImageData, String>;

#[cfg(feature = "desktop")]
const DECODE: DecodeFn = host::decode;

#[cfg(not(feature = "desktop"))]
const DECODE: DecodeFn = reject_image;

pub(crate) fn decode(path: &Path, target_width: u32) -> Result<ImageData, String> {
    DECODE(path, target_width)
}

#[cfg(any(not(feature = "desktop"), test))]
fn reject_image(_path: &Path, _target_width: u32) -> Result<ImageData, String> {
    Err("Image viewing requires a desktop build".into())
}

#[cfg(all(test, not(feature = "desktop")))]
mod tests {
    use super::*;

    #[test]
    fn non_desktop_decode_reports_desktop_build_requirement() {
        assert_eq!(decode(Path::new("x.png"), 0).unwrap_err(), "Image viewing requires a desktop build");
    }
}

#[cfg(feature = "desktop")]
mod host {
    use super::{ImageData, Path};
    use crate::pdf_render::revision;
    use lapis_desktop::services::{ImageFormat, ImageFrame};
    use std::fs::File;
    use std::io::{Cursor, Read};

    const MAX_FILE_BYTES: usize = 25 * 1024 * 1024;
    const MAX_FILE_LIMIT: u64 = 25 * 1024 * 1024 + 1;
    const MAX_STATIC_PIXELS: u64 = 16_000_000;
    const MAX_GIF_FRAME_PIXELS: u64 = 8_000_000;
    const MAX_GIF_FRAMES: usize = 120;
    const MAX_GIF_BYTES: usize = 64 * 1024 * 1024;
    const MAX_SVG_WIDTH: u32 = 2400;
    const MAX_SVG_HEIGHT: u32 = 2400;
    const MAX_SVG_PIXELS: u64 = 16_000_000;
    const MAX_DECODE_ALLOC: u64 = 64 * 1024 * 1024;
    const DEFAULT_DELAY_MS: u32 = 100;
    const MIN_DELAY_MS: u32 = 20;

    pub(crate) fn decode(path: &Path, target_width: u32) -> Result<ImageData, String> {
        let bytes = read_bounded(path)?;
        if is_svg_path(path) {
            return decode_svg(path, &bytes, target_width);
        }
        let detected = image::guess_format(&bytes)
            .map_err(|e| format!("Unsupported or unreadable image format: {e}"))?;
        decode_detected(path, &bytes, detected)
    }

    fn is_svg_path(path: &Path) -> bool {
        path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    }

    fn decode_detected(path: &Path, bytes: &[u8], detected: image::ImageFormat) -> Result<ImageData, String> {
        match detected {
            image::ImageFormat::Gif => decode_gif(path, bytes),
            image::ImageFormat::Jpeg => decode_static(path, bytes, ImageFormat::Jpeg),
            image::ImageFormat::Png => decode_static(path, bytes, ImageFormat::Png),
            image::ImageFormat::WebP => decode_static(path, bytes, ImageFormat::Webp),
            _ => Err("Unsupported image format; open jpg, png, webp, gif or svg".into()),
        }
    }

    fn read_bounded(path: &Path) -> Result<Vec<u8>, String> {
        let file = File::open(path).map_err(|e| format!("Could not open image: {e}"))?;
        let mut bytes = Vec::new();
        file.take(MAX_FILE_LIMIT)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Could not read image: {e}"))?;
        if bytes.len() > MAX_FILE_BYTES {
            return Err(format!("Image exceeds the {} MiB file limit", MAX_FILE_BYTES / (1024 * 1024)));
        }
        if bytes.is_empty() {
            return Err("Image file is empty".into());
        }
        Ok(bytes)
    }

    fn checked_pixels(width: u32, height: u32, max_pixels: u64, label: &str) -> Result<u64, String> {
        let pixels = u64::from(width) * u64::from(height);
        if width == 0 || height == 0 || pixels > max_pixels {
            return Err(format!("{label} exceeds the {max_pixels}-pixel limit ({width}x{height})"));
        }
        Ok(pixels)
    }

    fn swap_rgba_to_bgra(mut pixels: Vec<u8>) -> Vec<u8> {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        pixels
    }

    fn byte_len(bytes: &[u8]) -> u64 {
        bytes.len() as u64
    }

    fn frame_data(width: u32, height: u32, delay_ms: u32, bgra: Vec<u8>) -> ImageFrame {
        ImageFrame { width, height, delay_ms, bgra }
    }

    fn image_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
        image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| format!("Could not read image header: {e}"))?
            .into_dimensions()
            .map_err(|e| format!("Could not read image dimensions: {e}"))
    }

    fn static_image(path: &Path, bytes: &[u8], format: ImageFormat) -> Result<ImageData, String> {
        let (width, height) = image_dimensions(bytes)?;
        checked_pixels(width, height, MAX_STATIC_PIXELS, "image")?;
        let mut reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| format!("Could not read image header: {e}"))?;
        let mut limits = image::Limits::default();
        limits.max_image_width = None;
        limits.max_image_height = None;
        limits.max_alloc = Some(MAX_DECODE_ALLOC);
        reader.limits(limits);
        let decoded = reader.decode().map_err(|e| format!("Could not decode image: {e}"))?;
        let rgba = decoded.to_rgba8();
        let (width, height) = rgba.dimensions();
        let frame = frame_data(width, height, DEFAULT_DELAY_MS, swap_rgba_to_bgra(rgba.into_raw()));
        Ok(ImageData {
            width,
            height,
            format,
            byte_len: byte_len(bytes),
            frames: vec![frame],
            truncated_frames: false,
            revision: revision(path)?,
        })
    }

    fn decode_static(path: &Path, bytes: &[u8], format: ImageFormat) -> Result<ImageData, String> {
        static_image(path, bytes, format)
    }

    enum GifStep {
        Accept,
        Stop,
    }

    #[derive(Default)]
    struct GifBudget {
        frames: usize,
        bytes: usize,
    }

    impl GifBudget {
        fn next(&mut self, frame_bytes: usize) -> GifStep {
            if self.frames >= MAX_GIF_FRAMES || self.bytes.saturating_add(frame_bytes) > MAX_GIF_BYTES {
                return GifStep::Stop;
            }
            self.frames += 1;
            self.bytes = self.bytes.saturating_add(frame_bytes);
            GifStep::Accept
        }
    }

    fn clamp_delay(delay: image::Delay) -> u32 {
        let (numer, denom) = delay.numer_denom_ms();
        let ms = numer / denom;
        if ms == 0 { DEFAULT_DELAY_MS } else { ms.max(MIN_DELAY_MS) }
    }

    enum FrameStep {
        Frame(ImageFrame),
        Stop,
    }

    fn accept_gif_frame(frame: image::Frame, budget: &mut GifBudget) -> Result<FrameStep, String> {
        let (width, height) = frame.buffer().dimensions();
        let pixels = checked_pixels(width, height, MAX_GIF_FRAME_PIXELS, "GIF frame")?;
        let frame_bytes =
            usize::try_from(pixels.saturating_mul(4)).map_err(|_| "GIF frame is too large".to_string())?;
        if matches!(budget.next(frame_bytes), GifStep::Stop) {
            return Ok(FrameStep::Stop);
        }
        let delay_ms = clamp_delay(frame.delay());
        let bgra = swap_rgba_to_bgra(frame.into_buffer().into_raw());
        Ok(FrameStep::Frame(frame_data(width, height, delay_ms, bgra)))
    }

    fn gif_dimensions(decoder: &image::codecs::gif::GifDecoder<Cursor<&[u8]>>) -> Result<(u32, u32), String> {
        use image::ImageDecoder;
        let (canvas_w, canvas_h) = ImageDecoder::dimensions(decoder);
        checked_pixels(canvas_w, canvas_h, MAX_GIF_FRAME_PIXELS, "GIF canvas")?;
        Ok((canvas_w, canvas_h))
    }

    fn collect_gif_frames(
        decoder: image::codecs::gif::GifDecoder<Cursor<&[u8]>>,
    ) -> Result<(Vec<ImageFrame>, bool), String> {
        use image::AnimationDecoder;
        let mut budget = GifBudget::default();
        let mut frames = Vec::new();
        for frame in decoder.into_frames() {
            let frame = frame.map_err(|e| format!("Could not decode GIF frame: {e}"))?;
            match accept_gif_frame(frame, &mut budget)? {
                FrameStep::Frame(data) => frames.push(data),
                FrameStep::Stop => return Ok((frames, true)),
            }
        }
        Ok((frames, false))
    }

    fn decode_gif(path: &Path, bytes: &[u8]) -> Result<ImageData, String> {
        let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes))
            .map_err(|e| format!("Could not read GIF header: {e}"))?;
        let (width, height) = gif_dimensions(&decoder)?;
        let (frames, truncated) = collect_gif_frames(decoder)?;
        if frames.is_empty() {
            return Err("GIF has no decodable frames".into());
        }
        Ok(ImageData {
            width,
            height,
            format: ImageFormat::Gif,
            byte_len: byte_len(bytes),
            frames,
            truncated_frames: truncated,
            revision: revision(path)?,
        })
    }

    fn svg_options() -> usvg::Options<'static> {
        usvg::Options {
            resources_dir: None,
            dpi: 96.0,
            font_family: "Times New Roman".to_string(),
            font_size: 12.0,
            languages: vec!["en".to_string()],
            shape_rendering: usvg::ShapeRendering::default(),
            text_rendering: usvg::TextRendering::default(),
            image_rendering: usvg::ImageRendering::default(),
            default_size: usvg::Size::from_wh(100.0, 100.0).expect("100x100 SVG size is valid"),
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            font_resolver: usvg::FontResolver::default(),
            fontdb: std::sync::Arc::new(usvg::fontdb::Database::new()),
            style_sheet: None,
        }
    }

    fn rounded_dimension(value: f32, label: &str) -> Result<u32, String> {
        if !value.is_finite() {
            return Err(format!("{label} is not finite"));
        }
        if value <= 0.0 {
            return Err(format!("{label} is not positive"));
        }
        if value > 4_294_967_295.0 {
            return Err(format!("{label} is too large"));
        }
        let rounded = value.round();
        if rounded < 1.0 {
            return Err(format!("{label} is smaller than one pixel"));
        }
        format!("{rounded:.0}").parse::<u32>().map_err(|_| format!("{label} cannot be represented"))
    }

    fn svg_caps(width: u32, height: u32) -> Result<(), String> {
        let pixels = u64::from(width) * u64::from(height);
        if pixels > MAX_SVG_PIXELS {
            return Err(format!("SVG render exceeds the {MAX_SVG_PIXELS}-pixel limit"));
        }
        if width > MAX_SVG_WIDTH || height > MAX_SVG_HEIGHT {
            return Err(format!("SVG render exceeds {MAX_SVG_WIDTH}x{MAX_SVG_HEIGHT} pixels"));
        }
        Ok(())
    }

    fn validate_svg_size(width: f32, height: f32) -> Result<(), String> {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return Err("SVG size must be finite and positive".into());
        }
        Ok(())
    }

    fn svg_size(width: f32, height: f32, target_width: u32) -> Result<(u32, u32, f32), String> {
        validate_svg_size(width, height)?;
        let requested = target_width.clamp(320, MAX_SVG_WIDTH);
        let scale = requested as f32 / width;
        let out_width = rounded_dimension(width * scale, "SVG width")?;
        let out_height = rounded_dimension(height * scale, "SVG height")?;
        svg_caps(out_width, out_height)?;
        Ok((out_width, out_height, scale))
    }

    fn unpremultiply(channel: u8, alpha: u8) -> u8 {
        if alpha == 0 {
            return 0;
        }
        let a = u16::from(alpha);
        let value = (u16::from(channel).saturating_mul(255) + a / 2) / a;
        u8::try_from(value.min(255)).unwrap_or(255)
    }

    fn premultiplied_to_bgra(pixels: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(pixels.len());
        for pixel in pixels.as_chunks::<4>().0 {
            let [r, g, b, a] = *pixel;
            out.extend_from_slice(&[unpremultiply(b, a), unpremultiply(g, a), unpremultiply(r, a), a]);
        }
        out
    }

    fn decode_svg(path: &Path, bytes: &[u8], target_width: u32) -> Result<ImageData, String> {
        let tree =
            usvg::Tree::from_data(bytes, &svg_options()).map_err(|e| format!("Could not parse SVG: {e}"))?;
        let size = tree.size();
        let (width, height, scale) = svg_size(size.width(), size.height(), target_width)?;
        let mut pixmap = tiny_skia::Pixmap::new(width, height)
            .ok_or_else(|| "Could not allocate SVG pixmap".to_string())?;
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
        let frame = frame_data(width, height, DEFAULT_DELAY_MS, premultiplied_to_bgra(&pixmap.take()));
        Ok(ImageData {
            width,
            height,
            format: ImageFormat::Svg,
            byte_len: byte_len(bytes),
            frames: vec![frame],
            truncated_frames: false,
            revision: revision(path)?,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use image::{Delay, ExtendedColorType, Frame, ImageEncoder, RgbaImage};
        use std::path::PathBuf;
        use std::sync::atomic::{AtomicU64, Ordering};

        const PNG_DATA_URI: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP4z8DwHwAFAAH/VscvDQAAAABJRU5ErkJggg==";
        const LARGE_PNG_HEADER: [u8; 70] = [
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
            0x00, 0x00, 0x13, 0x88, 0x00, 0x00, 0x0f, 0xa0, 0x08, 0x06, 0x00, 0x00, 0x00, 0x16, 0x19, 0xf6,
            0x2a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
            0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x56, 0xc7, 0x2f, 0x0d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
            0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];

        fn temp_file(name: &str, ext: &str, bytes: &[u8]) -> PathBuf {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("lapis-image-{}-{seq}-{name}.{ext}", std::process::id()));
            std::fs::write(&path, bytes).unwrap();
            path
        }

        fn decode_temp(name: &str, ext: &str, bytes: &[u8], target_width: u32) -> Result<ImageData, String> {
            let path = temp_file(name, ext, bytes);
            let result = decode(&path, target_width);
            std::fs::remove_file(&path).ok();
            result
        }

        fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
            let mut buf = Vec::new();
            image::codecs::png::PngEncoder::new(&mut buf)
                .write_image(rgba, width, height, ExtendedColorType::Rgba8)
                .unwrap();
            buf
        }

        fn encode_jpeg(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
            let mut buf = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90)
                .write_image(rgb, width, height, ExtendedColorType::Rgb8)
                .unwrap();
            buf
        }

        fn encode_webp(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
            let mut buf = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut buf)
                .write_image(rgba, width, height, ExtendedColorType::Rgba8)
                .unwrap();
            buf
        }

        fn encode_gif(width: u32, height: u32, frames: &[(&[u8], u32)]) -> Vec<u8> {
            let mut buf = Vec::new();
            {
                let mut encoder = image::codecs::gif::GifEncoder::new_with_speed(&mut buf, 10);
                for (rgba, delay) in frames {
                    let image = RgbaImage::from_raw(width, height, (*rgba).to_vec()).unwrap();
                    let frame = Frame::from_parts(image, 0, 0, Delay::from_numer_denom_ms(*delay, 1));
                    encoder.encode_frame(frame).unwrap();
                }
            }
            buf
        }

        fn pixel(data: &ImageData, frame: usize, index: usize) -> [u8; 4] {
            let pixels = data.frames.get(frame).unwrap().bgra.as_chunks::<4>().0;
            let [b, g, r, a] = *pixels.get(index).unwrap();
            [b, g, r, a]
        }

        #[test]
        fn decodes_raster_formats_and_swaps_to_bgra() {
            let pixels = [10, 20, 30, 255, 40, 50, 60, 255];
            let png = encode_png(2, 1, &pixels);
            assert_eq!(image_dimensions(&png).unwrap(), (2, 1));
            let data = decode_temp("swap", "png", &png, 0).unwrap();
            assert_eq!(data.format, ImageFormat::Png);
            assert_eq!((data.width, data.height), (2, 1));
            assert_eq!(data.byte_len, png.len() as u64);
            assert_eq!(data.frames.len(), 1);
            assert_eq!(data.frames.first().unwrap().delay_ms, DEFAULT_DELAY_MS);
            assert!(!data.truncated_frames);
            assert_eq!(data.frames.first().unwrap().bgra, [30, 20, 10, 255, 60, 50, 40, 255]);
            assert!(!data.revision.is_empty());
            assert_eq!(pixel(&data, 0, 1), [60, 50, 40, 255]);

            let rgb = [255u8, 0, 0].repeat(4);
            let jpeg = encode_jpeg(2, 2, &rgb);
            assert_eq!(image_dimensions(&jpeg).unwrap(), (2, 2));
            let data = decode_temp("photo", "jpg", &jpeg, 0).unwrap();
            assert_eq!(data.format, ImageFormat::Jpeg);
            assert_eq!((data.width, data.height), (2, 2));
            assert_eq!(data.frames.len(), 1);
            assert_eq!(pixel(&data, 0, 0)[3], 255);

            let webp = encode_webp(2, 1, &pixels);
            let data = decode_temp("lossless", "webp", &webp, 0).unwrap();
            assert_eq!(data.format, ImageFormat::Webp);
            assert_eq!((data.width, data.height), (2, 1));
            assert_eq!(pixel(&data, 0, 0), [30, 20, 10, 255]);

            let gif = encode_gif(1, 1, &[(&[255, 0, 0, 255], 100)]);
            let data = decode_temp("still", "gif", &gif, 0).unwrap();
            assert_eq!(data.format, ImageFormat::Gif);
            assert_eq!((data.width, data.height), (1, 1));
            assert_eq!(data.frames.len(), 1);
        }

        #[test]
        fn rejects_missing_empty_corrupt_unsupported_and_oversized_inputs() {
            assert!(decode(Path::new("/definitely/not/here.png"), 0).unwrap_err().contains("Could not open"));
            assert!(decode_temp("empty", "png", b"", 0).unwrap_err().contains("empty"));
            assert!(
                decode_temp("corrupt", "png", b"not an image", 0)
                    .unwrap_err()
                    .contains("Unsupported or unreadable")
            );
            assert!(
                decode_temp("bmp", "bmp", b"BM0000000000000000", 0)
                    .unwrap_err()
                    .contains("Unsupported image format")
            );

            let large = temp_file("large", "png", b"");
            File::options()
                .write(true)
                .open(&large)
                .unwrap()
                .set_len(u64::try_from(MAX_FILE_BYTES).unwrap() + 1)
                .unwrap();
            assert!(decode(&large, 0).unwrap_err().contains("25 MiB"));
            std::fs::remove_file(&large).ok();

            let huge_err = decode_temp("huge", "png", &LARGE_PNG_HEADER, 0).unwrap_err();
            assert!(huge_err.contains("16000000-pixel limit"), "{huge_err}");
            assert!(decode(&std::env::temp_dir(), 0).is_err());
            assert!(image_dimensions(b"x").is_err());
            assert!(static_image(Path::new("x"), b"bad", ImageFormat::Png).is_err());
        }

        #[test]
        fn cap_constants_match_the_documented_limits() {
            assert_eq!(MAX_FILE_BYTES, 26_214_400);
            assert_eq!(MAX_FILE_LIMIT, 26_214_401);
            assert_eq!(MAX_STATIC_PIXELS, 16_000_000);
            assert_eq!(MAX_GIF_FRAME_PIXELS, 8_000_000);
            assert_eq!(MAX_GIF_FRAMES, 120);
            assert_eq!(MAX_GIF_BYTES, 67_108_864);
            assert_eq!(MAX_SVG_WIDTH, 2400);
            assert_eq!(MAX_SVG_HEIGHT, 2400);
            assert_eq!(MAX_SVG_PIXELS, 16_000_000);
            assert_eq!(MAX_DECODE_ALLOC, 67_108_864);
            assert_eq!(DEFAULT_DELAY_MS, 100);
            assert_eq!(MIN_DELAY_MS, 20);
            assert_eq!(
                super::super::reject_image(Path::new("x"), 0).unwrap_err(),
                "Image viewing requires a desktop build"
            );
        }

        #[test]
        fn bounded_reader_and_caps_hit_exact_boundaries() {
            let exact = temp_file("exact", "bin", b"");
            File::options()
                .write(true)
                .open(&exact)
                .unwrap()
                .set_len(u64::try_from(MAX_FILE_BYTES).unwrap())
                .unwrap();
            assert_eq!(read_bounded(&exact).unwrap().len(), MAX_FILE_BYTES);
            std::fs::remove_file(&exact).ok();
            assert!(checked_pixels(0, 1, 16_000_000, "x").unwrap_err().contains("0x1"));
            assert!(checked_pixels(1, 0, 16_000_000, "x").is_err());
            assert_eq!(checked_pixels(4000, 4000, 16_000_000, "x").unwrap(), 16_000_000);
            assert!(checked_pixels(4000, 4000, 15_999_999, "x").unwrap_err().contains("x"));
            assert!(svg_caps(2401, 1).unwrap_err().contains("2400x2400"));
            assert!(svg_caps(1, 2401).unwrap_err().contains("2400x2400"));
            assert!(
                svg_caps(4000, 4000).unwrap_err().contains("2400x2400"),
                "exact 16 MP hits the dimension cap"
            );
            assert!(svg_caps(4001, 4000).unwrap_err().contains("16000000-pixel"));
            assert!(svg_caps(2400, 2400).is_ok());
            assert!(is_svg_path(Path::new("a/b.SVG")));
            assert!(!is_svg_path(Path::new("a/b.png")));
            assert!(!is_svg_path(Path::new("svg")));
            assert!(is_svg_path(Path::new("/tmp/with space/icon.Svg")));
        }

        #[test]
        fn dimension_and_rounding_helpers_cover_their_bounds() {
            assert_eq!(rounded_dimension(f32::NAN, "w").unwrap_err(), "w is not finite");
            assert_eq!(rounded_dimension(f32::NEG_INFINITY, "w").unwrap_err(), "w is not finite");
            assert_eq!(rounded_dimension(0.0, "w").unwrap_err(), "w is not positive");
            assert_eq!(rounded_dimension(-1.0, "w").unwrap_err(), "w is not positive");
            assert_eq!(rounded_dimension(5_000_000_000.0, "w").unwrap_err(), "w is too large");
            assert_eq!(rounded_dimension(0.2, "w").unwrap_err(), "w is smaller than one pixel");
            assert_eq!(rounded_dimension(0.4, "w").unwrap_err(), "w is smaller than one pixel");
            assert_eq!(rounded_dimension(0.5, "w").unwrap(), 1);
            assert_eq!(rounded_dimension(1.0, "w").unwrap(), 1);
            assert_eq!(rounded_dimension(2.4, "w").unwrap(), 2);
            assert_eq!(rounded_dimension(2.5, "w").unwrap(), 3);
            assert_eq!(rounded_dimension(4_294_967_295.0, "w").unwrap_err(), "w cannot be represented");
            assert_eq!(svg_size(10.0, 5.0, 100).unwrap().0, 320);
            assert_eq!(svg_size(10.0, 5.0, 100).unwrap().1, 160);
            assert_eq!(svg_size(10.0, 4.0, 320).unwrap().0, 320);
            assert_eq!(svg_size(10.0, 4.0, 320).unwrap().1, 128);
            assert_eq!(svg_size(3.0, 2.0, 321).unwrap().0, 321);
            assert_eq!(svg_size(3.0, 2.0, 321).unwrap().1, 214);
            assert_eq!(svg_size(10.0, 10.0, 5000).unwrap().0, 2400);
            assert!(svg_size(f32::NAN, 1.0, 320).is_err());
            assert!(svg_size(1.0, f32::INFINITY, 320).is_err());
            assert!(svg_size(0.0, 1.0, 320).is_err());
            assert!(svg_size(1.0, -1.0, 320).is_err());
            assert!(svg_size(10.0, 100.0, 1000).unwrap_err().contains("2400x2400"));
            assert!(svg_size(1.0, 1_000_000.0, 1024).unwrap_err().contains("16000000-pixel"));
            assert!(validate_svg_size(10.0, 5.0).is_ok());
            for (w, h) in [
                (f32::NAN, 1.0),
                (1.0, f32::NAN),
                (f32::INFINITY, 1.0),
                (1.0, f32::NEG_INFINITY),
                (0.0, 1.0),
                (-1.0, 1.0),
                (1.0, 0.0),
                (1.0, -1.0),
            ] {
                assert_eq!(validate_svg_size(w, h).unwrap_err(), "SVG size must be finite and positive");
            }
            assert!(svg_caps(2400, 2400).is_ok());
        }

        #[test]
        fn pixel_swap_and_svg_options_cover_their_bounds() {
            assert_eq!(unpremultiply(255, 255), 255);
            assert_eq!(unpremultiply(1, 2), 128);
            assert_eq!(unpremultiply(128, 128), 255);
            assert_eq!(unpremultiply(64, 128), 128);
            assert_eq!(unpremultiply(1, 255), 1);
            assert_eq!(unpremultiply(255, 1), 255);
            assert_eq!(unpremultiply(0, 200), 0);
            assert_eq!(unpremultiply(200, 0), 0);
            let opts = svg_options();
            assert!(opts.resources_dir.is_none());
            assert!(opts.fontdb.faces().next().is_none());
            assert!((opts.image_href_resolver.resolve_string)("secret.png", &opts).is_none());
            let secret = temp_file("resolver", "png", &encode_png(1, 1, &[255, 0, 0, 255]));
            let secret_str = secret.to_string_lossy().into_owned();
            assert!((opts.image_href_resolver.resolve_string)(&secret_str, &opts).is_none());
            std::fs::remove_file(&secret).ok();
            let data = std::sync::Arc::new(Vec::new());
            assert!((opts.image_href_resolver.resolve_data)("image/png", data, &opts).is_none());
            let swapped = swap_rgba_to_bgra(vec![1, 2, 3, 4, 5, 6, 7, 8]);
            assert_eq!(swapped, vec![3, 2, 1, 4, 7, 6, 5, 8]);
            let premul = premultiplied_to_bgra(&[128, 0, 0, 128, 0, 0, 0, 0]);
            assert_eq!(premul.len(), 8);
            assert_eq!(premul.first().copied(), Some(0));
        }

        #[test]
        fn decodes_animated_gif_in_order_clamps_delays_and_caps_frames() {
            let red = [255u8, 0, 0, 255].repeat(4);
            let blue = [0u8, 0, 255, 255].repeat(4);
            let gif = encode_gif(2, 2, &[(&red, 0), (&blue, 10)]);
            let data = decode_temp("anim", "gif", &gif, 0).unwrap();
            assert_eq!((data.width, data.height), (2, 2));
            assert_eq!(data.frames.len(), 2);
            assert!(!data.truncated_frames);
            assert_eq!(data.frames.first().unwrap().delay_ms, 100);
            assert_eq!(data.frames.get(1).unwrap().delay_ms, 20);
            let first = pixel(&data, 0, 0);
            let second = pixel(&data, 1, 0);
            assert!(first[2] > 200 && first[0] < 50, "first frame is red: {first:?}");
            assert!(second[0] > 200 && second[2] < 50, "second frame is blue: {second:?}");

            let frames: Vec<([u8; 4], u32)> = (0..=MAX_GIF_FRAMES).map(|_| ([9, 9, 9, 255], 100)).collect();
            let refs: Vec<(&[u8], u32)> = frames.iter().map(|(p, d)| (p.as_slice(), *d)).collect();
            let long = encode_gif(1, 1, &refs);
            let data = decode_temp("long", "gif", &long, 0).unwrap();
            assert_eq!(data.frames.len(), MAX_GIF_FRAMES);
            assert!(data.truncated_frames);
        }

        #[test]
        fn gif_budget_and_delay_boundaries_are_exact() {
            let mut budget = GifBudget::default();
            for _ in 0..MAX_GIF_FRAMES {
                assert!(matches!(budget.next(1), GifStep::Accept));
            }
            assert!(matches!(budget.next(1), GifStep::Stop));

            let mut bytes = GifBudget::default();
            assert!(matches!(bytes.next(MAX_GIF_BYTES), GifStep::Accept));
            assert!(matches!(bytes.next(1), GifStep::Stop));

            let mut frames = GifBudget::default();
            assert!(matches!(frames.next(32_000_000), GifStep::Accept));
            assert!(matches!(frames.next(32_000_000), GifStep::Accept));
            assert!(matches!(frames.next(32_000_000), GifStep::Stop));

            assert_eq!(clamp_delay(Delay::from_numer_denom_ms(0, 1)), 100);
            assert_eq!(clamp_delay(Delay::from_numer_denom_ms(1, 1)), 20);
            assert_eq!(clamp_delay(Delay::from_numer_denom_ms(19, 1)), 20);
            assert_eq!(clamp_delay(Delay::from_numer_denom_ms(20, 1)), 20);
            assert_eq!(clamp_delay(Delay::from_numer_denom_ms(100, 1)), 100);
            assert_eq!(clamp_delay(Delay::from_numer_denom_ms(250, 1)), 250);
            assert_eq!(clamp_delay(Delay::from_numer_denom_ms(150, 4)), 37);
        }

        #[test]
        fn rejects_oversized_gif_canvas_and_empty_gif() {
            let giant = [b'G', b'I', b'F', b'8', b'9', b'a', 0xB8, 0x0B, 0xB8, 0x0B, 0, 0, 0, b';'];
            let err = decode_temp("giant", "gif", &giant, 0).unwrap_err();
            assert!(err.contains("GIF canvas") || err.contains("GIF header"), "{err}");
            let empty = [b'G', b'I', b'F', b'8', b'9', b'a', 1, 0, 1, 0, 0, 0, 0, b';'];
            assert!(decode_temp("noframes", "gif", &empty, 0).is_err());
        }

        #[test]
        fn svg_scales_unpremultiplies_and_blocks_external_images() {
            let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#ff0000" fill-opacity="0.5"/></svg>"##;
            let data = decode_temp("alpha", "svg", svg, 320).unwrap();
            assert_eq!(data.format, ImageFormat::Svg);
            assert_eq!((data.width, data.height), (320, 320));
            let [b, g, r, a] = pixel(&data, 0, 0);
            assert!(r >= 250, "un-premultiplied red stays bright: {r}");
            assert!(g <= 2 && b <= 2, "green/blue stay zero: {g} {b}");
            assert!((127..=129).contains(&a), "half alpha: {a}");

            let secret = temp_file("secret", "png", &encode_png(1, 1, &[255, 0, 0, 255]));
            let secret_str = secret.to_string_lossy();
            let hrefs = [
                ("absolute", secret_str.to_string()),
                ("relative", "secret.png".to_string()),
                ("remote", "https://example.invalid/x.png".to_string()),
                ("data", PNG_DATA_URI.to_string()),
                ("nested", "data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A//www.w3.org/2000/svg%22%20width%3D%221%22%20height%3D%221%22%3E%3Crect%20width%3D%221%22%20height%3D%221%22%20fill%3D%22%23ff0000%22/%3E%3C/svg%3E".to_string()),
            ];
            for (name, href) in hrefs {
                let doc = format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"2\" height=\"2\"><image href=\"{href}\" width=\"2\" height=\"2\"/></svg>"
                );
                let data = decode_temp(name, "svg", doc.as_bytes(), 320).unwrap();
                let frame = data.frames.first().unwrap();
                assert!(
                    frame.bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 0),
                    "{name} image must not load"
                );
            }
            std::fs::remove_file(secret).ok();
        }

        #[test]
        fn svg_handles_lowercase_paths_and_rejects_bad_sizes_and_caps() {
            let wide = br#"<svg xmlns="http://www.w3.org/2000/svg" width="5000" height="10"><rect width="1" height="1"/></svg>"#;
            let data = decode_temp("wide", "svg", wide, 5000).unwrap();
            assert_eq!((data.width, data.height), (2400, 5));
            let zero = br#"<svg xmlns="http://www.w3.org/2000/svg" width="0" height="0"><rect width="1" height="1"/></svg>"#;
            assert!(decode_temp("zero", "svg", zero, 320).is_err());
            let tall = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="100" viewBox="0 0 10 100"><rect width="10" height="100"/></svg>"#;
            assert!(decode_temp("tall", "svg", tall, 1000).unwrap_err().contains("2400x2400"));
            let extreme = br#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1000000" viewBox="0 0 1 1000000"><rect width="1" height="1000000"/></svg>"#;
            assert!(decode_temp("extreme", "svg", extreme, 1024).unwrap_err().contains("16000000-pixel"));
            assert!(decode_temp("bad", "svg", b"<svg", 320).is_err());
        }
    }
}

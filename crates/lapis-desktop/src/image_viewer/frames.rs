//! Converts decoded host frames into a GPUI `RenderImage` without recoding pixels.
use crate::services::ImageFrame;
use gpui_kit::RenderImage;

/// Builds a multi-frame `RenderImage` from straight-alpha BGRA host frames,
/// preserving per-frame GIF delays.
///
/// # Errors
/// Returns an error when the frame list is empty or a frame's byte length does
/// not match its dimensions.
pub(crate) fn render_image(frames: Vec<ImageFrame>) -> Result<RenderImage, String> {
    if frames.is_empty() {
        return Err("Image has no frames".into());
    }
    let mut out = Vec::with_capacity(frames.len());
    for frame in frames {
        let Some(buffer) = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra) else {
            return Err("Invalid image frame dimensions".into());
        };
        let delay = image::Delay::from_numer_denom_ms(frame.delay_ms, 1);
        out.push(image::Frame::from_parts(buffer, 0, 0, delay));
    }
    Ok(RenderImage::new(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::ImageFrame;

    /// # Panics
    #[test]
    fn frame_conversion_preserves_bytes_delays_and_rejects_bad_frames() {
        let first = ImageFrame { width: 2, height: 1, delay_ms: 100, bgra: vec![1, 2, 3, 4, 5, 6, 7, 8] };
        let second =
            ImageFrame { width: 2, height: 1, delay_ms: 20, bgra: vec![9, 10, 11, 12, 13, 14, 15, 16] };
        let image = render_image(vec![first, second]).expect("valid frames");
        assert_eq!(image.frame_count(), 2);
        assert_eq!(image.size(0).width, gpui_kit::DevicePixels(2));
        assert_eq!(image.as_bytes(0), Some([1u8, 2, 3, 4, 5, 6, 7, 8].as_slice()));
        assert_eq!(image.as_bytes(1), Some([9u8, 10, 11, 12, 13, 14, 15, 16].as_slice()));
        assert_eq!(image.delay(0), image::Delay::from_numer_denom_ms(100, 1));
        assert_eq!(image.delay(1), image::Delay::from_numer_denom_ms(20, 1));
        let empty = render_image(vec![]);
        assert_eq!(empty.err().as_deref(), Some("Image has no frames"));
        let bad = render_image(vec![ImageFrame { width: 2, height: 2, delay_ms: 1, bgra: vec![0; 4] }]);
        assert_eq!(bad.err().as_deref(), Some("Invalid image frame dimensions"));
    }
}

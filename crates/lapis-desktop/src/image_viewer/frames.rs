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

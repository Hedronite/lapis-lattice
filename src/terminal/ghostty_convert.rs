//! Pixel format conversion helpers for Kitty graphics (straight-alpha BGRA).

use super::ghostty_abi::ImageData;

const CHANNELS: [usize; 5] = [3, 4, 0, 2, 1];

fn convert_rgb(pixels: &[u8], out: &mut Vec<u8>) {
    for [r, g, b] in pixels.as_chunks::<3>().0 {
        out.extend_from_slice(&[*b, *g, *r, 255]);
    }
}

fn convert_rgba(pixels: &[u8], out: &mut Vec<u8>) {
    for [r, g, b, a] in pixels.as_chunks::<4>().0 {
        out.extend_from_slice(&[*b, *g, *r, *a]);
    }
}

fn convert_gray_alpha(pixels: &[u8], out: &mut Vec<u8>) {
    for [gray, a] in pixels.as_chunks::<2>().0 {
        out.extend_from_slice(&[*gray, *gray, *gray, *a]);
    }
}

fn convert_gray(pixels: &[u8], out: &mut Vec<u8>) {
    for value in pixels {
        out.extend_from_slice(&[*value, *value, *value, 255]);
    }
}

fn convert_pixels(format: i32, pixels: &[u8], out: &mut Vec<u8>) {
    match format {
        0 => convert_rgb(pixels, out),
        1 => convert_rgba(pixels, out),
        3 => convert_gray_alpha(pixels, out),
        _ => convert_gray(pixels, out),
    }
}

pub(crate) fn convert_bgra(format: i32, pixels: &[u8], width: u32, height: u32) -> Option<ImageData> {
    let channels = usize::try_from(format).ok().and_then(|index| CHANNELS.get(index).copied()).unwrap_or(0);
    if channels == 0 {
        return None;
    }
    let count = usize::try_from(width).unwrap_or(0).saturating_mul(usize::try_from(height).unwrap_or(0));
    let expected = count.checked_mul(channels)?;
    if count == 0 || pixels.len() != expected {
        return None;
    }
    let capacity = count.checked_mul(4)?;
    let mut out = Vec::with_capacity(capacity);
    convert_pixels(format, pixels, &mut out);
    Some(ImageData { width, height, bytes: out })
}

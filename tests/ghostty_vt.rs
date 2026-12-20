//! Real `libghostty-vt 1.1.0` probes (G3-1..14).
//!
//! Compiled pure on CI without a library: tests return early unless
//! `LAPIS_GHOSTTY_VT_LIBRARY` is set or the static build hook linked the library.

#![cfg(feature = "desktop")]

#[path = "../src/terminal/alacritty.rs"]
mod alacritty;
#[path = "../src/terminal/engine.rs"]
mod engine;
#[path = "../src/terminal/ghostty.rs"]
mod ghostty;
#[path = "../src/terminal/ghostty_abi.rs"]
mod ghostty_abi;
#[path = "../src/terminal/ghostty_callbacks.rs"]
mod ghostty_callbacks;
#[path = "../src/terminal/ghostty_convert.rs"]
mod ghostty_convert;
#[path = "../src/terminal/osc7501.rs"]
mod osc7501;

mod terminal {
    pub(crate) const MAX_TERMINAL_SESSIONS: usize = 16;
    pub(crate) use crate::{alacritty, ghostty};
}

use base64::Engine as _;
use engine::TerminalEngine;
use ghostty::GhosttyEngine;
use lapis_desktop::services::{Osc7501Kind, TerminalGraphic};
use std::path::{Path, PathBuf};

/// # Panics
/// Panics when a test or setup assertion fails.
fn real_library_present() -> bool {
    std::env::var_os("LAPIS_GHOSTTY_VT_LIBRARY").is_some()
        || std::env::var_os("LAPIS_GHOSTTY_VT_STATIC_DIR").is_some()
        || cfg!(lapis_ghostty_static)
}

struct TempDir(PathBuf);

impl TempDir {
    /// # Panics
    /// Panics when a test or setup assertion fails.
    fn new(tag: &str) -> Self {
        let base = std::fs::canonicalize(std::env::temp_dir()).expect("canonical temp");
        let path = base.join(format!("lapis-ghostty-{tag}-{}", std::process::id()));
        let _ignored = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }

    /// # Panics
    /// Panics when a test or setup assertion fails.
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    /// # Panics
    /// Panics when a test or setup assertion fails.
    fn drop(&mut self) {
        let _ignored = std::fs::remove_dir_all(&self.0);
    }
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn engine(cols: u16, rows: u16, tmp: &Path) -> GhosttyEngine {
    GhosttyEngine::new(cols, rows, 10, 20, 1000, tmp).expect("ghostty engine")
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn kitty(control: &str, payload: &[u8]) -> Vec<u8> {
    format!("\x1b_G{control};{}\x1b\\", b64(payload)).into_bytes()
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn graphic_for(eng: &mut GhosttyEngine, id: u32) -> Option<TerminalGraphic> {
    eng.snapshot().graphics.into_iter().find(|graphic| graphic.image_id == id)
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn stored_zlib(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (index, chunk) in chunks.iter().enumerate() {
        let last = index + 1 == chunks.len();
        out.push(u8::from(last));
        let len = u16::try_from(chunk.len()).expect("chunk len");
        let len_bytes = len.to_le_bytes();
        out.extend_from_slice(&len_bytes);
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for byte in raw {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

/// # Panics
/// Panics when a test or setup assertion fails.
fn png_2x1() -> Vec<u8> {
    let image = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).expect("image");
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("png encode");
    bytes
}

// G3-1/G3-2: real library via dynamic loader or static feature.
/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn g3_01_real_engine_constructs_from_dynamic_or_static_library() {
    if !real_library_present() {
        return;
    }
    let tmp = TempDir::new("construct");
    let mut eng = engine(80, 24, tmp.path());
    eng.feed(b"hello");
    let snap = eng.snapshot();
    assert_eq!((snap.cols, snap.rows), (80, 24));
    assert_eq!(snap.engine, lapis_desktop::services::TerminalEngineKind::Ghostty);
    assert!(ghostty::available().expect("library available"));
    assert_eq!(ghostty_abi::availability_from(Ok(()), false), Ok(true));
    assert_eq!(
        engine::resolve_engine(lapis_desktop::services::TerminalEngineKind::Auto),
        Ok(lapis_desktop::services::TerminalEngineKind::Ghostty)
    );
    let loaded = ghostty_abi::load().expect("loaded api");
    let mut engine2 = GhosttyEngine::with_api(std::sync::Arc::clone(&loaded), (80, 24, 10, 20), tmp.path())
        .expect("with api");
    assert_eq!(engine2.engine_kind(), lapis_desktop::services::TerminalEngineKind::Ghostty);
    assert!(engine2.capabilities().features.kitty_graphics && engine2.tick_animations(0).is_none());
    assert!(ghostty::decode_png_for_test(&loaded, std::ptr::null(), b"bad".as_ptr(), 3).is_none());
    let _ignored = ghostty::device_attribute_calls();
    let mut worker = engine::make_worker(
        lapis_desktop::services::TerminalEngineKind::Ghostty,
        (80, 24, 10, 20),
        100,
        tmp.path(),
    )
    .expect("worker");
    assert_eq!(worker.engine_kind(), lapis_desktop::services::TerminalEngineKind::Ghostty);
    assert!(worker.capabilities().features.kitty_graphics);
    let _ignored = worker.tick_animations(1);
}

// G3-3/G3-4/G3-5: DA1, Kitty keyboard query, CSI 16t with live SIZE callback.
/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn g3_02_da1_kb_and_csi16t_callbacks() {
    if !real_library_present() {
        return;
    }
    let tmp = TempDir::new("callbacks");
    let mut eng = engine(80, 24, tmp.path());
    eng.feed(b"\x1b[c");
    let reply = eng.take_responses().concat();
    assert!(!reply.is_empty(), "DA1 reply missing");
    assert!(String::from_utf8_lossy(&reply).contains("c"), "DA1 reply: {reply:?}");
    eng.feed(b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\");
    let kb = eng.take_responses().concat();
    assert!(String::from_utf8_lossy(&kb).contains("OK"), "kb reply: {kb:?}");
    eng.feed(b"\x1b[16t");
    let csi = eng.take_responses().concat();
    assert_eq!(String::from_utf8_lossy(&csi), "\x1b[6;20;10t", "CSI16 reply");
    eng.feed(b"\x1b[18t");
    let csi18 = eng.take_responses().concat();
    assert_eq!(String::from_utf8_lossy(&csi18), "\x1b[8;24;80t", "CSI18 reply");
}

// G3-6/G3-7/G3-13: f=24, f=32, f=100 PNG decoder, o=z, Red-vs-Blue BGRA order.
/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn g3_03_rgb_rgba_png_zlib_and_bgra_order() {
    if !real_library_present() {
        return;
    }
    let tmp = TempDir::new("formats");
    let mut eng = engine(20, 10, tmp.path());
    eng.feed(&kitty("a=T,f=24,s=2,v=1,i=1", &[255, 0, 0, 0, 0, 255]));
    let red_blue = graphic_for(&mut eng, 1).expect("RGB image");
    assert_eq!((red_blue.width, red_blue.height), (2, 1));
    assert_eq!(red_blue.bgra, vec![0, 0, 255, 255, 255, 0, 0, 255], "Red then Blue must be straight BGRA");
    assert!(red_blue.generation > 0);
    assert_eq!((red_blue.source_width, red_blue.source_height), (2, 1));

    eng.feed(&kitty("a=T,f=32,s=2,v=1,i=2", &[255, 0, 0, 128, 0, 0, 255, 64]));
    let rgba = graphic_for(&mut eng, 2).expect("RGBA image");
    assert_eq!(rgba.bgra, vec![0, 0, 255, 128, 255, 0, 0, 64]);

    let png = png_2x1();
    eng.feed(&kitty("a=T,f=100,s=2,v=1,i=3", &png));
    let png_graphic = graphic_for(&mut eng, 3).expect("PNG image");
    assert_eq!(png_graphic.bgra, vec![0, 0, 255, 255, 255, 0, 0, 255]);

    let compressed = stored_zlib(&[255, 0, 0, 0, 0, 255]);
    eng.feed(&kitty("a=T,f=24,o=z,s=2,v=1,i=4", &compressed));
    let zlib_graphic = graphic_for(&mut eng, 4).expect("zlib image");
    assert_eq!(zlib_graphic.bgra, vec![0, 0, 255, 255, 255, 0, 0, 255]);
}

// G3-8: t=t temp-file medium loads from aligned TMPDIR and is auto-deleted.
/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn g3_04_temp_file_medium_loads_and_ghostty_deletes_it() {
    if !real_library_present() {
        return;
    }
    let tmp = TempDir::new("temp-file");
    let mut eng = engine(20, 10, tmp.path());
    let path = tmp.path().join("tty-graphics-protocol-lapis.data");
    std::fs::write(&path, [255, 0, 0, 0, 0, 255]).expect("write temp image");
    let control = "a=T,f=24,s=2,v=1,t=t,i=5";
    eng.feed(&kitty(control, path.to_string_lossy().as_bytes()));
    let graphic = graphic_for(&mut eng, 5).expect("temp-file image");
    assert_eq!(graphic.bgra, vec![0, 0, 255, 255, 255, 0, 0, 255]);
    assert!(!path.exists(), "Ghostty must delete the temporary medium file");
}

// G3-9/G3-10: t=f and t=s are strictly disabled with error replies and zero image.
/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn g3_05_file_and_shared_memory_media_are_rejected() {
    if !real_library_present() {
        return;
    }
    let tmp = TempDir::new("media-deny");
    let mut eng = engine(20, 10, tmp.path());
    let path = tmp.path().join("readable-rgb.bin");
    std::fs::write(&path, [255, 0, 0]).expect("write readable file");
    eng.feed(&kitty("a=T,f=24,s=1,v=1,t=f,i=6", path.to_string_lossy().as_bytes()));
    let file_reply = String::from_utf8_lossy(&eng.take_responses().concat()).into_owned();
    assert!(file_reply.contains("EINVAL"), "t=f error reply: {file_reply:?}");
    assert!(graphic_for(&mut eng, 6).is_none(), "t=f must load zero images");
    assert!(path.exists(), "t=f rejection must not delete the file");

    eng.feed(&kitty("a=T,f=24,s=1,v=1,t=s,i=7", b"/lapis-denied-shm"));
    let shm_reply = String::from_utf8_lossy(&eng.take_responses().concat()).into_owned();
    assert!(shm_reply.contains("EINVAL"), "t=s error reply: {shm_reply:?}");
    assert!(graphic_for(&mut eng, 7).is_none(), "t=s must load zero images");
}

// G3-11: 128 MiB storage cap is configured and oversized input rejects cleanly.
/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn g3_06_storage_limit_is_128_mib_and_rejects_cleanly() {
    if !real_library_present() {
        return;
    }
    let tmp = TempDir::new("storage-cap");
    let mut eng = engine(20, 10, tmp.path());
    assert_eq!(eng.storage_limit_bytes(), 128 * 1024 * 1024);
    eng.feed(&kitty("a=T,f=24,s=20000,v=20000,i=8", &[255, 0, 0]));
    let reply = String::from_utf8_lossy(&eng.take_responses().concat()).into_owned();
    assert!(!reply.is_empty(), "oversized image should produce an error reply");
    assert!(graphic_for(&mut eng, 8).is_none(), "oversized image must not be stored");
    assert_eq!(eng.snapshot().cols, 20);
}

// G3-12: a=d clears placements and OSC 7501 PROGRAM_STATUS callback updates status.
/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn g3_07_delete_placements_and_program_status() {
    if !real_library_present() {
        return;
    }
    let tmp = TempDir::new("delete-status");
    let mut eng = engine(20, 10, tmp.path());
    eng.feed(&kitty("a=T,f=24,s=1,v=1,i=9", &[255, 0, 0]));
    assert!(graphic_for(&mut eng, 9).is_some());
    eng.feed(b"\x1b_Ga=d,d=i,i=9\x1b\\");
    assert!(graphic_for(&mut eng, 9).is_none(), "a=d must clear placements");
    eng.feed(b"\x1b]7501;state=working:title=QnVpbGRpbmc=\x07");
    let status = eng.snapshot().osc7501;
    assert_eq!(status.as_ref().map(|s| s.kind), Some(Osc7501Kind::Working), "status: {status:?}");
    assert_eq!(status.as_ref().and_then(|s| s.label.as_deref()), Some("Building"));
    eng.feed(b"\x1b]7501;state=clear\x07");
    assert!(eng.snapshot().osc7501.is_none());
}

// G3-14: animation tick advances monotonically and changes frame generation.
/// # Panics
/// Panics when a test or setup assertion fails.
#[test]
/// # Panics
/// Panics when a test or setup assertion fails.
fn g3_08_animation_tick_advances_monotonically() {
    if !real_library_present() {
        return;
    }
    let tmp = TempDir::new("animation");
    let mut eng = engine(20, 10, tmp.path());
    assert_eq!(eng.tick_animations(0), None, "no animation yet");
    eng.feed(&kitty("a=T,f=32,s=1,v=1,i=10", &[255, 0, 0, 255]));
    eng.feed(&kitty("a=f,i=10,f=32,s=1,v=1,z=100", &[0, 0, 255, 255]));
    eng.feed(b"\x1b_Ga=a,i=10,r=1,z=100\x1b\\");
    eng.feed(b"\x1b_Ga=a,i=10,s=3,v=1\x1b\\");
    let first = eng.tick_animations(1_000).expect("animation next frame");
    let second = eng.tick_animations(first).expect("next animation frame");
    assert!(first >= 1_000, "next frame {first}");
    assert!(second > first, "animation tick must advance monotonically: {first} then {second}");
    let graphic = graphic_for(&mut eng, 10).expect("animated graphic");
    assert!(graphic.generation > 0);
}

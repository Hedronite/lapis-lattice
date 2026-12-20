//! Thin build hook for optional static `libghostty-vt` linkage.
//!
//! Enabled only by the `terminal-ghostty` feature and an explicit
//! `LAPIS_GHOSTTY_VT_STATIC_DIR`; default and `desktop` builds stay pure Rust.

const STATIC_TABLE: &str = r#"unsafe extern "C" {
    fn ghostty_sys_set(option: i32, value: *const c_void) -> i32;
    fn ghostty_alloc(allocator: *const c_void, len: usize) -> *mut u8;
    fn ghostty_terminal_new(allocator: *const c_void, out: *mut GhosttyTerminal, cols: u16, rows: u16) -> i32;
    fn ghostty_terminal_free(terminal: GhosttyTerminal);
    fn ghostty_terminal_resize(terminal: GhosttyTerminal, cols: u16, rows: u16, w: u32, h: u32) -> i32;
    fn ghostty_terminal_set(terminal: GhosttyTerminal, option: i32, value: *const c_void) -> i32;
    fn ghostty_terminal_vt_write(terminal: GhosttyTerminal, data: *const u8, len: usize);
    fn ghostty_terminal_get(terminal: GhosttyTerminal, data: i32, out: *mut c_void) -> i32;
    fn ghostty_render_state_new(allocator: *const c_void, out: *mut GhosttyRenderState) -> i32;
    fn ghostty_render_state_free(state: GhosttyRenderState);
    fn ghostty_render_state_update(state: GhosttyRenderState, terminal: GhosttyTerminal) -> i32;
    fn ghostty_render_state_get(state: GhosttyRenderState, data: i32, out: *mut c_void) -> i32;
    fn ghostty_render_state_row_iterator_new(allocator: *const c_void, out: *mut GhosttyRowIterator) -> i32;
    fn ghostty_render_state_row_iterator_free(iterator: GhosttyRowIterator);
    fn ghostty_render_state_row_iterator_next(iterator: GhosttyRowIterator) -> bool;
    fn ghostty_render_state_row_get(iterator: GhosttyRowIterator, data: i32, out: *mut c_void) -> i32;
    fn ghostty_render_state_row_cells_new(allocator: *const c_void, out: *mut GhosttyCells) -> i32;
    fn ghostty_render_state_row_cells_free(cells: GhosttyCells);
    fn ghostty_render_state_row_cells_select(cells: GhosttyCells, x: u16) -> i32;
    fn ghostty_render_state_row_cells_get(cells: GhosttyCells, data: i32, out: *mut c_void) -> i32;
    fn ghostty_render_state_image_iterator_new(allocator: *const c_void, out: *mut GhosttyImageIterator) -> i32;
    fn ghostty_render_state_image_iterator_free(iterator: GhosttyImageIterator);
    fn ghostty_render_state_image_iterator_next(iterator: GhosttyImageIterator) -> bool;
    fn ghostty_render_state_image_get(iterator: GhosttyImageIterator, data: i32, out: *mut c_void) -> i32;
    fn ghostty_kitty_graphics_image(graphics: GhosttyKittyGraphics, id: u32) -> GhosttyKittyImage;
    fn ghostty_kitty_graphics_image_get(image: GhosttyKittyImage, data: i32, out: *mut c_void) -> i32;
    fn ghostty_kitty_graphics_animation_tick(graphics: GhosttyKittyGraphics, now: u64, out: *mut u64) -> i32;
}

fn static_api() -> GhosttyApi {
    GhosttyApi {
        sys_set: ghostty_sys_set,
        alloc: ghostty_alloc,
        terminal_new: ghostty_terminal_new,
        terminal_free: ghostty_terminal_free,
        terminal_resize: ghostty_terminal_resize,
        terminal_set: ghostty_terminal_set,
        terminal_vt_write: ghostty_terminal_vt_write,
        terminal_get: ghostty_terminal_get,
        render_state_new: ghostty_render_state_new,
        render_state_free: ghostty_render_state_free,
        render_state_update: ghostty_render_state_update,
        render_state_get: ghostty_render_state_get,
        row_iterator_new: ghostty_render_state_row_iterator_new,
        row_iterator_free: ghostty_render_state_row_iterator_free,
        row_iterator_next: ghostty_render_state_row_iterator_next,
        row_get: ghostty_render_state_row_get,
        cells_new: ghostty_render_state_row_cells_new,
        cells_free: ghostty_render_state_row_cells_free,
        cells_select: ghostty_render_state_row_cells_select,
        cells_get: ghostty_render_state_row_cells_get,
        image_iterator_new: ghostty_render_state_image_iterator_new,
        image_iterator_free: ghostty_render_state_image_iterator_free,
        image_iterator_next: ghostty_render_state_image_iterator_next,
        image_get: ghostty_render_state_image_get,
        kitty_graphics_image: ghostty_kitty_graphics_image,
        kitty_image_get: ghostty_kitty_graphics_image_get,
        kitty_animation_tick: ghostty_kitty_graphics_animation_tick,
    }
}
"#;

fn main() {
    println!("cargo:rerun-if-env-changed=LAPIS_GHOSTTY_VT_STATIC_DIR");
    println!("cargo:rustc-check-cfg=cfg(lapis_ghostty_static)");
    if std::env::var_os("CARGO_FEATURE_TERMINAL_GHOSTTY").is_none() {
        return;
    }
    let Some(dir) = std::env::var_os("LAPIS_GHOSTTY_VT_STATIC_DIR").filter(|value| !value.is_empty()) else {
        return;
    };
    let source = std::path::Path::new(&dir).join("libghostty-vt.a");
    let out_dir = std::env::var_os("OUT_DIR").expect("OUT_DIR");
    let staging = std::path::Path::new(&out_dir).join("ghostty-vt-static");
    let _ignored = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).expect("create ghostty static staging dir");
    let staged_archive = staging.join("libghostty-vt.a");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&source, &staged_archive).expect("link ghostty static archive");
    }
    #[cfg(not(unix))]
    {
        std::fs::copy(&source, &staged_archive).expect("copy ghostty static archive");
    }
    println!("cargo:rustc-link-search=native={}", staging.display());
    println!("cargo:rustc-link-lib=static=ghostty-vt");
    println!("cargo:rustc-cfg=lapis_ghostty_static");
    std::fs::write(std::path::Path::new(&out_dir).join("ghostty_static.rs"), STATIC_TABLE)
        .expect("write ghostty static table");
}

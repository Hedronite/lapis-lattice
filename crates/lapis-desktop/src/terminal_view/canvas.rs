//! Batched GPUI canvas renderer for terminal snapshots.
use std::collections::BTreeMap;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::services::{
    TerminalCell, TerminalColor, TerminalCursor, TerminalCursorShape, TerminalGraphic, TerminalGraphicLayer,
    TerminalRow, TerminalSnapshot,
};
use gpui_kit::{
    Bounds, Corners, FontStyle, FontWeight, Hsla, Pixels, Point, RenderImage, StrikethroughStyle, TextRun,
    UnderlineStyle, Window, fill, font, point, px, rgb, size,
};
use gpui_omarchy::Theme;

#[cfg(test)]
pub(crate) static PAINT_TERMINAL_CALLS: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
pub(crate) static PAINT_GRAPHICS_CALLS: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
pub(crate) static PAINT_BACKGROUND_CALLS: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
pub(crate) static PAINT_ROW_CALLS: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
thread_local! {
    pub(crate) static PAINTED_GLYPHS: std::cell::RefCell<Vec<(f32, f32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn take_painted_glyphs() -> Vec<(f32, f32)> {
    PAINTED_GLYPHS.with(|positions| std::mem::take(&mut *positions.borrow_mut()))
}

/// Terminal text font size in logical pixels.
pub(crate) const TERMINAL_FONT_SIZE: f32 = 13.5;

/// Viewport grid size and pixel geometry in terminal cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TerminalGeometry {
    /// Grid columns.
    pub cols: u16,
    /// Grid rows.
    pub rows: u16,
    /// Cell width in pixels.
    pub cell_w_px: u16,
    /// Cell height in pixels.
    pub cell_h_px: u16,
}

/// Inclusive cell selection in snapshot coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TerminalSelection {
    /// Anchor cell.
    pub start: (u16, u16),
    /// Focus cell.
    pub end: (u16, u16),
}

/// One batched background run.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BackgroundRun {
    /// First column.
    pub start: usize,
    /// Number of consecutive cells.
    pub len: usize,
    /// Paint colour.
    pub color: Hsla,
}

/// Theme and selection inputs for one terminal paint pass.
#[derive(Clone, Copy)]
pub(crate) struct CanvasStyle<'a> {
    /// Active Omarchy theme.
    pub theme: &'a Theme,
    /// Optional cell selection.
    pub selection: Option<TerminalSelection>,
}

/// Everything a paint pass needs besides the window.
pub(crate) struct TerminalPaint<'a> {
    /// Viewport bounds in window coordinates.
    pub bounds: Bounds<Pixels>,
    /// Snapshot to draw.
    pub snapshot: &'a TerminalSnapshot,
    /// Grid geometry.
    pub geometry: TerminalGeometry,
    /// Theme and selection.
    pub style: CanvasStyle<'a>,
    /// Cached Kitty graphics textures.
    pub images: &'a BTreeMap<(u32, u64), Arc<RenderImage>>,
}

/// One contiguous same-style column run in a terminal row.
pub(crate) struct RowSegment {
    /// First grid column of the run.
    pub col: u16,
    /// Shaped text.
    pub text: String,
    /// Per-cell text runs.
    pub runs: Vec<TextRun>,
    /// Byte offsets and foreground colours.
    pub colors: Vec<(usize, Hsla)>,
}

/// Text segments and glyph colours for one row.
pub(crate) struct RowText {
    /// Column-positioned segments.
    pub segments: Vec<RowSegment>,
}

impl TerminalSelection {
    /// True when the row/column falls inside the selection.
    pub(crate) fn contains(&self, row: u16, col: u16) -> bool {
        let (start, end) =
            if self.start <= self.end { (self.start, self.end) } else { (self.end, self.start) };
        let cell = (row, col);
        cell >= start && cell <= end
    }
}

impl TerminalGeometry {
    /// Clamp a spawn/request geometry to positive values.
    pub(crate) fn bounded(cols: u16, rows: u16, cell_w_px: u16, cell_h_px: u16) -> Self {
        Self {
            cols: cols.max(1),
            rows: rows.max(1),
            cell_w_px: cell_w_px.max(1),
            cell_h_px: cell_h_px.max(1),
        }
    }
}

fn cells_along(span: f32, cell: f32) -> u16 {
    if !span.is_finite() || cell <= 0.0 {
        return 1;
    }
    let mut count = 1u16;
    for candidate in 2..=1000u16 {
        if f32::from(candidate) * cell > span {
            break;
        }
        count = candidate;
    }
    count
}

/// Compute viewport grid dimensions from pixel bounds and a cell size.
pub(crate) fn fit_geometry(width: f32, height: f32, cell_w_px: u16, cell_h_px: u16) -> TerminalGeometry {
    let cw = cell_w_px.max(1);
    let ch = cell_h_px.max(1);
    TerminalGeometry {
        cols: cells_along(width, f32::from(cw)),
        rows: cells_along(height, f32::from(ch)),
        cell_w_px: cw,
        cell_h_px: ch,
    }
}

/// Measure the real monospace glyph advance and cell height at [`TERMINAL_FONT_SIZE`].
pub(crate) fn measure_cell(window: &Window) -> (u16, u16) {
    let run = TextRun {
        len: 1,
        font: font(crate::theme::MONO),
        color: rgb(0).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let layout =
        window.text_system().layout_line("M", px(TERMINAL_FONT_SIZE), std::slice::from_ref(&run), None);
    let width = u16::try_from(u32::from(layout.width.ceil().max(px(1.)))).unwrap_or(u16::MAX);
    let height_px = px(f32::from(layout.ascent) + f32::from(layout.descent)).ceil().max(px(1.));
    let height = u16::try_from(u32::from(height_px)).unwrap_or(u16::MAX).saturating_add(2);
    (width, height)
}

/// Convert a terminal RGB color to GPUI Hsla.
pub(crate) fn hsla(color: TerminalColor) -> Hsla {
    let packed = (u32::from(color.r) << 16) + (u32::from(color.g) << 8) + u32::from(color.b);
    rgb(packed).into()
}

fn cell_background(
    row: &TerminalRow,
    col: u16,
    row_index: u16,
    snapshot: &TerminalSnapshot,
    selection: Option<TerminalSelection>,
    selection_color: Hsla,
) -> Hsla {
    let Some(cell) = row.cells.get(usize::from(col)) else {
        return hsla(snapshot.default_background);
    };
    if selection.is_some_and(|s| s.contains(row_index, col)) {
        return selection_color;
    }
    hsla(if cell.decor.inverse { cell.foreground } else { cell.background })
}

fn push_run(runs: &mut Vec<BackgroundRun>, start: usize, color: Hsla) {
    if let Some(last) = runs.last_mut()
        && last.color == color
    {
        last.len += 1;
        return;
    }
    runs.push(BackgroundRun { start, len: 1, color });
}

/// Batch consecutive cells with the same background colour, honoring selection.
pub(crate) fn background_runs(
    row: &TerminalRow,
    row_index: u16,
    cols: u16,
    snapshot: &TerminalSnapshot,
    selection: Option<TerminalSelection>,
    selection_color: Hsla,
) -> Vec<BackgroundRun> {
    let mut runs = Vec::new();
    for col in 0..cols {
        let color = cell_background(row, col, row_index, snapshot, selection, selection_color);
        push_run(&mut runs, usize::from(col), color);
    }
    runs
}

/// Image placements for one layer, stably sorted by z-index.
pub(crate) fn graphics_for_layer(
    graphics: &[TerminalGraphic],
    layer: TerminalGraphicLayer,
) -> Vec<&TerminalGraphic> {
    let mut selected: Vec<&TerminalGraphic> = graphics.iter().filter(|g| g.layer == layer).collect();
    selected.sort_by_key(|g| g.z_index);
    selected
}

/// Compute pixel bounds for one Kitty graphics placement inside the viewport.
pub(crate) fn graphic_bounds(
    graphic: &TerminalGraphic,
    origin: Point<Pixels>,
    geometry: TerminalGeometry,
    out: &mut Bounds<Pixels>,
) {
    let x = f32::from(geometry.cell_w_px) * graphic.viewport_col as f32 + graphic.cell_offset_x as f32;
    let y = f32::from(geometry.cell_h_px) * graphic.viewport_row as f32 + graphic.cell_offset_y as f32;
    *out = Bounds::new(
        origin + point(px(x), px(y)),
        size(px(graphic.pixel_width as f32), px(graphic.pixel_height as f32)),
    );
}

fn cursor_size(shape: TerminalCursorShape, cw: f32, ch: f32, out: &mut (f32, f32)) {
    *out = match shape {
        TerminalCursorShape::Underline => (cw, 2.0),
        TerminalCursorShape::Beam => (2.0, ch),
        TerminalCursorShape::Block | TerminalCursorShape::HollowBlock => (cw, ch),
        TerminalCursorShape::Hidden => (cw, ch),
    };
}

/// Write bounds of the visible cursor quad into `out`, returning false when hidden or out of grid.
pub(crate) fn cursor_bounds(
    cursor: TerminalCursor,
    origin: Point<Pixels>,
    geometry: TerminalGeometry,
    out: &mut Bounds<Pixels>,
) -> bool {
    if !cursor.visible
        || cursor.shape == TerminalCursorShape::Hidden
        || cursor.col >= geometry.cols
        || cursor.row >= geometry.rows
    {
        return false;
    }
    let cw = f32::from(geometry.cell_w_px);
    let ch = f32::from(geometry.cell_h_px);
    let mut dims = (0.0, 0.0);
    cursor_size(cursor.shape, cw, ch, &mut dims);
    let x = origin.x + px(f32::from(cursor.col) * cw);
    let y = origin.y + px(f32::from(cursor.row) * ch);
    *out = Bounds::new(point(x, y), size(px(dims.0), px(dims.1)));
    true
}

fn glyph_color(runs: &[(usize, Hsla)], index: usize, fallback: Hsla) -> Hsla {
    let mut found = fallback;
    for (start, color) in runs {
        if *start <= index {
            found = *color;
        } else {
            break;
        }
    }
    found
}

fn cell_run(cell: &TerminalCell, fg: Hsla) -> TextRun {
    let mut text_font = font(crate::theme::MONO);
    if cell.font.bold {
        text_font.weight = FontWeight::BOLD;
    }
    if cell.font.italic {
        text_font.style = FontStyle::Italic;
    }
    TextRun {
        len: cell.text.len(),
        font: text_font,
        color: fg,
        background_color: None,
        underline: cell.decor.underline.then_some(UnderlineStyle {
            thickness: px(1.),
            color: Some(fg),
            wavy: false,
        }),
        strikethrough: cell
            .decor
            .strikeout
            .then_some(StrikethroughStyle { thickness: px(1.), color: Some(fg) }),
    }
}

fn same_cell_style(a: &TerminalCell, b: &TerminalCell) -> bool {
    a.font == b.font && a.decor == b.decor && a.foreground == b.foreground && a.background == b.background
}

fn segment_break(cell: &TerminalCell) -> bool {
    cell.layout.hidden || cell.layout.wide_spacer || cell.text.is_empty()
}

fn finish_segment(segments: &mut Vec<RowSegment>, current: &mut Option<RowSegment>) {
    if let Some(segment) = current.take() {
        segments.push(segment);
    }
}

fn continues_segment(
    current: Option<&RowSegment>,
    previous: Option<&TerminalCell>,
    cell: &TerminalCell,
) -> bool {
    if current.is_none() || cell.layout.wide {
        return false;
    }
    previous.is_some_and(|prev| same_cell_style(prev, cell))
}

fn append_cell(current: &mut Option<RowSegment>, cell: &TerminalCell) {
    if let Some(segment) = current.as_mut() {
        let fg = hsla(if cell.decor.inverse { cell.background } else { cell.foreground });
        segment.colors.push((segment.text.len(), fg));
        segment.text.push_str(&cell.text);
        segment.runs.push(cell_run(cell, fg));
    }
}

/// Build column-positioned text segments and foreground colours for one terminal row.
pub(crate) fn row_text(row: &TerminalRow, cols: u16) -> RowText {
    let mut segments = Vec::new();
    let mut current: Option<RowSegment> = None;
    let mut previous: Option<&TerminalCell> = None;
    for (index, cell) in row.cells.iter().take(usize::from(cols)).enumerate() {
        let col = u16::try_from(index).unwrap_or(u16::MAX);
        if segment_break(cell) {
            finish_segment(&mut segments, &mut current);
            previous = None;
            continue;
        }
        if !continues_segment(current.as_ref(), previous, cell) {
            finish_segment(&mut segments, &mut current);
            current = Some(RowSegment { col, text: String::new(), runs: Vec::new(), colors: Vec::new() });
        }
        append_cell(&mut current, cell);
        previous = Some(cell);
        if cell.layout.wide {
            finish_segment(&mut segments, &mut current);
            previous = None;
        }
    }
    finish_segment(&mut segments, &mut current);
    RowText { segments }
}

fn paint_graphics(window: &mut Window, paint: &TerminalPaint<'_>, layers: &[TerminalGraphicLayer]) {
    #[cfg(test)]
    PAINT_GRAPHICS_CALLS.fetch_add(1, Ordering::Relaxed);
    for layer in layers {
        for graphic in graphics_for_layer(&paint.snapshot.graphics, *layer) {
            let Some(image) = paint.images.get(&(graphic.image_id, graphic.generation)) else {
                continue;
            };
            let mut bounds = Bounds::new(point(px(0.), px(0.)), size(px(0.), px(0.)));
            graphic_bounds(graphic, paint.bounds.origin, paint.geometry, &mut bounds);
            let _paint = window.paint_image(bounds, bounds, Corners::default(), Arc::clone(image), 0, false);
        }
    }
}

fn background_bounds(
    run: &BackgroundRun,
    origin: Point<Pixels>,
    geometry: TerminalGeometry,
    row_y: Pixels,
) -> Bounds<Pixels> {
    let x = origin.x + px(run.start as f32 * f32::from(geometry.cell_w_px));
    let width = px(run.len as f32 * f32::from(geometry.cell_w_px));
    Bounds::new(point(x, row_y), size(width, px(f32::from(geometry.cell_h_px))))
}

fn row_y(origin: Point<Pixels>, geometry: TerminalGeometry, index: u16) -> Pixels {
    origin.y + px(f32::from(index) * f32::from(geometry.cell_h_px))
}

fn baseline_origin(x: Pixels, row_y: Pixels, ascent: Pixels) -> Point<Pixels> {
    point(x, row_y + ascent)
}

fn glyph_origin(baseline: Point<Pixels>, offset: Point<Pixels>) -> Point<Pixels> {
    point(baseline.x + offset.x, baseline.y + offset.y)
}

fn paint_backgrounds(
    window: &mut Window,
    paint: &TerminalPaint<'_>,
    row_index: u16,
    row: &TerminalRow,
    row_y: Pixels,
) {
    #[cfg(test)]
    PAINT_BACKGROUND_CALLS.fetch_add(1, Ordering::Relaxed);
    let theme = paint.style.theme;
    let geometry = paint.geometry;
    for run in
        background_runs(row, row_index, geometry.cols, paint.snapshot, paint.style.selection, theme.selection)
    {
        window.paint_quad(fill(background_bounds(&run, paint.bounds.origin, geometry, row_y), run.color));
    }
}

fn paint_glyphs(window: &mut Window, paint: &TerminalPaint<'_>, row: &TerminalRow, row_y: Pixels) {
    let geometry = paint.geometry;
    let row_text = row_text(row, geometry.cols);
    let font_size = px(TERMINAL_FONT_SIZE);
    for segment in &row_text.segments {
        let layout = window.text_system().layout_line(&segment.text, font_size, &segment.runs, None);
        let x = paint.bounds.origin.x + px(f32::from(segment.col) * f32::from(geometry.cell_w_px));
        let baseline = baseline_origin(x, row_y, layout.ascent);
        for run in &layout.runs {
            for glyph in &run.glyphs {
                let color = glyph_color(&segment.colors, glyph.index, paint.style.theme.foreground);
                let at = glyph_origin(baseline, glyph.position);
                #[cfg(test)]
                PAINTED_GLYPHS.with(|positions| {
                    positions.borrow_mut().push((f32::from(at.x), f32::from(at.y)));
                });
                let _paint = if glyph.is_emoji {
                    window.paint_emoji(at, run.font_id, glyph.id, font_size)
                } else {
                    window.paint_glyph(at, run.font_id, glyph.id, font_size, color)
                };
            }
        }
    }
}

fn paint_row(window: &mut Window, paint: &TerminalPaint<'_>, index: usize, row: &TerminalRow) {
    #[cfg(test)]
    PAINT_ROW_CALLS.fetch_add(1, Ordering::Relaxed);
    let row_index = u16::try_from(index).unwrap_or(u16::MAX);
    let row_y = row_y(paint.bounds.origin, paint.geometry, row_index);
    paint_backgrounds(window, paint, row_index, row, row_y);
    paint_glyphs(window, paint, row, row_y);
}

/// Paint a complete terminal snapshot using batched quads, shaped text lines and images.
pub(crate) fn paint_terminal(window: &mut Window, paint: &TerminalPaint<'_>) {
    #[cfg(test)]
    PAINT_TERMINAL_CALLS.fetch_add(1, Ordering::Relaxed);
    let background = hsla(paint.snapshot.default_background);
    window.paint_quad(fill(paint.bounds, background));
    paint_graphics(
        window,
        paint,
        &[TerminalGraphicLayer::BelowCellBackground, TerminalGraphicLayer::BelowText],
    );
    for (index, row) in paint.snapshot.lines.iter().take(usize::from(paint.geometry.rows)).enumerate() {
        paint_row(window, paint, index, row);
    }
    let mut cursor = Bounds::new(point(px(0.), px(0.)), size(px(0.), px(0.)));
    if cursor_bounds(paint.snapshot.cursor, paint.bounds.origin, paint.geometry, &mut cursor) {
        window.paint_quad(fill(cursor, paint.style.theme.accent));
    }
    paint_graphics(window, paint, &[TerminalGraphicLayer::AboveText]);
}

#[cfg(test)]
#[path = "canvas_tests.rs"]
mod tests;

use super::*;
use crate::services::{
    TerminalCellLayout, TerminalDecor, TerminalEngineKind, TerminalFont, TerminalId, TerminalModes,
};

fn cell(text: &str, bg: TerminalColor) -> TerminalCell {
    TerminalCell {
        text: text.into(),
        foreground: TerminalColor::new(230, 230, 230),
        background: bg,
        font: TerminalFont::default(),
        decor: TerminalDecor::default(),
        layout: TerminalCellLayout::default(),
    }
}

fn graphic(id: u32, layer: TerminalGraphicLayer, z: i32) -> TerminalGraphic {
    TerminalGraphic {
        image_id: id,
        placement_id: 1,
        layer,
        z_index: z,
        viewport_col: 1,
        viewport_row: 2,
        grid_cols: 1,
        grid_rows: 1,
        cell_offset_x: 2,
        cell_offset_y: 3,
        pixel_width: 10,
        pixel_height: 8,
        source_x: 0,
        source_y: 0,
        source_width: 10,
        source_height: 8,
        width: 10,
        height: 8,
        generation: 1,
        bgra: vec![0; 10 * 8 * 4],
    }
}

fn snapshot() -> TerminalSnapshot {
    TerminalSnapshot {
        id: TerminalId(1),
        revision: 1,
        engine: TerminalEngineKind::Alacritty,
        cols: 4,
        rows: 2,
        lines: vec![],
        cursor: TerminalCursor { col: 1, row: 0, visible: true, shape: TerminalCursorShape::Block },
        default_foreground: TerminalColor::new(230, 230, 230),
        default_background: TerminalColor::new(10, 10, 10),
        palette: vec![],
        modes: TerminalModes::default(),
        osc7501: None,
        graphics: vec![],
        scrollback_lines: 0,
    }
}

/// # Panics
#[test]
fn geometry_cells_colour_and_selection_helpers() {
    assert_eq!(cells_along(f32::NAN, 10.0), 1);
    assert_eq!(cells_along(100.0, 0.0), 1);
    assert_eq!(cells_along(100.0, 10.0), 10);
    assert_eq!(cells_along(109.0, 10.0), 10);
    assert_eq!(cells_along(110.0, 10.0), 11);
    assert_eq!(cells_along(1_000_000.0, 1.0), 1000);
    let bounded = TerminalGeometry { cols: 1, rows: 1, cell_w_px: 1, cell_h_px: 1 };
    assert_eq!(TerminalGeometry::bounded(0, 0, 0, 0), bounded);
    assert_eq!(
        fit_geometry(100.0, 50.0, 10, 20),
        TerminalGeometry { cols: 10, rows: 2, cell_w_px: 10, cell_h_px: 20 }
    );
    assert_eq!(fit_geometry(0.0, 0.0, 0, 0), bounded);
    assert_eq!(hsla(TerminalColor::new(0x12, 0x34, 0x56)), rgb(0x123456).into());
    let selection = TerminalSelection { start: (1, 2), end: (0, 1) };
    assert!(selection.contains(0, 1) && selection.contains(0, 2) && selection.contains(1, 2));
    assert!(!selection.contains(0, 0) && !selection.contains(1, 3) && !selection.contains(2, 0));
    let runs = [(0, rgb(1).into()), (3, rgb(2).into())];
    assert_eq!(glyph_color(&runs, 4, rgb(9).into()), rgb(2).into());
    assert_eq!(glyph_color(&[(3, rgb(2).into())], 1, rgb(9).into()), rgb(9).into());
}

/// # Panics
#[test]
fn background_runs_batch_and_honor_selection() {
    let a = TerminalColor::new(1, 2, 3);
    let b = TerminalColor::new(4, 5, 6);
    let mut second = cell("b", a);
    second.decor.inverse = true;
    let row = TerminalRow { cells: vec![cell("a", a), second, cell("c", b)], wrapped: false };
    let snap = snapshot();
    let selection = TerminalSelection { start: (0, 1), end: (0, 2) };
    let runs = background_runs(&row, 0, 4, &snap, Some(selection), rgb(0x112233).into());
    let spans: Vec<(usize, usize)> = runs.iter().map(|r| (r.start, r.len)).collect();
    assert_eq!(spans, [(0, 1), (1, 2), (3, 1)]);
    assert_eq!(runs.last().map(|r| r.color), Some(hsla(snap.default_background)));
    assert_eq!(runs.get(1).map(|r| r.color), Some(rgb(0x112233).into()));
    let plain = background_runs(&row, 1, 4, &snap, None, rgb(0).into());
    let colors: Vec<Hsla> = plain.iter().map(|r| r.color).collect();
    assert_eq!(
        colors,
        [rgb(0x010203).into(), rgb(0xe6e6e6).into(), rgb(0x040506).into(), hsla(snap.default_background)]
    );
}

/// # Panics
#[test]
fn graphics_order_and_pixel_bounds() {
    let mut graphics = vec![
        graphic(1, TerminalGraphicLayer::AboveText, 4),
        graphic(2, TerminalGraphicLayer::AboveText, 1),
        graphic(3, TerminalGraphicLayer::BelowText, 0),
    ];
    let above = graphics_for_layer(&graphics, TerminalGraphicLayer::AboveText);
    assert_eq!(above.iter().map(|g| g.image_id).collect::<Vec<_>>(), [2, 1]);
    assert_eq!(graphics_for_layer(&graphics, TerminalGraphicLayer::BelowCellBackground).len(), 0);
    let geometry = TerminalGeometry { cols: 5, rows: 5, cell_w_px: 10, cell_h_px: 20 };
    let first = graphics.first_mut().expect("first graphic");
    first.viewport_col = 2;
    let mut bounds = Bounds::new(point(px(0.), px(0.)), size(px(0.), px(0.)));
    graphic_bounds(first, point(px(5.), px(7.)), geometry, &mut bounds);
    assert_eq!(bounds.origin, point(px(27.), px(50.)));
    assert_eq!(bounds.size, size(px(10.), px(8.)));
    graphics.clear();
    assert!(graphics.is_empty());
}

/// # Panics
#[test]
fn cursor_shape_bounds_and_hidden_states() {
    let snap = snapshot();
    let geometry = TerminalGeometry { cols: 5, rows: 5, cell_w_px: 10, cell_h_px: 20 };
    let origin = point(px(0.), px(0.));
    let mut bounds = Bounds::new(point(px(0.), px(0.)), size(px(0.), px(0.)));
    assert!(cursor_bounds(snap.cursor, origin, geometry, &mut bounds), "visible cursor");
    assert_eq!(bounds.origin, point(px(10.), px(0.)));
    let moved = TerminalCursor { col: 2, row: 1, ..snap.cursor };
    assert!(cursor_bounds(moved, point(px(5.), px(7.)), geometry, &mut bounds), "offset cursor");
    assert_eq!(bounds.origin, point(px(25.), px(27.)));
    for (shape, expected) in [
        (TerminalCursorShape::Underline, size(px(10.), px(2.))),
        (TerminalCursorShape::Beam, size(px(2.), px(20.))),
        (TerminalCursorShape::HollowBlock, size(px(10.), px(20.))),
    ] {
        let mut bounds = Bounds::new(point(px(0.), px(0.)), size(px(0.), px(0.)));
        assert!(cursor_bounds(TerminalCursor { shape, ..snap.cursor }, origin, geometry, &mut bounds));
        assert_eq!(bounds.size, expected);
    }
    for cursor in [
        TerminalCursor { shape: TerminalCursorShape::Hidden, ..snap.cursor },
        TerminalCursor { col: 9, ..snap.cursor },
        TerminalCursor { row: 9, ..snap.cursor },
        TerminalCursor { visible: false, ..snap.cursor },
    ] {
        assert!(!cursor_bounds(cursor, origin, geometry, &mut bounds));
    }
}

/// # Panics
#[test]
fn paint_geometry_helpers_compute_offsets() {
    let geometry = TerminalGeometry { cols: 5, rows: 5, cell_w_px: 10, cell_h_px: 20 };
    let origin = point(px(5.), px(7.));
    let run = BackgroundRun { start: 2, len: 3, color: rgb(0).into() };
    let bounds = background_bounds(&run, origin, geometry, px(27.));
    assert_eq!(bounds.origin, point(px(25.), px(27.)));
    assert_eq!(bounds.size, size(px(30.), px(20.)));
    assert_eq!(row_y(origin, geometry, 3), px(67.));
    assert_eq!(baseline_origin(px(5.), px(27.), px(3.)), point(px(5.), px(30.)));
    assert_eq!(glyph_origin(point(px(5.), px(7.)), point(px(2.), px(3.))), point(px(7.), px(10.)));
}

/// # Panics
#[test]
fn row_text_carries_styles_and_skips_hidden_cells() {
    let bg = TerminalColor::new(1, 2, 3);
    let mut bold = cell("a", bg);
    bold.font.bold = true;
    let mut italic = cell("b", bg);
    italic.font.italic = true;
    italic.decor.inverse = true;
    let mut decorated = cell("c", bg);
    decorated.decor.underline = true;
    decorated.decor.strikeout = true;
    let mut hidden = cell("z", bg);
    hidden.layout.hidden = true;
    let mut spacer = cell("", bg);
    spacer.layout.wide_spacer = true;
    let empty = cell("", bg);
    let row =
        TerminalRow { cells: vec![bold, italic, decorated, hidden.clone(), spacer, empty], wrapped: false };
    let built = row_text(&row, 8);
    assert_eq!(built.text, "abc");
    assert_eq!(built.runs.len(), 3);
    let first = built.runs.first().expect("first run");
    let second = built.runs.get(1).expect("second run");
    let third = built.runs.get(2).expect("third run");
    assert_eq!(first.font.weight, FontWeight::BOLD);
    assert_eq!(second.font.style, FontStyle::Italic);
    assert_eq!(built.colors.get(1).map(|(_, color)| *color), Some(hsla(bg)));
    assert_eq!(second.color, hsla(bg));
    assert_eq!(first.color, hsla(TerminalColor::new(230, 230, 230)));
    assert!(third.underline.is_some() && third.strikethrough.is_some());
    assert!(first.underline.is_none() && first.strikethrough.is_none());
    assert_eq!(row_text(&row, 1).text, "a");
    assert!(row_text(&TerminalRow { cells: vec![hidden], wrapped: false }, 4).text.is_empty());
}

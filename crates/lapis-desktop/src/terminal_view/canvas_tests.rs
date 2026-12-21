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
    assert_eq!(built.segments.len(), 3);
    let first = built.segments.first().expect("first segment");
    let second = built.segments.get(1).expect("second segment");
    let third = built.segments.get(2).expect("third segment");
    assert_eq!((first.col, first.text.as_str()), (0, "a"));
    assert_eq!((second.col, second.text.as_str()), (1, "b"));
    assert_eq!((third.col, third.text.as_str()), (2, "c"));
    assert_eq!(first.runs.len(), 1);
    assert_eq!(first.runs.first().expect("first run").font.weight, FontWeight::BOLD);
    assert_eq!(second.runs.first().expect("second run").font.style, FontStyle::Italic);
    assert_eq!(second.colors.first().map(|(_, color)| *color), Some(hsla(bg)));
    assert_eq!(third.runs.first().expect("third run").color, hsla(TerminalColor::new(230, 230, 230)));
    assert_eq!(first.runs.first().expect("first run").color, hsla(TerminalColor::new(230, 230, 230)));
    assert!(third.runs.first().is_some_and(|run| run.underline.is_some() && run.strikethrough.is_some()));
    assert!(first.runs.first().is_some_and(|run| run.underline.is_none() && run.strikethrough.is_none()));
    let narrow = row_text(&row, 1);
    assert_eq!(narrow.segments.first().map(|segment| segment.text.as_str()), Some("a"));
    assert!(row_text(&TerminalRow { cells: vec![hidden], wrapped: false }, 4).segments.is_empty());
}

/// # Panics
#[test]
fn row_text_breaks_on_hidden_spacer_and_empty_cells() {
    let bg = TerminalColor::new(1, 2, 3);
    let mut hidden = cell("h", bg);
    hidden.layout.hidden = true;
    let mut spacer = cell("s", bg);
    spacer.layout.wide_spacer = true;
    let row = TerminalRow {
        cells: vec![cell("a", bg), hidden, spacer, cell("b", bg), cell("", bg), cell("c", bg)],
        wrapped: false,
    };
    let built = row_text(&row, 6);
    let segments: Vec<(u16, &str)> =
        built.segments.iter().map(|segment| (segment.col, segment.text.as_str())).collect();
    assert_eq!(segments, [(0, "a"), (3, "b"), (5, "c")]);
    let empty = row_text(&TerminalRow { cells: vec![], wrapped: false }, 4);
    assert!(empty.segments.is_empty());
    assert!(row_text(&row, 0).segments.is_empty());
}

/// # Panics
#[test]
fn row_text_groups_contiguous_matching_styles_only() {
    let bg = TerminalColor::new(1, 2, 3);
    let same = TerminalRow { cells: vec![cell("a", bg), cell("b", bg)], wrapped: false };
    let built = row_text(&same, 2);
    assert_eq!(built.segments.len(), 1);
    assert_eq!(built.segments.first().map(|s| (s.col, s.text.as_str())), Some((0, "ab")));
    let mut bold = cell("b", bg);
    bold.font.bold = true;
    let mut italic = cell("b", bg);
    italic.decor.underline = true;
    let mut recolor = cell("b", bg);
    recolor.foreground = TerminalColor::new(9, 9, 9);
    for variant in [bold, italic, recolor, cell("b", TerminalColor::new(4, 5, 6))] {
        let row = TerminalRow { cells: vec![cell("a", bg), variant], wrapped: false };
        let built = row_text(&row, 2);
        assert_eq!(built.segments.len(), 2);
        assert_eq!(
            built.segments.iter().map(|s| (s.col, s.text.as_str())).collect::<Vec<_>>(),
            [(0, "a"), (1, "b")]
        );
    }
}

/// # Panics
#[test]
fn row_text_preserves_empty_columns_for_exact_grid_placement() {
    let bg = TerminalColor::new(1, 2, 3);
    let mut cells = vec![cell("a", bg)];
    cells.extend((0..9).map(|_| cell("", bg)));
    cells.push(cell("│", bg));
    let row = TerminalRow { cells, wrapped: false };
    let built = row_text(&row, 12);
    assert_eq!(built.segments.len(), 2);
    assert_eq!(built.segments.first().map(|s| (s.col, s.text.as_str())), Some((0, "a")));
    assert_eq!(built.segments.get(1).map(|s| (s.col, s.text.as_str())), Some((10, "│")));
    let mut wide = cell("界", bg);
    wide.layout.wide = true;
    let row = TerminalRow { cells: vec![cell("a", bg), wide, cell("", bg), cell("b", bg)], wrapped: false };
    let built = row_text(&row, 4);
    let cols: Vec<(u16, &str)> =
        built.segments.iter().map(|segment| (segment.col, segment.text.as_str())).collect();
    assert_eq!(cols, [(0, "a"), (1, "界"), (3, "b")]);
}

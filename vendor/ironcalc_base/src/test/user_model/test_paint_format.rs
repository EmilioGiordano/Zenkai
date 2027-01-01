#![allow(clippy::unwrap_used)]

use crate::{
    cell_store::CellStore,
    constants::{DEFAULT_ROW_HEIGHT, LAST_COLUMN, LAST_ROW, ROW_HEIGHT_FACTOR},
    expressions::types::Area,
    test::user_model::util::new_empty_user_model,
    types::{Cell, Col, Color, Row, Style},
    PaintFormatError, UserModel,
};

fn area(sheet: u32, row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet,
        row,
        column,
        width,
        height,
    }
}

#[test]
fn paint_format_tiles_2x2_onto_4x4_in_one_undo_step_and_keeps_values() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 1, 1, 1), "font.b", "true")
        .unwrap();
    model
        .update_range_style(&area(0, 1, 2, 1, 1), "font.i", "true")
        .unwrap();
    model
        .update_range_style(&area(0, 2, 1, 1, 1), "fill.bg_color", "#FF0000")
        .unwrap();
    model
        .update_range_style(&area(0, 2, 2, 1, 1), "num_fmt", "0.00%")
        .unwrap();
    model.set_user_input(0, 4, 4, "42").unwrap();
    model.set_user_input(0, 5, 5, "=D4*2").unwrap();
    let old_d4_style = model.get_cell_style(0, 4, 4).unwrap();

    let src = [
        [
            model.get_cell_style(0, 1, 1).unwrap(),
            model.get_cell_style(0, 1, 2).unwrap(),
        ],
        [
            model.get_cell_style(0, 2, 1).unwrap(),
            model.get_cell_style(0, 2, 2).unwrap(),
        ],
    ];

    let painted = model
        .paint_format(&area(0, 1, 1, 2, 2), &area(0, 4, 4, 4, 4))
        .unwrap();
    assert_eq!(painted, Some(area(0, 4, 4, 4, 4)));
    assert_eq!(model.get_formatted_cell_value(0, 4, 4).unwrap(), "42");
    assert_eq!(model.get_cell_content(0, 5, 5).unwrap(), "=D4*2");
    for dr in 0..4 {
        for dc in 0..4 {
            assert_eq!(
                model.get_cell_style(0, 4 + dr, 4 + dc).unwrap(),
                src[(dr % 2) as usize][(dc % 2) as usize],
                "({dr}, {dc})"
            );
        }
    }

    model.undo().unwrap();
    assert_eq!(model.get_cell_style(0, 4, 4).unwrap(), old_d4_style);
    assert!(model
        .model
        .workbook
        .worksheet(0)
        .unwrap()
        .cell(4, 5)
        .is_none());

    model.redo().unwrap();
    assert_eq!(model.get_cell_style(0, 4, 4).unwrap(), src[0][0]);
    assert_eq!(model.get_cell_style(0, 7, 7).unwrap(), src[1][1]);
}

#[test]
fn paint_format_replaces_target_style_with_unformatted_source() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 2, "keep").unwrap();
    model
        .update_range_style(&area(0, 1, 2, 1, 1), "fill.bg_color", "#00FF00")
        .unwrap();
    assert_ne!(
        model.get_cell_style(0, 1, 2).unwrap().fill.color,
        Color::None
    );

    model
        .paint_format(&area(0, 1, 1, 1, 1), &area(0, 1, 2, 1, 1))
        .unwrap();
    assert_eq!(
        model.get_cell_style(0, 1, 2).unwrap().fill.color,
        Color::None
    );
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "keep");
}

#[test]
fn paint_format_snapshots_source_when_ranges_overlap() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 1, 1, 1), "font.b", "true")
        .unwrap();
    model
        .update_range_style(&area(0, 1, 2, 1, 1), "font.i", "true")
        .unwrap();
    model
        .update_range_style(&area(0, 2, 1, 1, 1), "font.u", "true")
        .unwrap();
    model
        .update_range_style(&area(0, 2, 2, 1, 1), "font.strike", "true")
        .unwrap();
    let expected = [
        [
            model.get_cell_style(0, 1, 1).unwrap(),
            model.get_cell_style(0, 1, 2).unwrap(),
        ],
        [
            model.get_cell_style(0, 2, 1).unwrap(),
            model.get_cell_style(0, 2, 2).unwrap(),
        ],
    ];

    model
        .paint_format(&area(0, 1, 1, 2, 2), &area(0, 2, 2, 2, 2))
        .unwrap();
    for dr in 0..2 {
        for dc in 0..2 {
            assert_eq!(
                model.get_cell_style(0, 2 + dr, 2 + dc).unwrap(),
                expected[dr as usize][dc as usize]
            );
        }
    }
}

#[test]
fn paint_format_that_changes_nothing_records_no_undo_step() {
    let mut model = new_empty_user_model();
    assert_eq!(
        model
            .paint_format(&area(0, 1, 1, 2, 2), &area(0, 4, 4, 4, 4))
            .unwrap(),
        None
    );
    assert!(!model.can_undo());

    model
        .update_range_style(&area(0, 1, 1, 1, 1), "font.b", "true")
        .unwrap();
    model.set_user_input(0, 1, 1, "x").unwrap();
    let undo_before = model.can_undo();
    assert!(undo_before);
    assert_eq!(
        model
            .paint_format(&area(0, 1, 1, 1, 1), &area(0, 1, 1, 1, 1))
            .unwrap(),
        None
    );
    // Undoing once reverts the user input, not a no-op paint.
    model.undo().unwrap();
    assert_eq!(model.get_cell_content(0, 1, 1).unwrap(), "");
}

#[test]
fn paint_format_refuses_block_past_sheet_edge_without_mutating() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 2, 1, LAST_ROW), "font.b", "true")
        .unwrap();
    let err = model
        .paint_format(&area(0, 1, 2, 1, LAST_ROW), &area(0, 5, 4, 1, 1))
        .unwrap_err();
    assert_eq!(err, PaintFormatError::PastSheetEdge);
    assert!(!model.get_cell_style(0, 5, 4).unwrap().font.b);
}

#[test]
fn paint_format_handles_whole_columns_and_whole_rows_with_line_styles() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 2, 1, LAST_ROW), "font.b", "true")
        .unwrap();
    model.set_columns_width(0, 4, 4, 180.0).unwrap();
    let width_before = model.get_column_width(0, 4).unwrap();

    let painted = model
        .paint_format(&area(0, 1, 2, 1, LAST_ROW), &area(0, 1, 4, 4, LAST_ROW))
        .unwrap();
    assert_eq!(painted, Some(area(0, 1, 4, 4, LAST_ROW)));
    assert!(model.get_cell_style(0, 1, 4).unwrap().font.b);
    assert!(model.get_cell_style(0, LAST_ROW, 7).unwrap().font.b);
    assert_eq!(model.get_column_width(0, 4).unwrap(), width_before);
    // Stored as column style, not 1M empty cells.
    assert!(model
        .model
        .workbook
        .worksheet(0)
        .unwrap()
        .sheet_data
        .is_empty());

    model.undo().unwrap();
    assert!(!model.get_cell_style(0, 1, 4).unwrap().font.b);
    assert_eq!(model.get_column_width(0, 4).unwrap(), width_before);

    // Whole row 2 onto whole rows 4:6.
    model
        .update_range_style(&area(0, 2, 1, LAST_COLUMN, 1), "font.i", "true")
        .unwrap();
    let painted_rows = model
        .paint_format(
            &area(0, 2, 1, LAST_COLUMN, 1),
            &area(0, 4, 1, LAST_COLUMN, 3),
        )
        .unwrap();
    assert_eq!(painted_rows, Some(area(0, 4, 1, LAST_COLUMN, 3)));
    assert!(model.get_cell_style(0, 4, 1).unwrap().font.i);
    assert!(model.get_cell_style(0, 6, LAST_COLUMN).unwrap().font.i);
    model.undo().unwrap();
    assert!(!model.get_cell_style(0, 4, 1).unwrap().font.i);
}

#[test]
fn paint_format_survives_history_serialization() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 1, 1, 1), "font.b", "true")
        .unwrap();
    model
        .paint_format(&area(0, 1, 1, 1, 1), &area(0, 2, 2, 2, 2))
        .unwrap();
    let bytes = model.to_bytes_with_history().unwrap();
    let mut restored = crate::UserModel::from_bytes_with_history(&bytes, "en").unwrap();
    assert!(restored.get_cell_style(0, 2, 2).unwrap().font.b);
    restored.undo().unwrap();
    assert!(!restored.get_cell_style(0, 2, 2).unwrap().font.b);
    restored.redo().unwrap();
    assert!(restored.get_cell_style(0, 2, 2).unwrap().font.b);
}

#[test]
fn paint_format_whole_column_with_many_unstyled_values_and_few_styled_cells() {
    let mut model = new_empty_user_model();
    {
        let ws = model.model.workbook.worksheet_mut(0).unwrap();
        for r in 1..=LAST_ROW {
            ws.set_cell_with_number(r, 2, f64::from(r), 0).unwrap();
        }
        for r in 1..=50 {
            ws.set_cell_with_number(r, 1, f64::from(r), 0).unwrap();
        }
    }
    model
        .update_range_style(&area(0, 5, 2, 1, 1), "font.b", "true")
        .unwrap();
    model
        .update_range_style(&area(0, 500_000, 2, 1, 1), "font.i", "true")
        .unwrap();
    model
        .update_range_style(&area(0, LAST_ROW, 2, 1, 1), "num_fmt", "0.00%")
        .unwrap();

    let painted = model
        .paint_format(&area(0, 1, 2, 1, LAST_ROW), &area(0, 1, 4, 2, LAST_ROW))
        .unwrap();
    assert_eq!(painted, Some(area(0, 1, 4, 2, LAST_ROW)));
    assert!(model.get_cell_style(0, 5, 4).unwrap().font.b);
    assert!(model.get_cell_style(0, 5, 5).unwrap().font.b);
    assert!(model.get_cell_style(0, 500_000, 4).unwrap().font.i);
    assert_eq!(
        model.get_cell_style(0, LAST_ROW, 5).unwrap().num_fmt,
        "0.00%"
    );
    assert!(!model.get_cell_style(0, 1, 4).unwrap().font.b);
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "1");
    assert_eq!(
        model.get_cell_content(0, LAST_ROW, 2).unwrap(),
        LAST_ROW.to_string()
    );
    {
        let ws = model.model.workbook.worksheet(0).unwrap();
        assert!(ws.cell(1, 4).is_none());
        assert!(ws.cell(10, 4).is_none());
        assert!(ws.cell(5, 4).is_some());
    }

    // Painting the whole column onto itself is a no-op even with >1M unstyled values.
    assert_eq!(
        model
            .paint_format(&area(0, 1, 2, 1, LAST_ROW), &area(0, 1, 2, 1, LAST_ROW))
            .unwrap(),
        None
    );

    model.undo().unwrap();
    assert!(!model.get_cell_style(0, 5, 4).unwrap().font.b);
    assert!(model
        .model
        .workbook
        .worksheet(0)
        .unwrap()
        .cell(5, 4)
        .is_none());

    // Whole-sheet paint keeps only styled cells when >1M unstyled values are present.
    model.new_sheet().unwrap();
    let sheet_paint = model
        .paint_format(
            &area(0, 1, 1, LAST_COLUMN, LAST_ROW),
            &area(1, 1, 1, LAST_COLUMN, LAST_ROW),
        )
        .unwrap();
    assert_eq!(sheet_paint, Some(area(1, 1, 1, LAST_COLUMN, LAST_ROW)));
    assert!(model.get_cell_style(1, 5, 2).unwrap().font.b);
    assert!(model.get_cell_style(1, 500_000, 2).unwrap().font.i);
    assert_eq!(
        model.get_cell_style(1, LAST_ROW, 2).unwrap().num_fmt,
        "0.00%"
    );
    assert_eq!(
        model
            .model
            .workbook
            .worksheet(1)
            .unwrap()
            .sheet_data
            .row_count(),
        3
    );
}

#[test]
fn paint_format_finite_source_onto_whole_columns_respects_uniformity_and_limit() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 1, 1, 2), "font.b", "true")
        .unwrap();
    let uniform = model
        .paint_format(&area(0, 1, 1, 1, 2), &area(0, 1, 4, 2, LAST_ROW))
        .unwrap();
    assert_eq!(uniform, Some(area(0, 1, 4, 2, LAST_ROW)));
    assert!(model.get_cell_style(0, 1, 4).unwrap().font.b);
    assert!(model.get_cell_style(0, LAST_ROW, 5).unwrap().font.b);

    // Non-uniform finite source whose height divides LAST_ROW cannot tile within budget.
    model
        .update_range_style(&area(0, 2, 1, 1, 1), "font.i", "true")
        .unwrap();
    let err = model
        .paint_format(&area(0, 1, 1, 1, 2), &area(0, 1, 6, 1, LAST_ROW))
        .unwrap_err();
    assert_eq!(err, PaintFormatError::PatternNotSupported);
    assert!(!model.get_cell_style(0, 1, 6).unwrap().font.b);
    assert!(!model.get_cell_style(0, 2, 6).unwrap().font.i);
}

#[test]
fn paint_format_refuses_more_than_the_cell_limit_without_mutating() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 1, 1, 1), "font.b", "true")
        .unwrap();
    let err = model
        .paint_format(&area(0, 1, 1, 1, 1), &area(0, 2, 2, 1001, 1000))
        .unwrap_err();
    assert_eq!(err, PaintFormatError::TooManyCells);
    assert!(!model.get_cell_style(0, 2, 2).unwrap().font.b);
}

#[test]
fn paint_format_refuses_by_the_cells_it_changes_not_by_the_painted_area() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 1, 1, 1), "font.b", "true")
        .unwrap();
    let rows = area(0, 1, 1, LAST_COLUMN, 100);
    let painted = model.paint_format(&area(0, 1, 1, 2, 1), &rows).unwrap();
    assert_eq!(painted, Some(rows));
    assert!(model.get_cell_style(0, 100, 3).unwrap().font.b);
    assert!(!model.get_cell_style(0, 100, 4).unwrap().font.b);
    assert!(model.get_cell_style(0, 50, LAST_COLUMN - 1).unwrap().font.b);
    assert!(!model.get_cell_style(0, 50, LAST_COLUMN).unwrap().font.b);
    model.undo().unwrap();
    assert!(model.get_cell_style(0, 1, 1).unwrap().font.b);
    assert!(!model.get_cell_style(0, 100, 3).unwrap().font.b);

    let err = model
        .paint_format(&area(0, 1, 1, 2, 1), &area(0, 1, 1, LAST_COLUMN, 1025))
        .unwrap_err();
    assert_eq!(err, PaintFormatError::TooManyCells);
    assert!(!model.get_cell_style(0, 1, 3).unwrap().font.b);
}

#[test]
fn paint_format_counts_row_entries_in_the_change_cap() {
    let mut model = new_empty_user_model();
    let source = area(0, 2, 1, LAST_COLUMN, 1);
    model.update_range_style(&source, "font.i", "true").unwrap();
    let err = model
        .paint_format(&source, &area(0, 3, 1, LAST_COLUMN, 1_000_001))
        .unwrap_err();
    assert_eq!(err, PaintFormatError::TooManyCells);
    assert!(!model.get_cell_style(0, 3, 1).unwrap().font.i);

    let rows = area(0, 3, 1, LAST_COLUMN, 1_000_000);
    assert_eq!(model.paint_format(&source, &rows).unwrap(), Some(rows));
    assert!(model.get_cell_style(0, 1_000_002, 1).unwrap().font.i);
    assert!(!model.get_cell_style(0, 1_000_003, 1).unwrap().font.i);
}

fn line_entries_and_cells(model: &UserModel, sheet: u32) -> (Vec<Col>, Vec<Row>, CellStore) {
    let ws = model.model.workbook.worksheet(sheet).unwrap();
    (ws.cols.clone(), ws.rows.clone(), ws.sheet_data.clone())
}

#[test]
fn paint_format_leaves_rows_outside_the_sheet_alone_and_applies_whole() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 2, 1, LAST_ROW), "font.b", "true")
        .unwrap();
    model.new_sheet().unwrap();
    for sheet in [0, 1] {
        let ws = model.model.workbook.worksheet_mut(sheet).unwrap();
        ws.sheet_data.insert(0, 2, Cell::EmptyCell { s: 0 });
        ws.sheet_data.insert(0, 4, Cell::EmptyCell { s: 0 });
        ws.rows.push(Row {
            r: 0,
            height: 15.0,
            has_height: false,
            custom_format: true,
            custom_height: false,
            s: 0,
            hidden: false,
        });
    }

    let before = line_entries_and_cells(&model, 0);
    let painted = model
        .paint_format(&area(0, 1, 2, 1, LAST_ROW), &area(0, 1, 4, 2, LAST_ROW))
        .unwrap();
    assert_eq!(painted, Some(area(0, 1, 4, 2, LAST_ROW)));
    assert!(model.get_cell_style(0, 1, 4).unwrap().font.b);
    assert!(model.get_cell_style(0, LAST_ROW, 5).unwrap().font.b);
    {
        let ws = model.model.workbook.worksheet(0).unwrap();
        assert_eq!(ws.sheet_data.get(0, 4).map(Cell::get_style), Some(0));
        assert!(ws.sheet_data.get(0, 5).is_none());
        assert_eq!(ws.rows, before.1);
    }
    model.undo().unwrap();
    assert_eq!(line_entries_and_cells(&model, 0), before);

    let before = line_entries_and_cells(&model, 1);
    let painted = model
        .paint_format(
            &area(0, 1, 1, LAST_COLUMN, LAST_ROW),
            &area(1, 1, 1, LAST_COLUMN, LAST_ROW),
        )
        .unwrap();
    assert_eq!(painted, Some(area(1, 1, 1, LAST_COLUMN, LAST_ROW)));
    assert!(model.get_cell_style(1, 7, 2).unwrap().font.b);
    {
        let ws = model.model.workbook.worksheet(1).unwrap();
        assert_eq!(ws.sheet_data.get(0, 2).map(Cell::get_style), Some(0));
        assert_eq!(ws.sheet_data.get(0, 4).map(Cell::get_style), Some(0));
        assert_eq!(ws.rows, before.1);
    }
    model.undo().unwrap();
    assert_eq!(line_entries_and_cells(&model, 1), before);
}

#[test]
fn paint_format_clears_the_first_of_repeated_row_entries_in_place() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 1, 1, 1), "font.b", "true")
        .unwrap();
    model
        .update_range_style(&area(0, 2, 1, 1, 1), "font.i", "true")
        .unwrap();
    {
        let ws = model.model.workbook.worksheet_mut(0).unwrap();
        let (bold, italic) = (ws.get_style(1, 1), ws.get_style(2, 1));
        for s in [bold, italic] {
            ws.rows.push(Row {
                r: 5,
                height: DEFAULT_ROW_HEIGHT / ROW_HEIGHT_FACTOR,
                has_height: false,
                custom_format: true,
                custom_height: false,
                s,
                hidden: false,
            });
        }
    }
    assert!(model.get_cell_style(0, 5, 3).unwrap().font.b);
    let before = line_entries_and_cells(&model, 0);

    model
        .paint_format(
            &area(0, 3, 1, LAST_COLUMN, 1),
            &area(0, 5, 1, LAST_COLUMN, 1),
        )
        .unwrap();
    let painted = model.get_cell_style(0, 5, 3).unwrap();
    assert!(!painted.font.b && !painted.font.i);
    model.undo().unwrap();
    assert_eq!(line_entries_and_cells(&model, 0), before);
}

#[test]
fn paint_format_keeping_quotes_leaves_each_text_as_it_was() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 1, 1, LAST_ROW), "font.b", "true")
        .unwrap();
    model.set_user_input(0, 1, 1, "'=1").unwrap();
    for (row, text) in [(1, "plain"), (2, "'=2"), (9, "'=9")] {
        model.set_user_input(0, row, 2, text).unwrap();
    }
    let depth = model.undo_depth();
    let (source, target) = (area(0, 1, 1, 1, LAST_ROW), area(0, 1, 2, 1, LAST_ROW));
    model.paint_format_keeping_quotes(&source, &target).unwrap();
    assert_eq!(model.undo_depth(), depth + 1);
    for (row, quoted) in [(1, false), (2, true), (9, true), (20, false)] {
        let style = model.get_cell_style(0, row, 2).unwrap();
        assert!(style.font.b, "{row}");
        assert_eq!(style.quote_prefix, quoted, "{row}");
    }
    let again = model.paint_format_keeping_quotes(&source, &target).unwrap();
    assert!(again.is_none());
    model.undo().unwrap();
    let style = model.get_cell_style(0, 9, 2).unwrap();
    assert!(!style.font.b && style.quote_prefix);
}

#[test]
fn paint_styles_gives_each_cell_its_format_in_one_step_and_keeps_quotes() {
    let mut model = new_empty_user_model();
    model
        .update_range_style(&area(0, 1, 2, 1, LAST_ROW), "font.b", "true")
        .unwrap();
    model.set_user_input(0, 2, 2, "'=1").unwrap();
    let plain = Style::default();
    let mut italic = Style::default();
    italic.font.i = true;
    let styles = [plain.clone(), italic.clone()];
    let depth = model.undo_depth();
    for keep_quotes in [true, false] {
        let painted = model
            .paint_styles(&area(0, 1, 2, 2, 3), &styles, keep_quotes, |row, _| {
                (row != 3).then(|| usize::from(row == 2))
            })
            .unwrap();
        assert!(painted.is_some());
        assert_eq!(model.undo_depth(), depth + 1);
        let quoted = model.get_cell_style(0, 2, 2).unwrap();
        assert_eq!(quoted.quote_prefix, keep_quotes);
        assert!(!quoted.font.b);
        assert_eq!(model.get_cell_style(0, 1, 2).unwrap(), plain);
        assert_eq!(model.get_cell_style(0, 3, 2).unwrap(), italic);
        assert_eq!(model.get_cell_style(0, 3, 3).unwrap(), italic);
        assert!(model.get_cell_style(0, 4, 2).unwrap().font.b);
        model.undo().unwrap();
        assert!(model.get_cell_style(0, 1, 2).unwrap().font.b);
        assert!(model.get_cell_style(0, 2, 2).unwrap().quote_prefix);
        assert_eq!(model.get_cell_style(0, 3, 3).unwrap(), plain);
    }
    let unknown = model.paint_styles(&area(0, 1, 1, 1, 1), &styles, false, |_, _| Some(2));
    assert!(matches!(unknown, Err(PaintFormatError::Model(_))));
}

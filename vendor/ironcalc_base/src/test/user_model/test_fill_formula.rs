#![allow(clippy::unwrap_used)]

use crate::constants::LAST_ROW;
use crate::expressions::types::Area;
use crate::test::user_model::util::new_empty_user_model;
use crate::types::Cell;
use crate::UserModel;

const FORMULAS: [&str; 12] = [
    "=A5+B5",
    "=$A5*B$2",
    "=SUM(A$1:B5)",
    "=SUM($A:$A)",
    "=Sheet2!A5+1",
    "=B5&\"x\"",
    "=IF(A5>0,A5,-A5)",
    "=SUM(A5:C7)",
    "=B5*2",
    "=A$1+$B5",
    "=ROW()+COLUMN()",
    "=A5",
];

fn model_with(source: &str) -> UserModel<'static> {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    for row in 1..=12 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
        model
            .set_user_input(0, row, 2, &format!("{}%", row * 3))
            .unwrap();
        model.set_user_input(0, row, 3, "text").unwrap();
        model
            .set_user_input(1, row, 1, &(row * 10).to_string())
            .unwrap();
    }
    model.set_user_input(0, 5, 6, source).unwrap();
    model.set_user_input(0, 8, 6, "=1+1").unwrap();
    model.set_user_input(0, 9, 7, "kept").unwrap();
    model
}

fn content(model: &UserModel) -> Vec<(i32, i32, Cell)> {
    let mut cells = snapshot(model).0;
    cells.retain(|(_, _, cell)| !matches!(cell, Cell::EmptyCell { .. }));
    cells
}

fn snapshot(model: &UserModel) -> (Vec<(i32, i32, Cell)>, Vec<String>, usize) {
    let worksheet = model.model.workbook.worksheet(0).unwrap();
    let mut cells: Vec<_> = worksheet
        .sheet_data
        .iter()
        .map(|(row, column, cell)| (row, column, cell.clone()))
        .collect();
    cells.sort_by_key(|(row, column, _)| (*row, *column));
    (
        cells,
        worksheet.shared_formulas.clone(),
        model.model.parsed_formulas[0].len(),
    )
}

fn fill_as_text(model: &mut UserModel, source: (i32, i32), target: &Area) {
    let mut writer = csv::WriterBuilder::new()
        .delimiter(b'\t')
        .from_writer(Vec::new());
    for row in target.row..target.row + target.height {
        let fields: Vec<String> = (target.column..target.column + target.width)
            .map(|column| {
                model
                    .model
                    .extend_to(target.sheet, source.0, source.1, row, column)
                    .unwrap()
            })
            .collect();
        writer.write_record(&fields).unwrap();
    }
    let tsv = String::from_utf8(writer.into_inner().unwrap()).unwrap();
    model.set_selected_cell(target.row, target.column).unwrap();
    model.paste_csv_string(target, &tsv).unwrap();
}

fn area(row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width,
        height,
    }
}

fn assert_same_fill(source_formula: &str, source: (i32, i32), target: &Area) {
    let mut by_text = model_with(source_formula);
    let mut by_sharing = model_with(source_formula);
    let before = content(&by_sharing);
    fill_as_text(&mut by_text, source, target);
    assert!(
        by_sharing.fill_formula(source, target).unwrap(),
        "{source_formula}"
    );
    let after = snapshot(&by_text);
    assert_eq!(snapshot(&by_sharing), after, "{source_formula} fill");

    by_text.undo().unwrap();
    by_sharing.undo().unwrap();
    assert_eq!(
        snapshot(&by_sharing),
        snapshot(&by_text),
        "{source_formula} undo"
    );
    assert_eq!(content(&by_sharing), before, "{source_formula} undo state");

    by_text.redo().unwrap();
    by_sharing.redo().unwrap();
    assert_eq!(snapshot(&by_sharing), after, "{source_formula} redo");
}

// Cells whose own style and whose references' formats differ from row to row, so a fill
// meets many (style, number format) pairs and creates styles part way through.
fn styled_model_with(source: &str) -> UserModel<'static> {
    let mut model = model_with(source);
    let formats = [
        "$#,##0.00",
        "0.0%",
        "d/m/yyyy",
        "#,##0.000",
        "General",
        "0.00",
    ];
    for row in 1..=12 {
        let format = formats[row as usize % formats.len()];
        model
            .update_range_style(&area(row, 1, 1, 1), "num_fmt", format)
            .unwrap();
    }
    model
        .update_range_style(&area(5, 6, 1, 1), "num_fmt", "0.00%")
        .unwrap();
    model
        .update_range_style(&area(7, 6, 1, 1), "font.b", "true")
        .unwrap();
    model
        .update_range_style(&area(8, 6, 1, 1), "font.i", "true")
        .unwrap();
    model
        .update_range_style(&area(10, 6, 1, 1), "fill.bg_color", "#334455")
        .unwrap();
    model
        .update_range_style(&area(11, 6, 1, 1), "num_fmt", "$#,##0.00")
        .unwrap();
    model.set_user_input(0, 9, 6, "'quoted").unwrap();
    model
}

fn assert_same_styled_fill(source_formula: &str, source: (i32, i32), target: &Area) {
    let mut by_text = styled_model_with(source_formula);
    let mut by_sharing = styled_model_with(source_formula);
    fill_as_text(&mut by_text, source, target);
    assert!(
        by_sharing.fill_formula(source, target).unwrap(),
        "{source_formula}"
    );
    assert_eq!(
        snapshot(&by_sharing),
        snapshot(&by_text),
        "{source_formula} cells"
    );
    for row in 1..=14 {
        for column in 1..=7 {
            assert_eq!(
                by_sharing.get_cell_style(0, row, column).unwrap(),
                by_text.get_cell_style(0, row, column).unwrap(),
                "{source_formula} style at {row},{column}"
            );
        }
    }
    assert_eq!(
        by_sharing.model.workbook.styles, by_text.model.workbook.styles,
        "{source_formula} style tables"
    );
    by_text.undo().unwrap();
    by_sharing.undo().unwrap();
    assert_eq!(
        by_sharing.model.workbook.styles, by_text.model.workbook.styles,
        "{source_formula} undo"
    );
    by_text.redo().unwrap();
    by_sharing.redo().unwrap();
    assert_eq!(
        snapshot(&by_sharing),
        snapshot(&by_text),
        "{source_formula} redo"
    );
    assert_eq!(
        by_sharing.model.workbook.styles, by_text.model.workbook.styles,
        "{source_formula} redo"
    );
}

#[test]
fn a_fill_styles_cells_as_filling_as_text_does() {
    for formula in FORMULAS {
        assert_same_styled_fill(formula, (5, 6), &area(6, 6, 1, 7));
        assert_same_styled_fill(formula, (5, 6), &area(1, 6, 1, 4));
        assert_same_styled_fill(formula, (5, 6), &area(5, 7, 4, 1));
        assert_same_styled_fill(formula, (5, 6), &area(6, 7, 3, 4));
    }
}

#[test]
fn a_fill_reading_its_own_earlier_cells_styles_them_as_filling_as_text_does() {
    for formula in ["=F4+1", "=F4*B5", "=SUM(F$1:F4)", "=F4-A5"] {
        assert_same_styled_fill(formula, (5, 6), &area(6, 6, 1, 7));
    }
}

#[test]
fn a_longer_fill_creates_no_more_styles_than_the_pairs_it_meets() {
    let styles_grown_by = |height: i32| {
        let mut model = styled_model_with("=A5*2");
        let before = model.model.workbook.styles.cell_xfs.len();
        assert!(model.fill_formula((5, 6), &area(6, 6, 1, height)).unwrap());
        model.model.workbook.styles.cell_xfs.len() - before
    };
    let seven_rows = styles_grown_by(7);
    assert!(seven_rows > 0);
    assert_eq!(styles_grown_by(500), seven_rows);
}

#[test]
fn filling_down_matches_filling_as_text() {
    for formula in FORMULAS {
        assert_same_fill(formula, (5, 6), &area(6, 6, 1, 7));
    }
}

#[test]
fn filling_right_and_over_a_block_matches_filling_as_text() {
    for formula in FORMULAS {
        assert_same_fill(formula, (5, 6), &area(5, 7, 4, 1));
        assert_same_fill(formula, (5, 6), &area(6, 7, 3, 4));
    }
}

#[test]
fn filling_up_matches_filling_as_text() {
    for formula in FORMULAS {
        assert_same_fill(formula, (5, 6), &area(1, 6, 1, 4));
    }
}

#[test]
fn a_fill_keeps_the_formula_stored_once() {
    let mut model = model_with("=A5+B5");
    let stored = model
        .model
        .workbook
        .worksheet(0)
        .unwrap()
        .shared_formulas
        .len();
    assert!(model.fill_formula((5, 6), &area(6, 6, 1, 500)).unwrap());
    let worksheet = model.model.workbook.worksheet(0).unwrap();
    assert_eq!(worksheet.shared_formulas.len(), stored);
    assert_eq!(model.get_cell_content(0, 505, 6).unwrap(), "=A505+B505");
}

#[test]
fn a_fill_that_leaves_the_sheet_is_left_to_the_text_path() {
    let mut model = model_with("=A2");
    let before = snapshot(&model);
    assert!(!model.fill_formula((5, 6), &area(1, 6, 1, 3)).unwrap());
    assert_eq!(snapshot(&model), before);

    let mut model = model_with("=SUM(A$5:A6)");
    assert!(!model.fill_formula((5, 6), &area(3, 6, 1, 1)).unwrap());

    let last = LAST_ROW;
    let mut model = new_empty_user_model();
    model
        .set_user_input(0, last - 3, 2, &format!("=A{}", last - 2))
        .unwrap();
    assert!(model
        .fill_formula((last - 3, 2), &area(last - 2, 2, 1, 2))
        .unwrap());
    assert!(!model
        .fill_formula((last - 3, 2), &area(last - 2, 2, 1, 3))
        .unwrap());
}

#[test]
fn a_dynamic_formula_that_gives_one_value_is_filled_by_sharing() {
    for formula in [
        "=SUM(ABS(A5:B7))",
        "=MAX(ABS($A$1:$A5))",
        "=SUM(A5:A7*B5:B7)",
    ] {
        assert_same_fill(formula, (5, 6), &area(6, 6, 1, 4));
        let mut model = model_with(formula);
        assert!(model.fill_formula((5, 6), &area(6, 6, 1, 4)).unwrap());
        for row in 5..10 {
            let cell = model.model.workbook.worksheet(0).unwrap().cell(row, 6);
            let size = cell.and_then(Cell::dynamic_range);
            assert_eq!(size, Some((1, 1)), "{formula} in row {row}");
        }
    }
}

#[test]
fn a_filled_dynamic_formula_that_gives_one_value_is_recalculated_alone() {
    let mut model = model_with("=SUM(ABS(A5:B7))");
    assert!(model.fill_formula((5, 6), &area(6, 6, 1, 8)).unwrap());
    let full = model.model.full_evaluations();
    model.set_user_input(0, 9, 1, "-1000").unwrap();
    assert_eq!(model.model.full_evaluations(), full);
    let kept = snapshot(&model);
    model.model.evaluate();
    assert_eq!(snapshot(&model), kept);
}

#[test]
fn a_column_of_formulas_that_give_one_value_is_filled_again_by_sharing() {
    let mut model = model_with("=SUM(ABS(A5:B7))");
    let filled = area(6, 6, 1, 4);
    assert!(model.fill_formula((5, 6), &filled).unwrap());
    let before = content(&model);
    model.set_user_input(0, 5, 6, "=MAX(ABS(A5:B7))").unwrap();
    assert!(model.can_fill_formula((5, 6), &filled).unwrap());
    assert!(model.fill_formula((5, 6), &filled).unwrap());
    let after = snapshot(&model);
    assert_ne!(content(&model), before);
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(content(&model), before);
    model.redo().unwrap();
    model.redo().unwrap();
    assert_eq!(snapshot(&model), after);
    model.set_user_input(0, 8, 6, "=SEQUENCE(2)").unwrap();
    assert!(!model.fill_formula((5, 6), &filled).unwrap());
}

#[test]
fn a_formula_that_gives_several_values_is_not_filled_by_sharing() {
    let mut model = model_with("text");
    assert!(!model.fill_formula((5, 6), &area(6, 6, 1, 2)).unwrap());
    model.set_user_input(0, 5, 6, "=SEQUENCE(2)").unwrap();
    assert!(!model.fill_formula((5, 6), &area(6, 7, 1, 2)).unwrap());
    model.set_user_input(0, 5, 6, "=A5").unwrap();
    assert!(!model.fill_formula((5, 6), &area(5, 6, 1, 2)).unwrap());
    model
        .set_user_array_formula(0, 10, 8, 2, 2, "=A1:B2")
        .unwrap();
    assert!(!model.fill_formula((5, 6), &area(9, 8, 1, 3)).unwrap());
}

#[test]
fn a_group_of_edits_is_one_undo_step() {
    let mut model = model_with("=A5+B5");
    let before = content(&model);
    model.begin_edit_group().unwrap();
    assert!(model.fill_formula((5, 6), &area(6, 6, 1, 4)).unwrap());
    model.set_user_input(0, 1, 9, "13").unwrap();
    model.set_selected_cell(3, 9).unwrap();
    model
        .paste_csv_string(&area(3, 9, 1, 1), "1\t2\n3\t4")
        .unwrap();
    model.end_edit_group().unwrap();
    let after = snapshot(&model);
    assert_eq!(model.get_formatted_cell_value(0, 1, 9).unwrap(), "13");

    model.undo().unwrap();
    assert_eq!(content(&model), before);
    model.redo().unwrap();
    assert_eq!(snapshot(&model), after);
}

// The array gives up its cells when the group is evaluated, before the fill, and redo gets to
// the fill with them spilled again.
#[test]
fn a_fill_over_cells_an_edit_of_its_group_freed_is_done_again() {
    let mut model = model_with("=A5+B5");
    model.set_user_input(0, 1, 9, "4").unwrap();
    model.set_user_input(0, 1, 10, "=SEQUENCE(I1)").unwrap();
    assert!(!model.fill_formula((5, 6), &area(3, 10, 1, 2)).unwrap());
    let before = content(&model);
    model.begin_edit_group().unwrap();
    model.resume_evaluation();
    model.set_user_input(0, 1, 9, "2").unwrap();
    assert!(model.fill_formula((5, 6), &area(3, 10, 1, 2)).unwrap());
    model.end_edit_group().unwrap();
    let after = snapshot(&model);

    for _ in 0..2 {
        model.undo().unwrap();
        assert_eq!(content(&model), before);
        model.redo().unwrap();
        assert_eq!(snapshot(&model), after);
    }
}

// D2 gives E2 up when K1 is written, holds it again once the step is undone, and wants it as soon
// as E1 is written again.
fn with_an_array_that_wants_cells_back() -> UserModel<'static> {
    let mut model = model_with("1");
    model.set_user_input(0, 1, 11, "1").unwrap();
    model
        .set_user_input(0, 2, 4, "=SEQUENCE(1,IF(OR(K1=1,ISNUMBER(E1)),2,1))")
        .unwrap();
    model
}

fn fill_the_cells_it_wants(model: &mut UserModel) {
    model.begin_edit_group().unwrap();
    model.resume_evaluation();
    model.set_user_input(0, 1, 11, "=$A1*0").unwrap();
    model.pause_evaluation();
    model.set_user_input(0, 1, 5, "=$A1*0").unwrap();
    assert!(model.fill_formula((1, 5), &area(2, 5, 1, 4)).unwrap());
    model.resume_evaluation();
    model.evaluate();
    model.end_edit_group().unwrap();
}

fn size_of_array(model: &UserModel, row: i32, column: i32) -> Option<(i32, i32)> {
    let worksheet = model.model.workbook.worksheet(0).unwrap();
    worksheet.cell(row, column).and_then(Cell::dynamic_range)
}

#[test]
fn a_fill_over_cells_an_array_wants_back_is_done_again() {
    let mut model = with_an_array_that_wants_cells_back();
    let before = content(&model);
    fill_the_cells_it_wants(&mut model);
    let after = snapshot(&model);
    assert_eq!(model.get_formatted_cell_value(0, 2, 4).unwrap(), "#SPILL!");

    for _ in 0..2 {
        model.undo().unwrap();
        assert_eq!(content(&model), before);
        model.redo().unwrap();
        assert_eq!(snapshot(&model), after);
    }
}

#[test]
fn an_array_gives_up_its_cells_before_a_fill_is_done_again() {
    let mut model = with_an_array_that_wants_cells_back();
    fill_the_cells_it_wants(&mut model);
    model.undo().unwrap();
    assert_eq!(size_of_array(&model, 2, 4), Some((2, 1)));
    model.pause_evaluation();
    model.redo().unwrap();
    assert_eq!(size_of_array(&model, 2, 4), Some((1, 1)));
}

#[test]
fn a_fill_that_is_not_done_again_leaves_the_arrays_as_they_were() {
    let mut model = with_an_array_that_wants_cells_back();
    fill_the_cells_it_wants(&mut model);
    model.undo().unwrap();
    model
        .model
        .set_user_array_formula(0, 4, 5, 1, 2, "=A1:A2")
        .unwrap();
    model.pause_evaluation();
    assert!(model.redo().is_err());
    assert_eq!(size_of_array(&model, 2, 4), Some((2, 1)));
}

#[test]
fn a_fill_from_a_formula_that_shows_the_error_of_a_blocked_array_is_done_again() {
    let mut model = model_with("1");
    model.set_user_input(0, 1, 9, "=SEQUENCE(1,2)").unwrap();
    model.set_user_input(0, 1, 10, "x").unwrap();
    model.set_user_input(0, 1, 12, "=SUM(ABS(I1:I2))").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 12).unwrap(), "#SPILL!");
    let target = area(2, 12, 1, 3);
    assert!(!model.fill_formula((1, 12), &target).unwrap());
    let before = content(&model);
    model.begin_edit_group().unwrap();
    model.resume_evaluation();
    model.set_user_input(0, 1, 10, "").unwrap();
    assert!(model.fill_formula((1, 12), &target).unwrap());
    model.end_edit_group().unwrap();
    let after = snapshot(&model);

    model.undo().unwrap();
    assert_eq!(content(&model), before);
    model.redo().unwrap();
    assert_eq!(snapshot(&model), after);
}

#[test]
fn evaluation_is_paused_by_a_pause_or_a_group() {
    let mut model = new_empty_user_model();
    assert!(!model.is_evaluation_paused());
    model.pause_evaluation();
    assert!(model.is_evaluation_paused());
    model.resume_evaluation();
    model.begin_edit_group().unwrap();
    assert!(model.is_evaluation_paused());
    model.end_edit_group().unwrap();
    assert!(!model.is_evaluation_paused());
}

#[test]
fn an_empty_group_leaves_no_undo_step() {
    let mut model = new_empty_user_model();
    model.begin_edit_group().unwrap();
    model.end_edit_group().unwrap();
    assert!(!model.can_undo());
    assert!(model.end_edit_group().is_err());
}

#[test]
fn an_abandoned_group_takes_back_its_edits_and_keeps_both_lists() {
    let mut model = model_with("=A5+B5");
    model.set_user_input(0, 1, 9, "7").unwrap();
    model.set_user_input(0, 1, 9, "8").unwrap();
    model.undo().unwrap();
    let before = snapshot(&model);
    model.begin_edit_group().unwrap();
    assert!(model.fill_formula((5, 6), &area(6, 6, 1, 4)).unwrap());
    model.set_user_input(0, 1, 9, "13").unwrap();
    model.abandon_edit_group().unwrap();
    assert_eq!(snapshot(&model), before);
    assert!(!model.is_evaluation_paused());
    assert!(model.abandon_edit_group().is_err());

    model.redo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 9).unwrap(), "8");
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 9).unwrap(), "");
}

#[test]
fn structure_edits_inside_a_filled_run_match_the_text_path() {
    for formula in FORMULAS {
        let target = area(6, 6, 1, 7);
        let mut by_text = model_with(formula);
        let mut by_sharing = model_with(formula);
        fill_as_text(&mut by_text, (5, 6), &target);
        assert!(by_sharing.fill_formula((5, 6), &target).unwrap());
        for model in [&mut by_text, &mut by_sharing] {
            model.insert_rows(0, 9, 2).unwrap();
            model.set_user_input(0, 8, 6, "=A1").unwrap();
            model.delete_rows(0, 6, 1).unwrap();
            model.insert_columns(0, 2, 1).unwrap();
            model.delete_columns(0, 1, 1).unwrap();
        }
        assert_same_cells(&by_sharing, &by_text, "{formula}");
        for _ in 0..5 {
            by_text.undo().unwrap();
            by_sharing.undo().unwrap();
        }
        assert_same_cells(&by_sharing, &by_text, "{formula} undo");
        for _ in 0..5 {
            by_text.redo().unwrap();
            by_sharing.redo().unwrap();
        }
        assert_same_cells(&by_sharing, &by_text, "{formula} redo");
    }
}

// Formulas no cell uses any more may sit in another order, which nothing can observe.
fn assert_same_cells(left: &UserModel, right: &UserModel, message: &str) {
    let (left_cells, mut left_formulas, _) = snapshot(left);
    let (right_cells, mut right_formulas, _) = snapshot(right);
    left_formulas.sort();
    right_formulas.sort();
    assert_eq!(left_cells, right_cells, "{message}");
    assert_eq!(left_formulas, right_formulas, "{message}");
}

#[test]
fn undo_removes_filled_cells_that_did_not_exist() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "5%").unwrap();
    model.set_user_input(0, 2, 1, "7%").unwrap();
    model.set_user_input(0, 1, 2, "=A1").unwrap();
    let percent = model.get_cell_style(0, 1, 2).unwrap().num_fmt;
    assert_ne!(percent, "general");
    assert!(model.fill_formula((1, 2), &area(2, 2, 1, 1)).unwrap());
    assert_eq!(model.get_cell_style(0, 2, 2).unwrap().num_fmt, percent);

    model.undo().unwrap();
    let worksheet = model.get_model().workbook.worksheet(0).unwrap();
    assert!(worksheet.cell(2, 2).is_none());

    model.redo().unwrap();
    assert_eq!(model.get_cell_style(0, 2, 2).unwrap().num_fmt, percent);
}

#[test]
fn can_fill_formula_answers_as_fill_formula_does_and_changes_nothing() {
    let mut model = model_with("=A5+B5");
    model
        .set_user_array_formula(0, 10, 8, 2, 2, "=A1:B2")
        .unwrap();
    let cases = [
        ("=A5+B5", area(6, 6, 2, 3), true),
        ("=A2", area(1, 6, 1, 3), false),
        ("=A5", area(5, 6, 1, 2), false),
        ("=A5", area(9, 8, 1, 3), false),
        ("=SEQUENCE(2)", area(6, 7, 1, 2), false),
        ("text", area(6, 6, 1, 2), false),
    ];
    for (source, target, shareable) in cases {
        model.set_user_input(0, 5, 6, source).unwrap();
        let before = snapshot(&model);
        let answer = model.can_fill_formula((5, 6), &target).unwrap();
        assert_eq!(answer, shareable, "{source}");
        assert_eq!(snapshot(&model), before, "{source}");
        assert_eq!(
            model.fill_formula((5, 6), &target).unwrap(),
            answer,
            "{source}"
        );
        if answer {
            model.undo().unwrap();
        }
    }
}

// A style index past the workbook's styles, as only a damaged file has.
#[test]
fn a_fill_that_fails_half_way_puts_every_cell_back() {
    let mut model = model_with("=B5");
    let broken = Cell::NumberCell { v: 1.0, s: 9999 };
    let worksheet = model.model.workbook.worksheet_mut(0).unwrap();
    worksheet.sheet_data.insert(9, 6, broken);
    worksheet.sheet_data.insert(11, 6, Cell::EmptyCell { s: 0 });
    let before = snapshot(&model);
    assert!(model.fill_formula((5, 6), &area(6, 6, 1, 7)).is_err());
    assert_eq!(snapshot(&model), before);
}

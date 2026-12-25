#![allow(clippy::unwrap_used)]

use crate::expressions::types::Area;
use crate::model::FORMULAS_READ;
use crate::test::user_model::util::new_empty_user_model;
use crate::UserModel;

const MANY: i32 = 300;

fn paste_text(model: &mut UserModel, row: i32, column: i32, text: &str) {
    let area = Area {
        sheet: 0,
        row,
        column,
        width: 1,
        height: 1,
    };
    model.set_selected_cell(row, column).unwrap();
    model.paste_csv_string(&area, text).unwrap();
}

fn formulas_read(edit: impl FnOnce()) -> usize {
    FORMULAS_READ.with(|read| read.set(0));
    edit();
    FORMULAS_READ.with(|read| read.get())
}

fn assert_each_adds_its_row(model: &UserModel, column: i32) {
    for row in 1..=MANY {
        assert_eq!(
            model.get_cell_content(0, row, column),
            Ok(format!("=1+{row}"))
        );
        assert_eq!(
            model.get_formatted_cell_value(0, row, column),
            Ok((row + 1).to_string())
        );
    }
}

#[test]
fn csv_paste() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 7, 7, "=SUM(B4:D7)").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 7, 7), Ok("0".to_string()));

    // paste some numbers in B4:C7
    let csv = "1\t2\t3\n4\t5\t6";
    let area = Area {
        sheet: 0,
        row: 4,
        column: 2,
        width: 1,
        height: 1,
    };
    model.set_selected_cell(4, 2).unwrap();
    model.paste_csv_string(&area, csv).unwrap();

    assert_eq!(
        model.get_formatted_cell_value(0, 7, 7),
        Ok("21".to_string())
    );
    assert_eq!([4, 2, 5, 4], model.get_selected_view().range);
}

#[test]
fn csv_paste_formula() {
    let mut model = new_empty_user_model();

    let csv = "=YEAR(TODAY())";
    let area = Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 1,
        height: 1,
    };
    model.set_selected_cell(1, 1).unwrap();
    model.paste_csv_string(&area, csv).unwrap();

    assert_eq!(
        model.get_formatted_cell_value(0, 1, 1),
        Ok("2022".to_string())
    );
    assert_eq!([1, 1, 1, 1], model.get_selected_view().range);
}

#[test]
fn tsv_crlf_paste() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 7, 7, "=SUM(B4:D7)").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 7, 7), Ok("0".to_string()));

    // paste some numbers in B4:C7
    let csv = "1\t2\t3\r\n4\t5\t6";
    let area = Area {
        sheet: 0,
        row: 4,
        column: 2,
        width: 1,
        height: 1,
    };
    model.set_selected_cell(4, 2).unwrap();
    model.paste_csv_string(&area, csv).unwrap();

    assert_eq!(
        model.get_formatted_cell_value(0, 7, 7),
        Ok("21".to_string())
    );
    assert_eq!([4, 2, 5, 4], model.get_selected_view().range);
}

#[test]
fn cut_paste() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "42").unwrap();
    model.set_user_input(0, 1, 2, "=A1*3+1").unwrap();

    // set A1 bold
    let range = Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 1,
        height: 1,
    };
    model.update_range_style(&range, "font.b", "true").unwrap();

    model
        .set_user_input(0, 2, 1, "A season of faith\t \"perfection\"")
        .unwrap();

    // Select A1:B2 and copy
    model.set_selected_range(1, 1, 2, 2).unwrap();
    let copy = model.copy_to_clipboard().unwrap();

    model.set_selected_cell(4, 4).unwrap();

    // paste in cell D4 (4, 4)
    model
        .paste_from_clipboard(0, (1, 1, 2, 2), &copy.data, true)
        .unwrap();

    assert_eq!(model.get_cell_content(0, 4, 4), Ok("42".to_string()));
    assert_eq!(model.get_cell_content(0, 4, 5), Ok("=D4*3+1".to_string()));
    assert_eq!(
        model.get_formatted_cell_value(0, 4, 5),
        Ok("127".to_string())
    );
    // cell D4 must be bold
    let style_d4 = model.get_cell_style(0, 4, 4).unwrap();
    assert!(style_d4.font.b);

    // range A1:B2 must be empty
    assert_eq!(model.get_cell_content(0, 1, 1), Ok("".to_string()));
    assert_eq!(model.get_cell_content(0, 1, 2), Ok("".to_string()));
    assert_eq!(model.get_cell_content(0, 2, 1), Ok("".to_string()));
    assert_eq!(model.get_cell_content(0, 2, 2), Ok("".to_string()));
}

#[test]
fn cut_paste_different_sheet() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "42").unwrap();

    model.set_selected_range(1, 1, 1, 1).unwrap();
    let copy = model.copy_to_clipboard().unwrap();
    model.new_sheet().unwrap();
    model.set_selected_sheet(1).unwrap();
    model.set_selected_cell(4, 4).unwrap();

    // paste in cell D4 (4, 4) of Sheet2
    model
        .paste_from_clipboard(0, (1, 1, 1, 1), &copy.data, true)
        .unwrap();

    assert_eq!(model.get_cell_content(1, 4, 4), Ok("42".to_string()));
    assert_eq!(model.get_cell_content(0, 1, 1), Ok("".to_string()));
}

#[test]
fn copy_paste_internal() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "42").unwrap();
    model.set_user_input(0, 1, 2, "=A1*3+1").unwrap();

    // set A1 bold
    let range = Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 1,
        height: 1,
    };
    model.update_range_style(&range, "font.b", "true").unwrap();

    model
        .set_user_input(0, 2, 1, "A season of faith\t \"perfection\"")
        .unwrap();

    // Select A1:B2 and copy
    model.set_selected_range(1, 1, 2, 2).unwrap();
    let copy = model.copy_to_clipboard().unwrap();
    assert_eq!(
        copy.csv,
        "42\t127\n\"A season of faith\t \"\"perfection\"\"\""
    );
    assert_eq!(copy.range, (1, 1, 2, 2));

    model.set_selected_cell(4, 4).unwrap();

    // paste in cell D4 (4, 4)
    model
        .paste_from_clipboard(0, (1, 1, 2, 2), &copy.data, false)
        .unwrap();

    assert_eq!(model.get_cell_content(0, 4, 4), Ok("42".to_string()));
    assert_eq!(model.get_cell_content(0, 4, 5), Ok("=D4*3+1".to_string()));
    assert_eq!(
        model.get_formatted_cell_value(0, 4, 5),
        Ok("127".to_string())
    );
    // cell D4 must be bold
    let style_d4 = model.get_cell_style(0, 4, 4).unwrap();
    assert!(style_d4.font.b);

    model.undo().unwrap();

    assert_eq!(model.get_cell_content(0, 4, 4), Ok("".to_string()));
    assert_eq!(model.get_cell_content(0, 4, 5), Ok("".to_string()));
    // cell D4 must not be bold
    let style_d4 = model.get_cell_style(0, 4, 4).unwrap();
    assert!(!style_d4.font.b);

    model.redo().unwrap();

    assert_eq!(model.get_cell_content(0, 4, 4), Ok("42".to_string()));
    assert_eq!(model.get_cell_content(0, 4, 5), Ok("=D4*3+1".to_string()));
    assert_eq!(
        model.get_formatted_cell_value(0, 4, 5),
        Ok("127".to_string())
    );
    // cell D4 must be bold
    let style_d4 = model.get_cell_style(0, 4, 4).unwrap();
    assert!(style_d4.font.b);
}

#[test]
fn pasting_many_formulas_does_not_compare_each_with_all_the_others() {
    let mut model = new_empty_user_model();
    let text: Vec<String> = (1..=MANY).map(|row| format!("=1+{row}")).collect();
    let read = formulas_read(|| paste_text(&mut model, 1, 1, &text.join("\n")));
    assert_each_adds_its_row(&model, 1);
    assert!(read <= MANY as usize, "{read} formulas read");
}

#[test]
fn pasting_many_copied_formulas_does_not_compare_each_with_all_the_others() {
    let mut model = new_empty_user_model();
    for row in 1..=MANY {
        model
            .set_user_input(0, row, 1, &format!("=1+{row}"))
            .unwrap();
    }
    model.set_selected_cell(1, 1).unwrap();
    model.set_selected_range(1, 1, MANY, 1).unwrap();
    let copied = model.copy_to_clipboard().unwrap();
    model.set_selected_cell(1, 3).unwrap();
    let read = formulas_read(|| {
        model
            .paste_from_clipboard(0, copied.range, &copied.data, false)
            .unwrap();
    });
    assert_each_adds_its_row(&model, 3);
    assert!(read <= MANY as usize, "{read} formulas read");
}

fn mixed_inputs() -> Vec<String> {
    (1..=MANY)
        .map(|row| match row % 7 {
            0 | 6 => "=$B$1*2".to_string(),
            1 => format!("=B{row}+{row}"),
            2 => format!("=SEQUENCE(1,1,{row})"),
            3 => format!("=SUM(B1:B{row}"),
            4 => format!("=B1;{row}"),
            _ => format!("text {row}"),
        })
        .collect()
}

fn assert_same_cells(model: &UserModel, expected: &UserModel) {
    let sheet = &model.get_model().workbook.worksheets[0];
    let expected = &expected.get_model().workbook.worksheets[0];
    assert_eq!(sheet.shared_formulas, expected.shared_formulas);
    assert!(sheet.sheet_data == expected.sheet_data);
}

#[test]
fn a_long_paste_stores_what_typing_each_cell_does() {
    let inputs = mixed_inputs();
    let mut typed = new_empty_user_model();
    let mut pasted = new_empty_user_model();
    for model in [&mut typed, &mut pasted] {
        model.set_user_input(0, 1, 2, "7").unwrap();
        model.set_user_input(0, 1, 5, "=$B$1*2").unwrap();
    }
    for (row, input) in (1..).zip(&inputs) {
        typed.set_user_input(0, row, 1, input).unwrap();
    }
    paste_text(&mut pasted, 1, 1, &inputs.join("\n"));

    assert_same_cells(&pasted, &typed);

    pasted.undo().unwrap();
    assert_eq!(pasted.get_cell_content(0, 1, 1), Ok(String::new()));
    pasted.redo().unwrap();
    assert_same_cells(&pasted, &typed);
}

// A paste of 16 cells or fewer looks its formulas up one by one.
#[test]
fn a_long_paste_of_copied_cells_stores_what_short_ones_do() {
    let copy_rows = |model: &mut UserModel, first: i32, last: i32| {
        model.set_selected_cell(first, 1).unwrap();
        model.set_selected_range(first, 1, last, 1).unwrap();
        let copied = model.copy_to_clipboard().unwrap();
        model.set_selected_cell(first, 3).unwrap();
        model
            .paste_from_clipboard(0, copied.range, &copied.data, false)
            .unwrap();
    };
    let mut at_once = new_empty_user_model();
    let mut row_by_row = new_empty_user_model();
    for model in [&mut at_once, &mut row_by_row] {
        model.set_user_input(0, 1, 2, "7").unwrap();
        paste_text(model, 1, 1, &mixed_inputs().join("\n"));
    }
    copy_rows(&mut at_once, 1, MANY);
    for row in 1..=MANY {
        copy_rows(&mut row_by_row, row, row);
    }
    assert_same_cells(&at_once, &row_by_row);

    at_once.undo().unwrap();
    assert_eq!(at_once.get_cell_content(0, 1, 3), Ok(String::new()));
    at_once.redo().unwrap();
    assert_same_cells(&at_once, &row_by_row);
}

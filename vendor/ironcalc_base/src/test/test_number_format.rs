#![allow(clippy::unwrap_used)]

use crate::number_format::format_number;
use crate::test::util::new_empty_model;
use crate::types::Cell;
use crate::UserModel;

#[test]
fn test_simple_format() {
    let formatted = format_number(2.3, "General", "en");
    assert_eq!(formatted.text, "2.3".to_string());
}

#[test]
fn test_maximum_zeros() {
    let formatted = format_number(1.0 / 3.0, "#,##0.0000000000000000000", "en");
    assert_eq!(formatted.text, "0.3333333333333330000".to_string());

    let formatted = format_number(1234.0 + 1.0 / 3.0, "#,##0.0000000000000000000", "en");
    assert_eq!(formatted.text, "1,234.3333333333300000000".to_string());
}

#[test]
fn test_leading_comma_text() {
    let model = new_empty_model();
    let mut model = UserModel::from_model(model);
    model.set_user_input(0, 1, 1, ",10").unwrap(); // A1
    model.set_user_input(0, 2, 1, ",100").unwrap(); // A2
    model.set_user_input(0, 3, 1, ",1000").unwrap(); // A3

    assert_eq!(
        model.get_formatted_cell_value(0, 1, 1),
        Ok(",10".to_string())
    );
    assert_eq!(
        model.get_formatted_cell_value(0, 2, 1),
        Ok(",100".to_string())
    );
    assert_eq!(
        model.get_formatted_cell_value(0, 3, 1),
        Ok(",1000".to_string())
    );
}

#[test]
fn test_wrong_locale() {
    let formatted = format_number(2.3, "General", "ens");
    assert_eq!(formatted.text, "#ERROR!".to_string());
}

// The text of a cell read with its number format alone, against its whole style and place.
#[test]
fn a_cell_already_read_shows_what_its_place_and_whole_style_say() {
    let mut model = new_empty_model();
    let formats = [
        "general",
        "#,##0.00",
        "0%",
        "yyyy-mm-dd",
        "@",
        "[Red]-0.0;\"none\"",
    ];
    let inputs = [
        "text", "'12", "1.005", "-0.5", "45000.25", "TRUE", "=1/0", "=\"a\"&1", "=1/3",
    ];
    for (row, input) in (1..).zip(inputs) {
        for (column, format) in (1..).zip(formats) {
            model
                .set_user_input(0, row, column, input.to_string())
                .unwrap();
            let mut style = model.get_style_for_cell(0, row, column).unwrap();
            style.num_fmt = format.to_string();
            model.set_cell_style(0, row, column, &style).unwrap();
        }
    }
    model.evaluate();
    let sheet = &model.workbook.worksheets[0];
    for row in 1..=inputs.len() as i32 {
        for column in 1..=formats.len() as i32 {
            let cell = sheet.cell(row, column).unwrap();
            let format = model.get_style_for_cell(0, row, column).unwrap().num_fmt;
            let expected =
                cell.formatted_value(&model.workbook.shared_strings, model.language, |value| {
                    format_number(value, &format, "en").text
                });
            assert_eq!(model.get_formatted_value_of(cell).unwrap(), expected);
            assert_eq!(
                model.get_formatted_cell_value(0, row, column).unwrap(),
                expected
            );
        }
    }
    let unstyled = Cell::NumberCell { v: 1.0, s: 9999 };
    assert!(model.get_formatted_value_of(&unstyled).is_err());
}

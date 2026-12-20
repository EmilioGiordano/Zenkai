#![allow(clippy::unwrap_used)]

use crate::expressions::types::Area;
use crate::formatter::format::format_number;
use crate::locale::get_locale;
use crate::UserModel;

// 46054 is 1 February 2026.
const FEBRUARY_1_2026: f64 = 46054.0;

#[test]
fn a_cloned_locale_formats_with_its_own_month_names() {
    let english = get_locale("en").unwrap();
    let mut names = english.clone();
    names.dates.months_short[1] = "feb".to_string();
    assert_eq!(
        format_number(FEBRUARY_1_2026, "d-mmm", &names).text,
        "1-feb"
    );
    assert_eq!(
        format_number(FEBRUARY_1_2026, "d-mmm", english).text,
        "1-Feb"
    );
}

#[test]
fn a_cell_is_formatted_with_the_locale_given() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.set_user_input(0, 1, 1, "2026-02-01").unwrap();
    model.set_user_input(0, 2, 1, "hello").unwrap();
    let area = Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 1,
        height: 1,
    };
    model.update_range_style(&area, "num_fmt", "d-mmm").unwrap();
    let mut names = get_locale("en").unwrap().clone();
    names.dates.months_short[1] = "feb".to_string();
    let model = model.get_model();
    assert_eq!(
        model.get_formatted_cell_value_with_locale(0, 1, 1, &names),
        Ok("1-feb".to_string())
    );
    assert_eq!(
        model.get_formatted_cell_value(0, 1, 1),
        Ok("1-Feb".to_string())
    );
    assert_eq!(
        model.get_formatted_cell_value_with_locale(0, 2, 1, &names),
        Ok("hello".to_string())
    );
    assert_eq!(
        model.get_formatted_cell_value_with_locale(0, 3, 1, &names),
        Ok(String::new())
    );
}

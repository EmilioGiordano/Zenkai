#![allow(clippy::unwrap_used)]

use crate::formatter::format::format_number;
use crate::locale::get_locale;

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

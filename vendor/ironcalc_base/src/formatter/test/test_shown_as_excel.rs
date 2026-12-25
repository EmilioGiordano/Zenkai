#![allow(clippy::unwrap_used)]

use crate::{
    formatter::{format::format_number, lexer::is_likely_date_number_format},
    locale::get_locale,
};

fn check(locale: &str, cases: &[(f64, &str, &str)]) {
    let locale = get_locale(locale).unwrap();
    for (value, format, expected) in cases {
        let shown = format_number(*value, format, locale);
        assert_eq!(shown.text, *expected, "{value} as {format}");
        assert_eq!(shown.error, None, "{value} as {format}");
    }
}

// Issue 765: the first value is one of the workbooks made in Excel.
#[test]
fn a_number_under_text_is_shown_whole() {
    check(
        "en",
        &[
            (44_730.992_36, "@", "44730.99236"),
            (-2.5, "@", "-2.5"),
            (0.0, "@", "0"),
            (12.0, "@", "12"),
            (2.5, "\"n: \"@", "n: 2.5"),
        ],
    );
    check("de", &[(2.5, "@", "2,5")]);
}

#[test]
fn a_currency_of_several_letters_is_shown_where_it_is_written() {
    check(
        "en",
        &[
            (1234.5, "#,##0.00 [$ARS]", "1,234.50 ARS"),
            (1234.5, "[$ARS] #,##0.00", "ARS 1,234.50"),
            (-1234.5, "[$ARS] #,##0.00", "-ARS 1,234.50"),
            (1234.5, "#,##0.00 [$USD-409]", "1,234.50 USD"),
            (1234.5, "[$R$-416] #,##0.00", "R$ 1,234.50"),
        ],
    );
}

#[test]
fn a_currency_sign_after_the_number_stays_after_it() {
    check(
        "en",
        &[
            (3.0, "#,##0.00 [$€-407]", "3.00 €"),
            (-3.0, "#,##0.00 [$€-407]", "-3.00 €"),
            (3.0, "[$€-2] #,##0.00", "€ 3.00"),
        ],
    );
}

#[test]
fn the_year_of_an_era_is_the_whole_year() {
    check(
        "en",
        &[
            (44_731.0, "e", "2022"),
            (44_731.0, "ee", "2022"),
            (44_731.0, "e/m/d", "2022/6/19"),
            (44_731.0, "e-mm-dd", "2022-06-19"),
        ],
    );
}

#[test]
fn an_e_in_an_exponent_or_a_word_is_no_date() {
    for format in ["0.00e+00", "0e-0", "#,##0 eur"] {
        assert!(!is_likely_date_number_format(format), "{format}");
    }
    assert!(is_likely_date_number_format("e"));
}

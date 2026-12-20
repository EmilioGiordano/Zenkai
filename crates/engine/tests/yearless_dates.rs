// Issue 441: Excel reads a day and month typed without a year as that day of the current
// year under General, in the active locale's order, and shows it as d-mmm.
#![allow(clippy::unwrap_used)]

use zenkai_engine::{Engine, Workbook, YearlessDates};
use zenkai_types::{CellPos, Language, Range, SheetId, ValueKind};

const SHEET: SheetId = SheetId(0);

fn dates(language: Language) -> YearlessDates {
    YearlessDates {
        language,
        this_year: 2026,
    }
}

fn a1() -> CellPos {
    CellPos::parse_a1("A1").unwrap()
}

fn serial(iso: &str) -> f64 {
    let mut control = Workbook::new_empty().unwrap();
    control.set_input(SHEET, a1(), iso).unwrap();
    control.cell(SHEET, a1()).number.unwrap()
}

fn typed(text: &str, language: Language) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.enter_typed(SHEET, a1(), text, dates(language))
        .unwrap();
    book
}

fn assert_day_month(text: &str, language: Language, iso: &str, shown: &str) {
    let book = typed(text, language);
    let cell = book.cell(SHEET, a1());
    assert_eq!(cell.number, Some(serial(iso)), "{text}");
    assert_eq!(cell.style.num_fmt, "d-mmm", "{text}");
    assert_eq!(cell.text, shown, "{text}");
}

#[test]
fn english_reads_two_numbers_month_first_and_names_either_side() {
    for (text, iso, shown) in [
        ("1-2", "2026-01-02", "2-Jan"),
        ("1/2", "2026-01-02", "2-Jan"),
        ("12/31", "2026-12-31", "31-Dec"),
        ("MAR1", "2026-03-01", "1-Mar"),
        ("2-Mar", "2026-03-02", "2-Mar"),
        ("Mar-2", "2026-03-02", "2-Mar"),
        ("1-Mar", "2026-03-01", "1-Mar"),
        ("march 1", "2026-03-01", "1-Mar"),
        ("1 Dec", "2026-12-01", "1-Dec"),
    ] {
        assert_day_month(text, Language::English, iso, shown);
    }
}

#[test]
fn spanish_reads_two_numbers_day_first_and_its_own_month_names() {
    for (text, iso, shown) in [
        ("1-2", "2026-02-01", "1-Feb"),
        ("1/2", "2026-02-01", "1-Feb"),
        ("31/12", "2026-12-31", "31-Dec"),
        ("ENE5", "2026-01-05", "5-Jan"),
        ("2-abr", "2026-04-02", "2-Apr"),
        ("dic-24", "2026-12-24", "24-Dec"),
    ] {
        assert_day_month(text, Language::Spanish, iso, shown);
    }
}

#[test]
fn what_excel_keeps_as_text_stays_text() {
    for language in [Language::English, Language::Spanish] {
        for text in [
            "13-13", "0-1", "1-2-3-4", "A1-2", "AB12", "Apt 4", "1 2", "Mar", "1-2x", "1--2",
            "Mar-1-x", " 1-2",
        ] {
            let book = typed(text, language);
            let cell = book.cell(SHEET, a1());
            assert_eq!(cell.kind, ValueKind::Text, "{text} in {language:?}");
            assert_eq!(cell.text, text, "{text} in {language:?}");
        }
    }
}

#[test]
fn a_decimal_number_stays_a_number() {
    for language in [Language::English, Language::Spanish] {
        let book = typed("1.2", language);
        let cell = book.cell(SHEET, a1());
        assert_eq!(cell.number, Some(1.2), "{language:?}");
        assert_ne!(cell.style.num_fmt, "d-mmm", "{language:?}");
    }
}

#[test]
fn february_29_is_a_date_in_a_leap_year() {
    let leap = YearlessDates {
        language: Language::English,
        this_year: 2028,
    };
    let mut book = Workbook::new_empty().unwrap();
    book.enter_typed(SHEET, a1(), "2/29", leap).unwrap();
    assert_eq!(book.cell(SHEET, a1()).number, Some(serial("2028-02-29")));
}

#[test]
fn a_text_cell_keeps_the_typed_text() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_number_format(SHEET, Range::single(a1()), "@")
        .unwrap();
    book.enter_typed(SHEET, a1(), "1-2", dates(Language::English))
        .unwrap();
    let cell = book.cell(SHEET, a1());
    assert_eq!(cell.kind, ValueKind::Text);
    assert_eq!(cell.text, "1-2");
}

#[test]
fn a_cell_with_a_date_format_keeps_its_format() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_number_format(SHEET, Range::single(a1()), "dd/mm/yyyy")
        .unwrap();
    book.enter_typed(SHEET, a1(), "1-2", dates(Language::English))
        .unwrap();
    let cell = book.cell(SHEET, a1());
    assert_eq!(cell.number, Some(serial("2026-01-02")));
    assert_eq!(cell.style.num_fmt, "dd/mm/yyyy");
    assert_eq!(cell.text, "02/01/2026");
}

#[test]
fn one_undo_takes_back_the_date_and_its_format() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, a1(), "old").unwrap();
    let before = book.cell(SHEET, a1());
    book.enter_typed(SHEET, a1(), "1-2", dates(Language::English))
        .unwrap();
    let entered = book.cell(SHEET, a1());
    assert_eq!(entered.style.num_fmt, "d-mmm");
    book.undo().unwrap();
    assert_eq!(book.cell(SHEET, a1()), before);
    assert_eq!(book.input(SHEET, a1()), "old");
    book.redo().unwrap();
    assert_eq!(book.cell(SHEET, a1()), entered);
}

// Excel reads a day and month as a date only in a General cell; in a number format the text
// goes in as plain typing, but for `1/2` in a fraction cell, which is the number one half.
#[test]
fn only_a_general_cell_reads_a_day_and_month() {
    for format in ["# ?/?", "0.00", "$#,##0.00"] {
        for text in ["1/2", "1-2", "MAR1"] {
            if (format, text) == ("# ?/?", "1/2") {
                continue;
            }
            let formatted = || {
                let mut book = Workbook::new_empty().unwrap();
                book.set_number_format(SHEET, Range::single(a1()), format)
                    .unwrap();
                book
            };
            let mut typed = formatted();
            typed
                .enter_typed(SHEET, a1(), text, dates(Language::English))
                .unwrap();
            let mut keyed = formatted();
            keyed.set_input(SHEET, a1(), text).unwrap();
            assert_eq!(
                typed.cell(SHEET, a1()),
                keyed.cell(SHEET, a1()),
                "{text} in {format}"
            );
            assert_eq!(typed.cell(SHEET, a1()).style.num_fmt, format);
        }
    }
}

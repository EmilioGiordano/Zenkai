// Issue 748: editing a date or a time starts from the text Find reads, the short date of the
// interface language, two spaces and the time with its seconds, whatever the cell shows.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::AtomicBool;

use proptest::prelude::*;
use zenkai_engine::find::{Case, Extent, LookIn, Matcher, Scope, Search, SearchOrder, search};
use zenkai_engine::{Engine, Workbook, YearlessDates};
use zenkai_types::{CellPos, Language, Range, SheetId};

const SHEET: SheetId = SheetId(0);
const ENGLISH: Language = Language::English;
const SPANISH: Language = Language::Spanish;
const DAY_SECONDS: f64 = 86_400.0;

fn a1() -> CellPos {
    CellPos::default()
}

fn cell_of(value: f64, code: &str) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, a1(), &value.to_string()).unwrap();
    book.set_number_format(SHEET, Range::single(a1()), code)
        .unwrap();
    book
}

fn edit_text(book: &Workbook, language: Language) -> String {
    book.edit_text(SHEET, a1(), language)
}

fn enter(book: &mut Workbook, text: &str, language: Language) {
    let dates = YearlessDates {
        language,
        this_year: 2026,
    };
    book.enter_typed(SHEET, a1(), text, dates).unwrap();
}

#[test]
fn a_date_and_its_time_are_whole_in_the_order_of_the_language() {
    let value = 44_730.992_361_111_1;
    for code in ["h:mm", "d/m/yyyy h:mm", "m/d/yyyy", "[h]:mm", "ss"] {
        let book = cell_of(value, code);
        let shown = book.cell(SHEET, a1()).text;
        assert_eq!(
            edit_text(&book, ENGLISH),
            "6/18/2022  11:49:00 PM",
            "{code}"
        );
        assert_eq!(edit_text(&book, SPANISH), "18/6/2022  23:49:00", "{code}");
        assert_eq!(book.cell(SHEET, a1()).text, shown);
    }
}

#[test]
fn a_part_of_a_day_is_only_its_time_and_a_whole_day_only_its_date() {
    for (value, code, english, spanish) in [
        (0.4375, "h:mm", "10:30:00 AM", "10:30:00"),
        (0.4375, "dd/mm/yyyy", "10:30:00 AM", "10:30:00"),
        (0.0, "h:mm", "12:00:00 AM", "0:00:00"),
        (44_730.0, "h:mm", "6/18/2022", "18/6/2022"),
        (
            1.0625,
            "[h]:mm:ss",
            "1/1/1900  1:30:00 AM",
            "1/1/1900  1:30:00",
        ),
    ] {
        let book = cell_of(value, code);
        assert_eq!(edit_text(&book, ENGLISH), english, "{value} {code}");
        assert_eq!(edit_text(&book, SPANISH), spanish, "{value} {code}");
    }
}

#[test]
fn what_is_no_date_or_time_is_edited_as_its_input() {
    for (value, code) in [(-0.5, "h:mm"), (0.4375, "0.00"), (0.4375, "general")] {
        let book = cell_of(value, code);
        for language in [ENGLISH, SPANISH] {
            assert_eq!(edit_text(&book, language), value.to_string(), "{code}");
        }
    }
    for text in ["'10:30", "=TIME(10,30,0)"] {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, a1(), text).unwrap();
        book.set_number_format(SHEET, Range::single(a1()), "h:mm")
            .unwrap();
        assert_eq!(edit_text(&book, ENGLISH), text);
    }
    let mut book = Workbook::new_empty().unwrap();
    book.set_number_format(SHEET, Range::single(a1()), "@")
        .unwrap();
    enter(&mut book, "10:30", ENGLISH);
    assert_eq!(edit_text(&book, ENGLISH), "10:30");
}

// 6 July 2022 at 10:30, in cells that show the day and the month in one order or the other.
#[test]
fn editing_one_part_changes_only_that_part() {
    let value = 44_748.437_5;
    for code in ["d/m/yyyy h:mm", "m/d/yyyy h:mm", "h:mm"] {
        for (language, text, day, minutes) in [
            (
                ENGLISH,
                "7/6/2022  10:30:00 AM",
                "7/8/2022  10:30:00 AM",
                "7/6/2022  10:45:00 AM",
            ),
            (
                SPANISH,
                "6/7/2022  10:30:00",
                "8/7/2022  10:30:00",
                "6/7/2022  10:45:00",
            ),
        ] {
            for (edited, expected) in [(day, value + 2.0), (minutes, 44_748.0 + 645.0 / 1_440.0)] {
                let mut book = cell_of(value, code);
                assert_eq!(edit_text(&book, language), text, "{code}");
                enter(&mut book, edited, language);
                let cell = book.cell(SHEET, a1());
                assert_eq!(cell.number, Some(expected), "{edited} in {code}");
                assert_eq!(cell.style.num_fmt, code, "{edited}");
            }
        }
    }
}

const FORMATS: [&str; 10] = [
    "h:mm",
    "h:mm:ss",
    "h:mm AM/PM",
    "[h]:mm:ss",
    "mm:ss.0",
    "d/m/yyyy h:mm",
    "m/d/yyyy h:mm",
    "yyyy-mm-dd",
    "d-mmm",
    "dddd",
];

fn any_language() -> impl Strategy<Value = Language> {
    prop::sample::select(vec![ENGLISH, SPANISH])
}

fn any_value() -> impl Strategy<Value = f64> {
    prop_oneof![
        0.0..1.0_f64,
        0.0..60_000.0_f64,
        0.0..2_958_465.0_f64,
        (0u32..2_958_465).prop_map(f64::from),
        (0u32..2_958_465, 0u32..86_400)
            .prop_map(|(day, second)| f64::from(day) + f64::from(second) / DAY_SECONDS),
    ]
}

proptest! {
    // The parser reads every text the editor starts from, over a cell that held another value.
    #[test]
    fn the_edit_text_of_one_cell_typed_in_another_gives_the_same_second(
        value in any_value(),
        held in any_value(),
        code in prop::sample::select(FORMATS.to_vec()),
        language in any_language(),
    ) {
        let text = edit_text(&cell_of(value, code), language);
        let mut book = cell_of(held, code);
        enter(&mut book, &text, language);
        let cell = book.cell(SHEET, a1());
        prop_assert_eq!(cell.style.num_fmt, code);
        let read = cell.number.unwrap();
        prop_assert!((read - value).abs() < 0.501 / DAY_SECONDS, "{} read as {}", text, read);
    }

    #[test]
    fn find_reads_the_edit_text(
        value in any_value(),
        code in prop::sample::select(FORMATS.to_vec()),
        language in any_language(),
    ) {
        let book = cell_of(value, code);
        let text = edit_text(&book, language);
        let search_for = Search {
            matcher: Matcher::new(&text, Case::Match, Extent::Whole).unwrap(),
            look_in: LookIn::Formulas,
            order: SearchOrder::ByRows,
            scope: Scope::Sheets(vec![SHEET]),
            language,
        };
        let matches = search(&book, &search_for, &AtomicBool::new(false)).unwrap();
        prop_assert_eq!(matches.found.len(), 1, "{}", text);
    }
}

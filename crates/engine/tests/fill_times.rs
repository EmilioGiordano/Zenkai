// Issue 786: a time fills by the hour, two times by what separates them and a date with a time
// by the day, as Excel's fill handle does, in every direction and keeping the format.
#![allow(clippy::unwrap_used)]

use zenkai_engine::{Engine, FillMode, FilledDown, Workbook, YearlessDates};
use zenkai_types::{CellPos, Language, Range, SheetId, ValueKind};

const SHEET: SheetId = SheetId(0);
const MINUTE: f64 = 1.0 / 1_440.0;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn enter(book: &mut Workbook, a1: &str, text: &str) {
    let dates = YearlessDates {
        language: Language::Spanish,
        this_year: 2026,
    };
    book.enter_typed(SHEET, at(a1), text, dates).unwrap();
}

fn typed(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (a1, text) in cells {
        enter(&mut book, a1, text);
    }
    book
}

fn extend(book: &mut Workbook, source: &str, target: &str, mode: FillMode) {
    book.extend(SHEET, range(source), range(target), mode)
        .unwrap();
}

fn shown(book: &Workbook, cells: &[&str]) -> Vec<String> {
    cells
        .iter()
        .map(|a1| book.cell(SHEET, at(a1)).text)
        .collect()
}

fn number(book: &Workbook, a1: &str) -> f64 {
    book.cell(SHEET, at(a1)).number.unwrap()
}

fn assert_filled(book: &Workbook, expected: &[(&str, f64)], format: &str) {
    for (a1, value) in expected {
        let cell = book.cell(SHEET, at(a1));
        assert_eq!(cell.kind, ValueKind::Number, "{a1}");
        assert!(
            (cell.number.unwrap() - value).abs() < 1e-9,
            "{a1}: {cell:?}"
        );
        assert_eq!(cell.style.num_fmt, format, "{a1}");
    }
}

#[test]
fn one_time_dragged_down_adds_an_hour_and_goes_past_midnight() {
    for (text, format, first) in [
        ("10:30", "h:mm", 0.4375),
        ("10:30:15", "h:mm:ss", 0.4375 + 15.0 / 86_400.0),
        ("23:30", "h:mm", 1_410.0 * MINUTE),
        ("10:30 PM", "h:mm AM/PM", 0.9375),
        ("25:00", "[h]:mm:ss", 25.0 / 24.0),
    ] {
        let mut book = typed(&[("A1", text)]);
        extend(&mut book, "A1", "A1:A4", FillMode::Auto);
        let expected =
            [("A2", 1.0), ("A3", 2.0), ("A4", 3.0)].map(|(a1, hours)| (a1, first + hours / 24.0));
        assert_filled(&book, &expected, format);
    }
}

#[test]
fn a_filled_time_shows_as_its_source_does() {
    let mut book = typed(&[("A1", "23:30"), ("B1", "10:30 PM")]);
    extend(&mut book, "A1:B1", "A1:B3", FillMode::Auto);
    assert_eq!(shown(&book, &["A2", "A3"]), ["0:30", "1:30"]);
    assert_eq!(shown(&book, &["B2", "B3"]), ["11:30 PM", "12:30 AM"]);
}

#[test]
fn two_times_continue_with_what_separates_them() {
    let mut book = typed(&[("A1", "10:30"), ("A2", "10:45")]);
    extend(&mut book, "A1:A2", "A1:A5", FillMode::Auto);
    let expected =
        [("A3", 660.0), ("A4", 675.0), ("A5", 690.0)].map(|(a1, minutes)| (a1, minutes * MINUTE));
    assert_filled(&book, &expected, "h:mm");
}

#[test]
fn a_date_with_a_time_adds_a_day_and_keeps_the_time() {
    let mut book = typed(&[("A1", "5/3/2026 10:30")]);
    let format = book.cell(SHEET, at("A1")).style.num_fmt;
    extend(&mut book, "A1", "A1:A3", FillMode::Auto);
    assert_filled(
        &book,
        &[("A2", 46_087.437_5), ("A3", 46_088.437_5)],
        &format,
    );
}

#[test]
fn a_time_fills_right_up_and_left_too() {
    let mut book = typed(&[("D4", "10:30")]);
    extend(&mut book, "D4", "D4:F4", FillMode::Auto);
    assert_filled(
        &book,
        &[("E4", 690.0 * MINUTE), ("F4", 750.0 * MINUTE)],
        "h:mm",
    );
    extend(&mut book, "D4", "D2:D4", FillMode::Auto);
    assert_filled(
        &book,
        &[("D3", 570.0 * MINUTE), ("D2", 510.0 * MINUTE)],
        "h:mm",
    );
    extend(&mut book, "D4", "B4:D4", FillMode::Auto);
    assert_filled(
        &book,
        &[("C4", 570.0 * MINUTE), ("B4", 510.0 * MINUTE)],
        "h:mm",
    );
}

// Excel wraps a time that would fall before midnight, though it goes past 1 the other way;
// deliberate.
#[test]
fn a_time_filled_before_midnight_wraps_to_the_day_before() {
    for (text, expected) in [
        ("0:30", [1_410.0, 1_350.0, 1_290.0, 1_230.0]),
        ("2:30", [90.0, 30.0, 1_410.0, 1_350.0]),
    ] {
        let mut book = typed(&[("A6", text)]);
        extend(&mut book, "A6", "A2:A6", FillMode::Auto);
        let cells = ["A5", "A4", "A3", "A2"].into_iter().zip(expected);
        let expected: Vec<(&str, f64)> =
            cells.map(|(a1, minutes)| (a1, minutes * MINUTE)).collect();
        assert_filled(&book, &expected, "h:mm");
    }
    let mut book = typed(&[("A1", "0:30"), ("A2", "0:15")]);
    extend(&mut book, "A1:A2", "A1:A5", FillMode::Auto);
    let expected = [
        ("A3", 0.0),
        ("A4", 1_425.0 * MINUTE),
        ("A5", 1_410.0 * MINUTE),
    ];
    assert_filled(&book, &expected, "h:mm");
    assert_eq!(
        shown(&book, &["A3", "A4", "A5"]),
        ["0:00", "23:45", "23:30"]
    );
}

#[test]
fn a_date_with_a_time_filled_up_loses_a_day_each() {
    let mut book = typed(&[("A6", "5/3/2026 10:30")]);
    let format = book.cell(SHEET, at("A6")).style.num_fmt;
    extend(&mut book, "A6", "A2:A6", FillMode::Auto);
    let expected = [("A5", 46_085.437_5), ("A2", 46_082.437_5)];
    assert_filled(&book, &expected, &format);
}

#[test]
fn a_double_click_on_the_handle_fills_times_beside_data() {
    let mut book = typed(&[("A1", "x"), ("A2", "x"), ("A3", "x"), ("B1", "10:30")]);
    let filled = book
        .fill_down_to_data(SHEET, range("B1"), FillMode::Auto)
        .unwrap();
    assert!(matches!(filled, FilledDown::Filled { .. }));
    assert_filled(
        &book,
        &[("B2", 690.0 * MINUTE), ("B3", 750.0 * MINUTE)],
        "h:mm",
    );
}

#[test]
fn a_filled_time_is_the_number_typing_it_gives() {
    let mut book = typed(&[("A1", "0:10:07")]);
    extend(&mut book, "A1", "A1:A24", FillMode::Auto);
    for hour in 1..24 {
        enter(&mut book, "B1", &format!("{hour}:10:07"));
        let filled = number(&book, &format!("A{}", hour + 1));
        assert_eq!(filled, number(&book, "B1"), "{hour}");
    }
}

#[test]
fn a_long_fill_gives_the_numbers_that_typing_gives() {
    let mut book = typed(&[
        ("A1", "5/3/2026 10:30"),
        ("A2", "5/3/2026 10:45"),
        ("B1", "0:10:07"),
        ("B2", "0:10:14"),
        ("B3", "0:10:21"),
    ]);
    extend(&mut book, "A1:A2", "A1:A20000", FillMode::Auto);
    extend(&mut book, "B1:B3", "B1:B20000", FillMode::Auto);
    for step in 0..20_000_u32 {
        let (minutes, seconds) = (630 + 15 * step, 607 + 7 * step);
        let date = f64::from(46_086 + minutes / 1_440) + f64::from(minutes % 1_440) / 1_440.0;
        let time = f64::from(seconds / 86_400) + f64::from(seconds % 86_400) / 86_400.0;
        let row = step + 1;
        assert_eq!(number(&book, &format!("A{row}")), date, "A{row}");
        assert_eq!(number(&book, &format!("B{row}")), time, "B{row}");
    }
    for (row, text) in [(49, "5/3/2026 22:30"), (56, "6/3/2026 0:15")] {
        enter(&mut book, "D1", text);
        assert_eq!(number(&book, &format!("A{row}")), number(&book, "D1"));
    }
}

// Only a series that starts at or above zero wraps; a file can hold a time below it.
#[test]
fn a_time_already_below_zero_goes_on_below_it() {
    for (held, down, up) in [
        (["-0.25", "-0.5"], [-0.75, -1.0], [0.0, 0.25]),
        (["0.25", "-0.25"], [-0.75, -1.25], [0.75, 1.25]),
        (["-0.5", "-0.25"], [0.0, 0.25], [-0.75, -1.0]),
    ] {
        let mut book = Workbook::new_empty().unwrap();
        book.set_number_format(SHEET, range("A3:A4"), "h:mm")
            .unwrap();
        for (a1, text) in ["A3", "A4"].into_iter().zip(held) {
            book.set_input(SHEET, at(a1), text).unwrap();
        }
        extend(&mut book, "A3:A4", "A3:A6", FillMode::Auto);
        extend(&mut book, "A3:A4", "A1:A4", FillMode::Auto);
        let filled = ["A5", "A6", "A2", "A1"].map(|a1| number(&book, a1));
        assert_eq!(filled, [down[0], down[1], up[0], up[1]], "{held:?}");
    }
}

#[test]
fn copying_a_time_keeps_its_value_and_format() {
    let mut book = typed(&[("A1", "10:30")]);
    extend(&mut book, "A1", "A1:A3", FillMode::Copy);
    assert_filled(&book, &[("A2", 0.4375), ("A3", 0.4375)], "h:mm");
    book.fill(SHEET, range("A1:C1"), false).unwrap();
    assert_filled(&book, &[("B1", 0.4375), ("C1", 0.4375)], "h:mm");
    enter(&mut book, "E1", "10:30");
    book.fill(SHEET, range("E1:E2"), true).unwrap();
    assert_filled(&book, &[("E2", 0.4375)], "h:mm");
}

#[test]
fn a_time_beside_another_kind_of_cell_never_becomes_text() {
    let mut book = typed(&[("A1", "10:30"), ("A2", "5/3/2026")]);
    extend(&mut book, "A1:A2", "A1:A4", FillMode::Auto);
    assert_eq!(number(&book, "A3"), 0.4375);
    assert_eq!(number(&book, "A4"), 46_086.0);
}

#[test]
fn a_time_or_a_date_repeated_beside_a_text_keeps_its_format() {
    for mode in [FillMode::Auto, FillMode::Copy] {
        let mut book = typed(&[("A4", "10:30"), ("A5", "x"), ("A6", "5/3/2026")]);
        let held = ["A4", "A5", "A6"].map(|a1| book.cell(SHEET, at(a1)));
        extend(&mut book, "A4:A6", "A4:A12", mode);
        extend(&mut book, "A4:A6", "A1:A6", mode);
        for a1 in ["A1", "A7", "A10"] {
            for (down, held) in (0..).zip(&held) {
                let first = at(a1);
                let pos = CellPos::new(first.row.offset(down), first.col);
                assert_eq!(&book.cell(SHEET, pos), held, "{a1} {down}");
            }
        }
        book.undo().unwrap();
        assert_eq!(shown(&book, &["A1", "A2", "A3"]), ["", "", ""]);
        assert_eq!(book.cell(SHEET, at("A1")).style.num_fmt, "general");
    }
    let mut book = typed(&[("A1", "10:30"), ("B1", "x")]);
    extend(&mut book, "A1:B1", "A1:D1", FillMode::Auto);
    assert_eq!(shown(&book, &["C1", "D1"]), ["10:30", "x"]);
}

#[test]
fn a_time_kept_as_text_counts_up_its_last_number() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_number_format(SHEET, range("A1:A3"), "@").unwrap();
    enter(&mut book, "A1", "10:30");
    extend(&mut book, "A1", "A1:A3", FillMode::Auto);
    assert_eq!(shown(&book, &["A2", "A3"]), ["10:31", "10:32"]);
    assert_eq!(book.cell(SHEET, at("A3")).kind, ValueKind::Text);

    let mut book = typed(&[("A1", "-10:30")]);
    extend(&mut book, "A1", "A1:A3", FillMode::Auto);
    assert_eq!(shown(&book, &["A2", "A3"]), ["-10:31", "-10:32"]);
    assert_eq!(book.cell(SHEET, at("A3")).kind, ValueKind::Text);
}

#[test]
fn a_fill_of_times_is_one_undo_step() {
    let mut book = typed(&[("A1", "10:30")]);
    let before = book.cell(SHEET, at("A2"));
    extend(&mut book, "A1", "A1:A3", FillMode::Auto);
    book.undo().unwrap();
    assert_eq!(book.cell(SHEET, at("A2")), before);
    book.redo().unwrap();
    assert_filled(&book, &[("A3", 750.0 * MINUTE)], "h:mm");
}

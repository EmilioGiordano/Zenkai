// Issue 747: a time typed into a General cell is the part of a day it stands for, shown with
// the format Excel gives it, and typing back the text a cell shows for editing changes nothing.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{Engine, Workbook, YearlessDates, open_xlsx};
use zenkai_types::{CellPos, Language, Range, SheetId, ValueKind};

const SHEET: SheetId = SheetId(0);
const LANGUAGES: [Language; 2] = [Language::English, Language::Spanish];

fn dates(language: Language) -> YearlessDates {
    YearlessDates {
        language,
        this_year: 2026,
    }
}

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn formatted(code: &str) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_number_format(SHEET, Range::single(at("A1")), code)
        .unwrap();
    book
}

fn enter(book: &mut Workbook, text: &str, language: Language) {
    book.enter_typed(SHEET, at("A1"), text, dates(language))
        .unwrap();
}

fn typed(text: &str, language: Language) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    enter(&mut book, text, language);
    book
}

fn seconds(hours: u32, minutes: u32, seconds: f64) -> f64 {
    (f64::from(hours * 3600 + minutes * 60) + seconds) / 86_400.0
}

#[test]
fn a_typed_time_is_a_number_with_its_time_format() {
    for (text, value, code, shown) in [
        ("10:30", 0.4375, "h:mm", "10:30"),
        ("23:49", seconds(23, 49, 0.0), "h:mm", "23:49"),
        ("0:00", 0.0, "h:mm", "0:00"),
        ("9:5", seconds(9, 5, 0.0), "h:mm", "9:05"),
        ("10:30:15", seconds(10, 30, 15.0), "h:mm:ss", "10:30:15"),
        ("10:30 PM", seconds(22, 30, 0.0), "h:mm AM/PM", "10:30 PM"),
        ("10:30 pm", seconds(22, 30, 0.0), "h:mm AM/PM", "10:30 PM"),
        ("10:30 a", 0.4375, "h:mm AM/PM", "10:30 AM"),
        ("10 PM", seconds(22, 0, 0.0), "h:mm AM/PM", "10:00 PM"),
        ("12:15 AM", seconds(0, 15, 0.0), "h:mm AM/PM", "12:15 AM"),
        ("12:15 PM", seconds(12, 15, 0.0), "h:mm AM/PM", "12:15 PM"),
        (
            "10:30:15 AM",
            seconds(10, 30, 15.0),
            "h:mm:ss AM/PM",
            "10:30:15 AM",
        ),
        ("24:00", 1.0, "[h]:mm:ss", "24:00:00"),
        ("25:30", seconds(25, 30, 0.0), "[h]:mm:ss", "25:30:00"),
        (
            "9999:59:59",
            seconds(9999, 59, 59.0),
            "[h]:mm:ss",
            "9999:59:59",
        ),
        ("75:10", seconds(75, 10, 0.0), "[h]:mm:ss", "75:10:00"),
        ("24:00:01", seconds(24, 0, 1.0), "[h]:mm:ss", "24:00:01"),
        ("10:", seconds(10, 0, 0.0), "h:mm", "10:00"),
        ("10 p", seconds(22, 0, 0.0), "h:mm AM/PM", "10:00 PM"),
        ("0:30 AM", seconds(0, 30, 0.0), "h:mm AM/PM", "12:30 AM"),
        ("10:30 AM ", 0.4375, "h:mm AM/PM", "10:30 AM"),
    ] {
        for language in LANGUAGES {
            let cell = typed(text, language).cell(SHEET, at("A1"));
            assert_eq!(cell.number, Some(value), "{text} in {language:?}");
            assert_eq!(cell.style.num_fmt, code, "{text} in {language:?}");
            assert_eq!(cell.text, shown, "{text} in {language:?}");
        }
    }
}

// Excel keeps the cell General when the minutes or the seconds go past 59.
#[test]
fn a_time_past_its_minutes_or_seconds_is_a_number_in_a_general_cell() {
    for (text, value) in [
        ("10:75", 0.46875),
        ("10:60", seconds(11, 0, 0.0)),
        ("10:75:10", seconds(11, 15, 10.0)),
        ("10:30:75", seconds(10, 31, 15.0)),
    ] {
        for language in LANGUAGES {
            let cell = typed(text, language).cell(SHEET, at("A1"));
            assert_eq!(cell.number, Some(value), "{text} in {language:?}");
            assert_eq!(cell.style.num_fmt, "general", "{text} in {language:?}");
        }
    }
}

#[test]
fn a_fraction_of_a_second_takes_the_decimal_mark_of_the_language() {
    for (english, value) in [
        ("10:30.5", seconds(0, 10, 30.5)),
        ("25:30.5", seconds(0, 25, 30.5)),
        ("1:02:03.5", seconds(1, 2, 3.5)),
        ("1:02:03.1234", 37_231_234.0 / 864_000_000.0),
        ("0:00:00.00001234567", 1_234_567.0 / 8_640_000_000_000_000.0),
    ] {
        let spanish = english.replace('.', ",");
        for (text, other, language) in [
            (english, spanish.as_str(), Language::English),
            (spanish.as_str(), english, Language::Spanish),
        ] {
            let cell = typed(text, language).cell(SHEET, at("A1"));
            assert_eq!(cell.number, Some(value), "{text} in {language:?}");
            assert_eq!(cell.style.num_fmt, "mm:ss.0", "{text} in {language:?}");
            let cell = typed(other, language).cell(SHEET, at("A1"));
            assert_eq!(cell.kind, ValueKind::Text, "{other} in {language:?}");
        }
    }
}

#[test]
fn a_date_with_its_time_reads_in_the_order_of_the_language() {
    for (text, language, code) in [
        ("18/06/2022 23:49", Language::Spanish, "d/m/yyyy h:mm"),
        ("18/6/2022  11:49 PM", Language::Spanish, "d/m/yyyy h:mm"),
        ("18-jun-2022 23:49", Language::Spanish, "d/m/yyyy h:mm"),
        ("6/18/2022 23:49", Language::English, "m/d/yyyy h:mm"),
        ("2022-06-18 23:49", Language::English, "m/d/yyyy h:mm"),
        ("2022-06-18 23:49", Language::Spanish, "d/m/yyyy h:mm"),
        ("23:49 18/06/2022", Language::Spanish, "d/m/yyyy h:mm"),
        ("23:49 6/18/2022", Language::English, "m/d/yyyy h:mm"),
    ] {
        let cell = typed(text, language).cell(SHEET, at("A1"));
        let value = 44_730.0 + seconds(23, 49, 0.0);
        assert_eq!(cell.number, Some(value), "{text} in {language:?}");
        assert_eq!(cell.style.num_fmt, code, "{text} in {language:?}");
    }
    let with_seconds = typed("18/06/2022 23:49:10", Language::Spanish).cell(SHEET, at("A1"));
    assert_eq!(with_seconds.number, Some(44_730.0 + seconds(23, 49, 10.0)));
    assert_eq!(with_seconds.style.num_fmt, "d/m/yyyy h:mm");
    for (text, language) in [
        ("6/18/2022 23:49", Language::Spanish),
        ("18/06/2022 23:49", Language::English),
        ("2/30/2022 10:30", Language::English),
        ("6/18/2022 10:75", Language::English),
        ("6/18/2022 10:", Language::English),
        ("12/31/9999 25:30", Language::English),
        ("23:49 18/06", Language::Spanish),
    ] {
        let cell = typed(text, language).cell(SHEET, at("A1"));
        assert_eq!(cell.kind, ValueKind::Text, "{text} in {language:?}");
    }
}

#[test]
fn a_day_and_month_with_a_time_is_of_the_current_year() {
    for (text, language, code) in [
        ("18/06 23:49", Language::Spanish, "d/m/yyyy h:mm"),
        ("6/18 23:49", Language::English, "m/d/yyyy h:mm"),
    ] {
        let cell = typed(text, language).cell(SHEET, at("A1"));
        // 18 June 2026.
        assert_eq!(cell.number, Some(46_191.0 + seconds(23, 49, 0.0)), "{text}");
        assert_eq!(cell.style.num_fmt, code, "{text}");
    }
}

// Excel leaves the cell General; deliberate.
#[test]
fn a_date_with_more_hours_than_a_day_goes_on_to_the_next() {
    let cell = typed("18/06/2022 25:30", Language::Spanish).cell(SHEET, at("A1"));
    assert_eq!(cell.number, Some(44_731.062_5));
    assert_eq!(cell.style.num_fmt, "general");
}

#[test]
fn what_is_no_certain_time_stays_text() {
    for text in [
        "10:75 PM",
        "10:75:75",
        "25:75",
        "10:100",
        "10:30:",
        ":30",
        "10:30:15:20",
        "10000:00",
        "10:30PM",
        "13:30 PM",
        "0:30 PM",
        "10:30 a. m.",
        "10:30 xm",
        "10:30  PM",
        "10:30.",
        "10:30,",
        "25:30:15.5",
        "25:30:15,5",
        "10:30.5 PM",
        "10:30,5 PM",
        "-10:30",
        " 10:30",
        "10:30 ",
        "10:3a",
        "Mar 2 10:30",
        "meet at 10:30",
    ] {
        for language in LANGUAGES {
            let cell = typed(text, language).cell(SHEET, at("A1"));
            assert_eq!(cell.kind, ValueKind::Text, "{text:?} in {language:?}");
            assert_eq!(cell.text, text);
            assert_eq!(cell.style.num_fmt, "general", "{text:?} in {language:?}");
        }
    }
}

#[test]
fn a_formula_over_rows_that_look_like_a_time_is_still_a_formula() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("B10"), "5").unwrap();
    let cell = at("A1");
    book.enter_typed(SHEET, cell, "-SUM(10:30)", dates(Language::English))
        .unwrap();
    assert_eq!(book.cell(SHEET, cell).number, Some(-5.0));
}

#[test]
fn a_cell_with_a_format_keeps_it() {
    for code in ["h:mm:ss", "[h]:mm", "dd/mm/yyyy", "0.00", "0%", "# ?/?"] {
        let mut book = formatted(code);
        enter(&mut book, "10:30", Language::English);
        let cell = book.cell(SHEET, at("A1"));
        assert_eq!(cell.number, Some(0.4375), "{code}");
        assert_eq!(cell.style.num_fmt, code);
    }
}

#[test]
fn a_text_cell_and_an_apostrophe_keep_the_text() {
    let mut book = formatted("@");
    enter(&mut book, "10:30", Language::English);
    let cell = book.cell(SHEET, at("A1"));
    assert_eq!((cell.kind, cell.text.as_str()), (ValueKind::Text, "10:30"));
    assert_eq!(cell.style.num_fmt, "@");

    let book = typed("'10:30", Language::English);
    let cell = book.cell(SHEET, at("A1"));
    assert_eq!((cell.kind, cell.text.as_str()), (ValueKind::Text, "10:30"));
    assert_eq!(cell.style.num_fmt, "general");
}

#[test]
fn one_undo_takes_back_the_time_and_its_format() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "old").unwrap();
    let before = book.cell(SHEET, at("A1"));
    enter(&mut book, "10:30", Language::English);
    let entered = book.cell(SHEET, at("A1"));
    assert_eq!(entered.number, Some(0.4375));
    book.undo().unwrap();
    assert_eq!(book.cell(SHEET, at("A1")), before);
    assert_eq!(book.input(SHEET, at("A1")), "old");
    book.redo().unwrap();
    assert_eq!(book.cell(SHEET, at("A1")), entered);
}

#[test]
fn saving_and_reopening_keeps_the_value_and_the_format() {
    let texts = [
        "10:20",
        "10:20:15",
        "10:20 PM",
        "25:30",
        "10:20,5",
        "18/6/2022 23:49",
    ];
    let range = |row: usize| at(&format!("A{}", row + 1));
    let mut book = Workbook::new_empty().unwrap();
    for (row, text) in texts.iter().enumerate() {
        book.enter_typed(SHEET, range(row), text, dates(Language::Spanish))
            .unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("times.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    let reopened = open_xlsx(&path).unwrap().workbook;
    for (row, text) in texts.iter().enumerate() {
        let (saved, read) = (
            book.cell(SHEET, range(row)),
            reopened.cell(SHEET, range(row)),
        );
        assert_eq!(saved.kind, ValueKind::Number, "{text}");
        assert_eq!(read.number, saved.number, "{text}");
        assert_eq!(read.style.num_fmt, saved.style.num_fmt, "{text}");
        assert_eq!(read.text, saved.text, "{text}");
    }
}

#[test]
fn ctrl_enter_reads_a_time_as_enter_does_in_every_cell() {
    let cells = ["A1", "A2", "A3", "A4"];
    let prepared = || {
        let mut book = Workbook::new_empty().unwrap();
        for (a1, code) in [("A2", "dd/mm/yyyy"), ("A3", "@"), ("A4", "0.00")] {
            book.set_number_format(SHEET, Range::single(at(a1)), code)
                .unwrap();
        }
        book
    };
    for text in [
        "10:30",
        "10 PM",
        "25:30",
        "6/18/2022 10:30",
        "10:75",
        "-10:30",
    ] {
        let mut filled = prepared();
        let range = Range::parse_a1("A1:A4").unwrap();
        filled
            .fill_typed(SHEET, at("A1"), text, range, dates(Language::English))
            .unwrap();
        for a1 in cells {
            let mut keyed = prepared();
            keyed
                .enter_typed(SHEET, at(a1), text, dates(Language::English))
                .unwrap();
            assert_eq!(
                filled.cell(SHEET, at(a1)),
                keyed.cell(SHEET, at(a1)),
                "{text} at {a1}"
            );
        }
        filled.undo().unwrap();
        for a1 in cells {
            assert_eq!(filled.cell(SHEET, at(a1)), prepared().cell(SHEET, at(a1)));
        }
    }
}

// Our choice until typing it in Excel is measured: a formula over those rows may read itself.
#[test]
fn a_time_after_a_sign_is_text_however_it_is_entered() {
    for text in [
        "-10:30",
        "+10:30",
        "- 10:30",
        "-10:30:15",
        "-1:2",
        "-10:300",
    ] {
        for language in LANGUAGES {
            let cell = typed(text, language).cell(SHEET, at("A1"));
            assert_eq!(cell.kind, ValueKind::Text, "{text} in {language:?}");
            assert_eq!(cell.text, text, "{language:?}");
            assert_eq!(cell.style.num_fmt, "general", "{text} in {language:?}");
        }
        let mut book = Workbook::new_empty().unwrap();
        let rows = vec![vec![text.to_string(), "1".to_string()]];
        book.set_inputs(SHEET, at("A1"), &rows).unwrap();
        let cell = book.cell(SHEET, at("A1"));
        assert_eq!(
            (cell.kind, cell.text.as_str()),
            (ValueKind::Text, text),
            "{text}"
        );
        assert_eq!(book.input(SHEET, at("A1")), text);
    }
    let cell = typed("=-10:30", Language::Spanish).input(SHEET, at("A1"));
    assert_eq!(cell, "=-10:30");
}

// Cells written as a block, which is how a csv and pasted text come in, keep a time as text. A
// formula takes it as a number where it needs one, as Excel does.
#[test]
fn a_time_written_in_a_block_is_text_that_arithmetic_reads() {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = [
        "10:30",
        "=A1+0",
        "=VALUE(A1)",
        "=TIMEVALUE(A1)",
        "=A1=\"10:30\"",
    ]
    .iter()
    .map(|input| vec![input.to_string()])
    .collect();
    book.set_inputs(SHEET, at("A1"), &rows).unwrap();
    let shown = ["A1", "A2", "A3", "A4", "A5"].map(|a1| book.cell(SHEET, at(a1)).text);
    assert_eq!(shown, ["10:30", "0.4375", "0.4375", "0.4375", "TRUE"]);
    assert_eq!(book.cell(SHEET, at("A1")).kind, ValueKind::Text);
}

// Excel reads the text of a criterion as typing would, so it finds the number.
#[test]
fn a_criterion_written_as_a_time_finds_a_typed_time() {
    let mut book = typed("10:30", Language::English);
    for (a1, input) in [
        ("B1", "5"),
        ("C1", "=COUNTIF(A1,\"10:30\")"),
        ("C2", "=SUMIF(A1,\"10:30\",B1)"),
    ] {
        book.set_input(SHEET, at(a1), input).unwrap();
    }
    assert_eq!(book.cell(SHEET, at("C1")).number, Some(1.0));
    assert_eq!(book.cell(SHEET, at("C2")).number, Some(5.0));
}

// Excel counts the text under `<>` as well; deliberate.
#[test]
fn a_criterion_finds_the_text_of_a_date_or_a_time_by_equality() {
    for text in ["1/1/2020", "10:30"] {
        let mut book = Workbook::new_empty().unwrap();
        let mut rows = vec![vec![format!("'{text}")]];
        rows.extend(["", "<>", ">="].map(|operator| {
            let formula = format!("=COUNTIF(A1,\"{operator}{text}\")");
            vec![formula]
        }));
        book.set_inputs(SHEET, at("A1"), &rows).unwrap();
        assert_eq!(book.cell(SHEET, at("A1")).kind, ValueKind::Text, "{text}");
        let counts = ["A2", "A3", "A4"].map(|a1| book.cell(SHEET, at(a1)).number);
        assert_eq!(counts, [Some(1.0), Some(1.0), Some(0.0)], "{text}");
    }
}

const TIME_FORMATS: [&str; 9] = [
    "h:mm",
    "h:mm:ss",
    "h:mm AM/PM",
    "[h]:mm:ss",
    "mm:ss.0",
    "d/m/yyyy h:mm",
    "m/d/yyyy h:mm",
    "m/d/yyyy",
    "d-mmm",
];

proptest! {
    // F2 then Enter, or Ctrl+Enter: the text leaves out the fractions of a second, which stay.
    #[test]
    fn typing_back_the_edit_text_keeps_the_exact_value(
        value in prop_oneof![0.0..1.0_f64, 0.0..60_000.0_f64],
        code in prop::sample::select(TIME_FORMATS.to_vec()),
        spanish in any::<bool>(),
        fill in any::<bool>(),
    ) {
        let language = if spanish { Language::Spanish } else { Language::English };
        let mut book = formatted(code);
        book.set_input(SHEET, at("A1"), &value.to_string()).unwrap();
        let before = book.cell(SHEET, at("A1"));
        prop_assert_eq!(before.number, Some(value));
        let text = book.edit_text(SHEET, at("A1"), language);
        if fill {
            let cell = Range::single(at("A1"));
            book.fill_typed(SHEET, at("A1"), &text, cell, dates(language)).unwrap();
        } else {
            enter(&mut book, &text, language);
        }
        prop_assert_eq!(book.cell(SHEET, at("A1")), before, "{}", text);
    }

    #[test]
    fn a_typed_clock_time_reads_back_as_typed(second in 0u32..86_400) {
        let text = format!("{}:{:02}:{:02}", second / 3600, second / 60 % 60, second % 60);
        let cell = typed(&text, Language::English).cell(SHEET, at("A1"));
        prop_assert_eq!(cell.number, Some(f64::from(second) / 86_400.0));
        prop_assert_eq!(cell.text, text);
    }
}

#[test]
fn value_and_numbervalue_read_the_times_that_excel_reads() {
    for (formula, shown) in [
        ("=VALUE(\"12:30\")*24", "12.5"),
        ("=VALUE(\"12:30  \")*24", "12.5"),
        ("=VALUE(\" 12:30\")*24", "12.5"),
        ("=\" 12:30\"*24", "#VALUE!"),
        ("=VALUE(\"36:00\")", "1.5"),
        ("=VALUE(\"1/1/2020 6:00\")", "43831.25"),
        ("=VALUE(\"-12:30\")", "#VALUE!"),
        ("=SUM(\"12:30\")*24", "12.5"),
        ("=COUNT(\"12:30\")", "1"),
        ("=AVERAGE(\"12:30\",\"6:00\")*24", "9.25"),
        ("=NUMBERVALUE(\"12:30\")*24", "12.5"),
        ("=NUMBERVALUE(\"1/1/2020\")", "43831"),
    ] {
        let book = typed(formula, Language::English);
        assert_eq!(book.cell(SHEET, at("A1")).text, shown, "{formula}");
    }
}

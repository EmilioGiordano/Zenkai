// What Find and Replace read in a cell and what Replace All leaves in it. Every expected value
// is what Excel 16 gave for Range.Replace and Range.Find, except where a test says otherwise.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::AtomicBool;

use proptest::prelude::*;
use zenkai_engine::find::{
    Case, Extent, LookIn, Matcher, Replaced, Scope, Search, SearchOrder, replace_all, search,
};
use zenkai_engine::{Engine, Workbook, YearlessDates};
use zenkai_types::{CellPos, Language, Range, SheetId, ShownValues, ValueKind};

const SHEET: SheetId = SheetId(0);
const ENGLISH: Language = Language::English;
const SPANISH: Language = Language::Spanish;

// 1 February 2026 and 1 February 2025, two dates that read as others with day and month swapped.
const IN_2026: f64 = 46_054.0;
const IN_2025: f64 = 45_689.0;

const DATE_FORMATS: [&str; 7] = [
    "dd/mm/yyyy",
    "m/d/yyyy",
    "mmm-yy",
    "yyyy-mm-dd",
    "dd/mm/yyyy hh:mm",
    "hh:mm",
    "[$-409]d-mmm-yyyy",
];

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn column(cells: &[&str]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (row, text) in (1..).zip(cells) {
        book.set_input(SHEET, pos(&format!("A{row}")), text)
            .unwrap();
    }
    book
}

// One number per row of column A, each in its own format.
fn numbers(cells: &[(f64, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (row, (value, format)) in (1..).zip(cells) {
        let at = pos(&format!("A{row}"));
        book.set_input(SHEET, at, &value.to_string()).unwrap();
        book.set_number_format(SHEET, Range::single(at), format)
            .unwrap();
    }
    book
}

fn matcher(query: &str, extent: Extent) -> Matcher {
    Matcher::new(query, Case::Ignore, extent).unwrap()
}

// The cells replaced and skipped, both zero when nothing matched.
fn replace_as(
    book: &mut Workbook,
    query: &str,
    with: &str,
    extent: Extent,
    language: Language,
) -> (usize, usize) {
    let (replaced, result) = replace_all(
        book,
        &matcher(query, extent),
        with,
        &Scope::Sheets(vec![SHEET]),
        YearlessDates {
            language,
            this_year: 2026,
        },
        &AtomicBool::new(false),
    );
    result.unwrap();
    match replaced {
        Replaced::All { cells, skipped } => (cells, skipped),
        Replaced::NothingToReplace => (0, 0),
        other => panic!("{other:?}"),
    }
}

fn replace(book: &mut Workbook, query: &str, with: &str) -> (usize, usize) {
    replace_as(book, query, with, Extent::Part, ENGLISH)
}

fn find_as(book: &Workbook, query: &str, look_in: LookIn, language: Language) -> Vec<String> {
    let search_for = Search {
        matcher: matcher(query, Extent::Part),
        look_in,
        order: SearchOrder::ByRows,
        scope: Scope::Sheets(vec![SHEET]),
        language,
    };
    search(book, &search_for, &AtomicBool::new(false))
        .unwrap()
        .found
        .iter()
        .map(|found| found.pos.to_string())
        .collect()
}

fn find(book: &Workbook, query: &str) -> Vec<String> {
    find_as(book, query, LookIn::Formulas, ENGLISH)
}

fn number(book: &Workbook, a1: &str) -> Option<f64> {
    book.cell(SHEET, pos(a1)).number
}

fn format(book: &Workbook, a1: &str) -> String {
    book.cell(SHEET, pos(a1)).style.num_fmt
}

fn input(book: &Workbook, a1: &str) -> String {
    book.input(SHEET, pos(a1))
}

#[test]
fn a_date_keeps_its_day_month_and_format() {
    for language in [ENGLISH, SPANISH] {
        for code in DATE_FORMATS {
            let mut book = numbers(&[(IN_2026, code)]);
            let done = replace_as(&mut book, "2026", "2025", Extent::Part, language);
            assert_eq!(done, (1, 0), "{language:?} {code}");
            assert_eq!(number(&book, "A1"), Some(IN_2025), "{language:?} {code}");
            assert_eq!(format(&book, "A1"), code, "{language:?}");
        }
    }
}

#[test]
fn a_date_keeps_the_time_beside_it_exactly() {
    let third = 46_054.0 + 1.0 / 3.0;
    for language in [ENGLISH, SPANISH] {
        for code in DATE_FORMATS {
            let mut book = numbers(&[(46_054.75, code), (third, code)]);
            let done = replace_as(&mut book, "2026", "2025", Extent::Part, language);
            assert_eq!(done, (2, 0), "{language:?} {code}");
            assert_eq!(number(&book, "A1"), Some(45_689.75), "{language:?} {code}");
            assert_eq!(number(&book, "A2"), Some(IN_2025 + third.fract()));
            assert_eq!(format(&book, "A1"), code, "{language:?}");
        }
    }
}

// Excel reads the new time; Zenkai cannot read one back, so it leaves the cell and says so.
#[test]
fn a_replacement_that_changes_the_time_skips_the_cell() {
    for language in [ENGLISH, SPANISH] {
        for code in DATE_FORMATS {
            let mut book = numbers(&[(46_054.75, code), (0.75, code)]);
            let done = replace_as(&mut book, ":00:00", ":30:00", Extent::Part, language);
            assert_eq!(done, (0, 2), "{language:?} {code}");
            assert_eq!(number(&book, "A1"), Some(46_054.75));
            assert_eq!(number(&book, "A2"), Some(0.75));
        }
    }
}

// Excel leaves 31/02/2026 as text; Zenkai never turns a date into text.
#[test]
fn a_date_never_becomes_text() {
    let mut book = numbers(&[(46_053.0, "dd/mm/yyyy"), (46_053.5, "dd/mm/yyyy")]);
    assert_eq!(replace(&mut book, "1/31/", "2/31/"), (0, 2));
    assert_eq!(replace(&mut book, "2026", "abc"), (0, 2));
    assert_eq!(number(&book, "A1"), Some(46_053.0));
    assert_eq!(number(&book, "A2"), Some(46_053.5));
}

#[test]
fn text_that_becomes_a_date_follows_the_order_of_the_language() {
    let mut book = column(&["x1/2/2026"]);
    assert_eq!(
        replace_as(&mut book, "x", "", Extent::Part, SPANISH),
        (1, 0)
    );
    assert_eq!(number(&book, "A1"), Some(IN_2026));
    let mut book = column(&["x1/2/2026"]);
    assert_eq!(replace(&mut book, "x", ""), (1, 0));
    assert_eq!(number(&book, "A1"), Some(46_024.0));
}

#[test]
fn a_formula_the_replacement_breaks_stays_as_it_was_and_the_others_change() {
    let mut book = column(&["=SUM(B1:B2)", "SUM(", "x=1+", "=A1+B1"]);
    assert_eq!(replace(&mut book, "SUM(", "SUM(("), (1, 1));
    assert_eq!(input(&book, "A1"), "=SUM(B1:B2)");
    assert_eq!(input(&book, "A2"), "SUM((");
    assert_eq!(replace(&mut book, "x", ""), (0, 1));
    assert_eq!(input(&book, "A3"), "x=1+");
    assert_eq!(replace(&mut book, "+", "+*"), (1, 1));
    assert_eq!(input(&book, "A4"), "=A1+B1");
    assert_eq!(input(&book, "A3"), "x=1+*");
}

#[test]
fn spilled_cells_are_not_replaced() {
    let mut book = column(&["=SEQUENCE(3)*11"]);
    assert_eq!(replace(&mut book, "22", "9"), (0, 0));
    assert_eq!(number(&book, "A2"), Some(22.0));
    assert_eq!(number(&book, "A3"), Some(33.0));
    assert!(find(&book, "22").is_empty());
    assert_eq!(find_as(&book, "22", LookIn::Values, ENGLISH), ["A2"]);
}

#[test]
fn an_apostrophe_is_kept_and_is_not_part_of_the_text() {
    let mut book = column(&["'12", "'a1"]);
    assert!(find(&book, "'").is_empty());
    assert_eq!(replace(&mut book, "1", "3"), (2, 0));
    assert_eq!(input(&book, "A1"), "'32");
    assert_eq!(input(&book, "A2"), "'a3");
    assert_eq!(book.cell(SHEET, pos("A1")).kind, ValueKind::Text);
    let whole = replace_as(&mut book, "32", "00123", Extent::Whole, ENGLISH);
    assert_eq!(whole, (1, 0));
    assert_eq!(input(&book, "A1"), "'00123");
}

#[test]
fn a_percentage_is_read_as_a_percentage_and_keeps_its_format() {
    let mut book = numbers(&[(0.1, "0%"), (0.12345, "0%"), (0.07, "0.0%")]);
    assert_eq!(find(&book, "10%"), ["A1"]);
    assert_eq!(find(&book, "12.345%"), ["A2"]);
    assert_eq!(find(&book, "7%"), ["A3"]);
    assert!(find(&book, "0.1").is_empty());
    let whole = replace_as(&mut book, "10%", "20%", Extent::Whole, ENGLISH);
    assert_eq!(whole, (1, 0));
    assert_eq!(number(&book, "A1"), Some(0.2));
    assert_eq!(format(&book, "A1"), "0%");
    assert_eq!(replace(&mut book, "20%", "10"), (1, 0));
    assert_eq!(number(&book, "A1"), Some(10.0));
    assert_eq!(format(&book, "A1"), "0%");
}

#[test]
fn a_rewritten_formula_keeps_its_number_format() {
    let mut book = numbers(&[(IN_2026, "dd/mm/yyyy")]);
    for (cell, code) in [("B1", "0.000"), ("B2", "@")] {
        book.set_input(SHEET, pos(cell), "=A1").unwrap();
        book.set_number_format(SHEET, range(cell), code).unwrap();
    }
    assert_eq!(replace(&mut book, "=A1", "=A1+1"), (2, 0));
    for (cell, code) in [("B1", "0.000"), ("B2", "@")] {
        assert_eq!(input(&book, cell), "=A1+1");
        assert_eq!(number(&book, cell), Some(46_055.0));
        assert_eq!(format(&book, cell), code);
    }
    book.undo().unwrap();
    assert_eq!(input(&book, "B2"), "=A1");
    assert_eq!(format(&book, "B2"), "@");
    book.redo().unwrap();
    for (cell, code) in [("B1", "0.000"), ("B2", "@")] {
        assert_eq!(input(&book, cell), "=A1+1");
        assert_eq!(number(&book, cell), Some(46_055.0));
        assert_eq!(format(&book, cell), code);
    }
}

#[test]
fn rows_a_filter_hides_are_left_alone_and_rows_hidden_by_hand_are_not() {
    let mut book = column(&["k", "ab", "zab", "ab"]);
    book.set_rows_hidden(SHEET, range("A3"), true).unwrap();
    assert_eq!(find(&book, "ab"), ["A2", "A3", "A4"]);
    assert_eq!(find_as(&book, "ab", LookIn::Values, ENGLISH), ["A2", "A4"]);
    assert_eq!(replace(&mut book, "ab", "ef"), (3, 0));
    assert_eq!(input(&book, "A3"), "zef");

    book.set_rows_hidden(SHEET, range("A3"), false).unwrap();
    book.toggle_auto_filter(SHEET, range("A1:A4")).unwrap();
    let shown = ShownValues {
        values: vec!["zef".to_string()],
        blanks: false,
    };
    book.set_column_filter(SHEET, pos("A1").col, Some(shown))
        .unwrap();
    assert_eq!(find(&book, "ef"), ["A3"]);
    assert_eq!(find_as(&book, "ef", LookIn::Values, ENGLISH), ["A3"]);
    assert_eq!(replace(&mut book, "ef", "cd"), (1, 0));
    assert_eq!(input(&book, "A2"), "ef");
    assert_eq!(input(&book, "A3"), "zcd");
    assert_eq!(input(&book, "A4"), "ef");
}

// Range.Replace turned x5 into the number 5 here; Zenkai keeps codes such as 00123 as text.
#[test]
fn a_cell_formatted_as_text_stays_text() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_number_format(SHEET, range("A1:A2"), "@").unwrap();
    book.set_input(SHEET, pos("A1"), "x00123").unwrap();
    book.set_input(SHEET, pos("A2"), "x=1+1").unwrap();
    assert_eq!(replace(&mut book, "x", ""), (2, 0));
    assert_eq!(book.cell(SHEET, pos("A1")).text, "00123");
    assert_eq!(book.cell(SHEET, pos("A1")).kind, ValueKind::Text);
    assert_eq!(book.cell(SHEET, pos("A2")).text, "=1+1");
    assert_eq!(book.cell(SHEET, pos("A2")).kind, ValueKind::Text);
}

#[test]
fn find_reads_the_date_in_the_order_of_the_language() {
    let book = numbers(&[(IN_2026, "yyyy-mm-dd"), (46_054.75, "mmm-yy")]);
    assert_eq!(
        find_as(&book, "1/2/2026", LookIn::Formulas, SPANISH),
        ["A1", "A2"]
    );
    assert_eq!(find(&book, "2/1/2026"), ["A1", "A2"]);
    assert_eq!(
        find_as(&book, "2026  18:00:00", LookIn::Formulas, SPANISH),
        ["A2"]
    );
    assert_eq!(find(&book, "2026  6:00:00 PM"), ["A2"]);
}

// Replace All against reading the sheet one cell at a time: only the cells Find lists change,
// each either changed or counted as skipped, dates stay dates with their time and a formula
// stays a formula. Results are those of a workbook that never kept any.
fn any_cell() -> impl Strategy<Value = (String, &'static str)> {
    prop_oneof![
        ("[a-c12]{1,4}", Just("general")),
        ((-50i32..50).prop_map(|n| n.to_string()), Just("0.00")),
        ((0.0f64..1.0).prop_map(|n| n.to_string()), Just("0%")),
        (
            (0u32..50_000).prop_map(|n| n.to_string()),
            prop::sample::select(DATE_FORMATS.to_vec())
        ),
        (
            (0.0f64..50_000.0).prop_map(|n| n.to_string()),
            prop::sample::select(DATE_FORMATS.to_vec())
        ),
        ("'[0-9]{1,4}", Just("general")),
        ("[0-9]{1,4}", Just("@")),
        (
            prop::sample::select(vec!["=B1+12", "=SUM(B1:B2)", "=SEQUENCE(2)*11", "=1/0"])
                .prop_map(str::to_string),
            Just("0.000")
        ),
        (Just(String::new()), Just("general")),
    ]
}

fn book_of(cells: &[(String, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (row, (text, code)) in (1..).zip(cells) {
        let at = pos(&format!("A{row}"));
        if *code == "@" {
            book.set_number_format(SHEET, Range::single(at), code)
                .unwrap();
        }
        book.set_input(SHEET, at, text).unwrap();
        book.set_number_format(SHEET, Range::single(at), code)
            .unwrap();
        book.set_input(SHEET, pos(&format!("B{row}")), &row.to_string())
            .unwrap();
    }
    book
}

fn shown(book: &Workbook, a1: &str) -> String {
    format!("{} {:?}", input(book, a1), book.cell(SHEET, pos(a1)))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn only_the_cells_found_change_and_every_one_is_counted(
        cells in prop::collection::vec(any_cell(), 1..12),
        query in "[a-c0-9=/%]{1,2}",
        with in prop::sample::select(vec!["", "9", "x", "2025", "(", "=1+", "/", "\n"]),
        whole in prop::bool::weighted(0.2),
        language in prop::sample::select(vec![ENGLISH, SPANISH]),
    ) {
        let extent = if whole { Extent::Whole } else { Extent::Part };
        let mut book = book_of(&cells);
        let scope = Scope::Selection(SHEET, vec![range("A1:A20")]);
        let search_for = Search {
            matcher: matcher(&query, extent),
            look_in: LookIn::Formulas,
            order: SearchOrder::ByRows,
            scope: scope.clone(),
            language,
        };
        let never = AtomicBool::new(false);
        let found: Vec<String> = search(&book, &search_for, &never)
            .unwrap()
            .found
            .iter()
            .map(|found| found.pos.to_string())
            .collect();
        let rows: Vec<String> = (1..=20).map(|row| format!("A{row}")).collect();
        let look = |book: &Workbook| -> Vec<String> {
            rows.iter().map(|a1| shown(book, a1)).collect()
        };
        let before = look(&book);
        let dates = YearlessDates { language, this_year: 2026 };
        let (replaced, result) =
            replace_all(&mut book, &search_for.matcher, with, &scope, dates, &never);
        prop_assert!(result.is_ok());
        let after = look(&book);
        let (written, skipped) = match replaced {
            Replaced::All { cells, skipped } => (cells, skipped),
            Replaced::NothingToReplace => (0, 0),
            other => panic!("{other:?}"),
        };
        prop_assert!(written + skipped <= found.len());
        let spills = cells.iter().any(|(text, _)| text.starts_with("=SEQUENCE"));
        let mut changed = 0;
        for (index, a1) in rows.iter().enumerate() {
            let reads_others = before[index].starts_with('=');
            if before[index] != after[index] && !spills {
                prop_assert!(found.contains(a1) || reads_others, "{a1} {:?}", before[index]);
                changed += usize::from(found.contains(a1));
            }
            let Some((text, code)) = cells.get(index) else { continue };
            if DATE_FORMATS.contains(code) && !after[index].starts_with(' ') && !spills {
                let kept = number(&book, a1);
                prop_assert!(kept.is_some() || input(&book, a1).starts_with('='), "{a1} {text}");
                let time = text.parse::<f64>().unwrap().fract();
                if time != 0.0 && let Some(kept) = kept {
                    prop_assert!((kept.fract() - time).abs() < 1e-9, "{a1} {text} {kept}");
                }
            }
        }
        prop_assert!(changed <= written);
        if written > 0 {
            book.undo().unwrap();
            prop_assert_eq!(look(&book), before);
            book.redo().unwrap();
            prop_assert_eq!(look(&book), after);
        }
    }
}

// The number of evaluations and row height plans does not follow the number of matches: this
// many would take minutes if each one planned the heights of the sheet.
#[test]
fn many_matches_in_rows_hidden_by_hand_are_written_together() {
    let rows = vec![vec!["ab".to_string()]; 60_000];
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book.set_rows_hidden(SHEET, range("A1:A60000"), true)
        .unwrap();
    let depth = book.undo_depth();
    assert_eq!(replace(&mut book, "ab", "cd"), (60_000, 0));
    assert_eq!(book.undo_depth(), depth + 1);
    assert_eq!(input(&book, "A60000"), "cd");
}

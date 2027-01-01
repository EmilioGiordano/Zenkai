// Spec (#340): a sheet's AutoFilter hides the data rows its criteria reject, listed apart from
// rows hidden by hand, lists each column's values as Excel does, sorts only the visible rows,
// keeps edits off the rows it hides, and goes through undo, moves and open and save intact.
#![allow(clippy::unwrap_used)]

use std::cmp::Ordering;

use proptest::prelude::*;
use zenkai_engine::{Engine, EngineError, FillMode, Workbook};
use zenkai_types::{
    CellPos, ColIdx, ColumnCriteria, FilterList, Language, MAX_FILTER_ITEMS, Range, Rgb, RowIdx,
    SheetId, ShownValues, StyleChange,
};

#[path = "auto_filter/files.rs"]
mod files;
#[path = "auto_filter/plain_way.rs"]
mod plain_way;
#[path = "auto_filter/visibility.rs"]
mod visibility;

const SHEET: SheetId = SheetId(0);

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn col(letter: char) -> ColIdx {
    ColIdx::clamped(i64::from(u8::try_from(letter).unwrap() - b'A'))
}

fn row(number: u32) -> RowIdx {
    RowIdx::clamped(i64::from(number) - 1)
}

fn rows<const N: usize>(values: &[[&str; N]]) -> Vec<Vec<String>> {
    values
        .iter()
        .map(|cells| cells.iter().map(|cell| cell.to_string()).collect())
        .collect()
}

fn shown(values: &[&str], blanks: bool) -> Option<ShownValues> {
    Some(ShownValues {
        values: values.iter().map(|value| value.to_string()).collect(),
        blanks,
    })
}

// 1-based, as the row headers show them.
fn hidden_rows(book: &Workbook) -> Vec<u32> {
    let mut hidden: Vec<u32> = book
        .sizes(SHEET)
        .rows
        .iter()
        .filter(|(_, height)| *height == 0.0)
        .map(|(row, _)| row.get() + 1)
        .collect();
    hidden.sort_unstable();
    hidden.dedup();
    hidden
}

fn listed(list: &FilterList) -> Vec<(String, u32, bool)> {
    list.items
        .iter()
        .map(|item| (item.text.clone(), item.count, item.shown))
        .collect()
}

fn people() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let table = rows(&[
        ["Name", "Qty"],
        ["x", "1"],
        ["y", "2"],
        ["x", "3"],
        ["z", "4"],
        ["Y", "5"],
        ["", "6"],
    ]);
    book.set_inputs(SHEET, pos("A1"), &table).unwrap();
    book.toggle_auto_filter(SHEET, range("A1:B7")).unwrap();
    book
}

#[test]
fn a_new_filter_hides_nothing_and_counts_every_record() {
    let book = people();
    let view = book.auto_filter(SHEET).unwrap();
    assert_eq!(view.range, range("A1:B7"));
    assert!(!view.is_filtering());
    assert!(view.filtered_out.is_empty());
    assert_eq!((view.found, view.total), (6, 6));
    assert!(hidden_rows(&book).is_empty());
}

#[test]
fn a_column_filter_hides_the_rows_it_rejects_ignoring_case() {
    let mut book = people();
    book.set_column_filter(SHEET, col('A'), shown(&["x"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [3, 5, 6, 7]);
    let view = book.auto_filter(SHEET).unwrap();
    assert_eq!((view.found, view.total), (2, 6));
    assert_eq!(view.filtered_out, [(row(3), row(3)), (row(5), row(7))]);
    assert_eq!(
        view.criteria,
        [(
            col('A'),
            ColumnCriteria::Values(ShownValues {
                values: vec!["x".to_string()],
                blanks: false,
            })
        )]
    );

    book.set_column_filter(SHEET, col('A'), shown(&["y"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [2, 4, 5, 7]);
    book.set_column_filter(SHEET, col('A'), shown(&[], true))
        .unwrap();
    assert_eq!(hidden_rows(&book), [2, 3, 4, 5, 6]);
}

#[test]
fn criteria_on_two_columns_must_both_pass() {
    let mut book = people();
    book.set_column_filter(SHEET, col('A'), shown(&["x", "y"], false))
        .unwrap();
    book.set_column_filter(SHEET, col('B'), shown(&["1", "2", "5", "6"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [4, 5, 7]);
    book.set_column_filter(SHEET, col('A'), None).unwrap();
    assert_eq!(hidden_rows(&book), [4, 5]);
}

// Measured in Excel 2021 (#749).
#[test]
fn applying_or_clearing_a_filter_shows_the_rows_of_its_range_hidden_by_hand() {
    let mut book = people();
    book.set_rows_hidden(SHEET, range("A3:A3"), true).unwrap();
    book.set_rows_hidden(SHEET, range("A9:A9"), true).unwrap();
    book.set_column_filter(SHEET, col('A'), shown(&["y"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [2, 4, 5, 7, 9]);
    let view = book.auto_filter(SHEET).unwrap();
    assert_eq!(
        view.filtered_out,
        [(row(2), row(2)), (row(4), row(5)), (row(7), row(7))]
    );
    assert_eq!(view.found, 2);

    book.set_rows_hidden(SHEET, range("A6:A6"), true).unwrap();
    assert_eq!(hidden_rows(&book), [2, 4, 5, 6, 7, 9]);
    book.clear_filters(SHEET).unwrap();
    assert_eq!(hidden_rows(&book), [9]);

    book.undo().unwrap();
    assert_eq!(hidden_rows(&book), [2, 4, 5, 6, 7, 9]);
    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(hidden_rows(&book), [3, 9]);
}

#[test]
fn removing_the_last_criterion_shows_the_rows_hidden_by_hand_as_clearing_does() {
    let mut book = people();
    book.set_column_filter(SHEET, col('A'), shown(&["y"], false))
        .unwrap();
    book.set_rows_hidden(SHEET, range("A6:A6"), true).unwrap();
    book.set_column_filter(SHEET, col('A'), None).unwrap();
    assert!(hidden_rows(&book).is_empty());
}

#[test]
fn rows_hidden_by_hand_stay_hidden_when_no_filter_starts_or_ends() {
    let mut book = people();
    book.set_rows_hidden(SHEET, range("A3:A3"), true).unwrap();
    book.clear_filters(SHEET).unwrap();
    book.set_column_filter(SHEET, col('A'), None).unwrap();
    assert_eq!(hidden_rows(&book), [3]);

    book.set_column_filter(SHEET, col('A'), shown(&["x"], false))
        .unwrap();
    book.set_rows_hidden(SHEET, range("A4:A4"), true).unwrap();
    book.set_column_filter(SHEET, col('B'), shown(&["1", "3"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [3, 4, 5, 6, 7]);
    book.set_column_filter(SHEET, col('B'), None).unwrap();
    assert_eq!(hidden_rows(&book), [3, 4, 5, 6, 7]);
    book.toggle_auto_filter(SHEET, range("A1:B7")).unwrap();
    assert!(book.auto_filter(SHEET).is_none());
    assert_eq!(hidden_rows(&book), [4]);
}

#[test]
fn filtering_is_one_undo_step_and_redo_brings_it_back() {
    let mut book = people();
    book.set_column_filter(SHEET, col('A'), shown(&["x"], false))
        .unwrap();
    let filtered = book.auto_filter(SHEET);
    book.undo().unwrap();
    assert!(hidden_rows(&book).is_empty());
    assert!(!book.auto_filter(SHEET).unwrap().is_filtering());
    book.redo().unwrap();
    assert_eq!(hidden_rows(&book), [3, 5, 6, 7]);
    assert_eq!(book.auto_filter(SHEET), filtered);

    book.toggle_auto_filter(SHEET, range("A1:B7")).unwrap();
    assert!(hidden_rows(&book).is_empty());
    book.undo().unwrap();
    assert_eq!(book.auto_filter(SHEET), filtered);
    assert_eq!(hidden_rows(&book), [3, 5, 6, 7]);
}

#[test]
fn filter_commands_on_a_sheet_without_a_filter_are_refused() {
    let mut book = Workbook::new_empty().unwrap();
    assert!(book.auto_filter(SHEET).is_none());
    assert!(book.clear_filters(SHEET).is_err());
    assert!(book.filter_values(SHEET, col('A'), "").is_err());
    assert!(book.sort_filter(SHEET, col('A'), false).is_err());
    assert!(
        book.set_column_filter(SHEET, col('A'), shown(&["x"], false))
            .is_err()
    );
    let book = people();
    assert!(book.filter_values(SHEET, col('C'), "").is_err());
}

#[test]
fn the_list_merges_case_and_sorts_numbers_text_logicals_then_errors() {
    let mut book = Workbook::new_empty().unwrap();
    let column = rows(&[
        ["Head"],
        ["10"],
        ["b"],
        ["=1/0"],
        ["A"],
        ["TRUE"],
        ["2"],
        ["a"],
        [""],
        ["FALSE"],
    ]);
    book.set_inputs(SHEET, pos("A1"), &column).unwrap();
    book.toggle_auto_filter(SHEET, range("A1:A11")).unwrap();
    let list = book.filter_values(SHEET, col('A'), "").unwrap();
    assert_eq!(
        listed(&list),
        [
            ("2".to_string(), 1, true),
            ("10".to_string(), 1, true),
            ("A".to_string(), 2, true),
            ("b".to_string(), 1, true),
            ("FALSE".to_string(), 1, true),
            ("TRUE".to_string(), 1, true),
            ("#DIV/0!".to_string(), 1, true),
        ]
    );
    let blanks = list.blanks.unwrap();
    assert_eq!(
        (blanks.text.as_str(), blanks.count, blanks.shown),
        ("", 2, true)
    );
    assert!(!list.truncated && !list.custom);

    book.set_column_filter(SHEET, col('A'), shown(&["a", "10"], false))
        .unwrap();
    let list = book.filter_values(SHEET, col('A'), "").unwrap();
    let checked: Vec<&str> = list
        .items
        .iter()
        .filter(|item| item.shown)
        .map(|item| item.text.as_str())
        .collect();
    assert_eq!(checked, ["10", "A"]);
    assert!(!list.blanks.unwrap().shown);
}

#[test]
fn the_list_has_no_blanks_entry_when_no_row_is_empty() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_inputs(SHEET, pos("A1"), &rows(&[["Head"], ["1"], ["2"]]))
        .unwrap();
    book.toggle_auto_filter(SHEET, range("A1:A3")).unwrap();
    assert!(
        book.filter_values(SHEET, col('A'), "")
            .unwrap()
            .blanks
            .is_none()
    );
}

#[test]
fn the_list_shows_only_rows_the_other_columns_let_through() {
    let mut book = people();
    book.set_column_filter(SHEET, col('A'), shown(&["x"], false))
        .unwrap();
    let qty = book.filter_values(SHEET, col('B'), "").unwrap();
    assert_eq!(
        listed(&qty),
        [("1".to_string(), 1, true), ("3".to_string(), 1, true)]
    );
    let names = book.filter_values(SHEET, col('A'), "").unwrap();
    assert_eq!(
        listed(&names),
        [
            ("x".to_string(), 2, true),
            ("y".to_string(), 2, false),
            ("z".to_string(), 1, false),
        ]
    );
    assert!(!names.blanks.unwrap().shown);
}

#[test]
fn a_search_lists_matching_values_ignoring_case_and_no_blanks() {
    let mut book = Workbook::new_empty().unwrap();
    let column = rows(&[["Fruit"], ["apple"], ["Grape"], ["banana"], ["APPLE"], [""]]);
    book.set_inputs(SHEET, pos("A1"), &column).unwrap();
    book.toggle_auto_filter(SHEET, range("A1:A6")).unwrap();
    let list = book.filter_values(SHEET, col('A'), "aP").unwrap();
    assert_eq!(
        listed(&list),
        [
            ("apple".to_string(), 2, true),
            ("Grape".to_string(), 1, true)
        ]
    );
    assert!(list.blanks.is_none());
}

fn dates_shown_as(code: &str, language: Language) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_display_language(language);
    let column = rows(&[
        ["Day"],
        ["2026-01-01"],
        ["2026-02-01"],
        ["2026-01-01"],
        ["=A2+31"],
        ["Jan"],
        ["2026-06-01"],
    ]);
    book.set_inputs(SHEET, pos("A1"), &column).unwrap();
    book.set_number_format(SHEET, range("A2:A7"), code).unwrap();
    book.toggle_auto_filter(SHEET, range("A1:A7")).unwrap();
    book
}

fn labels(book: &Workbook, search: &str) -> Vec<(String, Option<String>, u32)> {
    let list = book.filter_values(SHEET, col('A'), search).unwrap();
    list.items
        .into_iter()
        .map(|item| (item.text, item.label, item.count))
        .collect()
}

fn labelled(text: &str, label: Option<&str>, count: u32) -> (String, Option<String>, u32) {
    (text.to_string(), label.map(str::to_string), count)
}

// The criteria stay in English, as a file or the other language reads them.
#[test]
fn the_list_shows_and_searches_the_month_names_the_cells_show() {
    let mut book = dates_shown_as("d-mmm", Language::Spanish);
    let january = labelled("1-Jan", Some("1-ene"), 2);
    assert_eq!(
        labels(&book, ""),
        [
            january.clone(),
            labelled("1-Feb", Some("1-feb"), 2),
            labelled("1-Jun", Some("1-jun"), 1),
            labelled("Jan", None, 1),
        ]
    );
    assert_eq!(labels(&book, "ENE"), [january]);
    assert_eq!(labels(&book, "jan"), [labelled("Jan", None, 1)]);

    book.set_column_filter(SHEET, col('A'), shown(&["1-Jan"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [3, 5, 6, 7]);
    let list = book.filter_values(SHEET, col('A'), "").unwrap();
    let checked: Vec<bool> = list.items.iter().map(|item| item.shown).collect();
    assert_eq!(checked, [true, false, false, false]);

    let english = dates_shown_as("d-mmm", Language::English);
    assert!(labels(&english, "").iter().all(|item| item.1.is_none()));
    assert_eq!(labels(&english, "ene"), []);
}

// The letter J is January and June in English, but E and J in Spanish.
#[test]
fn a_value_whose_cells_show_different_names_keeps_its_english_text() {
    let book = dates_shown_as("mmmmm", Language::Spanish);
    assert_eq!(
        labels(&book, ""),
        [
            labelled("J", None, 3),
            labelled("F", Some("f"), 2),
            labelled("Jan", None, 1),
        ]
    );
    // January matches, but choosing the value shows June too.
    assert_eq!(labels(&book, "e"), [labelled("J", None, 3)]);
}

#[test]
fn a_month_name_and_the_same_word_typed_are_one_value_in_english() {
    let book = dates_shown_as("mmm", Language::Spanish);
    let january = labelled("Jan", None, 3);
    assert!(labels(&book, "").contains(&january));
    assert_eq!(labels(&book, "ene"), [january]);
}

#[test]
fn the_list_stops_at_the_cap_and_says_so() {
    let mut book = Workbook::new_empty().unwrap();
    let count = MAX_FILTER_ITEMS + 1;
    let mut column = vec![vec!["Head".to_string()]];
    column.extend((1..=count).rev().map(|n| vec![n.to_string()]));
    book.set_inputs(SHEET, pos("A1"), &column).unwrap();
    let last = u32::try_from(count + 1).unwrap();
    let filter_range = Range::new(pos("A1"), CellPos::new(row(last), col('A')));
    book.toggle_auto_filter(SHEET, filter_range).unwrap();
    let list = book.filter_values(SHEET, col('A'), "").unwrap();
    assert!(list.truncated);
    assert_eq!(list.items.len(), MAX_FILTER_ITEMS);
    assert_eq!(list.items[0].text, "1");
    assert_eq!(
        list.items[MAX_FILTER_ITEMS - 1].text,
        MAX_FILTER_ITEMS.to_string()
    );

    let exactly = book.filter_values(SHEET, col('A'), "1000").unwrap();
    assert!(!exactly.truncated);
    assert_eq!(listed(&exactly)[0], ("1000".to_string(), 1, true));
}

fn passes(value: &str, shown_values: &[&str], blanks: bool) -> bool {
    if value.is_empty() {
        return blanks;
    }
    shown_values
        .iter()
        .any(|shown| shown.eq_ignore_ascii_case(value))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn a_filter_decides_every_row_of_its_range_and_undo_gives_back_the_ones_hidden_by_hand(
        values in prop::collection::vec(
            prop::sample::select(vec!["a", "A", "b", "1", "TRUE", ""]),
            1..16,
        ),
        by_hand in prop::collection::vec(any::<bool>(), 20),
        shown_values in prop::collection::vec(
            prop::sample::select(vec!["a", "b", "1", "true", "c"]),
            0..4,
        ),
        blanks in any::<bool>(),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        let mut column = vec![vec!["Head".to_string()]];
        column.extend(values.iter().map(|value| vec![value.to_string()]));
        book.set_inputs(SHEET, pos("A1"), &column).unwrap();
        let last = u32::try_from(values.len() + 1).unwrap();
        for (number, hide) in (2..).zip(&by_hand) {
            if *hide {
                let line = Range::single(CellPos::new(row(number), col('A')));
                book.set_rows_hidden(SHEET, line, true).unwrap();
            }
        }
        let before = hidden_rows(&book);
        book.toggle_auto_filter(SHEET, Range::new(pos("A1"), CellPos::new(row(last), col('A'))))
            .unwrap();
        prop_assert_eq!(hidden_rows(&book), before.clone());

        book.set_column_filter(SHEET, col('A'), shown(&shown_values, blanks)).unwrap();
        let outside: Vec<u32> = before.iter().copied().filter(|number| *number > last).collect();
        let mut expected = outside.clone();
        expected.extend(
            (2..)
                .zip(&values)
                .filter(|(_, value)| !passes(value, &shown_values, blanks))
                .map(|(number, _)| number),
        );
        expected.sort_unstable();
        let filtered = hidden_rows(&book);
        prop_assert_eq!(&filtered, &expected);
        let view = book.auto_filter(SHEET).unwrap();
        let hidden_data = filtered.iter().filter(|number| (2..=last).contains(*number)).count();
        prop_assert_eq!(view.found + u32::try_from(hidden_data).unwrap(), view.total);

        book.clear_filters(SHEET).unwrap();
        prop_assert_eq!(hidden_rows(&book), outside.clone());
        book.undo().unwrap();
        prop_assert_eq!(hidden_rows(&book), filtered.clone());
        book.undo().unwrap();
        prop_assert_eq!(hidden_rows(&book), before);
        book.redo().unwrap();
        prop_assert_eq!(hidden_rows(&book), filtered);
        book.toggle_auto_filter(SHEET, range("A1:A1")).unwrap();
        prop_assert!(book.auto_filter(SHEET).is_none());
        prop_assert_eq!(hidden_rows(&book), outside);
    }
}

// Excel's ascending order for the keys below; blanks last both ways.
fn excel_order(a: &str, b: &str, descending: bool) -> Ordering {
    let key = |text: &str| -> Option<(u8, f64, String)> {
        if text.is_empty() {
            None
        } else if let Ok(number) = text.parse::<f64>() {
            Some((0, number, String::new()))
        } else {
            Some((1, 0.0, text.to_lowercase()))
        }
    };
    match (key(a), key(b)) {
        (None, None) => Ordering::Equal,
        (None, _) => Ordering::Greater,
        (_, None) => Ordering::Less,
        (Some(x), Some(y)) => {
            let ascending =
                x.0.cmp(&y.0)
                    .then(x.1.total_cmp(&y.1))
                    .then_with(|| x.2.cmp(&y.2));
            if descending {
                ascending.reverse()
            } else {
                ascending
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RowEntry {
    key: String,
    id: String,
    bold: bool,
    fill: Option<u32>,
    num_fmt: String,
}

fn table(book: &Workbook, last: u32) -> Vec<RowEntry> {
    (2..=last)
        .map(|number| {
            let key_pos = CellPos::new(row(number), col('A'));
            let id_pos = CellPos::new(row(number), col('B'));
            let key_style = book.cell(SHEET, key_pos).style;
            RowEntry {
                key: book.input(SHEET, key_pos),
                id: book.input(SHEET, id_pos),
                bold: key_style.bold,
                fill: key_style.fill.map(|rgb| rgb.0),
                num_fmt: key_style.num_fmt,
            }
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn sorting_a_filter_reorders_only_its_visible_rows_and_loses_nothing(
        keys in prop::collection::vec(
            prop_oneof![
                (-3i32..10).prop_map(|n| n.to_string()),
                "[a-c]|[A-C]",
                Just(String::new()),
            ],
            1..15,
        ),
        styles in prop::collection::vec(
            (
                any::<bool>(),
                prop::sample::select(vec![None, Some(0xFFE0B2u32), Some(0xC8E6C9u32)]),
                prop::sample::select(vec!["general", "0.00", "yyyy-mm-dd"]),
            ),
            15,
        ),
        hide in prop::collection::vec(any::<bool>(), 15),
        descending in any::<bool>(),
    ) {
        let mut book = Workbook::new_empty().unwrap();
        let mut cells = vec![vec!["Key".to_string(), "Id".to_string()]];
        cells.extend(keys.iter().enumerate().map(|(at, key)| vec![key.clone(), format!("r{at}")]));
        book.set_inputs(SHEET, pos("A1"), &cells).unwrap();
        for (at, &(bold, fill, num_fmt)) in styles.iter().take(keys.len()).enumerate() {
            let cell_range = Range::single(CellPos::new(row(u32::try_from(at).unwrap() + 2), col('A')));
            if bold {
                book.apply_style(SHEET, cell_range, StyleChange::Bold(true)).unwrap();
            }
            if let Some(rgb) = fill {
                book.apply_style(SHEET, cell_range, StyleChange::Fill(Some(Rgb(rgb)))).unwrap();
            }
            if num_fmt != "general" {
                book.set_number_format(SHEET, cell_range, num_fmt).unwrap();
            }
        }
        let last = u32::try_from(keys.len() + 1).unwrap();
        book.toggle_auto_filter(SHEET, Range::new(pos("A1"), CellPos::new(row(last), col('B'))))
            .unwrap();
        let kept: Vec<String> = (0..keys.len())
            .filter(|at| !hide[*at])
            .map(|at| format!("r{at}"))
            .collect();
        let kept: Vec<&str> = kept.iter().map(String::as_str).collect();
        book.set_column_filter(SHEET, col('B'), shown(&kept, false)).unwrap();
        let hidden = hidden_rows(&book);
        let before = table(&book, last);

        book.sort_filter(SHEET, col('A'), descending).unwrap();
        let after = table(&book, last);
        let mut was = before.clone();
        let mut now = after.clone();
        was.sort();
        now.sort();
        prop_assert_eq!(was, now);
        prop_assert_eq!(hidden_rows(&book), hidden.clone());
        let is_hidden = |at: usize| hidden.contains(&(u32::try_from(at).unwrap() + 2));
        let mut expected: Vec<RowEntry> = before
            .iter()
            .enumerate()
            .filter(|(at, _)| !is_hidden(*at))
            .map(|(_, line)| line.clone())
            .collect();
        // Ordered by the typed key: a date format shows a number as a date, still a number.
        let typed = |line: &RowEntry| keys[line.id[1..].parse::<usize>().unwrap()].as_str();
        expected.sort_by(|a, b| excel_order(typed(a), typed(b), descending));
        let visible: Vec<RowEntry> = after
            .iter()
            .enumerate()
            .filter(|(at, _)| !is_hidden(*at))
            .map(|(_, line)| line.clone())
            .collect();
        prop_assert_eq!(visible, expected);
        for (at, line) in after.iter().enumerate() {
            if is_hidden(at) {
                prop_assert_eq!(line, &before[at]);
            }
        }

        book.undo().unwrap();
        prop_assert_eq!(table(&book, last), before);
    }
}

#[test]
fn a_sort_from_the_filter_leaves_the_header_and_is_remembered() {
    let mut book = people();
    book.sort_filter(SHEET, col('B'), true).unwrap();
    assert_eq!(book.input(SHEET, pos("A1")), "Name");
    assert_eq!(book.input(SHEET, pos("B2")), "6");
    assert_eq!(book.input(SHEET, pos("B7")), "1");
    let saved = files::sheet_xml(&book.to_xlsx().unwrap());
    assert!(
        saved.contains(r#"<sortState ref="A2:B7"><sortCondition descending="1" ref="B2:B7"/>"#),
        "{saved}"
    );
}

fn filtered_people() -> Workbook {
    let mut book = people();
    book.set_column_filter(SHEET, col('A'), shown(&["x", "z"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [3, 6, 7]);
    book
}

#[test]
fn delete_leaves_the_rows_a_filter_hides_untouched() {
    let mut book = filtered_people();
    book.clear(SHEET, range("B2:B7")).unwrap();
    let qty: Vec<String> = (2..=7)
        .map(|number| book.input(SHEET, CellPos::new(row(number), col('B'))))
        .collect();
    assert_eq!(qty, ["", "2", "", "", "5", "6"]);
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, pos("B2")), "1");
}

#[test]
fn fill_down_and_typing_over_a_selection_skip_the_rows_a_filter_hides() {
    let mut book = filtered_people();
    book.fill(SHEET, range("B2:B7"), true).unwrap();
    let qty: Vec<String> = (2..=7)
        .map(|number| book.input(SHEET, CellPos::new(row(number), col('B'))))
        .collect();
    assert_eq!(qty, ["1", "2", "1", "1", "5", "6"]);

    book.fill_with(SHEET, pos("B2"), "=ROW()", range("B2:B7"))
        .unwrap();
    let qty: Vec<String> = (2..=7)
        .map(|number| book.input(SHEET, CellPos::new(row(number), col('B'))))
        .collect();
    assert_eq!(qty, ["=ROW()", "2", "=ROW()", "=ROW()", "5", "6"]);
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, pos("B4")), "1");
}

fn column_texts(book: &Workbook, letter: char) -> Vec<String> {
    (2..=7)
        .map(|number| book.input(SHEET, CellPos::new(row(number), col(letter))))
        .collect()
}

#[test]
fn the_fill_handle_skips_the_rows_a_filter_hides() {
    let mut book = filtered_people();
    book.extend(SHEET, range("A2:A2"), range("A2:A7"), FillMode::Auto)
        .unwrap();
    assert_eq!(column_texts(&book, 'A'), ["x", "y", "x", "x", "Y", ""]);
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, pos("A5")), "z");
}

#[test]
fn clear_all_over_part_of_the_sheet_skips_the_rows_a_filter_hides() {
    let mut book = filtered_people();
    book.clear_all(SHEET, range("B2:B7")).unwrap();
    assert_eq!(column_texts(&book, 'B'), ["", "2", "", "", "5", "6"]);
    book.undo().unwrap();
    assert_eq!(column_texts(&book, 'B'), ["1", "2", "3", "4", "5", "6"]);
}

#[test]
fn clear_all_over_whole_columns_or_rows_skips_the_rows_a_filter_hides() {
    let mut book = filtered_people();
    book.apply_style(SHEET, range("B1:B1048576"), StyleChange::Bold(true))
        .unwrap();
    book.clear_all(SHEET, range("B1:B1048576")).unwrap();
    assert_eq!(column_texts(&book, 'B'), ["", "2", "", "", "5", "6"]);
    let bold = |book: &Workbook, a1: &str| book.cell(SHEET, pos(a1)).style.bold;
    // Rows 3, 6 and 7 are hidden; the rows shown below the data lose the column's bold too.
    for (a1, kept) in [
        ("B2", false),
        ("B3", true),
        ("B4", false),
        ("B6", true),
        ("B7", true),
        ("B8", false),
        ("B1048576", false),
    ] {
        assert_eq!(bold(&book, a1), kept, "{a1}");
    }
    book.undo().unwrap();
    assert_eq!(column_texts(&book, 'B'), ["1", "2", "3", "4", "5", "6"]);
    assert!(bold(&book, "B2"));
    assert!(bold(&book, "B8"));

    let mut book = filtered_people();
    book.apply_style(SHEET, range("A2:XFD3"), StyleChange::Bold(true))
        .unwrap();
    book.clear_all(SHEET, range("A2:XFD7")).unwrap();
    assert_eq!(column_texts(&book, 'B'), ["", "2", "", "", "5", "6"]);
    assert!(!book.cell(SHEET, pos("B2")).style.bold);
    assert!(!book.cell(SHEET, pos("Z2")).style.bold);
    assert!(book.cell(SHEET, pos("B3")).style.bold);
    assert!(book.cell(SHEET, pos("Z3")).style.bold);
    book.undo().unwrap();
    assert_eq!(column_texts(&book, 'B'), ["1", "2", "3", "4", "5", "6"]);
    assert!(book.cell(SHEET, pos("Z2")).style.bold);
}

// Styled before the filter hid any row, the empty cells of column C show its bold only
// through the column's style, which Clear All removes.
#[test]
fn clear_all_over_whole_columns_keeps_the_column_style_on_the_rows_a_filter_hides() {
    let mut book = people();
    book.apply_style(SHEET, range("C1:C1048576"), StyleChange::Bold(true))
        .unwrap();
    book.set_column_filter(SHEET, col('A'), shown(&["x", "z"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [3, 6, 7]);
    book.clear_all(SHEET, range("C1:C1048576")).unwrap();
    let bold = |book: &Workbook, a1: &str| book.cell(SHEET, pos(a1)).style.bold;
    for (a1, kept) in [
        ("C2", false),
        ("C3", true),
        ("C5", false),
        ("C6", true),
        ("C7", true),
        ("C8", false),
    ] {
        assert_eq!(bold(&book, a1), kept, "{a1}");
    }
    book.undo().unwrap();
    for a1 in ["C2", "C3", "C7", "C8"] {
        assert!(bold(&book, a1), "{a1}");
    }
    book.redo().unwrap();
    assert!(bold(&book, "C3"));
    assert!(!bold(&book, "C8"));
}

// The sheet's used area here holds more cells than one format edit may touch one by one.
#[test]
fn clear_all_over_the_whole_sheet_skips_the_rows_a_filter_hides() {
    let mut book = filtered_people();
    book.apply_style(SHEET, range("B1:B1048576"), StyleChange::Bold(true))
        .unwrap();
    book.set_input(SHEET, pos("XFD100"), "far").unwrap();
    book.clear_all(SHEET, range("A1:XFD1048576")).unwrap();
    assert_eq!(column_texts(&book, 'A'), ["", "y", "", "", "Y", ""]);
    assert_eq!(column_texts(&book, 'B'), ["", "2", "", "", "5", "6"]);
    assert_eq!(book.input(SHEET, pos("XFD100")), "");
    assert!(!book.cell(SHEET, pos("B2")).style.bold);
    assert!(book.cell(SHEET, pos("B3")).style.bold);
    assert!(!book.cell(SHEET, pos("B8")).style.bold);
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, pos("XFD100")), "far");
    assert_eq!(column_texts(&book, 'A'), ["x", "y", "x", "z", "Y", ""]);
    assert!(book.cell(SHEET, pos("B8")).style.bold);
}

// Each hidden row's style stays a row style instead of becoming a cell in every column, so
// Clear All over the whole sheet is not refused for the cells that would take.
#[test]
fn clear_all_over_the_whole_sheet_keeps_a_hundred_hidden_row_styles_as_row_styles() {
    let mut book = Workbook::new_empty().unwrap();
    let names: Vec<Vec<String>> = std::iter::once("Name")
        .chain((0..200).map(|index| if index % 2 == 0 { "x" } else { "y" }))
        .map(|name| vec![name.to_string()])
        .collect();
    book.set_inputs(SHEET, pos("A1"), &names).unwrap();
    book.toggle_auto_filter(SHEET, range("A1:A201")).unwrap();
    book.apply_style(SHEET, range("A2:XFD201"), StyleChange::Bold(true))
        .unwrap();
    book.set_column_filter(SHEET, col('A'), shown(&["x"], false))
        .unwrap();
    assert_eq!(
        hidden_rows(&book),
        (3..=201).step_by(2).collect::<Vec<u32>>()
    );

    book.clear_all(SHEET, range(WHOLE_SHEET)).unwrap();
    let bold = |book: &Workbook, a1: &str| book.cell(SHEET, pos(a1)).style.bold;
    for (a1, kept) in [
        ("A2", false),
        ("XFD2", false),
        ("A3", true),
        ("XFD3", true),
        ("XFD201", true),
        ("XFD202", false),
    ] {
        assert_eq!(bold(&book, a1), kept, "{a1}");
    }
    assert_eq!(column_texts(&book, 'A')[..3], ["", "y", ""]);
    let xml = files::sheet_xml(&book.to_xlsx().unwrap());
    let start = xml.find(r#"<row r="3""#).unwrap();
    let row_three = &xml[start..start + xml[start..].find("</row>").unwrap()];
    assert!(row_three.contains(r#"customFormat="1""#), "{row_three}");
    assert!(!row_three.contains(r#"r="B3""#), "{row_three}");
    book.undo().unwrap();
    assert!(bold(&book, "XFD2"));
    assert_eq!(book.input(SHEET, pos("A2")), "x");
}

#[test]
fn a_sort_moves_only_the_rows_a_filter_shows() {
    let mut book = filtered_people();
    book.sort(SHEET, range("A2:B7"), col('B'), true).unwrap();
    assert_eq!(column_texts(&book, 'B'), ["4", "2", "3", "1", "5", "6"]);
    assert_eq!(column_texts(&book, 'A'), ["z", "y", "x", "x", "Y", ""]);
    book.undo().unwrap();
    assert_eq!(column_texts(&book, 'B'), ["1", "2", "3", "4", "5", "6"]);
}

#[test]
fn fill_right_skips_a_row_a_filter_hides() {
    let mut book = filtered_people();
    book.fill(SHEET, range("A2:B3"), false).unwrap();
    assert_eq!(book.input(SHEET, pos("B2")), "x");
    assert_eq!(book.input(SHEET, pos("B3")), "2");
}

#[test]
fn pasting_several_rows_over_rows_a_filter_hides_is_refused() {
    let mut book = filtered_people();
    let copied = book.copy(SHEET, range("D1:D2")).unwrap();
    assert!(matches!(
        book.paste(SHEET, pos("B2"), &copied, false),
        Err(EngineError::FilteredPaste)
    ));
    assert_eq!(book.input(SHEET, pos("B2")), "1");
    let one_row = book.copy(SHEET, range("D1:E1")).unwrap();
    book.paste(SHEET, pos("A2"), &one_row, false).unwrap();
    book.paste(SHEET, pos("B9"), &copied, false).unwrap();
}

#[test]
fn blank_cells_from_past_the_data_over_a_filtered_row_are_refused() {
    let mut book = filtered_people();
    let depth = book.undo_depth();
    let copied = book.copy(SHEET, range("A6:A9")).unwrap();
    assert!(matches!(
        book.paste(SHEET, pos("B1"), &copied, false),
        Err(EngineError::FilteredPaste)
    ));
    assert_eq!(book.input(SHEET, pos("B2")), "1");
    assert_eq!(book.input(SHEET, pos("B4")), "3");
    assert_eq!(book.undo_depth(), depth);
}

#[test]
fn pasting_one_row_or_cutting_into_a_filtered_row_is_refused() {
    let mut book = filtered_people();
    book.set_input(SHEET, pos("D1"), "fresh").unwrap();
    let one_cell = book.copy(SHEET, range("D1:D1")).unwrap();
    assert!(matches!(
        book.paste(SHEET, pos("B3"), &one_cell, false),
        Err(EngineError::FilteredPaste)
    ));
    assert_eq!(book.input(SHEET, pos("B3")), "2");
    assert!(matches!(
        book.paste(SHEET, pos("B3"), &one_cell, true),
        Err(EngineError::FilteredPaste)
    ));
    assert_eq!(book.input(SHEET, pos("B3")), "2");
    assert_eq!(book.input(SHEET, pos("D1")), "fresh");

    let one_row = book.copy(SHEET, range("D1:E1")).unwrap();
    assert!(matches!(
        book.paste(SHEET, pos("A3"), &one_row, false),
        Err(EngineError::FilteredPaste)
    ));
    assert_eq!(book.input(SHEET, pos("A3")), "y");
    assert_eq!(book.input(SHEET, pos("B3")), "2");

    book.paste(SHEET, pos("B2"), &one_cell, true).unwrap();
    assert_eq!(book.input(SHEET, pos("B2")), "fresh");
    assert_eq!(book.input(SHEET, pos("D1")), "");
}

#[test]
fn the_filter_follows_inserted_and_deleted_rows_and_columns() {
    let mut book = people();
    book.set_column_filter(SHEET, col('B'), shown(&["1", "2"], false))
        .unwrap();
    book.insert_rows(SHEET, row(1), 2).unwrap();
    let view = book.auto_filter(SHEET).unwrap();
    assert_eq!(view.range, range("A3:B9"));
    assert_eq!(hidden_rows(&book), [6, 7, 8, 9]);
    assert_eq!(view.filtered_out, [(row(6), row(9))]);

    book.insert_columns(SHEET, col('A'), 1).unwrap();
    let view = book.auto_filter(SHEET).unwrap();
    assert_eq!(view.range, range("B3:C9"));
    assert_eq!(view.criteria[0].0, col('C'));

    book.delete_rows(SHEET, row(6), 1).unwrap();
    assert_eq!(book.auto_filter(SHEET).unwrap().range, range("B3:C8"));
    book.delete_columns(SHEET, col('C'), 1).unwrap();
    let view = book.auto_filter(SHEET).unwrap();
    assert_eq!(view.range, range("B3:B8"));
    assert!(view.criteria.is_empty());
    // The rows the deleted criteria hid show, as nothing could show them again.
    assert!(hidden_rows(&book).is_empty());
    assert!(view.filtered_out.is_empty());
    assert_eq!(view.found, view.total);

    for _ in 0..4 {
        book.undo().unwrap();
    }
    let view = book.auto_filter(SHEET).unwrap();
    assert_eq!(view.range, range("A1:B7"));
    assert_eq!(hidden_rows(&book), [4, 5, 6, 7]);
}

#[test]
fn a_filtered_row_shown_by_hand_is_no_longer_filtered_out() {
    let mut book = filtered_people();
    book.set_rows_hidden(SHEET, range("A6:A6"), false).unwrap();
    let view = book.auto_filter(SHEET).unwrap();
    assert_eq!(view.filtered_out, [(row(3), row(3)), (row(7), row(7))]);
    assert_eq!((view.found, view.total), (4, 6));
    book.undo().unwrap();
    let view = book.auto_filter(SHEET).unwrap();
    assert_eq!(view.filtered_out, [(row(3), row(3)), (row(6), row(7))]);
}

#[test]
fn rows_hidden_by_hand_count_against_the_records_found_and_are_skipped() {
    let mut book = filtered_people();
    book.set_rows_hidden(SHEET, range("A2:A2"), true).unwrap();
    let view = book.auto_filter(SHEET).unwrap();
    assert_eq!((view.found, view.total), (2, 6));
    assert_eq!(view.filtered_out, [(row(3), row(3)), (row(6), row(7))]);
    book.clear(SHEET, range("B1:B7")).unwrap();
    let qty: Vec<String> = (2..=7)
        .map(|number| book.input(SHEET, CellPos::new(row(number), col('B'))))
        .collect();
    assert_eq!(qty, ["1", "2", "", "", "5", "6"]);
}

#[test]
fn deleting_a_column_with_criteria_applies_the_criteria_left_in_one_undo_step() {
    let mut book = people();
    book.set_column_filter(SHEET, col('A'), shown(&["x", "y"], false))
        .unwrap();
    book.set_column_filter(SHEET, col('B'), shown(&["1", "2", "3"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [5, 6, 7]);
    book.delete_columns(SHEET, col('B'), 1).unwrap();
    assert_eq!(hidden_rows(&book), [5, 7]);
    let view = book.auto_filter(SHEET).unwrap();
    assert_eq!(view.filtered_out, [(row(5), row(5)), (row(7), row(7))]);
    book.undo().unwrap();
    assert_eq!(hidden_rows(&book), [5, 6, 7]);
    assert_eq!(book.input(SHEET, pos("B2")), "1");
    book.redo().unwrap();
    assert_eq!(hidden_rows(&book), [5, 7]);
}

#[test]
fn deleting_the_whole_filter_range_removes_the_filter() {
    let mut book = people();
    book.delete_rows(SHEET, row(1), 7).unwrap();
    assert!(book.auto_filter(SHEET).is_none());
    book.undo().unwrap();
    assert_eq!(book.auto_filter(SHEET).unwrap().range, range("A1:B7"));
}

#[test]
fn subtotal_9_counts_rows_hidden_by_hand_only_without_a_filter() {
    let mut book = people();
    book.set_input(SHEET, pos("D1"), "=SUBTOTAL(9,B2:B7)")
        .unwrap();
    book.set_input(SHEET, pos("E1"), "=SUBTOTAL(109,B2:B7)")
        .unwrap();
    book.set_rows_hidden(SHEET, range("A2:A2"), true).unwrap();
    assert_eq!(book.cell(SHEET, pos("D1")).text, "21");
    assert_eq!(book.cell(SHEET, pos("E1")).text, "20");
    book.set_column_filter(SHEET, col('A'), shown(&["x", "y"], false))
        .unwrap();
    assert_eq!(book.cell(SHEET, pos("E1")).text, "11");
    book.set_rows_hidden(SHEET, range("A2:A2"), true).unwrap();
    // Excel: with a filter on, SUBTOTAL 1 to 11 leaves out rows hidden by hand as well.
    assert_eq!(book.cell(SHEET, pos("D1")).text, "10");
    assert_eq!(book.cell(SHEET, pos("E1")).text, "10");
}

// The list of #884, with the values Excel 2021 gives at each step.
#[test]
fn subtotal_of_a_filtered_list_is_the_same_after_saving_and_opening() {
    let mut book = Workbook::new_empty().unwrap();
    let cities = [
        ("Cba", "10"),
        ("Salta", "50"),
        ("Cba", "20"),
        ("Salta", "40"),
        ("Cba", "30"),
        ("Salta", "60"),
        ("Salta", "70"),
        ("Cba", "80"),
    ];
    let mut input = vec![vec!["City".to_string(), "Amount".to_string()]];
    input.extend(cities.map(|(city, amount)| vec![city.to_string(), amount.to_string()]));
    book.set_inputs(SHEET, pos("A1"), &input).unwrap();
    let below = [vec!["1000".to_string()], vec!["2000".to_string()]];
    book.set_inputs(SHEET, pos("B12"), &below).unwrap();
    let formulas = ["=SUBTOTAL(9,B2:B9)", "=SUBTOTAL(9,B2:B13)"].map(str::to_string);
    book.set_inputs(SHEET, pos("D1"), &[formulas.to_vec()])
        .unwrap();
    let totals = |book: &Workbook| ["D1", "E1"].map(|cell| book.cell(SHEET, pos(cell)).text);

    book.toggle_auto_filter(SHEET, range("A1:B9")).unwrap();
    book.set_rows_hidden(SHEET, range("A12"), true).unwrap();
    assert_eq!(totals(&book), ["360", "3360"]);
    book.set_column_filter(SHEET, col('A'), shown(&["salta"], false))
        .unwrap();
    assert_eq!(totals(&book), ["220", "2220"]);
    book.set_rows_hidden(SHEET, range("A8"), true).unwrap();
    assert_eq!(totals(&book), ["150", "2150"]);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("list.xlsx");
    std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
    let mut reopened = zenkai_engine::open_xlsx(&path).unwrap().workbook;
    assert_eq!(totals(&reopened), ["150", "2150"]);
    reopened
        .set_input(SHEET, pos("E1"), "=SUBTOTAL(9,B2:B13)+0")
        .unwrap();
    assert_eq!(totals(&reopened), ["150", "2150"]);

    book.clear_filters(SHEET).unwrap();
    assert_eq!(hidden_rows(&book), [12]);
    assert_eq!(totals(&book), ["360", "3360"]);
    book.undo().unwrap();
    assert_eq!(totals(&book), ["150", "2150"]);
}

#[test]
fn subtotal_leaves_out_the_rows_already_hidden_that_a_new_filter_rejects() {
    let mut book = people();
    book.set_input(SHEET, pos("D1"), "=SUBTOTAL(9,B2:B7)")
        .unwrap();
    book.set_rows_hidden(SHEET, range("A3:A3"), true).unwrap();
    book.set_rows_hidden(SHEET, range("A5:A7"), true).unwrap();
    assert_eq!(book.cell(SHEET, pos("D1")).text, "21");
    book.set_column_filter(SHEET, col('A'), shown(&["x"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [3, 5, 6, 7]);
    assert_eq!(book.cell(SHEET, pos("D1")).text, "4");
    book.undo().unwrap();
    assert_eq!(hidden_rows(&book), [3, 5, 6, 7]);
    assert!(book.auto_filter(SHEET).unwrap().filtered_out.is_empty());
    assert_eq!(book.cell(SHEET, pos("D1")).text, "21");
}

// The usual formula that counts, of the rows a filter leaves, those that hold a value.
#[test]
fn a_subtotal_per_row_counts_only_the_rows_left() {
    let mut book = people();
    for (cell, function) in [("D1", 103), ("E1", 102), ("F1", 3)] {
        let formula = format!(
            "=SUMPRODUCT(SUBTOTAL({function},OFFSET(B2,ROW(B2:B7)-ROW(B2),0))*(A2:A7=\"x\"))"
        );
        book.set_input(SHEET, pos(cell), &formula).unwrap();
    }
    let counts = |book: &Workbook| ["D1", "E1", "F1"].map(|cell| book.cell(SHEET, pos(cell)).text);
    assert_eq!(counts(&book), ["2", "2", "2"]);
    book.set_rows_hidden(SHEET, range("A2:A2"), true).unwrap();
    assert_eq!(counts(&book), ["1", "1", "2"]);
    book.set_rows_hidden(SHEET, range("A2:A2"), false).unwrap();
    book.set_column_filter(SHEET, col('B'), shown(&["3", "4"], false))
        .unwrap();
    assert_eq!(counts(&book), ["1", "1", "1"]);
    book.set_column_filter(SHEET, col('B'), None).unwrap();
    assert_eq!(counts(&book), ["2", "2", "2"]);
}

#[derive(Clone, Debug)]
enum FilterOp {
    Set(u32, String),
    HideRow(u32, bool),
    Toggle,
    ShowNames(Vec<&'static str>, bool),
    ShowQty(Vec<&'static str>),
    Clear,
    Sort(bool),
    Bold(char),
    RowBold(u32),
    ClearAll(char),
    ClearSheet,
}

fn filter_op() -> impl Strategy<Value = FilterOp> {
    prop_oneof![
        (2..=8u32, prop::sample::select(vec!["x", "y", "Y", "", "7"]))
            .prop_map(|(number, value)| FilterOp::Set(number, value.to_string())),
        (2..=8u32, any::<bool>()).prop_map(|(number, hidden)| FilterOp::HideRow(number, hidden)),
        Just(FilterOp::Toggle),
        (
            prop::collection::vec(prop::sample::select(vec!["x", "y", "z", "7"]), 0..3),
            any::<bool>()
        )
            .prop_map(|(values, blanks)| FilterOp::ShowNames(values, blanks)),
        prop::collection::vec(prop::sample::select(vec!["1", "2", "3", "6"]), 0..3)
            .prop_map(FilterOp::ShowQty),
        Just(FilterOp::Clear),
        any::<bool>().prop_map(FilterOp::Sort),
        prop::sample::select(vec!['B', 'C']).prop_map(FilterOp::Bold),
        (2..=8u32).prop_map(FilterOp::RowBold),
        prop::sample::select(vec!['B', 'C']).prop_map(FilterOp::ClearAll),
        Just(FilterOp::ClearSheet),
    ]
}

fn whole_column(letter: char) -> Range {
    Range::new(
        CellPos::new(RowIdx::default(), col(letter)),
        CellPos::new(RowIdx::LAST, col(letter)),
    )
}

fn whole_row(number: u32) -> Range {
    Range::new(
        CellPos::new(row(number), ColIdx::default()),
        CellPos::new(row(number), ColIdx::LAST),
    )
}

const WHOLE_SHEET: &str = "A1:XFD1048576";

// Whether the operation took an undo step.
fn apply_filter_op(book: &mut Workbook, op: &FilterOp) -> bool {
    let result = match op {
        FilterOp::Set(number, value) => {
            book.set_input(SHEET, CellPos::new(row(*number), col('A')), value)
        }
        FilterOp::HideRow(number, hidden) => {
            let line = Range::single(CellPos::new(row(*number), col('A')));
            book.set_rows_hidden(SHEET, line, *hidden)
        }
        FilterOp::Toggle => book.toggle_auto_filter(SHEET, range("A1:B7")),
        FilterOp::ShowNames(values, blanks) => {
            book.set_column_filter(SHEET, col('A'), shown(values, *blanks))
        }
        FilterOp::ShowQty(values) => book.set_column_filter(SHEET, col('B'), shown(values, false)),
        FilterOp::Clear => book.clear_filters(SHEET),
        // With every data row hidden there is nothing to sort and no step to take.
        FilterOp::Sort(descending) => {
            if !book.auto_filter(SHEET).is_some_and(|view| view.found > 0) {
                return false;
            }
            book.sort_filter(SHEET, col('A'), *descending)
        }
        FilterOp::Bold(letter) => {
            book.apply_style(SHEET, whole_column(*letter), StyleChange::Bold(true))
        }
        FilterOp::RowBold(number) => {
            book.apply_style(SHEET, whole_row(*number), StyleChange::Bold(true))
        }
        // Without a filter hiding rows, Clear All over whole columns takes two steps.
        FilterOp::ClearAll(letter) => {
            book.as_one_undo_step(|book| book.clear_all(SHEET, whole_column(*letter)))
        }
        FilterOp::ClearSheet => {
            book.as_one_undo_step(|book| book.clear_all(SHEET, range(WHOLE_SHEET)))
        }
    };
    result.is_ok()
}

fn filter_snapshot(book: &Workbook) -> String {
    let inputs: Vec<String> = (1..=8)
        .flat_map(|number| {
            ['A', 'B'].map(|letter| book.input(SHEET, CellPos::new(row(number), col(letter))))
        })
        .collect();
    let bold: Vec<bool> = bold_grid(book).into_iter().map(|(_, bold)| bold).collect();
    format!(
        "{:?}|{inputs:?}|{bold:?}|{:?}",
        hidden_rows(book),
        book.auto_filter(SHEET)
    )
}

// Each cell of B to D in rows 1 to 9, and whether it shows bold.
fn bold_grid(book: &Workbook) -> Vec<(CellPos, bool)> {
    (1..=9)
        .flat_map(|number| {
            ['B', 'C', 'D'].map(|letter| {
                let at = CellPos::new(row(number), col(letter));
                (at, book.cell(SHEET, at).style.bold)
            })
        })
        .collect()
}

// The rows Clear All leaves as they are: while the filter hides rows, every hidden row of
// its data. 1-based.
fn rows_clear_all_skips(book: &Workbook) -> Vec<u32> {
    let Some(view) = book
        .auto_filter(SHEET)
        .filter(|view| !view.filtered_out.is_empty())
    else {
        return Vec::new();
    };
    let data = view.range.start.row.get() + 2..=view.range.end.row.get() + 1;
    hidden_rows(book)
        .into_iter()
        .filter(|number| data.contains(number))
        .collect()
}

fn undo_all_then_redo_all(mut book: Workbook, ops: &[FilterOp]) {
    let start = filter_snapshot(&book);
    let applied = ops
        .iter()
        .filter(|op| apply_filter_op(&mut book, op))
        .count();
    let end = filter_snapshot(&book);
    for _ in 0..applied {
        book.undo().unwrap();
    }
    assert_eq!(filter_snapshot(&book), start);
    for _ in 0..applied {
        book.redo().unwrap();
    }
    assert_eq!(filter_snapshot(&book), end);
}

const SHOWN_THEN_STYLED: [FilterOp; 3] = [
    FilterOp::HideRow(5, true),
    FilterOp::HideRow(5, false),
    FilterOp::RowBold(5),
];

#[test]
fn undoing_a_row_style_after_showing_the_row_leaves_it_visible() {
    undo_all_then_redo_all(people(), &SHOWN_THEN_STYLED);
}

#[test]
fn undoing_a_row_style_after_showing_the_row_needs_no_filter() {
    undo_all_then_redo_all(Workbook::new_empty().unwrap(), &SHOWN_THEN_STYLED);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn clear_all_over_whole_columns_keeps_what_skipped_rows_show_and_clears_the_rest(
        ops in prop::collection::vec(filter_op(), 1..12),
        cleared in prop_oneof![
            prop::sample::select(vec!['B', 'C']).prop_map(whole_column),
            Just(range(WHOLE_SHEET)),
        ],
    ) {
        let mut book = people();
        for op in &ops {
            apply_filter_op(&mut book, op);
        }
        let skipped = rows_clear_all_skips(&book);
        let before = bold_grid(&book);
        book.clear_all(SHEET, cleared).unwrap();
        for ((at, was), (_, now)) in before.into_iter().zip(bold_grid(&book)) {
            let kept = !cleared.contains(at) || skipped.contains(&(at.row.get() + 1));
            prop_assert_eq!(now, was && kept, "{:?}", at);
        }
    }

    #[test]
    fn undoing_filter_commands_restores_the_start_and_redoing_them_the_end(
        ops in prop::collection::vec(filter_op(), 1..12),
    ) {
        undo_all_then_redo_all(people(), &ops);
    }
}

#[test]
fn a_sheet_is_saved_in_filter_mode_only_while_its_filter_hides_rows() {
    let mut book = people();
    let filter_mode = r#"<sheetPr filterMode="1"/>"#;
    assert!(!files::sheet_xml(&book.to_xlsx().unwrap()).contains("filterMode"));
    book.set_column_filter(SHEET, col('A'), shown(&["x"], false))
        .unwrap();
    assert!(files::sheet_xml(&book.to_xlsx().unwrap()).contains(filter_mode));
    book.set_column_filter(SHEET, col('A'), shown(&["x", "y", "z"], true))
        .unwrap();
    assert!(!files::sheet_xml(&book.to_xlsx().unwrap()).contains("filterMode"));
}

#[test]
fn a_new_filter_is_named_for_excel_and_the_name_goes_with_it() {
    let mut book = people();
    let name = r#"<definedName name="_xlnm._FilterDatabase" localSheetId="0" hidden="1">Sheet1!$A$1:$B$7</definedName>"#;
    assert!(files::workbook_xml(&book.to_xlsx().unwrap()).contains(name));
    assert!(book.defined_names().is_empty());
    book.toggle_auto_filter(SHEET, range("A1:B7")).unwrap();
    assert!(!files::workbook_xml(&book.to_xlsx().unwrap()).contains("_FilterDatabase"));
}

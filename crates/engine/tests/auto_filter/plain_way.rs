// A filter reads each distinct string or number of a column once, on several threads, and its
// list counts repeats without reading them. Here both are compared with the plain way: the
// text every cell shows, row by row.

use std::collections::{HashMap, HashSet};

use proptest::prelude::*;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{
    CellPos, ColIdx, FilterItem, FilterList, NumberFormat, Range, ShownValues, StyleChange,
};

use super::{SHEET, col, hidden_rows, row};

const CELLS: [&str; 22] = [
    "", "a", "A", "Straße", "STRASSE", "É", "é", "1", "'1", "1.004", "1.001", "0.5", "-0", "45000",
    "45000.25", "TRUE", "true", "=1+0", "=\"a\"", "=\"\"", "=1>0", "=1/0",
];

const FORMATS: [NumberFormat; 5] = [
    NumberFormat::General,
    NumberFormat::Number,
    NumberFormat::Percent,
    NumberFormat::Date,
    NumberFormat::Time,
];

type Sheet = Vec<(usize, usize, usize, usize)>;

fn at(number: u32, letter: char) -> CellPos {
    CellPos::new(row(number), col(letter))
}

// Two columns under a header, each cell with a format of its own, filtered over all of it.
fn filtered_sheet(cells: &Sheet) -> (Workbook, u32) {
    let mut book = Workbook::new_empty().unwrap();
    let mut input = vec![vec!["First".to_string(), "Second".to_string()]];
    input.extend(
        cells
            .iter()
            .map(|(a, _, b, _)| vec![CELLS[*a].to_string(), CELLS[*b].to_string()]),
    );
    book.set_inputs(SHEET, CellPos::default(), &input).unwrap();
    for (number, (_, a, _, b)) in (2..).zip(cells) {
        for (letter, format) in [('A', a), ('B', b)] {
            // Leaves the cells an entry gave its own format, as a date typed in.
            if *format > 0 {
                let cell = Range::single(at(number, letter));
                let change = StyleChange::NumberFormat(FORMATS[*format]);
                book.apply_style(SHEET, cell, change).unwrap();
            }
        }
    }
    let last = u32::try_from(cells.len()).unwrap() + 1;
    book.toggle_auto_filter(SHEET, Range::new(CellPos::default(), at(last, 'B')))
        .unwrap();
    (book, last)
}

fn text(book: &Workbook, number: u32, letter: char) -> String {
    book.cell(SHEET, at(number, letter)).text
}

fn passes(book: &Workbook, number: u32, letter: char, criteria: Option<&ShownValues>) -> bool {
    let Some(criteria) = criteria else {
        return true;
    };
    let text = text(book, number, letter);
    if text.is_empty() {
        return criteria.blanks;
    }
    criteria
        .values
        .iter()
        .any(|value| value.to_lowercase() == text.to_lowercase())
}

type Criteria = [Option<ShownValues>; 2];

fn rows_left_out(book: &Workbook, last: u32, criteria: &Criteria) -> Vec<u32> {
    (2..=last)
        .filter(|number| {
            !(passes(book, *number, 'A', criteria[0].as_ref())
                && passes(book, *number, 'B', criteria[1].as_ref()))
        })
        .collect()
}

// Each value once, as its first row shows it, with the rows it is in.
fn plain_items(
    book: &Workbook,
    rows: impl Iterator<Item = u32>,
    letter: char,
    search: &str,
) -> (Vec<(String, u32)>, u32) {
    let mut items: Vec<(String, u32)> = Vec::new();
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut blanks = 0;
    for number in rows {
        let text = text(book, number, letter);
        let lower = text.to_lowercase();
        if text.is_empty() {
            blanks += 1;
        } else if lower.contains(search) {
            let place = *places.entry(lower).or_insert(items.len());
            if place == items.len() {
                items.push((text, 0));
            }
            items[place].1 += 1;
        }
    }
    items.sort();
    (items, blanks)
}

fn assert_lists_match(book: &Workbook, last: u32, criteria: &Criteria) {
    for (at, letter) in ['A', 'B'].into_iter().enumerate() {
        let other = ['B', 'A'][at];
        for search in ["", "a", "1", "ß"] {
            let list = book.filter_values(SHEET, col(letter), search).unwrap();
            let rows =
                (2..=last).filter(|row| passes(book, *row, other, criteria[1 - at].as_ref()));
            let (items, blanks) = plain_items(book, rows, letter, search);
            let mut listed: Vec<(String, u32)> = list
                .items
                .iter()
                .map(|item| (item.text.clone(), item.count))
                .collect();
            listed.sort();
            assert_eq!(listed, items, "{letter} searching {search:?}");
            let listed_blanks = list.blanks.as_ref().map_or(0, |item| item.count);
            assert_eq!(listed_blanks, if search.is_empty() { blanks } else { 0 });
            for item in &list.items {
                let shown = criteria[at].as_ref().is_none_or(|criteria| {
                    let values = criteria.values.iter().map(|value| value.to_lowercase());
                    values
                        .collect::<HashSet<_>>()
                        .contains(&item.text.to_lowercase())
                });
                assert_eq!(item.shown, shown);
            }
        }
    }
}

// Values picked from what the column shows, in either case, and one it never shows.
fn criteria_of(
    book: &Workbook,
    last: u32,
    letter: char,
    picks: &[prop::sample::Index],
    blanks: bool,
) -> ShownValues {
    let mut values: Vec<String> = picks
        .iter()
        .map(|pick| {
            let number = 2 + u32::try_from(pick.index(last as usize - 1)).unwrap();
            let text = text(book, number, letter);
            if pick.index(2) == 0 {
                text.to_uppercase()
            } else {
                text
            }
        })
        .filter(|value| !value.is_empty())
        .collect();
    values.push("not in the sheet".to_string());
    ShownValues { values, blanks }
}

fn cell_choice() -> impl Strategy<Value = (usize, usize, usize, usize)> {
    (
        0..CELLS.len(),
        0..FORMATS.len(),
        0..CELLS.len(),
        0..FORMATS.len(),
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn a_filter_hides_and_lists_what_the_shown_texts_say(
        cells in prop::collection::vec(cell_choice(), 1..40),
        by_hand in prop::collection::vec(any::<bool>(), 40),
        steps in prop::collection::vec(
            (
                any::<bool>(),
                prop::option::weighted(
                    0.8,
                    (prop::collection::vec(any::<prop::sample::Index>(), 0..6), any::<bool>()),
                ),
            ),
            1..5,
        ),
    ) {
        let (mut book, last) = filtered_sheet(&cells);
        let mut hand: Vec<u32> = (2..=last)
            .zip(&by_hand)
            .filter(|(_, hide)| **hide)
            .map(|(number, _)| number)
            .collect();
        for number in &hand {
            book.set_rows_hidden(SHEET, Range::single(at(*number, 'A')), true).unwrap();
        }
        let mut criteria: Criteria = [None, None];
        let mut states = vec![hidden_rows(&book)];
        for (second, picked) in &steps {
            let index = usize::from(*second);
            let letter = ['A', 'B'][index];
            let applied = criteria.iter().any(Option::is_some);
            criteria[index] = picked
                .as_ref()
                .map(|(picks, blanks)| criteria_of(&book, last, letter, picks, *blanks));
            let shown = criteria[index].clone();
            book.set_column_filter(SHEET, col(letter), shown).unwrap();

            if applied != criteria.iter().any(Option::is_some) {
                hand.clear();
            }
            let left_out = rows_left_out(&book, last, &criteria);
            let mut expected: Vec<u32> = left_out.iter().chain(&hand).copied().collect();
            expected.sort_unstable();
            expected.dedup();
            prop_assert_eq!(hidden_rows(&book), expected);
            assert_lists_match(&book, last, &criteria);
            states.push(hidden_rows(&book));
        }
        for state in states.iter().rev().skip(1) {
            book.undo().unwrap();
            prop_assert_eq!(&hidden_rows(&book), state);
        }
        for state in states.iter().skip(1) {
            book.redo().unwrap();
            prop_assert_eq!(&hidden_rows(&book), state);
        }
        book.clear_filters(SHEET).unwrap();
        if criteria.iter().any(Option::is_some) {
            hand.clear();
        }
        prop_assert_eq!(hidden_rows(&book), hand);
    }
}

// Enough rows for the scan to run on several threads.
#[test]
fn a_filter_over_thousands_of_rows_hides_what_the_shown_texts_say() {
    let mut book = Workbook::new_empty().unwrap();
    let mut input = vec![vec!["City".to_string(), "Amount".to_string()]];
    let last = 13_000;
    input.extend((2..=last).map(|number| {
        let city = ["Lima", "lima", "Quito", "", "La Paz"][number as usize % 5];
        vec![city.to_string(), format!("{}.5", number % 700)]
    }));
    book.set_inputs(SHEET, CellPos::default(), &input).unwrap();
    let table = Range::new(CellPos::default(), at(last, 'B'));
    book.toggle_auto_filter(SHEET, table).unwrap();
    let by_city = ShownValues {
        values: vec!["LIMA".to_string()],
        blanks: true,
    };
    let by_amount = ShownValues {
        values: (0..350).map(|amount| format!("{amount}.5")).collect(),
        blanks: false,
    };
    let criteria = [Some(by_city.clone()), Some(by_amount.clone())];
    book.set_column_filter(SHEET, col('A'), Some(by_city))
        .unwrap();
    let one = hidden_rows(&book);
    assert_eq!(
        one,
        rows_left_out(&book, last, &[criteria[0].clone(), None])
    );
    book.set_column_filter(SHEET, col('B'), Some(by_amount))
        .unwrap();
    let both = hidden_rows(&book);
    assert_eq!(both, rows_left_out(&book, last, &criteria));
    assert!(both.len() > one.len());
    assert_lists_match(&book, last, &criteria);
    book.clear_filters(SHEET).unwrap();
    assert!(hidden_rows(&book).is_empty());
    book.undo().unwrap();
    assert_eq!(hidden_rows(&book), both);
    let runs = book.auto_filter(SHEET).unwrap().filtered_out;
    let counted: u32 = runs
        .iter()
        .map(|(first, last)| last.get() - first.get() + 1)
        .sum();
    assert_eq!(usize::try_from(counted).unwrap(), both.len());
}

// Cutting the list makes it read every row again, so the counts of what is left still hold.
#[test]
fn a_cut_list_counts_every_row_of_the_items_it_keeps() {
    let values = u32::try_from(zenkai_types::MAX_FILTER_ITEMS).unwrap() + 300;
    // From the last down, so the first items come in once the list is full.
    let once = || (0..values).rev();
    let apart: Vec<u32> = once().chain(once()).collect();
    // The second row of each value is waiting to be counted when the list is cut.
    let together: Vec<u32> = once().flat_map(|code| [code, code]).collect();
    for codes in [apart, together] {
        assert_cut_list_counts_two_of_each(&codes);
    }
}

fn assert_cut_list_counts_two_of_each(codes: &[u32]) {
    let mut book = Workbook::new_empty().unwrap();
    let mut input = vec![vec!["Code".to_string()]];
    input.extend(codes.iter().map(|code| vec![format!("c{code:05}")]));
    book.set_inputs(SHEET, CellPos::default(), &input).unwrap();
    let rows = u32::try_from(input.len()).unwrap();
    let last = CellPos::new(row(rows), ColIdx::clamped(0));
    book.toggle_auto_filter(SHEET, Range::new(CellPos::default(), last))
        .unwrap();
    let FilterList {
        items, truncated, ..
    } = book.filter_values(SHEET, ColIdx::clamped(0), "").unwrap();
    assert!(truncated);
    let expected: Vec<FilterItem> = (0..zenkai_types::MAX_FILTER_ITEMS)
        .map(|code| FilterItem {
            text: format!("c{code:05}"),
            label: None,
            count: 2,
            shown: true,
        })
        .collect();
    assert_eq!(items, expected);
}

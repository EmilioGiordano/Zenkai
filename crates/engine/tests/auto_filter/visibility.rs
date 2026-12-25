// What reads or changes which rows show next to a filter: rows hidden by hand while it is on
// and after it, rules kept from Excel, SUBTOTAL here and from another sheet, and conditional
// formats.

use std::collections::BTreeSet;

use proptest::prelude::*;
use zenkai_engine::{Engine, HighlightRule, Preset, Repeats, Workbook};
use zenkai_types::{CellPos, CellStyle, SheetId, ShownValues};

use super::files::{BY_RULE, READERS, excel_sheet, open, xlsx};
use super::{SHEET, col, hidden_rows, pos, range, rows, shown};

const OTHER_SHEET: SheetId = SheetId(1);

fn number(book: &Workbook, sheet: SheetId, a1: &str) -> f64 {
    book.cell(sheet, pos(a1)).number.unwrap()
}

// SUBTOTAL 9 and 109 of the numbers in C, in E1 and F1 of the sheet and of another one.
fn add_totals(book: &mut Workbook, last: u32) {
    book.add_sheet().unwrap();
    for (sheet, prefix) in [(SHEET, ""), (OTHER_SHEET, "Sheet1!")] {
        let totals = rows(&[[
            format!("=SUBTOTAL(9,{prefix}C2:C{last})").as_str(),
            format!("=SUBTOTAL(109,{prefix}C2:C{last})").as_str(),
        ]]);
        book.set_inputs(sheet, pos("E1"), &totals).unwrap();
    }
}

fn totals(book: &Workbook) -> [f64; 2] {
    let here = ["E1", "F1"].map(|a1| number(book, SHEET, a1));
    let there = ["E1", "F1"].map(|a1| number(book, OTHER_SHEET, a1));
    assert_eq!(here, there);
    here
}

fn hidden_by_filter(book: &Workbook) -> BTreeSet<u32> {
    let runs = book.auto_filter(SHEET).unwrap().filtered_out;
    runs.iter()
        .flat_map(|(first, last)| first.get() + 1..=last.get() + 1)
        .collect()
}

// Each row added up on its own: 109 leaves out every hidden row, 9 only under a filter.
fn expected_totals(book: &Workbook, last: u32) -> [f64; 2] {
    let hidden = hidden_rows(book);
    let filtering = book.auto_filter(SHEET).unwrap().is_filtering();
    let sum = |left_out: &dyn Fn(u32) -> bool| -> f64 {
        (2..=last)
            .filter(|number| !left_out(*number))
            .map(|number| f64::from(number * number))
            .sum()
    };
    [
        sum(&|number| filtering && hidden.contains(&number)),
        sum(&|number| hidden.contains(&number)),
    ]
}

const NAMES: [&str; 4] = ["x", "y", "Z", ""];

// Names in A, amounts in B, the square of the row number in C, filtered over A and B.
fn sheet_of(cells: &[(usize, u32)]) -> (Workbook, u32) {
    let mut book = Workbook::new_empty().unwrap();
    let mut input = vec![["Name", "Amount", "Square"].map(str::to_string).to_vec()];
    input.extend((2u32..).zip(cells).map(|(number, (name, amount))| {
        vec![
            NAMES[*name].to_string(),
            amount.to_string(),
            (number * number).to_string(),
        ]
    }));
    book.set_inputs(SHEET, CellPos::default(), &input).unwrap();
    let last = u32::try_from(input.len()).unwrap();
    book.toggle_auto_filter(SHEET, range(&format!("A1:B{last}")))
        .unwrap();
    add_totals(&mut book, last);
    (book, last)
}

#[derive(Clone, Debug)]
enum Step {
    Names(Option<(Vec<usize>, bool)>),
    Amounts(Option<Vec<u32>>),
    Clear,
    ByHand(prop::sample::Index, u32, bool),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => prop::option::weighted(0.8, (prop::collection::vec(0..3usize, 0..3), any::<bool>()))
            .prop_map(Step::Names),
        3 => prop::option::weighted(0.8, prop::collection::vec(0..4u32, 0..4))
            .prop_map(Step::Amounts),
        1 => Just(Step::Clear),
        4 => (any::<prop::sample::Index>(), 0..4u32, any::<bool>())
            .prop_map(|(at, more, hidden)| Step::ByHand(at, more, hidden)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn rows_hidden_by_hand_at_any_time_stay_apart_from_the_filtered_ones(
        cells in prop::collection::vec((0..NAMES.len(), 0..4u32), 1..20),
        steps in prop::collection::vec(step(), 1..10),
    ) {
        let (mut book, last) = sheet_of(&cells);
        let mut names: Option<(Vec<usize>, bool)> = None;
        let mut amounts: Option<Vec<u32>> = None;
        let mut states = vec![(hidden_rows(&book), totals(&book))];
        for step in &steps {
            let depth = book.undo_depth();
            let filtered = hidden_by_filter(&book);
            let mut hidden: BTreeSet<u32> = hidden_rows(&book).into_iter().collect();
            if let Step::ByHand(at, more, hide) = step {
                let first = 2 + u32::try_from(at.index(cells.len())).unwrap();
                let end = (first + more).min(last);
                book.set_rows_hidden(SHEET, range(&format!("A{first}:A{end}")), *hide).unwrap();
                for number in first..=end {
                    if *hide {
                        hidden.insert(number);
                    } else {
                        hidden.remove(&number);
                    }
                }
            } else {
                let applied = names.is_some() || amounts.is_some();
                match step {
                    Step::Names(shown_names) => {
                        names.clone_from(shown_names);
                        let criteria = names.as_ref().map(|(names, blanks)| ShownValues {
                            values: names.iter().map(|name| NAMES[*name].to_uppercase()).collect(),
                            blanks: *blanks,
                        });
                        book.set_column_filter(SHEET, col('A'), criteria).unwrap();
                    }
                    Step::Amounts(shown_amounts) => {
                        amounts.clone_from(shown_amounts);
                        let criteria = amounts.as_ref().map(|amounts| ShownValues {
                            values: amounts.iter().map(u32::to_string).collect(),
                            blanks: false,
                        });
                        book.set_column_filter(SHEET, col('B'), criteria).unwrap();
                    }
                    _ => {
                        names = None;
                        amounts = None;
                        book.clear_filters(SHEET).unwrap();
                    }
                }
                let applies = names.is_some() || amounts.is_some();
                let by_hand: BTreeSet<u32> = if applied == applies {
                    hidden.difference(&filtered).copied().collect()
                } else {
                    BTreeSet::new()
                };
                let left_out: BTreeSet<u32> = (2u32..)
                    .zip(&cells)
                    .filter(|(_, (name, amount))| {
                        let name_shown = names.as_ref().is_none_or(|(names, blanks)| {
                            if NAMES[*name].is_empty() { *blanks } else { names.contains(name) }
                        });
                        let amount_shown =
                            amounts.as_ref().is_none_or(|amounts| amounts.contains(amount));
                        !(name_shown && amount_shown)
                    })
                    .map(|(number, _)| number)
                    .collect();
                let now_filtered: BTreeSet<u32> = left_out.difference(&by_hand).copied().collect();
                prop_assert_eq!(hidden_by_filter(&book), now_filtered);
                hidden = by_hand.union(&left_out).copied().collect();
            }
            let now = hidden_rows(&book);
            prop_assert_eq!(&now, &hidden.into_iter().collect::<Vec<u32>>());
            prop_assert_eq!(totals(&book), expected_totals(&book, last));
            if book.undo_depth() > depth {
                states.push((now, totals(&book)));
            }
        }
        for state in states.iter().rev().skip(1) {
            book.undo().unwrap();
            prop_assert_eq!(&(hidden_rows(&book), totals(&book)), state);
        }
        for state in states.iter().skip(1) {
            book.redo().unwrap();
            prop_assert_eq!(&(hidden_rows(&book), totals(&book)), state);
        }
    }
}

#[test]
fn a_row_hidden_by_hand_shows_when_a_filter_is_cleared_or_applied() {
    let (mut book, last) = sheet_of(&[(0, 1), (1, 1), (0, 2), (2, 2)]);
    book.set_column_filter(SHEET, col('A'), shown(&["x"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [3, 5]);
    assert_eq!(totals(&book), [20.0, 20.0]);
    book.set_rows_hidden(SHEET, range("A4"), true).unwrap();
    assert_eq!(hidden_rows(&book), [3, 4, 5]);
    // With the filter on, 9 leaves out row 4 as 109 does.
    assert_eq!(totals(&book), [4.0, 4.0]);
    book.clear_filters(SHEET).unwrap();
    assert!(hidden_rows(&book).is_empty());
    assert_eq!(totals(&book), [54.0, 54.0]);
    book.set_rows_hidden(SHEET, range("A2"), true).unwrap();
    book.set_column_filter(SHEET, col('A'), shown(&["y"], false))
        .unwrap();
    assert_eq!(hidden_rows(&book), [2, 4, 5]);
    assert_eq!(totals(&book), expected_totals(&book, last));
    assert_eq!(totals(&book), [9.0, 9.0]);
}

#[test]
fn a_rule_kept_from_excel_hides_its_rows_through_lists_and_rows_hidden_by_hand() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let mut book = open(dir.path(), &xlsx(&excel_sheet(BY_RULE)), reader);
        add_totals(&mut book, 6);
        // The rule hides rows 3 and 5; row 9 is hidden by hand under the filter.
        assert_eq!(hidden_rows(&book), [3, 5, 9]);
        assert_eq!(totals(&book), [90.0, 90.0]);
        book.set_rows_hidden(SHEET, range("A4"), true).unwrap();
        assert_eq!(totals(&book), [60.0, 60.0]);
        book.set_column_filter(SHEET, col('A'), shown(&["y"], false))
            .unwrap();
        assert_eq!(hidden_rows(&book), [2, 3, 4, 5, 6, 9]);
        assert_eq!(totals(&book), [0.0, 0.0]);
        book.set_column_filter(SHEET, col('A'), None).unwrap();
        assert_eq!(hidden_rows(&book), [3, 4, 5, 9]);
        assert_eq!(totals(&book), [60.0, 60.0]);
        book.clear_filters(SHEET).unwrap();
        assert_eq!(hidden_rows(&book), [9]);
        assert_eq!(totals(&book), [150.0, 150.0]);
        book.undo().unwrap();
        assert_eq!(hidden_rows(&book), [3, 4, 5, 9]);
        assert_eq!(totals(&book), [60.0, 60.0]);
    }
}

fn add_rules(book: &mut Workbook) {
    let text = str::to_string;
    let rules = [
        (
            "B2:B9",
            HighlightRule::GreaterThan(text("=SUBTOTAL(103,$A$2:$A$9)")),
        ),
        ("E1:F1", HighlightRule::GreaterThan(text("200"))),
        ("A2:A9", HighlightRule::Duplicates(Repeats::Duplicate)),
    ];
    for (area, rule) in rules {
        book.add_highlight_rule(SHEET, &[range(area)], &rule, Preset::ALL[0], || false)
            .unwrap();
    }
}

fn shown_styles(book: &Workbook) -> Vec<CellStyle> {
    range("A1:F9")
        .positions()
        .map(|at| book.shown_style(SHEET, at).unwrap())
        .collect()
}

// Rules added once the rows are as they are now, against the ones there when they changed.
#[test]
fn conditional_formats_follow_a_filter_as_if_added_after_it() {
    let cells: Vec<(usize, u32)> = [0, 1, 0, 2, 1, 0, 3, 0].into_iter().zip(0..8).collect();
    let fresh = || {
        let (mut book, _) = sheet_of(&cells);
        book.set_rows_hidden(SHEET, range("A4"), true).unwrap();
        book
    };
    let filter = |book: &mut Workbook| {
        book.set_column_filter(SHEET, col('A'), shown(&["x"], false))
            .unwrap();
    };
    let (mut all, _) = sheet_of(&cells);
    add_rules(&mut all);
    let all = shown_styles(&all);
    let mut filtered = fresh();
    filter(&mut filtered);
    add_rules(&mut filtered);
    let filtered = shown_styles(&filtered);
    assert_ne!(all, filtered);

    let mut book = fresh();
    add_rules(&mut book);
    filter(&mut book);
    assert_eq!(shown_styles(&book), filtered);
    book.clear_filters(SHEET).unwrap();
    assert_eq!(shown_styles(&book), all);
    book.undo().unwrap();
    assert_eq!(shown_styles(&book), filtered);
    book.redo().unwrap();
    assert_eq!(shown_styles(&book), all);
}

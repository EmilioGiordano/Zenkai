// Spec: how far blank cells of one alignment go along a row is what reading them one by one
// tells, to the left and to the right.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, ColIdx, HAlign, Range, RowIdx, SheetId, StyleChange};

const SHEET: SheetId = SheetId(0);
const ROWS: u32 = 5;
const COLUMNS: u16 = 40;

#[derive(Clone, Debug)]
enum Step {
    Align(Range, HAlign),
    Type(CellPos, &'static str),
}

fn at(row: u32, col: u16) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(col)),
    )
}

fn aligns() -> impl Strategy<Value = HAlign> {
    prop_oneof![
        3 => Just(HAlign::CenterContinuous),
        1 => Just(HAlign::General),
        1 => Just(HAlign::Left),
    ]
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let cell = || (0..ROWS, 0..COLUMNS).prop_map(|(row, col)| at(row, col));
    let last = at(RowIdx::LAST.get(), ColIdx::LAST.get());
    let range = prop_oneof![
        3 => (cell(), cell()).prop_map(|(one, other)| Range::new(one, other)),
        2 => (cell(), cell()).prop_map(move |(one, other)| {
            Range::new(CellPos::new(RowIdx::default(), one.col), CellPos::new(last.row, other.col))
        }),
        2 => cell().prop_map(move |one| {
            Range::new(CellPos::new(one.row, ColIdx::default()), CellPos::new(one.row, last.col))
        }),
    ];
    let text = prop_oneof![Just("title"), Just("7"), Just("=\"\""), Just("")];
    let step = prop_oneof![
        5 => (range, aligns()).prop_map(|(range, align)| Step::Align(range, align)),
        4 => (cell(), text).prop_map(|(cell, text)| Step::Type(cell, text)),
    ];
    prop::collection::vec(step, 1..20)
}

fn one_by_one(book: &Workbook, from: CellPos, to: ColIdx, align: HAlign) -> Option<ColIdx> {
    let contents = book.contents(SHEET).unwrap();
    let step = if to >= from.col { 1 } else { -1 };
    let mut reached = None;
    let mut cell = from;
    while !contents(cell).is_filled() && book.h_align(SHEET, cell) == align {
        reached = Some(cell.col);
        if cell.col == to {
            break;
        }
        cell.col = cell.col.offset(step);
    }
    reached
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn a_stretch_of_blanks_is_the_one_found_cell_by_cell(steps in steps(), align in aligns()) {
        let mut book = Workbook::new_empty().unwrap();
        for step in steps {
            match step {
                Step::Align(range, align) => {
                    book.apply_style(SHEET, range, StyleChange::Align(align)).unwrap();
                }
                Step::Type(cell, text) => book.set_input(SHEET, cell, text).unwrap(),
            }
        }
        for row in 0..=ROWS {
            for from in (0..=COLUMNS).step_by(3) {
                for to in [0, 1, 7, 20, COLUMNS, COLUMNS + 60] {
                    let (from, to) = (at(row, from), at(row, to).col);
                    prop_assert_eq!(
                        book.last_blank_aligned(SHEET, from, to, align),
                        one_by_one(&book, from, to, align),
                        "from {:?} to {:?}",
                        from,
                        to
                    );
                }
            }
        }
    }
}

#[test]
fn a_sheet_that_does_not_exist_has_no_stretch() {
    let book = Workbook::new_empty().unwrap();
    let to = ColIdx::clamped(5);
    let missing = book.last_blank_aligned(SheetId(7), at(0, 0), to, HAlign::General);
    assert_eq!(missing, None);
}

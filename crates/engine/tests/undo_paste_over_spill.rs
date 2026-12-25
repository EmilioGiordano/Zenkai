// Undoing a paste whose cells spill over each other brings the sheet back as it was: no value
// of a spill that is gone stays and no format is lost, on screen or in the saved file.
#![allow(clippy::unwrap_used)]

use std::collections::{HashMap, HashSet};

use proptest::prelude::*;
use zenkai_engine::{Blanks, Engine, EngineError, Orientation, PasteContent, Workbook};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, StyleChange};

const SHEET: SheetId = SheetId(0);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

fn book(cells: &[(&str, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in cells {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

fn shown(book: &Workbook) -> Vec<String> {
    let mut cells = Vec::new();
    for row in 1..=14 {
        for column in 'A'..='P' {
            let cell = format!("{column}{row}");
            let shown = book.cell(SHEET, at(&cell));
            let input = book.input(SHEET, at(&cell));
            if !shown.text.is_empty() || !input.is_empty() {
                cells.push(format!("{cell}: {input} shows {}", shown.text));
            }
            let formats = [
                (shown.style.bold, "bold"),
                (shown.style.italic, "italic"),
                (shown.style.strike, "strike"),
            ];
            for (_, name) in formats.iter().filter(|(on, _)| *on) {
                cells.push(format!("{cell} is {name}"));
            }
        }
    }
    cells
}

struct Paste {
    from: Range,
    to: Range,
    content: PasteContent,
    orientation: Orientation,
    blanks: Blanks,
}

fn plain(from: &str, to: &str) -> Paste {
    Paste {
        from: range(from),
        to: range(to),
        content: PasteContent::All,
        orientation: Orientation::AsCopied,
        blanks: Blanks::Paste,
    }
}

fn try_paste(book: &mut Workbook, paste: &Paste) -> Result<(), EngineError> {
    let copied = book.copy(SHEET, paste.from).unwrap();
    book.paste_special(
        SHEET,
        paste.to,
        &copied,
        paste.content,
        paste.orientation,
        paste.blanks,
    )
    .map(|_| ())
}

fn paste(book: &mut Workbook, wanted: &Paste) {
    try_paste(book, wanted).unwrap();
}

// Pastes, undoes it, redoes it and undoes it again. Every check runs, so one that fails does
// not hide the others.
fn assert_undone(cells: &[(&str, &str)], wanted: &Paste) {
    assert_undone_in(book(cells), |book| paste(book, wanted));
}

fn assert_undone_in(mut book: Workbook, paste: impl FnOnce(&mut Workbook)) {
    let (before, end) = (shown(&book), book.used_end(SHEET));
    paste(&mut book);
    let pasted = shown(&book);
    assert_ne!(pasted, before, "the paste wrote nothing");
    let mut wrong = Vec::new();
    let mut check = |what: &str, found: Vec<String>, expected: &Vec<String>| {
        if found != *expected {
            wrong.push(format!("{what}: {found:?}, not {expected:?}"));
        }
    };
    let used = |book: &Workbook| vec![format!("{:?}", book.used_end(SHEET))];
    let used_before = vec![format!("{end:?}")];
    book.undo().unwrap();
    check("undone", shown(&book), &before);
    check("used range undone", used(&book), &used_before);
    let saved = Workbook::from_xlsx_bytes(&book.to_xlsx().unwrap(), "saved").unwrap();
    check("undone and saved", shown(&saved), &before);
    book.redo().unwrap();
    check("redone", shown(&book), &pasted);
    book.undo().unwrap();
    check("undone again", shown(&book), &before);
    check("used range undone again", used(&book), &used_before);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_case_reported() {
    let cells = [("D6", "=SEQUENCE(1,MAX(1,MIN(3,A7)))")];
    assert_undone(&cells, &plain("D6", "D1:E1"));
}

#[test]
fn one_cell_that_spills_right_pasted_over_a_row() {
    let cells = [("D6", "=SEQUENCE(1,3)")];
    assert_undone(&cells, &plain("D6", "D1:E1"));
    assert_undone(&cells, &plain("D6", "A1:E1"));
}

#[test]
fn one_cell_that_spills_down_pasted_over_a_column() {
    let cells = [("A1", "=SEQUENCE(3)")];
    assert_undone(&cells, &plain("A1", "D1:D4"));
}

#[test]
fn only_the_formula_pasted_over_a_row() {
    let cells = [("D6", "=SEQUENCE(1,3)")];
    let formulas = Paste {
        content: PasteContent::Formulas,
        ..plain("D6", "D1:E1")
    };
    assert_undone(&cells, &formulas);
}

#[test]
fn a_transposed_cell_pasted_over_a_row() {
    let cells = [("D6", "=SEQUENCE(1,3)")];
    let transposed = Paste {
        orientation: Orientation::Transposed,
        ..plain("D6", "D1:E1")
    };
    assert_undone(&cells, &transposed);
}

#[test]
fn a_block_of_two_cells_repeated_along_a_row() {
    let cells = [("A6", "1"), ("B6", "=SEQUENCE(1,3)")];
    assert_undone(&cells, &plain("A6:B6", "A1:D1"));
}

// The next three never kept a wrong value: nothing evaluates between taking the old cells and
// writing them, or each step undoes its own spill.

#[test]
fn a_block_of_two_cells_pasted_once() {
    let cells = [
        ("A6", "=SEQUENCE(1,3)"),
        ("B7", "1"),
        ("A7", "=SEQUENCE(1,1)"),
    ];
    assert_undone(&cells, &plain("A6:A7", "D1"));
}

#[test]
fn typing_over_a_spill_and_undoing_both_steps() {
    let mut book = book(&[("A9", "x")]);
    let (before, end) = (shown(&book), book.used_end(SHEET));
    book.set_input(SHEET, at("D1"), "=SEQUENCE(1,3)").unwrap();
    let spilled = shown(&book);
    book.set_input(SHEET, at("E1"), "=SEQUENCE(1,3)").unwrap();
    book.undo().unwrap();
    assert_eq!(shown(&book), spilled);
    book.undo().unwrap();
    assert_eq!(shown(&book), before);
    assert_eq!(book.used_end(SHEET), end);
}

#[test]
fn pasting_one_cell_over_a_spill_and_undoing_both_steps() {
    let mut book = book(&[("A9", "x")]);
    let (before, end) = (shown(&book), book.used_end(SHEET));
    book.set_input(SHEET, at("D1"), "=SEQUENCE(1,3)").unwrap();
    let spilled = shown(&book);
    paste(&mut book, &plain("A9", "E1"));
    book.undo().unwrap();
    assert_eq!(shown(&book), spilled);
    book.undo().unwrap();
    assert_eq!(shown(&book), before);
    assert_eq!(book.used_end(SHEET), end);
}

fn formatted(cells: &[(&str, &str)], formats: &[(&str, StyleChange)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (area, change) in formats {
        book.apply_style(SHEET, range(area), change.clone())
            .unwrap();
    }
    for (cell, text) in cells {
        book.set_input(SHEET, at(cell), text).unwrap();
    }
    book
}

// The cells of a copy are pasted in the order of a hash map, which changes from one copy to the
// next, so each case runs enough times to try them all.
const ORDERS: usize = 24;

fn column_row_and_cell_formats() -> [Vec<(&'static str, StyleChange)>; 3] {
    let column = ("E1:E1048576", StyleChange::Bold(true));
    let row = ("A1:XFD1", StyleChange::Italic(true));
    [
        vec![column.clone()],
        vec![row.clone()],
        // F1 has the default format in a formatted column and row.
        vec![
            column,
            row,
            ("F1:F1048576", StyleChange::Bold(true)),
            ("F1", StyleChange::Bold(false)),
            ("F1", StyleChange::Italic(false)),
        ],
    ]
}

fn assert_formats_come_back(cells: &[(&str, &str)], paste: impl Fn(&mut Workbook)) {
    for formats in column_row_and_cell_formats() {
        for _ in 0..ORDERS {
            assert_undone_in(formatted(cells, &formats), &paste);
        }
    }
}

const SPILL_TO_COPY: (&str, &str) = ("H6", "=SEQUENCE(1,3)");
const SPILL_IN_PLACE: (&str, &str) = ("D1", "=SEQUENCE(1,3)");

#[test]
fn a_spill_pasted_whole_over_a_spill_gives_the_formats_back() {
    assert_formats_come_back(&[SPILL_IN_PLACE, SPILL_TO_COPY], |book| {
        paste(book, &plain("H6:J6", "D1"));
    });
}

#[test]
fn a_spill_pasted_whole_over_blanks_gives_the_formats_back() {
    assert_formats_come_back(&[SPILL_TO_COPY], |book| {
        paste(book, &plain("H6:J6", "D1"));
    });
}

#[test]
fn a_spill_pasted_twice_over_a_spill_gives_the_formats_back() {
    assert_formats_come_back(&[SPILL_IN_PLACE, SPILL_TO_COPY], |book| {
        paste(book, &plain("H6:J6", "D1:F2"));
    });
}

#[test]
fn a_spill_pasted_transposed_over_a_spill_gives_the_formats_back() {
    let transposed = Paste {
        orientation: Orientation::Transposed,
        ..plain("H6:H8", "D1")
    };
    let cells = [SPILL_IN_PLACE, ("H6", "=SEQUENCE(1,3)"), ("H7", "4")];
    assert_formats_come_back(&cells, |book| paste(book, &transposed));
}

#[test]
fn a_cut_spill_pasted_over_a_spill_gives_the_formats_back() {
    assert_formats_come_back(&[SPILL_IN_PLACE, SPILL_TO_COPY], |book| {
        let copied = book.copy(SHEET, range("H6:J6")).unwrap();
        book.paste(SHEET, at("D1"), &copied, true).unwrap();
    });
}

// Whether each area holds a spill or not, the texts of the cells are entered one by one or as
// one shared formula, and undo has to give the same back.
const TYPED_OVER: [&[&str]; 5] = [
    &["E1:E3"],
    &["D1:F2"],
    // Emptied by the first area, which takes what the size of the spill is read from.
    &["K1:K2", "D2:F2", "E1:F1"],
    &["K1:K2", "E1:F6"],
    &["E1:E3", "D1:D4"],
];

fn type_over(book: &mut Workbook, areas: &[&str]) {
    book.as_one_undo_step(|book| {
        areas
            .iter()
            .try_for_each(|area| book.fill_with(SHEET, at("A1"), "=$A6*0+1", range(area)))
    })
    .unwrap();
}

#[test]
fn a_formula_typed_over_a_spill_gives_the_spill_and_the_formats_back() {
    let cells = [("K1", "3"), ("D1", "=SEQUENCE(1,MAX(1,MIN(3,K1)))")];
    for areas in TYPED_OVER {
        for formats in column_row_and_cell_formats() {
            assert_undone_in(formatted(&cells, &formats), |book| type_over(book, areas));
        }
    }
}

#[test]
fn a_formula_filled_over_a_spill_gives_the_spill_and_the_formats_back() {
    let cells = [
        ("K1", "3"),
        ("D3", "=SEQUENCE(1,MAX(1,MIN(3,K1)))"),
        ("E1", "=$A6*0+1"),
        ("D6", "=$A6*0+1"),
    ];
    for formats in column_row_and_cell_formats() {
        let filled = || formatted(&cells, &formats);
        assert_undone_in(filled(), |book| {
            book.fill(SHEET, range("E1:E5"), true).unwrap();
        });
        assert_undone_in(filled(), |book| {
            book.fill(SHEET, range("D6:F6"), false).unwrap();
        });
        assert_undone_in(filled(), |book| paste(book, &plain("D6", "E2:F5")));
    }
}

// D2 and E1 both want E2, and D2 has it because it was typed first.
const TWO_SPILLS_FOR_E2: [(&str, &str); 2] = [("D2", "=SEQUENCE(1,3)"), ("E1", "=SEQUENCE(3)")];

#[test]
fn the_spill_that_had_a_cell_has_it_again_after_undo() {
    let [first, second] = TWO_SPILLS_FOR_E2;
    let cells = [first, second, ("H6", "1"), ("J6", "3")];
    for _ in 0..ORDERS {
        assert_undone(&cells, &plain("H6:J6", "D2"));
    }
}

#[test]
fn the_spill_that_had_a_cell_has_it_again_after_undoing_a_repeated_paste() {
    let [first, second] = TWO_SPILLS_FOR_E2;
    assert_undone(&[first, second, ("H6", "7")], &plain("H6", "E1:E2"));
}

// D1 was blocked before the paste and is blocked after undoing it, so evaluating it does not
// clear what the pasted formula left in E1.
#[test]
fn a_blocked_spill_shows_no_value_of_the_formula_pasted_over_it() {
    let cells = [
        ("F1", "9"),
        ("D1", "=SEQUENCE(1,3)"),
        ("D6", "=SEQUENCE(1,2)"),
        ("A9", "=E1*10"),
    ];
    assert_undone(&cells, &plain("D6", "D1:E1"));
}

const SIDE: u32 = 6;

// What each formula of `content` would fill, as rows and columns.
fn size_of(text: &str) -> (u32, u32) {
    match text {
        "=SEQUENCE(1,2)" => (1, 2),
        "=SEQUENCE(1,3)" => (1, 3),
        "=SEQUENCE(2)" => (2, 1),
        "=SEQUENCE(3)" => (3, 1),
        "=SEQUENCE(2,2)" => (2, 2),
        _ => (1, 1),
    }
}

// Whether two formulas want to spill over the same cell. Which of them has it depends on the
// order they were typed in, which undo does not keep when the paste changes only one of them.
fn two_spills_want_a_cell(cells: &[(CellPos, &str)]) -> bool {
    let last: HashMap<CellPos, &str> = cells.iter().copied().collect();
    let mut wanted = HashSet::new();
    last.into_iter().any(|(anchor, text)| {
        let (rows, columns) = size_of(text);
        (0..rows)
            .flat_map(|down| (0..columns).map(move |across| (down, across)))
            .filter(|offset| *offset != (0, 0))
            .any(|(down, across)| {
                !wanted.insert((
                    anchor.row.get() + down,
                    u32::from(anchor.col.get()) + across,
                ))
            })
    })
}

// Whole columns, whole rows and single cells, each turned on or off.
fn formats() -> impl Strategy<Value = Vec<(Range, StyleChange)>> {
    let format = (0..3u8, 0..SIDE + 2, 0..SIDE + 2, any::<bool>());
    let format = format.prop_map(|(kind, row, column, on)| match kind {
        0 => (
            Range::new(
                cell_at(0, column),
                CellPos::new(RowIdx::LAST, cell_at(0, column).col),
            ),
            StyleChange::Bold(on),
        ),
        1 => (
            Range::new(
                cell_at(row, 0),
                CellPos::new(cell_at(row, 0).row, ColIdx::LAST),
            ),
            StyleChange::Italic(on),
        ),
        _ => (
            Range::single(cell_at(row, column)),
            if on {
                StyleChange::Strike(true)
            } else {
                StyleChange::Bold(false)
            },
        ),
    });
    prop::collection::vec(format, 0..5)
}

fn cell_at(row: u32, column: u32) -> CellPos {
    CellPos::new(
        RowIdx::clamped(i64::from(row)),
        ColIdx::clamped(i64::from(column)),
    )
}

fn content() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "=SEQUENCE(1,2)",
        "=SEQUENCE(1,3)",
        "=SEQUENCE(2)",
        "=SEQUENCE(3)",
        "=SEQUENCE(2,2)",
        "=SEQUENCE(1,1)",
        "=1+1",
        "7",
        "8.5",
        "text",
    ])
}

fn typed() -> impl Strategy<Value = Vec<(CellPos, &'static str)>> {
    let cell = (0..SIDE, 0..SIDE).prop_map(|(row, column)| cell_at(row, column));
    prop::collection::vec((cell, content()), 1..6)
}

// From the place of one of the typed cells, so something is always copied.
fn random_paste() -> impl Strategy<Value = (prop::sample::Index, [u32; 6], [bool; 3])> {
    let sizes = prop_oneof![2 => Just([1, 1]), 1 => [1..4u32, 1..4u32]];
    let place = (sizes, [0..SIDE, 0..SIDE], [1..5u32, 1..5u32]);
    (any::<prop::sample::Index>(), place, any::<[bool; 3]>()).prop_map(
        |(source, ([height, width], [row, column], [rows, columns]), choices)| {
            (source, [height, width, row, column, rows, columns], choices)
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1024, ..ProptestConfig::default() })]

    #[test]
    fn any_paste_among_spills_is_undone(
        formats in formats(),
        cells in typed(),
        (source, [height, width, row, column, rows, columns], choices) in random_paste(),
    ) {
        prop_assume!(!two_spills_want_a_cell(&cells));
        let mut book = Workbook::new_empty().unwrap();
        for (area, change) in &formats {
            book.apply_style(SHEET, *area, change.clone()).unwrap();
        }
        for (cell, text) in &cells {
            book.set_input(SHEET, *cell, text).unwrap();
        }
        let (before, end) = (shown(&book), book.used_end(SHEET));
        let from = source.get(&cells).0;
        let [formulas, transposed, skip] = choices;
        let wanted = Paste {
            from: Range::new(
                from,
                cell_at(from.row.get() + height - 1, u32::from(from.col.get()) + width - 1),
            ),
            to: Range::new(
                cell_at(row, column),
                cell_at(row + rows - 1, column + columns - 1),
            ),
            content: if formulas { PasteContent::Formulas } else { PasteContent::All },
            orientation: if transposed { Orientation::Transposed } else { Orientation::AsCopied },
            blanks: if skip { Blanks::Skip } else { Blanks::Paste },
        };
        let depth = book.undo_depth();
        if try_paste(&mut book, &wanted).is_err() {
            prop_assert_eq!(shown(&book), before);
            prop_assert_eq!(book.used_end(SHEET), end);
            prop_assert_eq!(book.undo_depth(), depth);
            return Ok(());
        }
        // Skipping blanks can leave nothing to write, and so nothing to undo.
        prop_assume!(book.undo_depth() == depth + 1);
        for again in [false, true] {
            if again {
                book.redo().unwrap();
            }
            book.undo().unwrap();
            prop_assert_eq!(&shown(&book), &before, "again: {}", again);
            // An empty cell formatted like its line is no cell any more once a spill has come and
            // gone over it, so with formats the used range may end earlier, never later.
            let used = book.used_end(SHEET);
            if formats.is_empty() {
                prop_assert_eq!(used, end, "again: {}", again);
            }
            prop_assert!(used.row <= end.row && used.col <= end.col, "{:?}, not {:?}", used, end);
        }
    }
}

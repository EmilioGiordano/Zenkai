// Ctrl+R and the fill handle over many rows, against filling each line on its own and, where its
// cells hold formulas, entering the copy of each cell as a text with the format of its source.
#![allow(clippy::unwrap_used)]

use std::cell::Cell;
use std::io::{Cursor, Read};

use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use zenkai_types::{CellPos, Range, StyleChange};

use crate::auto_filter::rows_around;
use crate::error::EngineError;
use crate::fill::{FillDirection, FillMode};
use crate::range_set::RangeSet;
use crate::shared_copies::FilledFormat;
use crate::shared_copies_property::{
    Compared, SHEET, Setup, State, assert_evaluated_whole, cell, cells_of, entered, formula,
    has_cycle_with_an_array, pos, prepared, sets_a_format, setup, shown, used_ends, value,
};
use crate::workbook::{Engine, Workbook, area, col_i32, rejected, row_i32};

#[derive(Clone, Debug)]
enum Fill {
    // Ctrl+R over the range.
    Right(Range),
    Handle {
        source: Range,
        target: Range,
        mode: FillMode,
    },
}

#[derive(Clone, Debug)]
enum Contents {
    // One text typed over all the cells with Ctrl+Enter.
    Typed(String),
    // One after the other, again and again.
    Each(Vec<String>),
}

fn range_from(at: CellPos, rows: i64, cols: i64) -> Range {
    Range::new(
        at,
        CellPos::new(at.row.offset(rows - 1), at.col.offset(cols - 1)),
    )
}

fn grown(source: Range, direction: FillDirection, cells: i64) -> Range {
    let Range { start, end } = source;
    match direction {
        FillDirection::Down => Range::new(start, CellPos::new(end.row.offset(cells), end.col)),
        FillDirection::Up => Range::new(CellPos::new(start.row.offset(-cells), start.col), end),
        FillDirection::Right => Range::new(start, CellPos::new(end.row, end.col.offset(cells))),
        FillDirection::Left => Range::new(CellPos::new(start.row, start.col.offset(-cells)), end),
    }
}

fn handle() -> impl Strategy<Value = Fill> {
    let mode = || {
        prop::sample::select(vec![
            FillMode::Auto,
            FillMode::Auto,
            FillMode::Copy,
            FillMode::Series,
        ])
    };
    let sideways = prop::sample::select(vec![
        FillDirection::Right,
        FillDirection::Right,
        FillDirection::Left,
    ]);
    let along = prop::sample::select(vec![
        FillDirection::Down,
        FillDirection::Down,
        FillDirection::Up,
    ]);
    prop_oneof![
        (cell(), 1..8i64, 1..3i64, sideways, 1..4i64, mode()),
        (cell(), 1..5i64, 1..3i64, along, 1..9i64, mode()),
    ]
    .prop_map(|(at, rows, cols, direction, cells, mode)| {
        let source = range_from(at, rows, cols);
        Fill::Handle {
            source,
            target: grown(source, direction, cells),
            mode,
        }
    })
}

fn fill() -> impl Strategy<Value = Fill> {
    prop_oneof![
        1 => (cell(), 1..8i64, 1..4i64)
            .prop_map(|(at, rows, cols)| Fill::Right(range_from(at, rows, cols))),
        3 => handle(),
    ]
}

fn named_formula() -> impl Strategy<Value = String> {
    prop_oneof![
        6 => formula(),
        1 => cell().prop_map(|at| format!("=Rate*{at}")),
    ]
}

fn contents() -> impl Strategy<Value = Contents> {
    let other = prop::sample::select(vec!["", "1", "2", "3.5", "Item 1", "2024-01-15", "$10"])
        .prop_map(str::to_string);
    prop_oneof![
        3 => named_formula().prop_map(Contents::Typed),
        3 => prop::collection::vec(named_formula(), 2..5).prop_map(Contents::Each),
        2 => prop::collection::vec(prop_oneof![named_formula(), value(), other], 1..4)
            .prop_map(Contents::Each),
    ]
}

impl Fill {
    // The cells copied, or `None` at the edge of the sheet.
    fn source(&self) -> Option<Range> {
        match self {
            Fill::Right(cells) if cells.cols() == 1 => {
                let col = cells.start.col.get().checked_sub(1)?;
                let at = pos(i64::from(cells.start.row.get()), i64::from(col));
                Some(range_from(at, i64::from(cells.rows()), 1))
            }
            Fill::Right(cells) => Some(range_from(cells.start, i64::from(cells.rows()), 1)),
            Fill::Handle { source, .. } => Some(*source),
        }
    }

    // The source and the cells written of each line: a column for a fill up or down, else a row.
    fn lines(&self) -> Vec<(Range, Range)> {
        let Some(source) = self.source() else {
            return Vec::new();
        };
        let (rest, by_columns) = match self {
            Fill::Right(cells) if cells.cols() == 1 => (*cells, false),
            Fill::Right(cells) => (FillDirection::Right.past(source, *cells), false),
            Fill::Handle { target, .. } => match FillDirection::between(source, *target) {
                Some(direction) => (direction.past(source, *target), direction.fills_columns()),
                None => return Vec::new(),
            },
        };
        let (rows, cols) = (i64::from(source.rows()), i64::from(source.cols()));
        if by_columns {
            (0..cols)
                .map(|index| {
                    let of = |area: Range| {
                        let at = CellPos::new(area.start.row, area.start.col.offset(index));
                        range_from(at, i64::from(area.rows()), 1)
                    };
                    (of(source), of(rest))
                })
                .collect()
        } else {
            (0..rows)
                .map(|index| {
                    let of = |area: Range| {
                        let at = CellPos::new(area.start.row.offset(index), area.start.col);
                        range_from(at, 1, i64::from(area.cols()))
                    };
                    (of(source), of(rest))
                })
                .collect()
        }
    }

    fn write(&self, book: &mut Workbook) -> Result<(), EngineError> {
        match self {
            Fill::Right(cells) => book.fill(SHEET, *cells, false),
            Fill::Handle {
                source,
                target,
                mode,
            } => book.extend(SHEET, *source, *target, *mode),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnteredUnder {
    General,
    // A formula is entered as its text in a cell with the Text format.
    OwnFormat,
}

fn repeated(source: Range, at: CellPos) -> CellPos {
    let step = |to: i64, first: i64, length: i64| (to - first).rem_euclid(length);
    let down = step(
        i64::from(at.row.get()),
        i64::from(source.start.row.get()),
        i64::from(source.rows()),
    );
    let across = step(
        i64::from(at.col.get()),
        i64::from(source.start.col.get()),
        i64::from(source.cols()),
    );
    CellPos::new(
        source.start.row.offset(down),
        source.start.col.offset(across),
    )
}

fn is_formula(book: &Workbook, at: CellPos) -> bool {
    let sheet = &book.model.get_model().workbook.worksheets[0];
    sheet
        .cell(row_i32(at.row), col_i32(at.col))
        .is_some_and(|cell| cell.get_formula().is_some())
}

fn copy_each(
    book: &mut Workbook,
    source: Range,
    line: Range,
    under: EnteredUnder,
) -> Result<(), EngineError> {
    let skipped = book.skipped_rows(SHEET, line)?;
    let pieces: Vec<Range> = rows_around(line, &skipped)
        .into_iter()
        .map(|(first, last)| {
            Range::new(
                CellPos::new(first, line.start.col),
                CellPos::new(last, line.end.col),
            )
        })
        .collect();
    book.forget_ignores(SHEET, &RangeSet::of(pieces.iter().copied()));
    let written = book.in_fill_group(SHEET, line, |book| {
        for piece in pieces {
            let style_at = |book: &Workbook, at: CellPos| {
                let from = repeated(source, at);
                let model = book.model.get_model();
                model
                    .get_cell_style_index(0, row_i32(from.row), col_i32(from.col))
                    .unwrap()
            };
            let mut rows = vec![Vec::new(); piece.rows() as usize];
            let mut styles = Vec::new();
            for at in cells_of(piece) {
                let from = repeated(source, at);
                let text = book
                    .model
                    .get_model()
                    .extend_to(
                        0,
                        row_i32(from.row),
                        col_i32(from.col),
                        row_i32(at.row),
                        col_i32(at.col),
                    )
                    .map_err(rejected)?;
                rows[(at.row.get() - piece.start.row.get()) as usize].push(text);
                styles.push((at, style_at(book, at)));
            }
            if under == EnteredUnder::General {
                book.give_styles(SHEET, piece, &[piece], |_| 0)?;
            }
            book.set_inputs(SHEET, piece.start, &rows)?;
            for (at, style) in styles {
                let at = Range::single(at);
                book.give_styles(SHEET, at, &[at], |_| style)?;
            }
        }
        Ok(())
    });
    book.settled(written)
}

enum Way {
    Each(EnteredUnder),
    AsOneLine,
}

// Settled for every line before the first is written, as the command does.
fn way_of(book: &Workbook, fill: &Fill, source: Range, line: Range) -> Way {
    if !cells_of(source).all(|at| is_formula(book, at)) {
        return Way::AsOneLine;
    }
    if matches!(fill, Fill::Handle { .. }) {
        return Way::Each(EnteredUnder::General);
    }
    let from = (row_i32(source.start.row), col_i32(source.start.col));
    let skipped = book.skipped_rows(SHEET, line).unwrap();
    let is_shared = skipped.is_empty()
        && book
            .model
            .can_fill_formula(from, &area(SHEET, line))
            .unwrap();
    Way::Each(match is_shared {
        true => EnteredUnder::General,
        false => EnteredUnder::OwnFormat,
    })
}

fn hull(one: Range, other: Range) -> Range {
    Range::new(
        CellPos::new(
            one.start.row.min(other.start.row),
            one.start.col.min(other.start.col),
        ),
        CellPos::new(
            one.end.row.max(other.end.row),
            one.end.col.max(other.end.col),
        ),
    )
}

fn write_each_line(book: &mut Workbook, fill: &Fill) -> Result<(), EngineError> {
    let lines: Vec<(Range, Range, Way)> = fill
        .lines()
        .into_iter()
        .map(|(source, line)| (source, line, way_of(book, fill, source, line)))
        .collect();
    book.model
        .edit_keeping_cells(|model| model.pause_evaluation());
    let written = lines
        .into_iter()
        .try_for_each(|(source, line, way)| match (way, fill) {
            (Way::Each(under), _) => copy_each(book, source, line, under),
            (Way::AsOneLine, Fill::Right(_)) => book.fill(SHEET, hull(source, line), false),
            (Way::AsOneLine, Fill::Handle { mode, .. }) => {
                book.extend(SHEET, source, hull(source, line), *mode)
            }
        });
    book.model.edit_keeping_cells(|model| {
        model.resume_evaluation();
        model.evaluate();
    });
    written
}

// Every formula of the saved sheet with its cell, as the file writes it: shared, and with whom.
fn saved_formulas(book: &Workbook) -> Vec<String> {
    let mut package = zip::ZipArchive::new(Cursor::new(book.to_xlsx().unwrap())).unwrap();
    let mut xml = String::new();
    package
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml.split("<c r=\"")
        .skip(1)
        .filter_map(|cell| {
            let start = cell.find("<f>").or_else(|| cell.find("<f "))?;
            let at = cell.split('"').next()?;
            let formula = cell[start + 1..].split('<').next()?;
            Some(format!("{at} {formula}"))
        })
        .collect()
}

// What is selected, the first of the lines shown, is left out.
fn assert_alike(
    once: &Workbook,
    each: &Workbook,
    compared: &Compared,
) -> Result<(), TestCaseError> {
    prop_assert_eq!(entered(once), entered(each));
    let is_whole = !has_cycle_with_an_array(once) && !has_cycle_with_an_array(each);
    compared.add(is_whole);
    if is_whole {
        prop_assert_eq!(&shown(once)[1..], &shown(each)[1..]);
        prop_assert_eq!(used_ends(once), used_ends(each));
        prop_assert_eq!(saved_formulas(once), saved_formulas(each));
    }
    Ok(())
}

// A Ctrl+Shift+Enter array: its first cell, width and height.
type Array = (CellPos, i32, i32);

fn book_of(setups: &[Setup], array: Option<Array>) -> Workbook {
    let mut book = prepared(setups);
    book.model
        .new_defined_name("Rate", None, "Sheet1!$A$1")
        .unwrap();
    if let Some((at, width, height)) = array {
        // Refused over a part of another, as in every book.
        let _refused = book.model.set_user_array_formula(
            0,
            row_i32(at.row),
            col_i32(at.col),
            width,
            height,
            "=7+1",
        );
    }
    book
}

fn give_contents(book: &mut Workbook, source: Range, contents: &Contents) {
    // Refused over an array, as in every book.
    match contents {
        Contents::Typed(text) => {
            let _refused = book.fill_with(SHEET, source.start, text, source);
        }
        Contents::Each(texts) => {
            for (at, text) in cells_of(source).zip(texts.iter().cycle()) {
                let _refused = book.set_input(SHEET, at, text);
            }
        }
    }
}

#[derive(Default)]
struct Counts {
    of_formulas: Cell<u32>,
    each: Compared,
    evaluated: Compared,
    undone: Compared,
    redone: Compared,
}

fn check(
    setups: &[Setup],
    array: Option<Array>,
    fills: &[(Fill, Contents)],
    counts: &Counts,
) -> Result<(), TestCaseError> {
    let has_formats = setups.iter().any(sets_a_format);
    let (mut once, mut each) = (book_of(setups, array), book_of(setups, array));
    for (fill, contents) in fills {
        let Some(source) = fill.source() else {
            continue;
        };
        give_contents(&mut once, source, contents);
        give_contents(&mut each, source, contents);
        let many = fill.lines().len() > 1 || source.rows() > 1;
        if many && cells_of(source).all(|at| is_formula(&once, at)) {
            counts.of_formulas.set(counts.of_formulas.get() + 1);
        }
        let (before, depth) = (State::of(&once), once.undo_depth());
        let written = fill.write(&mut once);
        let expected = write_each_line(&mut each, fill);
        prop_assert_eq!(written.is_ok(), expected.is_ok(), "{:?}", written);
        if written.is_err() {
            // The handle refuses before it writes. Ctrl+R keeps the lines before the refused one,
            // and the two ways have given other formats by then.
            if matches!(fill, Fill::Handle { .. }) {
                prop_assert_eq!(once.undo_depth(), depth);
                before.assert_is_back(&once, false, &counts.undone)?;
            }
            return Ok(());
        }
        assert_alike(&once, &each, &counts.each)?;
        assert_evaluated_whole(&once, &counts.evaluated)?;
        if once.undo_depth() == depth {
            continue;
        }
        prop_assert_eq!(once.undo_depth(), depth + 1);
        let after = State::of(&once);
        once.undo().unwrap();
        before.assert_is_back(&once, has_formats, &counts.undone)?;
        once.redo().unwrap();
        after.assert_is_back(&once, false, &counts.redone)?;
        assert_alike(&once, &each, &counts.each)?;
    }
    Ok(())
}

#[test]
fn a_fill_of_many_rows_leaves_what_filling_each_line_does() {
    let cases = 384;
    let counts = Counts::default();
    let config = Config {
        cases,
        source_file: Some(file!()),
        ..Config::default()
    };
    TestRunner::new(config)
        .run(
            &(
                prop::collection::vec(setup(), 4..24),
                prop_oneof![4 => Just(None), 1 => (cell(), 1..3, 1..3).prop_map(Some)],
                prop::collection::vec((fill(), contents()), 1..4),
            ),
            |(setups, array, fills)| check(&setups, array, &fills, &counts),
        )
        .unwrap();
    let of_formulas = counts.of_formulas.get();
    assert!(of_formulas > cases / 2, "only {of_formulas} of formulas");
    for (what, compared) in [
        ("written", &counts.each),
        ("evaluated", &counts.evaluated),
        ("undone", &counts.undone),
        ("redone", &counts.redone),
    ] {
        let (whole, left_out) = (compared.whole.get(), compared.left_out.get());
        assert!(
            whole > cases / 2 && whole > 2 * left_out,
            "{what}: {whole} compared, {left_out} left out"
        );
    }
}

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

const FILLED_ROWS: usize = 2000;

// A1:A2000 of the first of two sheets hold 1 to 2000.
fn numbered() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    let rows: Vec<Vec<String>> = (1..=FILLED_ROWS).map(|row| vec![row.to_string()]).collect();
    book.set_inputs(SHEET, at("A1"), &rows).unwrap();
    book
}

// One step, undone and done again, far under what a text or an entry for each row takes.
#[track_caller]
fn assert_fills_as_one(book: &mut Workbook, fill: &Fill, cells: &[(&str, &str, &str)]) {
    let found = |book: &Workbook| -> Vec<(String, String)> {
        cells
            .iter()
            .map(|(a1, _, _)| {
                let text = book.cell(SHEET, at(a1)).text;
                (book.input(SHEET, at(a1)), text)
            })
            .collect()
    };
    let expected: Vec<(String, String)> = cells
        .iter()
        .map(|(_, input, text)| (input.to_string(), text.to_string()))
        .collect();
    let empty = vec![(String::new(), String::new()); cells.len()];
    let (depth, bytes) = (book.undo_depth(), book.undo_history_bytes());
    fill.write(book).unwrap();
    assert_eq!(found(book), expected);
    let step = book.undo_history_bytes() - bytes;
    assert!(step < 8 * FILLED_ROWS, "{step} bytes");
    assert_eq!(book.undo_depth(), depth + 1);
    book.undo().unwrap();
    assert_eq!(found(book), empty);
    book.redo().unwrap();
    assert_eq!(found(book), expected);
}

#[test]
fn rows_filled_sideways_with_one_formula_are_kept_as_one_area() {
    let handle = Fill::Handle {
        source: range("B1:B2000"),
        target: range("B1:D2000"),
        mode: FillMode::Auto,
    };
    for fill in [Fill::Right(range("B1:D2000")), handle] {
        let mut book = numbered();
        book.fill_with(SHEET, at("B1"), "=A1*2", range("B1:B2000"))
            .unwrap();
        let cells = [
            ("C1", "=B1*2", "4"),
            ("D1", "=C1*2", "8"),
            ("C1000", "=B1000*2", "4000"),
            ("D2000", "=C2000*2", "16000"),
        ];
        assert_fills_as_one(&mut book, &fill, &cells);
        book.set_input(SHEET, at("A2000"), "1").unwrap();
        assert_eq!(book.cell(SHEET, at("D2000")).text, "8");
    }
}

// Row 1000 has a formula of its own and row 1500 a format: each parts the rows around it.
#[test]
fn a_row_with_another_formula_or_format_parts_the_rows_filled_sideways() {
    let mut book = numbered();
    book.fill_with(SHEET, at("B1"), "=A1*2", range("B1:B2000"))
        .unwrap();
    book.set_input(SHEET, at("B1000"), "=A1000*3").unwrap();
    book.apply_style(SHEET, range("B1500"), StyleChange::Bold(true))
        .unwrap();
    let cells = [
        ("C999", "=B999*2", "3996"),
        ("C1000", "=B1000*3", "9000"),
        ("C1001", "=B1001*2", "4004"),
        ("C1500", "=B1500*2", "6000"),
    ];
    assert_fills_as_one(&mut book, &Fill::Right(range("B1:C2000")), &cells);
    for (a1, bold) in [("C1499", false), ("C1500", true), ("C1501", false)] {
        assert_eq!(book.cell(SHEET, at(a1)).style.bold, bold, "{a1}");
    }
}

#[test]
fn formulas_repeated_down_from_several_rows_are_kept_as_one() {
    let mut book = numbered();
    for (a1, text) in [("B1", "=A1*2"), ("B2", "=SUM(A$1:A2)"), ("B3", "=$A$5+A3")] {
        book.set_input(SHEET, at(a1), text).unwrap();
    }
    book.apply_style(SHEET, range("B2"), StyleChange::Bold(true))
        .unwrap();
    let fill = Fill::Handle {
        source: range("B1:B3"),
        target: range("B1:B2000"),
        mode: FillMode::Auto,
    };
    let cells = [
        ("B4", "=A4*2", "8"),
        ("B5", "=SUM(A$1:A5)", "15"),
        ("B6", "=$A$5+A6", "11"),
        ("B1999", "=A1999*2", "3998"),
        ("B2000", "=SUM(A$1:A2000)", "2001000"),
    ];
    assert_fills_as_one(&mut book, &fill, &cells);
    for (a1, bold) in [("B1999", false), ("B2000", true)] {
        assert_eq!(book.cell(SHEET, at(a1)).style.bold, bold, "{a1}");
    }
    book.set_input(SHEET, at("A5"), "0").unwrap();
    assert_eq!(book.cell(SHEET, at("B6")).text, "6");
    assert_eq!(book.cell(SHEET, at("B2000")).text, "2000995");
}

#[test]
fn formulas_repeated_up_keep_their_places_in_the_block() {
    let mut book = numbered();
    for (a1, text) in [("B1999", "=A1999*2"), ("B2000", "=A2000+1")] {
        book.set_input(SHEET, at(a1), text).unwrap();
    }
    let fill = Fill::Handle {
        source: range("B1999:B2000"),
        target: range("B2:B2000"),
        mode: FillMode::Auto,
    };
    let cells = [
        ("B1998", "=A1998+1", "1999"),
        ("B1997", "=A1997*2", "3994"),
        ("B3", "=A3*2", "6"),
        ("B2", "=A2+1", "3"),
    ];
    assert_fills_as_one(&mut book, &fill, &cells);
}

// Rows 6, 7 and 10 are filtered out, and the cells of B in them hold a text.
fn filtered() -> Workbook {
    let mut setups: Vec<Setup> = (1..=ROWS_FILTERED)
        .flat_map(|row| {
            let shown = if matches!(row, 6 | 7 | 10) { "y" } else { "x" };
            [
                Setup::Set(SHEET, at(&format!("A{row}")), row.to_string()),
                Setup::Set(SHEET, at(&format!("F{row}")), shown.to_string()),
            ]
        })
        .collect();
    for row in [6, 7, 10] {
        let kept = "kept".to_string();
        setups.push(Setup::Set(SHEET, at(&format!("B{row}")), kept));
    }
    setups.push(Setup::Filter(at("F1").col));
    let book = book_of(&setups, None);
    let skipped = book.skipped_rows(SHEET, range("B1:B12")).unwrap();
    let mut skipped: Vec<u32> = skipped.into_iter().collect();
    skipped.sort_unstable();
    assert_eq!(skipped, [5, 6, 9]);
    book
}

const ROWS_FILTERED: u32 = 12;

// The rows a filter hides keep their cells, and count in the pattern.
#[test]
fn a_block_dragged_across_filtered_rows_keeps_its_places_and_their_cells() {
    let down = (
        ["B4", "B5"],
        "B4:B12",
        [
            ("B6", "kept"),
            ("B7", "kept"),
            ("B8", "=A8*2"),
            ("B9", "=A9+1"),
            ("B10", "kept"),
            ("B11", "=A11+1"),
            ("B12", "=A12*2"),
            ("B2", ""),
        ],
    );
    let up = (
        ["B11", "B12"],
        "B2:B12",
        [
            ("B10", "kept"),
            ("B9", "=A9*2"),
            ("B8", "=A8+1"),
            ("B7", "kept"),
            ("B6", "kept"),
            ("B5", "=A5*2"),
            ("B3", "=A3*2"),
            ("B2", "=A2+1"),
        ],
    );
    for ([first, second], target, cells) in [down, up] {
        let fill = Fill::Handle {
            source: Range::new(at(first), at(second)),
            target: range(target),
            mode: FillMode::Auto,
        };
        let filled = || {
            let mut book = filtered();
            for (a1, formula) in [(first, "*2"), (second, "+1")] {
                let row = a1.trim_start_matches('B');
                book.set_input(SHEET, at(a1), &format!("=A{row}{formula}"))
                    .unwrap();
            }
            book
        };
        let (mut once, mut each) = (filled(), filled());
        let (before, depth) = (State::of(&once), once.undo_depth());
        fill.write(&mut once).unwrap();
        for (a1, input) in cells {
            assert_eq!(once.input(SHEET, at(a1)), input, "{a1} of {target}");
        }
        write_each_line(&mut each, &fill).unwrap();
        let compared = Compared::default();
        assert_alike(&once, &each, &compared).unwrap();
        assert_evaluated_whole(&once, &compared).unwrap();
        assert_eq!(once.undo_depth(), depth + 1);
        let after = State::of(&once);
        once.undo().unwrap();
        before.assert_is_back(&once, false, &compared).unwrap();
        once.redo().unwrap();
        after.assert_is_back(&once, false, &compared).unwrap();
        assert_eq!(compared.left_out.get(), 0);
    }
}

// Row 4 would write over the first cell of an array. The rows before it stay filled, as one
// step, as when each was filled on its own.
#[test]
fn a_fill_sideways_refused_after_joined_rows_leaves_what_filling_each_row_does() {
    let book = || {
        let mut book = numbered();
        book.fill_with(SHEET, at("B1"), "=A1*2", range("B1:B6"))
            .unwrap();
        book.model
            .set_user_array_formula(0, 4, 4, 1, 2, "=7+1")
            .unwrap();
        book
    };
    let (mut once, mut each) = (book(), book());
    let (before, depth) = (State::of(&once), once.undo_depth());
    let refused = once.fill(SHEET, range("B1:D6"), false);
    assert!(matches!(refused, Err(EngineError::ArrayCellsKept)));

    let written = each.in_fill_group(SHEET, range("C1:D6"), |book| {
        for row in 1..=3 {
            let line = range(&format!("C{row}:D{row}"));
            let source = at(&format!("B{row}"));
            book.fill_shared(SHEET, source, line, FilledFormat::OfSource)?;
        }
        let texts = vec!["=B4*2".to_string(), "=C4*2".to_string()];
        book.set_inputs(SHEET, at("C4"), &[texts])
    });
    let written = each.settled(written);
    assert!(matches!(written, Err(EngineError::ArrayCellsKept)));

    for (a1, input) in [
        ("C1", "=B1*2"),
        ("D3", "=C3*2"),
        ("C4", ""),
        ("C5", ""),
        ("C6", ""),
    ] {
        assert_eq!(once.input(SHEET, at(a1)), input, "{a1}");
    }
    let compared = Compared::default();
    let after = State::of(&once);
    assert_alike(&once, &each, &compared).unwrap();
    for book in [&mut once, &mut each] {
        assert_eq!(book.undo_depth(), depth + 1);
        book.undo().unwrap();
        before.assert_is_back(book, false, &compared).unwrap();
        book.redo().unwrap();
        after.assert_is_back(book, false, &compared).unwrap();
    }
    assert_eq!(compared.left_out.get(), 0);
}

// A cell in the way keeps in the undo step a place for each cell of its row, not of the others.
#[test]
fn a_cell_in_the_way_of_rows_filled_sideways_takes_undo_memory_only_for_its_row() {
    let mut book = numbered();
    book.fill_with(SHEET, at("B1"), "=A1*2", range("B1:B2000"))
        .unwrap();
    for a1 in ["C1000", "E1500"] {
        book.set_input(SHEET, at(a1), "kept").unwrap();
    }
    let (depth, bytes) = (book.undo_depth(), book.undo_history_bytes());
    book.fill(SHEET, range("B1:F2000"), false).unwrap();
    let step = book.undo_history_bytes() - bytes;
    assert!(step < 8 * FILLED_ROWS, "{step} bytes");
    assert_eq!(book.undo_depth(), depth + 1);
    for a1 in ["C999", "C1000", "C1001", "E1500"] {
        assert!(book.input(SHEET, at(a1)).starts_with('='), "{a1}");
    }
    book.undo().unwrap();
    for (a1, input) in [
        ("C999", ""),
        ("C1000", "kept"),
        ("D1000", ""),
        ("E1500", "kept"),
    ] {
        assert_eq!(book.input(SHEET, at(a1)), input, "{a1}");
    }
}

// Entering a text of two lines makes its row taller, and so does a drag that repeats it.
#[test]
fn a_formula_with_a_line_break_dragged_down_in_a_block_makes_its_rows_taller() {
    let setups = [
        Setup::Set(SHEET, at("B5"), "=A5&\"a\nb\"".to_string()),
        Setup::Set(SHEET, at("B6"), "=A6*2".to_string()),
    ];
    let fill = Fill::Handle {
        source: range("B5:B6"),
        target: range("B5:B10"),
        mode: FillMode::Auto,
    };
    let height = |book: &Workbook, row: i32| book.model.get_row_height(0, row).unwrap();
    let mut book = book_of(&setups, None);
    let plain = height(&book, 8);
    fill.write(&mut book).unwrap();
    for (row, is_taller) in [(7, true), (8, false), (9, true), (10, false), (11, false)] {
        assert_eq!(height(&book, row) > plain, is_taller, "row {row}");
    }
    assert_eq!(height(&book, 7), height(&book, 5));
    book.undo().unwrap();
    assert_eq!(height(&book, 7), plain);
    let contents = Contents::Each(vec!["=A5&\"a\nb\"".to_string(), "=A6*2".to_string()]);
    check(&[], None, &[(fill, contents)], &Counts::default()).unwrap();
}

#[test]
fn a_block_dragged_over_a_part_of_an_array_is_refused_and_changes_nothing() {
    let mut book = numbered();
    for (a1, text) in [("B1", "=A1*2"), ("B2", "=A2+1")] {
        book.set_input(SHEET, at(a1), text).unwrap();
    }
    book.model
        .set_user_array_formula(0, 9, 2, 1, 3, "=A1:A3*2")
        .unwrap();
    let (before, depth) = (shown(&book), book.undo_depth());
    let refused = book.extend(SHEET, range("B1:B2"), range("B1:B10"), FillMode::Auto);
    assert!(matches!(refused, Err(EngineError::ArrayCellsKept)));
    assert_eq!((shown(&book), book.undo_depth()), (before, depth));

    book.extend(SHEET, range("B1:B2"), range("B1:B12"), FillMode::Auto)
        .unwrap();
    assert_eq!(book.input(SHEET, at("B9")), "=A9*2");
    assert_eq!(book.input(SHEET, at("B10")), "=A10+1");
}

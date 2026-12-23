// A formula shared over a range, against the longer way to the same cells: Ctrl+Enter with a
// text for every cell, and one copied cell pasted on each cell of the target in turn.
#![allow(clippy::unwrap_used)]

use std::cell::Cell;
use std::io::{Cursor, Read, Write};
use std::sync::LazyLock;

use ironcalc::base::UserModel;
use ironcalc::base::cell_store::CellStore;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use zenkai_types::{
    BorderPreset, CellPos, ColIdx, Range, Rgb, RowIdx, SheetId, ShownValues, StyleChange,
};

use crate::conditional_format::{HighlightRule, Preset};
use crate::error::EngineError;
use crate::paste_special::{Blanks, Orientation, PasteContent};
use crate::range_set::RangeSet;
use crate::workbook::{Copied, Engine, Workbook, col_i32, row_i32};

const ROWS: i64 = 12;
const COLS: i64 = 6;
const SHEET: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);
const FORMATS: [&str; 6] = ["$#,##0.00", "0.0%", "d/m/yyyy", "@", "0.00", "General"];

#[derive(Clone, Debug)]
enum Setup {
    Set(SheetId, CellPos, String),
    Bold(Range),
    Fill(Range),
    Borders(Range),
    Format(Range, usize),
    WholeColumn(CellPos, usize),
    WholeRow(CellPos, usize),
    HideRow(CellPos),
    Rule(Range),
    IgnoreNumberText(CellPos),
    // The rows of the column that hold another text than the first are filtered out.
    Filter(ColIdx),
}

#[derive(Clone, Debug)]
enum Written {
    Typed(CellPos, String),
    Pasted(SheetId, CellPos),
}

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn cell() -> impl Strategy<Value = CellPos> {
    (0..ROWS, 0..COLS).prop_map(|(row, col)| pos(row, col))
}

fn cells() -> impl Strategy<Value = Range> {
    prop_oneof![
        2 => (cell(), 1..10i64).prop_map(|(at, rows)| (at, rows, 0)),
        1 => (cell(), 0..4i64, 0..4i64).prop_map(|(at, rows, cols)| (at, rows, cols)),
    ]
    .prop_map(|(at, rows, cols)| {
        Range::new(at, CellPos::new(at.row.offset(rows), at.col.offset(cols)))
    })
}

fn reference() -> impl Strategy<Value = String> {
    (0..ROWS, 0..COLS, any::<bool>(), any::<bool>()).prop_map(|(row, col, fixed_row, fixed_col)| {
        let dollar = |fixed| if fixed { "$" } else { "" };
        let letters = ColIdx::clamped(col).letters();
        format!(
            "{}{letters}{}{}",
            dollar(fixed_col),
            dollar(fixed_row),
            row + 1
        )
    })
}

fn formula() -> impl Strategy<Value = String> {
    (reference(), reference(), 0..15usize).prop_map(|(a, b, kind)| match kind {
        0..=2 => format!("={a}*2"),
        3 => format!("={a}+{b}"),
        4 => format!("+{a}-{b}"),
        5 => format!("=SUM({a}:{b})"),
        6 => format!("=IF({a}>3,{b},\"no\")"),
        7 => format!("=Sheet2!{a}&\"x\""),
        8 => format!("=SUBTOTAL(9,{a}:{b})"),
        // What Ctrl+Enter and a paste may not share: a spill, a missing parenthesis, a name.
        9 => format!("=SEQUENCE({a})"),
        10 => format!("=SUM({a},{b}"),
        11 => format!("=unknown+{a}"),
        12 => "=1+1".to_string(),
        13 => format!("=SUM(ABS({a}:{b}))"),
        _ => format!("=NOW()-NOW()+{a}"),
    })
}

fn value() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => (0..9i32).prop_map(|n| n.to_string()),
        1 => prop::sample::select(vec!["'007", "text", "12%", "2024-01-15", ""])
            .prop_map(str::to_string),
        2 => formula(),
        // Its size follows a cell that may be written.
        1 => reference().prop_map(|at| format!("=SEQUENCE(1,MAX(1,MIN(3,{at})))")),
    ]
}

fn setup() -> impl Strategy<Value = Setup> {
    let sheet = prop::sample::select(vec![SHEET, SHEET, SHEET, OTHER]);
    prop_oneof![
        24 => (sheet, cell(), value()).prop_map(|(sheet, at, text)| Setup::Set(sheet, at, text)),
        2 => cells().prop_map(Setup::Bold),
        2 => cells().prop_map(Setup::Fill),
        2 => cells().prop_map(Setup::Borders),
        4 => (cells(), 0..FORMATS.len()).prop_map(|(cells, code)| Setup::Format(cells, code)),
        1 => (cell(), 0..FORMATS.len()).prop_map(|(at, code)| Setup::WholeColumn(at, code)),
        1 => (cell(), 0..FORMATS.len()).prop_map(|(at, code)| Setup::WholeRow(at, code)),
        1 => cell().prop_map(Setup::HideRow),
        1 => cells().prop_map(Setup::Rule),
        2 => cell().prop_map(Setup::IgnoreNumberText),
        1 => (0..COLS).prop_map(|col| Setup::Filter(ColIdx::clamped(col))),
    ]
}

fn written() -> impl Strategy<Value = Written> {
    prop_oneof![
        (cell(), prop_oneof![6 => formula(), 1 => value()])
            .prop_map(|(from, text)| Written::Typed(from, text)),
        (prop::sample::select(vec![SHEET, SHEET, OTHER]), cell())
            .prop_map(|(sheet, from)| Written::Pasted(sheet, from)),
    ]
}

fn whole_column(at: CellPos) -> Range {
    Range::new(
        CellPos::new(RowIdx::clamped(0), at.col),
        CellPos::new(RowIdx::LAST, at.col),
    )
}

fn whole_row(at: CellPos) -> Range {
    Range::new(
        CellPos::new(at.row, ColIdx::clamped(0)),
        CellPos::new(at.row, ColIdx::LAST),
    )
}

fn prepare(book: &mut Workbook, setup: &Setup) -> Result<(), EngineError> {
    match setup {
        Setup::Set(sheet, at, text) => book.set_input(*sheet, *at, text),
        Setup::Bold(cells) => book.apply_style(SHEET, *cells, StyleChange::Bold(true)),
        Setup::Fill(cells) => {
            book.apply_style(SHEET, *cells, StyleChange::Fill(Some(Rgb(0x1F_4E_79))))
        }
        Setup::Borders(cells) => {
            book.apply_style(SHEET, *cells, StyleChange::Borders(BorderPreset::All))
        }
        Setup::Format(cells, code) => book.set_number_format(SHEET, *cells, FORMATS[*code]),
        Setup::WholeColumn(at, code) => {
            book.set_number_format(SHEET, whole_column(*at), FORMATS[*code])
        }
        Setup::WholeRow(at, code) => book.set_number_format(SHEET, whole_row(*at), FORMATS[*code]),
        Setup::HideRow(at) => book.set_rows_hidden(SHEET, Range::single(*at), true),
        Setup::Rule(cells) => book
            .add_highlight_rule(
                SHEET,
                &[*cells],
                &HighlightRule::GreaterThan("2".to_string()),
                Preset::ALL[0],
                || false,
            )
            .map(|_| ()),
        Setup::IgnoreNumberText(at) => {
            book.set_number_format(SHEET, Range::single(*at), "@")?;
            book.set_input(SHEET, *at, "42")?;
            book.ignore_number_text(SHEET, &[*at], true).map(|_| ())
        }
        Setup::Filter(col) => {
            if book.auto_filter(SHEET).is_some() {
                return Ok(());
            }
            let first = book
                .cell(SHEET, CellPos::new(RowIdx::clamped(1), *col))
                .text;
            book.toggle_auto_filter(SHEET, Range::new(pos(0, 0), pos(ROWS - 1, COLS - 1)))?;
            book.set_column_filter(
                SHEET,
                *col,
                Some(ShownValues {
                    values: vec![first],
                    blanks: false,
                }),
            )
        }
    }
}

// Two sheets, the first with merged cells and a validated range among the ones written.
static TWO_SHEETS: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(book.to_xlsx().unwrap())).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        let name = file.name().to_string();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            let data = "<sheetData></sheetData>";
            let xml = String::from_utf8(bytes).unwrap();
            assert!(xml.contains(data), "{xml}");
            let extra = r#"<mergeCells count="2"><mergeCell ref="B3:C4"/><mergeCell ref="E6:E8"/></mergeCells><dataValidations count="1"><dataValidation type="whole" sqref="A1:D9"><formula1>0</formula1><formula2>5</formula2></dataValidation></dataValidations>"#;
            bytes = xml
                .replacen(data, &format!("{data}{extra}"), 1)
                .into_bytes();
        }
        out.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        out.write_all(&bytes).unwrap();
    }
    out.finish().unwrap().into_inner()
});

fn prepared(setups: &[Setup]) -> Workbook {
    let mut book = Workbook::from_xlsx_bytes(&TWO_SHEETS, "two sheets").unwrap();
    assert_eq!(book.merged(SHEET).len(), 2);
    for setup in setups {
        // One refused, such as an input over a part of an array, is refused in every book.
        let _refused = prepare(&mut book, setup);
    }
    book
}

fn type_each(
    book: &mut Workbook,
    from: CellPos,
    text: &str,
    range: Range,
) -> Result<(), EngineError> {
    let rows = book.extended_inputs(SHEET, from, text, range)?;
    let skipped = book.skipped_rows(SHEET, range)?;
    book.fill_rows(SHEET, range, &rows, &skipped)
}

fn paste_each(book: &mut Workbook, copied: &Copied, range: Range) -> Result<(), EngineError> {
    let pasted = book.as_one_undo_step_or_nothing(|book| {
        book.forget_ignores(SHEET, &RangeSet::of([range]));
        cells_of(range).try_for_each(|at| book.paste(SHEET, at, copied, false))
    });
    book.settled(pasted)
}

fn cells_of(range: Range) -> impl Iterator<Item = CellPos> {
    (0..i64::from(range.rows())).flat_map(move |down| {
        (0..i64::from(range.cols())).map(move |across| {
            CellPos::new(range.start.row.offset(down), range.start.col.offset(across))
        })
    })
}

// Past every cell a write or a spill can reach.
fn seen() -> Range {
    Range::new(pos(0, 0), pos(ROWS + 12, COLS + 6))
}

// Everything the sheets hold and show but the numbers of their styles, which can differ, as
// one of the ways goes through styles no cell keeps. The first line is what is selected.
fn shown(book: &Workbook) -> Vec<String> {
    let views = |sheet: SheetId| {
        let ws = book.model.get_model().workbook.worksheet(sheet.0).unwrap();
        format!("{:?}", ws.views)
    };
    let mut lines = vec![[SHEET, OTHER].map(views).join(" ")];
    for sheet in [SHEET, OTHER] {
        let ws = book.model.get_model().workbook.worksheet(sheet.0).unwrap();
        let mut frame = ws.clone();
        frame.sheet_data = CellStore::default();
        frame.shared_formulas.clear();
        frame.views.clear();
        lines.push(format!("{frame:?} {:?}", book.used_end(sheet)));
        for at in cells_of(seen()) {
            lines.push(format!(
                "{at} {}|{:?}|{:?}|{}|{}",
                book.input(sheet, at),
                book.cell(sheet, at),
                book.shown_style(sheet, at).unwrap(),
                book.number_text_flag(sheet, at),
                book.number_text_ignored(sheet, at),
            ));
        }
    }
    lines
}

fn values(model: &UserModel) -> Vec<String> {
    cells_of(seen())
        .map(|at| {
            model
                .get_formatted_cell_value(SHEET.0, row_i32(at.row), col_i32(at.col))
                .unwrap()
        })
        .collect()
}

fn has_cycle(values: &[String]) -> bool {
    values.iter().any(|value| value.contains("#CIRC!"))
}

fn has_spilling_formula(model: &UserModel) -> bool {
    let model = model.get_model();
    (0u32..).zip(&model.workbook.worksheets).any(|(sheet, ws)| {
        ws.sheet_data
            .iter()
            .any(|(_, _, cell)| model.may_spill(sheet, cell))
    })
}

fn write(book: &mut Workbook, written: &Written, target: Range) -> Result<(), EngineError> {
    match written {
        Written::Typed(from, text) => book.fill_with(SHEET, *from, text, target),
        Written::Pasted(sheet, from) => {
            let copied = book.copy(*sheet, Range::single(*from))?;
            book.paste_special(
                SHEET,
                target,
                &copied,
                PasteContent::All,
                Orientation::AsCopied,
                Blanks::Paste,
            )
        }
    }
}

fn write_each(book: &mut Workbook, written: &Written, target: Range) -> Result<(), EngineError> {
    match written {
        Written::Typed(from, text) => type_each(book, *from, text, target),
        Written::Pasted(sheet, from) => {
            let copied = book.copy(*sheet, Range::single(*from))?;
            paste_each(book, &copied, target)
        }
    }
}

fn shares(book: &mut Workbook, written: &Written, target: Range) -> bool {
    let (from, text) = match written {
        Written::Typed(from, text) => (*from, text.clone()),
        Written::Pasted(sheet, from) => (*from, book.input(*sheet, *from)),
    };
    book.can_share_copies(SHEET, &text, from, target).unwrap()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Steps {
    OfEachWrite,
    // As Ctrl+Enter over several areas: one step, taken back whole when a write is refused.
    OneOpen,
}

fn write_in_step(
    book: &mut Workbook,
    writes: &[(Written, Range)],
    steps: Steps,
    mut write: impl FnMut(&mut Workbook, &Written, Range) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    let mut write_all = |book: &mut Workbook| {
        writes
            .iter()
            .try_for_each(|(written, target)| write(book, written, *target))
    };
    if steps == Steps::OfEachWrite {
        return write_all(book);
    }
    let depth = book.undo_depth();
    let result = book.as_one_undo_step(write_all);
    if result.is_err() {
        book.take_back_past(depth).unwrap();
    }
    result
}

#[test]
fn a_shared_formula_leaves_what_writing_each_cell_does() {
    let (shared, compared, skipped) = (Cell::new(0), Cell::new(0), Cell::new(0));
    let shared_in_open_step = Cell::new(0);
    let cases = 768;
    let config = Config {
        cases,
        source_file: Some(file!()),
        ..Config::default()
    };
    TestRunner::new(config)
        .run(
            &(
                prop::collection::vec(setup(), 8..40),
                // Most pastes should copy a formula, which few of the cells set hold.
                prop::collection::vec(formula(), 3),
                prop::collection::vec((written(), cells()), 1..4),
                prop::sample::select(vec![Steps::OfEachWrite, Steps::OneOpen]),
            ),
            |(mut setups, formulas, writes, steps)| {
                let sources = writes.iter().map(|(written, _)| match written {
                    Written::Typed(..) => None,
                    Written::Pasted(sheet, from) => Some((*sheet, *from)),
                });
                setups.extend(sources.zip(formulas).filter_map(|(source, text)| {
                    source.map(|(sheet, from)| Setup::Set(sheet, from, text))
                }));
                let (mut once, mut each) = (prepared(&setups), prepared(&setups));
                let writes_in_a_step = match steps {
                    Steps::OfEachWrite => 1,
                    Steps::OneOpen => writes.len(),
                };
                for writes in writes.chunks(writes_in_a_step) {
                    let mut all_shared = true;
                    let (before, depth) = (shown(&once), once.undo_depth());
                    prop_assert_eq!(&before, &shown(&each));
                    let result =
                        write_in_step(&mut once, writes, steps, |book, written, target| {
                            let is_shared = shares(book, written, target);
                            all_shared &= is_shared;
                            shared.set(shared.get() + u32::from(is_shared));
                            if steps == Steps::OneOpen {
                                shared_in_open_step
                                    .set(shared_in_open_step.get() + u32::from(is_shared));
                            }
                            write(book, written, target)
                        });
                    let expected = write_in_step(&mut each, writes, steps, write_each);
                    prop_assert_eq!(result.is_ok(), expected.is_ok());
                    let after = shown(&once);
                    prop_assert_eq!(&after, &shown(&each));
                    prop_assert_eq!(once.undo_depth(), each.undo_depth());
                    if once.undo_depth() == depth {
                        continue;
                    }
                    let mut whole = UserModel::from_bytes(&once.model.to_bytes(), "en").unwrap();
                    whole.evaluate();
                    // An array over a cell its size depends on is a cycle, and what one gives
                    // depends on what its cells held when they were evaluated.
                    let (evaluated, kept) = (values(&whole), values(&once.model));
                    let is_unrepeatable = has_spilling_formula(&once.model)
                        && [&evaluated, &kept].iter().any(|shown| has_cycle(shown));
                    if is_unrepeatable {
                        skipped.set(skipped.get() + 1);
                    } else {
                        prop_assert_eq!(evaluated, kept);
                        compared.set(compared.get() + 1);
                    }

                    once.undo().unwrap();
                    each.undo().unwrap();
                    let undone = shown(&once);
                    prop_assert_eq!(&undone, &shown(&each));
                    // Undoing does not take back what the copy and the step selected, nor, where
                    // each cell is pasted, what one spilled over the next.
                    if all_shared {
                        prop_assert_eq!(&undone[1..], &before[1..]);
                    }
                    once.redo().unwrap();
                    each.redo().unwrap();
                    prop_assert_eq!(&shown(&once), &shown(&each));
                    prop_assert_eq!(&shown(&once)[1..], &after[1..]);
                }
                Ok(())
            },
        )
        .unwrap();
    assert!(shared.get() > cases / 2, "only {} shared", shared.get());
    assert!(
        shared_in_open_step.get() > cases / 4,
        "only {} shared in an open step",
        shared_in_open_step.get()
    );
    assert!(
        compared.get() > cases / 2 && compared.get() > 2 * skipped.get(),
        "{} compared, {} skipped",
        compared.get(),
        skipped.get()
    );
}

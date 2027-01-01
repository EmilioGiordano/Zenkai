// A formula shared over a range, against the longer way to the same cells: Ctrl+Enter with a
// text for every cell, and one copied cell pasted on each cell of the target in turn, whole or
// with the options of Paste Special.
#![allow(clippy::unwrap_used)]

use std::cell::Cell;
use std::io::{Cursor, Read, Write};
use std::mem::size_of;
use std::sync::LazyLock;

use ironcalc::base::UserModel;
use ironcalc::base::cell_store::CellStore;
use ironcalc::base::types::{Cell as StoredCell, Style};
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
pub(crate) const SHEET: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);
const FORMATS: [&str; 6] = ["$#,##0.00", "0.0%", "d/m/yyyy", "@", "0.00", "General"];

#[derive(Clone, Debug)]
pub(crate) enum Setup {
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
    PastedSpecial(SheetId, CellPos, PasteContent, Blanks),
}

pub(crate) fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

pub(crate) fn cell() -> impl Strategy<Value = CellPos> {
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

pub(crate) fn formula() -> impl Strategy<Value = String> {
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

pub(crate) fn value() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => (0..9i32).prop_map(|n| n.to_string()),
        1 => prop::sample::select(vec!["'007", "text", "12%", "2024-01-15", ""])
            .prop_map(str::to_string),
        2 => formula(),
        // Its size follows a cell that may be written.
        1 => reference().prop_map(|at| format!("=SEQUENCE(1,MAX(1,MIN(3,{at})))")),
    ]
}

pub(crate) fn setup() -> impl Strategy<Value = Setup> {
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

fn written_special() -> impl Strategy<Value = Written> {
    let options = prop::sample::select(vec![
        (PasteContent::Formulas, Blanks::Paste),
        (PasteContent::Formulas, Blanks::Paste),
        (PasteContent::Formulas, Blanks::Skip),
        (PasteContent::All, Blanks::Skip),
    ]);
    let sheet = prop::sample::select(vec![SHEET, SHEET, OTHER]);
    (sheet, cell(), options).prop_map(|(sheet, from, (content, blanks))| {
        Written::PastedSpecial(sheet, from, content, blanks)
    })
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

pub(crate) fn prepared(setups: &[Setup]) -> Workbook {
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

fn paste_each(
    book: &mut Workbook,
    range: Range,
    paste: impl Fn(&mut Workbook, CellPos) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    let pasted = book.as_one_undo_step_or_nothing(|book| {
        book.forget_ignores(SHEET, &RangeSet::of([range]));
        cells_of(range).try_for_each(|at| paste(book, at))
    });
    book.settled(pasted)
}

pub(crate) fn cells_of(range: Range) -> impl Iterator<Item = CellPos> {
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

// The sheet without its cells: lines, rules, filter.
fn frame(book: &Workbook, sheet: SheetId) -> String {
    let ws = book.model.get_model().workbook.worksheet(sheet.0).unwrap();
    let mut frame = ws.clone();
    frame.sheet_data = CellStore::default();
    frame.shared_formulas.clear();
    frame.views.clear();
    format!("{frame:?}")
}

// Everything the sheets hold and show but the numbers of their styles, which can differ, as
// one of the ways goes through styles no cell keeps. The first line is what is selected.
pub(crate) fn shown(book: &Workbook) -> Vec<String> {
    let views = |sheet: SheetId| {
        let ws = book.model.get_model().workbook.worksheet(sheet.0).unwrap();
        format!("{:?}", ws.views)
    };
    let mut lines = vec![[SHEET, OTHER].map(views).join(" ")];
    for sheet in [SHEET, OTHER] {
        lines.push(frame(book, sheet));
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

pub(crate) fn used_ends(book: &Workbook) -> [CellPos; 2] {
    [SHEET, OTHER].map(|sheet| book.used_end(sheet))
}

pub(crate) fn sets_a_format(setup: &Setup) -> bool {
    match setup {
        Setup::Bold(_)
        | Setup::Fill(_)
        | Setup::Borders(_)
        | Setup::Format(..)
        | Setup::WholeColumn(..)
        | Setup::WholeRow(..)
        | Setup::IgnoreNumberText(_) => true,
        Setup::Set(..) | Setup::HideRow(_) | Setup::Rule(_) | Setup::Filter(_) => false,
    }
}

// Where the arrays of these tests can spill, whatever their size is worked out from.
fn spill_of(anchor: CellPos, formula: &str) -> Option<Range> {
    if !formula.contains("SEQUENCE(") {
        return None;
    }
    let end = if formula.contains("SEQUENCE(1,") {
        CellPos::new(anchor.row, anchor.col.offset(2))
    } else {
        CellPos::new(seen().end.row, anchor.col)
    };
    Some(Range::new(anchor, end))
}

// Whether the size of an array depends on a cell it can spill into, straight or through others.
// It grows or shrinks with each evaluation, so what it gives depends on how many there were.
fn has_array_sized_by_itself(book: &Workbook) -> bool {
    let formulas: Vec<(SheetId, CellPos, Option<Range>)> = [SHEET, OTHER]
        .into_iter()
        .flat_map(|sheet| cells_of(seen()).map(move |at| (sheet, at)))
        .filter_map(|(sheet, at)| {
            let input = book.input(sheet, at);
            let is_formula = input.starts_with('=');
            is_formula.then(|| (sheet, at, spill_of(at, &input)))
        })
        .collect();
    let reads = |start: usize| -> Vec<(SheetId, Range)> {
        let (sheet, at, _) = formulas[start];
        Workbook::direct_precedents(book, sheet, at)
    };
    formulas
        .iter()
        .enumerate()
        .any(|(array, (sheet, _, spill))| {
            let Some(spill) = spill else {
                return false;
            };
            let mut reached = vec![false; formulas.len()];
            let mut pending = vec![array];
            while let Some(formula) = pending.pop() {
                for (from, range) in reads(formula) {
                    if from == *sheet && range.intersects(spill) {
                        return true;
                    }
                    for (other, (its_sheet, at, its_spill)) in formulas.iter().enumerate() {
                        let written = its_spill.unwrap_or(Range::single(*at));
                        if *its_sheet == from && written.intersects(&range) && !reached[other] {
                            reached[other] = true;
                            pending.push(other);
                        }
                    }
                }
            }
            false
        })
}

fn stored(book: &Workbook, sheet: SheetId, at: CellPos) -> Option<&StoredCell> {
    let ws = book.model.get_model().workbook.worksheet(sheet.0).unwrap();
    ws.sheet_data.get(row_i32(at.row), col_i32(at.col))
}

fn is_spilled(book: &Workbook, sheet: SheetId, at: CellPos) -> bool {
    stored(book, sheet, at).is_some_and(|cell| cell.spill_anchor().is_some())
}

fn blocked_spills(book: &Workbook, sheet: SheetId) -> impl Iterator<Item = Range> {
    cells_of(seen())
        .filter(move |at| book.cell(sheet, *at).text == "#SPILL!")
        .filter_map(move |at| spill_of(at, &book.input(sheet, at)))
}

// Whether an array is blocked by what another one spills: which of the two has the cells
// depends on the one evaluated first, also when each is typed again.
fn has_two_arrays_after_a_cell(book: &Workbook) -> bool {
    [SHEET, OTHER].into_iter().any(|sheet| {
        blocked_spills(book, sheet)
            .any(|spill| cells_of(spill).any(|at| is_spilled(book, sheet, at)))
    })
}

// Whether an array takes part in a circular reference. What each cell of one shows depends on
// the order they are evaluated in, which writing them all at once and undoing or redoing change.
pub(crate) fn has_cycle_with_an_array(book: &Workbook) -> bool {
    (has_spilling_formula(&book.model) && has_cycle(&values(&book.model)))
        || has_array_sized_by_itself(book)
}

// Whether every value follows from what was entered alone. Where it does not, it also follows
// from the evaluations there were, so undo and redo can come to another one.
fn has_one_result(book: &Workbook) -> bool {
    !has_cycle_with_an_array(book) && !has_two_arrays_after_a_cell(book)
}

// The text, format and flags of every cell, leaving out only what follows from the values.
pub(crate) fn entered(book: &Workbook) -> Vec<String> {
    let model = book.model.get_model();
    let mut lines = Vec::new();
    for sheet in [SHEET, OTHER] {
        lines.push(frame(book, sheet));
        for at in cells_of(seen()) {
            let text = if is_spilled(book, sheet, at) {
                String::new()
            } else {
                book.input(sheet, at)
            };
            let is_number_text =
                !text.is_empty() && !text.starts_with('=') && book.number_text_flag(sheet, at);
            let style = model.get_style_for_cell(sheet.0, row_i32(at.row), col_i32(at.col));
            let is_ignored = book.number_text_ignored(sheet, at);
            lines.push(format!(
                "{at} {text}|{style:?}|{is_number_text}|{is_ignored}"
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

fn paste_with(
    book: &mut Workbook,
    copied: &Copied,
    target: Range,
    (content, blanks): (PasteContent, Blanks),
) -> Result<(), EngineError> {
    book.paste_special(
        SHEET,
        target,
        copied,
        content,
        Orientation::AsCopied,
        blanks,
    )
    .map(|_| ())
}

fn write(book: &mut Workbook, written: &Written, target: Range) -> Result<(), EngineError> {
    let (sheet, from, options) = match written {
        Written::Typed(from, text) => return book.fill_with(SHEET, *from, text, target),
        Written::Pasted(sheet, from) => (*sheet, *from, (PasteContent::All, Blanks::Paste)),
        Written::PastedSpecial(sheet, from, content, blanks) => {
            (*sheet, *from, (*content, *blanks))
        }
    };
    let copied = book.copy(sheet, Range::single(from))?;
    paste_with(book, &copied, target, options)
}

fn write_each(book: &mut Workbook, written: &Written, target: Range) -> Result<(), EngineError> {
    match written {
        Written::Typed(from, text) => type_each(book, *from, text, target),
        Written::Pasted(sheet, from) => {
            let copied = book.copy(*sheet, Range::single(*from))?;
            paste_each(book, target, |book, at| {
                book.paste(SHEET, at, &copied, false)
            })
        }
        Written::PastedSpecial(sheet, from, content, blanks) => {
            let copied = book.copy(*sheet, Range::single(*from))?;
            paste_each(book, target, |book, at| {
                paste_with(book, &copied, Range::single(at), (*content, *blanks))
            })
        }
    }
}

// A special paste is counted by its undo step instead, in `check`.
fn shares(book: &mut Workbook, written: &Written, target: Range) -> bool {
    let (from, text) = match written {
        Written::Typed(from, text) => (*from, text.clone()),
        Written::Pasted(sheet, from) => (*from, book.input(*sheet, *from)),
        Written::PastedSpecial(..) => return false,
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

#[derive(Default)]
struct Counts {
    shared: Cell<u32>,
    shared_in_open_step: Cell<u32>,
    each: Compared,
    evaluated: Compared,
    undone: Compared,
    redone: Compared,
}

#[derive(Default)]
pub(crate) struct Compared {
    pub(crate) whole: Cell<u32>,
    pub(crate) left_out: Cell<u32>,
}

impl Compared {
    pub(crate) fn add(&self, whole: bool) {
        add(if whole { &self.whole } else { &self.left_out }, true);
    }
}

fn add(count: &Cell<u32>, more: bool) {
    count.set(count.get() + u32::from(more));
}

// What a workbook holds and shows, to compare with it after undoing or redoing.
pub(crate) struct State {
    shown: Vec<String>,
    entered: Vec<String>,
    used_ends: [CellPos; 2],
    has_one_result: bool,
}

impl State {
    pub(crate) fn of(book: &Workbook) -> State {
        State {
            shown: shown(book),
            entered: entered(book),
            used_ends: used_ends(book),
            has_one_result: has_one_result(book),
        }
    }

    // Undo and redo do not take back what the copy and the step selected.
    pub(crate) fn assert_is_back(
        &self,
        book: &Workbook,
        has_formats: bool,
        compared: &Compared,
    ) -> Result<(), TestCaseError> {
        let found = State::of(book);
        prop_assert_eq!(&found.entered, &self.entered);
        let is_whole = self.has_one_result && found.has_one_result;
        compared.add(is_whole);
        if !is_whole {
            return Ok(());
        }
        prop_assert_eq!(&found.shown[1..], &self.shown[1..]);
        // An empty cell formatted like its line is no cell any more once a spill has come and
        // gone over it, so with formats the used range may end earlier, never later.
        if !has_formats {
            prop_assert_eq!(found.used_ends, self.used_ends);
        }
        for (used, before) in found.used_ends.iter().zip(&self.used_ends) {
            prop_assert!(used.row <= before.row && used.col <= before.col);
        }
        Ok(())
    }
}

fn assert_same(once: &Workbook, each: &Workbook, compared: &Compared) -> Result<(), TestCaseError> {
    prop_assert_eq!(entered(once), entered(each));
    let is_whole = !has_cycle_with_an_array(once) && !has_cycle_with_an_array(each);
    compared.add(is_whole);
    if is_whole {
        prop_assert_eq!(shown(once), shown(each));
        prop_assert_eq!(used_ends(once), used_ends(each));
    }
    Ok(())
}

// What was recalculated is what evaluating every formula gives.
pub(crate) fn assert_evaluated_whole(
    book: &Workbook,
    compared: &Compared,
) -> Result<(), TestCaseError> {
    let mut whole = UserModel::from_bytes(&book.model.to_bytes(), "en").unwrap();
    whole.evaluate();
    let (evaluated, kept) = (values(&whole), values(&book.model));
    let is_repeatable = !has_cycle_with_an_array(book)
        && !(has_spilling_formula(&book.model) && has_cycle(&evaluated));
    compared.add(is_repeatable);
    if is_repeatable {
        prop_assert_eq!(evaluated, kept);
    }
    Ok(())
}

fn check(
    setups: &[Setup],
    writes: &[(Written, Range)],
    steps: Steps,
    counts: &Counts,
) -> Result<(), TestCaseError> {
    let has_formats = setups.iter().any(sets_a_format);
    let (mut once, mut each) = (prepared(setups), prepared(setups));
    let writes_in_a_step = match steps {
        Steps::OfEachWrite => 1,
        Steps::OneOpen => writes.len(),
    };
    for writes in writes.chunks(writes_in_a_step) {
        assert_same(&once, &each, &counts.each)?;
        let (before, depth) = (State::of(&once), once.undo_depth());
        let held = [&once, &each].map(Workbook::undo_history_bytes);
        let result = write_in_step(&mut once, writes, steps, |book, written, target| {
            let is_shared = shares(book, written, target);
            add(&counts.shared, is_shared);
            add(
                &counts.shared_in_open_step,
                is_shared && steps == Steps::OneOpen,
            );
            write(book, written, target)
        });
        let expected = write_in_step(&mut each, writes, steps, write_each);
        // Not shared, both steps hold the same; shared, at least the style of a cell is saved.
        // Written so that nothing is subtracted, as a refused step holds nothing.
        let is_shared = writes
            .iter()
            .all(|(written, _)| matches!(written, Written::PastedSpecial(..)))
            && once.undo_history_bytes() + held[1] + size_of::<Style>()
                <= each.undo_history_bytes() + held[0];
        add(&counts.shared, is_shared);
        add(
            &counts.shared_in_open_step,
            is_shared && steps == Steps::OneOpen,
        );
        prop_assert_eq!(result.is_ok(), expected.is_ok());
        assert_same(&once, &each, &counts.each)?;
        prop_assert_eq!(once.undo_depth(), each.undo_depth());
        if once.undo_depth() == depth {
            continue;
        }
        let after = State::of(&once);
        assert_evaluated_whole(&once, &counts.evaluated)?;

        once.undo().unwrap();
        each.undo().unwrap();
        assert_same(&once, &each, &counts.each)?;
        before.assert_is_back(&once, has_formats, &counts.undone)?;
        once.redo().unwrap();
        each.redo().unwrap();
        assert_same(&once, &each, &counts.each)?;
        after.assert_is_back(&once, false, &counts.redone)?;
    }
    Ok(())
}

#[test]
fn a_shared_formula_leaves_what_writing_each_cell_does() {
    let cases = 768;
    let counts = compare_with_each_cell(written(), cases);
    let shared = counts.shared.get();
    assert!(shared > cases / 2, "only {shared} shared");
    let shared = counts.shared_in_open_step.get();
    assert!(shared > cases / 4, "only {shared} shared in an open step");
}

#[test]
fn a_formula_pasted_special_leaves_what_pasting_it_on_each_cell_does() {
    // Fewer, as each takes long and the ones above go over the same sheets.
    let cases = 256;
    let counts = compare_with_each_cell(written_special(), cases);
    // Counted by step and only once written, and a filter refuses many of these pastes.
    let shared = counts.shared.get();
    assert!(shared > cases / 8, "only {shared} shared");
    let shared = counts.shared_in_open_step.get();
    assert!(shared > cases / 16, "only {shared} shared in an open step");
}

fn compare_with_each_cell(written: impl Strategy<Value = Written>, cases: u32) -> Counts {
    let counts = Counts::default();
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
                prop::collection::vec((written, cells()), 1..4),
                prop::sample::select(vec![Steps::OfEachWrite, Steps::OneOpen]),
            ),
            |(mut setups, formulas, writes, steps)| {
                let sources = writes.iter().map(|(written, _)| match written {
                    Written::Typed(..) => None,
                    Written::Pasted(sheet, from) | Written::PastedSpecial(sheet, from, ..) => {
                        Some((*sheet, *from))
                    }
                });
                setups.extend(sources.zip(formulas).filter_map(|(source, text)| {
                    source.map(|(sheet, from)| Setup::Set(sheet, from, text))
                }));
                check(&setups, &writes, steps, &counts)
            },
        )
        .unwrap();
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
    counts
}

const CROWDED_ROWS: i64 = 6;
const CROWDED_COLS: i64 = 5;

fn crowded_cell() -> impl Strategy<Value = CellPos> {
    (0..CROWDED_ROWS, 0..CROWDED_COLS).prop_map(|(row, col)| pos(row, col))
}

fn crowded_cells() -> impl Strategy<Value = Range> {
    (crowded_cell(), 0..5i64, 0..3i64).prop_map(|(at, rows, cols)| {
        Range::new(at, CellPos::new(at.row.offset(rows), at.col.offset(cols)))
    })
}

fn crowded_value() -> impl Strategy<Value = String> {
    (crowded_cell(), crowded_cell(), 0..8usize).prop_map(|(a, b, kind)| match kind {
        0 | 1 => format!("=SEQUENCE({a})"),
        2 | 3 => format!("=SEQUENCE(1,MAX(1,MIN(3,{a})))"),
        4 => format!("={a}+{b}"),
        5 => format!("=IF({a}>1,{b},2)"),
        6 => "3".to_string(),
        _ => "1".to_string(),
    })
}

type Inputs = Vec<(CellPos, String)>;
type Areas = Vec<(Range, String)>;

fn crowded_step() -> impl Strategy<Value = (Inputs, Areas)> {
    (
        prop::collection::vec((crowded_cell(), crowded_value()), 3..12),
        prop::collection::vec((crowded_cells(), crowded_value()), 1..4),
    )
}

// An array that covers a second cell while a cell is 1, or once the first cell of the area that
// the step writes over that second one is a number. The step writes over the 1 too, so whether the
// array is in the way of the area follows from the evaluation between the two writes.
fn step_over_a_held_array() -> impl Strategy<Value = (Inputs, Areas)> {
    let shared = || crowded_cell().prop_map(|at| format!("=0*{at}"));
    (
        prop::collection::vec((crowded_cell(), crowded_value()), 0..4),
        (crowded_cell(), crowded_cells(), any::<bool>()),
        (1..3i64, 0..3i64, 0..3i64),
        (shared(), shared(), any::<bool>()),
    )
        .prop_map(
            |(mut inputs, (at, ones, is_row), (before, rows, cols), texts)| {
                let at = CellPos::new(at.row.offset(2), at.col.offset(2));
                let (first, second, one_row) = if is_row {
                    let second = CellPos::new(at.row, at.col.offset(1));
                    (
                        CellPos::new(at.row.offset(-before), second.col),
                        second,
                        "1,",
                    )
                } else {
                    let second = CellPos::new(at.row.offset(1), at.col);
                    (CellPos::new(second.row, at.col.offset(-before)), second, "")
                };
                let one = ones.start;
                let array = format!("=SEQUENCE({one_row}IF(OR({one}=1,ISNUMBER({first})),2,1))");
                inputs.extend([(one, "1".to_string()), (at, array)]);
                let end = CellPos::new(second.row.offset(rows), second.col.offset(cols));
                let (over_ones, over_second, is_reversed) = texts;
                let mut areas = vec![(ones, over_ones), (Range::new(first, end), over_second)];
                if is_reversed {
                    areas.reverse();
                }
                (inputs, areas)
            },
        )
}

// Few cells, so that arrays take part in circles and want what the step writes, which is several
// areas evaluated one after the other, as Ctrl+Enter does.
#[test]
fn a_step_over_arrays_in_circles_is_undone_and_done_again() {
    let in_circles = Cell::new(0);
    let cases = 768;
    let config = Config {
        cases,
        source_file: Some(file!()),
        ..Config::default()
    };
    TestRunner::new(config)
        .run(
            &prop_oneof![crowded_step(), step_over_a_held_array()],
            |(cells, areas)| {
                let setups: Vec<Setup> = cells
                    .into_iter()
                    .map(|(at, text)| Setup::Set(SHEET, at, text))
                    .collect();
                let writes: Vec<(Written, Range)> = areas
                    .into_iter()
                    .map(|(area, text)| (Written::Typed(area.start, text), area))
                    .collect();
                add(&in_circles, has_cycle_with_an_array(&prepared(&setups)));
                check(&setups, &writes, Steps::OneOpen, &Counts::default())
            },
        )
        .unwrap();
    let in_circles = in_circles.get();
    assert!(in_circles > cases / 8, "only {in_circles} in circles");
}

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn area(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn set(a1: &str, text: &str) -> Setup {
    Setup::Set(SHEET, at(a1), text.to_string())
}

fn typed_at_a1(text: &str, over: &str) -> (Written, Range) {
    (Written::Typed(at("A1"), text.to_string()), area(over))
}

fn undone_whole(setups: &[Setup], writes: &[(Written, Range)]) -> (u32, u32) {
    let counts = Counts::default();
    check(setups, writes, Steps::OfEachWrite, &counts).unwrap();
    (counts.undone.whole.get(), counts.undone.left_out.get())
}

// The values of these do not come back, as when each cell is written, but what was entered does.
#[test]
fn a_sheet_with_more_than_one_result_is_compared_by_what_was_entered() {
    let mut own_spill = vec![set("C11", "=SEQUENCE(1,MAX(1,MIN(3,D11)))")];
    own_spill.extend((0..7).map(|_| set("A1", "0")));
    let two_arrays = [
        set("A5", "=SEQUENCE(1,MAX(1,MIN(3,A1)))"),
        set("C1", "=SEQUENCE(D3)"),
        set("A1", "3"),
        set("D3", "5"),
    ];
    for (setups, writes) in [
        (&own_spill[..], vec![typed_at_a1("=A1*2", "D3:D11")]),
        (&two_arrays[..], vec![typed_at_a1("=A1*2", "A1")]),
    ] {
        let (_, left_out) = undone_whole(setups, &writes);
        assert_eq!(left_out, 1, "{setups:?}");
    }
}

#[test]
fn an_array_blocked_by_one_that_shrinks_is_compared_with_a_whole_evaluation() {
    let setups = [set("C8", "=SEQUENCE(1,MAX(1,MIN(3,B5)))"), set("E4", "2")];
    let writes = [(
        Written::Typed(at("A11"), "=SEQUENCE($E8)".to_string()),
        area("A5:D7"),
    )];
    let counts = Counts::default();
    check(&setups, &writes, Steps::OfEachWrite, &counts).unwrap();
    assert_eq!(counts.evaluated.whole.get(), 1);
    assert_eq!(counts.evaluated.left_out.get(), 0);
}

// D3 reads G3, which is empty and past its spill. The spill C3 had until D3 was written must not
// keep D3 from its cells.
#[test]
fn a_spill_written_over_one_that_ends_blocked_takes_the_cells_it_left() {
    let source = "=SEQUENCE(1,MAX(1,MIN(3,E$3)))".to_string();
    let writes = [
        (Written::Typed(at("B1"), source), area("D4:D5")),
        (Written::Pasted(SHEET, at("D4")), area("A3:D3")),
    ];
    let counts = Counts::default();
    check(&[], &writes, Steps::OfEachWrite, &counts).unwrap();
    assert_eq!(counts.each.left_out.get(), 0);
    assert_eq!(counts.evaluated.whole.get(), 2);

    let mut each = prepared(&[]);
    write_in_step(&mut each, &writes, Steps::OfEachWrite, write_each).unwrap();
    let row: Vec<String> = cells_of(area("A3:G3"))
        .map(|at| each.cell(SHEET, at).text)
        .collect();
    assert_eq!(row, ["1", "#SPILL!", "#SPILL!", "1", "2", "3", ""]);
}

// A3 and A4 read themselves, and C4 reads what the arrays of D1:D2, sized by it, spill into E2.
#[test]
fn a_shared_formula_in_a_cycle_with_an_array_is_compared_by_what_was_entered() {
    let setups = [set("A1", "0"), set("B3", "=NOW()-NOW()+$E$2")];
    let writes = [
        typed_at_a1("=A1*2", "A3:A4"),
        typed_at_a1("=SEQUENCE(1,MAX(1,MIN(3,$C$4)))", "D1:D2"),
        (Written::Pasted(SHEET, at("B3")), area("C1:C5")),
    ];
    let counts = Counts::default();
    check(&setups, &writes, Steps::OfEachWrite, &counts).unwrap();
    assert!(counts.each.left_out.get() > 0);
}

// SUM(ABS()) read the #SPILL! of a blocked array in these, and undoing the write that came after
// gives back every error that was there.
#[test]
fn what_a_formula_that_read_a_blocked_array_shows_comes_back_with_an_undo() {
    let one_reader = [
        set("C5", "=SEQUENCE(1,MAX(1,MIN(3,A1)))"),
        set("F5", "=C10*2"),
        set("A1", "3"),
        set("B10", "=SUM(ABS(F9:A5))"),
        set("F3", "=E4+A1"),
    ];
    let several_readers = [
        set("A7", "=SEQUENCE(1,MAX(1,MIN(3,D7)))"),
        set("A1", "0"),
        set("A4", "0"),
        set("A11", "=SUM(ABS(A8:$A2))"),
        set("B1", "=$A1*2"),
        Setup::Set(OTHER, at("C4"), "=SUM(F10,A$1)".to_string()),
    ];
    for (setups, writes) in [
        (
            &one_reader[..],
            vec![
                (Written::Pasted(SHEET, at("F3")), area("C6:C9")),
                typed_at_a1("=A1*2", "D4:D5"),
            ],
        ),
        (
            &several_readers[..],
            vec![
                (Written::Pasted(SHEET, at("A11")), area("F7:F10")),
                (Written::Pasted(SHEET, at("B1")), area("B5:B7")),
                (Written::Pasted(OTHER, at("C4")), area("C1:C4")),
            ],
        ),
    ] {
        let counts = Counts::default();
        check(setups, &writes, Steps::OfEachWrite, &counts).unwrap();
        assert!(counts.undone.whole.get() > 0, "{setups:?}");
        assert_eq!(counts.undone.left_out.get(), 0, "{setups:?}");
    }
}

#[test]
fn a_circle_that_reads_a_broken_reference_shows_what_a_whole_evaluation_does() {
    let setups = [
        set("C6", "=SUM(ABS(C4:E1))"),
        set("C8", "0"),
        set("C1", "=SUBTOTAL(9,B7:A8)"),
        set("D1", "0"),
        set("B7", "=SEQUENCE(1,MAX(1,MIN(3,E1)))"),
        set("A1", "0"),
        set("C7", "=A1*2"),
        set("D1", "=SUBTOTAL(9,A1:A1)"),
    ];
    let writes = [
        (Written::Pasted(SHEET, at("C7")), area("E4:E5")),
        (
            Written::Typed(at("E1"), "=SUM(ABS(C1:A3))".to_string()),
            area("E4"),
        ),
        (Written::Pasted(SHEET, at("D1")), area("B1:B7")),
    ];
    check(&setups, &writes, Steps::OfEachWrite, &Counts::default()).unwrap();
}

#[test]
fn arrays_sized_by_each_other_are_not_compared_with_a_whole_evaluation() {
    let setups = [
        set("B5", "=SEQUENCE(1,MAX(1,MIN(3,B10)))"),
        Setup::HideRow(at("A1")),
        set("A10", "=SEQUENCE(1,MAX(1,MIN(3,F1)))"),
        set("A6", "0"),
        set("F1", "=A1+C5"),
    ];
    let writes = [typed_at_a1("=IF(A$1>3,A1,\"no\")", "C6:C7")];
    let counts = Counts::default();
    check(&setups, &writes, Steps::OfEachWrite, &counts).unwrap();
    assert_eq!(counts.evaluated.left_out.get(), 1);
}

#[test]
fn only_an_array_that_reads_its_own_spill_is_sized_by_itself() {
    for (cells, expected) in [
        (vec![("C11", "=SEQUENCE(1,MAX(1,MIN(3,D11)))")], true),
        (
            vec![("C11", "=SEQUENCE(1,MAX(1,MIN(3,A1)))"), ("A1", "=E11+1")],
            true,
        ),
        (vec![("C2", "=SEQUENCE(D2)"), ("D2", "=C5")], true),
        // Each reads what the other spills.
        (vec![("A1", "=SEQUENCE(B3)"), ("B1", "=SEQUENCE(A3)")], true),
        (
            vec![("C11", "=SEQUENCE(1,MAX(1,MIN(3,A1)))"), ("A1", "3")],
            false,
        ),
        (
            vec![("C2", "=SEQUENCE(D2)"), ("D2", "4"), ("E2", "=C5")],
            false,
        ),
    ] {
        let setups: Vec<Setup> = cells.iter().map(|(a1, text)| set(a1, text)).collect();
        let found = has_array_sized_by_itself(&prepared(&setups));
        assert_eq!(found, expected, "{cells:?}");
    }
}

#[test]
fn undoing_a_spill_over_formatted_cells_may_end_the_used_range_earlier() {
    let setups = [
        set("F4", "3"),
        Setup::Format(area("A10:A14"), 0),
        set("A1", "0"),
        Setup::Bold(area("A1:A2")),
        Setup::WholeColumn(at("A1"), 0),
        set("A12", "=SEQUENCE(B$8)"),
    ];
    let writes = [
        typed_at_a1("=SUBTOTAL(9,A$1:F4)", "B7:B8"),
        (Written::Pasted(SHEET, at("A12")), area("A1:A2")),
    ];
    assert_eq!(undone_whole(&setups, &writes), (2, 0));
}

// D4:E4 is under what C3 spills by the time the step is done again, as undoing it leaves the
// circle of A1 with another value.
#[test]
fn a_step_that_shares_a_formula_where_a_circle_makes_an_array_spill_is_done_again() {
    let setups = [
        set("A1", "=IF(D3>3,A1,\"no\")"),
        set("B1", "0"),
        set("E1", "=SEQUENCE(C7)"),
        set("A3", "0"),
        set("C3", "=SEQUENCE(1,MAX(1,MIN(3,A1)))"),
        set("A4", "0"),
        Setup::Bold(area("A1:A2")),
        Setup::IgnoreNumberText(at("C7")),
    ];
    let writes = [typed_at_a1("=A1*2", "D4:E4"), typed_at_a1("=A1*2", "A1")];
    check(&setups, &writes, Steps::OneOpen, &Counts::default()).unwrap();
}

// Ctrl+Enter over E1:E5 and K1:K2. D2 gives E2 up when K1 is written, and takes it again when
// the step is undone.
#[test]
fn ctrl_enter_over_two_areas_an_array_moves_between_is_done_again() {
    let setups = [
        set("K1", "1"),
        set("D2", "=SEQUENCE(1,IF(OR(K1=1,ISNUMBER(E1)),2,1))"),
    ];
    for areas in [["E1:E5", "K1:K2"], ["K1:K2", "E1:E5"]] {
        let writes = areas.map(|over| typed_at_a1("=$A1*0", over));
        check(&setups, &writes, Steps::OneOpen, &Counts::default()).unwrap();
    }
}

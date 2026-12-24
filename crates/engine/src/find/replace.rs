use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use ironcalc::base::Model;
use ironcalc::base::formatter::lexer::is_likely_date_number_format;
use zenkai_types::{CellPos, Range, SheetId};

use super::matcher::Rewrite;
use super::scan::{self, Cancelled};
use super::text::{CellText, Holds};
use super::{Found, Matcher, Matches, Scope, Search};
use crate::date_system::DateSystem;
use crate::date_time_text::Parts;
use crate::error::EngineError;
use crate::text_convert::TargetFormat;
use crate::typed_entry::{CellWrite, exact_input, typed_write};
use crate::workbook::{Workbook, check_input, col_i32, rejected, row_i32};
use crate::yearless_date::YearlessDates;

// What one Replace All may add to memory, counted before anything is written, so that a file
// made to match millions of long cells is refused instead of exhausting it.
pub(crate) const REPLACE_BUDGET_BYTES: u64 = 3 * 1024 * 1024 * 1024;
// Measured peaks per cell, rounded up (`scale-stage replace`): 150 to 234 bytes for a short
// value, 982 for a formula no other cell shares, and about four copies of a long input.
const REPLACED_CELL_BYTES: u64 = 256;
const REPLACED_FORMULA_BYTES: u64 = 1024;
const COPIES_OF_INPUT: u64 = 4;
// A million values and a million formulas of 32 bytes each always fit.
const _: () = assert!(
    1_000_000 * (REPLACED_CELL_BYTES + REPLACED_FORMULA_BYTES + 2 * 32 * COPIES_OF_INPUT)
        <= REPLACE_BUDGET_BYTES
);

fn replaced_bytes(input: &str) -> u64 {
    let cell = if input.starts_with('=') {
        REPLACED_FORMULA_BYTES
    } else {
        REPLACED_CELL_BYTES
    };
    let text = u64::try_from(input.len()).unwrap_or(u64::MAX);
    cell.saturating_add(text.saturating_mul(COPIES_OF_INPUT))
}

#[derive(Debug)]
pub enum Replaced {
    All {
        cells: usize,
        skipped: usize,
    },
    NothingToReplace,
    // The cells and their undo would not fit in the memory set aside; nothing was written.
    TooLarge {
        count: usize,
    },
    Cancelled,
    // The engine refused the edit and reported it through the edit batch.
    Failed(Leftover),
    One {
        refused: Option<EngineError>,
        next: Result<Matches, Cancelled>,
    },
}

// What a failed Replace All left in the workbook: the step taken back, or a take-back that
// failed too, so some cells may be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leftover {
    Nothing,
    Unknown,
}

// What Replace writes, as typing would enter it in the interface language of `dates`.
struct Replacer<'a> {
    matcher: &'a Matcher,
    with: &'a str,
    dates: YearlessDates,
    days: DateSystem,
    model: &'a Model<'a>,
}

enum Outcome {
    Unchanged,
    // The text changes into one the cell cannot take.
    Skipped,
    Written(CellWrite),
}

impl Replacer<'_> {
    fn outcome(&self, cell: &CellText<'_>) -> Outcome {
        match self.matcher.rewrite(&cell.text, self.with) {
            Rewrite::Unchanged => Outcome::Unchanged,
            Rewrite::TooLong => Outcome::Skipped,
            Rewrite::Text(text) => self
                .entered(cell, text)
                .filter(|write| check_input(&write.input).is_ok())
                .map_or(Outcome::Skipped, Outcome::Written),
        }
    }

    fn entered(&self, cell: &CellText<'_>, text: String) -> Option<CellWrite> {
        match &cell.holds {
            Holds::Array => None,
            _ if text.is_empty() => Some(CellWrite::keeping_format(text)),
            Holds::Moment(Parts::Time) => None,
            Holds::Moment(Parts::DateAndTime { after, time }) => {
                let date = text.strip_suffix(after.as_str())?;
                let (value, format) = self.number(date.to_string())?;
                let is_date = format.is_some_and(|code| is_likely_date_number_format(&code));
                // `time` can be just below zero, and no date comes before the first of 1904.
                is_date.then(|| number_input((value + time).max(0.0)))
            }
            Holds::Quoted => Some(CellWrite::keeping_format(format!("'{text}"))),
            // Kept as a formula even in a cell formatted as text, as Excel does.
            Holds::Formula if text.starts_with('=') => Some(CellWrite::keeping_format(text)),
            Holds::Formula | Holds::Constant => Some(self.typed(text, cell.format)),
            Holds::Moment(Parts::Date) if text.starts_with('=') => {
                Some(CellWrite::keeping_format(text))
            }
            // Excel leaves a date it cannot read back as text; a date never becomes text here.
            Holds::Moment(Parts::Date) => self.number(text).map(|(value, _)| number_input(value)),
        }
    }

    fn typed(&self, text: String, format: TargetFormat) -> CellWrite {
        typed_write(&text, self.dates, self.days, format)
            .unwrap_or_else(|| CellWrite::keeping_format(text))
    }

    // The number typing `text` in a date cell enters, with the format it brings.
    fn number(&self, text: String) -> Option<(f64, Option<String>)> {
        let typed = self.typed(text, TargetFormat::Date);
        self.model.entered_number(&typed.input)
    }
}

// A plain number leaves the format of the cell alone.
fn number_input(value: f64) -> CellWrite {
    CellWrite::keeping_format(exact_input(value))
}

type Writes = Vec<(CellPos, CellWrite)>;

struct Plan {
    sheets: Vec<(SheetId, Writes)>,
    // Every cell whose text would change, the skipped ones included.
    count: usize,
    skipped: usize,
    fits: bool,
}

// Every cell of the scope whose text changes; past the budget the cells are only counted.
fn plan(
    workbook: &Workbook,
    matcher: &Matcher,
    with: &str,
    scope: &Scope,
    dates: YearlessDates,
    budget: u64,
    cancel: &AtomicBool,
) -> Result<Plan, Cancelled> {
    let replacer = Replacer {
        matcher,
        with,
        dates,
        days: workbook.date_system(),
        model: workbook.model.get_model(),
    };
    let (count, skipped) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let bytes = AtomicU64::new(0);
    let mut sheets = Vec::new();
    for &sheet in scope.sheets() {
        let pick = |cell: &CellText<'_>| match replacer.outcome(cell) {
            Outcome::Unchanged => None,
            Outcome::Skipped => {
                count.fetch_add(1, Ordering::Relaxed);
                skipped.fetch_add(1, Ordering::Relaxed);
                None
            }
            Outcome::Written(write) => {
                count.fetch_add(1, Ordering::Relaxed);
                let cost = replaced_bytes(&write.input);
                (bytes.fetch_add(cost, Ordering::Relaxed) + cost <= budget).then_some(write)
            }
        };
        let writes = scan::pick_cells(workbook, sheet, scope, dates.language, cancel, pick)?;
        sheets.push((sheet, writes));
    }
    Ok(Plan {
        sheets,
        count: count.into_inner(),
        skipped: skipped.into_inner(),
        fits: bytes.into_inner() <= budget,
    })
}

// Writes one sheet's cells without evaluating and returns how many the engine refused, which
// are the formulas that would not parse. Stops soon after a cancel, with some cells written.
fn write(
    workbook: &mut Workbook,
    sheet: SheetId,
    mut writes: Writes,
    cancelled: &dyn Fn() -> bool,
) -> Result<usize, EngineError> {
    let mut formatted: BTreeMap<String, Vec<(i32, i32)>> = BTreeMap::new();
    for (pos, write) in &mut writes {
        if let Some(code) = write.format.take() {
            formatted
                .entry(code)
                .or_default()
                .push((row_i32(pos.row), col_i32(pos.col)));
        }
    }
    for (code, cells) in formatted {
        workbook
            .model
            .edit_keeping_cells(|model| model.set_cells_number_format(sheet.0, &cells, &code))
            .map_err(rejected)?;
    }
    let cells: Vec<CellPos> = writes.iter().map(|(pos, _)| *pos).collect();
    for pos in &cells {
        workbook.log_bookkeeping(sheet, Range::single(*pos));
    }
    let inputs = writes
        .into_iter()
        .enumerate()
        .take_while(|(index, _)| !stops_at(*index, cancelled))
        .map(|(_, (pos, write))| (row_i32(pos.row), col_i32(pos.col), write.input));
    let refused = workbook
        .model
        .write_cells(sheet, &cells, |model| {
            model.set_user_inputs(sheet.0, inputs)
        })
        .map_err(rejected)?;
    let mut left = refused.iter().copied().peekable();
    let written: Vec<CellPos> = cells
        .into_iter()
        .enumerate()
        .filter(|(index, _)| left.next_if_eq(index).is_none())
        .map(|(_, pos)| pos)
        .collect();
    // Inside the edit group the step is not counted yet, so a mark forgotten after the write
    // still comes back with its undo.
    workbook.forget_scattered_ignores(sheet, &written);
    Ok(refused.len())
}

fn stops_at(index: usize, cancelled: &dyn Fn() -> bool) -> bool {
    index.is_multiple_of(scan::CHECK_EVERY) && cancelled()
}

// Writes the cells of every sheet and evaluates once, at the end. Returns how many cells the
// engine refused, or `None` once cancelled.
fn write_sheets(
    workbook: &mut Workbook,
    sheets: Vec<(SheetId, Writes)>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<usize>, EngineError> {
    let mut refused = 0;
    tracing::info_span!("replace_write").in_scope(|| {
        for (sheet, writes) in sheets {
            if cancelled() {
                break;
            }
            refused += write(workbook, sheet, writes, cancelled)?;
        }
        Ok::<(), EngineError>(())
    })?;
    if cancelled() {
        return Ok(None);
    }
    tracing::info_span!("replace_recalculate").in_scope(|| {
        workbook.model.edit_keeping_cells(|model| model.evaluate());
    });
    Ok((!cancelled()).then_some(refused))
}

// Why a write left the workbook as it was, or could not.
enum Unwritten {
    Cancelled,
    Refused(EngineError),
    NotTakenBack(EngineError),
}

// Writes the cells as one undo step. One that fails or is cancelled is taken back without
// recording anything, so what could be undone and redone before it still can.
fn write_all(
    workbook: &mut Workbook,
    sheets: Vec<(SheetId, Writes)>,
    cancelled: &dyn Fn() -> bool,
) -> Result<usize, Unwritten> {
    if sheets.iter().all(|(_, writes)| writes.is_empty()) {
        return Ok(0);
    }
    workbook
        .model
        .edit_keeping_cells(|model| model.begin_edit_group())
        .map_err(|error| Unwritten::Refused(rejected(error)))?;
    let written = write_sheets(workbook, sheets, cancelled);
    let ended = match &written {
        Ok(Some(_)) => workbook
            .model
            .edit_keeping_cells(|model| model.end_edit_group()),
        _ => workbook.model.abandon_edit_group(),
    };
    workbook
        .settled(ended.map_err(rejected))
        .map_err(Unwritten::NotTakenBack)?;
    match written {
        Ok(Some(refused)) => Ok(refused),
        Ok(None) => Err(Unwritten::Cancelled),
        Err(error) => Err(Unwritten::Refused(error)),
    }
}

// Replace All as one undo step. A cancelled one leaves the workbook and its undo history as
// they were.
pub fn replace_all(
    workbook: &mut Workbook,
    matcher: &Matcher,
    with: &str,
    scope: &Scope,
    dates: YearlessDates,
    cancel: &AtomicBool,
) -> (Replaced, Result<(), EngineError>) {
    let plan = tracing::info_span!("replace_scan").in_scope(|| {
        plan(
            workbook,
            matcher,
            with,
            scope,
            dates,
            REPLACE_BUDGET_BYTES,
            cancel,
        )
    });
    match plan {
        Ok(plan) => write_plan(workbook, plan, &|| cancel.load(Ordering::Relaxed)),
        Err(Cancelled) => (Replaced::Cancelled, Ok(())),
    }
}

fn write_plan(
    workbook: &mut Workbook,
    plan: Plan,
    cancelled: &dyn Fn() -> bool,
) -> (Replaced, Result<(), EngineError>) {
    let Plan {
        sheets,
        count,
        skipped,
        fits,
    } = plan;
    if count == 0 {
        return (Replaced::NothingToReplace, Ok(()));
    }
    if !fits {
        return (Replaced::TooLarge { count }, Ok(()));
    }
    match write_all(workbook, sheets, cancelled) {
        Ok(refused) => {
            let skipped = skipped + refused;
            (
                Replaced::All {
                    cells: count - skipped,
                    skipped,
                },
                Ok(()),
            )
        }
        Err(Unwritten::Cancelled) => (Replaced::Cancelled, Ok(())),
        Err(Unwritten::Refused(error)) => (Replaced::Failed(Leftover::Nothing), Err(error)),
        Err(Unwritten::NotTakenBack(error)) => (Replaced::Failed(Leftover::Unknown), Err(error)),
    }
}

fn plan_one(
    workbook: &Workbook,
    at: Found,
    with: &str,
    search: &Search,
    dates: YearlessDates,
) -> Option<Plan> {
    if !search.scope.covers(at.pos) {
        return None;
    }
    let cell = Scope::Selection(at.sheet, vec![Range::single(at.pos)]);
    let never = AtomicBool::new(false);
    plan(
        workbook,
        &search.matcher,
        with,
        &cell,
        dates,
        REPLACE_BUDGET_BYTES,
        &never,
    )
    .ok()
    .filter(|plan| plan.count > 0)
}

// Whether Replace (one) has something to do in the cell, so an active cell that does not match
// is only moved on from.
pub fn changes_cell(
    workbook: &Workbook,
    at: Found,
    with: &str,
    search: &Search,
    dates: YearlessDates,
) -> bool {
    plan_one(workbook, at, with, search, dates).is_some()
}

// Replace (one): writes the active cell, then finds the matches left so the next one can be
// selected. A refused write leaves the cell as it was and still moves on.
pub fn replace_one(
    workbook: &mut Workbook,
    at: Found,
    with: &str,
    search: &Search,
    dates: YearlessDates,
    cancel: &AtomicBool,
) -> Replaced {
    let refused = match plan_one(workbook, at, with, search, dates) {
        Some(plan) if plan.skipped == 0 => match write_all(workbook, plan.sheets, &|| false) {
            Ok(0) => None,
            Ok(_) | Err(Unwritten::Cancelled) => Some(EngineError::NotReplaced),
            Err(Unwritten::Refused(error) | Unwritten::NotTakenBack(error)) => Some(error),
        },
        _ => Some(EngineError::NotReplaced),
    };
    Replaced::One {
        refused,
        next: scan::search(workbook, search, cancel),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::atomic::AtomicBool;

    use zenkai_types::{CellPos, Range, SheetId};

    use super::{
        REPLACE_BUDGET_BYTES, Replaced, plan, replace_all, replace_one, replaced_bytes, write_plan,
    };
    use crate::find::scan::CHECK_EVERY;
    use crate::find::{Case, Extent, Found, LookIn, Matcher, Scope, Search, SearchOrder};
    use crate::workbook::{Engine, Workbook};
    use crate::yearless_date::ENGLISH_2026;

    const SHEET: SheetId = SheetId(0);

    fn book(column: &[&str]) -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        let rows: Vec<Vec<String>> = column.iter().map(|cell| vec![cell.to_string()]).collect();
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        book
    }

    fn input(book: &Workbook, sheet: SheetId, a1: &str) -> String {
        book.input(sheet, CellPos::parse_a1(a1).unwrap())
    }

    fn matcher(query: &str) -> Matcher {
        Matcher::new(query, Case::Ignore, Extent::Part).unwrap()
    }

    #[test]
    fn a_workbook_replace_all_is_one_undo_step_across_sheets() {
        let mut book = book(&["North", "South"]);
        let second = book.add_sheet().unwrap();
        book.set_input(second, CellPos::parse_a1("B2").unwrap(), "north lead")
            .unwrap();
        let scope = Scope::Sheets(vec![SHEET, second]);
        let (outcome, result) = replace_all(
            &mut book,
            &matcher("north"),
            "Upper",
            &scope,
            ENGLISH_2026,
            &AtomicBool::new(false),
        );
        assert!(result.is_ok());
        assert!(matches!(
            outcome,
            Replaced::All {
                cells: 2,
                skipped: 0
            }
        ));
        assert_eq!(input(&book, SHEET, "A1"), "Upper");
        assert_eq!(input(&book, second, "B2"), "Upper lead");
        book.undo().unwrap();
        assert_eq!(input(&book, SHEET, "A1"), "North");
        assert_eq!(input(&book, second, "B2"), "north lead");
    }

    #[test]
    fn replace_all_skips_and_counts_the_cells_the_engine_refuses() {
        // Nested past the engine's formula depth limit inside a formula, plain text elsewhere.
        let deep = format!("{}y{}", "(".repeat(300), ")".repeat(300));
        let mut book = book(&["=1+X", "X", "=2+X", "X again"]);
        let (outcome, result) = replace_all(
            &mut book,
            &matcher("x"),
            &deep,
            &Scope::Sheets(vec![SHEET]),
            ENGLISH_2026,
            &AtomicBool::new(false),
        );
        assert!(result.is_ok());
        assert!(
            matches!(
                outcome,
                Replaced::All {
                    cells: 2,
                    skipped: 2
                }
            ),
            "{outcome:?}"
        );
        assert_eq!(input(&book, SHEET, "A1"), "=1+X");
        assert_eq!(input(&book, SHEET, "A2"), deep);
        assert_eq!(input(&book, SHEET, "A4"), format!("{deep} again"));
        book.undo().unwrap();
        assert_eq!(input(&book, SHEET, "A2"), "X");
    }

    #[test]
    fn replace_all_skips_and_counts_a_cell_the_text_would_outgrow() {
        let with = "x".repeat(crate::find::matcher::MAX_CELL_CHARS / 2 + 1);
        let mut book = book(&["a", "aa"]);
        let (outcome, result) = replace_all(
            &mut book,
            &matcher("a"),
            &with,
            &Scope::Sheets(vec![SHEET]),
            ENGLISH_2026,
            &AtomicBool::new(false),
        );
        assert!(result.is_ok());
        assert!(
            matches!(
                outcome,
                Replaced::All {
                    cells: 1,
                    skipped: 1
                }
            ),
            "{outcome:?}"
        );
        assert_eq!(input(&book, SHEET, "A1"), with);
        assert_eq!(input(&book, SHEET, "A2"), "aa");
    }

    #[test]
    fn a_cancelled_replace_all_writes_nothing_and_adds_no_undo_step() {
        let mut book = book(&["North"]);
        let depth = book.undo_depth();
        let (outcome, result) = replace_all(
            &mut book,
            &matcher("north"),
            "Upper",
            &Scope::Sheets(vec![SHEET]),
            ENGLISH_2026,
            &AtomicBool::new(true),
        );
        assert!(result.is_ok());
        assert!(matches!(outcome, Replaced::Cancelled));
        assert_eq!(input(&book, SHEET, "A1"), "North");
        assert_eq!(book.undo_depth(), depth);
    }

    // A replace that is cancelled from the question after the first `allowed` on.
    fn replace_asking(allowed: usize, book: &mut Workbook, scope: &Scope) -> Replaced {
        let never = AtomicBool::new(false);
        let plan = plan(
            book,
            &matcher("1"),
            "2/3",
            scope,
            ENGLISH_2026,
            REPLACE_BUDGET_BYTES,
            &never,
        )
        .unwrap();
        let asked = Cell::new(0);
        let cancelled = || asked.replace(asked.get() + 1) >= allowed;
        let (outcome, result) = write_plan(book, plan, &cancelled);
        result.unwrap();
        outcome
    }

    fn contents(book: &Workbook, sheet: SheetId) -> Vec<(String, String, String)> {
        Range::new(CellPos::default(), book.used_end(sheet))
            .positions()
            .map(|pos| {
                let view = book.cell(sheet, pos);
                (book.input(sheet, pos), view.text, view.style.num_fmt)
            })
            .collect()
    }

    #[test]
    fn a_replace_all_cancelled_at_any_point_leaves_the_workbook_as_it_was() {
        // Numbers that become dates with a format of their own, texts and formulas over both.
        let rows: Vec<Vec<String>> = (1..=CHECK_EVERY + 50)
            .map(|row| {
                let text = ["1", "item 1", "10.5"][row % 3];
                vec![text.to_string(), format!("=LEN(A{row})+1")]
            })
            .collect();
        let mut book = Workbook::new_empty().unwrap();
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        let marked = CellPos::parse_a1("A1").unwrap();
        book.set_input(SHEET, marked, "'10").unwrap();
        book.ignore_number_text(SHEET, &[marked], true).unwrap();
        let second = book.add_sheet().unwrap();
        book.set_input(second, CellPos::default(), "=2+1").unwrap();
        book.set_input(second, CellPos::parse_a1("B1").unwrap(), "undone")
            .unwrap();
        book.undo().unwrap();
        let before = [contents(&book, SHEET), contents(&book, second)];
        let depth = book.undo_depth();
        let scope = Scope::Sheets(vec![SHEET, second]);
        let mut cancels = 0;
        while matches!(
            replace_asking(cancels, &mut book, &scope),
            Replaced::Cancelled
        ) {
            let after = [contents(&book, SHEET), contents(&book, second)];
            assert!(after == before, "cancelled after {cancels} questions");
            assert_eq!(book.undo_depth(), depth);
            assert!(book.number_text_ignored(SHEET, marked));
            book.redo().unwrap();
            assert_eq!(input(&book, second, "B1"), "undone");
            book.undo().unwrap();
            cancels += 1;
        }
        // Between the two sheets, twice in the cells of the first, and around the evaluation.
        assert!(cancels >= 6, "{cancels}");
        assert_eq!(book.undo_depth(), depth + 1);
        assert_eq!(input(&book, second, "A1"), "=2+2/3");
        assert!(!book.number_text_ignored(SHEET, marked));
        book.undo().unwrap();
        assert!(book.number_text_ignored(SHEET, marked));
        assert!([contents(&book, SHEET), contents(&book, second)] == before);
    }

    #[test]
    fn a_rewritten_formula_keeps_the_named_style_of_its_cell_through_redo() {
        let mut book = book(&["=B1"]);
        book.set_input(SHEET, CellPos::parse_a1("B1").unwrap(), "$5")
            .unwrap();
        book.model
            .edit_keeping_cells(|model| model.on_apply_named_style("Percent"))
            .unwrap();
        let named = |book: &Workbook| {
            let workbook = &book.model.get_model().workbook;
            let cell = workbook.worksheets[0].sheet_data.get(1, 1).unwrap();
            workbook.styles.cell_xfs[cell.get_style() as usize].xf_id
        };
        let style = named(&book);
        assert_ne!(style, 0);
        replace_all(
            &mut book,
            &matcher("b1"),
            "B1*2",
            &Scope::Sheets(vec![SHEET]),
            ENGLISH_2026,
            &AtomicBool::new(false),
        )
        .1
        .unwrap();
        assert_eq!(input(&book, SHEET, "A1"), "=B1*2");
        assert_eq!(named(&book), style);
        book.undo().unwrap();
        assert_eq!(named(&book), style);
        book.redo().unwrap();
        assert_eq!(input(&book, SHEET, "A1"), "=B1*2");
        assert_eq!(named(&book), style);
    }

    #[test]
    fn replace_all_says_when_nothing_matches() {
        let mut book = book(&["South"]);
        let scope = Scope::Sheets(vec![SHEET]);
        let none = replace_all(
            &mut book,
            &matcher("north"),
            "x",
            &scope,
            ENGLISH_2026,
            &AtomicBool::new(false),
        );
        assert!(matches!(none.0, Replaced::NothingToReplace));
    }

    #[test]
    fn a_replace_all_at_its_memory_budget_is_written_and_one_byte_over_is_refused_whole() {
        let mut book = book(&["north", "=\"north\"", "south"]);
        let budget = replaced_bytes("up") + replaced_bytes("=\"up\"");
        let scope = Scope::Sheets(vec![SHEET]);
        let never = AtomicBool::new(false);
        let within = |book: &Workbook, budget: u64| {
            plan(
                book,
                &matcher("north"),
                "up",
                &scope,
                ENGLISH_2026,
                budget,
                &never,
            )
            .unwrap()
        };
        let depth = book.undo_depth();
        let over = within(&book, budget - 1);
        let (outcome, result) = write_plan(&mut book, over, &|| false);
        result.unwrap();
        assert!(matches!(outcome, Replaced::TooLarge { count: 2 }));
        assert_eq!(input(&book, SHEET, "A1"), "north");
        assert_eq!(book.undo_depth(), depth);
        let fits = within(&book, budget);
        let (outcome, result) = write_plan(&mut book, fits, &|| false);
        result.unwrap();
        assert!(matches!(
            outcome,
            Replaced::All {
                cells: 2,
                skipped: 0
            }
        ));
        assert_eq!(input(&book, SHEET, "A2"), "=\"up\"");
    }

    #[test]
    fn replace_all_keeps_to_the_selection() {
        let mut book = book(&["north", "north", "north"]);
        let scope = Scope::Selection(SHEET, vec![Range::parse_a1("A2:A3").unwrap()]);
        let (outcome, _) = replace_all(
            &mut book,
            &matcher("north"),
            "south",
            &scope,
            ENGLISH_2026,
            &AtomicBool::new(false),
        );
        assert!(matches!(
            outcome,
            Replaced::All {
                cells: 2,
                skipped: 0
            }
        ));
        assert_eq!(input(&book, SHEET, "A1"), "north");
        assert_eq!(input(&book, SHEET, "A3"), "south");
    }

    #[test]
    fn replace_one_writes_the_cell_and_lists_the_matches_left() {
        let mut book = book(&["North", "North lead"]);
        let search = Search {
            matcher: matcher("north"),
            look_in: LookIn::Formulas,
            order: SearchOrder::ByRows,
            scope: Scope::Sheets(vec![SHEET]),
            language: ENGLISH_2026.language,
        };
        let at = Found {
            sheet: SHEET,
            pos: CellPos::parse_a1("A1").unwrap(),
        };
        let outcome = replace_one(
            &mut book,
            at,
            "Upper",
            &search,
            ENGLISH_2026,
            &AtomicBool::new(false),
        );
        let Replaced::One { refused, next } = outcome else {
            panic!("{outcome:?}");
        };
        assert!(refused.is_none());
        let left: Vec<String> = next
            .unwrap()
            .found
            .iter()
            .map(|f| f.pos.to_string())
            .collect();
        assert_eq!(left, ["A2"]);
        assert_eq!(input(&book, SHEET, "A1"), "Upper");
    }
}

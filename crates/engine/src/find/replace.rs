use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ironcalc::base::Model;
use ironcalc::base::formatter::lexer::is_likely_date_number_format;
use zenkai_types::{CellPos, Range, SheetId};

use super::matcher::Rewrite;
use super::scan::{self, Cancelled};
use super::text::{CellText, Holds};
use super::{Found, Matcher, Matches, Scope, Search};
use crate::date_system::DateSystem;
use crate::error::EngineError;
use crate::rectangles::covering_rectangles;
use crate::text_convert::TargetFormat;
use crate::typed_entry::{CellWrite, typed_write};
use crate::workbook::{Engine, Workbook, check_input, col_i32, rejected, row_i32};
use crate::yearless_date::YearlessDates;

// Replace All refuses more cells than this whole rather than cutting the replace short.
pub const MAX_REPLACE_CELLS: usize = 100_000;

#[derive(Debug)]
pub enum Replaced {
    All {
        cells: usize,
        skipped: usize,
    },
    NothingToReplace,
    TooMany {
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
            Holds::Time => None,
            Holds::DateAndTime { after, time } => {
                let date = text.strip_suffix(after.as_str())?;
                let (value, format) = self.number(date.to_string())?;
                let is_date = format.is_some_and(|code| is_likely_date_number_format(&code));
                is_date.then(|| number_input(value + time))
            }
            Holds::Quoted => Some(CellWrite::keeping_format(format!("'{text}"))),
            // Kept as a formula even in a cell formatted as text, as Excel does.
            Holds::Formula if text.starts_with('=') => Some(CellWrite::keeping_format(text)),
            Holds::Formula | Holds::Constant => Some(self.typed(text, cell.format)),
            Holds::Date if text.starts_with('=') => Some(CellWrite::keeping_format(text)),
            // Excel leaves a date it cannot read back as text; a date never becomes text here.
            Holds::Date => self.number(text).map(|(value, _)| number_input(value)),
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

// A plain number leaves the format of the cell alone. The shortest text that reads back as the
// same value, so nothing of a time is lost.
fn number_input(value: f64) -> CellWrite {
    CellWrite::keeping_format(value.to_string())
}

type Writes = Vec<(CellPos, CellWrite)>;

struct Plan {
    sheets: Vec<(SheetId, Writes)>,
    // Every cell whose text would change, the skipped ones included.
    count: usize,
    skipped: usize,
}

// Every cell of the scope whose text changes; past the limit the cells are only counted.
fn plan(
    workbook: &Workbook,
    matcher: &Matcher,
    with: &str,
    scope: &Scope,
    dates: YearlessDates,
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
                (count.fetch_add(1, Ordering::Relaxed) < MAX_REPLACE_CELLS).then_some(write)
            }
        };
        let writes = scan::pick_cells(workbook, sheet, scope, dates.language, cancel, pick)?;
        sheets.push((sheet, writes));
    }
    Ok(Plan {
        sheets,
        count: count.into_inner(),
        skipped: skipped.into_inner(),
    })
}

// Writes one sheet's cells without evaluating and returns how many the engine refused, which
// are the formulas that would not parse.
fn write(workbook: &mut Workbook, sheet: SheetId, writes: Writes) -> Result<usize, EngineError> {
    let mut formatted: BTreeMap<String, Vec<CellPos>> = BTreeMap::new();
    let mut cells = Vec::with_capacity(writes.len());
    let mut inputs = Vec::with_capacity(writes.len());
    for (pos, CellWrite { input, format }) in writes {
        if let Some(code) = format {
            formatted.entry(code).or_default().push(pos);
        }
        cells.push(pos);
        inputs.push((row_i32(pos.row), col_i32(pos.col), input));
    }
    workbook.without_counting(|workbook| {
        formatted.into_iter().try_for_each(|(code, cells)| {
            covering_rectangles(cells)
                .into_iter()
                .try_for_each(|cells| workbook.set_number_format(sheet, cells, &code))
        })
    })?;
    for pos in &cells {
        workbook.log_bookkeeping(sheet, Range::single(*pos));
    }
    let refused = workbook
        .model
        .write_cells(sheet, &cells, |model| {
            model.set_user_inputs(sheet.0, &inputs)
        })
        .map_err(rejected);
    // Inside the edit group the step is not counted yet, so a mark forgotten after the write
    // still comes back with its undo. After an error any cell may be written.
    let written: Vec<CellPos> = match &refused {
        Ok(refused) if !refused.is_empty() => {
            let mut left = refused.iter().copied().peekable();
            cells
                .iter()
                .enumerate()
                .filter(|(index, _)| left.next_if_eq(index).is_none())
                .map(|(_, pos)| *pos)
                .collect()
        }
        _ => cells,
    };
    workbook.forget_scattered_ignores(sheet, &written);
    workbook.settled(refused).map(|refused| refused.len())
}

// Writes the cells as one undo step evaluated once, at its end. Returns how many cells the
// engine refused. A cancel is read between sheets.
fn write_all(
    workbook: &mut Workbook,
    sheets: Vec<(SheetId, Writes)>,
    cancel: &AtomicBool,
) -> Result<usize, EngineError> {
    if sheets.iter().all(|(_, writes)| writes.is_empty()) {
        return Ok(0);
    }
    workbook.as_one_undo_step(|workbook| {
        workbook
            .model
            .edit_keeping_cells(|model| model.pause_evaluation());
        let mut refused = 0;
        let written = tracing::info_span!("replace_write").in_scope(|| {
            for (sheet, writes) in sheets {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                refused += write(workbook, sheet, writes)?;
            }
            Ok(())
        });
        tracing::info_span!("replace_recalculate").in_scope(|| {
            workbook.model.edit_keeping_cells(|model| {
                model.resume_evaluation();
                model.evaluate();
            });
        });
        written.map(|()| refused)
    })
}

// Replace All as one undo step. A cancel before the write leaves the workbook untouched, and
// one that arrives while it writes takes the step back, so a cancelled replace never shows in
// the undo history.
pub fn replace_all(
    workbook: &mut Workbook,
    matcher: &Matcher,
    with: &str,
    scope: &Scope,
    dates: YearlessDates,
    cancel: &AtomicBool,
) -> (Replaced, Result<(), EngineError>) {
    let planned = tracing::info_span!("replace_scan")
        .in_scope(|| plan(workbook, matcher, with, scope, dates, cancel));
    let Ok(Plan {
        sheets,
        count,
        skipped,
    }) = planned
    else {
        return (Replaced::Cancelled, Ok(()));
    };
    if count == 0 {
        return (Replaced::NothingToReplace, Ok(()));
    }
    if count > MAX_REPLACE_CELLS {
        return (Replaced::TooMany { count }, Ok(()));
    }
    let depth = workbook.undo_depth();
    let written = write_all(workbook, sheets, cancel);
    let stopped = cancel.load(Ordering::Relaxed);
    if (stopped || written.is_err())
        && let Err(error) = workbook.take_back_past(depth)
    {
        return (Replaced::Failed(Leftover::Unknown), Err(error));
    }
    match written {
        Ok(_) if stopped => (Replaced::Cancelled, Ok(())),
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
        Err(error) => (Replaced::Failed(Leftover::Nothing), Err(error)),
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
    plan(workbook, &search.matcher, with, &cell, dates, &never)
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
        Some(plan) if plan.skipped == 0 => {
            match write_all(workbook, plan.sheets, &AtomicBool::new(false)) {
                Ok(0) => None,
                Ok(_) => Some(EngineError::NotReplaced),
                Err(error) => Some(error),
            }
        }
        _ => Some(EngineError::NotReplaced),
    };
    Replaced::One {
        refused,
        next: scan::search(workbook, search, cancel),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use zenkai_types::{CellPos, SheetId};

    use super::{MAX_REPLACE_CELLS, Replaced, replace_all, replace_one};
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

    // Raises the cancel when the recalculation after the write starts.
    struct CancelAfterWrite(Arc<AtomicBool>);

    impl tracing::Subscriber for CancelAfterWrite {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::Id {
            if span.metadata().name() == "replace_recalculate" {
                self.0.store(true, Ordering::Relaxed);
            }
            tracing::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::Id, _: &tracing::Id) {}
        fn event(&self, _: &tracing::Event<'_>) {}
        fn enter(&self, _: &tracing::Id) {}
        fn exit(&self, _: &tracing::Id) {}
    }

    #[test]
    fn a_replace_all_cancelled_after_it_wrote_takes_every_cell_back() {
        let mut book = book(&["North", "north lead", "=A1"]);
        let depth = book.undo_depth();
        let cancel = Arc::new(AtomicBool::new(false));
        let raised = CancelAfterWrite(cancel.clone());
        let (outcome, result) = tracing::subscriber::with_default(raised, || {
            replace_all(
                &mut book,
                &matcher("north"),
                "Upper",
                &Scope::Sheets(vec![SHEET]),
                ENGLISH_2026,
                &cancel,
            )
        });
        assert!(result.is_ok());
        assert!(cancel.load(Ordering::Relaxed));
        assert!(matches!(outcome, Replaced::Cancelled), "{outcome:?}");
        assert_eq!(input(&book, SHEET, "A1"), "North");
        assert_eq!(input(&book, SHEET, "A2"), "north lead");
        assert_eq!(
            book.cell(SHEET, CellPos::parse_a1("A3").unwrap()).text,
            "North"
        );
        assert_eq!(book.undo_depth(), depth);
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
    fn replace_all_says_when_nothing_matches_or_too_much_does() {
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
        let rows = vec![vec!["a".to_string()]; MAX_REPLACE_CELLS + 1];
        book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
        let depth = book.undo_depth();
        let many = replace_all(
            &mut book,
            &matcher("a"),
            "b",
            &scope,
            ENGLISH_2026,
            &AtomicBool::new(false),
        );
        assert!(matches!(many.0, Replaced::TooMany { count } if count == MAX_REPLACE_CELLS + 1));
        assert_eq!(book.undo_depth(), depth);
    }

    #[test]
    fn replace_all_keeps_to_the_selection() {
        let mut book = book(&["north", "north", "north"]);
        let scope = Scope::Selection(SHEET, vec![zenkai_types::Range::parse_a1("A2:A3").unwrap()]);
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

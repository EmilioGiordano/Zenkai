use std::sync::atomic::{AtomicBool, Ordering};

use zenkai_types::{CellPos, SheetId};

use super::matcher::Rewrite;
use super::scan::{self, Cancelled};
use super::{Found, LookIn, Matcher, Matches, Scope, Search};
use crate::error::EngineError;
use crate::workbook::{Engine, Workbook};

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

type Plan = Vec<(SheetId, Vec<(CellPos, String)>)>;

struct Planned {
    plan: Plan,
    // Every cell whose input would change, the ones too long to write included.
    count: usize,
    too_long: usize,
}

// Every cell of the scope whose input changes; past the limit the cells are only counted.
fn plan(
    workbook: &Workbook,
    matcher: &Matcher,
    with: &str,
    scope: &Scope,
    cancel: &AtomicBool,
) -> Result<Planned, Cancelled> {
    let (mut count, mut too_long) = (0, 0);
    let mut plan = Vec::new();
    for &sheet in scope.sheets() {
        let mut cells = Vec::new();
        scan::each_cell(workbook, sheet, LookIn::Formulas, cancel, |pos, text| {
            if !scope.covers(pos) {
                return;
            }
            match matcher.rewrite(text, with) {
                Rewrite::Unchanged => {}
                Rewrite::TooLong => {
                    count += 1;
                    too_long += 1;
                }
                Rewrite::Text(replaced) => {
                    count += 1;
                    if count <= MAX_REPLACE_CELLS {
                        cells.push((pos, replaced));
                    }
                }
            }
        })?;
        plan.push((sheet, cells));
    }
    Ok(Planned {
        plan,
        count,
        too_long,
    })
}

// The engine refuses a whole batch for one cell it cannot take (a formula past its limits, a
// cell inside an array) without writing that cell; halving finds those cells while the rest
// are written in few calls. Returns how many were skipped.
fn write(
    workbook: &mut Workbook,
    sheet: SheetId,
    cells: &[(CellPos, String)],
) -> Result<usize, EngineError> {
    match workbook.set_scattered_inputs(sheet, cells) {
        Ok(()) => Ok(0),
        Err(EngineError::Rejected(_)) if cells.len() == 1 => Ok(1),
        Err(EngineError::Rejected(_)) => {
            let (first, second) = cells.split_at(cells.len() / 2);
            Ok(write(workbook, sheet, first)? + write(workbook, sheet, second)?)
        }
        Err(error) => Err(error),
    }
}

// Replace All as one undo step. A cancel before the write leaves the workbook untouched, and
// one that arrives while it writes takes the step back, so a cancelled replace never shows in
// the undo history.
pub fn replace_all(
    workbook: &mut Workbook,
    matcher: &Matcher,
    with: &str,
    scope: &Scope,
    cancel: &AtomicBool,
) -> (Replaced, Result<(), EngineError>) {
    let Ok(Planned {
        plan,
        count,
        too_long,
    }) = tracing::info_span!("replace_scan")
        .in_scope(|| plan(workbook, matcher, with, scope, cancel))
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
    let written = workbook.as_one_undo_step(|workbook| {
        let mut refused = 0;
        for (sheet, cells) in &plan {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            refused +=
                tracing::info_span!("replace_write").in_scope(|| write(workbook, *sheet, cells))?;
        }
        Ok(refused)
    });
    let stopped = cancel.load(Ordering::Relaxed);
    if (stopped || written.is_err())
        && let Err(error) = workbook.take_back_past(depth)
    {
        return (Replaced::Failed(Leftover::Unknown), Err(error));
    }
    match written {
        Ok(_) if stopped => (Replaced::Cancelled, Ok(())),
        Ok(refused) => (
            Replaced::All {
                cells: count - refused - too_long,
                skipped: refused + too_long,
            },
            Ok(()),
        ),
        Err(error) => (Replaced::Failed(Leftover::Nothing), Err(error)),
    }
}

// Replace (one): writes the active cell, then finds the matches left so the next one can be
// selected. A refused write leaves the cell as it was and still moves on.
pub fn replace_one(
    workbook: &mut Workbook,
    at: Found,
    text: &str,
    search: &Search,
    cancel: &AtomicBool,
) -> Replaced {
    let refused = workbook.set_input(at.sheet, at.pos, text).err();
    Replaced::One {
        refused,
        next: scan::search(workbook, search, cancel),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use zenkai_types::{CellPos, SheetId};

    use super::{MAX_REPLACE_CELLS, Replaced, replace_all, replace_one};
    use crate::find::{Case, Extent, Found, LookIn, Matcher, Scope, Search, SearchOrder};
    use crate::workbook::{Engine, Workbook};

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
            &AtomicBool::new(true),
        );
        assert!(result.is_ok());
        assert!(matches!(outcome, Replaced::Cancelled));
        assert_eq!(input(&book, SHEET, "A1"), "North");
        assert_eq!(book.undo_depth(), depth);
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
        };
        let at = Found {
            sheet: SHEET,
            pos: CellPos::parse_a1("A1").unwrap(),
        };
        let outcome = replace_one(&mut book, at, "Upper", &search, &AtomicBool::new(false));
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

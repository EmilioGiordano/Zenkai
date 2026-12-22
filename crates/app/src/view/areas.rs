use gpui_kit::*;
use zenkai_engine::{EngineError, Workbook};
use zenkai_grid::{spans_all_columns, spans_all_rows};
use zenkai_i18n::t;
use zenkai_types::Range;

use super::{Severity, Workspace};

// What the cells of all the areas together may add up to. The engine limits each range on
// its own (1,000,000 cells to fill or put borders on, 1,048,576 to style); this is the
// smaller one, applied to the sum so that many areas cannot add up past it.
const MAX_CELLS_ACROSS_AREAS: u64 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Budget {
    // Styling and borders: whole rows and whole columns are stored as one style per line,
    // so they cost no cells.
    Styled,
    // Ctrl+Enter writes every cell of the areas.
    Filled,
    // Clearing and hiding follow the contents, not the size of the selection.
    Unlimited,
}

pub(super) fn total_cells(areas: &[Range], budget: Budget) -> u64 {
    match budget {
        Budget::Unlimited => 0,
        Budget::Filled => areas.iter().map(|area| area.cell_count()).sum(),
        Budget::Styled => areas
            .iter()
            .filter(|area| !whole_line(area))
            .map(|area| area.cell_count())
            .sum(),
    }
}

fn whole_line(area: &Range) -> bool {
    spans_all_rows(area) || spans_all_columns(area)
}

// One area is left to the engine, which knows how much of it is worth writing; several
// are refused as a whole before anything is written.
pub(super) fn within_budget(areas: &[Range], budget: Budget) -> Result<(), EngineError> {
    if areas.len() > 1 && total_cells(areas, budget) > MAX_CELLS_ACROSS_AREAS {
        return Err(match budget {
            Budget::Styled => EngineError::StyleTooManyCells,
            Budget::Filled | Budget::Unlimited => EngineError::FillTooManyCells,
        });
    }
    Ok(())
}

// The only undo scope of a command over several areas: everything `body` writes is one
// undo step, and when it fails what it wrote is taken back, so a command never leaves
// some areas changed and others not. No undo step may be open when this is called, or the
// step cannot be taken back.
pub(super) fn in_areas_step(
    wb: &mut Workbook,
    areas: &[Range],
    budget: Budget,
    body: impl FnOnce(&mut Workbook) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    within_budget(areas, budget)?;
    let depth = wb.undo_depth();
    let applied = wb.as_one_undo_step(body);
    if applied.is_err() {
        wb.take_back_past(depth)?;
    }
    applied
}

pub(super) fn in_every_area(
    wb: &mut Workbook,
    areas: &[Range],
    budget: Budget,
    mut apply: impl FnMut(&mut Workbook, Range) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    in_areas_step(wb, areas, budget, |wb| {
        areas.iter().try_for_each(|area| apply(wb, *area))
    })
}

impl Workspace {
    // Every selected area, the one holding the active cell first: for the commands Excel
    // applies to all of them. The others go through `single_area` or `refuse_several_areas`.
    pub(super) fn selected_areas(&self, cx: &App) -> Vec<Range> {
        self.grid.read(cx).selected_areas()
    }

    // The area holding the active cell, for what is about the active cell and not about
    // the commands the selection is applied to.
    pub(super) fn primary_area(&self, cx: &App) -> Range {
        self.grid.read(cx).selection().range()
    }

    // For the commands Excel refuses on several areas: the only area, or a notice and no
    // command at all, so nothing ever acts on one area while all are highlighted.
    pub(super) fn single_area(&mut self, cx: &mut Context<Self>) -> Option<Range> {
        if self.refuse_several_areas(cx) {
            return None;
        }
        Some(self.primary_area(cx))
    }

    // The grid keeps its selection while a text, PDF or notes tab is on screen; no sheet is
    // there to act on, so a refusal would be about areas nothing reads.
    pub(super) fn refuse_several_areas(&mut self, cx: &mut Context<Self>) -> bool {
        if self.documents.sheet_on_screen().is_none()
            || self.grid.read(cx).selected_areas().len() < 2
        {
            return false;
        }
        self.notify(Severity::Warning, t!("notice.multiple_selections"), cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Engine, EngineError, Workbook};
    use zenkai_types::{CellPos, Range, SheetId, StyleChange};

    use super::{Budget, in_areas_step, in_every_area, total_cells, within_budget};
    use crate::whole_history;

    const SHEET: SheetId = SheetId(0);

    fn area(text: &str) -> Range {
        Range::parse_a1(text).unwrap()
    }

    fn is_bold(book: &Workbook, a1: &str) -> bool {
        book.cell(SHEET, CellPos::parse_a1(a1).unwrap()).style.bold
    }

    fn bold(book: &mut Workbook, range: Range) -> Result<(), EngineError> {
        book.apply_style(SHEET, range, StyleChange::Bold(true))
    }

    #[test]
    fn whole_rows_and_columns_cost_no_cells_when_styling_but_do_when_filling() {
        let areas = [area("A1:A10"), area("C1:C1048576"), area("A5:XFD5")];
        assert_eq!(total_cells(&areas, Budget::Styled), 10);
        assert_eq!(total_cells(&areas, Budget::Filled), 10 + 1_048_576 + 16_384);
        assert_eq!(total_cells(&areas, Budget::Unlimited), 0);
    }

    #[test]
    fn several_areas_are_refused_when_their_sum_passes_the_limit() {
        let under = [area("A1:A500000"), area("C1:C500000")];
        let over = [area("A1:A500000"), area("C1:C500001")];
        assert!(within_budget(&under, Budget::Styled).is_ok());
        assert!(matches!(
            within_budget(&over, Budget::Styled),
            Err(EngineError::StyleTooManyCells)
        ));
        assert!(matches!(
            within_budget(&over, Budget::Filled),
            Err(EngineError::FillTooManyCells)
        ));
        assert!(within_budget(&over, Budget::Unlimited).is_ok());
    }

    #[test]
    fn one_area_is_left_to_the_engine_whatever_its_size() {
        assert!(within_budget(&[area("A1:Z100000")], Budget::Filled).is_ok());
    }

    #[test]
    fn an_over_budget_command_writes_nothing_and_leaves_no_undo_step() {
        let mut book = Workbook::new_empty().unwrap();
        let areas = [area("A1:A2"), area("C1:E500000")];
        let depth = book.undo_depth();
        let refused = in_every_area(&mut book, &areas, Budget::Styled, |book, range| {
            bold(book, range)
        });
        assert!(matches!(refused, Err(EngineError::StyleTooManyCells)));
        assert!(!is_bold(&book, "A1"));
        assert_eq!(book.undo_depth(), depth);
    }

    #[test]
    fn every_area_is_written_in_one_undo_step() {
        let mut book = Workbook::new_empty().unwrap();
        let areas = [area("A1:A2"), area("C1:C2")];
        let depth = book.undo_depth();
        in_every_area(&mut book, &areas, Budget::Styled, |book, range| {
            bold(book, range)
        })
        .unwrap();
        assert!(is_bold(&book, "A2") && is_bold(&book, "C1"));
        assert_eq!(book.undo_depth(), depth + 1);
        book.undo().unwrap();
        assert!(!is_bold(&book, "A1") && !is_bold(&book, "C2"));
    }

    #[test]
    fn a_failure_in_a_later_area_takes_back_the_earlier_ones_and_leaves_no_step() {
        let mut book = Workbook::new_empty().unwrap();
        whole_history::fill(&mut book);
        let areas = [area("A1:A2"), area("C1:C2")];
        let depth = book.undo_depth();
        let failed = in_every_area(&mut book, &areas, Budget::Styled, |book, range| {
            bold(book, range)?;
            if range == areas[1] {
                return Err(EngineError::FillTooManyCells);
            }
            Ok(())
        });
        assert!(failed.is_err());
        assert!(!is_bold(&book, "A1") && !is_bold(&book, "A2"));
        assert!(!is_bold(&book, "C1"));
        assert_eq!(book.undo_depth(), depth);
        whole_history::assert_whole(&mut book);
    }

    #[test]
    fn a_body_that_writes_more_than_the_areas_is_taken_back_with_them() {
        let mut book = Workbook::new_empty().unwrap();
        let areas = [area("A1:A2"), area("C1:C2")];
        let depth = book.undo_depth();
        let failed = in_areas_step(&mut book, &areas, Budget::Styled, |book| {
            for range in areas {
                bold(book, range)?;
            }
            book.set_input(SHEET, CellPos::parse_a1("E1").unwrap(), "7")?;
            Err(EngineError::FillTooManyCells)
        });
        assert!(failed.is_err());
        assert!(!is_bold(&book, "A1") && !is_bold(&book, "C2"));
        assert_eq!(book.input(SHEET, CellPos::parse_a1("E1").unwrap()), "");
        assert_eq!(book.undo_depth(), depth);
    }
}

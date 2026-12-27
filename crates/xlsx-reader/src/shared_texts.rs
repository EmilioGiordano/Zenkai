use std::collections::HashMap;

use ironcalc::base::expressions::shifted_text::shifted_text;

use crate::ReadError;
use crate::formulas::Converted;
use crate::limits::Usage;
use crate::shapes::Sharing;
use crate::sheet_data::{FormulaEvent, FormulaJob, SheetCells};
use crate::stream::Budgets;

// A formula that does not parse is stored as its text, which holds for no other cell, so each
// follower of a shared one gets a job of its own. Gives how many jobs each sheet had, for the
// caller to convert the ones after them, or None when no sheet has more.
pub(crate) fn split_unparsed(
    sheets: &mut [SheetCells],
    converted: &Converted,
    budgets: &Budgets,
) -> Result<Option<Vec<usize>>, ReadError> {
    let mut had = Vec::with_capacity(sheets.len());
    let mut any = false;
    for (cells, ids) in sheets.iter_mut().zip(&converted.per_sheet) {
        had.push(cells.jobs.len());
        let mut anchors = HashMap::new();
        for (event, slot) in cells.events.iter_mut().zip(&cells.formula_cells) {
            match event {
                FormulaEvent::Convert { .. } => {}
                FormulaEvent::SharedAnchor { si, job } => {
                    if ids.get(*job).is_some_and(|id| converted.is_cell_text(*id)) {
                        anchors.insert(*si, (*job, *slot));
                    }
                }
                FormulaEvent::SharedChild { si } => {
                    let Some((anchor, first)) = anchors.get(si) else {
                        continue;
                    };
                    let text = shifted_text(
                        &cells.jobs[*anchor].text,
                        slot.row - first.row,
                        slot.column - first.column,
                    );
                    budgets.check_usage(Usage {
                        shapes: 1,
                        bytes: text.len() as u64,
                        ..Usage::default()
                    })?;
                    *event = FormulaEvent::Convert {
                        job: cells.jobs.len(),
                    };
                    cells.jobs.push(FormulaJob {
                        text,
                        row: slot.row,
                        column: slot.column,
                        array: false,
                        sharing: Sharing::PerCell,
                    });
                    any = true;
                }
            }
        }
    }
    Ok(any.then_some(had))
}

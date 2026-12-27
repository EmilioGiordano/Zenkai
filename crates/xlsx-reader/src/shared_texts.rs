use std::collections::HashMap;

use ironcalc::base::expressions::shifted_text::SharedTexts;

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
    let mut texts = SharedTexts::default();
    for (sheet, cells) in sheets.iter_mut().enumerate() {
        had.push(cells.jobs.len());
        let mut anchors = HashMap::new();
        for (event, slot) in cells.events.iter_mut().zip(&cells.formula_cells) {
            match event {
                FormulaEvent::Convert { .. } => {}
                FormulaEvent::SharedAnchor { si, job } => {
                    if converted.cell_texts.contains(&(sheet, *job)) {
                        anchors.insert(*si, (*job, *slot));
                    } else {
                        anchors.remove(si);
                    }
                }
                FormulaEvent::SharedChild { si } => {
                    let Some((anchor, first)) = anchors.get(si) else {
                        continue;
                    };
                    let text = texts
                        .shifted(
                            &cells.jobs[*anchor].text,
                            slot.row - first.row,
                            slot.column - first.column,
                        )
                        .map_err(ReadError::Unsafe)?;
                    // The job, the converted text and the stored one are alive together.
                    budgets.check_usage(Usage {
                        shapes: 1,
                        bytes: 3 * text.len() as u64,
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

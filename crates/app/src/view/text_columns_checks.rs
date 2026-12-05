use zenkai_engine::Engine;
use zenkai_grid::Selection;
use zenkai_i18n::t;
use zenkai_types::{MAX_COLS, MAX_ROWS, Range};

use super::Severity;
use super::remove_duplicates::Origin;
use crate::document::Document;

pub(super) struct Source {
    pub(super) range: Range,
    pub(super) whole_column: bool,
    pub(super) origin: Origin,
}

pub(super) struct Refusal {
    pub(super) severity: Severity,
    pub(super) text: String,
}

fn refuse(severity: Severity, text: impl Into<String>) -> Refusal {
    Refusal {
        severity,
        text: text.into(),
    }
}

pub(super) fn check_selection(
    document: &Document,
    selection: Selection,
) -> Result<Source, Refusal> {
    if document.read_only {
        return Err(refuse(Severity::Warning, t!("notice.read_only_refused")));
    }
    let Some(workbook) = document.workbook().filter(|_| !document.has_pending()) else {
        return Err(refuse(Severity::Warning, t!("notice.still_calculating")));
    };
    let chosen = selection.range();
    if chosen.cols() != 1 {
        let text = if chosen.cols() == MAX_COLS {
            t!("ttc.refuse.whole_row")
        } else {
            t!("ttc.refuse.multi_column")
        };
        return Err(refuse(Severity::Warning, text));
    }
    let sheet = document.sheet;
    let Some(range) = chosen.clip_to(workbook.used_end(sheet)) else {
        return Err(refuse(Severity::Info, t!("ttc.refuse.empty")));
    };
    let whole_column = chosen.rows() == MAX_ROWS;
    if workbook.filled_cells_within(sheet, range, 1).is_empty() {
        return Err(refuse(Severity::Info, t!("ttc.refuse.empty")));
    }
    if let Some(merged) = workbook
        .merged(sheet)
        .into_iter()
        .find(|merged| merged.intersects(&range))
    {
        return Err(refuse(
            Severity::Warning,
            t!("ttc.refuse.merged", range = merged.to_string()),
        ));
    }
    match workbook.text_to_columns_filtered(sheet, range) {
        Ok(false) => {}
        Ok(true) if whole_column => {
            return Err(refuse(
                Severity::Warning,
                t!(
                    "ttc.refuse.hidden_in_column",
                    col = range.start.col.letters(),
                    range = range.to_string()
                ),
            ));
        }
        _ => return Err(refuse(Severity::Warning, t!("ttc.refuse.filtered"))),
    }
    Ok(Source {
        range,
        whole_column,
        origin: Origin::of(document, selection),
    })
}

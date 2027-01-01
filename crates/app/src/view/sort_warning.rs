use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, ColIdx, MAX_COLS, Range, SheetId};

use super::remove_duplicates::Origin;
use super::{Severity, Workspace, sort_verdict};
use crate::document::Document;

const EXPAND: usize = 0;
const CONTINUE: usize = 1;

#[derive(Clone, Copy)]
pub(super) struct SelectionSort {
    pub(super) sheet: SheetId,
    pub(super) range: Range,
    pub(super) key: ColIdx,
    pub(super) descending: bool,
}

// The first answer is the one Enter gives, and Esc gives the cancel one.
fn answers() -> [PromptButton; 3] {
    [
        PromptButton::new(t!("sort.warning.expand")),
        PromptButton::new(t!("sort.warning.continue")),
        PromptButton::cancel(t!("button.cancel")),
    ]
}

fn chosen(answer: Option<usize>, selected: Range, expanded: Range) -> Option<Range> {
    match answer {
        Some(EXPAND) => Some(expanded),
        Some(CONTINUE) => Some(selected),
        _ => None,
    }
}

// The last of `columns` before the first blank one.
fn reach(
    columns: impl Iterator<Item = u16>,
    filled: impl Fn(ColIdx) -> Result<bool, EngineError>,
) -> Result<Option<ColIdx>, EngineError> {
    let mut reached = None;
    for col in columns.map(|col| ColIdx::clamped(i64::from(col))) {
        if !filled(col)? {
            break;
        }
        reached = Some(col);
    }
    Ok(reached)
}

// `range` with the columns beside it, up to one that is blank in all its rows. `None` when
// there is nothing right beside it.
fn with_columns_beside(
    workbook: &Workbook,
    sheet: SheetId,
    range: Range,
) -> Result<Option<Range>, EngineError> {
    let (start, end) = (range.start, range.end);
    let filled = |col| {
        let cells = Range::new(CellPos::new(start.row, col), CellPos::new(end.row, col));
        workbook.any_contents_within(sheet, cells)
    };
    let left = reach((0..start.col.get()).rev(), filled)?;
    let right = reach(end.col.get() + 1..MAX_COLS, filled)?;
    Ok((left.is_some() || right.is_some()).then(|| {
        Range::new(
            CellPos::new(start.row, left.unwrap_or(start.col)),
            CellPos::new(end.row, right.unwrap_or(end.col)),
        )
    }))
}

impl Workspace {
    pub(super) fn sort_selection(
        &mut self,
        sort: SelectionSort,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectionSort {
            sheet,
            range,
            key,
            descending,
        } = sort;
        if range.rows() < 2 {
            self.sort_range(sheet, range, key, descending, window, cx);
            return;
        }
        if self
            .documents
            .sheet_on_screen()
            .is_some_and(Document::has_pending)
        {
            self.sort_after_pending_edits(sort, window, cx);
            return;
        }
        self.read_sheet_then(
            window,
            cx,
            sort_verdict,
            move |workbook, sheet| with_columns_beside(workbook, sheet, range),
            move |this, expanded, window, cx| match expanded {
                Some(expanded) => this.ask_before_sort(sort, expanded, window, cx),
                None => this.sort_range(sheet, range, key, descending, window, cx),
            },
        );
    }

    // The data beside can only be looked for once those edits end, when it is late to ask.
    fn sort_after_pending_edits(
        &mut self,
        sort: SelectionSort,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_on(sort.sheet, window, cx, move |workbook, sheet| {
            if with_columns_beside(workbook, sheet, sort.range)?.is_some() {
                let refused = t!("sort.warning.still_calculating");
                return Err(EngineError::Rejected(refused.to_string()));
            }
            workbook.sort(sheet, sort.range, sort.key, sort.descending)
        });
    }

    fn ask_before_sort(
        &mut self,
        sort: SelectionSort,
        expanded: Range,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        let asked = Origin::of(document, self.grid.read(cx).selection());
        let answer = self.ask(
            PromptLevel::Warning,
            t!("sort.warning.title"),
            Some(t!("sort.warning.detail")),
            &answers(),
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let Some(range) = chosen(answer.await, sort.range, expanded) else {
                return;
            };
            let update = this.update_in(cx, |this, window, cx| {
                this.sort_as_answered(asked, sort, range, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed during the sort question");
            }
        })
        .detach();
    }

    fn sort_as_answered(
        &mut self,
        asked: Origin,
        sort: SelectionSort,
        range: Range,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sheet_unchanged = self
            .documents
            .sheet_on_screen()
            .is_some_and(|document| asked.is_current(document));
        let selection_unchanged = self.grid.read(cx).selection() == asked.before
            && self.selected_areas(cx) == [sort.range];
        if !sheet_unchanged || !selection_unchanged {
            self.notify(Severity::Warning, t!("sort.warning.stale"), cx);
            return;
        }
        // Excel selects the expanded range. Here that would move the active cell, always a corner
        // of the selection, and the next sort would take another column as its key.
        self.sort_range(sort.sheet, range, sort.key, sort.descending, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Engine, Workbook};
    use zenkai_i18n::t;
    use zenkai_types::{CellPos, Range, SheetId};

    use super::{CONTINUE, EXPAND, answers, chosen, with_columns_beside};

    const SHEET: SheetId = SheetId(0);

    fn at(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    #[test]
    fn enter_expands_and_esc_cancels() {
        let answers = answers();
        assert_eq!(EXPAND, 0, "the first answer is the one Enter gives");
        assert_eq!(answers[EXPAND].label().as_ref(), t!("sort.warning.expand"));
        assert_eq!(
            answers[CONTINUE].label().as_ref(),
            t!("sort.warning.continue")
        );
        let cancels = answers.each_ref().map(|answer| answer.is_cancel());
        assert_eq!(cancels, [false, false, true]);
    }

    #[test]
    fn only_expand_and_continue_sort() {
        let (selected, expanded) = (range("B1:B3"), range("A1:C3"));
        let sorted = |answer| chosen(answer, selected, expanded);
        assert_eq!(sorted(Some(EXPAND)), Some(expanded));
        assert_eq!(sorted(Some(CONTINUE)), Some(selected));
        assert_eq!(sorted(Some(2)), None);
        // The question was closed without an answer.
        assert_eq!(sorted(None), None);
    }

    #[test]
    fn the_columns_beside_are_found_up_to_a_blank_one_and_the_edges_of_the_sheet() {
        let mut book = Workbook::new_empty().unwrap();
        for cell in ["A900000", "B7", "E2", "XFD3"] {
            book.set_input(SHEET, at(cell), "x").unwrap();
        }
        let beside = |cells| with_columns_beside(&book, SHEET, range(cells)).unwrap();
        assert_eq!(beside("C1:C1048576"), Some(range("A1:C1048576")));
        assert_eq!(beside("C1:C100"), Some(range("B1:C100")));
        assert_eq!(beside("C8:C100"), None);
        assert_eq!(beside("D1:D3"), Some(range("D1:E3")));
        assert_eq!(beside("XFC1:XFC9"), Some(range("XFC1:XFD9")));
        assert_eq!(beside("A1:XFD9"), None);
    }
}

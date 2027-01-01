use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{ColIdx, Range, SheetId};

use super::remove_duplicates::Origin;
use super::{Severity, Workspace, sort_verdict};
use crate::document::Document;
use crate::region::used_region_of;

#[derive(Clone, Copy)]
pub(super) struct SelectionSort {
    pub(super) sheet: SheetId,
    pub(super) range: Range,
    pub(super) key: ColIdx,
    pub(super) descending: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Around {
    Nothing,
    Block(Range),
    // There is data, too scattered to find where it ends.
    Scattered,
}

// Each answer with the range it sorts. The first one is the one Enter gives, and Esc gives the
// cancel one.
fn answers(selected: Range, block: Option<Range>) -> Vec<(PromptButton, Option<Range>)> {
    let expand = block.map(|block| {
        let button = PromptButton::new(t!("sort.warning.expand"));
        (button, Some(block))
    });
    let others = [
        (
            PromptButton::new(t!("sort.warning.continue")),
            Some(selected),
        ),
        (PromptButton::cancel(t!("button.cancel")), None),
    ];
    expand.into_iter().chain(others).collect()
}

// Excel asks only for the cells of one column or one row, and expanding takes the whole block
// of data around them, across the blank rows that a selected column crosses.
fn block_around(workbook: &Workbook, sheet: SheetId, range: Range) -> Result<Around, EngineError> {
    if range.rows() > 1 && range.cols() > 1 {
        return Ok(Around::Nothing);
    }
    let used_end = workbook.used_end(sheet);
    let Some(used) = range.clip_to(used_end) else {
        return Ok(Around::Nothing);
    };
    let contents = workbook.contents(sheet)?;
    Ok(
        match used_region_of(used, used_end, |pos| contents(pos).is_filled()) {
            None => Around::Scattered,
            Some(block) if block == used => Around::Nothing,
            Some(block) => Around::Block(block),
        },
    )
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
            move |workbook, sheet| block_around(workbook, sheet, range),
            move |this, around, window, cx| match around {
                Around::Block(block) => this.ask_before_sort(sort, Some(block), window, cx),
                Around::Scattered => this.ask_before_sort(sort, None, window, cx),
                Around::Nothing => this.sort_range(sheet, range, key, descending, window, cx),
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
            if block_around(workbook, sheet, sort.range)? != Around::Nothing {
                let refused = t!("sort.warning.still_calculating");
                return Err(EngineError::Rejected(refused.to_string()));
            }
            if sort.range.rows() < 2 {
                let refused = t!("notice.nothing_to_sort");
                return Err(EngineError::Rejected(refused.to_string()));
            }
            workbook.sort(sheet, sort.range, sort.key, sort.descending)
        });
    }

    fn ask_before_sort(
        &mut self,
        sort: SelectionSort,
        block: Option<Range>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        let asked = Origin::of(document, self.grid.read(cx).selection());
        let detail = match block {
            Some(_) => t!("sort.warning.detail"),
            None => t!("sort.warning.scattered"),
        };
        let (buttons, ranges): (Vec<_>, Vec<_>) = answers(sort.range, block).into_iter().unzip();
        let answer = self.ask(
            PromptLevel::Warning,
            t!("sort.warning.title"),
            Some(detail),
            &buttons,
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            // `None` too when the question was closed without an answer.
            let chosen = answer.await.and_then(|answer| *ranges.get(answer)?);
            let Some(range) = chosen else {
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

    use super::{Around, answers, block_around};

    const SHEET: SheetId = SheetId(0);

    fn at(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn offered(block: Option<Range>) -> Vec<(String, bool, Option<Range>)> {
        answers(range("B1:B3"), block)
            .into_iter()
            .map(|(button, sorts)| (button.label().to_string(), button.is_cancel(), sorts))
            .collect()
    }

    #[test]
    fn enter_expands_and_esc_cancels() {
        let (selected, block) = (range("B1:B3"), range("A1:C3"));
        let expand = (t!("sort.warning.expand").to_string(), false, Some(block));
        let proceed = (
            t!("sort.warning.continue").to_string(),
            false,
            Some(selected),
        );
        let cancel = (t!("button.cancel").to_string(), true, None);
        let without_block = [proceed.clone(), cancel.clone()];
        assert_eq!(offered(Some(block)), [expand, proceed, cancel]);
        assert_eq!(offered(None), without_block);
    }

    #[test]
    fn only_one_column_or_one_row_finds_the_block_around_it() {
        let mut book = Workbook::new_empty().unwrap();
        for cell in ["A1", "B1", "C1", "A2", "B2", "B3", "C4", "E2", "B9"] {
            book.set_input(SHEET, at(cell), "x").unwrap();
        }
        let around = |cells| block_around(&book, SHEET, range(cells)).unwrap();
        for cells in ["B2:B3", "A2:B2", "A3:A4"] {
            assert_eq!(around(cells), Around::Block(range("A1:C4")), "{cells}");
        }
        // The rows selected past a blank one are sorted too.
        assert_eq!(around("B1:B1048576"), Around::Block(range("A1:C9")));
        for cells in ["A1:B2", "B2:C4", "A1:C1048576", "B9:B12", "A7:E7", "G1:G5"] {
            assert_eq!(around(cells), Around::Nothing, "{cells}");
        }
    }
}

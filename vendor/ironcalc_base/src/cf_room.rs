use crate::cf_index::CfIndex;
use crate::cf_results::{CfResults, Given};
use crate::kept_bytes::Kept;
use crate::open_budget::{bytes_for_rules, production_budget_bytes};

// What the workbook keeps is counted again once one in this many of its cells was written, so an
// edit of one cell reads no other, and counting costs in proportion to what was written.
const CELLS_PER_WRITTEN: usize = 8;

/// How many bytes the rules of the workbook and what they give to its cells may take.
#[derive(Default)]
pub(crate) struct CfRoom {
    // None until the first rule of a workbook that was not opened with a budget.
    budget: Option<u64>,
    // What the budget leaves beside what the workbook keeps. None when that is to be counted.
    left_by_workbook: Option<u64>,
    counted_cells: usize,
    written_cells: usize,
    // What the undo and redo steps take, which the next count adds to what the workbook keeps.
    history: u64,
    lowered_to: Option<u64>,
    used: u64,
}

impl CfRoom {
    pub(crate) fn within(budget_bytes: u64) -> CfRoom {
        CfRoom {
            budget: Some(budget_bytes),
            ..CfRoom::default()
        }
    }

    pub(crate) fn lower_limit(&mut self, limit: u64) {
        self.lowered_to = Some(self.lowered_to.map_or(limit, |held| held.min(limit)));
    }

    pub(crate) fn set_history(&mut self, bytes: u64) {
        self.history = bytes;
    }

    pub(crate) fn add_written(&mut self, cells: usize) {
        self.written_cells = self.written_cells.saturating_add(cells);
        if self.written_cells > self.counted_cells / CELLS_PER_WRITTEN {
            self.count_again();
        }
    }

    pub(crate) fn count_again(&mut self) {
        self.left_by_workbook = None;
    }

    pub(crate) fn is_counted(&self) -> bool {
        self.left_by_workbook.is_some()
    }

    pub(crate) fn count(&mut self, kept: Kept) {
        let budget = *self.budget.get_or_insert_with(production_budget_bytes);
        let bytes = kept.bytes.saturating_add(self.history);
        self.left_by_workbook = Some(bytes_for_rules(budget, bytes));
        self.counted_cells = kept.cells;
        self.written_cells = 0;
    }

    fn limit(&self) -> u64 {
        let limits = [self.left_by_workbook, self.lowered_to];
        limits.into_iter().flatten().min().unwrap_or(u64::MAX)
    }

    pub(crate) fn is_over(&self) -> bool {
        self.used > self.limit()
    }

    pub(crate) fn start(&mut self) {
        self.used = 0;
    }

    #[cfg(test)]
    pub(crate) fn used(&self) -> u64 {
        self.used
    }

    #[cfg(test)]
    pub(crate) fn written_cells(&self) -> usize {
        self.written_cells
    }

    pub(crate) fn left(&self) -> u64 {
        self.limit().saturating_sub(self.used)
    }

    pub(crate) fn take(&mut self, bytes: u64) {
        self.used = self.used.saturating_add(bytes);
    }

    pub(crate) fn give_back(&mut self, bytes: u64) {
        self.used = self.used.saturating_sub(bytes);
    }
}

/// Where the rule being evaluated leaves what it gives, which stops it once that does not fit.
#[derive(Default)]
pub(crate) struct CfSink {
    pub(crate) results: CfResults,
    pub(crate) index: CfIndex,
    // The place of the rule in the index; None when it is not one of the workbook.
    run: Option<u32>,
    allowed: u64,
    is_over: bool,
}

impl CfSink {
    /// `results` and `index` are what the rule goes on from, and count within `allowed`.
    pub(crate) fn within(allowed: u64, run: u32, results: CfResults, index: CfIndex) -> CfSink {
        CfSink {
            results,
            index,
            run: Some(run),
            allowed,
            is_over: false,
        }
    }

    pub(crate) fn unlimited() -> CfSink {
        CfSink {
            allowed: u64::MAX,
            ..CfSink::default()
        }
    }

    fn fits_with(&self, growth: usize) -> bool {
        let bytes = self.results.bytes() + self.index.bytes() + growth;
        bytes as u64 <= self.allowed
    }

    /// Whether the rule still fits, and is to go on.
    #[must_use]
    pub(crate) fn add(&mut self, cell: (i32, i32), given: Given) -> bool {
        let indexed = self.run.map_or(0, |_| self.index.growth_with(cell));
        // A table that grows may take as much again as all there is, so it is looked at before.
        if self.fits_with(self.results.growth_with(cell) + indexed) {
            self.results.add(cell, given);
            if let Some(run) = self.run {
                self.index.add(cell, run);
            }
            self.is_over = !self.fits_with(0);
        } else {
            self.is_over = true;
        }
        !self.is_over
    }

    pub(crate) fn is_over(&self) -> bool {
        self.is_over
    }
}

// How many results the rules evaluated by this thread have offered, kept or not.
#[cfg(test)]
pub(crate) mod offered {
    use std::cell::Cell;

    thread_local! {
        static OFFERED: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn count() {
        OFFERED.with(|total| total.set(total.get() + 1));
    }

    pub(crate) fn take() -> usize {
        OFFERED.with(|total| total.replace(0))
    }
}

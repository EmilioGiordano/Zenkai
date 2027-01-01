use crate::cf_index::CfIndex;
use crate::cf_results::{CfResults, Given};
use crate::open_budget::OpenAllowance;

/// How many bytes the rules of the workbook and what they give to its cells may take.
#[derive(Default)]
pub(crate) struct CfRoom {
    // None until the first rule of a workbook that was not opened with a budget.
    limit: Option<u64>,
    // None in a workbook that was not opened with a budget.
    allowance: Option<OpenAllowance>,
    used: u64,
}

impl CfRoom {
    pub(crate) fn of_opened(allowance: OpenAllowance) -> CfRoom {
        CfRoom {
            limit: Some(allowance.bytes_for_rules(allowance.result_text_bytes())),
            allowance: Some(allowance),
            used: 0,
        }
    }

    pub(crate) fn has_limit(&self) -> bool {
        self.limit.is_some()
    }

    pub(crate) fn lower_limit(&mut self, limit: u64) {
        self.limit = Some(self.limit.map_or(limit, |held| held.min(limit)));
    }

    /// Counts what the results of the formulas took, by what is left for them.
    pub(crate) fn lower_limit_by_result_text(&mut self, left: u64) {
        if let Some(allowance) = self.allowance {
            self.lower_limit(allowance.bytes_for_rules(left));
        }
    }

    pub(crate) fn start(&mut self) {
        self.used = 0;
    }

    #[cfg(test)]
    pub(crate) fn used(&self) -> u64 {
        self.used
    }

    pub(crate) fn left(&self) -> u64 {
        self.limit.unwrap_or(u64::MAX).saturating_sub(self.used)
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

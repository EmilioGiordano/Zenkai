use std::mem::size_of;

use crate::cf_types::CfCellResult;
use crate::types::Color;

// A hash table that has just grown has 16 places for every 7 entries, each with a byte of its own.
const fn table_bytes(entry: usize) -> usize {
    (entry + 1) * 16 / 7
}

// What the allocator adds to a block and rounds it up to.
const BLOCK_BYTES: usize = 16;

type Results = Vec<(CfCellResult, bool)>;
// What a result takes besides its texts: its place in the results of the rule, and that of the
// rule in the index of the cells, as if no other rule gave anything to the cell.
const KEPT_BYTES: usize = table_bytes(size_of::<((i32, i32), Results)>())
    + size_of::<(CfCellResult, bool)>()
    + BLOCK_BYTES
    + table_bytes(size_of::<((i32, i32), Vec<u32>)>())
    + 4 * size_of::<u32>()
    + BLOCK_BYTES;
// What it takes more until its rule is evaluated: a list that grows holds the old places and twice
// as many new ones.
const FOUND_BYTES: usize = 3 * size_of::<Found>();

/// A result with its row and column, and whether its rule stops those before it.
pub(crate) type Found = (i32, i32, CfCellResult, bool);

fn color_bytes(color: &Color) -> usize {
    match color {
        Color::Rgb(text) => text.capacity() + BLOCK_BYTES,
        Color::Theme(..) | Color::None => 0,
    }
}

/// What a result takes as long as its rule is shown.
pub(crate) fn kept_bytes(result: &CfCellResult) -> u64 {
    let texts = match result {
        CfCellResult::Dxf(_) => 0,
        CfCellResult::ColorScale(color)
        | CfCellResult::Icon { color, .. }
        | CfCellResult::Rating { color, .. } => color_bytes(color),
        CfCellResult::DataBar {
            positive_color,
            negative_color,
            ..
        } => color_bytes(positive_color) + color_bytes(negative_color),
    };
    (KEPT_BYTES + texts) as u64
}

/// How many bytes the rules of the workbook and what they give to its cells may take.
#[derive(Default)]
pub(crate) struct CfRoom {
    // None until the first rule of a workbook that was not opened with a budget.
    limit: Option<u64>,
    used: u64,
}

impl CfRoom {
    pub(crate) fn within(limit: u64) -> CfRoom {
        CfRoom {
            limit: Some(limit),
            used: 0,
        }
    }

    pub(crate) fn has_limit(&self) -> bool {
        self.limit.is_some()
    }

    pub(crate) fn lower_limit(&mut self, limit: u64) {
        self.limit = Some(self.limit.map_or(limit, |held| held.min(limit)));
    }

    pub(crate) fn start(&mut self) {
        self.used = 0;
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

/// What the rule being evaluated has given so far, which stops it once it does not fit.
#[derive(Default)]
pub(crate) struct CfSink {
    found: Vec<Found>,
    left: u64,
    is_over: bool,
}

impl CfSink {
    pub(crate) fn within(left: u64) -> CfSink {
        CfSink {
            left,
            ..CfSink::default()
        }
    }

    /// Whether the rule still fits, and is to go on.
    #[must_use]
    pub(crate) fn add(&mut self, found: Found) -> bool {
        let bytes = kept_bytes(&found.2).saturating_add(FOUND_BYTES as u64);
        match self.left.checked_sub(bytes) {
            Some(left) => {
                self.left = left;
                self.found.push(found);
            }
            None => {
                self.is_over = true;
                self.left = 0;
                self.found = Vec::new();
            }
        }
        !self.is_over
    }

    /// None when the rule did not fit.
    pub(crate) fn found(self) -> Option<Vec<Found>> {
        (!self.is_over).then_some(self.found)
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

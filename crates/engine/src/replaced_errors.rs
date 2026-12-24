use std::hash::{DefaultHasher, Hash, Hasher};

use ironcalc::base::types::Cell;
use ironcalc::export::excel_code;

// Which cells of a sheet hold an error value that is not the result of a formula and that a
// file stores as another one, as Excel has no code for it: a sum of hashes, zero for none. A
// row moved by an insert counts as changed, so a save may tell of a value again but never
// misses one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReplacedErrors(u64);

impl ReplacedErrors {
    pub(crate) fn add(&mut self, row: i32, column: i32, cell: &Cell) {
        if let Cell::ErrorCell { ei, .. } = cell
            && excel_code(ei).is_none()
        {
            let mut hasher = DefaultHasher::new();
            (row, column, std::mem::discriminant(ei)).hash(&mut hasher);
            self.join(ReplacedErrors(hasher.finish()));
        }
    }

    pub(crate) fn join(&mut self, other: ReplacedErrors) {
        self.0 = self.0.wrapping_add(other.0);
    }

    // `in_file` are the values the file already stores as another one.
    pub(crate) fn lost_by_saving(self, in_file: ReplacedErrors) -> bool {
        self != ReplacedErrors::default() && self != in_file
    }
}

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

    pub(crate) fn is_none(self) -> bool {
        self == ReplacedErrors::default()
    }
}

// What the file on disk has of the values of a sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoredErrors {
    // The file was read and may hold the values themselves, as Excel does with `vm`: they are
    // lost once their cells are written, and which of the cells were is not kept.
    AsRead,
    // A save wrote each of these as another value.
    Replaced(ReplacedErrors),
}

impl StoredErrors {
    // Of a file just read, whose sheet shows `errors`.
    pub(crate) fn read(errors: ReplacedErrors) -> StoredErrors {
        match errors.is_none() {
            true => StoredErrors::Replaced(errors),
            false => StoredErrors::AsRead,
        }
    }

    // Whether a save that writes the cells with the values `written`, of the `now` its sheet
    // has, changes one the file still holds or never had.
    pub(crate) fn lost_by(self, written: ReplacedErrors, now: ReplacedErrors) -> bool {
        !written.is_none() && self != StoredErrors::Replaced(now)
    }

    pub(crate) fn after(self, written: ReplacedErrors, now: ReplacedErrors) -> StoredErrors {
        match self {
            StoredErrors::AsRead if written != now => StoredErrors::AsRead,
            _ => StoredErrors::Replaced(now),
        }
    }
}

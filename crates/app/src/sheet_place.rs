use std::sync::{Arc, Mutex, PoisonError};

use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_types::{SheetId, SheetInfo};

// A sheet as an edit was asked for it. An edit waits for those before it, which can move or
// delete sheets, so where the sheet is is only known when the edit runs.
#[derive(Clone, Copy, Debug)]
pub struct SheetPlace {
    asked: SheetId,
    key: Option<u32>,
}

impl SheetPlace {
    // `key` is the `sheet_key` of the sheet that was at `asked`.
    pub fn new(asked: SheetId, key: Option<u32>) -> SheetPlace {
        SheetPlace { asked, key }
    }

    pub fn now(self, workbook: &Workbook) -> Result<SheetId, EngineError> {
        self.among(&workbook.sheets(), |sheet| workbook.sheet_key(sheet))
            .ok_or(EngineError::UnknownSheet(self.asked))
    }

    pub fn among(
        self,
        sheets: &[SheetInfo],
        key_of: impl Fn(SheetId) -> Option<u32>,
    ) -> Option<SheetId> {
        // Where it was goes first: a malformed file can give two sheets the same key.
        if self.key.is_none() || key_of(self.asked) == self.key {
            return Some(self.asked);
        }
        sheets
            .iter()
            .map(|sheet| sheet.id)
            .find(|sheet| key_of(*sheet) == self.key)
    }
}

// The sheet to show when a batch ends, noted by the edit that makes or moves it, as only then
// its place is known.
#[derive(Clone, Default)]
pub struct SheetToShow(Arc<Mutex<Option<SheetPlace>>>);

impl SheetToShow {
    pub fn note(&self, workbook: &Workbook, sheet: SheetId) {
        let place = SheetPlace::new(sheet, workbook.sheet_key(sheet));
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(place);
    }

    // None also when a later edit of the batch deleted it.
    pub fn take(&self, workbook: &Workbook) -> Option<SheetId> {
        let place = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        place.now(workbook).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_is_found_where_it_went() {
        let mut book = Workbook::new_empty().unwrap();
        book.add_sheet().unwrap();
        book.add_sheet().unwrap();
        let place = |book: &Workbook, at| SheetPlace::new(SheetId(at), book.sheet_key(SheetId(at)));
        let (first, last) = (place(&book, 0), place(&book, 2));
        book.move_sheet(SheetId(0), 2).unwrap();
        assert_eq!(first.now(&book).unwrap(), SheetId(2));
        assert_eq!(last.now(&book).unwrap(), SheetId(1));
        book.delete_sheet(SheetId(2)).unwrap();
        assert!(matches!(
            first.now(&book),
            Err(EngineError::UnknownSheet(SheetId(0)))
        ));
        book.undo().unwrap();
        assert_eq!(first.now(&book).unwrap(), SheetId(2));
    }
}

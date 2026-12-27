use std::collections::HashMap;
use std::sync::Arc;

use zenkai_engine::{Engine, Workbook};
use zenkai_grid::Layout;
use zenkai_types::{SheetId, SheetSizes};

struct KeptLayout {
    sizes: SheetSizes,
    layout: Arc<Layout>,
}

impl KeptLayout {
    fn of(sizes: SheetSizes) -> KeptLayout {
        KeptLayout {
            layout: Arc::new(Layout::from_sizes(&sizes)),
            sizes,
        }
    }
}

// The layouts of the sheets shown so far. Only a batch of edits may change a size, and
// `follow` must run after each one before a layout is read again.
#[derive(Default)]
pub struct SheetLayouts {
    kept: HashMap<SheetId, KeptLayout>,
}

impl SheetLayouts {
    pub fn get_or_build(&mut self, workbook: &Workbook, sheet: SheetId) -> Arc<Layout> {
        let kept = self
            .kept
            .entry(sheet)
            .or_insert_with(|| KeptLayout::of(workbook.sizes(sheet)));
        debug_assert!(
            kept.sizes == workbook.sizes(sheet),
            "a size changed outside a batch of edits"
        );
        Arc::clone(&kept.layout)
    }

    // Compares with the workbook instead of asking each edit whether it changed a size: a
    // typed text, a filter, an undo or a sheet that moves can too. For a background thread, as
    // it reads every size of the sheets.
    pub fn follow(&mut self, workbook: &Workbook) {
        let sheets = workbook.sheets().len();
        self.kept.retain(|sheet, _| (sheet.0 as usize) < sheets);
        for (sheet, kept) in &mut self.kept {
            let sizes = workbook.sizes(*sheet);
            if sizes != kept.sizes {
                *kept = KeptLayout::of(sizes);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenkai_types::{ColIdx, RowIdx};

    const FIRST: SheetId = SheetId(0);
    const SECOND: SheetId = SheetId(1);

    #[test]
    fn only_the_sheet_whose_sizes_changed_gets_a_new_layout() {
        let mut book = Workbook::new_empty().unwrap();
        book.add_sheet().unwrap();
        let mut layouts = SheetLayouts::default();
        let first = layouts.get_or_build(&book, FIRST);
        let second = layouts.get_or_build(&book, SECOND);

        book.set_row_height(SECOND, RowIdx::default(), 50.0)
            .unwrap();
        layouts.follow(&book);

        assert!(Arc::ptr_eq(&first, &layouts.get_or_build(&book, FIRST)));
        let resized = layouts.get_or_build(&book, SECOND);
        assert!(!Arc::ptr_eq(&second, &resized));
        assert_eq!(resized.row_height(RowIdx::default()), 50.0);
    }

    #[test]
    fn a_sheet_that_took_the_place_of_a_deleted_one_has_its_own_sizes() {
        let mut book = Workbook::new_empty().unwrap();
        book.add_sheet().unwrap();
        book.set_column_width(SECOND, ColIdx::default(), 150.0)
            .unwrap();
        let mut layouts = SheetLayouts::default();
        layouts.get_or_build(&book, FIRST);
        layouts.get_or_build(&book, SECOND);

        book.delete_sheet(FIRST).unwrap();
        layouts.follow(&book);

        assert_eq!(layouts.kept.len(), 1);
        let left = layouts.get_or_build(&book, FIRST);
        assert_eq!(left.col_width(ColIdx::default()), 150.0);
    }
}

use gpui_kit::{FocusHandle, SharedString, UniformListScrollHandle};
use zenkai_types::{SheetId, SheetInfo};

use crate::sheet_tabs;
use crate::unhide_dialog::VISIBLE_ROWS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MoveCopySheet {
    pub(crate) id: SheetId,
    pub(crate) name: SharedString,
}

// The visible sheets in tab order, which the dialog lists before (move to end). When
// every sheet is hidden the strip shows one of them as active, so the sheet the dialog
// acts on is always listed.
pub(crate) fn listed_sheets(sheets: &[SheetInfo]) -> Vec<MoveCopySheet> {
    sheet_tabs::shown(sheets)
        .into_iter()
        .filter_map(|id| {
            sheets.get(id.0 as usize).map(|info| MoveCopySheet {
                id,
                name: info.name.clone().into(),
            })
        })
        .collect()
}

pub(crate) struct MoveCopyDialog {
    pub(crate) generation: u64,
    pub(crate) sheets_version: u64,
    pub(crate) sheet: SheetId,
    pub(crate) sheet_name: SharedString,
    pub(crate) sheets: Vec<MoveCopySheet>,
    pub(crate) selected: usize,
    pub(crate) copy: bool,
    pub(crate) dialog_focus: FocusHandle,
    pub(crate) list_focus: FocusHandle,
    pub(crate) check_focus: FocusHandle,
    pub(crate) cancel_focus: FocusHandle,
    pub(crate) ok_focus: FocusHandle,
    pub(crate) scroll: UniformListScrollHandle,
}

impl MoveCopyDialog {
    // The sheets, then the (move to end) row.
    pub(crate) fn rows(&self) -> usize {
        self.sheets.len() + 1
    }

    pub(crate) fn row_sheet(&self, row: usize) -> Option<&MoveCopySheet> {
        self.sheets.get(row)
    }

    pub(crate) fn listed_ids(&self) -> Vec<SheetId> {
        self.sheets.iter().map(|sheet| sheet.id).collect()
    }

    fn clamp(&self, row: isize) -> usize {
        usize::try_from(row)
            .unwrap_or(0)
            .min(self.rows().saturating_sub(1))
    }

    fn select_clamped(&mut self, row: usize) {
        self.selected = row.min(self.rows().saturating_sub(1));
    }

    // Up and Down move the one selected row.
    pub(crate) fn step(&mut self, delta: isize) {
        self.select_clamped(self.clamp(self.selected as isize + delta));
    }

    pub(crate) fn first(&mut self) {
        self.select_clamped(0);
    }

    pub(crate) fn last(&mut self) {
        self.select_clamped(self.rows().saturating_sub(1));
    }

    // PageUp and PageDown move by the rows the list shows at once.
    pub(crate) fn page(&mut self, delta: isize) {
        let shown = VISIBLE_ROWS as isize * delta.signum();
        self.select_clamped(self.clamp(self.selected as isize + shown));
    }

    pub(crate) fn click(&mut self, row: usize) {
        if row < self.rows() {
            self.selected = row;
        }
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{SheetId, SheetInfo, SheetVisibility};

    use super::listed_sheets;

    const V: SheetVisibility = SheetVisibility::Visible;
    const H: SheetVisibility = SheetVisibility::Hidden;
    const VH: SheetVisibility = SheetVisibility::VeryHidden;

    fn book(sheets: &[(&str, SheetVisibility)]) -> Vec<SheetInfo> {
        sheets
            .iter()
            .enumerate()
            .map(|(index, (name, visibility))| SheetInfo {
                id: SheetId(u32::try_from(index).unwrap()),
                name: (*name).to_string(),
                visibility: *visibility,
                color: None,
            })
            .collect()
    }

    #[test]
    fn the_list_holds_the_visible_sheets_in_tab_order() {
        let listed = listed_sheets(&book(&[("A", V), ("B", H), ("C", V), ("D", VH)]));
        assert_eq!(
            listed.iter().map(|sheet| sheet.id).collect::<Vec<_>>(),
            [SheetId(0), SheetId(2)]
        );
        assert_eq!(listed[0].name.as_ref(), "A");
    }

    #[test]
    fn a_book_with_nothing_visible_lists_the_sheet_the_strip_shows() {
        let listed = listed_sheets(&book(&[("A", VH), ("B", H), ("C", H)]));
        assert_eq!(
            listed.iter().map(|sheet| sheet.id).collect::<Vec<_>>(),
            [SheetId(1)]
        );
    }
}

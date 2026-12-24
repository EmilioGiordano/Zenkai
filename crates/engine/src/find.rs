// What Find and Replace look for, where, and in which text of a cell.

use zenkai_types::{CellPos, Language, Range, SheetId, SheetInfo, SheetVisibility};

mod matcher;
mod replace;
mod scan;
mod text;

pub use matcher::{Matcher, Rewrite};
pub use replace::{Leftover, Replaced, changes_cell, replace_all, replace_one};
pub use scan::{Cancelled, checkpoint, search};
pub(crate) use text::shows_a_date_or_time;

pub const MAX_MATCHES: usize = 100_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Within {
    #[default]
    Sheet,
    Workbook,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchOrder {
    #[default]
    ByRows,
    ByColumns,
}

impl SearchOrder {
    pub fn key(self, pos: CellPos) -> (u32, u32) {
        let (row, col) = (pos.row.get(), u32::from(pos.col.get()));
        match self {
            SearchOrder::ByRows => (row, col),
            SearchOrder::ByColumns => (col, row),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LookIn {
    // What the formula bar shows: the formula or the constant as typed.
    #[default]
    Formulas,
    // What the cell shows, formatted.
    Values,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Case {
    #[default]
    Ignore,
    Match,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Extent {
    #[default]
    Part,
    Whole,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    // A selection of more than one cell on one sheet.
    Selection(SheetId, Vec<Range>),
    // Whole sheets, in tab order.
    Sheets(Vec<SheetId>),
}

impl Scope {
    pub fn new(within: Within, active: SheetId, sheets: &[SheetInfo], areas: &[Range]) -> Scope {
        let several_cells =
            areas.len() > 1 || areas.first().is_some_and(|area| area.start != area.end);
        match within {
            Within::Workbook => Scope::Sheets(
                sheets
                    .iter()
                    .filter(|info| info.visibility == SheetVisibility::Visible)
                    .map(|info| info.id)
                    .collect(),
            ),
            Within::Sheet if several_cells => Scope::Selection(active, areas.to_vec()),
            Within::Sheet => Scope::Sheets(vec![active]),
        }
    }

    pub fn sheets(&self) -> &[SheetId] {
        match self {
            Scope::Selection(sheet, _) => std::slice::from_ref(sheet),
            Scope::Sheets(sheets) => sheets,
        }
    }

    pub fn covers(&self, pos: CellPos) -> bool {
        match self {
            Scope::Selection(_, areas) => areas.iter().any(|area| area.contains(pos)),
            Scope::Sheets(_) => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    pub matcher: Matcher,
    pub look_in: LookIn,
    pub order: SearchOrder,
    pub scope: Scope,
    // Dates read in its order.
    pub language: Language,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Found {
    pub sheet: SheetId,
    pub pos: CellPos,
}

// What a search found, stopped at `MAX_MATCHES`; `more` tells a full list from a cut one.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Matches {
    pub found: Vec<Found>,
    pub more: bool,
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, Range, SheetId, SheetInfo, SheetVisibility};

    use super::{Scope, SearchOrder, Within};

    fn info(id: u32, visibility: SheetVisibility) -> SheetInfo {
        SheetInfo {
            id: SheetId(id),
            name: format!("Sheet{id}"),
            visibility,
            color: None,
        }
    }

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    #[test]
    fn a_workbook_scope_lists_the_visible_sheets_in_tab_order_and_skips_hidden_ones() {
        let sheets = [
            info(2, SheetVisibility::Visible),
            info(0, SheetVisibility::Hidden),
            info(1, SheetVisibility::Visible),
            info(3, SheetVisibility::VeryHidden),
        ];
        let scope = Scope::new(Within::Workbook, SheetId(1), &sheets, &[range("A1:B5")]);
        assert_eq!(scope, Scope::Sheets(vec![SheetId(2), SheetId(1)]));
    }

    #[test]
    fn a_sheet_scope_keeps_to_a_selection_of_several_cells_only() {
        let sheets = [info(0, SheetVisibility::Visible)];
        let single = Scope::new(Within::Sheet, SheetId(0), &sheets, &[range("B2")]);
        assert_eq!(single, Scope::Sheets(vec![SheetId(0)]));
        let block = Scope::new(Within::Sheet, SheetId(0), &sheets, &[range("B2:C3")]);
        assert_eq!(block, Scope::Selection(SheetId(0), vec![range("B2:C3")]));
        assert!(block.covers(CellPos::parse_a1("C3").unwrap()));
        assert!(!block.covers(CellPos::parse_a1("D3").unwrap()));
        let areas = Scope::new(
            Within::Sheet,
            SheetId(0),
            &sheets,
            &[range("A1"), range("D4")],
        );
        assert!(areas.covers(CellPos::parse_a1("D4").unwrap()));
    }

    #[test]
    fn by_columns_orders_down_each_column_first() {
        let a2 = CellPos::parse_a1("A2").unwrap();
        let b1 = CellPos::parse_a1("B1").unwrap();
        assert!(SearchOrder::ByRows.key(b1) < SearchOrder::ByRows.key(a2));
        assert!(SearchOrder::ByColumns.key(a2) < SearchOrder::ByColumns.key(b1));
    }
}

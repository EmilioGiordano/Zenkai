use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId, SheetInfo, SheetVisibility};

mod bar;
mod matcher;
mod replace;
mod rows;
mod scan;

pub use bar::{
    Busy, FindBar, FindCombo, FindFocus, Job, Message, OpenList, ReplaceKind, ReplaceSlot,
    Replacing, ResultList, Running, Tone,
};
pub use matcher::{Matcher, Rewrite};
pub use replace::{Leftover, MAX_REPLACE_CELLS, Replaced, replace_all, replace_one};
pub use rows::{ResultRow, absolute, result_rows};
pub use scan::{Cancelled, next_index, search};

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Find,
    Replace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OptionsRow {
    #[default]
    Collapsed,
    Expanded,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub within: Within,
    pub order: SearchOrder,
    pub look_in: LookIn,
    pub case: Case,
    pub extent: Extent,
}

impl FindOptions {
    // Replace only works on the cell input, so its Look in is Formulas whatever Find chose.
    pub fn look_in_for(&self, mode: Mode) -> LookIn {
        match mode {
            Mode::Find => self.look_in,
            Mode::Replace => LookIn::Formulas,
        }
    }
}

// What the bar remembers for the rest of the session, across close and reopen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindMemory {
    pub options: FindOptions,
    pub row: OptionsRow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Next,
    Previous,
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

pub struct FindResults {
    pub search: Search,
    pub matches: Vec<Found>,
    pub more: bool,
    pub current: usize,
    // Find All's list: one row per match, in the same order, so the list highlight is
    // `current` and follows Find Next.
    pub list: Option<ResultList>,
}

impl FindResults {
    // Find All's count line, a warning once the list stops at the cap.
    pub fn count_line(&self) -> (Tone, String) {
        if self.more {
            let limit = zenkai_i18n::number(MAX_MATCHES as u64);
            (Tone::Warning, t!("find.results.capped", limit = limit))
        } else {
            (Tone::Info, t!("find.results", count = self.matches.len()))
        }
    }

    pub fn status(&self) -> String {
        let count = self.matches.len();
        let total = if self.more {
            format!("{}+", zenkai_i18n::number(MAX_MATCHES as u64))
        } else {
            zenkai_i18n::number(count as u64)
        };
        t!("find.status_of", current = self.current + 1, total = total)
    }

    pub fn current(&self) -> Option<Found> {
        self.matches.get(self.current).copied()
    }

    // The match after or before `from`, wrapping, as Find Next and Find Previous go.
    pub fn step_from(&mut self, from: Found, direction: Direction) -> Option<Found> {
        let index = next_index(
            &self.matches,
            self.search.scope.sheets(),
            self.search.order,
            from,
            direction,
        )?;
        self.current = index;
        self.current()
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, Range, SheetId, SheetInfo, SheetVisibility};

    use super::{
        Case, Direction, Extent, FindResults, Found, LookIn, Matcher, Scope, Search, SearchOrder,
        Within,
    };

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

    #[test]
    fn steps_go_from_the_given_cell_and_wrap_both_ways() {
        let found = |a1: &str| Found {
            sheet: SheetId(0),
            pos: CellPos::parse_a1(a1).unwrap(),
        };
        let mut results = FindResults {
            search: Search {
                matcher: Matcher::new("x", Case::Ignore, Extent::Part).unwrap(),
                look_in: LookIn::Formulas,
                order: SearchOrder::ByRows,
                scope: Scope::Sheets(vec![SheetId(0)]),
            },
            matches: vec![found("A1"), found("B2")],
            more: false,
            current: 0,
            list: None,
        };
        assert_eq!(
            results.step_from(found("A1"), Direction::Next),
            Some(found("B2"))
        );
        assert_eq!(results.status(), "2 of 2");
        assert_eq!(
            results.step_from(found("B2"), Direction::Next),
            Some(found("A1"))
        );
        assert_eq!(
            results.step_from(found("A1"), Direction::Previous),
            Some(found("B2"))
        );
        assert_eq!(
            results.step_from(found("A2"), Direction::Next),
            Some(found("B2"))
        );
        assert_eq!(results.status(), "2 of 2");
    }
}

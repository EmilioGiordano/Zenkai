use zenkai_i18n::t;

mod bar;
mod rows;
mod steps;

pub use bar::{
    Busy, FindBar, FindCombo, FindFocus, Job, Message, OpenList, ReplaceKind, ReplaceSlot,
    Replacing, ResultList, Running, Tone,
};
pub use rows::{ResultRow, absolute, result_rows};
use steps::next_index;
pub use zenkai_engine::find::{
    Cancelled, Case, Extent, Found, Leftover, LookIn, MAX_MATCHES, MAX_REPLACE_CELLS, Matcher,
    Matches, Replaced, Scope, Search, SearchOrder, Within, changes_cell, replace_all, replace_one,
    search,
};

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
    use zenkai_types::{CellPos, SheetId};

    use super::{
        Case, Direction, Extent, FindResults, Found, LookIn, Matcher, Scope, Search, SearchOrder,
    };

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
                language: zenkai_types::Language::English,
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

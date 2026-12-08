use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use zenkai_i18n::t;

use super::{
    Case, Extent, FindOptions, FindResults, Found, LookIn, Mode, OptionsRow, Replaced, ResultRow,
    Search, SearchOrder, Within,
};
use crate::document::EditMark;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Info,
    Warning,
}

// What the message row says after the last action; the match position comes from the results.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Message {
    #[default]
    None,
    NotFound,
    NothingToReplace,
    Replaced {
        cells: usize,
        skipped: usize,
    },
    TooMany {
        count: usize,
    },
    SearchCancelled,
    ReplaceCancelled,
    ReplaceFailed,
}

impl Message {
    // Excel's not-found sentences point at Options only while the options are hidden.
    pub fn text(self, row: OptionsRow) -> Option<(Tone, String)> {
        let collapsed = row == OptionsRow::Collapsed;
        let said = match self {
            Message::None => return None,
            Message::NotFound if collapsed => (Tone::Warning, t!("find.not_found_options").into()),
            Message::NotFound => (Tone::Warning, t!("find.not_found").into()),
            Message::NothingToReplace if collapsed => {
                (Tone::Warning, t!("find.replace_not_found_options").into())
            }
            Message::NothingToReplace => (Tone::Warning, t!("find.replace_not_found").into()),
            Message::Replaced { cells, skipped: 0 } => {
                (Tone::Info, t!("find.replaced", count = cells))
            }
            Message::Replaced { cells, skipped } => (
                Tone::Warning,
                format!(
                    "{} {}",
                    t!("find.replaced", count = cells),
                    t!("find.skipped", count = skipped)
                ),
            ),
            Message::TooMany { count } => (
                Tone::Warning,
                t!(
                    "find.too_many",
                    count = count,
                    limit = zenkai_i18n::number(super::MAX_REPLACE_CELLS as u64)
                ),
            ),
            Message::SearchCancelled => (Tone::Info, t!("find.search_cancelled").into()),
            Message::ReplaceCancelled => (Tone::Info, t!("find.replace_cancelled").into()),
            Message::ReplaceFailed => (Tone::Warning, t!("find.replace_failed").into()),
        };
        Some(said)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    // Under 300 ms nothing shows.
    Quiet,
    Shown,
}

pub struct Running {
    pub cancel: Arc<AtomicBool>,
    pub busy: Busy,
}

impl Running {
    pub fn started() -> Running {
        Running {
            cancel: Arc::new(AtomicBool::new(false)),
            busy: Busy::Quiet,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplaceKind {
    All,
    // The active cell the replace wrote, which the next match is found from.
    One(Found),
}

#[derive(Clone, Default)]
pub struct ReplaceSlot(Arc<Mutex<Option<Replaced>>>);

impl ReplaceSlot {
    pub fn fill(&self, replaced: Replaced) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(replaced);
    }

    pub fn take(&self) -> Option<Replaced> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

pub struct Replacing {
    pub kind: ReplaceKind,
    pub search: Search,
    pub slot: ReplaceSlot,
    // The document as it was before the replace was queued, put back when nothing was written.
    pub mark: EditMark,
    // The edit ends without a window at hand; selecting the next match and moving the focus
    // need one.
    pub window: AnyWindowHandle,
}

pub enum Job {
    Idle,
    Searching(Running),
    Replacing(Running, Box<Replacing>),
}

impl Job {
    pub fn running(&self) -> Option<&Running> {
        match self {
            Job::Idle => None,
            Job::Searching(running) | Job::Replacing(running, _) => Some(running),
        }
    }

    pub fn running_mut(&mut self) -> Option<&mut Running> {
        match self {
            Job::Idle => None,
            Job::Searching(running) | Job::Replacing(running, _) => Some(running),
        }
    }

    pub fn is_busy_shown(&self) -> bool {
        self.running()
            .is_some_and(|running| running.busy == Busy::Shown)
    }
}

// Find All's rows and how far the list is scrolled.
pub struct ResultList {
    pub book: SharedString,
    pub rows: Vec<ResultRow>,
    pub scroll: UniformListScrollHandle,
}

pub struct FindFocus {
    pub bar: FocusHandle,
    pub options: FocusHandle,
    pub within: FocusHandle,
    pub search: FocusHandle,
    pub look_in: FocusHandle,
    pub match_case: FocusHandle,
    pub match_entire: FocusHandle,
    pub replace_all: FocusHandle,
    pub replace_one: FocusHandle,
    pub find_all: FocusHandle,
    pub find_next: FocusHandle,
    pub close: FocusHandle,
    pub results: FocusHandle,
}

impl FindFocus {
    pub fn new(cx: &mut App) -> FindFocus {
        let stop = || cx.focus_handle().tab_stop(true);
        FindFocus {
            options: stop(),
            within: stop(),
            search: stop(),
            look_in: stop(),
            match_case: stop(),
            match_entire: stop(),
            replace_all: stop(),
            replace_one: stop(),
            find_all: stop(),
            find_next: stop(),
            close: stop(),
            results: stop(),
            bar: cx.focus_handle(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindCombo {
    Within,
    Search,
    LookIn,
}

impl FindCombo {
    pub fn labels(self) -> [&'static str; 2] {
        match self {
            FindCombo::Within => [t!("find.within.sheet"), t!("find.within.workbook")],
            FindCombo::Search => [t!("find.search.by_rows"), t!("find.search.by_columns")],
            FindCombo::LookIn => [t!("find.look_in.formulas"), t!("find.look_in.values")],
        }
    }

    pub fn selected(self, options: &FindOptions, mode: Mode) -> usize {
        let second = match self {
            FindCombo::Within => options.within == Within::Workbook,
            FindCombo::Search => options.order == SearchOrder::ByColumns,
            FindCombo::LookIn => options.look_in_for(mode) == LookIn::Values,
        };
        usize::from(second)
    }

    pub fn pick(self, options: &mut FindOptions, index: usize) {
        let second = index == 1;
        match self {
            FindCombo::Within => {
                options.within = if second {
                    Within::Workbook
                } else {
                    Within::Sheet
                };
            }
            FindCombo::Search => {
                options.order = if second {
                    SearchOrder::ByColumns
                } else {
                    SearchOrder::ByRows
                };
            }
            FindCombo::LookIn => {
                options.look_in = if second {
                    LookIn::Values
                } else {
                    LookIn::Formulas
                };
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenList {
    pub combo: FindCombo,
    pub highlighted: usize,
}

pub struct FindBar {
    pub input: Entity<InputState>,
    pub replace: Entity<InputState>,
    pub mode: Mode,
    pub options: FindOptions,
    pub row: OptionsRow,
    pub open_list: Option<OpenList>,
    pub results: Option<FindResults>,
    pub message: Message,
    pub job: Job,
    pub focus: FindFocus,
    // Dropped with the bar, so a closed bar leaves no listener behind.
    pub _subscriptions: [Subscription; 2],
}

impl FindBar {
    pub fn list_shown(&self) -> bool {
        self.results
            .as_ref()
            .is_some_and(|results| results.list.is_some())
    }

    pub fn replace_enabled(&self, read_only: bool) -> bool {
        self.mode == Mode::Replace && !read_only
    }

    pub fn toggle_case(&mut self) {
        self.options.case = match self.options.case {
            Case::Ignore => Case::Match,
            Case::Match => Case::Ignore,
        };
    }

    pub fn toggle_extent(&mut self) {
        self.options.extent = match self.options.extent {
            Extent::Part => Extent::Whole,
            Extent::Whole => Extent::Part,
        };
    }

    // How many controls Tab visits, in the order they are drawn; disabled ones are skipped and
    // a busy bar locks every control but Cancel.
    pub fn tab_stops(&self, has_query: bool, read_only: bool) -> usize {
        if self.job.is_busy_shown() {
            return 1;
        }
        let replace = self.replace_enabled(read_only);
        let options = match (self.row, self.mode) {
            (OptionsRow::Collapsed, _) => 0,
            (OptionsRow::Expanded, Mode::Find) => 5,
            (OptionsRow::Expanded, Mode::Replace) => 4,
        };
        let fields = 2 + usize::from(replace);
        let replace_buttons = if replace && has_query { 2 } else { 0 };
        let find_buttons = if has_query { 2 } else { 0 };
        let list = usize::from(self.list_shown());
        fields + options + replace_buttons + find_buttons + 1 + list
    }
}

#[cfg(test)]
mod tests {
    use super::{FindCombo, Message, Tone};
    use crate::find::{FindOptions, LookIn, Mode, OptionsRow, SearchOrder, Within};

    #[test]
    fn the_not_found_sentence_points_at_options_only_while_they_are_hidden() {
        let collapsed = Message::NotFound.text(OptionsRow::Collapsed).unwrap();
        let expanded = Message::NotFound.text(OptionsRow::Expanded).unwrap();
        assert_eq!(collapsed.0, Tone::Warning);
        assert!(
            collapsed
                .1
                .ends_with("Click Options for more ways to search.")
        );
        assert_eq!(expanded.1, "We couldn't find what you were looking for.");
        assert_eq!(Message::None.text(OptionsRow::Collapsed), None);
    }

    #[test]
    fn too_many_groups_the_count_like_the_limit() {
        let (_, text) = Message::TooMany { count: 123_456 }
            .text(OptionsRow::Collapsed)
            .unwrap();
        assert!(text.starts_with("123,456 "), "{text}");
        assert!(text.contains("100,000"), "{text}");
    }

    #[test]
    fn the_replace_all_message_counts_cells_and_adds_the_skipped_ones() {
        let one = Message::Replaced {
            cells: 1,
            skipped: 0,
        };
        assert_eq!(
            one.text(OptionsRow::Collapsed),
            Some((Tone::Info, "All done. We made 1 replacement.".to_string()))
        );
        let skipped = Message::Replaced {
            cells: 14,
            skipped: 2,
        };
        assert_eq!(
            skipped.text(OptionsRow::Collapsed),
            Some((
                Tone::Warning,
                "All done. We made 14 replacements. 2 cells could not be replaced.".to_string()
            ))
        );
    }

    #[test]
    fn look_in_shows_formulas_in_replace_mode_and_keeps_the_find_choice() {
        let mut options = FindOptions::default();
        FindCombo::LookIn.pick(&mut options, 1);
        assert_eq!(options.look_in, LookIn::Values);
        assert_eq!(FindCombo::LookIn.selected(&options, Mode::Replace), 0);
        assert_eq!(FindCombo::LookIn.selected(&options, Mode::Find), 1);
        FindCombo::Within.pick(&mut options, 1);
        FindCombo::Search.pick(&mut options, 1);
        assert_eq!(options.within, Within::Workbook);
        assert_eq!(options.order, SearchOrder::ByColumns);
    }
}

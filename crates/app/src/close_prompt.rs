use std::collections::VecDeque;
use std::time::Duration;

use zenkai_types::WorkbookId;

use crate::documents::Unsaved;
#[cfg(windows)]
use crate::updates::Version;

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Age {
    Now,
    Minutes(u64),
    Hours(u64),
    Days(u64),
}

impl Age {
    pub fn of(elapsed: Duration) -> Age {
        let seconds = elapsed.as_secs();
        match seconds {
            0..MINUTE => Age::Now,
            MINUTE..HOUR => Age::Minutes(seconds / MINUTE),
            HOUR..DAY => Age::Hours(seconds / HOUR),
            _ => Age::Days(seconds / DAY),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloseGoal {
    #[default]
    Quit,
    // Quits, then starts the app again so a setting read only at startup takes effect.
    Restart,
    // Quits, then has the launcher put this staged version in place and start it: a restart
    // that also installs.
    #[cfg(windows)]
    Update(Version),
    // The window goes to the tray and every workbook stays in memory.
    #[cfg(windows)]
    Hide,
}

impl CloseGoal {
    pub fn keeps_running(self) -> bool {
        match self {
            CloseGoal::Quit | CloseGoal::Restart => false,
            #[cfg(windows)]
            CloseGoal::Update(_) => false,
            #[cfg(windows)]
            CloseGoal::Hide => true,
        }
    }

    // The app starts again on its own, so the whole session comes back.
    pub fn restarts(self) -> bool {
        match self {
            CloseGoal::Restart => true,
            #[cfg(windows)]
            CloseGoal::Update(_) => true,
            CloseGoal::Quit => false,
            #[cfg(windows)]
            CloseGoal::Hide => false,
        }
    }

    fn rank(self) -> u8 {
        match self {
            CloseGoal::Quit => 4,
            #[cfg(windows)]
            CloseGoal::Update(_) => 3,
            CloseGoal::Restart => 2,
            #[cfg(windows)]
            CloseGoal::Hide => 1,
        }
    }

    // Quit beats Update beats Restart beats Hide, so a later request can only make a close
    // stronger. An update restart also applies whatever a plain restart was for.
    pub fn outranking(self, other: CloseGoal) -> CloseGoal {
        if other.rank() > self.rank() {
            other
        } else {
            self
        }
    }
}

// What closing the app does with the workbooks the user left unsaved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClosePlan {
    pub discard: Vec<WorkbookId>,
    pub start_empty: bool,
    pub goal: CloseGoal,
}

impl ClosePlan {
    pub fn keeps(&self, id: WorkbookId) -> bool {
        !self.discard.contains(&id)
    }
}

// The rows of the dialog that closes the app, with the choices made so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choices {
    items: Vec<Unsaved>,
    selected: Vec<bool>,
    pub reopen: bool,
    pub reopen_offered: bool,
    pub goal: CloseGoal,
}

impl Choices {
    pub fn new(items: Vec<Unsaved>, reopen_offered: bool) -> Choices {
        Choices {
            selected: vec![true; items.len()],
            items,
            reopen: reopen_offered,
            reopen_offered,
            goal: CloseGoal::Quit,
        }
    }

    pub fn closing_to(self, goal: CloseGoal) -> Choices {
        Choices { goal, ..self }
    }

    // A restart brings the session back whatever the reopen choice or setting says.
    pub fn starts_empty(&self) -> bool {
        !self.reopen && !self.goal.restarts()
    }

    pub fn items(&self) -> &[Unsaved] {
        &self.items
    }

    pub fn is_selected(&self, index: usize) -> bool {
        self.selected.get(index).copied().unwrap_or(false)
    }

    pub fn toggle(&mut self, index: usize) {
        if let Some(selected) = self.selected.get_mut(index) {
            *selected = !*selected;
        }
    }

    pub fn selected_count(&self) -> usize {
        self.selected.iter().filter(|selected| **selected).count()
    }

    pub fn all_selected(&self) -> bool {
        self.selected.iter().all(|selected| *selected)
    }

    pub fn toggle_all(&mut self) {
        let on = !self.all_selected();
        self.selected.fill(on);
    }

    pub fn ids_to_save(&self) -> Vec<WorkbookId> {
        self.ids_where(true)
    }

    pub fn ids_to_discard(&self) -> Vec<WorkbookId> {
        self.ids_where(false)
    }

    pub fn all_ids(&self) -> Vec<WorkbookId> {
        self.items.iter().map(|item| item.id).collect()
    }

    fn ids_where(&self, selected: bool) -> Vec<WorkbookId> {
        self.items
            .iter()
            .zip(&self.selected)
            .filter(|(_, chosen)| **chosen == selected)
            .map(|(item, _)| item.id)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Tab(WorkbookId),
    App,
}

// What a new request to close the app meets: nothing, a close of the app it joins, or something
// it cannot get past (a tab being closed, a prompt waiting for an answer).
#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseRoom {
    Free,
    AppClosing,
    Blocked,
}

#[cfg(windows)]
impl CloseRoom {
    pub fn of(
        app_closing: bool,
        dialog: Option<Purpose>,
        departure: Option<Purpose>,
        prompt_open: bool,
    ) -> CloseRoom {
        let app = |purpose: Option<Purpose>| purpose == Some(Purpose::App);
        let tab = |purpose: Option<Purpose>| matches!(purpose, Some(Purpose::Tab(_)));
        if app_closing || app(dialog) || app(departure) {
            CloseRoom::AppClosing
        } else if tab(dialog) || tab(departure) || prompt_open {
            CloseRoom::Blocked
        } else {
            CloseRoom::Free
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Save(WorkbookId),
    Done,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Settled {
    Ignored,
    Continue,
    Aborted,
}

// Saves the workbooks one at a time and only lets the close go on if every one was saved.
#[derive(Debug)]
pub struct Departure {
    pub purpose: Purpose,
    pub plan: ClosePlan,
    queue: VecDeque<WorkbookId>,
    current: Option<WorkbookId>,
    // Saved to a file that holds one of their sheets, with the edit count the save wrote.
    saved_in_part: Vec<(WorkbookId, u64)>,
}

impl Departure {
    pub fn closing_tab(id: WorkbookId) -> Departure {
        Departure {
            purpose: Purpose::Tab(id),
            plan: ClosePlan::default(),
            queue: VecDeque::from([id]),
            current: None,
            saved_in_part: Vec::new(),
        }
    }

    pub fn closing_app(save: Vec<WorkbookId>, plan: ClosePlan) -> Departure {
        Departure {
            purpose: Purpose::App,
            plan,
            queue: save.into(),
            current: None,
            saved_in_part: Vec::new(),
        }
    }

    pub fn next(&mut self) -> Next {
        self.current = self.queue.pop_front();
        match self.current {
            Some(id) => Next::Save(id),
            None => Next::Done,
        }
    }

    pub fn current(&self) -> Option<WorkbookId> {
        self.current
    }

    pub fn purpose_waiting_on(&self, id: WorkbookId) -> Option<Purpose> {
        (self.current == Some(id)).then_some(self.purpose)
    }

    // The user accepted that the rest of this workbook is lost once the close ends.
    pub fn saved_in_part(&mut self, id: WorkbookId, edits: u64) {
        if self.current == Some(id) {
            self.saved_in_part.push((id, edits));
        }
    }

    // A window that only hides keeps every workbook, and an edit made after the save is work
    // nobody accepted to lose.
    pub fn into_plan(self, edits_of: impl Fn(WorkbookId) -> Option<u64>) -> ClosePlan {
        let mut plan = self.plan;
        if !plan.goal.keeps_running() {
            plan.discard.extend(
                self.saved_in_part
                    .into_iter()
                    .filter(|(id, edits)| edits_of(*id) == Some(*edits))
                    .map(|(id, _)| id),
            );
        }
        plan
    }

    pub fn settled(&mut self, id: WorkbookId, saved: bool) -> Settled {
        if self.current != Some(id) {
            return Settled::Ignored;
        }
        self.current = None;
        if saved {
            Settled::Continue
        } else {
            Settled::Aborted
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stronger_goal_always_wins_the_merge() {
        use CloseGoal::{Quit, Restart};
        assert_eq!(Restart.outranking(Quit), Quit);
        assert_eq!(Quit.outranking(Restart), Quit);
        assert_eq!(Restart.outranking(Restart), Restart);
        assert_eq!(Quit.outranking(Quit), Quit);
    }

    #[cfg(windows)]
    #[test]
    fn hide_is_the_weakest_goal() {
        use CloseGoal::{Hide, Quit, Restart};
        assert_eq!(Hide.outranking(Restart), Restart);
        assert_eq!(Hide.outranking(Quit), Quit);
        assert_eq!(Restart.outranking(Hide), Restart);
        assert_eq!(Quit.outranking(Hide), Quit);
    }

    #[test]
    fn a_restart_never_starts_empty() {
        let choices = Choices::new(Vec::new(), false);
        assert!(choices.clone().starts_empty());
        assert!(!choices.closing_to(CloseGoal::Restart).starts_empty());
    }

    #[cfg(windows)]
    #[test]
    fn a_close_of_the_app_under_way_is_joined_before_anything_blocks() {
        let tab = Some(Purpose::Tab(WorkbookId(1)));
        let app = Some(Purpose::App);
        assert_eq!(CloseRoom::of(false, None, None, false), CloseRoom::Free);
        assert_eq!(CloseRoom::of(true, None, None, true), CloseRoom::AppClosing);
        assert_eq!(CloseRoom::of(false, app, None, true), CloseRoom::AppClosing);
        assert_eq!(
            CloseRoom::of(false, None, app, false),
            CloseRoom::AppClosing
        );
        assert_eq!(CloseRoom::of(false, tab, None, false), CloseRoom::Blocked);
        assert_eq!(CloseRoom::of(false, None, tab, false), CloseRoom::Blocked);
        assert_eq!(CloseRoom::of(false, None, None, true), CloseRoom::Blocked);
    }

    #[cfg(windows)]
    #[test]
    fn an_update_restarts_with_the_session_and_only_a_quit_beats_it() {
        use CloseGoal::{Hide, Quit, Restart, Update};
        let update = Update(Version::parse_bare("0.2.0").unwrap());
        assert!(!update.keeps_running());
        assert!(update.restarts());
        assert_eq!(update.outranking(Restart), update);
        assert_eq!(Restart.outranking(update), update);
        assert_eq!(Hide.outranking(update), update);
        assert_eq!(update.outranking(Quit), Quit);
        assert_eq!(Quit.outranking(update), Quit);
        let choices = Choices::new(Vec::new(), false);
        assert!(!choices.closing_to(update).starts_empty());
    }

    fn unsaved(id: u64, name: &str) -> Unsaved {
        Unsaved {
            id: WorkbookId(id),
            name: name.to_string(),
            folder: None,
            since_edit: None,
        }
    }

    fn three() -> Choices {
        Choices::new(
            vec![unsaved(1, "a"), unsaved(2, "b"), unsaved(3, "c")],
            true,
        )
    }

    #[test]
    fn ages_round_down_to_the_largest_unit() {
        let age = |seconds| Age::of(Duration::from_secs(seconds));
        assert_eq!(age(0), Age::Now);
        assert_eq!(age(59), Age::Now);
        assert_eq!(age(60), Age::Minutes(1));
        assert_eq!(age(4 * 60 + 30), Age::Minutes(4));
        assert_eq!(age(3_600), Age::Hours(1));
        assert_eq!(age(23 * 3_600 + 59), Age::Hours(23));
        assert_eq!(age(86_400), Age::Days(1));
        assert_eq!(age(3 * 86_400 + 5), Age::Days(3));
    }

    #[test]
    fn every_workbook_starts_selected_and_the_reopen_choice_follows_the_setting() {
        let choices = three();
        assert_eq!(choices.selected_count(), 3);
        assert!(choices.all_selected());
        assert!(choices.reopen);
        let empty_start = Choices::new(vec![unsaved(1, "a")], false);
        assert!(!empty_start.reopen);
        assert!(!empty_start.reopen_offered);
    }

    #[test]
    fn toggling_a_row_changes_only_that_row_and_the_select_all_state() {
        let mut choices = three();
        choices.toggle(1);
        assert!(choices.is_selected(0) && !choices.is_selected(1) && choices.is_selected(2));
        assert_eq!(choices.selected_count(), 2);
        assert!(!choices.all_selected());
        assert_eq!(choices.ids_to_save(), [WorkbookId(1), WorkbookId(3)]);
        assert_eq!(choices.ids_to_discard(), [WorkbookId(2)]);
        choices.toggle(9);
        assert_eq!(choices.selected_count(), 2);
    }

    #[test]
    fn select_all_selects_everything_unless_everything_is_already_selected() {
        let mut choices = three();
        choices.toggle(0);
        choices.toggle_all();
        assert!(choices.all_selected());
        choices.toggle_all();
        assert_eq!(choices.selected_count(), 0);
        assert!(choices.ids_to_save().is_empty());
        assert_eq!(choices.all_ids().len(), 3);
    }

    #[test]
    fn the_departure_saves_one_workbook_at_a_time_and_then_finishes() {
        let mut departure = Departure::closing_app(
            vec![WorkbookId(1), WorkbookId(3)],
            ClosePlan {
                discard: vec![WorkbookId(2)],
                start_empty: false,
                ..ClosePlan::default()
            },
        );
        assert_eq!(departure.next(), Next::Save(WorkbookId(1)));
        assert_eq!(departure.settled(WorkbookId(1), true), Settled::Continue);
        assert_eq!(departure.next(), Next::Save(WorkbookId(3)));
        assert_eq!(departure.settled(WorkbookId(3), true), Settled::Continue);
        assert_eq!(departure.next(), Next::Done);
        assert!(!departure.plan.keeps(WorkbookId(2)));
        assert!(departure.plan.keeps(WorkbookId(1)));
    }

    // A quit that saved `saved` in part when it had five edits.
    fn quit_after_a_save_in_part(saved: WorkbookId, goal: CloseGoal) -> Departure {
        let plan = ClosePlan {
            goal,
            ..ClosePlan::default()
        };
        let mut departure = Departure::closing_app(vec![saved], plan);
        departure.next();
        departure.saved_in_part(saved, 5);
        departure.settled(saved, true);
        departure
    }

    #[test]
    fn what_a_save_left_out_is_given_up_unless_it_was_edited_since() {
        let saved = WorkbookId(1);
        let departure = || quit_after_a_save_in_part(saved, CloseGoal::Quit);
        assert!(!departure().into_plan(|_| Some(5)).keeps(saved));
        assert!(departure().into_plan(|_| Some(6)).keeps(saved));
        assert!(departure().into_plan(|_| None).keeps(saved));
    }

    #[cfg(windows)]
    #[test]
    fn a_window_that_hides_gives_up_nothing() {
        let saved = WorkbookId(1);
        let departure = quit_after_a_save_in_part(saved, CloseGoal::Hide);
        assert!(departure.into_plan(|_| Some(5)).keeps(saved));
    }

    #[test]
    fn a_save_outside_the_close_gives_up_nothing() {
        let mut departure = Departure::closing_app(vec![WorkbookId(1)], ClosePlan::default());
        departure.next();
        departure.saved_in_part(WorkbookId(2), 5);
        assert!(departure.into_plan(|_| Some(5)).keeps(WorkbookId(2)));
    }

    #[test]
    fn a_save_that_did_not_happen_aborts_the_close() {
        let mut departure = Departure::closing_tab(WorkbookId(7));
        assert_eq!(departure.next(), Next::Save(WorkbookId(7)));
        assert_eq!(departure.settled(WorkbookId(7), false), Settled::Aborted);
        assert_eq!(departure.current(), None);
    }

    #[test]
    fn an_outcome_for_another_workbook_is_ignored() {
        let mut departure = Departure::closing_tab(WorkbookId(7));
        assert_eq!(departure.settled(WorkbookId(7), true), Settled::Ignored);
        departure.next();
        assert_eq!(departure.settled(WorkbookId(8), false), Settled::Ignored);
        assert_eq!(departure.current(), Some(WorkbookId(7)));
    }

    #[test]
    fn only_the_workbook_being_saved_reports_the_purpose_of_the_close() {
        let mut departure = Departure::closing_app(vec![WorkbookId(1)], ClosePlan::default());
        assert_eq!(departure.purpose_waiting_on(WorkbookId(1)), None);
        departure.next();
        assert_eq!(
            departure.purpose_waiting_on(WorkbookId(1)),
            Some(Purpose::App)
        );
        assert_eq!(departure.purpose_waiting_on(WorkbookId(2)), None);
        departure.settled(WorkbookId(1), false);
        assert_eq!(departure.purpose_waiting_on(WorkbookId(1)), None);

        let mut tab = Departure::closing_tab(WorkbookId(3));
        tab.next();
        assert_eq!(
            tab.purpose_waiting_on(WorkbookId(3)),
            Some(Purpose::Tab(WorkbookId(3)))
        );
    }

    #[test]
    fn the_default_plan_keeps_every_workbook_and_the_session() {
        let plan = ClosePlan::default();
        assert!(plan.keeps(WorkbookId(1)));
        assert!(!plan.start_empty);
    }
}

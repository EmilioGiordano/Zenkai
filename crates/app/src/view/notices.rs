use std::collections::VecDeque;
use std::time::Duration;

use gpui_kit::SharedString;
use zenkai_types::WorkbookId;

use crate::updates::Version;

const HISTORY_LIMIT: usize = 20;
pub(super) const WARNING_LIFETIME: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Expiry {
    Closed,
    Held,
    Gone,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Lifetime {
    UntilReplaced,
    UntilOpen,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum NoticeKind {
    Plain,
    UpdateAvailable(Version),
    #[cfg(windows)]
    UpdateDownloading(Version),
    #[cfg(windows)]
    UpdateReady(Version),
    #[cfg(windows)]
    UpdateNotVerified(Version),
    #[cfg(windows)]
    UpdateBlocked(Version),
    #[cfg(windows)]
    UpdateNotInstalled,
    #[cfg(windows)]
    Updated(Version),
}

// The workbook whose formatting a notice tells is not all shown, and what the notice says without it.
#[derive(Clone, Debug)]
struct RulesLeftOut {
    workbook: WorkbookId,
    rest: Option<SharedString>,
}

#[derive(Clone, Debug)]
pub(super) struct Notice {
    id: u64,
    pub kind: NoticeKind,
    pub severity: Severity,
    pub text: SharedString,
    detail: Option<SharedString>,
    rules_left_out: Option<RulesLeftOut>,
    pub lifetime: Lifetime,
    pub time: SharedString,
}

impl Notice {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn detail(&self) -> Option<&SharedString> {
        self.detail.as_ref()
    }

    pub fn is_update_available(&self) -> bool {
        matches!(self.kind, NoticeKind::UpdateAvailable(_))
    }

    // The cards whose way forward is the Releases page.
    pub fn leads_to_releases(&self) -> bool {
        #[cfg(windows)]
        if matches!(self.kind, NoticeKind::UpdateBlocked(_)) {
            return true;
        }
        self.is_update_available()
    }

    pub fn leads_to_install_page(&self) -> bool {
        #[cfg(windows)]
        {
            matches!(self.kind, NoticeKind::UpdateNotInstalled)
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn is_update(&self) -> bool {
        self.kind != NoticeKind::Plain
    }

    pub fn copy_text(&self) -> String {
        match &self.detail {
            Some(detail) => format!(
                "{}
{detail}",
                self.text
            ),
            None => self.text.to_string(),
        }
    }
}

// Info goes to the status bar only; a warning, an error or an update notice also gets a card.
// The card is one slot: an update card never takes it from a problem, and gets it back after.
#[derive(Default)]
pub(super) struct Notices {
    status: Option<Notice>,
    card: Option<Notice>,
    held_update: Option<Notice>,
    shown_update: Option<Version>,
    history: VecDeque<Notice>,
    next_id: u64,
}

impl Notices {
    pub fn post(
        &mut self,
        severity: Severity,
        text: SharedString,
        detail: Option<SharedString>,
        lifetime: Lifetime,
        time: SharedString,
    ) -> u64 {
        let notice = self.record(NoticeKind::Plain, severity, text, detail, lifetime, time);
        let id = notice.id;
        if severity != Severity::Info {
            if let Some(displaced) = self.card.take()
                && displaced.is_update()
            {
                self.held_update = Some(displaced);
            }
            self.card = Some(notice.clone());
        }
        self.status = Some(notice);
        id
    }

    // `kind` is one of the update kinds; their cards never time out.
    pub fn post_update(&mut self, kind: NoticeKind, text: SharedString, time: SharedString) {
        let notice = self.record(
            kind,
            Severity::Info,
            text,
            None,
            Lifetime::UntilReplaced,
            time,
        );
        if self.card.as_ref().is_some_and(|card| !card.is_update()) {
            self.held_update = Some(notice);
        } else {
            self.show_update(notice);
        }
    }

    // The version of an update card that came on screen since the last call, so that it
    // counts as announced only once it was shown.
    pub fn take_shown_update(&mut self) -> Option<Version> {
        self.shown_update.take()
    }

    fn show_update(&mut self, notice: Notice) {
        if let NoticeKind::UpdateAvailable(version) = notice.kind {
            self.shown_update = Some(version);
        }
        self.card = Some(notice.clone());
        self.status = Some(notice);
    }

    fn restore_held_update(&mut self) {
        if self.card.is_none()
            && let Some(held) = self.held_update.take()
        {
            self.show_update(held);
        }
    }

    fn record(
        &mut self,
        kind: NoticeKind,
        severity: Severity,
        text: SharedString,
        detail: Option<SharedString>,
        lifetime: Lifetime,
        time: SharedString,
    ) -> Notice {
        let notice = Notice {
            id: self.next_id,
            kind,
            severity,
            text,
            detail,
            rules_left_out: None,
            lifetime,
            time,
        };
        self.next_id += 1;
        if self.history.len() == HISTORY_LIMIT {
            self.history.pop_front();
        }
        self.history.push_back(notice.clone());
        notice
    }

    pub fn status(&self) -> Option<&Notice> {
        self.status.as_ref()
    }

    pub fn card(&self) -> Option<&Notice> {
        self.card.as_ref()
    }

    pub fn newest_first(&self) -> impl Iterator<Item = &Notice> {
        self.history.iter().rev()
    }

    pub fn len(&self) -> usize {
        self.history.len()
    }

    pub fn index_of(&self, id: Option<u64>) -> usize {
        id.and_then(|id| self.newest_first().position(|notice| notice.id == id))
            .unwrap_or(0)
    }

    pub fn id_at(&self, index: usize) -> Option<u64> {
        self.newest_first().nth(index).map(Notice::id)
    }

    pub fn dismiss_card(&mut self) {
        let Some(card) = self.card.take() else {
            return;
        };
        if self
            .status
            .as_ref()
            .is_some_and(|status| status.id == card.id)
        {
            self.status = None;
        }
        self.restore_held_update();
    }

    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    fn shown_with_id(&mut self, id: u64) -> impl Iterator<Item = &mut Notice> {
        let shown = self.status.iter_mut().chain(&mut self.card);
        shown.filter(move |notice| notice.id == id)
    }

    // The notice says only that the rules of the workbook are left out.
    pub fn tie_to_rules(&mut self, id: u64, workbook: WorkbookId) {
        for notice in self.shown_with_id(id) {
            notice.rules_left_out = Some(RulesLeftOut {
                workbook,
                rest: None,
            });
        }
    }

    // Goes on with `text`, which tells that the rules of the workbook are left out, in the problem
    // on the card, when it was posted from `since` on. False when there is none.
    #[must_use]
    pub fn add_rules_to_card(&mut self, since: u64, workbook: WorkbookId, text: &str) -> bool {
        let Some(card) = self
            .card
            .as_ref()
            .filter(|card| card.id >= since && !card.is_update())
        else {
            return false;
        };
        let (id, rest) = (card.id, card.text.clone());
        let both = SharedString::from(format!("{rest} {text}"));
        for notice in self.shown_with_id(id) {
            notice.text = both.clone();
            notice.rules_left_out = Some(RulesLeftOut {
                workbook,
                rest: Some(rest.clone()),
            });
        }
        for notice in self.history.iter_mut().filter(|notice| notice.id == id) {
            notice.text = both.clone();
        }
        true
    }

    // Every rule of the workbook is shown again, so what was said of them goes off the screen and
    // the rest of its notice stays. The history keeps it.
    pub fn withdraw_rules(&mut self, workbook: WorkbookId) {
        self.withdraw_rules_of(|held| held == workbook);
    }

    // As `withdraw_rules`, of every workbook that is not the one on screen.
    pub fn withdraw_rules_off_screen(&mut self, on_screen: Option<WorkbookId>) {
        self.withdraw_rules_of(|held| Some(held) != on_screen);
    }

    fn withdraw_rules_of(&mut self, is_withdrawn: impl Fn(WorkbookId) -> bool) {
        for shown in [&mut self.status, &mut self.card] {
            let Some(notice) = shown else {
                continue;
            };
            let Some(rules) = notice
                .rules_left_out
                .take_if(|rules| is_withdrawn(rules.workbook))
            else {
                continue;
            };
            match rules.rest {
                Some(rest) => notice.text = rest,
                None => *shown = None,
            }
        }
        self.restore_held_update();
    }

    // A download that ended without a card of its own takes its progress card with it, also
    // one held behind a problem, so it never comes back stale.
    #[cfg(windows)]
    pub fn drop_download_card(&mut self) {
        let downloading = |notice: &Option<Notice>| {
            notice
                .as_ref()
                .is_some_and(|notice| matches!(notice.kind, NoticeKind::UpdateDownloading(_)))
        };
        if downloading(&self.held_update) {
            self.held_update = None;
        }
        if downloading(&self.card) {
            self.dismiss_card();
        }
    }

    // An update whose download is gone takes its Ready card with it, also one held behind a
    // problem, so it never offers a restart that has nothing to install.
    #[cfg(windows)]
    pub fn drop_ready_card(&mut self, version: Version) {
        let ready = |notice: &Option<Notice>| {
            notice
                .as_ref()
                .is_some_and(|notice| notice.kind == NoticeKind::UpdateReady(version))
        };
        if ready(&self.held_update) {
            self.held_update = None;
        }
        if ready(&self.card) {
            self.dismiss_card();
        }
    }

    // Only a warning times out, and never while the user is reading it.
    pub fn expire_warning(&mut self, id: u64, held: bool) -> Expiry {
        let is_that_warning = self
            .card
            .as_ref()
            .is_some_and(|card| card.id == id && card.severity == Severity::Warning);
        if !is_that_warning {
            return Expiry::Gone;
        }
        if held {
            return Expiry::Held;
        }
        self.dismiss_card();
        Expiry::Closed
    }

    // The history is kept: it is what the Messages panel shows. Returns the version of an update
    // card this call put back on screen, so the caller announces it.
    #[must_use]
    pub fn clear_on_open(&mut self) -> Option<Version> {
        let until_open = |notice: &mut Option<Notice>| {
            if notice
                .as_ref()
                .is_some_and(|notice| notice.lifetime == Lifetime::UntilOpen)
            {
                *notice = None;
            }
        };
        until_open(&mut self.status);
        until_open(&mut self.card);
        self.restore_held_update();
        self.take_shown_update()
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::WorkbookId;

    use super::{Expiry, HISTORY_LIMIT, Lifetime, NoticeKind, Notices, Severity};
    use crate::updates::Version;

    fn post(notices: &mut Notices, severity: Severity, text: &str, lifetime: Lifetime) -> u64 {
        notices.post(
            severity,
            text.to_string().into(),
            None,
            lifetime,
            "12:00:00".into(),
        )
    }

    fn texts(notices: &Notices) -> Vec<String> {
        notices.newest_first().map(|n| n.text.to_string()).collect()
    }

    #[test]
    fn a_notice_copies_its_detail_when_it_has_one_and_its_text_otherwise() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Error,
            "Short",
            Lifetime::UntilReplaced,
        );
        notices.post(
            Severity::Error,
            "Could not save a.xlsx".into(),
            Some("a.xlsx: Access denied (os error 5)".into()),
            Lifetime::UntilReplaced,
            "12:00:00".into(),
        );
        let copied: Vec<_> = notices.newest_first().map(|n| n.copy_text()).collect();
        assert_eq!(
            copied,
            [
                "Could not save a.xlsx
a.xlsx: Access denied (os error 5)",
                "Short"
            ]
        );
    }

    #[test]
    fn a_warning_card_closes_when_its_time_is_up() {
        let mut notices = Notices::default();
        let id = post(
            &mut notices,
            Severity::Warning,
            "Careful",
            Lifetime::UntilReplaced,
        );
        assert_eq!(notices.expire_warning(id, false), Expiry::Closed);
        assert!(notices.card().is_none());
        assert!(notices.status().is_none());
        assert_eq!(notices.len(), 1);
    }

    #[test]
    fn a_warning_card_that_is_hovered_or_focused_stays() {
        let mut notices = Notices::default();
        let id = post(
            &mut notices,
            Severity::Warning,
            "Careful",
            Lifetime::UntilReplaced,
        );
        assert_eq!(notices.expire_warning(id, true), Expiry::Held);
        assert!(notices.card().is_some());
    }

    #[test]
    fn an_error_card_never_times_out() {
        let mut notices = Notices::default();
        let id = post(
            &mut notices,
            Severity::Error,
            "Disk full",
            Lifetime::UntilReplaced,
        );
        assert_eq!(notices.expire_warning(id, false), Expiry::Gone);
        assert!(notices.card().is_some());
    }

    #[test]
    fn the_timer_of_a_replaced_warning_leaves_the_newer_card_alone() {
        let mut notices = Notices::default();
        let old = post(
            &mut notices,
            Severity::Warning,
            "First",
            Lifetime::UntilReplaced,
        );
        post(
            &mut notices,
            Severity::Warning,
            "Second",
            Lifetime::UntilReplaced,
        );
        assert_eq!(notices.expire_warning(old, false), Expiry::Gone);
        assert_eq!(
            notices.card().map(|n| n.text.to_string()).as_deref(),
            Some("Second")
        );
    }

    #[test]
    fn the_warning_lifetime_is_eight_seconds() {
        assert_eq!(super::WARNING_LIFETIME.as_secs(), 8);
    }

    #[test]
    fn the_history_lists_the_newest_first() {
        let mut notices = Notices::default();
        for text in ["one", "two", "three"] {
            post(&mut notices, Severity::Info, text, Lifetime::UntilReplaced);
        }
        assert_eq!(texts(&notices), ["three", "two", "one"]);
    }

    #[test]
    fn the_history_keeps_only_the_last_twenty() {
        let mut notices = Notices::default();
        for index in 0..HISTORY_LIMIT + 5 {
            post(
                &mut notices,
                Severity::Info,
                &index.to_string(),
                Lifetime::UntilReplaced,
            );
        }
        let kept = texts(&notices);
        assert_eq!(kept.len(), HISTORY_LIMIT);
        assert_eq!(kept.first().map(String::as_str), Some("24"));
        assert_eq!(kept.last().map(String::as_str), Some("5"));
    }

    #[test]
    fn info_goes_to_the_status_bar_without_a_card() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Info,
            "Saved",
            Lifetime::UntilReplaced,
        );
        assert!(notices.card().is_none());
        assert_eq!(
            notices.status().map(|n| n.text.to_string()).as_deref(),
            Some("Saved")
        );
    }

    fn version(text: &str) -> Version {
        Version::parse_bare(text).unwrap()
    }

    fn post_update(notices: &mut Notices, text: &str) {
        notices.post_update(
            NoticeKind::UpdateAvailable(version("0.1.1")),
            text.to_string().into(),
            "12:00:00".into(),
        );
    }

    fn card_text(notices: &Notices) -> Option<String> {
        notices.card().map(|card| card.text.to_string())
    }

    #[test]
    fn an_update_notice_gets_a_card_that_never_times_out() {
        let mut notices = Notices::default();
        post_update(&mut notices, "Zenkai 0.1.1");
        let card = notices.card().unwrap();
        assert!(card.is_update_available());
        assert_eq!(card.severity, Severity::Info);
        let id = card.id();
        assert_eq!(notices.expire_warning(id, false), Expiry::Gone);
        assert!(notices.card().is_some());
        assert_eq!(notices.take_shown_update(), Some(version("0.1.1")));
        assert_eq!(notices.take_shown_update(), None);
    }

    #[test]
    fn an_info_notice_after_an_update_notice_keeps_the_card() {
        let mut notices = Notices::default();
        post_update(&mut notices, "Zenkai 0.1.1");
        post(
            &mut notices,
            Severity::Info,
            "Saved",
            Lifetime::UntilReplaced,
        );
        assert!(
            notices
                .card()
                .is_some_and(|card| card.is_update_available())
        );
    }

    #[test]
    fn an_update_notice_waits_behind_a_problem_card_and_is_not_shown_yet() {
        let mut notices = Notices::default();
        let error = post(
            &mut notices,
            Severity::Error,
            "Disk full",
            Lifetime::UntilReplaced,
        );
        post_update(&mut notices, "Zenkai 0.1.1");
        assert_eq!(card_text(&notices).as_deref(), Some("Disk full"));
        assert_eq!(notices.take_shown_update(), None);
        assert_eq!(notices.card().map(|card| card.id()), Some(error));
    }

    #[test]
    fn a_held_update_notice_comes_when_the_problem_is_dismissed() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Error,
            "Disk full",
            Lifetime::UntilReplaced,
        );
        post_update(&mut notices, "Zenkai 0.1.1");
        notices.dismiss_card();
        assert_eq!(card_text(&notices).as_deref(), Some("Zenkai 0.1.1"));
        assert_eq!(notices.take_shown_update(), Some(version("0.1.1")));
    }

    #[test]
    fn a_warning_over_an_update_notice_gives_it_back_when_it_times_out() {
        let mut notices = Notices::default();
        post_update(&mut notices, "Zenkai 0.1.1");
        notices.take_shown_update();
        let warning = post(
            &mut notices,
            Severity::Warning,
            "Careful",
            Lifetime::UntilReplaced,
        );
        assert_eq!(card_text(&notices).as_deref(), Some("Careful"));
        assert_eq!(notices.expire_warning(warning, false), Expiry::Closed);
        assert_eq!(card_text(&notices).as_deref(), Some("Zenkai 0.1.1"));
        assert_eq!(notices.take_shown_update(), Some(version("0.1.1")));
    }

    #[test]
    fn rules_shown_again_take_back_only_what_was_said_of_their_workbook() {
        let (one, other) = (WorkbookId(1), WorkbookId(2));
        let mut notices = Notices::default();
        post_update(&mut notices, "Zenkai 0.1.1");
        let id = post(
            &mut notices,
            Severity::Warning,
            "Rules.",
            Lifetime::UntilOpen,
        );
        notices.tie_to_rules(id, one);
        notices.withdraw_rules(other);
        assert_eq!(card_text(&notices).as_deref(), Some("Rules."));
        notices.withdraw_rules(one);
        assert_eq!(card_text(&notices).as_deref(), Some("Zenkai 0.1.1"));

        assert!(!notices.add_rules_to_card(0, one, "Rules."));
        let since = notices.next_id();
        post(
            &mut notices,
            Severity::Warning,
            "Read-only.",
            Lifetime::UntilOpen,
        );
        assert!(!notices.add_rules_to_card(since + 1, one, "Rules."));
        assert!(notices.add_rules_to_card(since, one, "Rules."));
        let both = Some("Read-only. Rules.");
        assert_eq!(card_text(&notices).as_deref(), both);
        assert_eq!(texts(&notices).first().map(String::as_str), both);
        notices.withdraw_rules(other);
        assert_eq!(card_text(&notices).as_deref(), both);
        notices.withdraw_rules(one);
        assert_eq!(card_text(&notices).as_deref(), Some("Read-only."));
        let status = notices.status().map(|notice| notice.text.to_string());
        assert_eq!(status.as_deref(), Some("Read-only."));
        assert_eq!(texts(&notices).first().map(String::as_str), both);
    }

    #[test]
    fn rules_are_told_only_while_their_workbook_is_on_screen() {
        let (one, other) = (WorkbookId(1), WorkbookId(2));
        for on_screen in [Some(other), None] {
            let mut notices = Notices::default();
            post(
                &mut notices,
                Severity::Error,
                "Failed.",
                Lifetime::UntilReplaced,
            );
            assert!(notices.add_rules_to_card(0, one, "Rules."));
            notices.withdraw_rules_off_screen(Some(one));
            assert_eq!(card_text(&notices).as_deref(), Some("Failed. Rules."));
            notices.withdraw_rules_off_screen(on_screen);
            assert_eq!(card_text(&notices).as_deref(), Some("Failed."));
        }
    }

    #[test]
    fn a_second_problem_keeps_the_displaced_update_notice() {
        let mut notices = Notices::default();
        post_update(&mut notices, "Zenkai 0.1.1");
        for text in ["one", "two"] {
            post(
                &mut notices,
                Severity::Warning,
                text,
                Lifetime::UntilReplaced,
            );
        }
        notices.dismiss_card();
        assert_eq!(card_text(&notices).as_deref(), Some("Zenkai 0.1.1"));
    }

    #[test]
    fn a_newer_update_notice_replaces_the_one_on_screen() {
        let mut notices = Notices::default();
        post_update(&mut notices, "Zenkai 0.1.1");
        notices.post_update(
            NoticeKind::UpdateAvailable(version("0.1.2")),
            "Zenkai 0.1.2".into(),
            "12:00:00".into(),
        );
        assert_eq!(card_text(&notices).as_deref(), Some("Zenkai 0.1.2"));
        notices.dismiss_card();
        assert!(notices.card().is_none());
    }

    #[test]
    fn a_held_update_notice_comes_when_an_until_open_problem_clears() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Warning,
            "Unsupported",
            Lifetime::UntilOpen,
        );
        post_update(&mut notices, "Zenkai 0.1.1");
        assert_eq!(notices.clear_on_open(), Some(version("0.1.1")));
        assert_eq!(card_text(&notices).as_deref(), Some("Zenkai 0.1.1"));
        assert_eq!(notices.take_shown_update(), None);
    }

    #[test]
    fn info_does_not_close_an_open_card() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Error,
            "Disk full",
            Lifetime::UntilReplaced,
        );
        post(
            &mut notices,
            Severity::Info,
            "Saved",
            Lifetime::UntilReplaced,
        );
        assert_eq!(
            notices.card().map(|n| n.text.to_string()).as_deref(),
            Some("Disk full")
        );
        assert_eq!(
            notices.status().map(|n| n.text.to_string()).as_deref(),
            Some("Saved")
        );
    }

    #[test]
    fn a_warning_replaces_an_error_card() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Error,
            "Disk full",
            Lifetime::UntilReplaced,
        );
        post(
            &mut notices,
            Severity::Warning,
            "Read-only",
            Lifetime::UntilReplaced,
        );
        let card = notices.card().unwrap();
        assert_eq!(card.severity, Severity::Warning);
        assert_eq!(card.text.as_ref(), "Read-only");
    }

    #[test]
    fn dismissing_the_card_clears_its_status_line_but_not_the_history() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Error,
            "Disk full",
            Lifetime::UntilReplaced,
        );
        notices.dismiss_card();
        assert!(notices.card().is_none());
        assert!(notices.status().is_none());
        assert_eq!(notices.len(), 1);
    }

    #[test]
    fn dismissing_the_card_keeps_a_newer_status_line() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Error,
            "Disk full",
            Lifetime::UntilReplaced,
        );
        post(
            &mut notices,
            Severity::Info,
            "Saved",
            Lifetime::UntilReplaced,
        );
        notices.dismiss_card();
        assert_eq!(
            notices.status().map(|n| n.text.to_string()).as_deref(),
            Some("Saved")
        );
    }

    #[test]
    fn a_warning_that_times_out_keeps_a_newer_status_line() {
        let mut notices = Notices::default();
        let id = post(
            &mut notices,
            Severity::Warning,
            "Careful",
            Lifetime::UntilReplaced,
        );
        post(
            &mut notices,
            Severity::Info,
            "Saved",
            Lifetime::UntilReplaced,
        );
        assert_eq!(notices.expire_warning(id, false), Expiry::Closed);
        assert_eq!(
            notices.status().map(|n| n.text.to_string()).as_deref(),
            Some("Saved")
        );
    }

    #[test]
    fn opening_a_file_clears_what_lasts_until_then_and_keeps_the_history() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Warning,
            "Unsupported",
            Lifetime::UntilOpen,
        );
        assert_eq!(notices.clear_on_open(), None);
        assert!(notices.card().is_none());
        assert!(notices.status().is_none());
        assert_eq!(notices.len(), 1);
    }

    #[test]
    fn opening_a_file_keeps_what_lasts_until_replaced() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Error,
            "Disk full",
            Lifetime::UntilReplaced,
        );
        assert_eq!(notices.clear_on_open(), None);
        assert!(notices.card().is_some());
        assert!(notices.status().is_some());
    }

    #[test]
    fn the_selection_follows_its_notice_when_newer_ones_arrive() {
        let mut notices = Notices::default();
        post(&mut notices, Severity::Info, "a", Lifetime::UntilReplaced);
        post(&mut notices, Severity::Info, "b", Lifetime::UntilReplaced);
        let selected = notices.id_at(1);
        post(&mut notices, Severity::Info, "c", Lifetime::UntilReplaced);
        assert_eq!(notices.index_of(selected), 2);
    }

    #[test]
    fn a_selection_dropped_by_the_cap_falls_back_to_the_newest() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Info,
            "first",
            Lifetime::UntilReplaced,
        );
        let selected = notices.id_at(0);
        for index in 0..HISTORY_LIMIT {
            post(
                &mut notices,
                Severity::Info,
                &index.to_string(),
                Lifetime::UntilReplaced,
            );
        }
        assert_eq!(notices.index_of(selected), 0);
    }

    #[cfg(windows)]
    #[test]
    fn a_download_card_waits_behind_a_problem_and_announces_nothing() {
        let mut notices = Notices::default();
        post(
            &mut notices,
            Severity::Error,
            "Disk full",
            Lifetime::UntilReplaced,
        );
        notices.post_update(
            NoticeKind::UpdateDownloading(version("0.1.1")),
            "Downloading".into(),
            "12:00:00".into(),
        );
        assert_eq!(card_text(&notices).as_deref(), Some("Disk full"));
        notices.dismiss_card();
        assert_eq!(card_text(&notices).as_deref(), Some("Downloading"));
        assert!(notices.card().is_some_and(|card| card.is_update()));
        assert_eq!(notices.take_shown_update(), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_dropped_download_card_does_not_come_back() {
        let mut notices = Notices::default();
        notices.post_update(
            NoticeKind::UpdateDownloading(version("0.1.1")),
            "Downloading".into(),
            "12:00:00".into(),
        );
        notices.drop_download_card();
        assert!(notices.card().is_none());
        assert!(notices.status().is_none());

        notices.post_update(
            NoticeKind::UpdateDownloading(version("0.1.1")),
            "Downloading".into(),
            "12:00:00".into(),
        );
        post(
            &mut notices,
            Severity::Error,
            "Disk full",
            Lifetime::UntilReplaced,
        );
        notices.drop_download_card();
        assert_eq!(card_text(&notices).as_deref(), Some("Disk full"));
        notices.dismiss_card();
        assert!(notices.card().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn an_uninstalled_update_card_leads_to_the_install_page_and_not_releases() {
        let mut notices = Notices::default();
        notices.post_update(
            NoticeKind::UpdateNotInstalled,
            "Install Zenkai".into(),
            "12:00:00".into(),
        );
        let card = notices.card().unwrap();
        assert!(card.is_update());
        assert!(card.leads_to_install_page());
        assert!(!card.leads_to_releases());
        assert_eq!(notices.take_shown_update(), None);
    }
}

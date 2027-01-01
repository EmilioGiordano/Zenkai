use gpui_kit::Context;
use zenkai_engine::Engine;
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::{Severity, Workspace};

impl Workspace {
    // Of the workbook on screen, unless it was told. The sentence goes after the warning on the
    // card when that was posted from `since` on, so that neither hides the other.
    pub(super) fn tell_rules_left_out(&mut self, since: u64, cx: &mut Context<Self>) {
        let Some(id) = self.documents.sheet_on_screen().map(|document| document.id) else {
            return;
        };
        let Some(document) = self.documents.get_mut(id) else {
            return;
        };
        let Some(left_out) = document
            .workbook()
            .map(|workbook| workbook.conditional_formatting_rules_left_out() != 0)
        else {
            return;
        };
        let told = std::mem::replace(&mut document.rules_left_out_told, left_out);
        if left_out && !told {
            self.warn_of_rules_left_out(since, cx);
        }
    }

    fn warn_of_rules_left_out(&mut self, since: u64, cx: &mut Context<Self>) {
        let text = t!("notice.rules_left_out");
        if self.notices.add_to_card(since, text) {
            cx.notify();
        } else {
            self.notify_until_open(Severity::Warning, text, cx);
        }
    }

    // After an edit, which tells it again only if every rule was shown in between. A workbook an
    // agent edits off screen tells it once it is shown.
    pub(super) fn follow_rules_left_out(
        &mut self,
        id: WorkbookId,
        left_out: bool,
        cx: &mut Context<Self>,
    ) {
        let on_screen = self.documents.sheet_on_screen();
        let is_shown = on_screen.is_some_and(|document| document.id == id);
        let Some(document) = self.documents.get_mut(id) else {
            return;
        };
        if left_out {
            if is_shown && !std::mem::replace(&mut document.rules_left_out_told, true) {
                self.warn_of_rules_left_out(self.notices.next_id(), cx);
            }
        } else if std::mem::take(&mut document.rules_left_out_told) {
            self.notices.withdraw(t!("notice.rules_left_out"));
            self.announce_shown_update(cx);
            cx.notify();
        }
    }
}

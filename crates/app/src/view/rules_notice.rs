use gpui_kit::Context;
use zenkai_engine::Engine;
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::workbooks::Opened;
use super::{Severity, Workspace};

impl Workspace {
    // What to tell of the rules not shown as the workbook opens. One that comes back from rest
    // told it before.
    pub(super) fn rules_left_out_text(&mut self, opened: Opened) -> Option<&'static str> {
        let document = self.documents.active_mut()?;
        let left_out = document.workbook()?.conditional_formatting_rules_left_out() != 0;
        let told = std::mem::replace(&mut document.rules_left_out_told, left_out);
        (left_out && !told && opened != Opened::Woken).then(|| t!("notice.rules_left_out"))
    }

    pub(super) fn with_rules_left_out(&mut self, warning: String, opened: Opened) -> String {
        match self.rules_left_out_text(opened) {
            Some(rules) => format!("{warning} {rules}"),
            None => warning,
        }
    }

    // After an edit, which tells it again only if every rule was shown in between.
    pub(super) fn follow_rules_left_out(
        &mut self,
        id: WorkbookId,
        left_out: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.get_mut(id) else {
            return;
        };
        let told = std::mem::replace(&mut document.rules_left_out_told, left_out);
        let text = t!("notice.rules_left_out");
        if left_out && !told {
            self.notify(Severity::Warning, text, cx);
        } else if told && !left_out {
            self.notices.withdraw(text);
            self.announce_shown_update(cx);
            cx.notify();
        }
    }
}

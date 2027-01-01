use gpui_kit::*;
use zenkai_engine::{EngineError, HighlightRule, ValueField, ValueProblem, ValueRefused};
use zenkai_i18n::t;

use super::condfmt::CondFmt;
use super::{Severity, Workspace};
use crate::condfmt::build_rule;

enum Check {
    Stale,
    Busy,
    Done {
        rule: HighlightRule,
        outcome: Result<Option<ValueRefused>, EngineError>,
    },
}

enum Verdict {
    Ignore,
    Stale,
    StillCalculating,
    Add(HighlightRule),
    Valid,
    Refused {
        text: String,
        focus: Option<ValueField>,
    },
    Failed(EngineError),
}

// Leaving a field only shows what is wrong; OK is what takes the user back to it, so Tab out of
// an empty field never traps the keyboard.
fn verdict(check: Option<Check>, apply: bool) -> Verdict {
    match check {
        None => Verdict::Ignore,
        Some(Check::Stale) => Verdict::Stale,
        Some(Check::Busy) if apply => Verdict::StillCalculating,
        Some(Check::Busy) => Verdict::Ignore,
        Some(Check::Done {
            rule,
            outcome: Ok(None),
        }) if apply => Verdict::Add(rule),
        Some(Check::Done {
            outcome: Ok(None), ..
        }) => Verdict::Valid,
        Some(Check::Done {
            outcome: Ok(Some(refused)),
            ..
        }) => Verdict::Refused {
            text: refusal_text(&refused),
            focus: apply.then_some(refused.field),
        },
        Some(Check::Done {
            outcome: Err(EngineError::UnknownSheet(_)),
            ..
        }) => Verdict::Refused {
            text: t!("condfmt.unknown_sheet").to_string(),
            focus: None,
        },
        Some(Check::Done {
            outcome: Err(error),
            ..
        }) => Verdict::Failed(error),
    }
}

fn refusal_text(refused: &ValueRefused) -> String {
    match refused.problem {
        ValueProblem::Empty => t!("condfmt.empty").to_string(),
        ValueProblem::TooLong => {
            t!("condfmt.too_long", count = zenkai_engine::MAX_VALUE_CHARS).to_string()
        }
        ValueProblem::NotAFormula => t!("condfmt.not_formula").to_string(),
    }
}

impl Workspace {
    fn focus_condfmt_field(&self, field: ValueField, window: &mut Window, cx: &mut Context<Self>) {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return;
        };
        dialog.input_of(field).update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
    }

    pub(super) fn apply_condfmt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.validate_condfmt(window, cx, true);
    }

    fn check_condfmt(&self, cx: &App) -> Option<Check> {
        let CondFmt::Dialog(dialog) = &self.condfmt else {
            return None;
        };
        let Some(document) = self.documents.active() else {
            return Some(Check::Stale);
        };
        if !dialog.origin.is_current(document) {
            return Some(Check::Stale);
        }
        let (first, second) = dialog.texts(cx);
        let rule = build_rule(dialog.kind, &first, &second, dialog.repeats);
        let Some(mut workbook) = document.workbook_mut() else {
            return Some(Check::Busy);
        };
        let outcome =
            workbook.highlight_rule_refusal(dialog.origin.sheet, &dialog.selection, &rule);
        Some(Check::Done { rule, outcome })
    }

    pub(super) fn validate_condfmt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply: bool,
    ) {
        if matches!(self.condfmt, CondFmt::Dialog(_))
            && let Some(readers) = self.stats_jobs.hold()
        {
            cx.spawn_in(window, async move |this, cx| {
                readers.left().await;
                let update = this.update_in(cx, |this, window, cx| {
                    this.validate_condfmt(window, cx, apply);
                    this.release_stats(cx);
                });
                if let Err(error) = update {
                    tracing::debug!(%error, "workspace closed before a rule was checked");
                }
            })
            .detach();
            return;
        }
        match verdict(self.check_condfmt(cx), apply) {
            Verdict::Ignore => {}
            Verdict::Stale => self.close_condfmt_with_stale(window, cx),
            Verdict::StillCalculating => {
                self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            }
            Verdict::Add(rule) => self.start_condfmt_add(window, cx, rule),
            Verdict::Valid => self.refuse_condfmt(None, cx),
            Verdict::Refused { text, focus } => {
                self.refuse_condfmt(Some(text), cx);
                if let Some(field) = focus {
                    self.focus_condfmt_field(field, window, cx);
                }
            }
            Verdict::Failed(error) => self.notify(Severity::Error, error.to_string(), cx),
        }
    }

    fn refuse_condfmt(&mut self, text: Option<String>, cx: &mut Context<Self>) {
        if let CondFmt::Dialog(dialog) = &mut self.condfmt {
            dialog.refused = text;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{HighlightRule, ValueField, ValueProblem, ValueRefused};

    use super::{Check, Verdict, verdict};

    fn empty_first_field() -> Option<Check> {
        Some(Check::Done {
            rule: HighlightRule::GreaterThan(String::new()),
            outcome: Ok(Some(ValueRefused {
                field: ValueField::First,
                problem: ValueProblem::Empty,
            })),
        })
    }

    fn valid() -> Option<Check> {
        Some(Check::Done {
            rule: HighlightRule::GreaterThan("1".to_string()),
            outcome: Ok(None),
        })
    }

    #[test]
    fn leaving_a_refused_field_shows_the_reason_without_taking_the_focus_back() {
        assert!(matches!(
            verdict(empty_first_field(), false),
            Verdict::Refused { focus: None, .. }
        ));
    }

    #[test]
    fn ok_on_a_refused_field_takes_the_user_back_to_it() {
        assert!(matches!(
            verdict(empty_first_field(), true),
            Verdict::Refused {
                focus: Some(ValueField::First),
                ..
            }
        ));
    }

    #[test]
    fn a_valid_rule_is_added_on_ok_and_only_cleared_of_refusals_on_blur() {
        assert!(matches!(verdict(valid(), true), Verdict::Add(_)));
        assert!(matches!(verdict(valid(), false), Verdict::Valid));
    }

    #[test]
    fn a_busy_workbook_warns_on_ok_and_stays_silent_on_blur() {
        assert!(matches!(
            verdict(Some(Check::Busy), true),
            Verdict::StillCalculating
        ));
        assert!(matches!(verdict(Some(Check::Busy), false), Verdict::Ignore));
    }
}

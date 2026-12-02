use zenkai_engine::NumberTextOutcome;
use zenkai_i18n::t;

use super::Severity;
use super::error_convert::ConversionOutcome;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Settled {
    Pending,
    Silent,
    Converted(NumberTextOutcome),
    Ignored(usize),
}

impl Settled {
    pub(super) fn wrote_nothing(&self) -> bool {
        match self {
            Settled::Converted(outcome) => outcome.converted == 0 && outcome.skipped() == 0,
            Settled::Ignored(count) => *count == 0,
            Settled::Pending | Settled::Silent => true,
        }
    }
}

pub(super) fn settle(outcome: ConversionOutcome, edits_still_queued: bool) -> Settled {
    match outcome {
        ConversionOutcome::Converted(outcome) => Settled::Converted(outcome),
        ConversionOutcome::Ignored(count) => Settled::Ignored(count),
        ConversionOutcome::Waiting if edits_still_queued => Settled::Pending,
        ConversionOutcome::Waiting | ConversionOutcome::Failed => Settled::Silent,
    }
}

pub(super) fn conversion_report(outcome: &NumberTextOutcome) -> (Severity, String) {
    if outcome.converted == 0 && outcome.skipped() == 0 {
        return (Severity::Info, t!("error_checking.none_found").to_string());
    }
    let mut text = if outcome.converted == 0 {
        t!("error_checking.nothing_converted").to_string()
    } else {
        let converted = t!("error_checking.converted", count = outcome.converted);
        t!("error_checking.result", converted = converted)
    };
    let mut kept = Vec::new();
    if outcome.kept_zeros > 0 {
        kept.push(t!("error_checking.kept_zeros", count = outcome.kept_zeros));
    }
    if outcome.kept_long > 0 {
        kept.push(t!("error_checking.kept_long", count = outcome.kept_long));
    }
    if outcome.ambiguous > 0 {
        kept.push(t!(
            "error_checking.kept_ambiguous",
            count = outcome.ambiguous
        ));
    }
    if !kept.is_empty() {
        append_sentence(
            &mut text,
            &t!("error_checking.kept_as_text", list = kept.join(", ")),
        );
    }
    if outcome.merged > 0 {
        append_sentence(
            &mut text,
            &t!("error_checking.kept_merged", count = outcome.merged),
        );
    }
    if outcome.converted == 0 {
        append_sentence(&mut text, t!("error_checking.ignore_hint"));
    }
    if outcome.converted > 0 && outcome.hidden {
        append_sentence(&mut text, t!("error_checking.result_hidden"));
    }
    let severity = if outcome.converted > 0 && outcome.skipped() == 0 {
        Severity::Info
    } else {
        Severity::Warning
    };
    (severity, text)
}

// The undo hint ends without a period when it closes the line, as the other notices do.
fn append_sentence(text: &mut String, sentence: &str) {
    if !text.ends_with('.') {
        text.push('.');
    }
    text.push(' ');
    text.push_str(sentence);
}

pub(super) fn ignore_report(count: usize) -> String {
    t!("error_checking.ignored", count = count as u64)
}

#[cfg(test)]
mod tests {
    use super::{Settled, conversion_report, ignore_report, settle};
    use crate::view::notices::Severity;
    use zenkai_engine::NumberTextOutcome;

    fn outcome(
        converted: u64,
        zeros: u64,
        long: u64,
        ambiguous: u64,
        merged: u64,
    ) -> NumberTextOutcome {
        NumberTextOutcome {
            converted,
            kept_zeros: zeros,
            kept_long: long,
            ambiguous,
            merged,
            hidden: false,
        }
    }

    #[test]
    fn an_empty_selection_reports_that_nothing_was_found() {
        let (severity, text) = conversion_report(&outcome(0, 0, 0, 0, 0));
        assert_eq!(severity, Severity::Info);
        assert_eq!(text, "No numbers stored as text found.");
    }

    #[test]
    fn a_clean_conversion_reports_the_count_and_undo() {
        let (severity, text) = conversion_report(&outcome(5, 0, 0, 0, 0));
        assert_eq!(severity, Severity::Info);
        assert_eq!(text, "5 cells converted to numbers. Ctrl+Z to undo");
    }

    #[test]
    fn kept_cells_are_listed_with_their_reasons() {
        let (severity, text) = conversion_report(&outcome(4, 2, 1, 0, 0));
        assert_eq!(severity, Severity::Warning);
        assert_eq!(
            text,
            "4 cells converted to numbers. Ctrl+Z to undo. \
             Kept as text so no digits are lost: 2 with leading zeros, 1 with more than 15 digits."
        );
    }

    #[test]
    fn a_conversion_that_kept_everything_hints_at_ignore() {
        let (severity, text) = conversion_report(&outcome(0, 0, 1, 0, 0));
        assert_eq!(severity, Severity::Warning);
        assert_eq!(
            text,
            "Nothing was converted. Kept as text so no digits are lost: 1 with more than 15 digits. \
             Use Ignore error to hide their flags."
        );
    }

    #[test]
    fn merged_cells_are_counted_apart_from_the_kept_list() {
        let (severity, text) = conversion_report(&outcome(1, 0, 0, 0, 2));
        assert_eq!(severity, Severity::Warning);
        assert_eq!(
            text,
            "1 cell converted to a number. Ctrl+Z to undo. Skipped 2 merged cells."
        );
    }

    #[test]
    fn ignored_cells_report_their_count_and_undo() {
        assert_eq!(
            ignore_report(1),
            "Ignored the error in 1 cell. Ctrl+Z to undo"
        );
        assert_eq!(
            ignore_report(5),
            "Ignored the errors in 5 cells. Ctrl+Z to undo"
        );
    }

    #[test]
    fn a_waiting_slot_settles_only_while_edits_are_queued() {
        use super::ConversionOutcome;
        assert_eq!(settle(ConversionOutcome::Waiting, true), Settled::Pending);
        assert_eq!(settle(ConversionOutcome::Waiting, false), Settled::Silent);
        assert_eq!(settle(ConversionOutcome::Failed, true), Settled::Silent);
    }
}

use zenkai_engine::GoalSeekEnd;
use zenkai_i18n::t;
use zenkai_types::CellPos;

use super::Refusal;
use crate::line_size::Separator;

pub fn refusal_text(refusal: Refusal) -> String {
    match refusal {
        Refusal::SetShape => t!("goal.set_shape").to_string(),
        Refusal::SetSheet => t!("goal.set_sheet").to_string(),
        Refusal::SetNoFormula(cell) => t!("goal.set_no_formula", cell = cell),
        Refusal::ToNumber => t!("goal.to_number").to_string(),
        Refusal::ByShape => t!("goal.by_shape").to_string(),
        Refusal::BySheet => t!("goal.by_sheet").to_string(),
        Refusal::ByFormula(cell) => t!("goal.by_formula", cell = cell),
        Refusal::ByNumber(cell) => t!("goal.by_number", cell = cell),
        Refusal::SameCell => t!("goal.same_cell").to_string(),
        Refusal::ArrayOrMerged => t!("goal.array_or_merged").to_string(),
    }
}

pub fn headline(found: bool, set: CellPos) -> String {
    if found {
        t!("goal.found", cell = set)
    } else {
        t!("goal.not_found", cell = set)
    }
}

// What a search that did not reach the target leaves to say; a result that is text or an
// error has no distance, and its text is all the dialog shows.
pub fn closest_text(
    end: &GoalSeekEnd,
    target: f64,
    change: CellPos,
    original: &str,
    separator: Separator,
) -> Option<String> {
    if end.found {
        return None;
    }
    let miss = (end.reached? - target).abs();
    Some(t!(
        "goal.closest",
        count = end.iterations,
        miss = miss_text(miss, separator),
        cell = change,
        original = original
    ))
}

// At least three significant digits, the zeros after the last one dropped.
fn miss_text(miss: f64, separator: Separator) -> String {
    let decimals = if miss >= 100.0 {
        2
    } else if miss >= 1.0 {
        4
    } else {
        6
    };
    let text = format!("{miss:.decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text.as_str()
    };
    text.replace('.', &separator.symbol().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn end(found: bool, reached: Option<f64>, iterations: u32) -> GoalSeekEnd {
        GoalSeekEnd {
            found,
            input: 0.0,
            input_text: "0".to_string(),
            reached,
            reached_text: String::new(),
            iterations,
        }
    }

    #[test]
    fn the_headline_is_excels_own_wording() {
        assert_eq!(
            headline(true, at("B4")),
            "Goal Seeking with Cell B4 found a solution."
        );
        assert_eq!(
            headline(false, at("B4")),
            "Goal Seeking with Cell B4 may not have found a solution."
        );
    }

    #[test]
    fn a_miss_shows_what_is_left_to_the_target_and_what_cancel_restores() {
        let text = closest_text(
            &end(false, Some(-333.333), 100),
            -100.0,
            at("B1"),
            "6.00%",
            Separator::Dot,
        );
        assert_eq!(
            text.as_deref(),
            Some(
                "The closest value after 100 iterations is still 233.33 from the target. \
                 Cancel restores B1 to 6.00%."
            )
        );
    }

    #[test]
    fn a_found_solution_and_a_result_without_a_number_have_no_miss() {
        let found = end(true, Some(-400.0), 7);
        assert_eq!(
            closest_text(&found, -400.0, at("B1"), "6%", Separator::Dot),
            None
        );
        let text = end(false, None, 0);
        assert_eq!(
            closest_text(&text, -400.0, at("B1"), "6%", Separator::Dot),
            None
        );
    }

    #[test]
    fn the_miss_keeps_its_digits_and_follows_the_decimal_mark() {
        assert_eq!(miss_text(233.333_333, Separator::Dot), "233.33");
        assert_eq!(miss_text(1_000_000.0, Separator::Dot), "1000000");
        assert_eq!(miss_text(2.5, Separator::Comma), "2,5");
        assert_eq!(miss_text(0.0012, Separator::Dot), "0.0012");
        assert_eq!(miss_text(0.001_234_567, Separator::Dot), "0.001235");
    }

    #[test]
    fn every_refusal_has_its_own_message_naming_the_cell_where_it_helps() {
        assert_eq!(
            refusal_text(Refusal::SetNoFormula(at("B2"))),
            "Set cell B2 does not hold a formula. Goal Seek needs a formula cell to reach the target."
        );
        assert_eq!(
            refusal_text(Refusal::ByFormula(at("B4"))),
            "By changing cell B4 must hold a constant, not a formula. Pick a different cell from Set cell."
        );
        assert_eq!(
            refusal_text(Refusal::ToNumber),
            "To value must be a number, for example -400."
        );
    }
}

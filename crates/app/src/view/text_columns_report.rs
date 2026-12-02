use zenkai_engine::SplitPlan;
use zenkai_i18n::t;

pub(super) fn confirm_lines(plan: &SplitPlan) -> Vec<String> {
    let mut lines = vec![if plan.overwritten > 0 {
        t!("ttc.replace.head").to_string()
    } else {
        t!("ttc.replace.head_change").to_string()
    }];
    if plan.overwritten > 0 {
        let range = overwrite_range_text(plan);
        lines.push(t!("ttc.replace.cells", count = plan.overwritten, range = range).to_string());
    }
    if plan.formulas > 0 {
        lines.push(t!("ttc.replace.formulas", count = plan.formulas).to_string());
    }
    if plan.general_zeros > 0 {
        lines.push(t!("ttc.replace.zeros", count = plan.general_zeros).to_string());
    }
    if plan.general_digits > 0 {
        lines.push(t!("ttc.replace.digits", count = plan.general_digits).to_string());
    }
    if plan.general_changed > 0 {
        lines.push(t!("ttc.replace.reworded", count = plan.general_changed).to_string());
    }
    if plan.general_dates > 0 {
        lines.push(t!("ttc.replace.dates_general", count = plan.general_dates).to_string());
    }
    if plan.date_unparsed > 0 {
        lines.push(t!("ttc.replace.dates", count = plan.date_unparsed).to_string());
    }
    if plan.wide_rows {
        lines.push(t!("ttc.replace.body.wide_rows").to_string());
    }
    lines.push(t!("ttc.replace.ask").to_string());
    lines
}

fn overwrite_range_text(plan: &SplitPlan) -> String {
    let Some(bound) = plan.overwrite_bound else {
        return String::new();
    };
    if plan.overwrite_areas <= 3 {
        return bound.to_string();
    }
    let first = plan
        .overwrite_first
        .map(|range| range.to_string())
        .unwrap_or_default();
    t!(
        "ttc.replace.range.more",
        first = first,
        count = plan.overwrite_areas - 1
    )
    .to_string()
}

pub(super) fn result_text(plan: &SplitPlan) -> String {
    let columns = t!("ttc.result.columns", count = u64::from(plan.widest)).to_string();
    let done = t!(
        "ttc.result.done",
        count = u64::from(plan.rows),
        rows = plan.rows,
        columns = columns
    )
    .to_string();
    let undo = t!("ttc.result.undo").to_string();
    if plan.not_text > 0 {
        let kept = t!("ttc.result.not_text", count = plan.not_text).to_string();
        format!("{done}. {kept}. {undo}")
    } else {
        format!("{done}. {undo}")
    }
}

pub(super) fn plan_is_clean(plan: &SplitPlan) -> bool {
    plan.overwritten == 0
        && plan.formulas == 0
        && plan.general_zeros == 0
        && plan.general_digits == 0
        && plan.general_changed == 0
        && plan.general_dates == 0
        && plan.date_unparsed == 0
}

#[cfg(test)]
mod tests {
    use zenkai_types::Range;

    use super::{confirm_lines, plan_is_clean, result_text};
    use zenkai_engine::SplitPlan;

    fn plan() -> SplitPlan {
        SplitPlan {
            source: Range::parse_a1("A1:A5").unwrap(),
            rows: 3,
            widest: 3,
            block: Range::parse_a1("A1:C5").unwrap(),
            overwritten: 0,
            overwrite_areas: 0,
            overwrite_bound: None,
            overwrite_first: None,
            formulas: 0,
            not_text: 0,
            general_zeros: 0,
            general_digits: 0,
            general_changed: 0,
            general_dates: 0,
            date_unparsed: 0,
            wide_rows: false,
        }
    }

    #[test]
    fn a_clean_scan_reports_only_the_split_and_how_to_undo() {
        assert!(plan_is_clean(&plan()));
        assert_eq!(
            result_text(&plan()),
            "3 rows split into 3 columns. Ctrl+Z to undo"
        );
    }

    #[test]
    fn the_result_counts_the_cells_that_were_not_text() {
        let mut plan = plan();
        plan.not_text = 2;
        assert_eq!(
            result_text(&plan),
            "3 rows split into 3 columns. 2 cells were not text and were left as they are. Ctrl+Z to undo"
        );
        plan.rows = 1;
        plan.widest = 1;
        plan.not_text = 1;
        assert_eq!(
            result_text(&plan),
            "1 row split into 1 column. 1 cell was not text and was left as it is. Ctrl+Z to undo"
        );
    }

    #[test]
    fn the_confirm_dialog_lists_every_loss_on_its_own_line() {
        let mut plan = plan();
        plan.overwritten = 3;
        plan.overwrite_areas = 1;
        plan.overwrite_bound = Some(Range::parse_a1("B2:B4").unwrap());
        plan.overwrite_first = Some(Range::parse_a1("B2:B4").unwrap());
        plan.formulas = 1;
        plan.general_zeros = 1;
        plan.general_digits = 2;
        plan.general_changed = 1;
        plan.general_dates = 1;
        plan.date_unparsed = 1;
        assert!(!plan_is_clean(&plan));
        assert_eq!(
            confirm_lines(&plan),
            [
                "There's already data here.",
                "3 cells with data (B2:B4) will be replaced.",
                "1 formula in the source will become a value.",
                "1 value in a General column will lose its leading zeros.",
                "2 values in General columns have more than 15 digits and will be rounded.",
                "1 value in a General column will be rewritten as a number.",
                "1 value in a General column will become a date.",
                "1 value in a Date column does not fit its date order and will stay text.",
                "Do you want to continue?",
            ]
        );
    }

    #[test]
    fn scattered_overwrites_name_the_first_area_and_how_many_more() {
        let mut plan = plan();
        plan.overwritten = 5;
        plan.overwrite_areas = 5;
        plan.overwrite_bound = Some(Range::parse_a1("B1:C5").unwrap());
        plan.overwrite_first = Some(Range::parse_a1("B1:B2").unwrap());
        plan.wide_rows = true;
        let lines = confirm_lines(&plan);
        assert_eq!(lines[0], "There's already data here.");
        assert_eq!(
            lines[1],
            "5 cells with data (B1:B2 and 4 more) will be replaced."
        );
        assert_eq!(
            lines[2],
            "The counts include the rows past row 100, which hold more fields."
        );
    }
}

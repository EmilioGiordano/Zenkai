use zenkai_i18n::t;
use zenkai_types::LineAxis;

use crate::line_size::{
    LineRuns, Prefill, Refusal, Separator, Slot, format_number, limit, visible_value,
};

// A scope line names this many runs, then counts the rest.
const NAMED_RUNS: usize = 2;

pub fn title(axis: LineAxis) -> &'static str {
    match axis {
        LineAxis::Row => t!("linesize.row.title"),
        LineAxis::Column => t!("linesize.column.title"),
    }
}

pub fn label(axis: LineAxis) -> &'static str {
    match axis {
        LineAxis::Row => t!("linesize.row.label"),
        LineAxis::Column => t!("linesize.column.label"),
    }
}

pub fn unit(axis: LineAxis) -> &'static str {
    match axis {
        LineAxis::Row => t!("linesize.row.unit"),
        LineAxis::Column => t!("linesize.column.unit"),
    }
}

pub fn field_label(axis: LineAxis) -> &'static str {
    match axis {
        LineAxis::Row => t!("linesize.row.field"),
        LineAxis::Column => t!("linesize.column.field"),
    }
}

pub fn stale_notice(axis: LineAxis) -> &'static str {
    match axis {
        LineAxis::Row => t!("notice.sheet_changed_reopen_row_height"),
        LineAxis::Column => t!("notice.sheet_changed_reopen_column_width"),
    }
}

// The runs in sheet order, the first two by name and the others counted: "B:C, F, +3 more".
pub fn targets(lines: &LineRuns) -> String {
    let runs = lines.runs();
    let mut parts: Vec<String> = runs
        .iter()
        .take(NAMED_RUNS)
        .map(|run| run.target())
        .collect();
    let more = runs.len().saturating_sub(NAMED_RUNS);
    if more > 0 {
        parts.push(t!("linesize.more", count = more));
    }
    parts.join(", ")
}

pub fn scope(lines: &LineRuns, prefill: Prefill) -> String {
    let count = lines.count();
    let target = targets(lines);
    let scope = match (lines.axis(), lines.is_all()) {
        (LineAxis::Row, true) => t!("linesize.row.scope_all").to_string(),
        (LineAxis::Row, false) => t!("linesize.row.scope", count = count, target = target),
        (LineAxis::Column, true) => t!("linesize.column.scope_all").to_string(),
        (LineAxis::Column, false) => t!("linesize.column.scope", count = count, target = target),
    };
    if prefill != Prefill::Mixed {
        return scope;
    }
    let differs = match lines.axis() {
        LineAxis::Row => t!("linesize.row.differs"),
        LineAxis::Column => t!("linesize.column.differs"),
    };
    format!("{scope}. {differs}")
}

// What the slot under the field says. It is two lines tall in every state, so what goes
// here must fit two lines (see the budget test). Over several runs the zero note does not
// repeat them: the scope line right above already names them.
pub fn slot(lines: &LineRuns, slot: Slot, separator: Separator) -> String {
    let (count, target) = (lines.count(), targets(lines));
    let several = lines.runs().len() > 1;
    let max = format_number(limit(lines.axis()), separator);
    match (slot, lines.axis()) {
        (Slot::Hint, _) => t!("linesize.hint", max = max),
        (Slot::ZeroNote, LineAxis::Row) if several => t!("linesize.row.zero_many").to_string(),
        (Slot::ZeroNote, LineAxis::Column) if several => {
            t!("linesize.column.zero_many").to_string()
        }
        (Slot::ZeroNote, LineAxis::Row) => t!("linesize.row.zero", count = count, target = target),
        (Slot::ZeroNote, LineAxis::Column) => {
            t!("linesize.column.zero", count = count, target = target)
        }
        (Slot::HiddenNote, LineAxis::Row) => t!("linesize.row.hidden", count = count),
        (Slot::HiddenNote, LineAxis::Column) => t!("linesize.column.hidden", count = count),
        (Slot::Refusal(Refusal::OutOfRange), LineAxis::Row) => t!("linesize.row.range", max = max),
        (Slot::Refusal(Refusal::OutOfRange), LineAxis::Column) => {
            t!("linesize.column.range", max = max)
        }
        (Slot::Refusal(Refusal::EveryLineHidden) | Slot::EveryLineHiddenNote, LineAxis::Row) => {
            t!("linesize.row.refusal").to_string()
        }
        (Slot::Refusal(Refusal::EveryLineHidden) | Slot::EveryLineHiddenNote, LineAxis::Column) => {
            t!("linesize.column.refusal").to_string()
        }
    }
}

// Excel's tip while a border is dragged: the size in the unit of the dialog, always with
// two decimals, and in whole pixels.
pub fn size_tip(axis: LineAxis, pixels: f32, separator: Separator) -> String {
    let value = if pixels > 0.0 {
        visible_value(axis, pixels)
    } else {
        0.0
    };
    let value = format!("{value:.2}").replace('.', &separator.symbol().to_string());
    let count = pixels.round().max(0.0) as u32;
    match axis {
        LineAxis::Row => t!("grid.size_tip.height", count = count, value = value),
        LineAxis::Column => t!("grid.size_tip.width", count = count, value = value),
    }
}

#[cfg(test)]
mod tests {
    use zenkai_i18n::embedded_catalog;
    use zenkai_types::{Language, LineAxis, MAX_COLS, MAX_ROWS, Range};

    use super::{scope, size_tip, slot};
    use crate::line_size::{LineRuns, Lines, Prefill, Refusal, Separator, Slot};

    const LINE_BUDGET: usize = 50;
    const SLOT_LINES: usize = 2;

    fn runs(axis: LineAxis, first: u32, last: u32) -> LineRuns {
        let lines = Lines { axis, first, last };
        LineRuns::of(axis, &[lines.range()]).unwrap()
    }

    fn rows(first: u32, last: u32) -> LineRuns {
        runs(LineAxis::Row, first, last)
    }

    fn columns(first: u32, last: u32) -> LineRuns {
        runs(LineAxis::Column, first, last)
    }

    fn several(axis: LineAxis, areas: &[&str]) -> LineRuns {
        let areas: Vec<Range> = areas
            .iter()
            .map(|area| Range::parse_a1(area).unwrap())
            .collect();
        LineRuns::of(axis, &areas).unwrap()
    }

    #[test]
    fn the_scope_names_the_lines_and_says_when_their_sizes_differ() {
        let uniform = Prefill::Uniform(20.0);
        assert_eq!(scope(&rows(6, 6), uniform), "Applies to row 7");
        assert_eq!(scope(&rows(3, 5), uniform), "Applies to rows 4:6");
        assert_eq!(
            scope(&rows(0, MAX_ROWS - 1), uniform),
            "Applies to all rows"
        );
        assert_eq!(
            scope(&rows(3, 8), Prefill::Mixed),
            "Applies to rows 4:9. Heights differ."
        );
        assert_eq!(scope(&columns(2, 2), uniform), "Applies to column C");
        assert_eq!(scope(&columns(1, 3), uniform), "Applies to columns B:D");
        assert_eq!(
            scope(&columns(0, u32::from(MAX_COLS) - 1), uniform),
            "Applies to all columns"
        );
        assert_eq!(
            scope(&columns(1, 3), Prefill::Mixed),
            "Applies to columns B:D. Widths differ."
        );
    }

    #[test]
    fn the_slot_says_what_the_field_will_do() {
        let en = Separator::Dot;
        let row = rows(3, 5);
        assert_eq!(slot(&row, Slot::Hint, en), "0 to 409.5. Enter 0 to hide.");
        assert_eq!(
            slot(&columns(1, 3), Slot::Hint, en),
            "0 to 255. Enter 0 to hide."
        );
        assert_eq!(
            slot(&row, Slot::ZeroNote, en),
            "Hides rows 4:6. To see them again, use Unhide rows."
        );
        assert_eq!(
            slot(&rows(6, 6), Slot::ZeroNote, en),
            "Hides row 7. To see it again, use Unhide rows."
        );
        assert_eq!(
            slot(&columns(2, 4), Slot::HiddenNote, en),
            "Hidden. Enter a width above 0 to show them."
        );
        assert_eq!(
            slot(&columns(2, 2), Slot::HiddenNote, en),
            "Hidden. Enter a width above 0 to show it."
        );
        assert_eq!(
            slot(&row, Slot::Refusal(Refusal::OutOfRange), en),
            "Row height must be a number from 0 to 409.5 points. Enter a value in that range."
        );
        assert_eq!(
            slot(&columns(1, 3), Slot::Refusal(Refusal::OutOfRange), en),
            "Column width must be a number from 0 to 255 characters. Enter a value in that range."
        );
        let every = rows(0, MAX_ROWS - 1);
        let refusal = "Hiding every row is not supported. Enter a height above 0.";
        assert_eq!(slot(&every, Slot::EveryLineHiddenNote, en), refusal);
        assert_eq!(
            slot(&every, Slot::Refusal(Refusal::EveryLineHidden), en),
            refusal
        );
    }

    #[test]
    fn the_scope_lists_two_runs_then_counts_the_others() {
        let uniform = Prefill::Uniform(64.0);
        let b_c_and_f = several(LineAxis::Column, &["F1:F1048576", "B1:C1048576"]);
        assert_eq!(scope(&b_c_and_f, uniform), "Applies to columns B:C, F");
        let five = several(
            LineAxis::Column,
            &[
                "B1:C1048576",
                "F1:F1048576",
                "H1:H1048576",
                "J1:K1048576",
                "M1:M1048576",
            ],
        );
        assert_eq!(scope(&five, uniform), "Applies to columns B:C, F, +3 more");
        let three = several(LineAxis::Row, &["A2:XFD3", "A6:XFD6", "A9:XFD9"]);
        assert_eq!(
            scope(&three, Prefill::Mixed),
            "Applies to rows 2:3, 6, +1 more. Heights differ."
        );
        let touching = several(LineAxis::Column, &["B1:C1048576", "C1:D1048576"]);
        assert_eq!(scope(&touching, uniform), "Applies to columns B:D");
    }

    #[test]
    fn zero_over_several_runs_says_the_selected_lines_without_listing_them() {
        let en = Separator::Dot;
        let two_columns = several(LineAxis::Column, &["B1:C1048576", "F1:F1048576"]);
        assert_eq!(
            slot(&two_columns, Slot::ZeroNote, en),
            "Hides the selected columns. To see them again, use Unhide columns."
        );
        let two_rows = several(LineAxis::Row, &["A2:XFD3", "A6:XFD6"]);
        assert_eq!(
            slot(&two_rows, Slot::ZeroNote, en),
            "Hides the selected rows. To see them again, use Unhide rows."
        );
        assert_eq!(
            slot(&two_rows, Slot::HiddenNote, en),
            "Hidden. Enter a height above 0 to show them."
        );
    }

    #[test]
    fn the_size_tip_reads_as_excel_with_two_decimals_and_the_pixels() {
        assert_eq!(
            size_tip(LineAxis::Column, 96.0, Separator::Dot),
            "Width: 13.00 (96 pixels)"
        );
        assert_eq!(
            size_tip(LineAxis::Row, 40.0, Separator::Dot),
            "Height: 30.00 (40 pixels)"
        );
        assert_eq!(
            size_tip(LineAxis::Column, 64.0, Separator::Comma),
            "Width: 8,43 (64 pixels)"
        );
    }

    #[test]
    fn the_size_tip_of_a_line_narrower_than_any_typed_size_is_not_negative() {
        assert_eq!(
            size_tip(LineAxis::Column, 3.0, Separator::Dot),
            "Width: 0.14 (3 pixels)"
        );
        for axis in [LineAxis::Column, LineAxis::Row] {
            let tip = size_tip(axis, 0.0, Separator::Dot);
            assert!(tip.ends_with(" 0.00 (0 pixels)"), "{tip}");
        }
    }

    #[test]
    fn the_hint_uses_the_decimal_separator_of_the_interface() {
        assert_eq!(
            slot(&rows(0, 0), Slot::Hint, Separator::Comma),
            "0 to 409,5. Enter 0 to hide."
        );
    }

    // The longest target a zero note names; a column message prints at most 255, a row one 409,5.
    const LONGEST_TARGET: &str = "1048575:1048576";
    const SLOT_KEYS: [&str; 19] = [
        "linesize.hint",
        "linesize.row.zero.one",
        "linesize.row.zero.other",
        "linesize.column.zero.one",
        "linesize.column.zero.other",
        "linesize.row.zero_many",
        "linesize.column.zero_many",
        "linesize.row.hidden.one",
        "linesize.row.hidden.other",
        "linesize.column.hidden.one",
        "linesize.column.hidden.other",
        "linesize.row.range",
        "linesize.column.range",
        "linesize.row.refusal",
        "linesize.column.refusal",
        "linesize.row.scope_all",
        "linesize.column.scope_all",
        "linesize.row.differs",
        "linesize.column.differs",
    ];

    #[test]
    fn every_slot_text_fits_its_two_lines_in_english_and_spanish() {
        for language in [Language::English, Language::Spanish] {
            let catalog = embedded_catalog(language).unwrap();
            for key in SLOT_KEYS {
                let template = catalog.get(key).unwrap();
                let max = if key.starts_with("linesize.column.") {
                    "255"
                } else {
                    "409,5"
                };
                let text = template
                    .replace("{target}", LONGEST_TARGET)
                    .replace("{max}", max);
                let characters = text.chars().count();
                assert!(
                    characters <= LINE_BUDGET * SLOT_LINES,
                    "{key} in {language:?} is {characters} characters: {text}"
                );
            }
        }
    }
}

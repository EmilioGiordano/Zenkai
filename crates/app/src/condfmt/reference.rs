use zenkai_types::CellPos;

const OPERATORS: &str = "=+-*/^&<>(,;:";

pub fn absolute(pos: CellPos) -> String {
    format!("=${}${}", pos.col, pos.row)
}

// A click names a cell only while the entry is empty or a formula, as in Excel.
pub fn with_clicked_cell(text: &str, pos: CellPos) -> Option<String> {
    let reference = absolute(pos);
    if text.is_empty() {
        return Some(reference);
    }
    if !text.starts_with('=') {
        return None;
    }
    let cell = &reference[1..];
    let keeps = text.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '$');
    let after_operator = keeps
        .chars()
        .next_back()
        .is_some_and(|c| OPERATORS.contains(c));
    if after_operator {
        Some(format!("{keeps}{cell}"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::CellPos;

    use super::{absolute, with_clicked_cell};

    fn b3() -> CellPos {
        CellPos::parse_a1("B3").unwrap()
    }

    #[test]
    fn a_click_on_an_empty_field_writes_an_absolute_reference() {
        assert_eq!(absolute(b3()), "=$B$3");
        assert_eq!(with_clicked_cell("", b3()).as_deref(), Some("=$B$3"));
    }

    #[test]
    fn a_click_replaces_the_reference_being_pointed_at() {
        assert_eq!(with_clicked_cell("=$A$2", b3()).as_deref(), Some("=$B$3"));
        assert_eq!(with_clicked_cell("=A2", b3()).as_deref(), Some("=$B$3"));
    }

    #[test]
    fn a_click_after_an_operator_appends_the_reference() {
        assert_eq!(with_clicked_cell("=", b3()).as_deref(), Some("=$B$3"));
        assert_eq!(
            with_clicked_cell("=$A$1+", b3()).as_deref(),
            Some("=$A$1+$B$3")
        );
        assert_eq!(
            with_clicked_cell("=SUM(", b3()).as_deref(),
            Some("=SUM($B$3")
        );
    }

    #[test]
    fn a_click_leaves_a_plain_value_and_a_finished_name_alone() {
        assert_eq!(with_clicked_cell("40", b3()), None);
        assert_eq!(with_clicked_cell("text", b3()), None);
        assert_eq!(with_clicked_cell("=\"x\"", b3()), None);
    }
}

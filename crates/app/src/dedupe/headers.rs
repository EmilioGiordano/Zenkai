use zenkai_engine::HeaderRow;
use zenkai_types::{CellView, ValueKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CellClass {
    Blank,
    Text,
    // A number, a logical value or an error.
    Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HeaderCell {
    pub class: CellClass,
    pub bold: bool,
}

impl HeaderCell {
    pub(crate) fn of(view: &CellView) -> HeaderCell {
        let class = match (view.text.is_empty(), view.kind) {
            (true, _) | (_, ValueKind::Empty) => CellClass::Blank,
            (_, ValueKind::Text) => CellClass::Text,
            _ => CellClass::Value,
        };
        HeaderCell {
            class,
            bold: view.style.bold,
        }
    }
}

// The default of "My data has headers": a first row of text over a second row that has a
// number, a logical value or an error, or a bold first row over a second row with no bold
// cell. Blank cells are tolerated in the first row and never count in the second.
pub(crate) fn guess_headers(first: &[HeaderCell], second: &[HeaderCell]) -> HeaderRow {
    if second.is_empty() {
        return HeaderRow::Absent;
    }
    let named = || first.iter().filter(|cell| cell.class != CellClass::Blank);
    let text_over_values = named().all(|cell| cell.class == CellClass::Text)
        && named().next().is_some()
        && second.iter().any(|cell| cell.class == CellClass::Value);
    let bold_over_plain = named().next().is_some()
        && named().all(|cell| cell.bold)
        && !second
            .iter()
            .any(|cell| cell.class != CellClass::Blank && cell.bold);
    if text_over_values || bold_over_plain {
        HeaderRow::Present
    } else {
        HeaderRow::Absent
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::HeaderRow;
    use zenkai_types::{CellStyle, CellView, ValueKind};

    use super::{CellClass, HeaderCell, guess_headers};

    const TEXT: HeaderCell = HeaderCell {
        class: CellClass::Text,
        bold: false,
    };
    const VALUE: HeaderCell = HeaderCell {
        class: CellClass::Value,
        bold: false,
    };
    const BLANK: HeaderCell = HeaderCell {
        class: CellClass::Blank,
        bold: false,
    };

    fn bold(cell: HeaderCell) -> HeaderCell {
        HeaderCell { bold: true, ..cell }
    }

    #[test]
    fn a_row_of_text_over_numbers_is_a_header() {
        assert_eq!(
            guess_headers(&[TEXT, TEXT], &[TEXT, VALUE]),
            HeaderRow::Present
        );
    }

    #[test]
    fn text_over_text_is_data_unless_the_first_row_is_bold() {
        assert_eq!(
            guess_headers(&[TEXT, TEXT], &[TEXT, TEXT]),
            HeaderRow::Absent
        );
        assert_eq!(
            guess_headers(&[bold(TEXT), bold(TEXT)], &[TEXT, TEXT]),
            HeaderRow::Present
        );
    }

    #[test]
    fn a_bold_first_row_loses_when_the_second_row_is_bold_too() {
        assert_eq!(
            guess_headers(&[bold(TEXT)], &[bold(TEXT)]),
            HeaderRow::Absent
        );
        assert_eq!(
            guess_headers(&[bold(TEXT)], &[bold(BLANK)]),
            HeaderRow::Present
        );
    }

    #[test]
    fn a_first_row_with_a_number_is_data() {
        assert_eq!(
            guess_headers(&[TEXT, VALUE], &[TEXT, VALUE]),
            HeaderRow::Absent
        );
    }

    #[test]
    fn a_first_row_with_nothing_in_it_is_not_a_header() {
        assert_eq!(
            guess_headers(&[BLANK, BLANK], &[TEXT, VALUE]),
            HeaderRow::Absent
        );
    }

    #[test]
    fn a_blank_cell_in_the_first_row_is_tolerated() {
        assert_eq!(
            guess_headers(&[TEXT, BLANK, TEXT], &[TEXT, VALUE, TEXT]),
            HeaderRow::Present
        );
    }

    #[test]
    fn a_blank_cell_in_the_second_row_does_not_count_as_a_value() {
        assert_eq!(
            guess_headers(&[TEXT, TEXT], &[TEXT, BLANK]),
            HeaderRow::Absent
        );
        assert_eq!(
            guess_headers(&[TEXT, TEXT], &[BLANK, VALUE]),
            HeaderRow::Present
        );
    }

    #[test]
    fn a_target_of_one_row_has_no_header() {
        assert_eq!(guess_headers(&[bold(TEXT)], &[]), HeaderRow::Absent);
    }

    #[test]
    fn a_cell_is_classed_by_what_it_shows() {
        let view = |text: &str, kind: ValueKind, bold: bool| CellView {
            text: text.to_string(),
            kind,
            style: CellStyle {
                bold,
                ..CellStyle::default()
            },
            ..CellView::default()
        };
        let class = |text: &str, kind: ValueKind| HeaderCell::of(&view(text, kind, false)).class;
        assert_eq!(class("Name", ValueKind::Text), CellClass::Text);
        assert_eq!(class("12", ValueKind::Number), CellClass::Value);
        assert_eq!(class("TRUE", ValueKind::Bool), CellClass::Value);
        assert_eq!(class("#N/A", ValueKind::Error), CellClass::Value);
        assert_eq!(class("", ValueKind::Empty), CellClass::Blank);
        assert_eq!(class("", ValueKind::Text), CellClass::Blank);
        assert!(HeaderCell::of(&view("Name", ValueKind::Text, true)).bold);
    }
}

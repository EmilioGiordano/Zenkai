use zenkai_engine::HeaderRow;
use zenkai_i18n::t;
use zenkai_types::{ColIdx, Range};

const NAME_LIMIT: usize = 120;

pub(crate) const LIST_ROW_HEIGHT: f32 = 28.0;
const LIST_BORDER: f32 = 2.0;
const LIST_ROWS: usize = 5;
const MIN_LIST_ROWS: usize = 3;
pub(crate) const DIALOG_TOP: f32 = 48.0;
// Everything in the dialog that is not the list: title, intro, buttons, header check, hint,
// footer (with its 2 px margin), padding, border and gaps.
const NON_LIST_HEIGHT: f32 = 379.0;

pub(crate) fn list_rows(window_height: f32) -> usize {
    let room = window_height - DIALOG_TOP - NON_LIST_HEIGHT - LIST_BORDER;
    ((room / LIST_ROW_HEIGHT).floor().max(0.0) as usize).clamp(MIN_LIST_ROWS, LIST_ROWS)
}

pub(crate) fn list_height(rows: usize) -> f32 {
    LIST_ROW_HEIGHT * rows as f32 + LIST_BORDER
}

// Characters that draw nothing or reorder the text around them, so a header cannot hide
// its own letters or those of the next label.
fn hidden(letter: char) -> bool {
    letter.is_control()
        || matches!(
            letter,
            '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

// The first characters of a cell's text, cut before anything else is done with it, so a
// huge shared string is never copied whole.
pub(crate) fn clip_header(text: &str) -> String {
    text.chars().take(NAME_LIMIT).collect()
}

fn header_name(text: &str) -> String {
    let mut name = String::new();
    let mut letters = text.chars().take(NAME_LIMIT).peekable();
    while let Some(letter) = letters.next() {
        // A line break of two characters is one space.
        if letter == '\r' && letters.peek() == Some(&'\n') {
            continue;
        }
        name.push(if hidden(letter) { ' ' } else { letter });
    }
    name
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Prepared {
    pub range: Range,
    names: Vec<String>,
    pub guess: HeaderRow,
}

impl Prepared {
    pub(crate) fn new(
        range: Range,
        first_row: impl IntoIterator<Item = String>,
        guess: HeaderRow,
    ) -> Prepared {
        Prepared {
            range,
            names: first_row
                .into_iter()
                .map(|text| header_name(&text))
                .collect(),
            guess,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Label {
    pub text: String,
    pub letter: Option<String>,
    pub accessible: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct NoColumn;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Chosen {
    pub range: Range,
    pub headers: HeaderRow,
    pub columns: Vec<ColIdx>,
}

pub(crate) struct DialogState {
    range: Range,
    names: Vec<String>,
    checked: Vec<bool>,
    selected: usize,
    headers: HeaderRow,
    focus_row: usize,
    refused: bool,
}

impl DialogState {
    pub(crate) fn new(prepared: Prepared) -> DialogState {
        let columns = usize::from(prepared.range.cols());
        DialogState {
            range: prepared.range,
            names: prepared.names,
            checked: vec![true; columns],
            selected: columns,
            headers: prepared.guess,
            focus_row: 0,
            refused: false,
        }
    }

    pub(crate) fn columns(&self) -> usize {
        self.checked.len()
    }

    pub(crate) fn headers(&self) -> HeaderRow {
        self.headers
    }

    pub(crate) fn is_checked(&self, column: usize) -> bool {
        self.checked.get(column).copied().unwrap_or(false)
    }

    pub(crate) fn refused(&self) -> bool {
        self.refused
    }

    pub(crate) fn focused(&self) -> usize {
        self.focus_row
    }

    pub(crate) fn toggle(&mut self, column: usize) {
        let Some(checked) = self.checked.get_mut(column) else {
            return;
        };
        *checked = !*checked;
        if *checked {
            self.selected += 1;
        } else {
            self.selected -= 1;
        }
        self.refused = false;
    }

    pub(crate) fn select_all(&mut self) {
        self.checked.fill(true);
        self.selected = self.checked.len();
        self.refused = false;
    }

    pub(crate) fn unselect_all(&mut self) {
        self.checked.fill(false);
        self.selected = 0;
        self.refused = false;
    }

    // The checked columns stay checked: they are kept by position, not by name.
    pub(crate) fn set_headers(&mut self, headers: HeaderRow) {
        self.headers = headers;
    }

    pub(crate) fn toggle_headers(&mut self) {
        self.headers = match self.headers {
            HeaderRow::Absent => HeaderRow::Present,
            HeaderRow::Present => HeaderRow::Absent,
        };
    }

    pub(crate) fn focus(&mut self, column: usize) {
        self.focus_row = column.min(self.checked.len().saturating_sub(1));
    }

    pub(crate) fn move_focus(&mut self, delta: isize) {
        self.focus(self.focus_row.saturating_add_signed(delta));
    }

    pub(crate) fn focus_first(&mut self) {
        self.focus(0);
    }

    pub(crate) fn focus_last(&mut self) {
        self.focus(usize::MAX);
    }

    pub(crate) fn toggle_focused(&mut self) {
        self.toggle(self.focus_row);
    }

    pub(crate) fn data_rows(&self) -> u32 {
        let header_rows = match self.headers {
            HeaderRow::Absent => 0,
            HeaderRow::Present => 1,
        };
        self.range.rows().saturating_sub(header_rows)
    }

    pub(crate) fn scope(&self) -> String {
        t!("dedupe.scope", count = self.data_rows(), range = self.range)
    }

    fn column_at(&self, column: usize) -> ColIdx {
        ColIdx::clamped(i64::from(self.range.start.col.get()) + column as i64)
    }

    pub(crate) fn label(&self, column: usize) -> Label {
        let letter = self.column_at(column).letters();
        let name = match self.headers {
            HeaderRow::Present => self.names.get(column).filter(|name| !name.is_empty()),
            HeaderRow::Absent => None,
        };
        match name {
            Some(name) => Label {
                text: name.clone(),
                accessible: t!("dedupe.column_accessible", label = name, letter = letter),
                letter: Some(letter),
            },
            None => {
                let fallback = t!("dedupe.column_fallback", letter = letter);
                Label {
                    text: fallback.clone(),
                    letter: None,
                    accessible: fallback,
                }
            }
        }
    }

    pub(crate) fn counter(&self) -> String {
        t!(
            "dedupe.selected",
            selected = self.selected,
            total = self.checked.len()
        )
    }

    pub(crate) fn chosen(&mut self) -> Result<Chosen, NoColumn> {
        let columns: Vec<ColIdx> = (0..self.checked.len())
            .filter(|column| self.checked[*column])
            .map(|column| self.column_at(column))
            .collect();
        if columns.is_empty() {
            self.refused = true;
            return Err(NoColumn);
        }
        Ok(Chosen {
            range: self.range,
            headers: self.headers,
            columns,
        })
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::HeaderRow;
    use zenkai_types::{ColIdx, Range};

    use super::{DialogState, Label, NoColumn, Prepared, header_name, list_height, list_rows};

    fn range(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn opened(a1: &str, names: &[&str], guess: HeaderRow) -> DialogState {
        DialogState::new(Prepared::new(
            range(a1),
            names.iter().map(|name| name.to_string()),
            guess,
        ))
    }

    fn customers() -> DialogState {
        opened(
            "A1:C1001",
            &["Customer ID", "Name", "Email"],
            HeaderRow::Present,
        )
    }

    fn column(letters: &str) -> ColIdx {
        zenkai_types::CellPos::parse_a1(&format!("{letters}1"))
            .unwrap()
            .col
    }

    #[test]
    fn it_opens_with_every_column_checked_and_the_guess_for_the_header() {
        let state = customers();
        assert_eq!(state.columns(), 3);
        assert_eq!(state.selected, 3);
        assert!((0..3).all(|column| state.is_checked(column)));
        assert_eq!(state.headers(), HeaderRow::Present);
        assert_eq!(state.focused(), 0);
        assert!(!state.refused());
        assert_eq!(
            opened("A1:B3", &["1", "2"], HeaderRow::Absent).headers(),
            HeaderRow::Absent
        );
    }

    #[test]
    fn toggling_checks_and_unchecks_one_column_and_keeps_the_count() {
        let mut state = customers();
        state.toggle(1);
        assert!(!state.is_checked(1));
        assert_eq!(state.selected, 2);
        state.toggle(1);
        assert!(state.is_checked(1));
        assert_eq!(state.selected, 3);
        state.toggle(99);
        assert_eq!(state.selected, 3);
    }

    #[test]
    fn select_all_and_unselect_all_set_every_column() {
        let mut state = customers();
        state.unselect_all();
        assert_eq!(state.selected, 0);
        assert!((0..3).all(|column| !state.is_checked(column)));
        state.select_all();
        assert_eq!(state.selected, 3);
        assert!((0..3).all(|column| state.is_checked(column)));
    }

    #[test]
    fn the_checks_survive_the_header_toggle() {
        let mut state = customers();
        state.toggle(0);
        state.toggle_headers();
        assert_eq!(state.headers(), HeaderRow::Absent);
        assert!(!state.is_checked(0) && state.is_checked(1) && state.is_checked(2));
        state.set_headers(HeaderRow::Present);
        assert!(!state.is_checked(0) && state.is_checked(1) && state.is_checked(2));
        assert_eq!(state.selected, 2);
    }

    #[test]
    fn choosing_no_column_is_refused_and_the_refusal_clears_on_any_change() {
        let mut state = customers();
        state.unselect_all();
        assert_eq!(state.chosen(), Err(NoColumn));
        assert!(state.refused());
        state.toggle(2);
        assert!(!state.refused());
        assert_eq!(state.chosen().unwrap().columns, [column("C")]);
        state.unselect_all();
        assert_eq!(state.chosen(), Err(NoColumn));
        state.select_all();
        assert!(!state.refused());
        state.unselect_all();
        assert_eq!(state.chosen(), Err(NoColumn));
        state.unselect_all();
        assert!(!state.refused());
    }

    #[test]
    fn the_chosen_columns_are_sheet_columns_of_a_target_that_starts_to_the_right() {
        let mut state = opened("C5:E9", &["a", "b", "c"], HeaderRow::Absent);
        state.toggle(1);
        let chosen = state.chosen().unwrap();
        assert_eq!(chosen.range, range("C5:E9"));
        assert_eq!(chosen.headers, HeaderRow::Absent);
        assert_eq!(chosen.columns, [column("C"), column("E")]);
    }

    fn label(text: &str, letter: Option<&str>, accessible: &str) -> Label {
        Label {
            text: text.to_string(),
            letter: letter.map(str::to_string),
            accessible: accessible.to_string(),
        }
    }

    #[test]
    fn a_named_column_shows_its_name_and_letter() {
        assert_eq!(
            customers().label(1),
            label("Name", Some("B"), "Name (column B)")
        );
    }

    #[test]
    fn an_unnamed_column_shows_only_its_fallback() {
        let state = opened("C1:E5", &["Id", "", "Total"], HeaderRow::Present);
        assert_eq!(state.label(1), label("Column D", None, "Column D"));
        assert_eq!(
            state.label(2),
            label("Total", Some("E"), "Total (column E)")
        );
    }

    #[test]
    fn without_headers_every_column_is_named_from_its_sheet_letter() {
        let mut state = opened("C1:E5", &["Id", "Name", "Total"], HeaderRow::Absent);
        assert_eq!(state.label(0), label("Column C", None, "Column C"));
        assert_eq!(state.label(2), label("Column E", None, "Column E"));
        state.toggle_headers();
        assert_eq!(state.label(0), label("Id", Some("C"), "Id (column C)"));
    }

    #[test]
    fn identical_headers_stay_apart_by_letter_in_their_accessible_names() {
        let state = opened("C1:D4", &["Address", "Address"], HeaderRow::Present);
        assert_eq!(state.label(0).accessible, "Address (column C)");
        assert_eq!(state.label(1).accessible, "Address (column D)");
    }

    #[test]
    fn a_header_loses_its_line_breaks_and_stops_at_120_characters() {
        assert_eq!(header_name("Ship\nto"), "Ship to");
        assert_eq!(header_name("Ship\r\nto"), "Ship to");
        assert_eq!(header_name("  padded  "), "  padded  ");
        assert_eq!(super::clip_header(&"é".repeat(500)).chars().count(), 120);
        let long = "é".repeat(200);
        assert_eq!(header_name(&long).chars().count(), 120);
    }

    #[test]
    fn a_header_cannot_hide_or_reorder_its_text() {
        assert_eq!(header_name("a\tb\u{0}c\u{85}d"), "a b c d");
        assert_eq!(
            header_name("a\u{202E}b\u{202C}c\u{2066}d\u{2069}e"),
            "a b c d e"
        );
        assert_eq!(
            header_name("a\u{200B}b\u{200D}c\u{2060}d\u{FEFF}e"),
            "a b c d e"
        );
        assert_eq!(header_name("a\u{200E}b\u{200F}c\u{061C}d"), "a b c d");
        assert_eq!(header_name("Name (é)"), "Name (é)");
        let state = opened("A1:A3", &["Ann\u{202E}evil"], HeaderRow::Present);
        assert_eq!(state.label(0).text, "Ann evil");
        assert_eq!(state.label(0).accessible, "Ann evil (column A)");
    }

    #[test]
    fn the_scope_counts_the_rows_without_the_header() {
        let mut state = customers();
        assert_eq!(state.scope(), "A1:C1001, 1,000 rows");
        state.toggle_headers();
        assert_eq!(state.scope(), "A1:C1001, 1,001 rows");
        assert_eq!(state.data_rows(), 1001);
        let single = opened("A1:A2", &["h"], HeaderRow::Present);
        assert_eq!(single.scope(), "A1:A2, 1 row");
        let header_only = opened("A1:B1", &["h", "g"], HeaderRow::Present);
        assert_eq!(header_only.data_rows(), 0);
        assert_eq!(header_only.scope(), "A1:B1, 0 rows");
    }

    #[test]
    fn the_counter_says_how_many_columns_are_checked() {
        let mut state = customers();
        state.toggle(0);
        assert_eq!(state.counter(), "2 of 3 selected");
    }

    #[test]
    fn the_focused_row_moves_inside_the_list_and_toggles_its_own_column() {
        let mut state = opened("A1:E3", &["a", "b", "c", "d", "e"], HeaderRow::Absent);
        state.move_focus(-1);
        assert_eq!(state.focused(), 0);
        state.move_focus(2);
        assert_eq!(state.focused(), 2);
        state.move_focus(10);
        assert_eq!(state.focused(), 4);
        state.focus_first();
        assert_eq!(state.focused(), 0);
        state.focus_last();
        assert_eq!(state.focused(), 4);
        state.toggle_focused();
        assert!(!state.is_checked(4));
        state.focus(2);
        assert_eq!(state.focused(), 2);
    }

    #[test]
    fn a_whole_sheet_of_columns_is_a_list_of_numbers_not_of_widgets() {
        let names = vec![String::new(); 16_384];
        let mut state =
            DialogState::new(Prepared::new(range("A1:XFD3"), names, HeaderRow::Present));
        assert_eq!(state.columns(), 16_384);
        assert_eq!(state.label(16_383), label("Column XFD", None, "Column XFD"));
        state.focus_last();
        assert_eq!(state.focused(), 16_383);
        assert_eq!(state.chosen().unwrap().columns.len(), 16_384);
    }

    #[test]
    fn the_list_shrinks_row_by_row_in_a_short_window_down_to_three() {
        assert_eq!(list_rows(900.0), 5);
        assert_eq!(list_rows(569.0), 5);
        assert_eq!(list_rows(568.0), 4);
        assert_eq!(list_rows(541.0), 4);
        assert_eq!(list_rows(540.0), 3);
        assert_eq!(list_rows(100.0), 3);
        assert_eq!(list_height(5), 142.0);
        assert_eq!(list_height(3), 86.0);
    }
}

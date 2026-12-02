// Excel's Convert Text to Columns, step 3: what each piece becomes under its column's data
// format, as the text a cell is given.

use crate::text_numbers::{CalendarDate, read_date, read_number};
use crate::text_split::Spaces;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportDateOrder {
    Dmy,
    Mdy,
    Ymd,
    Myd,
    Dym,
    Ydm,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColumnFormat {
    #[default]
    General,
    Text,
    Date(ImportDateOrder),
    Skip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrailingMinus {
    Negative,
    KeptAsText,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MarksError {
    #[error("the decimal and thousands separators must differ")]
    Same,
    #[error("'{0}' cannot separate the parts of a number")]
    Unusable(char),
}

// Step 3's Advanced options: how the numbers of the text are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumberMarks {
    decimal: char,
    thousands: char,
    trailing_minus: TrailingMinus,
}

// The workbook formats in English, so its separators are Excel's defaults there, and Excel
// checks Trailing minus for negative numbers by default.
impl Default for NumberMarks {
    fn default() -> NumberMarks {
        NumberMarks::ENGLISH
    }
}

impl NumberMarks {
    pub(crate) const ENGLISH: NumberMarks = NumberMarks {
        decimal: '.',
        thousands: ',',
        trailing_minus: TrailingMinus::Negative,
    };

    pub fn new(
        decimal: char,
        thousands: char,
        trailing_minus: TrailingMinus,
    ) -> Result<NumberMarks, MarksError> {
        if decimal == thousands {
            return Err(MarksError::Same);
        }
        if let Some(unusable) = [decimal, thousands]
            .into_iter()
            .find(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '%' | 'e' | 'E'))
        {
            return Err(MarksError::Unusable(unusable));
        }
        Ok(NumberMarks {
            decimal,
            thousands,
            trailing_minus,
        })
    }

    pub fn decimal(self) -> char {
        self.decimal
    }

    pub fn thousands(self) -> char {
        self.thousands
    }

    pub fn trailing_minus(self) -> TrailingMinus {
        self.trailing_minus
    }

    pub(crate) fn is_thousands(self, c: char) -> bool {
        c == self.thousands || (self.thousands == ' ' && c == '\u{a0}')
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Converted {
    Empty,
    // A number as the engine reads it: sign, currency, digits without grouping, a dot.
    Number(String),
    Date(CalendarDate),
    Text(String),
    // Left to the workbook's own reading of typed input: dates, times, TRUE, FALSE, errors.
    Typed(String),
}

// Whether the cell a piece lands in is formatted as Text, where the engine keeps any input
// exactly as given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetFormat {
    Text,
    Other,
}

// `None` for a skipped column, whose cells are left as they are.
pub fn convert(
    piece: &str,
    format: ColumnFormat,
    marks: NumberMarks,
    spaces: Spaces,
) -> Option<Converted> {
    let kept = match (format, spaces) {
        (ColumnFormat::Text, _) | (_, Spaces::Kept) => piece,
        (_, Spaces::Trimmed) => piece.trim_matches(' '),
    };
    if kept.is_empty() {
        return (format != ColumnFormat::Skip).then_some(Converted::Empty);
    }
    let converted = match format {
        ColumnFormat::Skip => return None,
        ColumnFormat::Text => Converted::Text(kept.to_string()),
        ColumnFormat::General => general(kept, marks),
        ColumnFormat::Date(order) => match read_date(kept.trim(), order) {
            Some(date) => Converted::Date(date),
            None => read_number(kept, marks)
                .map_or_else(|| Converted::Text(kept.to_string()), Converted::Number),
        },
    };
    Some(converted)
}

// The input that gives a cell the converted piece. A Text cell keeps any input as text, so it
// is given the piece as written; elsewhere an apostrophe keeps text from being read as
// something else, and is not kept.
pub fn cell_input(
    piece: &str,
    format: ColumnFormat,
    marks: NumberMarks,
    spaces: Spaces,
    target: TargetFormat,
) -> Option<String> {
    let converted = convert(piece, format, marks, spaces)?;
    let input = match (converted, target) {
        (Converted::Empty, _) => String::new(),
        (Converted::Text(text) | Converted::Typed(text), TargetFormat::Text) => text,
        (Converted::Number(_) | Converted::Date(_), TargetFormat::Text) => match spaces {
            Spaces::Kept => piece.to_string(),
            Spaces::Trimmed => piece.trim_matches(' ').to_string(),
        },
        (Converted::Number(number), TargetFormat::Other) => number,
        (Converted::Date(date), TargetFormat::Other) => date.iso(),
        (Converted::Text(text), TargetFormat::Other) => format!("'{text}"),
        (Converted::Typed(text), TargetFormat::Other) => text,
    };
    Some(input)
}

pub(crate) fn leading_zero_loss(piece: &str, marks: NumberMarks) -> bool {
    if read_number(piece, marks).is_none() {
        return false;
    }
    let text = piece.trim_matches([' ', '\u{a0}']);
    let rest = text
        .strip_prefix('-')
        .or_else(|| text.strip_prefix('+'))
        .unwrap_or(text);
    let rest = rest.trim_start();
    let rest = rest
        .strip_prefix(['$', '€'])
        .map(|body| body.trim_start())
        .unwrap_or(rest);
    let mut chars = rest.chars();
    match chars.next() {
        Some('0') => matches!(chars.next(), Some(next) if next.is_ascii_digit()),
        _ => false,
    }
}

pub(crate) fn many_digits(piece: &str, marks: NumberMarks) -> bool {
    if read_number(piece, marks).is_none() {
        return false;
    }
    piece.chars().filter(|c| c.is_ascii_digit()).count() > 15
}

fn month_prefix_len(upper: &str) -> Option<usize> {
    for month in [
        "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "SEPT", "OCT", "NOV",
        "DEC",
    ] {
        if upper.starts_with(month) {
            return Some(month.len());
        }
    }
    None
}

// Whether step 3 names `piece` as an example General would change: a dropped leading
// zero, digits past 15, a rewritten number or text General turns into a date.
pub fn general_changes(piece: &str, marks: NumberMarks) -> bool {
    leading_zero_loss(piece, marks)
        || many_digits(piece, marks)
        || general_number_reworded(piece, marks)
        || general_becomes_date(piece, marks)
}

pub(crate) fn general_becomes_date(piece: &str, marks: NumberMarks) -> bool {
    if read_number(piece, marks).is_some() {
        return false;
    }
    if piece.starts_with(['=', '+', '\'']) {
        return false;
    }
    if piece.starts_with('-') && read_number(piece, marks).is_none() {
        let body = piece[1..].trim_start();
        if body.is_empty() || !body.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return false;
        }
    }
    let numeric =
        |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | ' ' | '%' | '$' | '€' | 'e' | 'E');
    if piece.chars().all(numeric) {
        return false;
    }
    let trimmed = piece.trim_matches([' ', '\u{a0}']);
    if trimmed.is_empty() {
        return false;
    }
    if !trimmed.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    if trimmed.contains(['/', '-', '.', ' ']) {
        return true;
    }
    let upper = trimmed.to_ascii_uppercase();
    if let Some(len) = month_prefix_len(&upper) {
        return upper[len..].chars().any(|c| c.is_ascii_digit());
    }
    for order in [
        ImportDateOrder::Dmy,
        ImportDateOrder::Mdy,
        ImportDateOrder::Ymd,
        ImportDateOrder::Myd,
        ImportDateOrder::Dym,
        ImportDateOrder::Ydm,
    ] {
        if crate::text_numbers::read_date(trimmed, order).is_some() {
            return true;
        }
    }
    false
}

pub(crate) fn general_number_reworded(piece: &str, marks: NumberMarks) -> bool {
    let Some(number) = read_number(piece, marks) else {
        return false;
    };
    if leading_zero_loss(piece, marks) || many_digits(piece, marks) {
        return false;
    }
    let trimmed = piece.trim_matches([' ', '\u{a0}']);
    if number.to_ascii_lowercase() != trimmed.to_ascii_lowercase() {
        return true;
    }
    if trimmed.contains(['e', 'E']) {
        return true;
    }
    if trimmed.contains(marks.decimal()) {
        if let Some(dot) = trimmed.rfind(marks.decimal()) {
            let fraction = &trimmed[dot + marks.decimal().len_utf8()..];
            let digits = fraction.trim_end_matches(|c: char| !c.is_ascii_digit());
            if digits.ends_with('0') {
                return true;
            }
        }
    }
    false
}

// Excel's General: numbers become numbers (leading zeros and grouping go), whatever the
// workbook reads as a date, a time, a logical or an error becomes one, the rest stays text.
fn general(piece: &str, marks: NumberMarks) -> Converted {
    if let Some(number) = read_number(piece, marks) {
        return Converted::Number(number);
    }
    // Text to Columns writes values, never formulas: a piece the engine would take for a
    // formula stays the text it is, unlike Excel's General.
    if piece.starts_with(['=', '+', '-', '\'']) {
        return Converted::Text(piece.to_string());
    }
    // What is left of number characters only is not a number in `marks`; the engine's own
    // reading, with its fixed separators, must not make one of it.
    let numeric =
        |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | ' ' | '%' | '$' | '€' | 'e' | 'E');
    if piece.chars().all(numeric) {
        return Converted::Text(piece.to_string());
    }
    Converted::Typed(piece.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGLISH: NumberMarks = NumberMarks::ENGLISH;

    fn input(piece: &str, format: ColumnFormat) -> String {
        cell_input(piece, format, ENGLISH, Spaces::Kept, TargetFormat::Other).unwrap()
    }

    #[test]
    fn general_turns_numbers_into_numbers_without_leading_zeros_or_grouping() {
        assert_eq!(input("42", ColumnFormat::General), "42");
        assert_eq!(input(" 1,234.50 ", ColumnFormat::General), "1234.50");
        assert_eq!(input(".5", ColumnFormat::General), "0.5");
        assert_eq!(input("-$1,234", ColumnFormat::General), "-$1234");
        assert_eq!(input("12.5%", ColumnFormat::General), "12.5%");
        assert_eq!(input("1E+05", ColumnFormat::General), "1e+05");
        assert_eq!(input("5 €", ColumnFormat::General), "€5");
        // The engine reads "007" as 7, as Excel's General does: only Text keeps the zeros.
        assert_eq!(input("007", ColumnFormat::General), "007");
    }

    #[test]
    fn general_keeps_what_is_not_a_number_as_typed_or_as_text() {
        assert_eq!(input("abc", ColumnFormat::General), "abc");
        assert_eq!(input("10/8/2026", ColumnFormat::General), "10/8/2026");
        assert_eq!(input("TRUE", ColumnFormat::General), "TRUE");
        assert_eq!(input("1:30", ColumnFormat::General), "1:30");
        assert_eq!(input("1,23", ColumnFormat::General), "'1,23");
        assert_eq!(input("1.5.2026", ColumnFormat::General), "'1.5.2026");
        assert_eq!(input("=A1+1", ColumnFormat::General), "'=A1+1");
        assert_eq!(input("+54 9 11", ColumnFormat::General), "'+54 9 11");
        assert_eq!(input("-abc", ColumnFormat::General), "'-abc");
        assert_eq!(input("'quoted", ColumnFormat::General), "''quoted");
        assert_eq!(input("1e999", ColumnFormat::General), "'1e999");
        assert_eq!(input("$1e3", ColumnFormat::General), "'$1e3");
        assert_eq!(
            convert("abc", ColumnFormat::General, ENGLISH, Spaces::Kept),
            Some(Converted::Typed("abc".to_string()))
        );
    }

    #[test]
    fn step_three_names_every_value_general_would_change() {
        for piece in ["007", "12345678901234567890", "1.10", "1E5", "1-2", "MAR1"] {
            assert!(general_changes(piece, ENGLISH), "{piece}");
        }
        for piece in ["abc", "42", "", "12:30"] {
            assert!(!general_changes(piece, ENGLISH), "{piece}");
        }
    }

    #[test]
    fn trailing_minus_makes_a_number_negative_only_when_on() {
        assert_eq!(input("5-", ColumnFormat::General), "-5");
        assert_eq!(input("$1,234.5-", ColumnFormat::General), "-$1234.5");
        assert_eq!(input("12%-", ColumnFormat::General), "-12%");
        let off = NumberMarks::new('.', ',', TrailingMinus::KeptAsText).unwrap();
        assert_eq!(
            cell_input(
                "5-",
                ColumnFormat::General,
                off,
                Spaces::Kept,
                TargetFormat::Other
            ),
            Some("5-".to_string())
        );
        assert_eq!(read_number("-5-", ENGLISH), None);
    }

    #[test]
    fn other_separators_read_their_numbers_and_leave_the_engines_alone() {
        let comma = NumberMarks::new(',', '.', TrailingMinus::Negative).unwrap();
        let read = |piece| {
            cell_input(
                piece,
                ColumnFormat::General,
                comma,
                Spaces::Kept,
                TargetFormat::Other,
            )
            .unwrap()
        };
        assert_eq!(read("1.234,56"), "1234.56");
        assert_eq!(read("0,5"), "0.5");
        assert_eq!(read("1.5"), "'1.5");
        assert_eq!(read("10/8/2026"), "10/8/2026");
        let spaced = NumberMarks::new(',', ' ', TrailingMinus::Negative).unwrap();
        assert_eq!(
            read_number("1 234 567,5", spaced).as_deref(),
            Some("1234567.5")
        );
        assert_eq!(read_number("1\u{a0}234", spaced).as_deref(), Some("1234"));
    }

    #[test]
    fn separators_must_differ_and_be_usable() {
        assert_eq!(
            NumberMarks::new('.', '.', TrailingMinus::Negative),
            Err(MarksError::Same)
        );
        assert_eq!(
            NumberMarks::new('5', ',', TrailingMinus::Negative),
            Err(MarksError::Unusable('5'))
        );
        assert_eq!(
            NumberMarks::new('.', '-', TrailingMinus::Negative),
            Err(MarksError::Unusable('-'))
        );
        let swiss = NumberMarks::new('.', '\'', TrailingMinus::KeptAsText).unwrap();
        assert_eq!(
            (swiss.decimal(), swiss.thousands(), swiss.trailing_minus()),
            ('.', '\'', TrailingMinus::KeptAsText)
        );
        assert_eq!(NumberMarks::default(), ENGLISH);
    }

    #[test]
    fn text_keeps_every_piece_exactly() {
        for piece in ["007", "=A1", "TRUE", " padded ", "'lead", "1,234"] {
            assert_eq!(input(piece, ColumnFormat::Text), format!("'{piece}"));
            assert_eq!(
                cell_input(
                    piece,
                    ColumnFormat::Text,
                    ENGLISH,
                    Spaces::Trimmed,
                    TargetFormat::Text
                ),
                Some(piece.to_string())
            );
        }
    }

    #[test]
    fn a_cell_formatted_as_text_gets_the_piece_as_written() {
        let into_text = |piece, format, spaces| {
            cell_input(piece, format, ENGLISH, spaces, TargetFormat::Text).unwrap()
        };
        assert_eq!(into_text("007", ColumnFormat::General, Spaces::Kept), "007");
        assert_eq!(
            into_text("1,234", ColumnFormat::General, Spaces::Kept),
            "1,234"
        );
        assert_eq!(
            into_text(" 5 ", ColumnFormat::General, Spaces::Trimmed),
            "5"
        );
        assert_eq!(
            into_text(
                "8/10/2026",
                ColumnFormat::Date(ImportDateOrder::Dmy),
                Spaces::Kept
            ),
            "8/10/2026"
        );
        assert_eq!(into_text("=1", ColumnFormat::General, Spaces::Kept), "=1");
    }

    #[test]
    fn skip_writes_nothing_and_an_empty_piece_empties_its_cell() {
        assert_eq!(
            convert("x", ColumnFormat::Skip, ENGLISH, Spaces::Kept),
            None
        );
        assert_eq!(convert("", ColumnFormat::Skip, ENGLISH, Spaces::Kept), None);
        assert_eq!(input("", ColumnFormat::General), "");
        assert_eq!(input("", ColumnFormat::Text), "");
        assert_eq!(
            convert("   ", ColumnFormat::General, ENGLISH, Spaces::Trimmed),
            Some(Converted::Empty)
        );
    }

    #[test]
    fn fixed_width_pieces_lose_their_padding_except_as_text() {
        let fixed = |piece, format| {
            cell_input(piece, format, ENGLISH, Spaces::Trimmed, TargetFormat::Other).unwrap()
        };
        assert_eq!(fixed("John      ", ColumnFormat::General), "John");
        assert_eq!(fixed("   42", ColumnFormat::General), "42");
        assert_eq!(fixed("John      ", ColumnFormat::Text), "'John      ");
        assert_eq!(input(" John", ColumnFormat::General), " John");
    }

    #[test]
    fn a_date_column_writes_dates_numbers_and_otherwise_text() {
        let dmy = ColumnFormat::Date(ImportDateOrder::Dmy);
        assert_eq!(input("8/10/2026", dmy), "2026-10-08");
        assert_eq!(input("10/8/2026", dmy), "2026-08-10");
        assert_eq!(input("45000", dmy), "45000");
        assert_eq!(input("31/31/2026", dmy), "'31/31/2026");
        assert_eq!(input("soon", dmy), "'soon");
    }

    #[test]
    fn finish_scan_counts_each_general_loss_separately() {
        assert!(leading_zero_loss("007", ENGLISH));
        assert!(leading_zero_loss("042", ENGLISH));
        assert!(!leading_zero_loss("0.5", ENGLISH));
        assert!(!leading_zero_loss("42", ENGLISH));
        assert!(many_digits("4111111111111111", ENGLISH));
        assert!(!many_digits("007", ENGLISH));
        assert!(general_becomes_date("1-2", ENGLISH));
        assert!(general_becomes_date("MAR1", ENGLISH));
        assert!(general_becomes_date("2024-03-02", ENGLISH));
        assert!(!general_becomes_date("AB12", ENGLISH));
        assert!(!general_becomes_date("007", ENGLISH));
        assert!(general_number_reworded("1E5", ENGLISH));
        assert!(general_number_reworded("1,234", ENGLISH));
        assert!(general_number_reworded("1.10", ENGLISH));
        assert!(!general_number_reworded("42", ENGLISH));
        assert!(!general_number_reworded("007", ENGLISH));
    }
}

#[cfg(test)]
mod no_panic {
    use proptest::prelude::*;

    use super::*;

    fn format() -> impl Strategy<Value = ColumnFormat> {
        prop_oneof![
            Just(ColumnFormat::General),
            Just(ColumnFormat::Text),
            Just(ColumnFormat::Skip),
            prop::sample::select(vec![
                ImportDateOrder::Dmy,
                ImportDateOrder::Mdy,
                ImportDateOrder::Ymd,
                ImportDateOrder::Myd,
                ImportDateOrder::Dym,
                ImportDateOrder::Ydm,
            ])
            .prop_map(ColumnFormat::Date),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 2_000, ..ProptestConfig::default() })]

        #[test]
        fn any_piece_converts_without_panicking(
            piece in prop_oneof![any::<String>(), "[-+0-9.,%$ /e]{0,16}"],
            format in format(),
            decimal in prop::sample::select(vec!['.', ',']),
            trimmed in any::<bool>(),
        ) {
            let thousands = if decimal == '.' { ',' } else { '.' };
            let marks = NumberMarks::new(decimal, thousands, TrailingMinus::Negative).unwrap();
            let spaces = if trimmed { Spaces::Trimmed } else { Spaces::Kept };
            let _ = cell_input(&piece, format, marks, spaces, TargetFormat::Other);
        }

        #[test]
        fn text_input_gives_back_the_piece_after_the_engines_apostrophe(piece in any::<String>()) {
            let input = cell_input(&piece, ColumnFormat::Text, NumberMarks::default(), Spaces::Kept, TargetFormat::Other).unwrap();
            if piece.is_empty() {
                prop_assert_eq!(input, "");
            } else {
                prop_assert_eq!(input.strip_prefix('\''), Some(piece.as_str()));
            }
        }
    }
}

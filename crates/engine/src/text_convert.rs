// Excel's Convert Text to Columns, step 3: what each piece becomes under its column's data
// format, as the text a cell is given.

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DatePart {
    Day,
    Month,
    Year,
}

impl ImportDateOrder {
    fn parts(self) -> [DatePart; 3] {
        use DatePart::{Day, Month, Year};
        match self {
            ImportDateOrder::Dmy => [Day, Month, Year],
            ImportDateOrder::Mdy => [Month, Day, Year],
            ImportDateOrder::Ymd => [Year, Month, Day],
            ImportDateOrder::Myd => [Month, Year, Day],
            ImportDateOrder::Dym => [Day, Year, Month],
            ImportDateOrder::Ydm => [Year, Day, Month],
        }
    }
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
        NumberMarks {
            decimal: '.',
            thousands: ',',
            trailing_minus: TrailingMinus::Negative,
        }
    }
}

impl NumberMarks {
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

    fn is_thousands(self, c: char) -> bool {
        c == self.thousands || (self.thousands == ' ' && c == '\u{a0}')
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarDate {
    year: u32,
    month: u32,
    day: u32,
}

impl CalendarDate {
    fn new(year: u32, month: u32, day: u32) -> Option<CalendarDate> {
        let leap =
            (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        ((1900..=9999).contains(&year) && (1..=days).contains(&day)).then_some(CalendarDate {
            year,
            month,
            day,
        })
    }

    // The engine reads a four-digit year first as an ISO date, in the workbook's date system.
    fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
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

const CURRENCIES: [char; 2] = ['$', '€'];

// A number written with `marks`: a sign first or, when Trailing minus is on, a minus last;
// `$` or `€` before or after it; a percent sign last; grouping in threes; an exponent only
// on a plain number. `None` for anything else.
fn read_number(piece: &str, marks: NumberMarks) -> Option<String> {
    let text = piece.trim_matches([' ', '\u{a0}']);
    let (mut negative, mut rest) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    if !negative
        && marks.trailing_minus == TrailingMinus::Negative
        && let Some(body) = rest.strip_suffix('-')
    {
        negative = true;
        rest = body.trim_end();
    }
    let (rest, percent) = match rest.strip_suffix('%') {
        Some(body) => (body.trim_end(), "%"),
        None => (rest, ""),
    };
    let (rest, currency) = match rest.strip_prefix(CURRENCIES) {
        Some(body) => (body.trim_start(), &rest[..rest.len() - body.len()]),
        None => match rest.strip_suffix(CURRENCIES) {
            Some(body) => (body.trim_end(), &rest[body.len()..]),
            None => (rest, ""),
        },
    };
    let currency = currency.trim();
    let digits = number_digits(rest, marks)?;
    if digits.exponent.is_some() && !(currency.is_empty() && percent.is_empty()) {
        return None;
    }
    let mut plain = if digits.whole.is_empty() {
        "0".to_string()
    } else {
        digits.whole
    };
    if !digits.fraction.is_empty() {
        plain.push('.');
        plain.push_str(&digits.fraction);
    }
    if let Some(exponent) = &digits.exponent {
        plain.push('e');
        plain.push_str(exponent);
    }
    if !plain.parse::<f64>().is_ok_and(f64::is_finite) {
        return None;
    }
    let sign = if negative { "-" } else { "" };
    Some(format!("{sign}{currency}{plain}{percent}"))
}

struct NumberDigits {
    whole: String,
    fraction: String,
    exponent: Option<String>,
}

fn number_digits(text: &str, marks: NumberMarks) -> Option<NumberDigits> {
    let mut chars = text.chars().peekable();
    let mut whole = String::new();
    let mut groups = Vec::new();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            whole.push(c);
        } else if marks.is_thousands(c) {
            groups.push(whole.len());
        } else {
            break;
        }
        chars.next();
    }
    let first_group = groups.first().copied().unwrap_or(whole.len());
    let grouped_in_threes = groups.windows(2).all(|pair| pair[1] - pair[0] == 3)
        && groups.last().is_none_or(|last| whole.len() - last == 3);
    if !groups.is_empty() && !((1..=3).contains(&first_group) && grouped_in_threes) {
        return None;
    }
    let mut fraction = String::new();
    if chars.next_if_eq(&marks.decimal).is_some() {
        while let Some(c) = chars.next_if(char::is_ascii_digit) {
            fraction.push(c);
        }
    }
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    let mut exponent = None;
    if chars.next_if(|c| matches!(c, 'e' | 'E')).is_some() {
        let mut written = String::new();
        if let Some(sign) = chars.next_if(|c| matches!(c, '+' | '-')) {
            written.push(sign);
        }
        let before = written.len();
        while let Some(c) = chars.next_if(char::is_ascii_digit) {
            written.push(c);
        }
        if written.len() == before {
            return None;
        }
        exponent = Some(written);
    }
    chars.next().is_none().then_some(NumberDigits {
        whole,
        fraction,
        exponent,
    })
}

// Day, month and year in `order`, split by one of `/ - .` or a space, or written together as
// six or eight digits. Excel reads a year of one or two digits as 2000 to 2029 below 30 and
// 1930 to 1999 from 30 on; that is kept, deliberately.
fn read_date(text: &str, order: ImportDateOrder) -> Option<CalendarDate> {
    let parts = order.parts();
    let pieces: Vec<&str> = if text.bytes().all(|b| b.is_ascii_digit()) {
        let year_width = match text.len() {
            8 => 4,
            6 => 2,
            _ => return None,
        };
        let mut start = 0;
        parts
            .iter()
            .map(|part| {
                let width = if *part == DatePart::Year {
                    year_width
                } else {
                    2
                };
                let piece = &text[start..start + width];
                start += width;
                piece
            })
            .collect()
    } else {
        let pieces: Vec<&str> = text.split(['/', '-', '.', ' ']).collect();
        let widths_fit = pieces.len() == 3
            && pieces.iter().zip(parts).all(|(piece, part)| {
                let allowed: &[usize] = match part {
                    DatePart::Year => &[1, 2, 4],
                    DatePart::Day | DatePart::Month => &[1, 2],
                };
                allowed.contains(&piece.len()) && piece.bytes().all(|b| b.is_ascii_digit())
            });
        if !widths_fit {
            return None;
        }
        pieces
    };
    let mut date = (0, 0, 0);
    for (piece, part) in pieces.iter().zip(parts) {
        let value: u32 = piece.parse().ok()?;
        match part {
            DatePart::Day => date.2 = value,
            DatePart::Month => date.1 = value,
            DatePart::Year if piece.len() <= 2 && value < 30 => date.0 = 2000 + value,
            DatePart::Year if piece.len() <= 2 => date.0 = 1900 + value,
            DatePart::Year => date.0 = value,
        }
    }
    CalendarDate::new(date.0, date.1, date.2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGLISH: NumberMarks = NumberMarks {
        decimal: '.',
        thousands: ',',
        trailing_minus: TrailingMinus::Negative,
    };

    fn input(piece: &str, format: ColumnFormat) -> String {
        cell_input(piece, format, ENGLISH, Spaces::Kept, TargetFormat::Other).unwrap()
    }

    fn date(order: ImportDateOrder, text: &str) -> Option<String> {
        read_date(text, order).map(CalendarDate::iso)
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
    fn grouping_must_come_in_threes() {
        for text in ["1,234,567", "12,345", "-1,000.5"] {
            assert!(read_number(text, ENGLISH).is_some(), "{text}");
        }
        for text in [
            "1,2", "1234,567", ",123", "1,,234", "1,234,56", "1.2.3", "5e", "e5", "",
        ] {
            assert_eq!(read_number(text, ENGLISH), None, "{text}");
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
    fn dates_read_in_each_order() {
        use ImportDateOrder::*;
        let expected = Some("2026-10-08".to_string());
        assert_eq!(date(Dmy, "8/10/2026"), expected);
        assert_eq!(date(Mdy, "10/8/2026"), expected);
        assert_eq!(date(Ymd, "2026-10-08"), expected);
        assert_eq!(date(Myd, "10.2026.8"), expected);
        assert_eq!(date(Dym, "08 2026 10"), expected);
        assert_eq!(date(Ydm, "2026/8/10"), expected);
        assert_eq!(date(Ymd, "20261008"), expected);
        assert_eq!(date(Dmy, "08102026"), expected);
        assert_eq!(date(Mdy, "100826"), expected);
    }

    #[test]
    fn two_digit_years_follow_excels_window() {
        assert_eq!(
            date(ImportDateOrder::Dmy, "1/2/29").as_deref(),
            Some("2029-02-01")
        );
        assert_eq!(
            date(ImportDateOrder::Dmy, "1/2/30").as_deref(),
            Some("1930-02-01")
        );
        assert_eq!(
            date(ImportDateOrder::Dmy, "1/2/5").as_deref(),
            Some("2005-02-01")
        );
    }

    #[test]
    fn impossible_or_malformed_dates_are_not_dates() {
        use ImportDateOrder::*;
        for (order, text) in [
            (Dmy, "31/4/2026"),
            (Dmy, "29/2/2025"),
            (Mdy, "13/1/2026"),
            (Dmy, "1/1/1899"),
            (Dmy, "1/1/202"),
            (Dmy, "1/1"),
            (Dmy, "1/1/2026/1"),
            (Dmy, "a/b/c"),
            (Dmy, "1//2026"),
            (Ymd, "2026108"),
        ] {
            assert_eq!(date(order, text), None, "{text}");
        }
        assert_eq!(date(Dmy, "29/2/2024").as_deref(), Some("2024-02-29"));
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

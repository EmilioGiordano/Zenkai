// Excel's Convert Text to Columns, step 3: what each piece becomes under its column's data
// format, as the text a cell is given.

use ironcalc::base::formatter::lexer::{Lexer, Token, is_likely_date_number_format};

use crate::date_system::DateSystem;
use crate::text_numbers::{CalendarDate, read_date, read_number};
use crate::text_split::Spaces;
use crate::yearless_date::{YearlessDates, read_yearless_date};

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
    // A day and month without a year, in the current year.
    YearlessDate(CalendarDate),
    Text(String),
    // Left to the workbook's own reading of typed input: dates, times, TRUE, FALSE, errors.
    Typed(String),
}

// The number format of the cell an input goes into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TargetFormat {
    General,
    Text,
    Date,
    Fraction,
    Other,
}

impl TargetFormat {
    pub(crate) fn of_code(code: &str) -> TargetFormat {
        if code == "@" {
            TargetFormat::Text
        } else if code.eq_ignore_ascii_case("general") {
            TargetFormat::General
        } else if is_likely_date_number_format(code) {
            TargetFormat::Date
        } else if is_fraction_format(code) {
            TargetFormat::Fraction
        } else {
            TargetFormat::Other
        }
    }
}

// A `/` right after a digit placeholder, as in `# ?/?` or `# ??/16`, in the first section.
fn is_fraction_format(code: &str) -> bool {
    let mut lexer = Lexer::new(code);
    let mut after_digit = false;
    loop {
        match lexer.next_token() {
            Token::EOF | Token::Separator => return false,
            Token::Literal('/') if after_digit => return true,
            token => after_digit = token.is_digit(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CellFormatting {
    Kept,
    // The cell takes d-mmm before its text, so the engine keeps it for the date.
    DayMonth,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CellInput {
    pub(crate) text: String,
    pub(crate) formatting: CellFormatting,
}

pub(crate) fn kept_text(piece: &str, format: ColumnFormat, spaces: Spaces) -> &str {
    match (format, spaces) {
        (ColumnFormat::Text, _) | (_, Spaces::Kept) => piece,
        (_, Spaces::Trimmed) => piece.trim_matches(' '),
    }
}

// `None` for a skipped column, whose cells are left as they are.
pub fn convert(
    piece: &str,
    format: ColumnFormat,
    marks: NumberMarks,
    dates: YearlessDates,
    spaces: Spaces,
) -> Option<Converted> {
    convert_within(piece, format, marks, dates, spaces, DateSystem::Date1900)
}

// A date that `days` has no serial for stays the text it is.
pub(crate) fn convert_within(
    piece: &str,
    format: ColumnFormat,
    marks: NumberMarks,
    dates: YearlessDates,
    spaces: Spaces,
    days: DateSystem,
) -> Option<Converted> {
    let kept = kept_text(piece, format, spaces);
    if kept.is_empty() {
        return (format != ColumnFormat::Skip).then_some(Converted::Empty);
    }
    let converted = match format {
        ColumnFormat::Skip => return None,
        ColumnFormat::Text => Converted::Text(kept.to_string()),
        ColumnFormat::General => match general(kept, marks, dates) {
            Converted::YearlessDate(date) if !date.fits(days) => Converted::Text(kept.to_string()),
            converted => converted,
        },
        ColumnFormat::Date(order) => match read_date(kept.trim(), order) {
            Some(date) if date.fits(days) => Converted::Date(date),
            Some(_) => Converted::Text(kept.to_string()),
            None => read_number(kept, marks)
                .map_or_else(|| Converted::Text(kept.to_string()), Converted::Number),
        },
    };
    Some(converted)
}

// A Text cell keeps any input as text, so it takes the piece as written; elsewhere an
// apostrophe, which is not kept, stops the engine from reading text as something else.
// Excel reads a day and month as a date only in a General cell, which takes d-mmm; a date
// format is kept, and any other format gets the piece as typed.
pub(crate) fn cell_input(
    piece: &str,
    format: ColumnFormat,
    marks: NumberMarks,
    dates: YearlessDates,
    spaces: Spaces,
    days: DateSystem,
    target: TargetFormat,
) -> Option<CellInput> {
    let converted = convert_within(piece, format, marks, dates, spaces, days)?;
    let mut formatting = CellFormatting::Kept;
    let text = match (converted, target) {
        (Converted::Empty, _) => String::new(),
        (Converted::Text(text) | Converted::Typed(text), TargetFormat::Text) => text,
        (
            Converted::Number(_) | Converted::Date(_) | Converted::YearlessDate(_),
            TargetFormat::Text,
        ) => kept_text(piece, format, spaces).to_string(),
        (Converted::Number(number), _) => number,
        (Converted::Date(date), _) => date.iso(),
        (Converted::YearlessDate(date), TargetFormat::Date) => date.iso(),
        (Converted::YearlessDate(date), TargetFormat::General) => {
            formatting = CellFormatting::DayMonth;
            date.iso()
        }
        (Converted::YearlessDate(_), TargetFormat::Fraction | TargetFormat::Other) => {
            kept_text(piece, format, spaces).to_string()
        }
        (Converted::Text(text), _) => format!("'{text}"),
        (Converted::Typed(text), _) => text,
    };
    Some(CellInput { text, formatting })
}

// Excel's General: numbers become numbers (leading zeros and grouping go), a day and month
// becomes a date of the current year, whatever the workbook reads as a date, a time, a
// logical or an error becomes one, the rest stays text.
pub(crate) fn general(piece: &str, marks: NumberMarks, dates: YearlessDates) -> Converted {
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
    if let Some(date) = read_yearless_date(piece, dates) {
        return Converted::YearlessDate(date);
    }
    Converted::Typed(piece.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yearless_date::ENGLISH_2026;

    const ENGLISH: NumberMarks = NumberMarks::ENGLISH;

    fn input(piece: &str, format: ColumnFormat) -> String {
        cell_input(
            piece,
            format,
            ENGLISH,
            ENGLISH_2026,
            Spaces::Kept,
            DateSystem::Date1900,
            TargetFormat::General,
        )
        .map(|input| input.text)
        .unwrap()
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
            convert(
                "abc",
                ColumnFormat::General,
                ENGLISH,
                ENGLISH_2026,
                Spaces::Kept
            ),
            Some(Converted::Typed("abc".to_string()))
        );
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
                ENGLISH_2026,
                Spaces::Kept,
                DateSystem::Date1900,
                TargetFormat::General
            )
            .map(|input| input.text),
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
                ENGLISH_2026,
                Spaces::Kept,
                DateSystem::Date1900,
                TargetFormat::General,
            )
            .map(|input| input.text)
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
                    ENGLISH_2026,
                    Spaces::Trimmed,
                    DateSystem::Date1900,
                    TargetFormat::Text
                )
                .map(|input| input.text),
                Some(piece.to_string())
            );
        }
    }

    #[test]
    fn a_cell_formatted_as_text_gets_the_piece_as_written() {
        let into_text = |piece, format, spaces| {
            cell_input(
                piece,
                format,
                ENGLISH,
                ENGLISH_2026,
                spaces,
                DateSystem::Date1900,
                TargetFormat::Text,
            )
            .map(|input| input.text)
            .unwrap()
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
            convert("x", ColumnFormat::Skip, ENGLISH, ENGLISH_2026, Spaces::Kept),
            None
        );
        assert_eq!(
            convert("", ColumnFormat::Skip, ENGLISH, ENGLISH_2026, Spaces::Kept),
            None
        );
        assert_eq!(input("", ColumnFormat::General), "");
        assert_eq!(input("", ColumnFormat::Text), "");
        assert_eq!(
            convert(
                "   ",
                ColumnFormat::General,
                ENGLISH,
                ENGLISH_2026,
                Spaces::Trimmed
            ),
            Some(Converted::Empty)
        );
    }

    #[test]
    fn fixed_width_pieces_lose_their_padding_except_as_text() {
        let fixed = |piece, format| {
            cell_input(
                piece,
                format,
                ENGLISH,
                ENGLISH_2026,
                Spaces::Trimmed,
                DateSystem::Date1900,
                TargetFormat::General,
            )
            .map(|input| input.text)
            .unwrap()
        };
        assert_eq!(fixed("John      ", ColumnFormat::General), "John");
        assert_eq!(fixed("   42", ColumnFormat::General), "42");
        assert_eq!(fixed("John      ", ColumnFormat::Text), "'John      ");
        assert_eq!(input(" John", ColumnFormat::General), " John");
    }

    #[test]
    fn a_day_the_workbook_has_no_serial_for_keeps_its_piece_as_text() {
        let dmy = ColumnFormat::Date(ImportDateOrder::Dmy);
        let days = DateSystem::Date1904;
        for (piece, written) in [("31/12/1903", "'31/12/1903"), ("1/1/1904", "1904-01-01")] {
            for (target, expected) in [
                (TargetFormat::General, written),
                (TargetFormat::Text, piece),
            ] {
                let input = cell_input(
                    piece,
                    dmy,
                    ENGLISH,
                    ENGLISH_2026,
                    Spaces::Kept,
                    days,
                    target,
                )
                .map(|input| input.text);
                assert_eq!(input.as_deref(), Some(expected));
            }
        }
    }

    #[test]
    fn a_cell_format_is_general_text_a_date_a_fraction_or_other() {
        for (code, target) in [
            ("general", TargetFormat::General),
            ("General", TargetFormat::General),
            ("@", TargetFormat::Text),
            ("dd/mm/yyyy", TargetFormat::Date),
            ("d-mmm", TargetFormat::Date),
            ("# ?/?", TargetFormat::Fraction),
            ("# ??/16", TargetFormat::Fraction),
            ("?/?", TargetFormat::Fraction),
            ("0.00", TargetFormat::Other),
            ("0\"/\"0", TargetFormat::Other),
        ] {
            assert_eq!(TargetFormat::of_code(code), target, "{code}");
        }
    }

    #[test]
    fn general_gives_a_day_and_month_d_mmm_only_in_a_general_cell() {
        let general = |piece, target| {
            cell_input(
                piece,
                ColumnFormat::General,
                ENGLISH,
                ENGLISH_2026,
                Spaces::Kept,
                DateSystem::Date1900,
                target,
            )
            .unwrap()
        };
        let input = |text: &str, formatting| CellInput {
            text: text.to_string(),
            formatting,
        };
        let (kept, day_month) = (CellFormatting::Kept, CellFormatting::DayMonth);
        assert_eq!(
            general("1-2", TargetFormat::General),
            input("2026-01-02", day_month)
        );
        assert_eq!(
            general("MAR1", TargetFormat::Date),
            input("2026-03-01", kept)
        );
        assert_eq!(general("1-2", TargetFormat::Text), input("1-2", kept));
        assert_eq!(general("1/2", TargetFormat::Other), input("1/2", kept));
        assert_eq!(
            general("1/2/2026", TargetFormat::General),
            input("1/2/2026", kept)
        );
        let too_early = YearlessDates {
            this_year: 1903,
            ..ENGLISH_2026
        };
        assert_eq!(
            convert_within(
                "1-2",
                ColumnFormat::General,
                ENGLISH,
                too_early,
                Spaces::Kept,
                DateSystem::Date1904
            ),
            Some(Converted::Text("1-2".to_string()))
        );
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
    use crate::yearless_date::ENGLISH_2026;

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
            let _ = cell_input(&piece, format, marks, ENGLISH_2026, spaces, DateSystem::Date1900, TargetFormat::General);
        }

        #[test]
        fn text_input_gives_back_the_piece_after_the_engines_apostrophe(piece in any::<String>()) {
            let input = cell_input(&piece, ColumnFormat::Text, NumberMarks::default(), ENGLISH_2026, Spaces::Kept, DateSystem::Date1900, TargetFormat::General).map(|input| input.text).unwrap();
            if piece.is_empty() {
                prop_assert_eq!(input, "");
            } else {
                prop_assert_eq!(input.strip_prefix('\''), Some(piece.as_str()));
            }
        }
    }
}

// The text Find and Replace read in a cell: what Excel's formula bar shows, so a date is the
// short date of the interface language whatever its format, and an apostrophe is left out.

use std::borrow::Cow;

use ironcalc::base::Model;
use ironcalc::base::formatter::dates::split_serial;
use ironcalc::base::formatter::lexer::{Lexer, Token, is_likely_percent_number_format};
use ironcalc::base::language::get_default_language;
use ironcalc::base::locale::get_default_locale;
use ironcalc::base::number_format::{get_num_fmt_str, to_excel_precision_str};
use ironcalc::base::types::{ArrayKind, Cell};
use zenkai_types::{Language, SheetId};

use crate::date_system::DateSystem;
use crate::text_convert::TargetFormat;
use crate::typed_entry::{short_date_code, shown_as};
use crate::workbook::Workbook;

// Excel puts two spaces between the date and the time of a cell.
const DATE_TIME_GAP: &str = "  ";

pub(super) struct CellText<'a> {
    pub(super) text: Cow<'a, str>,
    pub(super) holds: Holds,
    pub(super) format: TargetFormat,
}

pub(super) enum Holds {
    // A number that is no date, a boolean, an error or text.
    Constant,
    // Text behind an apostrophe.
    Quoted,
    Formula,
    // The formula of an array over several cells, none of which changes alone.
    Array,
    Date,
    // What follows the date in the text, and what the value adds to that date: a part of the
    // day, or a little less than nothing when the clock rounds up to midnight.
    DateAndTime { after: String, time: f64 },
    Time,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reads {
    Date,
    Percent,
    AsStored,
}

struct StyleReading {
    reads: Reads,
    quoted: bool,
    format: TargetFormat,
}

const UNSTYLED: StyleReading = StyleReading {
    reads: Reads::AsStored,
    quoted: false,
    format: TargetFormat::Other,
};

pub(crate) fn shows_a_date_or_time(code: &str) -> bool {
    let mut lexer = Lexer::new(code);
    loop {
        match lexer.next_token() {
            Token::EOF => return false,
            Token::Hour
            | Token::HourPadded
            | Token::Second
            | Token::SecondPadded
            | Token::ElapsedHour
            | Token::ElapsedHourPadded
            | Token::ElapsedMinute
            | Token::ElapsedMinutePadded
            | Token::ElapsedSecond
            | Token::ElapsedSecondPadded => return true,
            token if token.is_date() => return true,
            _ => {}
        }
    }
}

// The styles are read once for the whole sheet, not once per cell.
pub(super) struct TextReader<'a> {
    model: &'a Model<'a>,
    sheet: SheetId,
    styles: Vec<StyleReading>,
    language: Language,
    days: DateSystem,
}

impl<'a> TextReader<'a> {
    pub(super) fn new(workbook: &'a Workbook, sheet: SheetId, language: Language) -> Self {
        let model = workbook.model.get_model();
        let styles = &model.workbook.styles;
        let styles = styles
            .cell_xfs
            .iter()
            .map(|xf| {
                let code = get_num_fmt_str(xf.num_fmt_id, &styles.num_fmts);
                StyleReading {
                    reads: if shows_a_date_or_time(code) {
                        Reads::Date
                    } else if is_likely_percent_number_format(code) {
                        Reads::Percent
                    } else {
                        Reads::AsStored
                    },
                    quoted: xf.quote_prefix,
                    format: TargetFormat::of_code(code),
                }
            })
            .collect();
        TextReader {
            model,
            sheet,
            styles,
            language,
            days: workbook.date_system(),
        }
    }

    // `None` for a cell without text of its own: an empty one, or one an array fills.
    pub(super) fn read(&self, row: i32, col: i32, cell: &Cell) -> Option<CellText<'a>> {
        let style = usize::try_from(cell.get_style())
            .ok()
            .and_then(|index| self.styles.get(index))
            .unwrap_or(&UNSTYLED);
        let (text, holds) = match cell {
            Cell::EmptyCell { .. } | Cell::SpillCell(_) => return None,
            Cell::SharedString { si, .. } => {
                let strings = &self.model.workbook.shared_strings;
                let text = usize::try_from(*si).ok().and_then(|si| strings.get(si))?;
                let holds = if style.quoted && style.format != TargetFormat::Text {
                    Holds::Quoted
                } else {
                    Holds::Constant
                };
                (Cow::Borrowed(text.as_str()), holds)
            }
            Cell::NumberCell { v, .. } => self.number(*v, style.reads),
            Cell::BooleanCell { .. } | Cell::ErrorCell { .. } => {
                let shown =
                    cell.get_localized_text(&[], get_default_locale(), get_default_language());
                (Cow::Owned(shown), Holds::Constant)
            }
            Cell::CellFormula { .. } | Cell::ArrayFormula(_) => {
                let holds = match cell {
                    Cell::ArrayFormula(array)
                        if array.kind == ArrayKind::Cse && array.r != (1, 1) =>
                    {
                        Holds::Array
                    }
                    _ => Holds::Formula,
                };
                let formula = self
                    .model
                    .get_localized_cell_content(self.sheet.0, row, col)
                    .ok()?;
                (Cow::Owned(formula), holds)
            }
        };
        (!text.is_empty()).then_some(CellText {
            text,
            holds,
            format: style.format,
        })
    }

    fn number(&self, value: f64, reads: Reads) -> (Cow<'a, str>, Holds) {
        let dated = match reads {
            Reads::Date => self.dated(value),
            Reads::Percent | Reads::AsStored => None,
        };
        let (text, holds) = dated.unwrap_or_else(|| {
            let text = match reads {
                Reads::Percent => format!("{}%", to_excel_precision_str(value * 100.0)),
                Reads::Date | Reads::AsStored => to_excel_precision_str(value),
            };
            (text, Holds::Constant)
        });
        (Cow::Owned(text), holds)
    }

    // `None` for a number that is no date, such as a negative one, which reads as a number.
    fn dated(&self, value: f64) -> Option<(String, Holds)> {
        if value < 0.0 {
            return None;
        }
        let clock = match self.language {
            Language::English => "h:mm:ss AM/PM",
            Language::Spanish => "h:mm:ss",
        };
        // The clock can round to the next midnight, and the date beside it is that day's.
        let (day, _) = split_serial(value, 1);
        if day == 0 {
            return Some((shown_as(value, clock, self.days)?, Holds::Time));
        }
        let day = day as f64;
        let date = shown_as(day, short_date_code(self.language), self.days)?;
        let time = value - day;
        if time == 0.0 {
            return Some((date, Holds::Date));
        }
        let after = format!("{DATE_TIME_GAP}{}", shown_as(value, clock, self.days)?);
        Some((format!("{date}{after}"), Holds::DateAndTime { after, time }))
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, Range};

    use super::*;
    use crate::workbook::Engine;

    const SHEET: SheetId = SheetId(0);

    fn read(input: &str, code: &str, language: Language) -> String {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, CellPos::default(), input).unwrap();
        book.set_number_format(SHEET, Range::single(CellPos::default()), code)
            .unwrap();
        let cell = book.model.get_model().workbook.worksheets[0]
            .sheet_data
            .get(1, 1)
            .cloned()
            .unwrap();
        let read = TextReader::new(&book, SHEET, language)
            .read(1, 1, &cell)
            .unwrap();
        read.text.into_owned()
    }

    #[test]
    fn a_time_format_reads_as_a_time_and_a_date_format_as_the_short_date() {
        for code in ["h:mm", "[h]:mm", "h AM/PM", "ss", "dd/mm/yyyy"] {
            assert_eq!(
                read("0.375", code, Language::English),
                "9:00:00 AM",
                "{code}"
            );
            assert_eq!(read("0.375", code, Language::Spanish), "9:00:00", "{code}");
            assert_eq!(read("46054", code, Language::English), "2/1/2026", "{code}");
        }
        assert_eq!(
            read("46054.375", "mmm-yy", Language::Spanish),
            "1/2/2026  9:00:00"
        );
        assert_eq!(read("-5", "dd/mm/yyyy", Language::English), "-5");
        assert_eq!(read("0.375", "0.00", Language::English), "0.375");
    }

    #[test]
    fn a_time_just_before_midnight_reads_as_the_next_day() {
        for code in ["d h:mm", "dd/mm/yyyy"] {
            assert_eq!(
                read("44730.999996", code, Language::Spanish),
                "19/6/2022  0:00:00"
            );
        }
        assert_eq!(
            read("0.999996", "h:mm", Language::Spanish),
            "1/1/1900  0:00:00"
        );
        assert_eq!(read("0.99999", "h:mm", Language::Spanish), "23:59:59");
    }

    #[test]
    fn a_percent_sign_in_quotes_is_no_percentage() {
        assert_eq!(read("5", "0\" %\"", Language::English), "5");
        assert_eq!(read("0.07", "0.0%", Language::English), "7%");
    }
}

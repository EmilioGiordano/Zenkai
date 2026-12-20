// What typing writes in a cell, by the cell's number format.

use std::collections::BTreeMap;

use zenkai_types::{CellPos, Language, Range, SheetId};

use crate::auto_filter::worksheet;
use crate::date_system::DateSystem;
use crate::day_first_date::{DayFirst, read_day_first};
use crate::error::EngineError;
use crate::rectangles::covering_rectangles;
use crate::text_convert::TargetFormat;
use crate::text_write::TargetFormats;
use crate::workbook::{Engine, MAX_FILL_CELLS, Workbook};
use crate::yearless_date::{DAY_MONTH_FORMAT, YearlessDates, read_yearless_date};

// The input the engine is given in place of the typed text, and the number format the cell
// takes first so that the engine keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CellWrite {
    input: String,
    format: Option<String>,
}

impl CellWrite {
    fn keeping_format(input: String) -> CellWrite {
        CellWrite {
            input,
            format: None,
        }
    }
}

// `None` where the engine reads the text as typed. A date is written as its ISO text, which the
// engine reads in the workbook's date system and alike in every language.
fn typed_write(
    text: &str,
    dates: YearlessDates,
    days: DateSystem,
    target: TargetFormat,
) -> Option<CellWrite> {
    if target == TargetFormat::Text {
        return None;
    }
    // Excel reads a day and month as a date only in a General or date cell.
    if let Some(date) = read_yearless_date(text, dates).filter(|date| date.fits(days)) {
        return match target {
            TargetFormat::General => Some(CellWrite {
                input: date.iso(),
                format: Some(DAY_MONTH_FORMAT.to_string()),
            }),
            TargetFormat::Date => Some(CellWrite::keeping_format(date.iso())),
            _ => None,
        };
    }
    if dates.language == Language::English {
        return None;
    }
    match read_day_first(text, days)? {
        DayFirst::Date { date, .. } if target == TargetFormat::Date => {
            Some(CellWrite::keeping_format(date.iso()))
        }
        DayFirst::Date { date, code } => Some(CellWrite {
            input: date.iso(),
            format: Some(code),
        }),
        // Excel es-ES keeps `1/13/2026` as text; the apostrophe stops the engine reading it
        // month first.
        DayFirst::Text => Some(CellWrite::keeping_format(format!("'{text}"))),
    }
}

impl Workbook {
    // What typing `text` into a cell writes, by the cell's format.
    pub fn enter_typed(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
        text: &str,
        dates: YearlessDates,
    ) -> Result<(), EngineError> {
        let target = TargetFormat::of_code(&self.cell(sheet, pos).style.num_fmt);
        match typed_write(text, dates, self.date_system(), target) {
            None => self.set_input(sheet, pos, text),
            Some(CellWrite {
                input,
                format: None,
            }) => self.set_input(sheet, pos, &input),
            Some(CellWrite {
                input,
                format: Some(code),
            }) => self.as_one_undo_step(|book| {
                book.without_counting(|book| {
                    book.set_number_format(sheet, Range::single(pos), &code)
                })?;
                book.set_input(sheet, pos, &input)
            }),
        }
    }

    // Ctrl+Enter: what typing `text` writes, in every cell of `range` by that cell's format,
    // as one undo step. Rows a filter hides are skipped, as `fill_with` skips them.
    pub fn fill_typed(
        &mut self,
        sheet: SheetId,
        from: CellPos,
        text: &str,
        range: Range,
        dates: YearlessDates,
    ) -> Result<(), EngineError> {
        let days = self.date_system();
        let write_in = |target| typed_write(text, dates, days, target);
        let general = write_in(TargetFormat::General);
        let date = write_in(TargetFormat::Date);
        let other = write_in(TargetFormat::Other);
        if general.is_none() && date.is_none() && other.is_none() {
            return self.fill_with(sheet, from, text, range);
        }
        if range.cell_count() > MAX_FILL_CELLS {
            return Err(EngineError::FillTooManyCells);
        }
        let skipped = self.skipped_rows(sheet, range)?;
        let mut formatted: BTreeMap<&str, Vec<CellPos>> = BTreeMap::new();
        let rows: Vec<Vec<String>> = {
            let ws = worksheet(self.model.get_model(), sheet)?;
            let targets = TargetFormats::of(self, ws, range);
            (0..i64::from(range.rows()))
                .map(|down| {
                    let row = range.start.row.offset(down);
                    (0..i64::from(range.cols()))
                        .map(|across| {
                            let pos = CellPos::new(row, range.start.col.offset(across));
                            let write = match targets.at(ws, pos) {
                                TargetFormat::General => general.as_ref(),
                                TargetFormat::Date => date.as_ref(),
                                TargetFormat::Other => other.as_ref(),
                                TargetFormat::Text => None,
                            };
                            let Some(CellWrite { input, format }) = write else {
                                return text.to_string();
                            };
                            if let Some(code) = format
                                && !skipped.contains(&row.get())
                            {
                                formatted.entry(code.as_str()).or_default().push(pos);
                            }
                            input.clone()
                        })
                        .collect()
                })
                .collect()
        };
        self.as_one_undo_step(|book| {
            book.without_counting(|book| {
                formatted.into_iter().try_for_each(|(code, cells)| {
                    covering_rectangles(cells)
                        .into_iter()
                        .try_for_each(|cells| book.set_number_format(sheet, cells, code))
                })
            })?;
            book.fill_rows(sheet, range, &rows, &skipped)
        })
    }
}

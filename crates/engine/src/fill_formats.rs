// The format the fill handle gives each cell: the whole one of the source cell it repeats, also
// where a series sets the value, as in Excel.

use std::collections::HashMap;

use ironcalc::base::number_format::get_num_fmt_str;
use ironcalc::base::types::{Cell, SpillValue, Styles};
use zenkai_types::{CellPos, Range, SheetId};

use crate::auto_filter::worksheet;
use crate::error::EngineError;
use crate::inputs_plan::{array_split_by, splits_an_array};
use crate::workbook::{Workbook, col_i32, rejected, row_i32};

#[derive(Clone, Copy)]
pub(crate) struct SourceFormat {
    pub style: i32,
    // What the contents are entered under: a formula or a number of a cell formatted as Text
    // later would be entered as text, so it goes in as General and gets `style` once written.
    pub entered_under: i32,
    pub is_formula: bool,
    pub is_text: bool,
    pub quote_prefix: bool,
    // Text entered under the Text format loses the apostrophe it was typed with.
    pub loses_apostrophe: bool,
    // Whether the cell may show another style than `style` once its contents are entered.
    pub given_back: bool,
}

pub(crate) struct WrittenLine<'a> {
    pub line: Range,
    pub rows: &'a [Vec<String>],
    pub is_series: bool,
    // Whether one of its sources is `given_back`.
    pub given_back: bool,
}

// (row, column, style index)
pub(crate) type StyledCell = (i32, i32, i32);

// The styles the cells of a fill get before their contents are entered and after.
#[derive(Default)]
pub(crate) struct FillStyles {
    pub before: Vec<StyledCell>,
    pub after: Vec<StyledCell>,
}

fn is_text_format(styles: &Styles, style: i32) -> bool {
    usize::try_from(style)
        .ok()
        .and_then(|index| styles.cell_xfs.get(index))
        .is_some_and(|xf| get_num_fmt_str(xf.num_fmt_id, &styles.num_fmts) == "@")
}

// Whether `text`, entered in a cell that is not formatted as Text, leaves it in the style of its
// source once that style is given to it.
fn may_be_styled_after(text: &str, format: SourceFormat, line: &WrittenLine) -> bool {
    if line.given_back || text.is_empty() {
        return true;
    }
    // A series of texts may write one that reads as a date, which brings a format of its own.
    let quoted = text.starts_with('\'');
    (quoted || (format.is_text && !line.is_series)) && quoted == format.quote_prefix
}

impl Workbook {
    // A cell that does not exist is not created only to hold a style while it is written: the
    // undo and the recalculation would then go through it twice. One whose row or column has a
    // style is: a quoted text, a formula or a number as 1E-06 would add a style based on that one
    // to the workbook, for each such row or column, that no cell keeps.
    pub(crate) fn fill_styles(
        &self,
        sheet: SheetId,
        lines: &[WrittenLine],
        format_at: impl Fn(CellPos) -> SourceFormat,
    ) -> Result<FillStyles, EngineError> {
        let model = self.model.get_model();
        let ws = worksheet(model, sheet)?;
        let mut text_formats: HashMap<i32, bool> = HashMap::new();
        let mut reads_as_text = |style: i32| {
            *text_formats
                .entry(style)
                .or_insert_with(|| is_text_format(&model.workbook.styles, style))
        };
        let mut found = FillStyles::default();
        for written in lines {
            let texts = written.rows.iter().flatten();
            for (pos, text) in written.line.positions().zip(texts) {
                let (row, col) = (row_i32(pos.row), col_i32(pos.col));
                let format = format_at(pos);
                let only_after = ws.cell(row, col).is_none()
                    && ws.get_style(row, col) == 0
                    && may_be_styled_after(text, format, written)
                    && !reads_as_text(format.entered_under)
                    && !reads_as_text(0);
                if !only_after {
                    found.before.push((row, col, format.entered_under));
                }
                if only_after || written.given_back {
                    found.after.push((row, col, format.style));
                }
            }
        }
        Ok(found)
    }

    pub(crate) fn source_formats(
        &self,
        sheet: SheetId,
        line: impl Iterator<Item = CellPos>,
    ) -> Result<Vec<SourceFormat>, EngineError> {
        let model = self.model.get_model();
        let ws = worksheet(model, sheet)?;
        let styles = &model.workbook.styles;
        Ok(line
            .map(|pos| {
                let (row, col) = (row_i32(pos.row), col_i32(pos.col));
                let (cell, style) = (ws.cell(row, col), ws.get_style(row, col));
                let is_formula = cell.and_then(Cell::get_formula).is_some();
                let is_value = match cell {
                    Some(
                        Cell::NumberCell { .. } | Cell::BooleanCell { .. } | Cell::ErrorCell { .. },
                    ) => true,
                    Some(Cell::SpillCell(spill)) => !matches!(spill.v, SpillValue::Text(_)),
                    _ => false,
                };
                let is_text_format = is_text_format(styles, style);
                let quote_prefix = usize::try_from(style)
                    .ok()
                    .and_then(|index| styles.cell_xfs.get(index))
                    .is_some_and(|xf| xf.quote_prefix);
                let as_general = is_formula || (is_value && is_text_format);
                let loses_apostrophe = is_text_format && quote_prefix;
                SourceFormat {
                    style,
                    entered_under: if as_general { 0 } else { style },
                    is_formula,
                    is_text: matches!(cell, Some(Cell::SharedString { .. })),
                    quote_prefix,
                    loses_apostrophe,
                    // A formula takes the number format of the cells it reads, and a number written
                    // as 1E-06 takes a scientific one.
                    given_back: is_formula || is_value || loses_apostrophe,
                }
            })
            .collect())
    }

    pub(crate) fn check_whole_arrays(
        &self,
        sheet: SheetId,
        lines: &[WrittenLine],
    ) -> Result<(), EngineError> {
        let sheet_data = &worksheet(self.model.get_model(), sheet)?.sheet_data;
        if lines
            .iter()
            .any(|written| array_split_by(sheet_data, written.line).is_some())
        {
            return Err(splits_an_array());
        }
        Ok(())
    }

    // `cells` lie in `area`.
    pub(crate) fn give_styles(
        &mut self,
        sheet: SheetId,
        area: Range,
        cells: Vec<StyledCell>,
    ) -> Result<(), EngineError> {
        if cells.is_empty() {
            return Ok(());
        }
        let _span = tracing::info_span!("fill_styles").entered();
        self.model
            .write_within(sheet, area, |model| {
                model.set_cells_style_index(sheet.0, cells)
            })
            .map_err(rejected)
    }
}

// Excel continues a lone `$10` by one, though it repeats a lone 10 or 10%; deliberate. Only
// amounts with a plain dollar sign are known to: other symbols and accounting formats repeat.
pub(crate) fn is_dollar_amount(code: &str) -> bool {
    let section = code.split(';').next().unwrap_or(code);
    let shown: String = section
        .trim_end_matches("_)")
        .chars()
        .filter(|c| !matches!(c, '"' | '\\' | ' '))
        .collect();
    let Some(digits) = shown.strip_prefix('$') else {
        return false;
    };
    let (whole, decimals) = digits.split_once('.').unwrap_or((digits, "0"));
    matches!(whole, "0" | "#,##0") && !decimals.is_empty() && decimals.bytes().all(|b| b == b'0')
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::{Arc, Mutex};

    use tracing::span::{Attributes, Id, Record};
    use tracing::{Event, Metadata, Subscriber};
    use zenkai_types::StyleChange;

    use super::*;
    use crate::fill::FillMode;
    use crate::workbook::Engine;

    const SHEET: SheetId = SheetId(0);

    // How many of the nine cells below A1, which A5 is one of, get a style before the write.
    fn styled_before(text: &str, code: &str, is_series: bool, filled: &str) -> usize {
        let mut book = Workbook::new_empty().unwrap();
        let source = CellPos::parse_a1("A1").unwrap();
        book.set_input(SHEET, source, text).unwrap();
        book.set_number_format(SHEET, Range::single(source), code)
            .unwrap();
        book.set_input(SHEET, CellPos::parse_a1("A5").unwrap(), "old")
            .unwrap();
        let format = book.source_formats(SHEET, std::iter::once(source)).unwrap()[0];
        let rows = vec![vec![filled.to_string()]; 9];
        let line = WrittenLine {
            line: Range::parse_a1("A2:A10").unwrap(),
            rows: &rows,
            is_series,
            given_back: format.given_back,
        };
        let styles = book.fill_styles(SHEET, &[line], |_| format).unwrap();
        styles.before.len()
    }

    #[test]
    fn only_a_cell_that_exists_is_styled_before_it_is_written() {
        for (text, code, filled) in [
            ("5", "general", "5"),
            ("10%", "0%", "0.1"),
            ("$10", "$#,##0", "10"),
            ("3/15/2024", "m/d/yyyy", "45366"),
            ("5", "@", "5"),
            ("=1+1", "0%", "=1+1"),
            ("'10%", "general", "'10%"),
            ("x", "0%", "x"),
            ("", "0%", ""),
        ] {
            assert_eq!(styled_before(text, code, false, filled), 1, "{text} {code}");
        }
    }

    // The names of the spans opened, in order.
    #[derive(Default)]
    struct SpanNames(Mutex<Vec<&'static str>>);

    impl Subscriber for SpanNames {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, span: &Attributes<'_>) -> Id {
            self.0.lock().unwrap().push(span.metadata().name());
            Id::from_u64(1)
        }

        fn record(&self, _: &Id, _: &Record<'_>) {}
        fn record_follows_from(&self, _: &Id, _: &Id) {}
        fn event(&self, _: &Event<'_>) {}
        fn enter(&self, _: &Id) {}
        fn exit(&self, _: &Id) {}
    }

    // Whether a fill of 10% over A2:A10 styled cells before it wrote them, and after.
    fn styled_around_the_write(held: &[&str]) -> (bool, bool) {
        let mut book = Workbook::new_empty().unwrap();
        for a1 in ["A1"].iter().chain(held) {
            book.set_input(SHEET, CellPos::parse_a1(a1).unwrap(), "10%")
                .unwrap();
        }
        for a1 in held {
            book.set_number_format(SHEET, Range::parse_a1(a1).unwrap(), "general")
                .unwrap();
        }
        let spans = Arc::new(SpanNames::default());
        tracing::subscriber::with_default(spans.clone(), || {
            let source = Range::parse_a1("A1").unwrap();
            let target = Range::parse_a1("A1:A10").unwrap();
            book.extend(SHEET, source, target, FillMode::Copy).unwrap();
        });
        let names = spans.0.lock().unwrap();
        let written = names.iter().position(|name| *name == "inputs_write");
        let (before, after) = names.split_at(written.unwrap());
        (
            before.contains(&"fill_styles"),
            after.contains(&"fill_styles"),
        )
    }

    #[test]
    fn a_fill_of_new_cells_styles_them_only_once_written() {
        assert_eq!(styled_around_the_write(&[]), (false, true));
        assert!(styled_around_the_write(&["A5"]).0);
    }

    // How many styles filling A1, in bold, over B1:F1 adds, with a format for each of the five
    // columns. Cells that exist are styled before they are written, as new ones once were.
    fn styles_added(text: &str, cells_exist: bool) -> usize {
        let mut book = Workbook::new_empty().unwrap();
        for (column, code) in [
            ("B1:B1048576", "0.0"),
            ("C1:C1048576", "0.000"),
            ("D1:D1048576", "0.0%"),
            ("E1:E1048576", "#,##0.0"),
            ("F1:F1048576", "0.0000"),
        ] {
            book.set_number_format(SHEET, Range::parse_a1(column).unwrap(), code)
                .unwrap();
        }
        let source = CellPos::parse_a1("A1").unwrap();
        book.set_input(SHEET, source, text).unwrap();
        book.apply_style(SHEET, Range::single(source), StyleChange::Bold(true))
            .unwrap();
        let filled = Range::parse_a1("B1:F1").unwrap();
        if cells_exist {
            for pos in filled.positions() {
                book.set_input(SHEET, pos, "x").unwrap();
            }
            book.clear(SHEET, filled).unwrap();
        }
        let styles = |book: &Workbook| book.model.get_model().workbook.styles.cell_xfs.len();
        let before = styles(&book);
        let target = Range::parse_a1("A1:F1").unwrap();
        book.extend(SHEET, Range::single(source), target, FillMode::Copy)
            .unwrap();
        styles(&book) - before
    }

    #[test]
    fn a_fill_over_styled_columns_adds_no_style_for_each_of_them() {
        for text in ["'007", "0.000001", "10%", "=A1048576"] {
            let added = styles_added(text, false);
            assert_eq!(added, styles_added(text, true), "{text}");
            assert!(added <= 1, "{added} styles added by {text}");
        }
    }

    #[test]
    fn a_new_cell_is_styled_first_where_the_style_decides_what_is_written() {
        assert_eq!(styled_before("x", "@", false, "x"), 9);
        assert_eq!(styled_before("Jan 0", "general", true, "Jan 1"), 9);
    }

    #[test]
    fn only_a_plain_dollar_amount_counts_up_from_one_cell() {
        for code in [
            "$#,##0",
            "$#,##0.00",
            "$0.0",
            "$#,##0_);($#,##0)",
            "$#,##0.00_);[Red]($#,##0.00)",
            "\"$\"#,##0.00",
            "\"$\"\\ #,##0.00;[Red]\\-\"$\"\\ #,##0.00",
        ] {
            assert!(is_dollar_amount(code), "{code}");
        }
        for code in [
            "general",
            "0",
            "#,##0.00",
            "0%",
            "@",
            "",
            "$",
            "$0.",
            "€#,##0",
            "#,##0€",
            "[$€-407] #,##0.00",
            "[$$-409]#,##0.00",
            "_(\"$\"* #,##0.00_);_(\"$\"* \\(#,##0.00\\);_(\"$\"* \"-\"??_);_(@_)",
            "$#,##0\" k\"",
        ] {
            assert!(!is_dollar_amount(code), "{code}");
        }
    }
}

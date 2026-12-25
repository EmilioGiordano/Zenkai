use ironcalc::base::expressions::token::{Error, get_error_by_english_name};
use ironcalc::base::types::{ArrayKind, Cell, FormulaValue, SpillValue, StoredKind};

use super::{CellArray, InlineText, Scanner, Slot};
use crate::text::decode_xlsx_escapes;

// The codes earlier versions of Zenkai saved, which Excel refuses the file for.
const REFUSED_CODES: [&str; 6] = [
    "#CIRC!", "#N/IMPL!", "#N/IMPL", "#ERROR!", "#SPILL!", "#CALC!",
];

// Excel opens a number of 200 characters and refuses one of 255. It writes at most 24, so past
// this only Zenkai or a stranger wrote it.
const LONGEST_NUMBER: usize = 200;

pub(super) fn excel_refuses(cell_type: &str, value: Option<&str>) -> bool {
    match cell_type {
        "e" => value.is_some_and(|value| REFUSED_CODES.contains(&value)),
        "n" => value.is_some_and(|value| value.len() > LONGEST_NUMBER),
        _ => false,
    }
}

pub(super) struct ValueCell<'a> {
    pub(super) cell_type: &'a str,
    pub(super) value: Option<&'a str>,
    pub(super) metadata: Option<&'a str>,
    pub(super) style: i32,
    pub(super) anchor: Option<(i32, i32)>,
    pub(super) inline: Option<InlineText>,
    pub(super) place: Slot,
}

impl Scanner<'_, '_> {
    pub(super) fn formula_value(
        &self,
        cell_type: &str,
        value: Option<&str>,
        metadata: Option<&str>,
        cell_ref: &str,
        inline: Option<InlineText>,
    ) -> FormulaValue {
        let origin = || format!("{}!{cell_ref}", self.sheet_name);
        match cell_type {
            "b" => FormulaValue::Boolean(value == Some("1")),
            // An empty <v/> is no cached value either, not the number 0.
            "n" if value.is_none_or(str::is_empty) => FormulaValue::Unevaluated,
            "n" => FormulaValue::Number(value.unwrap_or("0").parse::<f64>().unwrap_or(0.0)),
            "e" => FormulaValue::read_as_error(
                StoredKind::Error,
                get_error_by_english_name(error_name(value, metadata)).unwrap_or(Error::ERROR),
                origin(),
                value,
                metadata,
            ),
            "s" => FormulaValue::read_as_error(
                StoredKind::SharedString,
                Error::NIMPL,
                origin(),
                value,
                metadata,
            ),
            "d" => FormulaValue::read_as_error(
                StoredKind::Date,
                Error::NIMPL,
                origin(),
                value,
                metadata,
            ),
            "str" => FormulaValue::Text(decode_xlsx_escapes(value.unwrap_or(""))),
            "inlineStr" => {
                FormulaValue::Text(inline.map_or_else(String::new, |inline| inline.text))
            }
            // A formula written without a cached value (openpyxl and other generators)
            // stays unevaluated until the open evaluates it, as in IronCalc's reader.
            "empty" => FormulaValue::Unevaluated,
            _ => FormulaValue::error(Error::ERROR, origin(), Error::ERROR.to_string()),
        }
    }

    pub(super) fn value_cell(&mut self, cell: ValueCell<'_>) -> Cell {
        let ValueCell {
            cell_type,
            value,
            metadata,
            style,
            anchor,
            inline,
            place,
        } = cell;
        let s = style;
        match (cell_type, anchor) {
            ("b", Some(a)) => Cell::new_spill_cell(s, a, SpillValue::Boolean(value == Some("1"))),
            ("b", None) => Cell::BooleanCell {
                v: value == Some("1"),
                s,
            },
            ("n", Some(a)) => Cell::new_spill_cell(s, a, SpillValue::Number(number(value))),
            // A number cell without a value (openpyxl writes t="n" on styled blanks) is empty.
            ("n", None) if value.is_none_or(str::is_empty) => Cell::EmptyCell { s },
            ("n", None) => Cell::NumberCell {
                v: number(value),
                s,
            },
            ("e", anchor) => {
                let ei =
                    get_error_by_english_name(error_name(value, metadata)).unwrap_or(Error::ERROR);
                match anchor {
                    Some(a) => Cell::new_spill_cell(s, a, SpillValue::Error(ei)),
                    None => Cell::ErrorCell { ei, s },
                }
            }
            ("s", _) => Cell::SharedString {
                si: value.unwrap_or("0").parse::<i32>().unwrap_or(0),
                s,
            },
            // IronCalc adds the text to the shared strings even when the cell is a spill.
            ("str", anchor) => {
                let text = decode_xlsx_escapes(value.unwrap_or(""));
                match anchor {
                    Some(a) => {
                        self.intern(text.clone());
                        Cell::new_spill_cell(s, a, SpillValue::Text(text))
                    }
                    None => self.string_cell(text, s, place),
                }
            }
            ("d", _) => Cell::ErrorCell {
                ei: Error::NIMPL,
                s,
            },
            ("inlineStr", _) => match inline {
                Some(inline) => self.inline_cell(inline, s, place),
                None => self.string_cell(String::new(), s, place),
            },
            ("empty", _) => Cell::EmptyCell { s },
            _ => Cell::ErrorCell {
                ei: Error::ERROR,
                s,
            },
        }
    }
}

pub(super) fn formula_cell(f: i32, s: i32, array: CellArray, v: FormulaValue) -> Cell {
    match array {
        CellArray::None => Cell::CellFormula { f, s, v },
        CellArray::Dynamic(width, height) => {
            Cell::new_array_formula(f, s, (width, height), ArrayKind::Dynamic, v)
        }
        CellArray::Cse(width, height) => {
            Cell::new_array_formula(f, s, (width, height), ArrayKind::Cse, v)
        }
    }
}

pub(super) fn number(value: Option<&str>) -> f64 {
    value.unwrap_or("0").parse::<f64>().unwrap_or(0.0)
}

// Excel stores #SPILL! and #CALC! as #VALUE! plus value metadata, for older readers.
pub(super) fn error_name<'v>(value: Option<&'v str>, metadata: Option<&str>) -> &'v str {
    let name = value.unwrap_or("#ERROR!");
    match (name, metadata) {
        ("#VALUE!", Some("1")) => "#CALC!",
        ("#VALUE!", Some("2")) => "#SPILL!",
        _ => name,
    }
}

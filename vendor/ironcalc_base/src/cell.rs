use crate::{
    expressions::token::Error, language::Language, locale::Locale,
    number_format::to_excel_precision_str, types::*,
};

/// A CellValue is the representation of the cell content.
#[derive(Debug, PartialEq)]
pub enum CellValue {
    None,
    String(String),
    Number(f64),
    Boolean(bool),
}

impl From<f64> for CellValue {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

impl From<String> for CellValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&str> for CellValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_string())
    }
}

impl From<bool> for CellValue {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}

fn formula_value_type(value: &FormulaValue) -> CellType {
    match value {
        FormulaValue::Unevaluated | FormulaValue::Number(_) => CellType::Number,
        FormulaValue::Boolean(_) => CellType::LogicalValue,
        FormulaValue::Text(_) => CellType::Text,
        FormulaValue::Error(_) => CellType::ErrorValue,
        FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => match &**cached {
            CachedValue::Number(_) => CellType::Number,
            CachedValue::Boolean(_) => CellType::LogicalValue,
            CachedValue::Text(_) => CellType::Text,
            CachedValue::Error(_) => CellType::ErrorValue,
        },
    }
}

impl Cell {
    pub fn new_array_formula(
        f: i32,
        s: i32,
        r: (i32, i32),
        kind: ArrayKind,
        v: FormulaValue,
    ) -> Cell {
        Cell::ArrayFormula(Box::new(ArrayFormulaCell { f, s, r, kind, v }))
    }

    pub fn new_spill_cell(s: i32, a: (i32, i32), v: SpillValue) -> Cell {
        Cell::SpillCell(Box::new(SpillCellValue { s, a, v }))
    }

    /// The result of a formula cell or of an array formula anchor.
    pub fn formula_value(&self) -> Option<&FormulaValue> {
        match self {
            Cell::CellFormula { v, .. } => Some(v),
            Cell::ArrayFormula(array) => Some(&array.v),
            _ => None,
        }
    }

    pub fn is_cached_value(&self) -> bool {
        self.formula_value().is_some_and(FormulaValue::is_cached)
    }

    /// Whether the cell keeps its value as part of a circular reference of an opened file.
    pub fn is_circular_value(&self) -> bool {
        matches!(self.formula_value(), Some(FormulaValue::Circular(_)))
    }

    /// Whether the cell shows the error of a circular reference as the result of a formula.
    pub fn shows_circular_error(&self) -> bool {
        match self {
            Cell::SpillCell(spill) => matches!(spill.v, SpillValue::Error(Error::CIRC)),
            _ => match self.formula_value() {
                Some(FormulaValue::Error(error)) => error.ei == Error::CIRC,
                Some(FormulaValue::Cached(cached) | FormulaValue::Circular(cached)) => {
                    matches!(&**cached, CachedValue::Error(error) if error.ei == Error::CIRC)
                }
                _ => false,
            },
        }
    }

    pub(crate) fn is_unevaluated(&self) -> bool {
        matches!(self.formula_value(), Some(FormulaValue::Unevaluated))
    }

    /// Points a formula cell or an array formula anchor at another shared formula, keeping
    /// its value, style and shape. Any other cell is left as it is.
    pub(crate) fn set_formula(&mut self, index: i32) {
        match self {
            Cell::CellFormula { f, .. } => *f = index,
            Cell::ArrayFormula(array) => array.f = index,
            _ => {}
        }
    }

    /// The spill size of a dynamic array formula anchor.
    pub fn dynamic_range(&self) -> Option<(i32, i32)> {
        match self {
            Cell::ArrayFormula(array) if array.kind == ArrayKind::Dynamic => Some(array.r),
            _ => None,
        }
    }

    /// Whether the cell holds a text that is not the result of its own formula.
    pub(crate) fn is_entered_or_spilled_text(&self) -> bool {
        match self {
            Cell::SharedString { .. } => true,
            Cell::SpillCell(spill) => matches!(spill.v, SpillValue::Text(_)),
            _ => false,
        }
    }

    /// The anchor of the array formula a spill cell belongs to.
    pub fn spill_anchor(&self) -> Option<(i32, i32)> {
        match self {
            Cell::SpillCell(spill) => Some(spill.a),
            _ => None,
        }
    }

    pub fn formula_value_mut(&mut self) -> Option<&mut FormulaValue> {
        match self {
            Cell::CellFormula { v, .. } => Some(v),
            Cell::ArrayFormula(array) => Some(&mut array.v),
            _ => None,
        }
    }

    /// Creates a new Cell with a shared string (`si` is the string index)
    pub fn new_string(si: i32, s: i32) -> Cell {
        Cell::SharedString { si, s }
    }

    /// Creates a new Cell with a number
    pub fn new_number(v: f64, s: i32) -> Cell {
        Cell::NumberCell { v, s }
    }

    /// Creates a new Cell with a boolean
    pub fn new_boolean(v: bool, s: i32) -> Cell {
        Cell::BooleanCell { v, s }
    }

    /// Creates a new Cell with an error value
    pub fn new_error(ei: Error, s: i32) -> Cell {
        Cell::ErrorCell { ei, s }
    }

    /// Creates a new Cell with an unevaluated formula
    pub fn new_formula(f: i32, s: i32) -> Cell {
        Cell::CellFormula {
            f,
            s,
            v: FormulaValue::Unevaluated,
        }
    }

    /// Returns the formula index of a cell if any.
    pub fn get_formula(&self) -> Option<i32> {
        match self {
            Cell::CellFormula { f, .. } => Some(*f),
            Cell::ArrayFormula(array) => Some(array.f),
            _ => None,
        }
    }

    pub fn formula_mut(&mut self) -> Option<&mut i32> {
        match self {
            Cell::CellFormula { f, .. } => Some(f),
            Cell::ArrayFormula(array) => Some(&mut array.f),
            _ => None,
        }
    }

    pub fn has_formula(&self) -> bool {
        self.get_formula().is_some()
    }

    pub fn set_style(&mut self, style: i32) {
        match self {
            Cell::EmptyCell { s, .. }
            | Cell::BooleanCell { s, .. }
            | Cell::NumberCell { s, .. }
            | Cell::ErrorCell { s, .. }
            | Cell::SharedString { s, .. }
            | Cell::CellFormula { s, .. } => *s = style,
            Cell::ArrayFormula(array) => array.s = style,
            Cell::SpillCell(spill) => spill.s = style,
        }
    }

    pub fn get_style(&self) -> i32 {
        match self {
            Cell::EmptyCell { s, .. }
            | Cell::BooleanCell { s, .. }
            | Cell::NumberCell { s, .. }
            | Cell::ErrorCell { s, .. }
            | Cell::SharedString { s, .. }
            | Cell::CellFormula { s, .. } => *s,
            Cell::ArrayFormula(array) => array.s,
            Cell::SpillCell(spill) => spill.s,
        }
    }

    pub fn get_type(&self) -> CellType {
        match self {
            Cell::EmptyCell { .. } => CellType::Number,
            Cell::BooleanCell { .. } => CellType::LogicalValue,
            Cell::NumberCell { .. } => CellType::Number,
            Cell::ErrorCell { .. } => CellType::ErrorValue,
            Cell::SharedString { .. } => CellType::Text,
            Cell::CellFormula { v, .. } => formula_value_type(v),
            Cell::ArrayFormula(array) => formula_value_type(&array.v),
            Cell::SpillCell(spill) => match &spill.v {
                SpillValue::Number(_) => CellType::Number,
                SpillValue::Boolean(_) => CellType::LogicalValue,
                SpillValue::Text(_) => CellType::Text,
                SpillValue::Error(_) => CellType::ErrorValue,
            },
        }
    }

    pub fn get_localized_text(
        &self,
        shared_strings: &[String],
        locale: &Locale,
        language: &Language,
    ) -> String {
        match self.value(shared_strings, language) {
            CellValue::None => "".to_string(),
            CellValue::String(v) => v,
            CellValue::Boolean(v) => {
                if v {
                    language.booleans.r#true.to_string()
                } else {
                    language.booleans.r#false.to_string()
                }
            }
            CellValue::Number(v) => {
                let value = to_excel_precision_str(v);

                if locale.numbers.symbols.decimal != "." {
                    value.replace(".", &locale.numbers.symbols.decimal)
                } else {
                    value
                }
            }
        }
    }

    pub fn value(&self, shared_strings: &[String], language: &Language) -> CellValue {
        match self {
            Cell::EmptyCell { .. } => CellValue::None,
            Cell::BooleanCell { v, .. } => CellValue::Boolean(*v),
            Cell::NumberCell { v, .. } => CellValue::Number(*v),
            Cell::ErrorCell { ei, .. } => CellValue::String(ei.to_localized_error_string(language)),
            Cell::SharedString { si, .. } => {
                let v = shared_strings
                    .get(*si as usize)
                    .cloned()
                    .unwrap_or_default();
                CellValue::String(v)
            }
            Cell::CellFormula { v, .. } => formula_value_to_cell_value(v, language),
            Cell::ArrayFormula(array) => formula_value_to_cell_value(&array.v, language),
            Cell::SpillCell(spill) => spill_value_to_cell_value(&spill.v, language),
        }
    }

    pub fn formatted_value<F>(
        &self,
        shared_strings: &[String],
        language: &Language,
        format_number: F,
    ) -> String
    where
        F: Fn(f64) -> String,
    {
        match self.value(shared_strings, language) {
            CellValue::None => "".to_string(),
            CellValue::String(value) => value,
            CellValue::Boolean(value) => {
                if value {
                    language.booleans.r#true.to_string()
                } else {
                    language.booleans.r#false.to_string()
                }
            }
            CellValue::Number(value) => format_number(value),
        }
    }
}

fn formula_value_to_cell_value(v: &FormulaValue, language: &Language) -> CellValue {
    match v {
        FormulaValue::Unevaluated => CellValue::String("#ERROR!".to_string()),
        FormulaValue::Boolean(b) => CellValue::Boolean(*b),
        FormulaValue::Number(n) => CellValue::Number(*n),
        FormulaValue::Text(s) => CellValue::String(s.clone()),
        FormulaValue::Error(error) => {
            CellValue::String(error.ei.to_localized_error_string(language))
        }
        FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => match &**cached {
            CachedValue::Boolean(b) => CellValue::Boolean(*b),
            CachedValue::Number(n) => CellValue::Number(*n),
            CachedValue::Text(s) => CellValue::String(s.clone()),
            CachedValue::Error(error) => {
                CellValue::String(error.ei.to_localized_error_string(language))
            }
        },
    }
}

fn spill_value_to_cell_value(v: &SpillValue, language: &Language) -> CellValue {
    match v {
        SpillValue::Boolean(b) => CellValue::Boolean(*b),
        SpillValue::Number(n) => CellValue::Number(*n),
        SpillValue::Text(s) => CellValue::String(s.clone()),
        SpillValue::Error(ei) => CellValue::String(ei.to_localized_error_string(language)),
    }
}

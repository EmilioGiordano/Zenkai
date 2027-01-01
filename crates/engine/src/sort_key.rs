// The order of a sort, as in Excel: numbers, texts without their case, logicals, errors, and
// the blanks last in both directions. Read from what each cell stores, never from what it shows.

use std::cmp::Ordering;

use ironcalc::base::types::{CachedValue, Cell, FormulaValue, SpillValue};

pub(crate) enum SortKey {
    Number(f64),
    Text(String),
    Bool(bool),
    Error,
    Blank,
}

impl SortKey {
    pub(crate) fn of(cell: Option<&Cell>, shared_strings: &[String]) -> SortKey {
        match cell {
            None | Some(Cell::EmptyCell { .. }) => SortKey::Blank,
            Some(Cell::NumberCell { v, .. }) => SortKey::Number(*v),
            Some(Cell::BooleanCell { v, .. }) => SortKey::Bool(*v),
            Some(Cell::ErrorCell { .. }) => SortKey::Error,
            Some(Cell::SharedString { si, .. }) => {
                let stored = usize::try_from(*si)
                    .ok()
                    .and_then(|index| shared_strings.get(index));
                SortKey::text(stored.map_or("", String::as_str))
            }
            Some(Cell::CellFormula { v, .. }) => SortKey::of_formula(v),
            Some(Cell::ArrayFormula(array)) => SortKey::of_formula(&array.v),
            Some(Cell::SpillCell(spill)) => match &spill.v {
                SpillValue::Number(number) => SortKey::Number(*number),
                SpillValue::Text(text) => SortKey::text(text),
                SpillValue::Boolean(on) => SortKey::Bool(*on),
                SpillValue::Error(_) => SortKey::Error,
            },
        }
    }

    fn of_formula(value: &FormulaValue) -> SortKey {
        match value {
            FormulaValue::Number(number) => SortKey::Number(*number),
            FormulaValue::Text(text) => SortKey::text(text),
            FormulaValue::Boolean(on) => SortKey::Bool(*on),
            FormulaValue::Error(_) | FormulaValue::Unevaluated => SortKey::Error,
            FormulaValue::Cached(kept) | FormulaValue::Circular(kept) => match &**kept {
                CachedValue::Number(number) => SortKey::Number(*number),
                CachedValue::Text(text) => SortKey::text(text),
                CachedValue::Boolean(on) => SortKey::Bool(*on),
                CachedValue::Error(_) => SortKey::Error,
            },
        }
    }

    fn text(text: &str) -> SortKey {
        SortKey::Text(text.to_lowercase())
    }

    fn rank(&self) -> u8 {
        match self {
            SortKey::Number(_) => 0,
            SortKey::Text(_) => 1,
            SortKey::Bool(_) => 2,
            SortKey::Error => 3,
            SortKey::Blank => 4,
        }
    }

    pub(crate) fn compare(a: &SortKey, b: &SortKey, descending: bool) -> Ordering {
        match (a, b) {
            (SortKey::Blank, SortKey::Blank) => return Ordering::Equal,
            (SortKey::Blank, _) => return Ordering::Greater,
            (_, SortKey::Blank) => return Ordering::Less,
            _ => {}
        }
        let ascending = match (a, b) {
            (SortKey::Number(x), SortKey::Number(y)) => x.total_cmp(y),
            (SortKey::Text(x), SortKey::Text(y)) => x.cmp(y),
            (SortKey::Bool(x), SortKey::Bool(y)) => x.cmp(y),
            _ => a.rank().cmp(&b.rank()),
        };
        if descending {
            ascending.reverse()
        } else {
            ascending
        }
    }
}

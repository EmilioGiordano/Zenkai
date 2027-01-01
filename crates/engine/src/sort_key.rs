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
            Some(Cell::NumberCell { v, .. }) => SortKey::number(*v),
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
                SpillValue::Number(number) => SortKey::number(*number),
                SpillValue::Text(text) => SortKey::text(text),
                SpillValue::Boolean(on) => SortKey::Bool(*on),
                SpillValue::Error(_) => SortKey::Error,
            },
        }
    }

    fn of_formula(value: &FormulaValue) -> SortKey {
        match value {
            FormulaValue::Number(number) => SortKey::number(*number),
            FormulaValue::Text(text) => SortKey::text(text),
            FormulaValue::Boolean(on) => SortKey::Bool(*on),
            FormulaValue::Error(_) | FormulaValue::Unevaluated => SortKey::Error,
            FormulaValue::Cached(kept) | FormulaValue::Circular(kept) => match &**kept {
                CachedValue::Number(number) => SortKey::number(*number),
                CachedValue::Text(text) => SortKey::text(text),
                CachedValue::Boolean(on) => SortKey::Bool(*on),
                CachedValue::Error(_) => SortKey::Error,
            },
        }
    }

    // To Excel they are one number, so their rows keep their order.
    fn number(number: f64) -> SortKey {
        SortKey::Number(if number == 0.0 { 0.0 } else { number })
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

#[cfg(test)]
mod tests {
    use ironcalc::base::expressions::token::Error;
    use ironcalc::base::types::{ArrayFormulaCell, ArrayKind, SpillCellValue};

    use super::*;

    fn formula(v: FormulaValue) -> Cell {
        Cell::CellFormula { f: 0, s: 0, v }
    }

    fn kept(value: CachedValue) -> Cell {
        formula(FormulaValue::Cached(Box::new(value)))
    }

    fn spilled(v: SpillValue) -> Cell {
        Cell::SpillCell(Box::new(SpillCellValue { s: 0, a: (1, 1), v }))
    }

    fn shown(cell: Option<&Cell>) -> String {
        match SortKey::of(cell, &["Pear".to_string()]) {
            SortKey::Number(number) => format!("{number:?}"),
            SortKey::Text(text) => format!("text {text}"),
            SortKey::Bool(on) => on.to_string(),
            SortKey::Error => "error".to_string(),
            SortKey::Blank => "blank".to_string(),
        }
    }

    #[test]
    fn a_key_is_what_the_cell_stores() {
        let array = Cell::ArrayFormula(Box::new(ArrayFormulaCell {
            f: 0,
            s: 0,
            r: (1, 2),
            kind: ArrayKind::Dynamic,
            v: FormulaValue::Number(4.0),
        }));
        for (cell, key) in [
            (Cell::EmptyCell { s: 3 }, "blank"),
            (Cell::NumberCell { v: 1.5, s: 0 }, "1.5"),
            (Cell::NumberCell { v: -0.0, s: 0 }, "0.0"),
            (Cell::BooleanCell { v: true, s: 0 }, "true"),
            (Cell::SharedString { si: 0, s: 0 }, "text pear"),
            (
                Cell::ErrorCell {
                    ei: Error::NA,
                    s: 0,
                },
                "error",
            ),
            (formula(FormulaValue::Number(-0.0)), "0.0"),
            (formula(FormulaValue::Text("Fig".to_string())), "text fig"),
            (formula(FormulaValue::Text(String::new())), "text "),
            (formula(FormulaValue::Boolean(false)), "false"),
            (kept(CachedValue::Number(2.0)), "2.0"),
            (kept(CachedValue::Text("Kiwi".to_string())), "text kiwi"),
            (kept(CachedValue::Boolean(true)), "true"),
            (array, "4.0"),
            (spilled(SpillValue::Number(3.0)), "3.0"),
            (spilled(SpillValue::Text("Lime".to_string())), "text lime"),
            (spilled(SpillValue::Boolean(true)), "true"),
            (spilled(SpillValue::Error(Error::DIV)), "error"),
        ] {
            assert_eq!(shown(Some(&cell)), key, "{cell:?}");
        }
        assert_eq!(shown(None), "blank");
    }

    #[test]
    fn minus_zero_and_zero_tie_either_way() {
        let (minus, zero) = (SortKey::number(-0.0), SortKey::number(0.0));
        for descending in [false, true] {
            assert_eq!(SortKey::compare(&minus, &zero, descending), Ordering::Equal);
            assert_eq!(SortKey::compare(&zero, &minus, descending), Ordering::Equal);
        }
    }
}

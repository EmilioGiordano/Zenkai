//! What a data table needs to be read. Nothing calculates its cells again, so a file where a save
//! would not give back every one of them is not read.

use ironcalc_base::{
    cell_store::CellStore, expressions::token::get_error_by_english_name, types::Cell,
};

use crate::export::excel_code;

/// Whether a save writes back the value of a cell of a data table, of type `cell_type` and with
/// the value metadata index `vm`.
pub fn keeps_data_table_value(cell_type: &str, value: Option<&str>, vm: Option<&str>) -> bool {
    let Some(value) = value.filter(|_| vm.is_none()) else {
        return false;
    };
    match cell_type {
        "n" => value.parse::<f64>().is_ok_and(f64::is_finite),
        "b" => matches!(value, "0" | "1"),
        "str" => true,
        "e" => {
            get_error_by_english_name(value).is_some_and(|error| excel_code(&error) == Some(value))
        }
        _ => false,
    }
}

/// Whether `cells` has the data table of `size` whose first cell is (`row`, `column`) with all
/// its cells.
pub fn has_whole_data_table(
    cells: &CellStore,
    row: i32,
    column: i32,
    (width, height): (i32, i32),
) -> bool {
    let first = (row, column);
    let is_first = |cell: &Cell| cell.data_table().is_some();
    let is_of_table = |cell: &Cell| cell.spill_anchor() == Some(first);
    (row..row + height).all(|r| {
        (column..column + width).all(|c| {
            let cell = cells.get(r, c);
            if (r, c) == first {
                cell.is_some_and(is_first)
            } else {
                cell.is_some_and(is_of_table)
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_values_a_save_gives_back_are_kept() {
        for (cell_type, value) in [
            ("n", "14"),
            ("n", "-1.5E-7"),
            ("b", "0"),
            ("b", "1"),
            ("str", ""),
            ("str", "a b"),
            ("e", "#N/A"),
            ("e", "#DIV/0!"),
        ] {
            assert!(
                keeps_data_table_value(cell_type, Some(value), None),
                "{cell_type} {value}"
            );
            assert!(!keeps_data_table_value(cell_type, Some(value), Some("1")));
            assert!(!keeps_data_table_value(cell_type, None, None));
        }
        for (cell_type, value) in [
            ("n", ""),
            ("n", "one"),
            ("n", "inf"),
            ("n", "NaN"),
            ("b", "true"),
            ("b", ""),
            ("e", "#CALC!"),
            ("e", "#SPILL!"),
            ("e", "#CIRC!"),
            ("e", "#GETTING_DATA"),
            ("e", "n/a"),
            ("s", "0"),
            ("d", "2026-01-01"),
            ("inlineStr", "x"),
            ("empty", ""),
        ] {
            assert!(
                !keeps_data_table_value(cell_type, Some(value), None),
                "{cell_type} {value}"
            );
        }
    }
}

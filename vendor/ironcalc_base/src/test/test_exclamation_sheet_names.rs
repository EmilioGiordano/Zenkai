#![allow(clippy::unwrap_used)]

use crate::cell::CellValue;
use crate::expressions::types::CellReferenceIndex;
use crate::test::util::new_empty_model;

#[test]
fn a_reference_splits_at_the_last_exclamation_mark() {
    let mut model = new_empty_model();
    for name in ["hey!", "!", "a!B2", "a'!b", "¡Año!"] {
        model.rename_sheet("Sheet1", name).unwrap();
        model._set(&format!("{name}!C4"), "7");
        assert_eq!(
            model.parse_reference(&format!("{name}!C4")),
            Some(CellReferenceIndex {
                sheet: 0,
                row: 4,
                column: 3
            }),
            "{name}"
        );
        assert_eq!(
            model.get_cell_value_by_ref(&format!("{name}!C4")),
            Ok(CellValue::Number(7.0)),
            "{name}"
        );
        for wrong in ["", "!", "C4", "!C", "!4", "!C4!"] {
            assert_eq!(model.parse_reference(&format!("{name}{wrong}")), None);
        }
        model.rename_sheet(name, "Sheet1").unwrap();
    }
}

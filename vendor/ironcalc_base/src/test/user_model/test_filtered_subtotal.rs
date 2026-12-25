#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;
use crate::types::{AutoFilter, FilterColumn, FilterCriteria};
use crate::UserModel;

fn filter_on_column_a(filtered_rows: Vec<i32>) -> AutoFilter {
    AutoFilter {
        first_row: 1,
        first_column: 1,
        last_row: 10,
        last_column: 1,
        columns: vec![FilterColumn {
            column: 0,
            criteria: FilterCriteria::Values {
                values: vec!["2".to_string()],
                blank: false,
            },
            hidden_button: false,
            show_button: true,
        }],
        filtered_rows,
        kept_rows: Vec::new(),
        sort_state: None,
        extensions: String::new(),
    }
}

// Excel's SUBTOTAL 1 to 11 count rows hidden by hand but never rows a filter hides.
#[test]
fn subtotal_skips_filtered_rows_but_counts_hidden_ones() {
    let mut model = UserModel::from_model(new_empty_model());
    for row in 2..=6 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
    }
    model.set_user_input(0, 8, 1, "=SUBTOTAL(9,A2:A6)").unwrap();
    model
        .set_user_input(0, 9, 1, "=SUBTOTAL(109,A2:A6)")
        .unwrap();
    model
        .set_scattered_rows_hidden(0, &[(3, true), (5, true)])
        .unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 8, 1).unwrap(), "20");
    assert_eq!(model.get_formatted_cell_value(0, 9, 1).unwrap(), "12");
    model
        .set_auto_filter(0, Some(filter_on_column_a(vec![5])))
        .unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 8, 1).unwrap(), "15");
    assert_eq!(model.get_formatted_cell_value(0, 9, 1).unwrap(), "12");
    model.undo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 8, 1).unwrap(), "20");
}

// Excel's SUBTOTAL 101 to 111 are 1 to 11 without the rows hidden by hand.
#[test]
fn every_subtotal_past_a_hundred_leaves_out_the_rows_hidden_by_hand() {
    let mut model = UserModel::from_model(new_empty_model());
    for row in 2..=6 {
        model
            .set_user_input(0, row, 1, &(row * row).to_string())
            .unwrap();
    }
    for function in 1..=11 {
        for (column, formula) in [
            (2, format!("=SUBTOTAL({function},A2:A6)")),
            (3, format!("=SUBTOTAL({},A2:A6)", 100 + function)),
            (4, format!("=SUBTOTAL({function},A3:A5)")),
        ] {
            model
                .set_user_input(0, 10 + function, column, &formula)
                .unwrap();
        }
    }
    let results = |model: &UserModel, column: i32| -> Vec<String> {
        (11..=21)
            .map(|row| model.get_formatted_cell_value(0, row, column).unwrap())
            .collect()
    };
    let of_every_row = results(&model, 2);
    assert_eq!(results(&model, 3), of_every_row);

    model
        .set_scattered_rows_hidden(0, &[(2, true), (6, true)])
        .unwrap();
    assert_eq!(results(&model, 2), of_every_row);
    assert_eq!(results(&model, 3), results(&model, 4));

    model.undo().unwrap();
    assert_eq!(results(&model, 3), of_every_row);
}

#[test]
fn the_variances_past_a_hundred_are_of_the_rows_in_view() {
    let mut model = UserModel::from_model(new_empty_model());
    for row in 2..=6 {
        model.set_user_input(0, row, 1, &row.to_string()).unwrap();
    }
    model
        .set_scattered_rows_hidden(0, &[(3, true), (5, true)])
        .unwrap();
    for (row, formula, expected) in [
        (8, "=SUBTOTAL(10,A2:A6)", "2.5"),
        (9, "=SUBTOTAL(11,A2:A6)", "2"),
        (10, "=SUBTOTAL(110,A2:A6)", "4"),
        (11, "=ROUND(SUBTOTAL(111,A2:A6),4)", "2.6667"),
    ] {
        model.set_user_input(0, row, 1, formula).unwrap();
        let shown = model.get_formatted_cell_value(0, row, 1).unwrap();
        assert_eq!(shown, expected, "{formula}");
    }
}

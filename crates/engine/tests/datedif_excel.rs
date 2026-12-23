// Spec: DATEDIF gives what Excel gives. values.tsv holds results computed by Excel 16.0 build 14334
// for month ends, leap days, same days and the years 1900, 2100 and 9900.
#![allow(clippy::unwrap_used)]

use ironcalc::base::UserModel;

const VALUES: &str = include_str!("datedif_excel/values.tsv");

#[test]
fn datedif_gives_the_values_excel_computes() {
    let mut model = UserModel::new_empty("dates", "en", "UTC", "en").unwrap();
    let rows: Vec<Vec<&str>> = VALUES
        .lines()
        .skip(1)
        .map(|line| line.split('\t').collect())
        .collect();
    model.pause_evaluation();
    for (row, cells) in (1..).zip(&rows) {
        for (column, unit) in (1..).zip(["yd", "md", "ym"]) {
            let formula = format!("=DATEDIF(DATE({}),DATE({}),\"{unit}\")", cells[0], cells[1]);
            model.set_user_input(0, row, column, &formula).unwrap();
        }
    }
    model.resume_evaluation();
    model.evaluate();

    let mut mismatches = Vec::new();
    for (row, cells) in (1..).zip(&rows) {
        for (column, unit) in (1..).zip(["yd", "md", "ym"]) {
            let shown = model.get_formatted_cell_value(0, row, column).unwrap();
            let excel = cells[column as usize + 1];
            if shown != excel {
                mismatches.push(format!(
                    "{unit} {} to {}: {shown}, Excel {excel}",
                    cells[0], cells[1]
                ));
            }
        }
    }
    assert!(!rows.is_empty());
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

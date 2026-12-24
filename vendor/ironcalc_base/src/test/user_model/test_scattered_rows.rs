#![allow(clippy::unwrap_used)]
#![allow(clippy::panic)]

use std::collections::{HashMap, HashSet};

use crate::cell::CellValue;
use crate::constants::{DEFAULT_ROW_HEIGHT, ROW_HEIGHT_FACTOR};
use crate::functions::subtotal::TABLE_RANGES_READ;
use crate::test::user_model::util::new_empty_user_model;
use crate::types::{AutoFilter, FilterColumn, FilterCriteria, Row, Table, TableStyleInfo};
use crate::worksheet::ENTRIES_READ;
use crate::UserModel;

const ROWS: i32 = 30;

struct Random(u64);

impl Random {
    fn below(&mut self, bound: i32) -> i32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) % bound as u64) as i32
    }

    fn one_in(&mut self, chances: i32) -> bool {
        self.below(chances) == 0
    }
}

// Entries in row order, some rows named twice or three times and some entries bare.
fn random_entries(random: &mut Random) -> Vec<Row> {
    let mut entries = Vec::new();
    for r in 1..=ROWS {
        let repeats = [0, 0, 1, 1, 1, 1, 2, 3][random.below(8) as usize];
        for _ in 0..repeats {
            let has_height = random.one_in(4);
            let custom_format = random.one_in(5);
            entries.push(Row {
                r,
                height: 14.0 + f64::from(random.below(3)),
                has_height,
                custom_format,
                custom_height: has_height && random.one_in(2),
                s: 0,
                hidden: random.one_in(2),
            });
        }
    }
    entries
}

fn entries_of(model: &UserModel) -> Vec<Row> {
    model.get_model().workbook.worksheets[0].rows.clone()
}

// The plain way: every row looked up on its own, with no order relied on.
fn entries_after(before: &[Row], request: &[(i32, bool)]) -> Vec<Row> {
    let wanted: HashMap<i32, bool> = request.iter().copied().collect();
    let first = |row: i32| before.iter().find(|entry| entry.r == row);
    let flipped: HashSet<i32> = wanted
        .iter()
        .filter(|(row, hidden)| first(**row).is_some_and(|entry| entry.hidden) != **hidden)
        .map(|(row, _)| *row)
        .collect();
    let mut after = before.to_vec();
    for &row in &flipped {
        if first(row).is_none() {
            after.push(Row {
                r: row,
                height: DEFAULT_ROW_HEIGHT / ROW_HEIGHT_FACTOR,
                has_height: false,
                custom_format: false,
                custom_height: false,
                s: 0,
                hidden: false,
            });
        }
    }
    after.sort_by_key(|entry| entry.r);
    for entry in &mut after {
        if flipped.contains(&entry.r) {
            entry.hidden = !entry.hidden;
        }
    }
    let entries_of_row = |row: i32| before.iter().filter(|entry| entry.r == row).count();
    after.retain(|entry| {
        !(flipped.contains(&entry.r)
            && !wanted[&entry.r]
            && entry.is_bare()
            && entries_of_row(entry.r) == 1)
    });
    after
}

#[test]
fn scattered_rows_change_as_when_each_is_looked_up_and_undo_and_redo_restore_them() {
    let mut random = Random(460);
    let mut changed = 0;
    for _ in 0..400 {
        let mut model = new_empty_user_model();
        let before = random_entries(&mut random);
        model.model.workbook.worksheet_mut(0).unwrap().rows = before.clone();
        // In any order, some rows asked twice.
        let request: Vec<(i32, bool)> = (0..random.below(40))
            .map(|_| (1 + random.below(ROWS), random.one_in(2)))
            .collect();
        let expected = entries_after(&before, &request);

        model.set_scattered_rows_hidden(0, &request).unwrap();
        assert_eq!(entries_of(&model), expected, "{request:?}");
        let hidden: Vec<i32> = (1..=ROWS)
            .filter(|row| model.get_model().is_row_hidden(0, *row).unwrap())
            .collect();
        let sheet = &model.get_model().workbook.worksheets[0];
        assert_eq!(sheet.hidden_rows(), hidden);
        if !model.can_undo() {
            assert_eq!(expected, before);
            continue;
        }
        changed += 1;
        model.undo().unwrap();
        assert_eq!(entries_of(&model), before, "{request:?}");
        model.redo().unwrap();
        assert_eq!(entries_of(&model), expected, "{request:?}");
    }
    assert!(changed > 300, "{changed}");
}

fn filter_hiding(filtered_rows: Vec<i32>) -> AutoFilter {
    AutoFilter {
        first_row: 1,
        first_column: 1,
        last_row: ROWS,
        last_column: 1,
        columns: vec![FilterColumn {
            column: 0,
            criteria: FilterCriteria::Values {
                values: Vec::new(),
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

fn table_over(reference: &str) -> Table {
    Table {
        name: "Table1".to_string(),
        display_name: "Table1".to_string(),
        sheet_name: "Sheet1".to_string(),
        reference: reference.to_string(),
        totals_row_count: 0,
        header_row_count: 1,
        header_row_dxf_id: None,
        data_dxf_id: None,
        totals_row_dxf_id: None,
        columns: Vec::new(),
        style_info: TableStyleInfo::default(),
        has_filters: true,
    }
}

// SUBTOTAL reads the rows it counts in one walk; here each row is looked up on its own.
#[test]
fn subtotal_counts_the_rows_each_looked_up_on_its_own_would_give() {
    let mut random = Random(482);
    for _ in 0..150 {
        let mut model = new_empty_user_model();
        for row in 1..=ROWS {
            model
                .set_user_input(0, row, 1, &(1 + random.below(1000)).to_string())
                .unwrap();
        }
        let entries = random_entries(&mut random);
        model.model.workbook.worksheet_mut(0).unwrap().rows = entries;
        let hidden = model.get_model().workbook.worksheets[0].hidden_rows();
        let filtered: Vec<i32> = hidden
            .iter()
            .copied()
            .filter(|row| *row > 1 && random.one_in(2))
            .collect();
        let has_filter = random.one_in(2);
        if has_filter {
            model
                .set_auto_filter(0, Some(filter_hiding(filtered.clone())))
                .unwrap();
        }
        // In the order of their names; those over another column hide nothing here.
        let tables: Vec<(bool, i32, i32, bool)> = (0..random.below(4))
            .map(|_| {
                let first = 1 + random.below(ROWS);
                let last = first + random.below(ROWS - first + 1);
                (!random.one_in(4), first, last, !random.one_in(3))
            })
            .collect();
        let named = |(at, (over_values, first, last, has_filters)): (usize, &(bool, _, _, _))| {
            let column = if *over_values { "A" } else { "B" };
            let table = Table {
                name: format!("Table{at}"),
                has_filters: *has_filters,
                ..table_over(&format!("{column}{first}:B{last}"))
            };
            (table.name.clone(), table)
        };
        model.set_parser_tables(tables.iter().enumerate().map(named).collect());
        let first = 1 + random.below(ROWS);
        let last = first + random.below(ROWS - first + 1);
        for (function, column) in [(9, 3), (109, 4), (2, 5), (102, 6), (3, 7), (103, 8)] {
            model
                .set_user_input(
                    0,
                    1,
                    column,
                    &format!("=SUBTOTAL({function},A{first}:A{last})"),
                )
                .unwrap();
            let counted = (first..=last).filter(|row| {
                let is_hidden = hidden.contains(row);
                let in_table = tables
                    .iter()
                    .find(|(over_values, top, end, _)| *over_values && (top..=end).contains(&row))
                    .is_some_and(|(_, _, _, has_filters)| *has_filters);
                let is_filtered = is_hidden && (in_table || has_filter && filtered.contains(row));
                !(is_filtered || function > 100 && is_hidden)
            });
            let expected: f64 = if function % 100 == 9 {
                counted
                    .map(|row| {
                        let text = model.get_formatted_cell_value(0, row, 1).unwrap();
                        text.parse::<f64>().unwrap()
                    })
                    // An empty `sum()` is -0.0, and SUBTOTAL of no rows is 0.
                    .fold(0.0, |sum, value| sum + value)
            } else {
                counted.count() as f64
            };
            assert_eq!(
                model.get_formatted_cell_value(0, 1, column).unwrap(),
                expected.to_string(),
                "SUBTOTAL({function},A{first}:A{last}) hidden {hidden:?} filtered {filtered:?}"
            );
        }
    }
}

// A table that moves is handed to the parser at its new range. The table of the file stays.
#[test]
fn subtotal_follows_the_filtered_tables_of_the_parser() {
    let mut model = new_empty_user_model();
    for (row, value) in [(2, "1"), (3, "2"), (4, "4")] {
        model.set_user_input(0, row, 1, value).unwrap();
    }
    model.set_rows_hidden(0, 3, 3, true).unwrap();
    model.set_user_input(0, 1, 2, "=SUBTOTAL(9,A2:A4)").unwrap();
    model.set_user_input(0, 1, 3, "=B1*2").unwrap();
    let shown = |model: &UserModel| {
        [2, 3].map(|column| model.get_formatted_cell_value(0, 1, column).unwrap())
    };
    assert_eq!(shown(&model), ["7", "14"]);

    let one = |table: Table| HashMap::from([(table.name.clone(), table)]);
    let renamed = |name: &str| Table {
        sheet_name: name.to_string(),
        ..table_over("A1:A4")
    };
    let unfiltered = Table {
        has_filters: false,
        ..table_over("A1:A4")
    };
    let evaluations = model.get_model().full_evaluations();
    for elsewhere in [
        one(table_over("A4:A9")),
        one(unfiltered),
        one(renamed("")),
        HashMap::new(),
    ] {
        model.set_parser_tables(one(table_over("A1:A4")));
        assert_eq!(shown(&model), ["5", "10"]);
        model.set_parser_tables(elsewhere.clone());
        assert_eq!(shown(&model), ["7", "14"], "{elsewhere:?}");
    }
    assert_eq!(model.get_model().full_evaluations(), evaluations);

    model.pause_evaluation();
    model.set_parser_tables(one(table_over("A1:A4")));
    assert_eq!(shown(&model), ["7", "14"]);
    model.resume_evaluation();
    model.evaluate();
    assert_eq!(shown(&model), ["5", "10"]);
}

// Excel lets no table overlap another, but a file can say so.
#[test]
fn the_first_table_by_name_decides_for_a_row_in_several() {
    let mut model = new_empty_user_model();
    for (row, value) in [(2, "1"), (3, "2"), (4, "4"), (5, "8")] {
        model.set_user_input(0, row, 1, value).unwrap();
    }
    model.set_rows_hidden(0, 3, 5, true).unwrap();
    model.set_user_input(0, 1, 2, "=SUBTOTAL(9,A2:A5)").unwrap();
    model
        .set_user_input(0, 1, 3, "=SUBTOTAL(109,A2:A5)")
        .unwrap();
    // Each map has an order of its own.
    for _ in 0..30 {
        let unfiltered = Table {
            has_filters: false,
            ..table_over("A1:A4")
        };
        let filtered = table_over("A3:A5");
        model.set_parser_tables(HashMap::from([
            ("First".to_string(), unfiltered),
            ("Second".to_string(), filtered),
        ]));
        model.evaluate();
        assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "7");
        assert_eq!(model.get_formatted_cell_value(0, 1, 3).unwrap(), "1");
        model.set_parser_tables(HashMap::new());
    }
}

#[test]
fn subtotal_reads_the_tables_once_for_all_the_rows_they_hide() {
    const HIDDEN: i32 = 500;
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, HIDDEN + 2, 1, "2").unwrap();
    model.set_rows_hidden(0, 2, HIDDEN + 1, true).unwrap();
    let last = HIDDEN + 2;
    let tables = ["A", "D"].map(|column| {
        let table = table_over(&format!("{column}1:{column}{last}"));
        (column.to_string(), table)
    });
    model.set_parser_tables(HashMap::from(tables));
    for (column, function, most) in [(2, 109, 0), (3, 9, 10)] {
        TABLE_RANGES_READ.with(|read| read.set(0));
        model
            .set_user_input(0, 1, column, &format!("=SUBTOTAL({function},A1:A{last})"))
            .unwrap();
        let read = TABLE_RANGES_READ.with(|read| read.get());
        assert_eq!(model.get_formatted_cell_value(0, 1, column).unwrap(), "3");
        assert!(read <= most, "SUBTOTAL({function}) read {read} ranges");
    }
}

#[test]
fn subtotal_of_hidden_rows_only_is_zero_without_a_sign() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 3, 1, "7").unwrap();
    model.set_rows_hidden(0, 3, 3, true).unwrap();
    model
        .set_user_input(0, 1, 2, "=SUBTOTAL(109,A3:A3)")
        .unwrap();
    let value = model.get_model().get_cell_value_by_index(0, 1, 2);
    let Ok(CellValue::Number(value)) = value else {
        panic!("{value:?}");
    };
    assert_eq!(value.to_bits(), 0.0_f64.to_bits());
}

// A file can name one row in a million entries, and a sheet can hold thousands of SUBTOTAL.
#[test]
fn subtotal_jumps_over_the_repeated_entries_of_a_row() {
    const REPEATS: usize = 100_000;
    let mut model = new_empty_user_model();
    for row in 1..=4 {
        model
            .set_user_input(0, row, 1, &(10 * row).to_string())
            .unwrap();
    }
    let entry = |r: i32, hidden: bool| Row {
        r,
        height: 15.0,
        has_height: true,
        custom_format: false,
        custom_height: false,
        s: 0,
        hidden,
    };
    // Rows 2 and 4 are hidden by their first entry; the repeats say the opposite.
    let mut entries = vec![entry(1, false), entry(2, true)];
    entries.extend((0..REPEATS).map(|_| entry(2, false)));
    entries.push(entry(3, false));
    entries.extend((0..REPEATS).map(|_| entry(3, true)));
    entries.push(entry(4, true));
    model.model.workbook.worksheet_mut(0).unwrap().rows = entries;

    ENTRIES_READ.with(|read| read.set(0));
    model
        .set_user_input(0, 1, 3, "=SUBTOTAL(109,A1:A4)")
        .unwrap();
    model
        .set_user_input(0, 1, 4, "=SUBTOTAL(102,A1:A4)")
        .unwrap();
    model
        .set_user_input(0, 1, 5, "=SUBTOTAL(103,A1:A4)")
        .unwrap();
    let read = ENTRIES_READ.with(|read| read.get());
    assert_eq!(model.get_formatted_cell_value(0, 1, 3).unwrap(), "40");
    assert_eq!(model.get_formatted_cell_value(0, 1, 4).unwrap(), "2");
    assert_eq!(model.get_formatted_cell_value(0, 1, 5).unwrap(), "2");
    // Each formula reads about 70 entries, and none may be evaluated more than a few times.
    assert!((1..REPEATS / 100).contains(&read), "{read}");
}

// The rows of a step decoded from bytes can come in any order.
#[test]
fn entries_listed_out_of_order_are_flipped_and_removed_once() {
    let mut model = new_empty_user_model();
    let sheet = model.model.workbook.worksheet_mut(0).unwrap();
    sheet.add_default_rows(&[2, 4, 6, 8]);
    sheet.flip_rows_hidden(&[8, 2, 2, 5]);
    assert_eq!(sheet.hidden_rows(), [2, 8]);
    sheet.remove_row_entries(&[6, 2]);
    let left: Vec<i32> = sheet.rows.iter().map(|entry| entry.r).collect();
    assert_eq!(left, [4, 8]);
}

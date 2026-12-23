#![allow(clippy::unwrap_used)]

use crate::constants::LAST_COLUMN;
use crate::expressions::types::Area;
use crate::types::Row;
use crate::user_model::history::RowChange;
use crate::{BorderArea, UserModel};

// Rows 0 to 13 can hold entries; 0 is outside the sheet, as a damaged file can have it.
const HIGHEST_ROW: i32 = 13;
// Inserted rows push entries past the highest row they start at.
const LAST_CHECKED_ROW: i32 = 60;
// A column with no cells and no column entry, so a cell there takes its row's style.
const EMPTY_COLUMN: i32 = 50;
// Ranges of rows are checked from every row to this many rows past it.
const RANGE_SPAN: i32 = 3;

struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound) as i32
    }

    fn flag(&mut self) -> bool {
        self.below(2) == 1
    }

    fn row(&mut self) -> i32 {
        1 + self.below(12)
    }
}

// What IronCalc read before the entries were kept in order: the first entry naming the row.
fn scanned(rows: &[Row], row: i32) -> Option<&Row> {
    rows.iter().find(|entry| entry.r == row)
}

fn rows_of<'a>(model: &'a UserModel) -> &'a [Row] {
    &model.get_model().workbook.worksheet(0).unwrap().rows
}

fn has_duplicates(rows: &[Row]) -> bool {
    rows.windows(2).any(|pair| pair[0].r == pair[1].r)
}

// A model with two cell styles besides the default, returned with their indices.
fn styled_model() -> (UserModel<'static>, [i32; 3]) {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    for (row, path) in [(1, "font.b"), (2, "font.i")] {
        let area = Area {
            sheet: 0,
            row,
            column: 1,
            width: 1,
            height: 1,
        };
        model.update_range_style(&area, path, "true").unwrap();
    }
    let style = |row| model.get_model().get_cell_style_index(0, row, 1).unwrap();
    let styles = [0, style(1), style(2)];
    (model, styles)
}

fn random_entries(random: &mut Random, styles: &[i32; 3]) -> Vec<Row> {
    (0..random.below(16))
        .map(|_| Row {
            r: random.below(HIGHEST_ROW as u64 + 1),
            height: [10.0, 14.5, 16.0, 20.0, 30.0][random.below(5) as usize],
            has_height: random.flag(),
            custom_format: random.flag(),
            custom_height: random.flag(),
            s: styles[random.below(3) as usize],
            hidden: random.flag(),
        })
        .collect()
}

// The entries as a file or a dump can list them, read the way those are.
fn loaded(rows: Vec<Row>) -> UserModel<'static> {
    let (mut model, _) = styled_model();
    model.model.workbook.worksheet_mut(0).unwrap().rows = rows;
    UserModel::from_bytes(&model.to_bytes(), "en").unwrap()
}

fn assert_lookups_match_a_scan(model: &UserModel, scan_over: &[Row], context: &str) {
    let rows = rows_of(model);
    assert!(
        rows.windows(2).all(|pair| pair[0].r <= pair[1].r),
        "{context}: {rows:?}"
    );
    let worksheet = model.get_model().workbook.worksheet(0).unwrap();
    for row in -1..=LAST_CHECKED_ROW {
        let expected = scanned(scan_over, row);
        assert_eq!(worksheet.row_entry(row), expected, "{context}: row {row}");
        assert_eq!(
            worksheet.row_entries_in(row, row).first(),
            expected,
            "{context}: row {row}"
        );
        let mut in_range: Vec<&Row> = scan_over
            .iter()
            .filter(|entry| (row..=row + RANGE_SPAN).contains(&entry.r))
            .collect();
        in_range.sort_by_key(|entry| entry.r);
        assert_eq!(
            worksheet
                .row_entries_in(row, row + RANGE_SPAN)
                .iter()
                .collect::<Vec<_>>(),
            in_range,
            "{context}: rows {row} to {}",
            row + RANGE_SPAN
        );
        assert!(
            worksheet.row_entries_in(row + RANGE_SPAN, row).is_empty(),
            "{context}: rows {} to {row}",
            row + RANGE_SPAN
        );
        if row < 1 {
            continue;
        }
        let height = match expected {
            Some(entry) if entry.hidden => 0.0,
            Some(entry) => entry.height * crate::constants::ROW_HEIGHT_FACTOR,
            None => crate::constants::DEFAULT_ROW_HEIGHT,
        };
        let style = expected
            .filter(|entry| entry.custom_format)
            .map_or(0, |entry| entry.s);
        let model = model.get_model();
        assert_eq!(
            model.get_row_height(0, row),
            Ok(height),
            "{context}: row {row}"
        );
        assert_eq!(
            model.is_row_hidden(0, row),
            Ok(expected.is_some_and(|entry| entry.hidden)),
            "{context}: row {row}"
        );
        assert_eq!(
            model.get_cell_style_index(0, row, EMPTY_COLUMN),
            Ok(style),
            "{context}: row {row}"
        );
    }
}

#[test]
fn entries_read_in_any_order_are_found_as_the_first_that_names_each_row() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let (_, styles) = styled_model();
    for run in 0..300 {
        let read = random_entries(&mut random, &styles);
        let model = loaded(read.clone());
        assert_lookups_match_a_scan(&model, &read, &format!("run {run}"));
        let mut kept = rows_of(&model).to_vec();
        let mut given = read.clone();
        let key = |entry: &Row| {
            (
                entry.r,
                entry.height.to_bits(),
                entry.custom_format,
                entry.custom_height,
                entry.s,
                entry.hidden,
            )
        };
        kept.sort_by_key(key);
        given.sort_by_key(key);
        assert_eq!(kept, given, "run {run}: an entry was lost or made up");
    }
}

// The deleted sheet a step keeps is not sorted when the step is read back from bytes.
#[test]
fn undoing_a_sheet_deletion_read_from_bytes_puts_its_entries_in_order() {
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    let (_, styles) = styled_model();
    let mut unsorted_runs = 0;
    for run in 0..60 {
        let read = random_entries(&mut random, &styles);
        if read.windows(2).any(|pair| pair[0].r > pair[1].r) {
            unsorted_runs += 1;
        }
        let (mut model, _) = styled_model();
        model.model.workbook.worksheet_mut(0).unwrap().rows = read.clone();
        model.new_sheet().unwrap();
        model.delete_sheet(0).unwrap();
        let bytes = model.to_bytes_with_history().unwrap();
        let mut restored = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
        restored.undo().unwrap();
        assert_lookups_match_a_scan(&restored, &read, &format!("run {run}"));
    }
    assert!(unsorted_runs > 0);
}

// A file can repeat a row's entry any number of times; the lookups find the first without
// walking the others, and the edits change only that one.
#[test]
fn a_row_named_by_many_entries_is_read_and_edited_through_the_first() {
    const REPEATS: usize = 20_000;
    let entry = |r: i32, height: f64| Row {
        r,
        height,
        has_height: true,
        custom_format: false,
        custom_height: true,
        s: 0,
        hidden: false,
    };
    let mut read = vec![entry(4, 10.0)];
    read.extend((0..REPEATS).map(|i| entry(5, 11.0 + i as f64)));
    read.push(entry(6, 12.0));
    let mut model = loaded(read.clone());
    assert_eq!(rows_of(&model), read);
    let worksheet = model.get_model().workbook.worksheet(0).unwrap();
    assert_eq!(worksheet.row_entries(5), 1..1 + REPEATS);
    assert_eq!(worksheet.row_entry_position(5), Some(1));
    assert_eq!(worksheet.row_entry(5), Some(&read[1]));
    assert_eq!(worksheet.row_entry(4), Some(&read[0]));
    assert_eq!(worksheet.row_entry(6), read.last());
    assert_eq!(worksheet.row_entries_in(5, 5).len(), REPEATS);
    assert_eq!(
        model.get_model().get_row_height(0, 5),
        Ok(11.0 * crate::constants::ROW_HEIGHT_FACTOR)
    );

    model.set_rows_hidden_in_bulk(0, 5, 5, true).unwrap();
    assert_eq!(model.get_model().is_row_hidden(0, 5), Ok(true));
    let rows = rows_of(&model);
    assert!(rows[1].hidden);
    assert!(rows[2..=REPEATS].iter().all(|entry| !entry.hidden));
    model.undo().unwrap();
    assert_eq!(rows_of(&model), read);

    model.set_row_heights(0, &[(5, 50.0)]).unwrap();
    assert_eq!(model.get_model().get_row_height(0, 5), Ok(50.0));
    assert_eq!(rows_of(&model)[2..], read[2..]);
    model.undo().unwrap();
    assert_eq!(rows_of(&model), read);

    let worksheet = model.model.workbook.worksheet_mut(0).unwrap();
    worksheet.set_row_style(5, 1).unwrap();
    assert!(worksheet.rows[1].custom_format);
    assert!(worksheet.rows[2..=REPEATS]
        .iter()
        .all(|entry| !entry.custom_format));
}

// A step decoded from bytes is not checked to give each row an entry that names it.
#[test]
fn a_change_whose_entry_names_another_row_keeps_the_entries_in_order() {
    let entry = |r: i32| Row {
        r,
        height: 10.0,
        has_height: true,
        custom_format: false,
        custom_height: true,
        s: 0,
        hidden: false,
    };
    let mut model = loaded(vec![entry(2), entry(4), entry(6)]);
    let worksheet = model.model.workbook.worksheet_mut(0).unwrap();
    let changes = [RowChange {
        row: 2,
        old: Some(entry(2)),
        new: Some(entry(9)),
    }];
    worksheet.apply_row_changes(&changes, false);
    assert_eq!(worksheet.rows, vec![entry(4), entry(6), entry(9)]);
    worksheet.apply_row_changes(&changes, true);
    assert_eq!(worksheet.rows, vec![entry(2), entry(4), entry(6), entry(9)]);
    let changes = [RowChange {
        row: 6,
        old: Some(entry(6)),
        new: Some(entry(4)),
    }];
    worksheet.apply_row_changes(&changes, false);
    assert_eq!(worksheet.rows, vec![entry(2), entry(4), entry(4), entry(9)]);
    assert_eq!(worksheet.row_entry(6), None);
}

fn whole_rows(first: i32, last: i32) -> Area {
    Area {
        sheet: 0,
        row: first,
        column: 1,
        width: LAST_COLUMN,
        height: last - first + 1,
    }
}

fn thin_border() -> BorderArea {
    serde_json::from_str(r##"{"item": {"style": "thin", "color": "#000000"}, "type": "All"}"##)
        .unwrap()
}

#[test]
fn undoing_a_row_format_leaves_a_style_the_file_does_not_apply_unapplied() {
    let (_, styles) = styled_model();
    let entry = Row {
        r: 5,
        height: 20.0,
        has_height: true,
        custom_format: false,
        custom_height: true,
        s: styles[2],
        hidden: true,
    };
    let area = whole_rows(5, 5);
    let edits: [&dyn Fn(&mut UserModel) -> Result<(), String>; 3] = [
        &|model| model.update_range_style(&area, "font.b", "true"),
        &|model| model.set_area_with_border(&area, &thin_border()),
        &|model| model.range_clear_formatting(&area),
    ];
    for edit in edits {
        let mut model = loaded(vec![entry.clone()]);
        edit(&mut model).unwrap();
        let after = rows_of(&model).to_vec();
        assert_ne!(after, [entry.clone()]);
        model.undo().unwrap();
        assert_eq!(rows_of(&model), [entry.clone()]);
        model.redo().unwrap();
        assert_eq!(rows_of(&model), after);
    }
}

#[test]
fn undoing_a_row_style_or_border_takes_back_the_entry_it_made() {
    let row = whole_rows(5, 5);
    let border = thin_border();
    let style_row = |model: &mut UserModel| model.update_range_style(&row, "font.b", "true");
    let border_row = |model: &mut UserModel| model.set_area_with_border(&row, &border);
    let edits: [&dyn Fn(&mut UserModel) -> Result<(), String>; 2] = [&style_row, &border_row];
    for edit in edits {
        let mut model = loaded(Vec::new());
        model.set_rows_hidden_in_bulk(0, 5, 5, true).unwrap();
        model.set_rows_hidden_in_bulk(0, 5, 5, false).unwrap();
        edit(&mut model).unwrap();
        let styled = rows_of(&model).to_vec();
        assert!(styled.iter().any(|entry| entry.r == 5));
        for _ in 0..3 {
            model.undo().unwrap();
        }
        assert_eq!(rows_of(&model), []);
        for _ in 0..3 {
            model.redo().unwrap();
        }
        assert_eq!(rows_of(&model), styled);
    }
}

// Undoing is checked exactly for the edits that restore their entries exactly on a sheet
// without repeated entries, and that made a step; IronCalc's per-row hiding leaves an entry
// behind.
#[test]
fn every_edit_keeps_entries_in_order_and_found_as_a_scan_finds_them() {
    let mut random = Random(0xD1B5_4A32_D192_ED03);
    let (_, styles) = styled_model();
    let border = thin_border();
    for run in 0..40 {
        let mut model = loaded(random_entries(&mut random, &styles));
        for step in 0..150 {
            let before = rows_of(&model).to_vec();
            let depth = model.undo_depth();
            let (a, b) = (random.row(), random.row());
            let (first, last) = (a.min(b), a.max(b));
            let kind = random.below(14);
            let exact_undo = match kind {
                0 => {
                    let height = [20.0, 40.0][random.below(2) as usize];
                    model.set_rows_height(0, first, last, height).unwrap();
                    true
                }
                1 => {
                    model.set_row_heights(0, &[(a, 50.0), (b, 60.0)]).unwrap();
                    true
                }
                2 => {
                    model
                        .set_rows_hidden(0, first, last, random.flag())
                        .unwrap();
                    false
                }
                3 => {
                    let hidden = random.flag();
                    model
                        .set_rows_hidden_in_bulk(0, first, last, hidden)
                        .unwrap();
                    true
                }
                4 => {
                    let rows = [(a, random.flag()), (b, random.flag())];
                    model.set_scattered_rows_hidden(0, &rows).unwrap();
                    true
                }
                5 => {
                    model.insert_rows(0, a, 1 + random.below(3)).unwrap();
                    true
                }
                6 => {
                    model.delete_rows(0, a, 1 + random.below(3)).unwrap();
                    true
                }
                7 => {
                    let row = 6 + random.below(5);
                    let delta = [-2, -1, 1, 2][random.below(4) as usize];
                    model.move_rows_action(0, row, 1, delta).unwrap();
                    true
                }
                8 => {
                    let area = whole_rows(first, last);
                    let path = ["font.b", "font.i"][random.below(2) as usize];
                    model.update_range_style(&area, path, "true").unwrap();
                    true
                }
                9 => {
                    model.clear_row_styles(0, &[a, b]).unwrap();
                    true
                }
                10 => {
                    model
                        .range_clear_formatting(&whole_rows(first, last))
                        .unwrap();
                    true
                }
                11 => {
                    model
                        .set_area_with_border(&whole_rows(first, last), &border)
                        .unwrap();
                    true
                }
                12 => {
                    model.undo().unwrap();
                    false
                }
                _ => {
                    model.redo().unwrap();
                    false
                }
            };
            let context = format!("run {run}, step {step}, edit {kind}");
            let after = rows_of(&model).to_vec();
            assert_lookups_match_a_scan(&model, &after, &context);
            if exact_undo && model.undo_depth() == depth + 1 && !has_duplicates(&before) {
                model.undo().unwrap();
                assert_eq!(rows_of(&model), before, "{context}: undo");
                model.redo().unwrap();
                assert_eq!(rows_of(&model), after, "{context}: redo");
            }
        }
    }
}

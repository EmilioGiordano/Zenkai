#![allow(clippy::unwrap_used)]

use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::expressions::types::Area;
use crate::test::user_model::util::new_empty_user_model;
use crate::types::{Col, Style};
use crate::{BorderArea, UserModel};

const COLUMNS: i32 = 12;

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
}

#[derive(Clone, Copy, Debug)]
enum Edit {
    Bold,
    Plain,
    Border,
    Clear,
}

const EDITS: [Edit; 4] = [Edit::Bold, Edit::Plain, Edit::Border, Edit::Clear];

fn whole_columns(first: i32, last: i32) -> Area {
    Area {
        sheet: 0,
        row: 1,
        column: first,
        width: last - first + 1,
        height: LAST_ROW,
    }
}

fn apply(model: &mut UserModel, edit: Edit, area: &Area) {
    match edit {
        Edit::Bold => model.update_range_style(area, "font.b", "true"),
        Edit::Plain => model.update_range_style(area, "font.b", "false"),
        Edit::Border => {
            let border: BorderArea = serde_json::from_str(
                r##"{"item": {"style": "thin", "color": "#000000"}, "type": "All"}"##,
            )
            .unwrap();
            model.set_area_with_border(area, &border)
        }
        Edit::Clear => model.range_clear_formatting(area),
    }
    .unwrap();
}

fn columns_of(model: &UserModel) -> Vec<Col> {
    let worksheet = model.get_model().workbook.worksheet(0).unwrap();
    worksheet.cols.clone()
}

// What each column says besides its style, by the entry in force.
fn sizes_of(model: &UserModel) -> Vec<(f64, bool)> {
    let worksheet = model.get_model().workbook.worksheet(0).unwrap();
    (1..=COLUMNS + 1)
        .map(|column| {
            let entry = worksheet
                .cols
                .iter()
                .find(|col| col.min <= column && column <= col.max);
            match entry {
                Some(col) if !col.has_default_width() => (col.width, col.hidden),
                Some(col) => (-1.0, col.hidden),
                None => (-1.0, false),
            }
        })
        .collect()
}

fn model_with(cols: Vec<Col>) -> UserModel<'static> {
    let mut model = new_empty_user_model();
    // Gives the workbook the style with index 1.
    let cell = Area {
        sheet: 0,
        row: 2,
        column: 2,
        width: 1,
        height: 1,
    };
    model.update_range_style(&cell, "font.i", "true").unwrap();
    model.model.workbook.worksheet_mut(0).unwrap().cols = cols;
    model
}

fn hidden(min: i32, max: i32) -> Col {
    Col {
        min,
        max,
        width: 20.0,
        custom_width: true,
        hidden: true,
        style: None,
    }
}

#[test]
fn undoing_a_format_inside_a_hidden_group_gives_back_the_one_entry() {
    let before = vec![
        hidden(2, 4),
        Col {
            hidden: false,
            custom_width: false,
            style: Some(1),
            ..hidden(6, 6)
        },
    ];
    for edit in EDITS {
        for (first, last) in [(2, 2), (3, 3), (4, 4), (2, 4), (1, 7), (6, 6)] {
            let context = format!("{edit:?} on {first} to {last}");
            let mut model = model_with(before.clone());
            let sizes = sizes_of(&model);
            apply(&mut model, edit, &whole_columns(first, last));
            assert_eq!(sizes_of(&model), sizes, "{context}");
            let after = columns_of(&model);
            model.undo().unwrap();
            assert_eq!(columns_of(&model), before, "{context}: undo");
            model.redo().unwrap();
            assert_eq!(columns_of(&model), after, "{context}: redo");
        }
    }
}

#[test]
fn a_style_set_or_taken_off_a_column_keeps_its_group_hidden_and_wide() {
    let mut model = model_with(vec![hidden(2, 4)]);
    let worksheet = model.model.workbook.worksheet_mut(0).unwrap();
    worksheet.set_column_style(3, 1).unwrap();
    assert_eq!(worksheet.get_column_style(3), Ok(Some(1)));
    assert_eq!(worksheet.get_column_style(2), Ok(None));
    assert_eq!(worksheet.is_column_hidden(3), Ok(true));
    worksheet.delete_column_style(3).unwrap();
    assert_eq!(worksheet.cols, [hidden(2, 2), hidden(3, 3), hidden(4, 4)]);
    assert!(worksheet.set_column_style(0, 1).is_err());
    assert!(worksheet.delete_column_style(0).is_err());
}

#[test]
fn a_column_format_reaches_a_model_that_lacks_its_style() {
    let mut model = new_empty_user_model();
    apply(&mut model, Edit::Bold, &whole_columns(2, 3));
    let mut other = new_empty_user_model();
    other
        .apply_external_diffs(&model.flush_send_queue())
        .unwrap();
    assert!(other.get_cell_style(0, 9, 3).unwrap().font.b);
    assert!(!other.get_cell_style(0, 9, 4).unwrap().font.b);
}

fn random_entries(random: &mut Random) -> Vec<Col> {
    let mut cols = Vec::new();
    let mut next = 1 + random.below(3);
    while next <= COLUMNS {
        let max = (next + random.below(4)).min(COLUMNS);
        cols.push(Col {
            min: next,
            max,
            width: [9.0, 12.0, 20.0][random.below(3) as usize],
            custom_width: random.flag(),
            hidden: random.flag(),
            style: [None, Some(0), Some(1)][random.below(3) as usize],
        });
        next = max + 1 + random.below(3);
    }
    cols
}

#[test]
fn every_format_keeps_the_sizes_and_its_undo_gives_back_the_entries() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for run in 0..60 {
        let mut model = model_with(random_entries(&mut random));
        let mut states = vec![columns_of(&model)];
        for step in 0..12 {
            let (a, b) = (1 + random.below(12), 1 + random.below(12));
            let (first, last) = (a.min(b), a.max(b));
            let edit = random.below(6) as usize;
            let context = format!("run {run}, step {step}, edit {edit} on {first} to {last}");
            let sizes = sizes_of(&model);
            if let Some(edit) = EDITS.get(edit) {
                apply(&mut model, *edit, &whole_columns(first, last));
                assert_eq!(sizes_of(&model), sizes, "{context}");
            } else {
                model
                    .set_columns_hidden_in_bulk(0, first, last, random.flag())
                    .unwrap();
            }
            states.push(columns_of(&model));
        }
        for state in states.iter().rev().skip(1) {
            model.undo().unwrap();
            assert_eq!(&columns_of(&model), state, "run {run}: undo");
        }
        for state in states.iter().skip(1) {
            model.redo().unwrap();
            assert_eq!(&columns_of(&model), state, "run {run}: redo");
        }
    }
}

#[test]
fn clearing_the_formats_of_a_sheet_makes_no_cells() {
    let sheet = whole_columns(1, LAST_COLUMN);
    let row_5 = Area {
        sheet: 0,
        row: 5,
        column: 1,
        width: LAST_COLUMN,
        height: 1,
    };
    let c2 = Area {
        sheet: 0,
        row: 2,
        column: 3,
        width: 1,
        height: 1,
    };
    let mut model = new_empty_user_model();
    model.set_user_input(0, 1, 1, "1").unwrap();
    model.set_user_input(0, 5, 2, "5").unwrap();
    model.set_rows_height(0, 5, 5, 40.0).unwrap();
    apply(&mut model, Edit::Bold, &row_5);
    apply(&mut model, Edit::Bold, &whole_columns(2, 3));
    apply(&mut model, Edit::Bold, &c2);
    let formatted = model.model.workbook.worksheets[0].clone();

    model.range_clear_formatting(&sheet).unwrap();
    let cleared = model.model.workbook.worksheets[0].clone();
    assert_eq!(
        cleared.sheet_data.iter().count(),
        formatted.sheet_data.iter().count()
    );
    for (row, column) in [(1, 1), (2, 3), (5, 1), (5, 2), (5, LAST_COLUMN), (9, 2)] {
        assert_eq!(
            model.model.get_style_for_cell(0, row, column).unwrap(),
            Style::default(),
            "row {row}, column {column}"
        );
    }
    assert_eq!(model.get_formatted_cell_value(0, 5, 2).unwrap(), "5");
    assert_eq!(model.get_row_height(0, 5).unwrap(), 40.0);

    model.undo().unwrap();
    assert_eq!(model.model.workbook.worksheets[0], formatted);
    model.redo().unwrap();
    assert_eq!(model.model.workbook.worksheets[0], cleared);
}

#![allow(clippy::unwrap_used)]

use crate::expressions::types::Area;
use crate::{Model, UserModel};

fn book() -> UserModel<'static> {
    let mut model = Model::new_empty("edits", "en", "UTC", "en").unwrap();
    model.add_sheet("Sheet2").unwrap();
    for row in 1..=2 {
        model.set_user_input(0, row, 1, row.to_string()).unwrap();
    }
    UserModel::from_model(model)
}

fn bold(model: &mut UserModel) {
    let cell = Area {
        sheet: 0,
        row: 1,
        column: 1,
        width: 1,
        height: 1,
    };
    model.update_range_style(&cell, "font.b", "true").unwrap();
}

#[test]
fn only_a_step_that_changes_cells_counts_as_an_edit() {
    type Edit = fn(&mut UserModel);
    let mut styled = book();
    assert!(!styled.has_cell_edits());
    bold(&mut styled);
    styled.set_rows_height(0, 1, 1, 50.0).unwrap();
    styled.set_row_heights(0, &[(1, 40.0), (2, 30.0)]).unwrap();
    assert!(!styled.has_cell_edits());

    let edits: [(&str, Edit); 7] = [
        ("input", |book| book.set_user_input(0, 1, 1, "5").unwrap()),
        ("insert rows", |book| book.insert_rows(0, 1, 1).unwrap()),
        ("delete rows", |book| book.delete_rows(0, 1, 1).unwrap()),
        ("insert columns", |book| {
            book.insert_columns(0, 1, 1).unwrap()
        }),
        ("move sheet", |book| book.move_sheet(0, 1).unwrap()),
        ("height 0", |book| {
            book.set_rows_height(0, 1, 1, 0.0).unwrap()
        }),
        ("heights 0", |book| {
            book.set_row_heights(0, &[(1, 0.0)]).unwrap()
        }),
    ];
    for (name, edit) in edits {
        let mut model = book();
        edit(&mut model);
        assert!(model.has_cell_edits(), "{name}");
        model.undo().unwrap();
        assert!(!model.has_cell_edits(), "{name} undone");
        model.redo().unwrap();
        assert!(model.has_cell_edits(), "{name} redone");
    }
}

#[test]
fn a_row_that_gets_back_from_a_height_of_0_counts_as_an_edit() {
    type SetHeight = fn(&mut UserModel, f64);
    let one_row: SetHeight = |book, height| book.set_rows_height(0, 1, 1, height).unwrap();
    let in_bulk: SetHeight = |book, height| book.set_row_heights(0, &[(1, height)]).unwrap();
    for set_height in [one_row, in_bulk] {
        let mut flat = book();
        set_height(&mut flat, 0.0);
        let mut opened = UserModel::from_model(
            Model::from_workbook(flat.get_model().workbook.clone(), "en").unwrap(),
        );
        assert!(!opened.has_cell_edits());
        set_height(&mut opened, 20.0);
        assert!(opened.has_cell_edits());
    }
}

#[test]
fn a_dropped_step_counts_as_an_edit() {
    let mut model = book();
    model.set_user_input(0, 1, 1, "5").unwrap();
    bold(&mut model);
    model.limit_history(0);
    assert_eq!(model.dropped_steps(), 1);
    model.undo().unwrap();
    assert!(!model.can_undo());
    assert!(model.has_cell_edits());
}

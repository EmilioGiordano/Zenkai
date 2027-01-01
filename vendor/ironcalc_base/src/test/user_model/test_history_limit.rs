#![allow(clippy::unwrap_used)]

use crate::{expressions::types::Area, test::user_model::util::new_empty_user_model, UserModel};

fn typed(texts: &[&str]) -> UserModel<'static> {
    let mut model = new_empty_user_model();
    for text in texts {
        model.set_user_input(0, 1, 1, text).unwrap();
    }
    model
}

fn a1(model: &UserModel) -> String {
    model.get_formatted_cell_value(0, 1, 1).unwrap()
}

fn area(row: i32, column: i32, width: i32, height: i32) -> Area {
    Area {
        sheet: 0,
        row,
        column,
        width,
        height,
    }
}

// What `edit` adds to the history.
fn step_bytes(model: &mut UserModel, edit: impl FnOnce(&mut UserModel)) -> usize {
    // The edit empties the redo steps, which count too.
    model.clear_redo();
    let (bytes, depth) = (model.history_bytes(), model.undo_depth());
    edit(model);
    assert_eq!(model.undo_depth(), depth + 1);
    model.history_bytes() - bytes
}

#[test]
fn a_step_past_the_limit_drops_the_oldest_and_undo_stops_there() {
    let mut model = typed(&["1", "2", "3"]);
    model.limit_history(model.history_bytes());
    assert_eq!(model.dropped_steps(), 0);
    model.set_user_input(0, 1, 1, "4").unwrap();
    assert_eq!(model.dropped_steps(), 1);
    assert_eq!(model.undo_depth(), 4);
    for left in ["3", "2", "1"] {
        assert!(model.can_undo());
        model.undo().unwrap();
        assert_eq!(a1(&model), left);
    }
    assert!(!model.can_undo());
    assert_eq!(model.undo_depth(), model.dropped_steps());
    model.undo().unwrap();
    assert_eq!(a1(&model), "1");
    for back in ["2", "3", "4"] {
        model.redo().unwrap();
        assert_eq!(a1(&model), back);
    }
}

#[test]
fn a_step_taken_back_gives_back_the_ones_it_dropped() {
    let mut model = typed(&["1", "2", "3"]);
    model.limit_history(model.history_bytes());
    let bytes = model.history_bytes();
    let long = "x".repeat(10_000);
    model.set_user_input(0, 1, 1, &long).unwrap();
    assert_eq!((model.dropped_steps(), model.forgotten_steps()), (3, 0));
    model.undo().unwrap();
    model.clear_redo();
    model.restore_dropped_steps();
    assert_eq!(model.history_bytes(), bytes);
    assert_eq!((model.dropped_steps(), model.undo_depth()), (0, 3));
    for left in ["2", "1", ""] {
        model.undo().unwrap();
        assert_eq!(a1(&model), left);
    }
}

#[test]
fn the_next_edit_or_group_frees_the_dropped_steps() {
    let mut model = typed(&["1", "2"]);
    model.limit_history(model.history_bytes());
    model.set_user_input(0, 1, 1, "3").unwrap();
    assert_eq!((model.dropped_steps(), model.forgotten_steps()), (1, 0));
    model.set_user_input(0, 1, 1, "4").unwrap();
    assert_eq!((model.dropped_steps(), model.forgotten_steps()), (2, 1));
    model.begin_edit_group().unwrap();
    assert_eq!((model.dropped_steps(), model.forgotten_steps()), (2, 2));
    model.end_edit_group().unwrap();
    model.restore_dropped_steps();
    assert_eq!((model.dropped_steps(), model.undo_depth()), (2, 4));
}

#[test]
fn freed_steps_do_not_come_back() {
    let mut model = typed(&["1", "2"]);
    model.limit_history(model.history_bytes());
    model.set_user_input(0, 1, 1, "3").unwrap();
    model.free_dropped_steps();
    assert_eq!((model.dropped_steps(), model.forgotten_steps()), (1, 1));
    model.undo().unwrap();
    model.clear_redo();
    model.restore_dropped_steps();
    assert_eq!((model.dropped_steps(), model.undo_depth()), (1, 2));
}

#[test]
fn bytes_kept_beside_a_step_count_and_follow_it() {
    let mut model = typed(&["1", "2"]);
    let bytes = model.history_bytes();
    model.weigh_undo_step(5_000);
    assert_eq!(model.history_bytes(), bytes + 5_000);
    model.weigh_undo_step(7_000);
    assert_eq!(model.history_bytes(), bytes + 7_000);
    model.undo().unwrap();
    assert_eq!(model.history_bytes(), bytes + 7_000);
    model.weigh_redo_step(100);
    assert_eq!(model.history_bytes(), bytes + 100);
    model.redo().unwrap();
    assert_eq!(model.history_bytes(), bytes + 100);

    let dump = model.to_bytes_with_history().unwrap();
    let mut woken = UserModel::from_bytes_with_history(&dump, "en").unwrap();
    assert!(woken.history_bytes() > 100);
    let counted = woken.history_bytes();
    woken.weigh_undo_step(0);
    assert_eq!(woken.history_bytes(), counted - 100);
}

#[test]
fn bytes_beside_the_step_just_made_drop_older_ones_and_beside_a_replayed_one_do_not() {
    let mut model = typed(&["1", "2", "3"]);
    let bytes = model.history_bytes();
    model.limit_history(bytes);
    model.undo().unwrap();
    model.weigh_redo_step(10_000);
    model.redo().unwrap();
    model.weigh_undo_step(20_000);
    assert_eq!(model.history_bytes(), bytes + 20_000);
    assert_eq!(model.dropped_steps(), 0);
    // The next edit drops what the undo and the redo left past the limit.
    model.set_user_input(0, 1, 1, "4").unwrap();
    assert_eq!(model.dropped_steps(), 3);

    let mut model = typed(&["1", "2", "3"]);
    model.limit_history(bytes);
    model.weigh_undo_step(1);
    assert_eq!(model.dropped_steps(), 1);
}

#[test]
fn the_step_just_made_stays_at_any_size_and_goes_whole() {
    let mut model = typed(&["1", "2"]);
    model.limit_history(1);
    assert_eq!(model.dropped_steps(), 1);
    model.begin_edit_group().unwrap();
    for row in 1..=20 {
        model.set_user_input(0, row, 1, "grouped").unwrap();
        model.set_user_input(0, row, 2, "grouped").unwrap();
    }
    model.end_edit_group().unwrap();
    assert_eq!(model.dropped_steps(), 2);
    model.undo().unwrap();
    assert_eq!(a1(&model), "2");
    assert_eq!(model.get_formatted_cell_value(0, 20, 2).unwrap(), "");
    assert!(!model.can_undo());
    model.redo().unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 20, 2).unwrap(), "grouped");

    model.set_user_input(0, 1, 1, "3").unwrap();
    model.undo().unwrap();
    assert_eq!(a1(&model), "grouped");
    assert!(!model.can_undo());
}

#[test]
fn redo_steps_count_until_an_edit_empties_them() {
    let mut model = typed(&["1", "2", "3"]);
    let bytes = model.history_bytes();
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(model.history_bytes(), bytes);
    model.clear_redo();
    let one = model.history_bytes();
    assert!(one > 0 && one < bytes);
    model.undo().unwrap();
    model.clear_redo();
    assert_eq!(model.history_bytes(), 0);
}

#[test]
fn the_formulas_undo_keeps_of_a_removed_sheet_count() {
    let mut model = typed(&["1", "2"]);
    model.new_sheet().unwrap();
    for row in 1..=50 {
        let formula = format!("=ROW()+{row}");
        model.set_user_input(1, row, 1, &formula).unwrap();
    }
    for _ in 0..50 {
        model.undo().unwrap();
    }
    let before = model.history_bytes();
    model.limit_history(before);
    model.undo().unwrap();
    assert!(model.history_bytes() > before);
    assert_eq!(model.dropped_steps(), 0, "an undo drops nothing");
    for left in ["1", ""] {
        model.undo().unwrap();
        assert_eq!(a1(&model), left);
    }
    for _ in 0..53 {
        model.redo().unwrap();
    }
    assert_eq!(
        model.get_formatted_cell_value(1, 50, 1),
        Ok("100".to_string())
    );
}

#[test]
fn a_history_read_past_its_limit_drops_nothing_until_the_next_edit() {
    let bytes = typed(&["1", "2", "3"]).to_bytes_with_history().unwrap();
    let mut woken = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
    woken.limit_next_edits(1);
    woken.evaluate();
    assert_eq!((woken.history_limit(), woken.dropped_steps()), (1, 0));
    for left in ["2", "1"] {
        woken.undo().unwrap();
        assert_eq!(a1(&woken), left);
    }
    woken.redo().unwrap();
    assert_eq!((a1(&woken), woken.dropped_steps()), ("2".to_string(), 0));
    woken.set_user_input(0, 1, 1, "4").unwrap();
    assert_eq!(woken.dropped_steps(), 2);
}

#[test]
fn a_dump_keeps_the_place_in_the_history_and_what_it_holds() {
    let mut model = typed(&["1", "2", "3", "4"]);
    model.limit_history(model.history_bytes() - 1);
    model.undo().unwrap();
    let bytes = model.to_bytes_with_history().unwrap();
    let mut woken = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
    woken.evaluate();
    assert_eq!(woken.dropped_steps(), 1);
    assert_eq!(woken.undo_depth(), 3);
    // What is read back has no spare capacity.
    assert!(woken.history_bytes() > 0 && woken.history_bytes() <= model.history_bytes());
    woken.undo().unwrap();
    woken.undo().unwrap();
    assert_eq!(a1(&woken), "1");
    assert!(!woken.can_undo());
}

#[test]
fn a_step_counts_the_texts_and_the_cells_it_holds() {
    let mut model = new_empty_user_model();
    let cell = std::mem::size_of::<crate::types::Cell>();
    let long = "x".repeat(10_000);
    let short = step_bytes(&mut model, |model| {
        model.set_user_input(0, 1, 1, "x").unwrap()
    });
    let text = step_bytes(&mut model, |model| {
        model.set_user_input(0, 1, 1, &long).unwrap()
    });
    assert!(text >= short + 9_999 && text < short + 20_100, "{text}");

    let inputs = (1..=1000).map(|row| (row, 2, "=\"long result \"&ROW()".to_string()));
    let filled = step_bytes(&mut model, |model| {
        model.set_user_inputs(0, inputs).unwrap();
    });
    assert!((40_000..100_000).contains(&filled), "{filled}");

    let fill = |column| {
        move |model: &mut UserModel| {
            let target = area(2, column, 1, 999);
            assert!(model.fill_formula((1, 2), &target).unwrap());
        }
    };
    let over_nothing = step_bytes(&mut model, fill(3));
    assert!(over_nothing < 1_000, "{over_nothing}");
    // The results replaced hold a text each.
    let over_texts = step_bytes(&mut model, fill(3));
    assert!(over_texts >= 999 * (cell + 15), "{over_texts}");

    // The formulas cleared hold a text each.
    let column = area(1, 2, 1, 1000);
    let cleared = step_bytes(&mut model, |model| {
        model.range_clear_contents(&column).unwrap()
    });
    assert!(cleared >= 1000 * (cell + 15), "{cleared}");
    model.undo().unwrap();

    let styled = step_bytes(&mut model, |model| {
        model.update_range_style(&column, "font.b", "true").unwrap()
    });
    let style = std::mem::size_of::<crate::types::Style>();
    assert!(styled >= 1000 * style, "{styled}");

    let rows = step_bytes(&mut model, |model| model.delete_rows(0, 1, 1000).unwrap());
    assert!(rows >= 1000 * (cell + 15), "{rows}");
    model.undo().unwrap();

    let none = step_bytes(&mut model, |model| model.insert_rows(0, 1, 1).unwrap());
    assert!(none < 1000, "{none}");
    model.undo().unwrap();

    model.new_sheet().unwrap();
    let sheet = step_bytes(&mut model, |model| model.delete_sheet(0).unwrap());
    assert!(sheet >= 1000 * (cell + 15), "{sheet}");
}

#[test]
fn a_step_counts_the_merges_and_names_a_line_edit_lost() {
    let mut model = new_empty_user_model();
    let plain = step_bytes(&mut model, |model| model.delete_rows(0, 1, 1).unwrap());

    let merges = (1..=100).map(|row| format!("A{row}:B{row}")).collect();
    model.model.workbook.worksheets[0].merge_cells = merges;
    let merged = step_bytes(&mut model, |model| model.delete_rows(0, 1, 1).unwrap());
    let string = std::mem::size_of::<String>();
    assert!(merged >= plain + 100 * (string + 5), "{merged}");
    model.model.workbook.worksheets[0].merge_cells.clear();

    for index in 0..100 {
        let name = format!("a_long_enough_name_{index}");
        model.new_defined_name(&name, None, "Sheet1!$A$1").unwrap();
    }
    let named = step_bytes(&mut model, |model| model.delete_rows(0, 1, 1).unwrap());
    assert!(named >= plain + 100 * (2 * string + 20 + 11), "{named}");
}

#[test]
fn a_step_counts_the_formulas_that_followed_a_cut() {
    let mut model = typed(&["7"]);
    let cut = |model: &mut UserModel| {
        model.set_selected_cell(1, 1).unwrap();
        let copied = model.copy_to_clipboard().unwrap();
        model.set_selected_cell(1, 4).unwrap();
        model
            .paste_from_clipboard(0, (1, 1, 1, 1), &copied.data, true)
            .unwrap();
    };
    let alone = step_bytes(&mut model, cut);
    model.undo().unwrap();
    let readers = (1..=1000).map(|row| (row, 2, "=$A$1+1".to_string()));
    model.set_user_inputs(0, readers).unwrap();
    let read = step_bytes(&mut model, cut);
    // The place of each formula and its two numbers.
    assert!(read >= alone + 1000 * 16, "{alone} and {read}");
}

#[test]
fn a_step_counts_the_references_a_deleted_or_renamed_sheet_had() {
    let edits: [fn(&mut UserModel) -> Result<(), String>; 2] = [
        |model| model.delete_sheet(1),
        |model| model.rename_sheet(1, "Other"),
    ];
    for edit in edits {
        let mut model = new_empty_user_model();
        model.new_sheet().unwrap();
        let alone = step_bytes(&mut model, |model| edit(model).unwrap());
        model.undo().unwrap();
        // Two formulas by turns, so no two cells below each other share one.
        let readers = (1..=1000).map(|row| (row, 2, format!("=Sheet2!$A${}", row % 2 + 1)));
        model.set_user_inputs(0, readers).unwrap();
        let read = step_bytes(&mut model, |model| edit(model).unwrap());
        // The sheet, the first cell, the length and the formula of each run.
        assert!(read >= alone + 1000 * 20, "{alone} and {read}");
    }
}

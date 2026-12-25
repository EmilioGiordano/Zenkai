#![allow(clippy::unwrap_used)]

use crate::cf_types::CfRuleInput;
use crate::constants::LAST_ROW;
use crate::test::user_model::util::new_empty_user_model;
use crate::types::{Dxf, Table, TableStyleInfo};
use crate::UserModel;

const READER: u32 = 0;

fn contents(model: &UserModel) -> Vec<(String, String)> {
    (1..=12)
        .map(|row| {
            (
                model.get_cell_content(READER, row, 3).unwrap(),
                model.get_formatted_cell_value(READER, row, 3).unwrap(),
            )
        })
        .collect()
}

fn formulas(model: &UserModel) -> Vec<String> {
    contents(model).into_iter().map(|(text, _)| text).collect()
}

// Sheet1 holds `formulas` in column C, and Sheet2 and Sheet3 a number in A1.
fn reading<'a>(formulas: &[&str]) -> UserModel<'a> {
    let mut model = new_empty_user_model();
    for sheet in 1..=2 {
        model.new_sheet().unwrap();
        model
            .set_user_input(sheet, 1, 1, &(sheet * 10).to_string())
            .unwrap();
    }
    for (row, formula) in (1..).zip(formulas) {
        model.set_user_input(READER, row, 3, formula).unwrap();
    }
    model
}

#[test]
fn deleting_a_sheet_loses_the_references_to_it() {
    let mut model = reading(&[
        "=Sheet2!A1+Sheet3!A1",
        "=SUM(Sheet2!A1:A3,Sheet3!A1:A3)",
        "=SUM(Sheet2!A:A)",
        "=IF(TRUE,-Sheet2!$A$1,1)",
        "=\"Sheet2!A1\"",
        "=Sheet3!A1",
    ]);
    let before = contents(&model);
    model.delete_sheet(1).unwrap();
    let lost = contents(&model);
    let expected = [
        ("=#REF!+Sheet3!A1", "#REF!"),
        ("=SUM(#REF!,Sheet3!A1:A3)", "#REF!"),
        ("=SUM(#REF!)", "#REF!"),
        ("=IF(TRUE,-#REF!,1)", "#REF!"),
        ("=\"Sheet2!A1\"", "Sheet2!A1"),
        ("=Sheet3!A1", "20"),
    ];
    for (read, (formula, value)) in lost.iter().zip(expected) {
        assert_eq!((read.0.as_str(), read.1.as_str()), (formula, value));
    }
    // The new sheet takes the free name Sheet2, then loses it and gets it back.
    model.new_sheet().unwrap();
    assert_eq!(contents(&model), lost);
    for name in ["Other", "Sheet2"] {
        model.rename_sheet(2, name).unwrap();
        assert_eq!(contents(&model), lost);
    }
    for _ in 0..4 {
        model.undo().unwrap();
    }
    assert_eq!(contents(&model), before);
    for _ in 0..4 {
        model.redo().unwrap();
    }
    assert_eq!(contents(&model), lost);
}

#[test]
fn undo_tells_apart_the_formulas_a_deletion_made_equal() {
    let mut model = reading(&[
        "=Sheet2!$A$1+Sheet3!$A$1",
        "=Sheet2!$A$2+Sheet3!$A$1",
        "=Sheet2!$A$1+Sheet3!$A$1",
        "=Sheet2!$A$1+Sheet3!$A$1",
    ]);
    let before = formulas(&model);
    model.delete_sheet(1).unwrap();
    model.insert_rows(1, 1, 1).unwrap();
    assert_eq!(formulas(&model)[..4], ["=#REF!+Sheet3!$A$2"; 4]);
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(formulas(&model), before);
}

#[test]
fn a_rename_takes_no_formula_of_a_missing_sheet_along_when_undone() {
    let mut model = reading(&["=Gone!A1", "=Sheet2!A1", "=Gone!A1+Sheet2!A1"]);
    let before = contents(&model);
    model.rename_sheet(1, "Gone").unwrap();
    let renamed = contents(&model);
    assert_eq!(renamed[0], ("=Gone!A1".to_string(), "10".to_string()));
    assert_eq!(renamed[1], renamed[0]);
    // Both formulas go to the same text and back, which must not mix them up.
    model.insert_rows(1, 1, 1).unwrap();
    model.undo().unwrap();
    for _ in 0..2 {
        model.undo().unwrap();
        assert_eq!(contents(&model), before);
        model.redo().unwrap();
        assert_eq!(contents(&model), renamed);
    }
}

#[test]
fn names_and_rules_lose_a_deleted_sheet_and_get_it_back() {
    let mut model = reading(&["=one", "=IFERROR(one,7)"]);
    model.rename_sheet(1, "New data").unwrap();
    for (name, formula) in [("one", "'New data'!$A$1"), ("other", "Sheet3!$A$1")] {
        model.new_defined_name(name, None, formula).unwrap();
    }
    for formula in ["='New data'!$A$1>0", "=Sheet3!$A$1>0"] {
        let rule = CfRuleInput::Formula {
            formula: formula.to_string(),
            format: Dxf::default(),
            stop_if_true: false,
        };
        model
            .add_conditional_formatting(READER, "A1:A3", rule)
            .unwrap();
    }
    let state = |model: &UserModel| {
        let workbook = &model.model.workbook;
        (
            workbook.defined_names.clone(),
            workbook.worksheets[0].conditional_formatting.clone(),
            contents(model),
        )
    };
    let before = state(&model);
    model.delete_sheet(1).unwrap();
    let lost = state(&model);
    assert_eq!(lost.0[0].formula, "#REF!");
    assert_eq!(lost.0[1], before.0[1]);
    let rule = format!("{:?}", lost.1[0]);
    assert!(rule.contains("#REF!>0"), "{rule}");
    assert_eq!(lost.1[1], before.1[1]);
    assert_eq!(lost.2[0].1, "#REF!");
    assert_eq!(lost.2[1].1, "7");
    for _ in 0..2 {
        model.undo().unwrap();
        assert_eq!(state(&model), before);
        model.redo().unwrap();
        assert_eq!(state(&model), lost);
    }
}

#[test]
fn rules_follow_a_renamed_sheet_and_come_back() {
    let mut model = reading(&[]);
    model.rename_sheet(1, "Data").unwrap();
    model.rename_sheet(2, "Data 2").unwrap();
    let rules = [
        "=Data!$A$1>0",
        "='Data 2'!$A$1>0",
        "=$C$1=\"Data!$A$1\"",
        "=AND(data!$A$1>0,Data!$A$2<9)",
    ];
    for formula in rules {
        let rule = CfRuleInput::Formula {
            formula: formula.to_string(),
            format: Dxf::default(),
            stop_if_true: false,
        };
        model
            .add_conditional_formatting(READER, "A1:A3", rule)
            .unwrap();
    }
    let state = |model: &UserModel| {
        let worksheet = &model.model.workbook.worksheets[READER as usize];
        worksheet
            .conditional_formatting
            .iter()
            .map(|format| format!("{:?}", format.cf_rule))
            .collect::<Vec<_>>()
    };
    let mut steps = vec![state(&model)];
    for (name, written) in [("R&D", "'R&D'"), ("It's", "'It''s'"), ("Sales", "Sales")] {
        model.rename_sheet(1, name).unwrap();
        let renamed = state(&model);
        assert!(
            renamed[0].contains(&format!("{written}!$A$1>0")),
            "{renamed:?}"
        );
        let both = format!("AND({written}!$A$1>0,{written}!$A$2<9)");
        assert!(renamed[3].contains(&both), "{renamed:?}");
        assert_eq!(renamed[1..3], steps[0][1..3]);
        steps.push(renamed);
    }
    model.delete_sheet(1).unwrap();
    let lost = state(&model);
    assert!(lost[0].contains("#REF!>0"), "{lost:?}");
    assert_eq!(lost[1..3], steps[0][1..3]);
    steps.push(lost);
    for _ in 0..2 {
        for step in steps.iter().rev().skip(1) {
            model.undo().unwrap();
            assert_eq!(&state(&model), step);
        }
        for step in &steps[1..] {
            model.redo().unwrap();
            assert_eq!(&state(&model), step);
        }
    }
}

#[test]
fn a_history_read_from_bytes_gives_the_references_back() {
    let mut model = reading(&["=Sheet2!A1", "=Sheet2!A2"]);
    let before = contents(&model);
    model.rename_sheet(1, "Data").unwrap();
    model.delete_sheet(1).unwrap();
    let bytes = model.to_bytes_with_history().unwrap();
    let mut restored = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
    restored.undo().unwrap();
    restored.undo().unwrap();
    assert_eq!(contents(&restored), before);
}

// A lookup down a million rows is one entry in the step.
#[test]
fn a_filled_column_is_kept_as_one_run() {
    let mut model = new_empty_user_model();
    model.new_sheet().unwrap();
    for row in 1..=50 {
        let formula = format!("=Sheet2!A{row}*2");
        model.set_user_input(READER, row, 2, &formula).unwrap();
    }
    let (_, losses) = model.model.delete_sheet_and_references(1).unwrap();
    assert_eq!(losses.formulas.len(), 1);
    assert_eq!(losses.formulas[0].count, 50);
}

#[test]
fn a_step_that_names_cells_off_the_sheet_is_refused() {
    let mut model = reading(&["=Sheet2!A1"]);
    let (_, losses) = model.model.delete_sheet_and_references(1).unwrap();
    for (row, count, formula) in [
        (1, i32::MAX, 0),
        (LAST_ROW, 2, 0),
        (0, 1, 0),
        (1, -1, 0),
        (1, 1, 99),
        (1, 1, -1),
    ] {
        let mut wrong = losses.clone();
        let run = &mut wrong.formulas[0];
        (run.row, run.count, run.formula) = (row, count, formula);
        assert!(model.model.put_references_back(&wrong).is_err());
    }
    model.model.put_references_back(&losses).unwrap();
}

#[test]
fn the_tables_of_a_deleted_sheet_do_not_follow_another_that_takes_its_name() {
    let mut model = reading(&["1"]);
    let table = Table {
        name: "Sales".to_string(),
        display_name: "Sales".to_string(),
        sheet_name: "Sheet2".to_string(),
        reference: "A1:A3".to_string(),
        totals_row_count: 0,
        header_row_count: 1,
        header_row_dxf_id: None,
        data_dxf_id: None,
        totals_row_dxf_id: None,
        columns: Vec::new(),
        style_info: TableStyleInfo {
            name: None,
            show_first_column: false,
            show_last_column: false,
            show_row_stripes: false,
            show_column_stripes: false,
        },
        has_filters: false,
    };
    let key = table.name.clone();
    model.model.workbook.tables.insert(key.clone(), table);
    let sheet_of = |model: &UserModel| model.model.workbook.tables[&key].sheet_name.clone();

    model.delete_sheet(1).unwrap();
    assert_eq!(sheet_of(&model), "");
    model.new_sheet().unwrap();
    let added = model.model.workbook.worksheets.len() as u32 - 1;
    // The new sheet takes the free name by itself, and a rename to the same name is no step.
    model.rename_sheet(added, "Other").unwrap();
    model.rename_sheet(added, "Sheet2").unwrap();
    assert_eq!(sheet_of(&model), "");
    // The two renames, the new sheet and the deletion.
    for _ in 0..4 {
        model.undo().unwrap();
    }
    assert_eq!(sheet_of(&model), "Sheet2");
    model.redo().unwrap();
    assert_eq!(sheet_of(&model), "");
}

#[test]
fn a_deletion_redone_twice_takes_the_same_from_tables_and_formulas() {
    let mut model = reading(&["=SUM(Sheet2!A1:A3)", "=Sheet3!A1"]);
    for (name, sheet) in [("Sales", "Sheet2"), ("Costs", "Sheet3")] {
        let table = Table {
            name: name.to_string(),
            display_name: name.to_string(),
            sheet_name: sheet.to_string(),
            reference: "A1:A3".to_string(),
            totals_row_count: 0,
            header_row_count: 1,
            header_row_dxf_id: None,
            data_dxf_id: None,
            totals_row_dxf_id: None,
            columns: Vec::new(),
            style_info: TableStyleInfo {
                name: None,
                show_first_column: false,
                show_last_column: false,
                show_row_stripes: false,
                show_column_stripes: false,
            },
            has_filters: false,
        };
        model.model.workbook.tables.insert(name.to_string(), table);
    }
    let state = |model: &UserModel| {
        let tables = &model.model.workbook.tables;
        (
            tables["Sales"].sheet_name.clone(),
            tables["Costs"].sheet_name.clone(),
            contents(model),
        )
    };
    let before = state(&model);
    model.delete_sheet(1).unwrap();
    let deleted = state(&model);
    assert_eq!((deleted.0.as_str(), deleted.1.as_str()), ("", "Sheet3"));
    assert_ne!(deleted.2, before.2);
    for _ in 0..2 {
        model.undo().unwrap();
        assert_eq!(state(&model), before);
        model.redo().unwrap();
        assert_eq!(state(&model), deleted);
    }
}

#[test]
fn a_formula_that_does_not_parse_follows_a_renamed_sheet() {
    let mut model = reading(&[
        "=[[#This Row],Item]*Sheet2!$A$1",
        "=[[#This Row],Item]*Sheet3!$A$1",
        "=[[#This Row],Item]*Sheet2!$A$1",
    ]);
    let before = contents(&model);
    model.rename_sheet(1, "R&D").unwrap();
    let renamed = contents(&model);
    let texts: Vec<&str> = renamed[..3].iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "=[[#This Row],Item]*'R&D'!$A$1",
            "=[[#This Row],Item]*Sheet3!$A$1",
            "=[[#This Row],Item]*'R&D'!$A$1",
        ]
    );
    for _ in 0..2 {
        model.undo().unwrap();
        assert_eq!(contents(&model), before);
        model.redo().unwrap();
        assert_eq!(contents(&model), renamed);
    }
}

#[test]
fn a_formula_that_does_not_parse_loses_a_deleted_sheet() {
    let mut model = reading(&[
        "=[[#This Row],Item]*Sheet2!$A$1",
        "=[[#This Row],Item]*Sheet3!$A$1",
        "=[[#This Row],Item]*SUM(sheet2!$A$1:$B$2)",
    ]);
    let before = contents(&model);
    model.delete_sheet(1).unwrap();
    let lost = contents(&model);
    let texts: Vec<&str> = lost[..3].iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "=[[#This Row],Item]*#REF!",
            "=[[#This Row],Item]*Sheet3!$A$1",
            "=[[#This Row],Item]*SUM(#REF!)",
        ]
    );
    // The new sheet takes the free name Sheet2.
    model.new_sheet().unwrap();
    model.rename_sheet(2, "Other").unwrap();
    assert_eq!(contents(&model), lost);
    for _ in 0..2 {
        for _ in 0..3 {
            model.undo().unwrap();
        }
        assert_eq!(contents(&model), before);
        for _ in 0..3 {
            model.redo().unwrap();
        }
        assert_eq!(contents(&model), lost);
    }
}

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use crate::cf_types::{CfRuleInput, Cfvo, ColorScaleThreshold};
use crate::test::user_model::util::new_empty_user_model;
use crate::test::util::new_empty_model;
use crate::types::{
    AutoFilter, Col, Color, Comment, DefaultSizes, DefinedName, FilterColumn, FilterCriteria, Row,
    SheetState, Worksheet, WorksheetView,
};
use crate::{Model, UserModel};

#[test]
fn basic_undo_redo() {
    let model = new_empty_model();
    let mut model = UserModel::from_model(model);
    assert_eq!(model.get_selected_sheet(), 0);

    model.new_sheet().unwrap();
    assert_eq!(model.get_selected_sheet(), 1);
    model.undo().unwrap();
    assert_eq!(model.get_selected_sheet(), 0);
    {
        let props = model.get_worksheets_properties();
        assert_eq!(props.len(), 1);
        let view = model.get_selected_view();
        assert_eq!(view.sheet, 0);
    }

    model.redo().unwrap();
    assert_eq!(model.get_selected_sheet(), 1);
    {
        let props = model.get_worksheets_properties();
        assert_eq!(props.len(), 2);
        let view = model.get_selected_view();

        assert_eq!(view.sheet, 1);
    }
}

#[test]
fn delete_undo() {
    let model = new_empty_model();
    let mut model = UserModel::from_model(model);
    assert_eq!(model.get_selected_sheet(), 0);

    model.new_sheet().unwrap();
    assert_eq!(model.get_selected_sheet(), 1);
    model.set_user_input(1, 1, 1, "42").unwrap();
    model.set_user_input(1, 1, 2, "=A1*2").unwrap();
    model.delete_sheet(1).unwrap();

    assert_eq!(model.get_selected_sheet(), 0);

    model.undo().unwrap();
    assert_eq!(model.get_selected_sheet(), 1);
    model.redo().unwrap();
    assert_eq!(model.get_selected_sheet(), 0);
}

const SHEETS: u32 = 3;
const EMPTY_ROW: i32 = 12;

// Written field by field, so a field added to `Worksheet` fails to build here until it is
// given something undo could lose.
fn with_every_field_set(sheet: Worksheet) -> Worksheet {
    let mut sheet_data = sheet.sheet_data;
    sheet_data.insert_row(EMPTY_ROW, Vec::new());
    Worksheet {
        dimension: "A1:E12".to_string(),
        cols: vec![Col {
            min: 2,
            max: 3,
            width: 20.0,
            custom_width: true,
            hidden: false,
            style: None,
        }],
        rows: vec![Row {
            r: 9,
            height: 30.0,
            has_height: true,
            custom_format: false,
            custom_height: true,
            s: 0,
            hidden: true,
        }],
        name: sheet.name,
        sheet_data,
        shared_formulas: sheet.shared_formulas,
        sheet_id: sheet.sheet_id,
        state: SheetState::Hidden,
        color: Color::Rgb("#123456".to_string()),
        merge_cells: vec!["A10:B11".to_string()],
        comments: vec![Comment {
            text: "Check this".to_string(),
            author_name: "Ana".to_string(),
            author_id: None,
            cell_ref: "A2".to_string(),
        }],
        frozen_rows: 2,
        frozen_columns: 1,
        views: HashMap::from([(
            0,
            WorksheetView {
                row: 3,
                column: 2,
                range: [3, 2, 5, 4],
                top_row: 2,
                left_column: 2,
            },
        )]),
        show_grid_lines: false,
        show_row_col_headers: false,
        conditional_formatting: sheet.conditional_formatting,
        auto_filter: Some(AutoFilter {
            first_row: 7,
            first_column: 1,
            last_row: 9,
            last_column: 2,
            columns: vec![FilterColumn {
                column: 0,
                criteria: FilterCriteria::Values {
                    values: vec!["a".to_string()],
                    blank: false,
                },
                hidden_button: false,
                show_button: true,
            }],
            filtered_rows: vec![9],
            kept_rows: Vec::new(),
            sort_state: None,
            extensions: String::new(),
        }),
        default_sizes: DefaultSizes {
            row_height: Some(18.0),
            column_width: Some(11.0),
        },
    }
}

// Every sheet has a conditional format, a spilled array, a name of its own and a formula
// that reads the next sheet, the last one reading the first.
fn sheets_that_read_each_other<'a>() -> UserModel<'a> {
    let mut model = new_empty_user_model();
    for _ in 1..SHEETS {
        model.new_sheet().unwrap();
    }
    for sheet in 0..SHEETS {
        let next = (sheet + 1) % SHEETS + 1;
        for row in 1..=3 {
            let value = (sheet as i32 + 1) * 10 + row;
            model
                .set_user_input(sheet, row, 1, &value.to_string())
                .unwrap();
        }
        let own = format!("Sheet{}!$A$1", sheet + 1);
        model.new_defined_name("local", Some(sheet), &own).unwrap();
        model.set_user_input(sheet, 1, 2, "=SUM(A1:A3)").unwrap();
        model
            .set_user_input(sheet, 1, 3, &format!("=Sheet{next}!B1+1"))
            .unwrap();
        model.set_user_input(sheet, 1, 4, "=local*10").unwrap();
        model.set_user_input(sheet, 1, 5, "=A1:A3").unwrap();
        let threshold = |cfvo: Cfvo, color: &str| ColorScaleThreshold {
            cfvo,
            color: Color::Rgb(color.to_string()),
        };
        let scale = CfRuleInput::ColorScale {
            thresholds: vec![
                threshold(Cfvo::Min, "#FF0000"),
                threshold(Cfvo::Max, "#00FF00"),
            ],
        };
        model
            .add_conditional_formatting(sheet, "A1:A3", scale)
            .unwrap();
    }
    let mut workbook = model.get_model().workbook.clone();
    workbook.worksheets = workbook
        .worksheets
        .into_iter()
        .map(with_every_field_set)
        .collect();
    let mut model = UserModel::from_model(Model::from_workbook(workbook, "en").unwrap());
    model.evaluate();
    model
}

#[derive(Debug, PartialEq)]
struct Shown {
    worksheets: Vec<Worksheet>,
    names: Vec<DefinedName>,
    cells: Vec<(String, Color)>,
    formulas: Vec<String>,
}

fn shown(model: &UserModel) -> Shown {
    let workbook = &model.get_model().workbook;
    let mut cells = Vec::new();
    let mut formulas = Vec::new();
    for sheet in 0..workbook.worksheets.len() as u32 {
        for row in 1..=3 {
            for column in 1..=5 {
                let text = model.get_formatted_cell_value(sheet, row, column).unwrap();
                let style = model.get_extended_cell_style(sheet, row, column).unwrap();
                cells.push((text, style.style.fill.color));
                formulas.push(model.get_cell_content(sheet, row, column).unwrap());
            }
        }
    }
    // The formulas no cell uses any more stay in the list, for the steps still to redo.
    let mut worksheets = workbook.worksheets.clone();
    for worksheet in &mut worksheets {
        worksheet.shared_formulas.clear();
    }
    Shown {
        worksheets,
        names: workbook.defined_names.clone(),
        cells,
        formulas,
    }
}

fn red() -> Color {
    Color::Rgb("#FF0000".to_string())
}

#[test]
fn undoing_a_sheet_deletion_gives_back_the_whole_sheet() {
    for sheet in 0..SHEETS {
        let mut model = sheets_that_read_each_other();
        let before = shown(&model);
        assert!(before.cells.contains(&("11".to_string(), red())));

        model.delete_sheet(sheet).unwrap();
        let deleted = shown(&model);
        assert_eq!(deleted.worksheets.len(), 2);
        assert!(deleted.cells.iter().any(|(text, _)| text == "#REF!"));

        model.undo().unwrap();
        assert_eq!(shown(&model), before, "undo of sheet {sheet}");
        assert_eq!(model.get_selected_sheet(), sheet);
        model.redo().unwrap();
        assert_eq!(shown(&model), deleted, "redo of sheet {sheet}");
        model.undo().unwrap();
        assert_eq!(shown(&model), before, "second undo of sheet {sheet}");
    }
}

// A file can hold a name longer than the 31 characters a new sheet may take.
#[test]
fn undoing_the_deletion_of_a_sheet_with_a_long_name_gives_it_back() {
    let mut model = new_empty_model();
    model.new_sheet();
    model.workbook.worksheets[1].name = "A".repeat(40);
    let mut model = UserModel::from_model(Model::from_workbook(model.workbook, "en").unwrap());
    let before = model.get_model().workbook.worksheets.clone();
    model.delete_sheet(1).unwrap();
    model.undo().unwrap();
    assert_eq!(model.get_model().workbook.worksheets, before);
}

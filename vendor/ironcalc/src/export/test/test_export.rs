use std::collections::HashSet;
use std::fs;

use ironcalc_base::types::{Dxf, FontUnderline, NumFmt, Style, StyleIncludes};
use ironcalc_base::Model;

use crate::error::XlsxError;
use crate::export::save_to_icalc;
use crate::export::{get_defined_name_formulas, get_style_items_xml, StyleItemCounts, StyleItems};
use crate::import::load_from_icalc;
use crate::{export::save_to_xlsx, import::load_from_xlsx};

pub fn new_empty_model<'a>() -> Model<'a> {
    Model::new_empty("model", "en", "UTC", "en").unwrap()
}

#[test]
fn test_values() {
    let mut model = new_empty_model();
    // numbers
    model
        .set_user_input(0, 1, 1, "123.456".to_string())
        .unwrap();
    // strings
    model
        .set_user_input(0, 2, 1, "Hello world!".to_string())
        .unwrap();
    model
        .set_user_input(0, 3, 1, "Hello world!".to_string())
        .unwrap();
    model
        .set_user_input(0, 4, 1, "你好世界！".to_string())
        .unwrap();
    // booleans
    model.set_user_input(0, 5, 1, "TRUE".to_string()).unwrap();
    model.set_user_input(0, 6, 1, "FALSE".to_string()).unwrap();
    // errors
    model
        .set_user_input(0, 7, 1, "#VALUE!".to_string())
        .unwrap();

    // noop
    model.evaluate();
    {
        let temp_file_name = "temp_file_test_values.xlsx";
        save_to_xlsx(&model, temp_file_name).unwrap();

        let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
        assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "123.456");
        assert_eq!(
            model.get_formatted_cell_value(0, 2, 1).unwrap(),
            "Hello world!"
        );
        assert_eq!(
            model.get_formatted_cell_value(0, 3, 1).unwrap(),
            "Hello world!"
        );
        assert_eq!(
            model.get_formatted_cell_value(0, 4, 1).unwrap(),
            "你好世界！"
        );
        assert_eq!(model.get_formatted_cell_value(0, 5, 1).unwrap(), "TRUE");
        assert_eq!(model.get_formatted_cell_value(0, 6, 1).unwrap(), "FALSE");
        assert_eq!(model.get_formatted_cell_value(0, 7, 1).unwrap(), "#VALUE!");

        fs::remove_file(temp_file_name).unwrap();
    }
    {
        let temp_file_name = "temp_file_test_values.ic";
        save_to_icalc(&model, temp_file_name).unwrap();

        let model = load_from_icalc(temp_file_name, "en").unwrap();
        assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "123.456");
        assert_eq!(
            model.get_formatted_cell_value(0, 2, 1).unwrap(),
            "Hello world!"
        );
        assert_eq!(
            model.get_formatted_cell_value(0, 3, 1).unwrap(),
            "Hello world!"
        );
        assert_eq!(
            model.get_formatted_cell_value(0, 4, 1).unwrap(),
            "你好世界！"
        );
        assert_eq!(model.get_formatted_cell_value(0, 5, 1).unwrap(), "TRUE");
        assert_eq!(model.get_formatted_cell_value(0, 6, 1).unwrap(), "FALSE");
        assert_eq!(model.get_formatted_cell_value(0, 7, 1).unwrap(), "#VALUE!");

        fs::remove_file(temp_file_name).unwrap();
    }
}

#[test]
fn frozen_rows() {
    let mut model = new_empty_model();
    model.set_frozen_rows(0, 23).unwrap();
    model.evaluate();
    let temp_file_name = "temp_file_test_frozen_rows.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    assert_eq!(model.get_frozen_rows_count(0).unwrap(), 23);
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn frozen_columns() {
    let mut model = new_empty_model();
    model.set_frozen_columns(0, 42).unwrap();
    model.evaluate();
    let temp_file_name = "temp_file_test_frozen_columns.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    assert_eq!(model.get_frozen_columns_count(0).unwrap(), 42);
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn hidden_grid_lines_and_headers_round_trip() {
    let mut model = new_empty_model();
    model.set_show_grid_lines(0, false).unwrap();
    model.set_show_row_col_headers(0, false).unwrap();
    model.evaluate();
    let temp_file_name = "temp_file_test_hidden_grid_lines_and_headers.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    assert!(!model.workbook.worksheet(0).unwrap().show_grid_lines);
    assert!(!model.workbook.worksheet(0).unwrap().show_row_col_headers);
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn an_auto_filter_round_trips_with_the_rows_it_hides() {
    use ironcalc_base::types::{
        AutoFilter, FilterColumn, FilterCriteria, SortCondition, SortState,
    };
    let mut model = new_empty_model();
    for row in 1..=5 {
        model
            .set_user_input(0, row, 1, format!("v<{row}>"))
            .unwrap();
    }
    model.workbook.worksheets[0]
        .set_row_hidden(3, true)
        .unwrap();
    model.workbook.worksheets[0]
        .set_row_hidden(4, true)
        .unwrap();
    let filter = AutoFilter {
        first_row: 1,
        first_column: 1,
        last_row: 5,
        last_column: 3,
        columns: vec![
            FilterColumn {
                column: 0,
                criteria: FilterCriteria::Values {
                    values: vec![
                        "v<2>".to_string(),
                        "v<5>".to_string(),
                        "a\"b".to_string(),
                        "tab\there".to_string(),
                    ],
                    blank: true,
                },
                hidden_button: false,
                show_button: true,
            },
            FilterColumn {
                column: 2,
                criteria: FilterCriteria::Kept(
                    r#"<top10 top="0" val="2" filterVal="1"/>"#.to_string(),
                ),
                hidden_button: true,
                show_button: false,
            },
        ],
        filtered_rows: vec![3, 4],
        kept_rows: vec![3, 4],
        sort_state: Some(SortState {
            first_row: 2,
            first_column: 1,
            last_row: 5,
            last_column: 3,
            conditions: vec![SortCondition {
                first_row: 2,
                first_column: 1,
                last_row: 5,
                last_column: 1,
                descending: true,
                attributes: r#" sortBy="value""#.to_string(),
            }],
            attributes: r#" caseSensitive="1""#.to_string(),
            extensions: r#"<extLst><ext uri="{B}"/></extLst>"#.to_string(),
        }),
        extensions: r#"<extLst><ext uri="{A}"><thing/></ext></extLst>"#.to_string(),
    };
    model.set_auto_filter(0, Some(filter.clone())).unwrap();
    model.evaluate();
    let temp_file_name = "temp_file_test_auto_filter.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    let sheet = model.workbook.worksheet(0).unwrap();
    assert_eq!(sheet.auto_filter.as_ref(), Some(&filter));
    assert!(sheet.is_row_hidden(3).unwrap());
    assert!(!sheet.is_row_hidden(2).unwrap());
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn a_filtered_sheet_gets_one_filter_database_name_that_follows_its_filter() {
    use ironcalc_base::types::{AutoFilter, DefinedName};
    let mut model = new_empty_model();
    model.add_sheet("My Sheet").unwrap();
    let sheet_ids: Vec<u32> = model
        .workbook
        .worksheets
        .iter()
        .map(|sheet| sheet.sheet_id)
        .collect();
    // A stale one, as a file may hold, and one of a sheet without a filter.
    for (sheet_id, formula) in [
        (sheet_ids[1], "'My Sheet'!$A$1:$A$2"),
        (sheet_ids[0], "Sheet1!$C$1:$C$9"),
    ] {
        model.workbook.defined_names.push(DefinedName {
            name: "_xlnm._FilterDatabase".to_string(),
            formula: formula.to_string(),
            sheet_id: Some(sheet_id),
            attributes: Vec::new(),
        });
    }
    let filter = AutoFilter {
        first_row: 2,
        first_column: 1,
        last_row: 8,
        last_column: 2,
        columns: Vec::new(),
        filtered_rows: Vec::new(),
        kept_rows: Vec::new(),
        sort_state: None,
        extensions: String::new(),
    };
    model.set_auto_filter(1, Some(filter)).unwrap();
    model.evaluate();
    let temp_file_name = "temp_file_test_filter_database.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let file = fs::File::open(temp_file_name).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut book = String::new();
    std::io::Read::read_to_string(&mut archive.by_name("xl/workbook.xml").unwrap(), &mut book)
        .unwrap();
    assert_eq!(book.matches("_xlnm._FilterDatabase").count(), 2, "{book}");
    assert!(
        book.contains(
            r#"<definedName name="_xlnm._FilterDatabase" localSheetId="1" hidden="1">&apos;My Sheet&apos;!$A$2:$B$8</definedName>"#
        ),
        "{book}"
    );
    assert!(book.contains("Sheet1!$C$1:$C$9"), "{book}");

    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    let names: Vec<(&str, Option<u32>)> = model
        .workbook
        .defined_names
        .iter()
        .map(|name| (name.name.as_str(), name.sheet_id))
        .collect();
    assert_eq!(names, [("_xlnm._FilterDatabase", Some(sheet_ids[0]))]);
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn the_attributes_of_a_name_are_read_as_they_were_written() {
    use ironcalc_base::types::DefinedName;

    let mut model = new_empty_model();
    let attributes = [
        ("comment", "a < \"b\" & 'c'\n_x000a_d"),
        ("hidden", "1"),
        ("workbookParameter", "true"),
    ];
    model.workbook.defined_names.push(DefinedName {
        name: "Rate".to_string(),
        formula: "Sheet1!$A$1".to_string(),
        sheet_id: None,
        attributes: attributes
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .to_vec(),
    });
    let temp_file_name = "temp_file_test_name_attributes.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let read = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    fs::remove_file(temp_file_name).unwrap();
    assert_eq!(read.workbook.defined_names, model.workbook.defined_names);
}

#[test]
fn the_name_of_a_macro_is_written_as_a_plain_one() {
    use ironcalc_base::types::DefinedName;

    let mut model = new_empty_model();
    let attributes = [
        ("function", "1"),
        ("vbProcedure", "1"),
        ("xlm", "1"),
        ("functionGroupId", "14"),
        ("shortcutKey", "k"),
        ("comment", "kept"),
    ];
    model.workbook.defined_names.push(DefinedName {
        name: "Rate".to_string(),
        formula: "Sheet1!$A$1".to_string(),
        sheet_id: None,
        attributes: attributes
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .to_vec(),
    });
    let temp_file_name = "temp_file_test_name_of_a_macro.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let read = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    fs::remove_file(temp_file_name).unwrap();
    assert_eq!(
        read.workbook.defined_names[0].attributes,
        [("comment".to_string(), "kept".to_string())]
    );
}

#[test]
fn a_name_scoped_to_a_sheet_the_workbook_lacks_is_left_out() {
    use ironcalc_base::types::DefinedName;

    let mut model = new_empty_model();
    for (name, sheet_id) in [("Kept", None), ("Orphan", Some(99))] {
        model.workbook.defined_names.push(DefinedName {
            name: name.to_string(),
            formula: "Sheet1!$A$1".to_string(),
            sheet_id,
            attributes: Vec::new(),
        });
    }
    let temp_file_name = "temp_file_test_orphan_name.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    fs::remove_file(temp_file_name).unwrap();
    let names: Vec<&str> = model
        .workbook
        .defined_names
        .iter()
        .map(|name| name.name.as_str())
        .collect();
    assert_eq!(names, ["Kept"]);
}

#[test]
fn a_name_reads_no_sheet_the_exported_workbook_lacks() {
    use ironcalc_base::types::DefinedName;

    let mut model = new_empty_model();
    // Only a file gives a name such a formula.
    for (name, formula) in [
        ("Auto_Open", "Macro1!$A$1"),
        ("Both", "SUM(sheet1!$A$1:$A$2,'My Macros'!$B$1)"),
        ("List", "Sheet1!$A$1,Macro1!$A$1"),
        ("Other", "[1]Macro1!$A$1"),
        ("Text", "\"Macro1!$A$1\""),
    ] {
        model.new_defined_name(name, None, "Sheet1!$A$1").unwrap();
        let added = model.workbook.defined_names.last_mut().unwrap();
        added.formula = formula.to_string();
    }
    // A caller that writes into a file with other sheets keeps them.
    let names: Vec<&DefinedName> = model.workbook.defined_names.iter().take(1).collect();
    let kept = get_defined_name_formulas(&model.workbook, &names, &|_| true);
    assert_eq!(kept, ["Macro1!$A$1"]);

    let temp_file_name = "temp_file_test_name_of_a_missing_sheet.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    fs::remove_file(temp_file_name).unwrap();
    let formulas: Vec<&str> = model
        .workbook
        .defined_names
        .iter()
        .map(|name| name.formula.as_str())
        .collect();
    assert_eq!(
        formulas,
        [
            "#REF!",
            "SUM(Sheet1!$A$1:$A$2,#REF!)",
            "Sheet1!$A$1,#REF!",
            "[1]Macro1!$A$1",
            "\"Macro1!$A$1\"",
        ]
    );
}

#[test]
fn shown_grid_lines_and_headers_write_no_attribute() {
    let model = new_empty_model();
    let temp_file_name = "temp_file_test_shown_grid_lines_and_headers.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let file = fs::File::open(temp_file_name).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut sheet = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
        &mut sheet,
    )
    .unwrap();
    assert!(!sheet.contains("showGridLines"));
    assert!(!sheet.contains("showRowColHeaders"));
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn frozen_rows_and_columns() {
    let mut model = new_empty_model();
    model.set_frozen_rows(0, 23).unwrap();
    model.set_frozen_columns(0, 42).unwrap();
    model.evaluate();
    let temp_file_name = "temp_file_test_frozen_rows_and_columns.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    assert_eq!(model.get_frozen_rows_count(0).unwrap(), 23);
    assert_eq!(model.get_frozen_columns_count(0).unwrap(), 42);
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn test_formulas() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "5.5".to_string()).unwrap();
    model.set_user_input(0, 2, 1, "6.5".to_string()).unwrap();
    model.set_user_input(0, 3, 1, "7.5".to_string()).unwrap();

    model.set_user_input(0, 1, 2, "=A1*2".to_string()).unwrap();
    model.set_user_input(0, 2, 2, "=A2*2".to_string()).unwrap();
    model.set_user_input(0, 3, 2, "=A3*2".to_string()).unwrap();
    model
        .set_user_input(0, 4, 2, "=SUM(A1:B3)".to_string())
        .unwrap();

    model.evaluate();
    let temp_file_name = "temp_file_test_formulas.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();

    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    assert_eq!(model.get_formatted_cell_value(0, 1, 2).unwrap(), "11");
    assert_eq!(model.get_formatted_cell_value(0, 2, 2).unwrap(), "13");
    assert_eq!(model.get_formatted_cell_value(0, 3, 2).unwrap(), "15");
    assert_eq!(model.get_formatted_cell_value(0, 4, 2).unwrap(), "58.5");
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn test_sheets() {
    let mut model = new_empty_model();
    model.add_sheet("With space").unwrap();
    // xml escaped
    model.add_sheet("Tango & Cash").unwrap();
    model.add_sheet("你好世界").unwrap();

    // noop
    model.evaluate();

    let temp_file_name = "temp_file_test_sheets.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();

    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    assert_eq!(
        model.workbook.get_worksheet_names(),
        vec!["Sheet1", "With space", "Tango & Cash", "你好世界"]
    );
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn test_move_sheet_order_roundtrips() {
    let mut model = new_empty_model();
    model.add_sheet("Second").unwrap();
    model.add_sheet("Third").unwrap();
    // A cross-sheet reference so we can confirm it survives the reorder + save.
    model.set_user_input(1, 1, 1, "42".to_string()).unwrap(); // Second!A1
    model
        .set_user_input(0, 1, 1, "=Second!A1".to_string())
        .unwrap(); // Sheet1!A1

    // Reorder: Sheet1 goes to the end.
    model.move_sheet(0, 2).unwrap();
    assert_eq!(
        model.workbook.get_worksheet_names(),
        vec!["Second", "Third", "Sheet1"]
    );

    let temp_file_name = "temp_file_test_move_sheet_order.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();

    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    // The saved order is preserved on reload.
    assert_eq!(
        model.workbook.get_worksheet_names(),
        vec!["Second", "Third", "Sheet1"]
    );
    // Sheet1 (now index 2) still resolves its reference to Second by name.
    assert_eq!(model.get_formatted_cell_value(2, 1, 1).unwrap(), "42");
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn test_named_styles() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "5.5".to_string()).unwrap();
    let mut style = model.get_style_for_cell(0, 1, 1).unwrap();
    style.font.b = true;
    style.font.i = true;
    let e = model.workbook.styles.create_named_style(
        "bold & italics",
        &style,
        StyleIncludes::default(),
    );
    assert!(e.is_ok());
    assert!(model
        .set_cell_style_by_name(0, 1, 1, "bold & italics")
        .is_ok());

    // noop
    model.evaluate();

    let temp_file_name = "temp_file_test_named_styles.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();

    let mut model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    assert!(model
        .workbook
        .styles
        .get_style_index_by_name("bold & italics")
        .is_ok());
    // After the roundtrip the style record must still include every formatting
    // category (in cellStyleXfs absent apply* attributes mean "included";
    // exporting applyX="0" would make Excel treat the style as empty).
    let cell_style = model
        .workbook
        .styles
        .cell_styles
        .iter()
        .find(|cs| cs.name == "bold & italics")
        .unwrap();
    let record = &model.workbook.styles.cell_style_xfs[cell_style.xf_id as usize];
    assert!(record.apply_number_format);
    assert!(record.apply_font);
    assert!(record.apply_fill);
    assert!(record.apply_border);
    assert!(record.apply_alignment);
    assert!(record.apply_protection);

    // The cell is still linked to the named style: updating it restyles the cell
    let mut style = model.get_named_style("bold & italics").unwrap();
    assert!(style.font.b);
    style.font.u = FontUnderline::Single;
    model
        .update_named_style(
            "bold & italics",
            "bold & italics",
            &style,
            StyleIncludes::default(),
        )
        .unwrap();
    assert_eq!(
        model.get_style_for_cell(0, 1, 1).unwrap().font.u,
        FontUnderline::Single
    );
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn test_existing_file() {
    let file_name = "existing_file.xlsx";
    fs::File::create(file_name).unwrap();

    assert_eq!(
        save_to_xlsx(&new_empty_model(), file_name),
        Err(XlsxError::IO(
            "file existing_file.xlsx already exists".to_string()
        )),
    );

    fs::remove_file(file_name).unwrap();
}

#[test]
fn test_defined_name_lambda_exports_excel_prefixes() {
    let mut model = new_empty_model();
    model
        .new_defined_name("cal_year", None, "Sheet1!$A$1")
        .unwrap();
    model
        .new_defined_name(
            "month_start",
            None,
            "LAMBDA(mo,LET(anchor,DATE(cal_year,mo,1),anchor+1))",
        )
        .unwrap();
    model.set_user_input(0, 1, 1, "2024".to_string()).unwrap();
    model
        .set_user_input(0, 2, 1, "=month_start(3)".to_string())
        .unwrap();
    // reference value computed without defined names
    model
        .set_user_input(0, 3, 1, "=DATE(2024,3,1)+1".to_string())
        .unwrap();
    model.evaluate();
    let expected_value = model.get_cell_value_by_index(0, 3, 1).unwrap();
    assert_eq!(
        model.get_cell_value_by_index(0, 2, 1).unwrap(),
        expected_value
    );

    let temp_file_name = "temp_file_test_defined_name_lambda.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();

    // The workbook part must store the formula in Excel's form: future
    // functions prefixed with `_xlfn.` and lambda/let variables with `_xlpm.`.
    let file = fs::File::open(temp_file_name).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut workbook_xml = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("xl/workbook.xml").unwrap(),
        &mut workbook_xml,
    )
    .unwrap();
    drop(archive);
    assert!(
        workbook_xml.contains(
            "_xlfn.LAMBDA(_xlpm.mo,_xlfn.LET(_xlpm.anchor,DATE(cal_year,_xlpm.mo,1),_xlpm.anchor+1))"
        ),
        "workbook.xml does not contain the Excel form of the defined name: {workbook_xml}"
    );
    // The plain range name is stored untouched.
    assert!(workbook_xml.contains("<definedName name=\"cal_year\">Sheet1!$A$1</definedName>"));

    // And the file round-trips: the lambda still evaluates and the defined
    // name displays without the prefixes.
    let model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    assert_eq!(
        model.get_cell_value_by_index(0, 2, 1).unwrap(),
        expected_value
    );
    let defined_names = model.get_defined_name_list();
    let month_start = defined_names
        .iter()
        .find(|(name, ..)| name == "month_start")
        .unwrap();
    assert_eq!(
        month_start.2,
        "LAMBDA(mo,LET(anchor,DATE(cal_year,mo,1),anchor+1))"
    );
    fs::remove_file(temp_file_name).unwrap();
}

#[test]
fn functions_are_saved_with_the_prefix_excel_expects() {
    let formulas = [
        ("FORECAST.LINEAR(4,B1:B3,C1:C3)", "_xlfn."),
        ("DAYS(10,3)", "_xlfn."),
        ("GAUSS(1)", "_xlfn."),
        ("GAMMA.DIST(1,2,3,TRUE)", "_xlfn."),
        ("CEILING(2.5,1)", ""),
        ("GAMMALN(4)", ""),
        ("ISO.CEILING(2.5)", ""),
    ];
    let mut model = new_empty_model();
    for (row, value) in [(1, "1"), (2, "2"), (3, "4")] {
        for column in [2, 3] {
            model
                .set_user_input(0, row, column, value.to_string())
                .unwrap();
        }
    }
    for (row, (formula, _)) in (1..).zip(formulas) {
        model
            .set_user_input(0, row, 1, format!("={formula}"))
            .unwrap();
    }
    model.evaluate();

    let temp_file_name = "temp_file_test_function_prefixes.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let file = fs::File::open(temp_file_name).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut sheet_xml = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("xl/worksheets/sheet1.xml").unwrap(),
        &mut sheet_xml,
    )
    .unwrap();
    drop(archive);
    let loaded = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    fs::remove_file(temp_file_name).unwrap();

    for (row, (formula, prefix)) in (1..).zip(formulas) {
        assert!(
            sheet_xml.contains(&format!(">{prefix}{formula}</f>")),
            "{prefix}{formula} is not in {sheet_xml}"
        );
        assert_eq!(
            loaded.get_cell_formula(0, row, 1).unwrap(),
            Some(format!("={formula}"))
        );
    }
}

#[test]
fn unevaluated_formula_is_an_error_not_a_panic() {
    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "=1+1".to_string()).unwrap();
    let saved = crate::export::save_xlsx_to_writer(&model, std::io::Cursor::new(Vec::new()));
    assert!(matches!(saved, Err(XlsxError::IO(_))));
}

#[test]
fn written_worksheet_matches_the_saved_part() {
    use std::io::Read;

    let mut model = new_empty_model();
    model.set_user_input(0, 1, 1, "=1+1".to_string()).unwrap();
    model.set_user_input(0, 3, 2, "text".to_string()).unwrap();
    model.evaluate();
    let saved = crate::export::save_xlsx_to_writer(&model, std::io::Cursor::new(Vec::new()))
        .unwrap()
        .into_inner();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(saved)).unwrap();
    let mut part = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut part)
        .unwrap();

    let mut written = Vec::new();
    crate::export::write_worksheet_xml(
        &mut written,
        &model.workbook.worksheets[0],
        &model.parsed_formulas[0],
        &HashSet::new(),
        &model.workbook.worksheets[0].conditional_formatting,
        "A1:B3",
        true,
        crate::export::ValueMetadata::Dropped,
    )
    .unwrap();
    assert_eq!(String::from_utf8(written).unwrap(), part);
    assert!(part.contains(r#"<c r="A1"><f>1+1</f><v>2</v></c>"#));
}

#[test]
fn a_shared_string_item_is_escaped() {
    assert_eq!(
        crate::export::get_shared_string_item_xml("a<b & \u{1}"),
        "<si><t>a&lt;b &amp; _x0001_</t></si>"
    );
}

#[test]
fn a_shared_string_item_with_white_space_at_an_end_preserves_it() {
    for (text, written) in [
        (" a", " a"),
        ("a ", "a "),
        ("\ta", "&#x9;a"),
        ("a\n", "a&#xA;"),
        ("\ra", "&#xD;a"),
        ("  ", "  "),
    ] {
        assert_eq!(
            crate::export::get_shared_string_item_xml(text),
            format!("<si><t xml:space=\"preserve\">{written}</t></si>")
        );
    }
    for text in ["", "a b", "a\nb"] {
        assert!(!crate::export::get_shared_string_item_xml(text).contains("xml:space"));
    }
}

#[test]
fn the_style_items_after_the_existing_ones_end_each_list() {
    let mut model = new_empty_model();
    let before = StyleItemCounts {
        num_fmts: model.workbook.styles.num_fmts.len(),
        fonts: model.workbook.styles.fonts.len(),
        fills: model.workbook.styles.fills.len(),
        borders: model.workbook.styles.borders.len(),
        cell_xfs: model.workbook.styles.cell_xfs.len(),
        dxfs: model.workbook.styles.dxfs.len(),
    };
    assert_eq!(
        get_style_items_xml(&model.workbook.styles, before),
        StyleItems::default()
    );
    let mut style = Style::default();
    style.font.b = true;
    style.fill.color = ironcalc_base::types::Color::Rgb("#FF0000".to_string());
    style.num_fmt = "0.000\" kg\"".to_string();
    model.set_cell_style(0, 1, 1, &style).unwrap();
    model.workbook.styles.dxfs.push(Dxf {
        num_fmt: Some(NumFmt {
            num_fmt_id: 164,
            format_code: "0.0".to_string(),
        }),
        ..Dxf::default()
    });

    let items = get_style_items_xml(&model.workbook.styles, before);
    let styles = crate::export::get_package_parts(&model, crate::export::LoadCalculation::AsSet, &|_| false)
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == "xl/styles.xml")
        .unwrap()
        .1;
    assert!(items.num_fmts.starts_with("<numFmt "));
    assert!(items.dxfs.starts_with("<dxf>"));
    for (items, end) in [
        (&items.num_fmts, "</numFmts>"),
        (&items.fonts, "</fonts>"),
        (&items.fills, "</fills>"),
        (&items.borders, "</borders>"),
        (&items.cell_xfs, "</cellXfs>"),
        (&items.dxfs, "</dxfs>"),
    ] {
        if !items.is_empty() {
            assert!(styles.contains(&format!("{items}{end}")), "{items}");
        }
    }
    assert!(items.fonts.contains("<b/>"));
    assert!(!items.fonts.contains("  "), "{}", items.fonts);
    assert!(items.fills.contains("<fgColor rgb=\"FFFF0000\"/>"));
    assert_eq!(items.borders, "");
}

#[test]
fn a_run_of_the_same_formula_is_written_as_a_shared_formula() {
    let mut model = new_empty_model();
    for row in 1..=6 {
        model.set_user_input(0, row, 1, row.to_string()).unwrap();
        model
            .set_user_input(0, row, 2, format!("=A{row}*2"))
            .unwrap();
        model
            .set_user_input(0, row, 3, format!("=SUM(A$1:A{row})"))
            .unwrap();
    }
    model.set_user_input(0, 4, 2, "=A4*3".to_string()).unwrap();
    model.set_user_input(0, 5, 3, "=B5".to_string()).unwrap();
    model.evaluate();

    let mut written = Vec::new();
    crate::export::write_worksheet_xml(
        &mut written,
        &model.workbook.worksheets[0],
        &model.parsed_formulas[0],
        &HashSet::new(),
        &model.workbook.worksheets[0].conditional_formatting,
        "A1:C6",
        true,
        crate::export::ValueMetadata::Dropped,
    )
    .unwrap();
    let part = String::from_utf8(written).unwrap();
    assert!(part.contains(r#"<f t="shared" ref="B1:B3" si="0">A1*2</f>"#));
    assert!(part.contains(r#"<c r="B2"><f t="shared" si="0"/><v>4</v></c>"#));
    assert!(part.contains(r#"<c r="B4"><f>A4*3</f><v>12</v></c>"#));
    assert!(part.contains(r#"<f t="shared" ref="B5:B6" si="2">A5*2</f>"#));
    assert!(part.contains(r#"<f t="shared" ref="C1:C4" si="1">SUM(A$1:A1)</f>"#));
    assert!(part.contains(r#"<c r="C5"><f>B5</f><v>10</v></c>"#));

    let temp_file_name = "temp_file_test_shared_formulas.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let reopened = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    fs::remove_file(temp_file_name).unwrap();
    for row in 1..=6 {
        for column in 1..=3 {
            assert_eq!(
                reopened.get_cell_formula(0, row, column).unwrap(),
                model.get_cell_formula(0, row, column).unwrap(),
                "formula at {row},{column}"
            );
            assert_eq!(
                reopened.get_formatted_cell_value(0, row, column).unwrap(),
                model.get_formatted_cell_value(0, row, column).unwrap(),
                "value at {row},{column}"
            );
        }
    }
}

#[test]
fn chosen_rows_are_written_with_the_caller_s_shared_formulas() {
    use crate::export::SharedFormula;
    use ironcalc_base::types::Row;

    let mut model = new_empty_model();
    for row in 1..=4 {
        model.set_user_input(0, row, 1, row.to_string()).unwrap();
        model
            .set_user_input(0, row, 2, format!("=A{row}*2"))
            .unwrap();
    }
    model.evaluate();
    let mut worksheet = model.workbook.worksheets[0].clone();
    worksheet.rows.push(Row {
        r: 7,
        height: 30.0,
        has_height: true,
        custom_format: false,
        custom_height: true,
        s: 0,
        hidden: true,
    });

    let mut written = Vec::new();
    crate::export::write_rows_xml(
        &mut written,
        &worksheet,
        &model.parsed_formulas[0],
        &HashSet::new(),
        &crate::export::row_styles(&worksheet),
        &[2, 3, 7],
        |row, column| match (row, column) {
            (2, 2) => SharedFormula::Anchor {
                si: 5,
                last_row: 9,
                last_column: 3,
            },
            _ => SharedFormula::No,
        },
        crate::export::ValueMetadata::Dropped,
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(written).unwrap(),
        concat!(
            r#"<row r="2"><c r="A2"><v>2</v></c><c r="B2"><f t="shared" ref="B2:C9" si="5">A2*2</f><v>4</v></c></row>"#,
            r#"<row r="3"><c r="A3"><v>3</v></c><c r="B3"><f>A3*2</f><v>6</v></c></row>"#,
            r#"<row r="7" s="0" ht="30" customHeight="1" customFormat="0" hidden="1"></row>"#,
        )
    );
}

#[test]
fn a_typed_link_under_a_shared_formula_is_written_without_a_value() {
    use crate::export::SharedFormula;

    let mut model = new_empty_model();
    for row in 2..=3 {
        model
            .set_user_input(0, row, 2, format!("=[1]Sheet1!A{row}"))
            .unwrap();
    }
    model.evaluate();
    let worksheet = &model.workbook.worksheets[0];
    let mut written = Vec::new();
    crate::export::write_rows_xml(
        &mut written,
        worksheet,
        &model.parsed_formulas[0],
        &HashSet::new(),
        &crate::export::row_styles(worksheet),
        &[2, 3],
        |row, _| match row {
            2 => SharedFormula::Anchor {
                si: 5,
                last_row: 3,
                last_column: 2,
            },
            _ => SharedFormula::Follower { si: 5 },
        },
        crate::export::ValueMetadata::Dropped,
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(written).unwrap(),
        concat!(
            r#"<row r="2"><c r="B2"><f t="shared" ref="B2:B3" si="5">[1]Sheet1!A2</f></c></row>"#,
            r#"<row r="3"><c r="B3"><f t="shared" si="5"/></c></row>"#,
        )
    );
}

#[test]
fn a_row_entry_without_a_height_is_written_without_ht() {
    use ironcalc_base::types::Row;

    let model = new_empty_model();
    let mut worksheet = model.workbook.worksheets[0].clone();
    let entry = |r, has_height, custom_format, hidden| Row {
        r,
        height: 16.0,
        has_height,
        custom_format,
        custom_height: false,
        s: if custom_format { 3 } else { 0 },
        hidden,
    };
    worksheet.rows = vec![
        entry(7, false, false, true),
        entry(8, false, true, false),
        entry(9, true, false, false),
    ];
    let mut written = Vec::new();
    crate::export::write_rows_xml(
        &mut written,
        &worksheet,
        &[],
        &HashSet::new(),
        &crate::export::row_styles(&worksheet),
        &[7, 8, 9],
        |_, _| crate::export::SharedFormula::No,
        crate::export::ValueMetadata::Dropped,
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(written).unwrap(),
        concat!(
            r#"<row r="7" s="0" customHeight="0" customFormat="0" hidden="1"></row>"#,
            r#"<row r="8" s="3" customHeight="0" customFormat="1"></row>"#,
            r#"<row r="9" s="0" ht="16" customHeight="0" customFormat="0"></row>"#,
        )
    );
}

#[test]
fn columns_moved_past_the_last_column_are_written_inside_the_sheet() {
    use ironcalc_base::types::Col;

    let mut model = new_empty_model();
    let width = |min, max| Col {
        min,
        max,
        width: 20.0,
        custom_width: true,
        style: None,
        hidden: false,
    };
    model.workbook.worksheets[0].cols = vec![width(2, 16_383), width(16_384, 16_384)];
    model.insert_columns(0, 1, 2).unwrap();
    model.evaluate();
    let mut written = Vec::new();
    crate::export::write_worksheet_xml(
        &mut written,
        &model.workbook.worksheets[0],
        &model.parsed_formulas[0],
        &HashSet::new(),
        &model.workbook.worksheets[0].conditional_formatting,
        "A1",
        true,
        crate::export::ValueMetadata::Dropped,
    )
    .unwrap();
    let written = String::from_utf8(written).unwrap();
    assert!(
        written.contains(r#"<cols><col min="4" max="16384" width="20" customWidth="1"/></cols>"#),
        "{written}"
    );
}

#[test]
fn column_ranges_starting_before_the_first_column_are_written_from_column_one() {
    use ironcalc_base::types::Col;

    let mut model = new_empty_model();
    let width = |min, max, width| Col {
        min,
        max,
        width,
        custom_width: true,
        style: None,
        hidden: false,
    };
    model.workbook.worksheets[0].cols = vec![width(-3, 2, 20.0), width(-9, 0, 30.0)];
    model.evaluate();
    let mut written = Vec::new();
    crate::export::write_worksheet_xml(
        &mut written,
        &model.workbook.worksheets[0],
        &model.parsed_formulas[0],
        &HashSet::new(),
        &model.workbook.worksheets[0].conditional_formatting,
        "A1",
        true,
        crate::export::ValueMetadata::Dropped,
    )
    .unwrap();
    let written = String::from_utf8(written).unwrap();
    assert!(
        written.contains(r#"<cols><col min="1" max="2" width="20" customWidth="1"/></cols>"#),
        "{written}"
    );
}

// The `@` is written as `_xlfn.SINGLE` in a dynamic array, whose import adds none: without it
// the reopened formula adds the whole row XLOOKUP returns instead of its C1.
#[test]
fn an_intersection_in_a_dynamic_array_survives_save_and_load() {
    let mut model = new_empty_model();
    for (index, key) in ["a", "b", "c"].iter().enumerate() {
        let row = index as i32 + 1;
        model.set_user_input(0, row, 1, key.to_string()).unwrap();
        for column in 2..=4 {
            let value = row * 10 + column - 2;
            model
                .set_user_input(0, row, column, value.to_string())
                .unwrap();
        }
    }
    let formula = "=B1:B3+@XLOOKUP(\"a\",A1:A3,B1:D3)";
    model.set_user_input(0, 5, 3, formula.to_string()).unwrap();
    model.evaluate();
    let temp_file_name = "temp_file_test_intersection_in_dynamic_array.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let mut model = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    fs::remove_file(temp_file_name).unwrap();
    model.evaluate();
    assert_eq!(
        model.get_cell_formula(0, 5, 3).unwrap(),
        Some(formula.to_string())
    );
    for (row, value) in [(5, "21"), (6, "31"), (7, "41")] {
        assert_eq!(model.get_formatted_cell_value(0, row, 3).unwrap(), value);
    }
    assert_eq!(model.get_formatted_cell_value(0, 5, 4).unwrap(), "");
}

// A one-cell formula as a file writes it and the import reads it. Typed in, a call whose result
// shape the parser cannot know is stored as a one-cell dynamic array instead.
fn as_single_formula(
    sheet: &mut ironcalc_base::types::Worksheet,
    row: i32,
    column: i32,
    v: ironcalc_base::types::FormulaValue,
) {
    let f = sheet
        .sheet_data
        .get(row, column)
        .unwrap()
        .get_formula()
        .unwrap();
    sheet.sheet_data.insert(
        row,
        column,
        ironcalc_base::types::Cell::CellFormula { f, s: 0, v },
    );
}

#[test]
fn cached_unknown_function_values_export_with_their_formula_and_type() {
    use ironcalc_base::{expressions::token::Error, types::FormulaValue, Model};

    let mut seed = new_empty_model();
    seed.set_user_input(0, 1, 1, "10".to_string()).unwrap();
    seed.set_user_input(0, 1, 2, "=COPILOT(\"x\",A1)".to_string())
        .unwrap();
    seed.set_user_input(0, 1, 3, "=BDP(\"IBM US Equity\",\"PX_LAST\")".to_string())
        .unwrap();
    seed.set_user_input(0, 1, 4, "=CIQ(\"IBM\",\"IQ_REV\")".to_string())
        .unwrap();
    seed.set_user_input(0, 1, 5, "=MYFLAG(A1)".to_string())
        .unwrap();
    seed.set_user_input(0, 1, 6, "=MYARRAY(A1)".to_string())
        .unwrap();

    let mut book = seed.workbook;
    let sheet = &mut book.worksheets[0];
    as_single_formula(sheet, 1, 2, FormulaValue::Text("Summary".to_string()));
    as_single_formula(sheet, 1, 3, FormulaValue::Number(185.5));
    as_single_formula(
        sheet,
        1,
        4,
        FormulaValue::error(Error::NA, "Sheet1!D1".to_string(), "#N/A".to_string()),
    );
    as_single_formula(sheet, 1, 5, FormulaValue::Boolean(true));
    // F1 stays the one-cell dynamic array it was typed as, as a file with cm="1" holds it.
    let array = sheet.sheet_data.get_mut(1, 6).unwrap();
    *array.formula_value_mut().unwrap() = FormulaValue::Number(2.0);

    let mut model = Model::from_workbook(book, "en").unwrap();
    model.evaluate_opened().unwrap();

    let mut written = Vec::new();
    crate::export::write_worksheet_xml(
        &mut written,
        &model.workbook.worksheets[0],
        &model.parsed_formulas[0],
        &HashSet::new(),
        &model.workbook.worksheets[0].conditional_formatting,
        "A1",
        true,
        crate::export::ValueMetadata::Dropped,
    )
    .unwrap();
    let written = String::from_utf8(written).unwrap();
    assert!(
        written.contains(r#"<c r="B1" t="str"><f>COPILOT(&quot;x&quot;,A1)</f><v>Summary</v></c>"#),
        "{written}"
    );
    assert!(
        written.contains(
            r#"<c r="C1"><f>BDP(&quot;IBM US Equity&quot;,&quot;PX_LAST&quot;)</f><v>185.5</v></c>"#
        ),
        "{written}"
    );
    assert!(
        written.contains(
            r#"<c r="D1" t="e"><f>CIQ(&quot;IBM&quot;,&quot;IQ_REV&quot;)</f><v>#N/A</v></c>"#
        ),
        "{written}"
    );
    assert!(
        written.contains(r#"<c r="E1" t="b"><f>MYFLAG(A1)</f><v>1</v></c>"#),
        "{written}"
    );
    assert!(
        written
            .contains(r#"<c r="F1" cm="1"><f t="array" ref="F1:F1">MYARRAY(A1)</f><v>2</v></c>"#),
        "{written}"
    );
}

#[test]
fn cached_values_the_model_reads_as_errors_export_as_the_file_wrote_them() {
    use crate::export::ValueMetadata;
    use ironcalc_base::{
        expressions::token::Error,
        types::{FormulaValue, StoredKind},
        Model,
    };

    let mut seed = new_empty_model();
    for column in 1..=5 {
        seed.set_user_input(0, 1, column, format!("=BDP({column})"))
            .unwrap();
    }
    let mut book = seed.workbook;
    let read = |kind, ei, value, vm| {
        FormulaValue::read_as_error(kind, ei, "Sheet1!A1".to_string(), Some(value), vm)
    };
    let values = [
        read(StoredKind::Error, Error::ERROR, "#GETTING_DATA", None),
        read(StoredKind::Error, Error::CALC, "#VALUE!", Some("1")),
        read(StoredKind::Date, Error::NIMPL, "2024-01-31T00:00:00", None),
        read(StoredKind::SharedString, Error::NIMPL, "3", None),
        read(StoredKind::Error, Error::NA, "#N/A", None),
    ];
    let sheet = &mut book.worksheets[0];
    for (column, value) in (1..).zip(values) {
        as_single_formula(sheet, 1, column, value);
    }
    let mut model = Model::from_workbook(book, "en").unwrap();
    model.evaluate_opened().unwrap();

    let written = |value_metadata| {
        let mut written = Vec::new();
        crate::export::write_worksheet_xml(
            &mut written,
            &model.workbook.worksheets[0],
            &model.parsed_formulas[0],
            &HashSet::new(),
            &model.workbook.worksheets[0].conditional_formatting,
            "A1:E1",
            true,
            value_metadata,
        )
        .unwrap();
        String::from_utf8(written).unwrap()
    };
    let kept = written(ValueMetadata::Kept);
    for cell in [
        r#"<c r="A1" t="e"><f>BDP(1)</f><v>#GETTING_DATA</v></c>"#,
        r#"<c r="B1" t="e" vm="1"><f>BDP(2)</f><v>#VALUE!</v></c>"#,
        r#"<c r="C1" t="d"><f>BDP(3)</f><v>2024-01-31T00:00:00</v></c>"#,
        r#"<c r="D1" t="s"><f>BDP(4)</f><v>3</v></c>"#,
        r#"<c r="E1" t="e"><f>BDP(5)</f><v>#N/A</v></c>"#,
    ] {
        assert!(kept.contains(cell), "{cell} in {kept}");
    }
    // Without the file's metadata part the index would point nowhere.
    let dropped = written(ValueMetadata::Dropped);
    assert!(
        dropped.contains(r#"<c r="B1" t="e"><f>BDP(2)</f><v>#VALUE!</v></c>"#),
        "{dropped}"
    );
    assert!(!dropped.contains("vm="), "{dropped}");
}

#[test]
fn the_1904_date_system_round_trips_and_the_1900_one_writes_nothing() {
    use std::io::Read;

    use ironcalc_base::{cell::CellValue, types::DateSystem};

    for (date_system, serial) in [
        (DateSystem::Date1900, 43_831.0),
        (DateSystem::Date1904, 42_369.0),
    ] {
        let mut model = new_empty_model();
        model.workbook.settings.date_system = date_system;
        model
            .set_user_input(0, 1, 1, "1/1/2020".to_string())
            .unwrap();
        model.evaluate();
        let bytes = crate::export::save_xlsx_to_writer(&model, std::io::Cursor::new(Vec::new()))
            .unwrap()
            .into_inner();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes.as_slice())).unwrap();
        let mut part = String::new();
        archive
            .by_name("xl/workbook.xml")
            .unwrap()
            .read_to_string(&mut part)
            .unwrap();
        assert_eq!(
            part.contains(r#"<workbookPr date1904="1"/><bookViews>"#),
            date_system == DateSystem::Date1904,
            "{part}"
        );
        let reopened = crate::import::load_from_xlsx_bytes(&bytes, "model", "en", "UTC").unwrap();
        assert_eq!(reopened.settings.date_system, date_system);
        let model = Model::from_workbook(reopened, "en").unwrap();
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 1).unwrap(),
            CellValue::Number(serial)
        );
        assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "1/1/2020");
    }
}

#[test]
fn shrink_to_fit_and_every_vertical_alignment_round_trip() {
    use ironcalc_base::expressions::types::Area;
    use ironcalc_base::types::{Alignment, HorizontalAlignment, VerticalAlignment};
    use ironcalc_base::UserModel;

    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    let verticals = [
        VerticalAlignment::Top,
        VerticalAlignment::Center,
        VerticalAlignment::Bottom,
        VerticalAlignment::Justify,
        VerticalAlignment::Distributed,
    ];
    for (index, vertical) in verticals.iter().enumerate() {
        let column = index as i32 + 1;
        let area = Area { sheet: 0, row: 1, column, width: 1, height: 1 };
        model.update_range_style(&area, "alignment.vertical", &vertical.to_string()).unwrap();
    }
    let shrink = Area {
        sheet: 0,
        row: 1,
        column: 6,
        width: 1,
        height: 1,
    };
    model
        .update_range_style(&shrink, "alignment.shrink_to_fit", "true")
        .unwrap();
    let both = Area {
        sheet: 0,
        row: 1,
        column: 7,
        width: 1,
        height: 1,
    };
    model
        .update_range_style(&both, "alignment.wrap_text", "true")
        .unwrap();
    model
        .update_range_style(&both, "alignment.shrink_to_fit", "true")
        .unwrap();

    let bytes = crate::export::save_xlsx_to_writer(
        model.get_model(),
        std::io::Cursor::new(Vec::new()),
    )
    .unwrap()
    .into_inner();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes.as_slice())).unwrap();
    let mut part = String::new();
    use std::io::Read as _;
    archive
        .by_name("xl/styles.xml")
        .unwrap()
        .read_to_string(&mut part)
        .unwrap();
    assert!(part.contains("shrinkToFit=\"1\""), "{part}");
    assert!(part.contains("vertical=\"justify\""), "{part}");
    assert!(part.contains("vertical=\"distributed\""), "{part}");

    let reopened = crate::import::load_from_xlsx_bytes(&bytes, "model", "en", "UTC").unwrap();
    let model = Model::from_workbook(reopened, "en").unwrap();
    for (index, vertical) in verticals.iter().enumerate() {
        let style = model.get_style_for_cell(0, 1, index as i32 + 1).unwrap();
        assert_eq!(
            style.alignment,
            Some(Alignment {
                horizontal: HorizontalAlignment::General,
                vertical: vertical.clone(),
                wrap_text: false,
                shrink_to_fit: false,
                text_rotation: None
            })
        );
    }
    let style = model.get_style_for_cell(0, 1, 6).unwrap();
    assert_eq!(
        style.alignment,
        Some(Alignment {
            horizontal: HorizontalAlignment::General,
            vertical: VerticalAlignment::Bottom,
            wrap_text: false,
            shrink_to_fit: true,
            text_rotation: None
        })
    );
    let style = model.get_style_for_cell(0, 1, 7).unwrap();
    assert_eq!(
        style.alignment,
        Some(Alignment {
            horizontal: HorizontalAlignment::General,
            vertical: VerticalAlignment::Bottom,
            wrap_text: true,
            shrink_to_fit: true,
            text_rotation: None
        })
    );
}

#[test]
fn text_rotation_round_trip() {
    use ironcalc_base::expressions::types::Area;
    use ironcalc_base::types::Alignment;
    use ironcalc_base::UserModel;

    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    // 45 as-is, -45 as 135, up 90, down -90 as 180, stacked 255, kept 200.
    for (index, raw) in ["45", "135", "90", "180", "255", "200"]
        .iter()
        .enumerate()
    {
        let area = Area {
            sheet: 0,
            row: 1,
            column: index as i32 + 1,
            width: 1,
            height: 1,
        };
        model
            .update_range_style(&area, "alignment.text_rotation", raw)
            .unwrap();
    }
    assert_eq!(
        model.update_range_style(
            &Area {
                sheet: 0,
                row: 1,
                column: 7,
                width: 1,
                height: 1
            },
            "alignment.text_rotation",
            "sideways"
        ),
        Err("Invalid value for text rotation: 'sideways'.".to_string())
    );

    let bytes = crate::export::save_xlsx_to_writer(
        model.get_model(),
        std::io::Cursor::new(Vec::new()),
    )
    .unwrap()
    .into_inner();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes.as_slice())).unwrap();
    let mut part = String::new();
    use std::io::Read as _;
    archive
        .by_name("xl/styles.xml")
        .unwrap()
        .read_to_string(&mut part)
        .unwrap();
    for raw in ["45", "135", "90", "180", "255", "200"] {
        assert!(part.contains(&format!("textRotation=\"{raw}\"")), "{part}");
    }

    let reopened = crate::import::load_from_xlsx_bytes(&bytes, "model", "en", "UTC").unwrap();
    let model = Model::from_workbook(reopened, "en").unwrap();
    for (index, raw) in [45u16, 135, 90, 180, 255, 200].iter().enumerate() {
        let style = model.get_style_for_cell(0, 1, index as i32 + 1).unwrap();
        assert_eq!(
            style.alignment,
            Some(Alignment {
                text_rotation: Some(*raw),
                ..Default::default()
            }),
            "column {}",
            index + 1
        );
    }
}

// The `<c>` element of `cell` in a worksheet part.
fn cell_xml<'a>(part: &'a str, cell: &str) -> &'a str {
    let start = part.find(&format!("<c r=\"{cell}\"")).unwrap();
    let end = start + part[start..].find("</c>").unwrap();
    &part[start..end]
}

// Excel writes a typed formula that gives one value as a plain formula, and only one that may
// spill with cm="1" and t="array".
#[test]
fn typed_formulas_that_give_one_value_are_written_as_plain_formulas() {
    let mut model = new_empty_model();
    for (row, value) in [(1, "1"), (2, "7"), (3, "x")] {
        model.set_user_input(0, row, 3, value.to_string()).unwrap();
    }
    let plain = [
        "=INDIRECT(\"C2\")",
        "=CELL(\"type\",C2)",
        "=INFO(\"recalc\")",
        "=INDEX(C1:C3,2)",
        "=INDEX(C1:C3,MATCH(\"x\",C1:C3,0))",
        "=CHOOSE(1,INDIRECT(\"C2\"),C1)",
        "=INDIRECT(\"C2\")+1",
        "=OFFSET(C1,1,0)",
        "=ADDRESS(2,3)",
    ];
    for (row, formula) in (1..).zip(plain) {
        model
            .set_user_input(0, row, 1, formula.to_string())
            .unwrap();
    }
    let spilling = [
        "=SEQUENCE(1)",
        "=SEQUENCE(2)",
        "=INDIRECT(\"C1:C2\")",
        "=INDEX(C1:C3,0)",
    ];
    let spilling_columns = [5, 7, 9, 11];
    for (column, formula) in spilling_columns.into_iter().zip(spilling) {
        model
            .set_user_input(0, 1, column, formula.to_string())
            .unwrap();
    }
    model.evaluate();

    let mut written = Vec::new();
    crate::export::write_worksheet_xml(
        &mut written,
        &model.workbook.worksheets[0],
        &model.parsed_formulas[0],
        &HashSet::new(),
        &model.workbook.worksheets[0].conditional_formatting,
        "A1:K9",
        true,
        crate::export::ValueMetadata::Dropped,
    )
    .unwrap();
    let part = String::from_utf8(written).unwrap();
    for (row, formula) in (1..).zip(plain) {
        let cell = cell_xml(&part, &format!("A{row}"));
        assert!(cell.contains("<f>"), "{formula}: {cell}");
        assert!(!cell.contains("cm="), "{formula}: {cell}");
        assert!(!cell.contains("t=\"array\""), "{formula}: {cell}");
    }
    for (column, formula) in ["E", "G", "I", "K"].into_iter().zip(spilling) {
        let cell = cell_xml(&part, &format!("{column}1"));
        assert!(cell.contains(" cm=\"1\""), "{formula}: {cell}");
        assert!(cell.contains("<f t=\"array\""), "{formula}: {cell}");
    }

    let temp_file_name = "temp_file_test_typed_formulas_that_give_one_value.xlsx";
    save_to_xlsx(&model, temp_file_name).unwrap();
    let mut reopened = load_from_xlsx(temp_file_name, "en", "UTC", "en").unwrap();
    fs::remove_file(temp_file_name).unwrap();
    reopened.evaluate();
    let sheet = &reopened.workbook.worksheets[0];
    for (row, formula) in (1..).zip(plain) {
        assert!(
            sheet.cell(row, 1).unwrap().dynamic_range().is_none(),
            "{formula}"
        );
        assert_eq!(
            reopened.get_formatted_cell_value(0, row, 1).unwrap(),
            model.get_formatted_cell_value(0, row, 1).unwrap(),
            "{formula}"
        );
    }
    for (column, formula) in spilling_columns.into_iter().zip(spilling) {
        assert!(
            sheet.cell(1, column).unwrap().dynamic_range().is_some(),
            "{formula}"
        );
        for row in 1..=3 {
            assert_eq!(
                reopened.get_formatted_cell_value(0, row, column).unwrap(),
                model.get_formatted_cell_value(0, row, column).unwrap(),
                "{formula} at row {row}"
            );
        }
    }
}

fn worksheet_part(bytes: &[u8], name: &str) -> String {
    use std::io::Read as _;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut part = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut part)
        .unwrap();
    part
}

// The model keeps the structured references a file holds. This export writes no table
// parts, so it writes the ranges they read.
#[test]
fn structured_references_are_kept_and_exported_as_their_ranges() {
    let model = load_from_xlsx("tests/calc_test_no_export/tables.xlsx", "en", "UTC", "en").unwrap();
    for (row, column, formula) in [
        (2, 6, "=SUM(Table1[[#This Row],[Jan]:[Dec]])"),
        (3, 9, "=SUM(Table1[#This Row])"),
        (3, 10, "=SUM(Table1[#All])"),
        (3, 12, "=SUM(Table1[[#Data],[Jan]:[Mar]])"),
        (5, 2, "=SUBTOTAL(109,Table1[Feb])"),
        (9, 1, "=SUM(Table1[[#Totals],[Year]])"),
        (14, 6, "=SUM(Table1[#Totals])"),
        (15, 6, "=SUM(Table1[#Headers])"),
        (17, 6, "=SUM(Table1[#Data])"),
    ] {
        assert_eq!(
            model.get_cell_formula(0, row, column).unwrap().as_deref(),
            Some(formula),
            "{row},{column}"
        );
    }

    let bytes = crate::export::save_xlsx_to_writer(&model, std::io::Cursor::new(Vec::new()))
        .unwrap()
        .into_inner();
    let part = worksheet_part(&bytes, "xl/worksheets/sheet1.xml");
    assert!(!part.contains("Table1["), "{part}");
    assert!(part.contains("<f>SUM($A$1:$F$5)</f>"), "{part}");
    assert!(part.contains("<f>SUM($A$2:$F$4)</f>"), "{part}");
    assert!(part.contains("<f>SUBTOTAL(109,$B$2:$B$4)</f>"), "{part}");
}

// A table Sales over A1:B4 with Qty 10, 12 and 14, and Sales[Qty] summed in D1 to D3.
pub(super) fn sales_model() -> Model<'static> {
    let mut model = new_empty_model();
    for (row, (item, qty)) in (1..).zip([("Item", "Qty"), ("a", "10"), ("b", "12"), ("c", "14")]) {
        model.set_user_input(0, row, 1, item.to_string()).unwrap();
        model.set_user_input(0, row, 2, qty.to_string()).unwrap();
    }
    let columns = ["Item", "Qty"]
        .iter()
        .zip(1..)
        .map(|(name, id)| ironcalc_base::types::TableColumn {
            id,
            name: name.to_string(),
            ..Default::default()
        })
        .collect();
    let mut workbook = model.workbook;
    workbook.tables.insert(
        "Sales".to_string(),
        ironcalc_base::types::Table {
            name: "Sales".to_string(),
            display_name: "Sales".to_string(),
            sheet_name: "Sheet1".to_string(),
            reference: "A1:B4".to_string(),
            totals_row_count: 0,
            header_row_count: 1,
            header_row_dxf_id: None,
            data_dxf_id: None,
            totals_row_dxf_id: None,
            columns,
            style_info: Default::default(),
            has_filters: false,
        },
    );
    let mut model = Model::from_workbook(workbook, "en").unwrap();
    for row in 1..=3 {
        model
            .set_user_input(0, row, 4, "=SUM(Sales[Qty])".to_string())
            .unwrap();
    }
    for row in 2..=3 {
        model
            .set_user_input(0, row, 5, "=Sales[[#This Row],[Qty]]*2".to_string())
            .unwrap();
    }
    model.evaluate();
    model
}

// A name has no cell to take the sheet from, so the cells of the table tell theirs.
#[test]
fn a_name_that_reads_a_table_is_written_with_its_sheet_when_the_table_goes() {
    let mut model = sales_model();
    model
        .new_defined_name("sold", None, "=SUM(Sales[Qty])")
        .unwrap();
    let workbook = &model.workbook;
    let names: Vec<_> = workbook.defined_names.iter().collect();
    let written = |is_kept| get_defined_name_formulas(workbook, &names, &|_| is_kept);
    assert_eq!(written(true), ["SUM(Sales[Qty])"]);
    assert_eq!(written(false), ["SUM(Sheet1!$B$2:$B$4)"]);
}

// Written for a file that keeps the table, a formula naming it keeps its text, and is never
// shared with the cells below.
#[test]
fn a_formula_that_names_a_table_is_written_whole() {
    let model = sales_model();
    let mut written = Vec::new();
    crate::export::write_worksheet_xml(
        &mut written,
        &model.workbook.worksheets[0],
        &model.parsed_formulas[0],
        &HashSet::new(),
        &model.workbook.worksheets[0].conditional_formatting,
        "A1:E4",
        true,
        crate::export::ValueMetadata::Dropped,
    )
    .unwrap();
    let part = String::from_utf8(written).unwrap();
    for cell in ["D1", "D2", "D3"] {
        assert!(
            part.contains(&format!(
                r#"<c r="{cell}"><f>SUM(Sales[Qty])</f><v>36</v></c>"#
            )),
            "{part}"
        );
    }
    assert!(part.contains(r#"<c r="E2"><f>Sales[[#This Row],[Qty]]*2</f><v>20</v></c>"#));
    assert!(part.contains(r#"<c r="E3"><f>Sales[[#This Row],[Qty]]*2</f><v>24</v></c>"#));
    assert!(!part.contains("t=\"shared\""), "{part}");

    let bytes = crate::export::save_xlsx_to_writer(&model, std::io::Cursor::new(Vec::new()))
        .unwrap()
        .into_inner();
    let part = worksheet_part(&bytes, "xl/worksheets/sheet1.xml");
    assert!(!part.contains("Sales["), "{part}");
}

#[test]
fn text_results_with_white_space_at_an_end_preserve_it() {
    let mut model = new_empty_model();
    for (row, column, input) in [(1, 1, "=\" a \""), (2, 1, "=\"b\""), (1, 2, "=A1:A2")] {
        model
            .set_user_input(0, row, column, input.to_string())
            .unwrap();
    }
    model.evaluate();
    let bytes = crate::export::save_xlsx_to_writer(&model, std::io::Cursor::new(Vec::new()))
        .unwrap()
        .into_inner();
    let part = worksheet_part(&bytes, "xl/worksheets/sheet1.xml");
    // The formula, the anchor of the dynamic array and the cell it spills into.
    assert_eq!(part.matches("<v xml:space=\"preserve\"> a </v>").count(), 2);
    assert_eq!(part.matches("<v>b</v>").count(), 2);
}

// The `calcPr` written for a workbook whose file holds `calc_pr`.
fn calculation_settings_written(calc_pr: &str) -> String {
    use std::io::{Cursor, Read, Write};

    let bytes = crate::export::save_xlsx_to_writer(&new_empty_model(), Cursor::new(Vec::new()))
        .unwrap()
        .into_inner();
    let mut plain = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..plain.len() {
        let mut entry = plain.by_index(index).unwrap();
        if entry.is_dir() {
            continue;
        }
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        if entry.name() == "xl/workbook.xml" {
            assert!(text.contains("<calcPr/>"), "{text}");
            text = text.replacen("<calcPr/>", calc_pr, 1);
        }
        zip.start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    let workbook = crate::import::load_from_xlsx_bytes(&bytes, "model", "en", "UTC").unwrap();
    let model = Model::from_workbook(workbook, "en").unwrap();
    let saved = crate::export::save_xlsx_to_writer(&model, Cursor::new(Vec::new()))
        .unwrap()
        .into_inner();
    let part = worksheet_part(&saved, "xl/workbook.xml");
    let start = part.find("<calcPr").unwrap();
    let end = start + part[start..].find("/>").unwrap() + "/>".len();
    part[start..end].to_string()
}

#[test]
fn the_calculation_settings_round_trip_without_the_state_of_the_last_calculation() {
    let settings = r#"calcMode="autoNoTable" fullCalcOnLoad="1" refMode="R1C1" iterate="1" iterateCount="32767" iterateDelta="9.5E-6" fullPrecision="0" calcOnSave="0" concurrentCalc="0" concurrentManualCount="8" forceFullCalc="1""#;
    assert_eq!(
        calculation_settings_written(&format!(
            r#"<calcPr calcId="191029" calcCompleted="0" {settings}/>"#
        )),
        format!("<calcPr {settings}/>")
    );
    for plain in [
        "",
        "<calcPr/>",
        r#"<calcPr calcId="191029" calcMode="auto" iterateCount="100" iterateDelta="1E-3"/>"#,
        r#"<calcPr iterateCount="32768" iterateDelta="-1" refMode="&quot;" fullPrecision="no"/>"#,
        r#"<x:calcPr xmlns:x="urn:x" iterate="1"/>"#,
    ] {
        assert_eq!(calculation_settings_written(plain), "<calcPr/>", "{plain}");
    }
}

#[test]
fn the_first_calculation_settings_of_the_workbook_itself_are_the_ones_read() {
    let wrapped = r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Fallback><calcPr iterateCount="5"/></mc:Fallback></mc:AlternateContent>"#;
    let twice = r#"<calcPr iterate="1"/><calcPr iterateCount="7"/>"#;
    assert_eq!(
        calculation_settings_written(&format!("{wrapped}{twice}")),
        r#"<calcPr iterate="1"/>"#
    );
    assert_eq!(
        calculation_settings_written(r#"<calcPr iterateDelta="-0"/>"#),
        r#"<calcPr iterateDelta="0"/>"#
    );
}

#[test]
fn a_circular_error_is_written_as_0_and_asks_for_a_calculation() {
    let written = |cells: &[(i32, &str)]| {
        let mut model = new_empty_model();
        for (row, text) in cells {
            model.set_user_input(0, *row, 1, text.to_string()).unwrap();
        }
        model.evaluate();
        let zip = crate::export::save_xlsx_to_writer(&model, std::io::Cursor::new(Vec::new()));
        let mut archive = zip::ZipArchive::new(zip.unwrap()).unwrap();
        let mut part = |name: &str| {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut archive.by_name(name).unwrap(), &mut text).unwrap();
            text
        };
        (part("xl/worksheets/sheet1.xml"), part("xl/workbook.xml"))
    };
    let (sheet, workbook) = written(&[(1, "=A2"), (2, "=A1"), (3, "=IFERROR(A1,7)")]);
    assert!(
        sheet.contains(r#"<c r="A1"><f>A2</f><v>0</v></c>"#),
        "{sheet}"
    );
    assert!(
        sheet.contains(r#"<c r="A3"><f>IFERROR(A1,7)</f><v>7</v></c>"#),
        "{sheet}"
    );
    assert!(workbook.contains(r#"<calcPr fullCalcOnLoad="1"/>"#));
    let (sheet, workbook) = written(&[(1, "=1+\"a\"")]);
    assert!(sheet.contains("<v>#VALUE!</v>"), "{sheet}");
    assert!(workbook.contains("<calcPr/>"));
}

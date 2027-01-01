#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use crate::expressions::lexer::LexerMode;
use crate::expressions::parser::stringify::{to_excel_string, to_localized_string, to_rc_format};
use crate::expressions::parser::tests::utils::{new_parser, to_english_localized_string};
use crate::expressions::parser::Node;
use crate::expressions::types::CellReferenceRC;
use crate::expressions::utils::{number_to_column, parse_reference_a1};
use crate::language::get_language;
use crate::locale::get_locale;
use crate::types::{Table, TableColumn, TableStyleInfo};

fn create_test_table(
    table_name: &str,
    column_names: &[&str],
    cell_ref: &str,
    row_count: i32,
) -> HashMap<String, Table> {
    let mut table = HashMap::new();
    let mut columns = Vec::new();
    for (id, name) in column_names.iter().enumerate() {
        columns.push(TableColumn {
            id: id as u32,
            name: name.to_string(),
            ..Default::default()
        })
    }
    let init_cell = parse_reference_a1(cell_ref).unwrap();
    let start_row = init_cell.row;
    let start_column = number_to_column(init_cell.column).unwrap();
    let end_column = number_to_column(init_cell.column + column_names.len() as i32).unwrap();
    let end_row = start_row + row_count - 1;

    let area_ref = format!("{start_column}{start_row}:{end_column}{end_row}");

    table.insert(
        table_name.to_string(),
        Table {
            name: table_name.to_string(),
            display_name: table_name.to_string(),
            sheet_name: "Sheet One".to_string(),
            reference: area_ref,
            totals_row_count: 0,
            header_row_count: 1,
            header_row_dxf_id: None,
            data_dxf_id: None,
            columns,
            style_info: TableStyleInfo {
                ..Default::default()
            },
            totals_row_dxf_id: None,
            has_filters: false,
        },
    );
    table
}

#[test]
fn simple_table() {
    let worksheets = vec!["Sheet One".to_string(), "Second Sheet".to_string()];

    // This is a table A1:F3, the column F has a formula
    let column_names = ["Jan", "Feb", "Mar", "Apr", "Dec", "Year"];
    let row_count = 3;
    let tables = create_test_table("tblIncome", &column_names, "A1", row_count);

    let mut parser = new_parser(worksheets, vec![], tables);
    // Reference cell is 'Sheet One'!F2
    let cell_reference = CellReferenceRC {
        sheet: "Sheet One".to_string(),
        row: 2,
        column: 6,
    };

    let formula = "SUM(tblIncome[[#This Row],[Jan]:[Dec]])";
    let t = parser.parse(formula, &cell_reference);
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "SUM(tblIncome[[#This Row],[Jan]:[Dec]])"
    );

    // Cell A3
    let cell_reference = CellReferenceRC {
        sheet: "Sheet One".to_string(),
        row: 4,
        column: 1,
    };
    let formula = "SUBTOTAL(109, tblIncome[Jan])";
    let t = parser.parse(formula, &cell_reference);
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "SUBTOTAL(109,tblIncome[Jan])"
    );

    // Cell A3 in 'Second Sheet'
    let cell_reference = CellReferenceRC {
        sheet: "Second Sheet".to_string(),
        row: 4,
        column: 1,
    };
    let formula = "SUBTOTAL(109, tblIncome[Jan])";
    let t = parser.parse(formula, &cell_reference);
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "SUBTOTAL(109,tblIncome[Jan])"
    );
}

// A formula that does not parse is stored as written; reading that text back as R1C1 must
// fail again instead of stopping at the table name.
#[test]
fn table_references_that_do_not_parse_stay_parse_errors_in_r1c1() {
    let worksheets = vec!["Sheet One".to_string()];
    let tables = create_test_table("tblIncome", &["Jan", "Feb"], "A1", 3);
    let mut parser = new_parser(worksheets, vec![], tables);
    let cell_reference = CellReferenceRC {
        sheet: "Sheet One".to_string(),
        row: 5,
        column: 1,
    };
    for formula in [
        "Missing[Jan]",
        "tblIncome[[#Data],[#Totals],[Jan]]",
        "Missing[Jan]+B1",
    ] {
        let a1 = parser.parse(formula, &cell_reference);
        assert!(matches!(a1, Node::ParseErrorKind { .. }), "{formula}");
        let stored = to_rc_format(&a1);
        assert_eq!(stored, formula);

        parser.set_lexer_mode(LexerMode::R1C1);
        let r1c1 = parser.parse(&stored, &cell_reference);
        parser.set_lexer_mode(LexerMode::A1);
        assert!(matches!(r1c1, Node::ParseErrorKind { .. }), "{formula}");
        assert_eq!(to_rc_format(&r1c1), formula);
    }
}

#[test]
fn table_named_like_a_cell() {
    let worksheets = vec!["Sheet One".to_string()];
    let tables = create_test_table("Tbl1", &["Item", "Qty"], "A1", 4);
    let mut parser = new_parser(worksheets, vec![], tables);
    let cell_reference = CellReferenceRC {
        sheet: "Sheet One".to_string(),
        row: 1,
        column: 5,
    };

    let t = parser.parse("SUM(Tbl1[Qty])+Tbl1", &cell_reference);
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "SUM(Tbl1[Qty])+TBL1"
    );
    let t = parser.parse("SUM(Tbl1[[#Data],[Qty]])", &cell_reference);
    assert_eq!(
        to_english_localized_string(&t, &cell_reference),
        "SUM(Tbl1[[#Data],[Qty]])"
    );
}

#[test]
fn text_a_table_named_like_a_cell_cannot_read_is_kept() {
    let worksheets = vec!["Sheet One".to_string()];
    let tables = create_test_table("Tbl1", &["Item", "Qty"], "A1", 4);
    let mut parser = new_parser(worksheets, vec![], tables);
    let cell_reference = CellReferenceRC {
        sheet: "Sheet One".to_string(),
        row: 1,
        column: 5,
    };
    for formula in [
        "SUM(A1[])",
        "SUM(Tbl1[Missing])",
        "SUM(Other[Qty])",
        "XFD1048576",
    ] {
        let t = parser.parse(formula, &cell_reference);
        assert_eq!(
            to_english_localized_string(&t, &cell_reference),
            formula,
            "{formula}"
        );
    }
    // A trailing '[' after a cell is text left over, so the formula keeps all its text.
    let t = parser.parse("A1[", &cell_reference);
    assert!(matches!(t, Node::ParseErrorKind { .. }));
    assert_eq!(to_english_localized_string(&t, &cell_reference), "A1[");

    parser.set_lexer_mode(LexerMode::R1C1);
    for formula in ["SUM(Tbl1[Qty])", "R[1]C[1]"] {
        let t = parser.parse(formula, &cell_reference);
        assert_eq!(to_rc_format(&t), formula, "{formula}");
    }
}

// Read in A1 at a cell, stored in R1C1 and read again from there, a structured reference
// is the text the formula wrote, from the table's own sheet and from another one.
fn assert_written_as_read(tables: HashMap<String, Table>, formulas: &[&str]) {
    let worksheets = vec!["Sheet One".to_string(), "Second Sheet".to_string()];
    let mut parser = new_parser(worksheets, vec![], tables);
    for sheet in ["Sheet One", "Second Sheet"] {
        let cell_reference = CellReferenceRC {
            sheet: sheet.to_string(),
            row: 2,
            column: 9,
        };
        for formula in formulas {
            parser.set_lexer_mode(LexerMode::A1);
            let t = parser.parse(formula, &cell_reference);
            assert_eq!(
                to_english_localized_string(&t, &cell_reference),
                *formula,
                "{sheet}: {formula}"
            );
            let stored = to_rc_format(&t);
            assert_eq!(stored, *formula, "{sheet}: {formula}");
            parser.set_lexer_mode(LexerMode::R1C1);
            let t = parser.parse(&stored, &cell_reference);
            assert_eq!(
                to_english_localized_string(&t, &cell_reference),
                *formula,
                "{sheet}: {formula} stored"
            );
        }
    }
}

#[test]
fn every_structured_reference_is_written_as_read() {
    let column_names = ["Jan", "Feb", "Mar", "Apr", "Dec", "Year"];
    let mut tables = create_test_table("tblIncome", &column_names, "A1", 4);
    tables.get_mut("tblIncome").unwrap().totals_row_count = 1;
    assert_written_as_read(
        tables,
        &[
            "SUM(tblIncome[Jan])",
            "SUM(tblIncome[[Jan]:[Dec]])",
            "SUM(tblIncome[#All])",
            "SUM(tblIncome[#Data])",
            "SUM(tblIncome[#Headers])",
            "SUM(tblIncome[#Totals])",
            "SUM(tblIncome[#This Row])",
            "SUM(tblIncome[[#All],[Jan]])",
            "SUM(tblIncome[[#Data],[Jan]:[Mar]])",
            "SUM(tblIncome[[#Headers],[Feb]])",
            "SUM(tblIncome[[#Totals],[Year]])",
            "SUM(tblIncome[[#This Row],[Jan]:[Dec]])",
            "tblIncome[[#This Row],[Feb]]*2",
        ],
    );
}

// The column names and escapes Excel writes in a file.
#[test]
fn column_names_are_escaped_as_excel_writes_them() {
    let column_names = [
        "Hi, 'This",
        "[Not me]",
        "#Shame",
        "the two ",
        "Totals []^&*@#$,,<>",
    ];
    let tables = create_test_table("Table9", &column_names, "A1", 4);
    assert_written_as_read(
        tables,
        &[
            "SUM(Table9[Hi, ''This])",
            "SUM(Table9['[Not me']])",
            "SUM(Table9['#Shame])",
            "SUM(Table9[[the two ]])",
            "SUM(Table9[Totals '[']^&*@'#$,,<>])",
            "SUM(Table9[[#This Row],[Hi, ''This]:['[Not me']]])",
        ],
    );
}

#[test]
fn a_table_named_like_a_cell_is_written_as_read() {
    let tables = create_test_table("Tbl1", &["Item", "Qty"], "A1", 4);
    assert_written_as_read(
        tables,
        &["SUM(Tbl1[])", "SUM(Tbl1[Qty])", "SUM(Tbl1[[#Data],[Qty]])"],
    );
}

// Excel ignores the case of table names, column names and special items, and writes the
// table's own case back.
#[test]
fn table_and_column_names_match_ignoring_case() {
    let worksheets = vec!["Sheet One".to_string(), "Second Sheet".to_string()];
    let tables = create_test_table("Tbl1", &["Item", "Qty"], "A1", 4);
    let mut parser = new_parser(worksheets, vec![], tables);
    let cases = [
        ("SUM(tbl1[qty])", "SUM(Tbl1[Qty])"),
        ("SUM(TBL1[QTY])", "SUM(Tbl1[Qty])"),
        ("SUM(tbl1[[#data],[qty]])", "SUM(Tbl1[[#Data],[Qty]])"),
        ("SUM(tbl1[#ALL])", "SUM(Tbl1[#All])"),
        ("SUM(tbl1[#headers])", "SUM(Tbl1[#Headers])"),
        (
            "SUM(tbl1[[#this row],[item]:[qty]])",
            "SUM(Tbl1[[#This Row],[Item]:[Qty]])",
        ),
        (
            "SUM(tbl1[[#Data],[item]:[QTY]])",
            "SUM(Tbl1[[#Data],[Item]:[Qty]])",
        ),
    ];
    for sheet in ["Sheet One", "Second Sheet"] {
        let cell_reference = CellReferenceRC {
            sheet: sheet.to_string(),
            row: 2,
            column: 9,
        };
        for (typed, written) in cases {
            parser.set_lexer_mode(LexerMode::A1);
            let t = parser.parse(typed, &cell_reference);
            assert_eq!(
                to_english_localized_string(&t, &cell_reference),
                written,
                "{sheet}: {typed}"
            );
            let stored = to_rc_format(&t);
            parser.set_lexer_mode(LexerMode::R1C1);
            let t = parser.parse(&stored, &cell_reference);
            assert_eq!(
                to_english_localized_string(&t, &cell_reference),
                written,
                "{sheet}: {typed} stored as {stored}"
            );
            assert_eq!(to_rc_format(&t), stored, "{sheet}: {typed}");
        }
    }
}

// Excel keeps the text of a reference to rows the table lacks and evaluates it to #REF!.
#[test]
fn a_reference_to_rows_the_table_lacks_is_written_as_read() {
    let column_names = ["Jan", "Feb", "Mar", "Apr", "Dec", "Year"];
    let tables = create_test_table("tblIncome", &column_names, "A1", 4);
    assert_written_as_read(
        tables,
        &[
            "SUM(tblIncome[#Totals])",
            "SUM(tblIncome[[#Totals],[Year]])",
            "SUM(tblIncome[[#Totals],[Jan]:[Dec]])",
        ],
    );
    let mut tables = create_test_table("tblIncome", &column_names, "A1", 4);
    tables.get_mut("tblIncome").unwrap().header_row_count = 0;
    assert_written_as_read(
        tables,
        &[
            "SUM(tblIncome[#Headers])",
            "SUM(tblIncome[[#Headers],[Feb]])",
        ],
    );
}

// Excel shows the table name alone and saves it with empty brackets. A name of the workbook
// that is the same, which a file can hold, is read first.
#[test]
fn a_table_name_alone_is_the_data_of_the_table() {
    let worksheets = vec!["Sheet One".to_string(), "Second Sheet".to_string()];
    let tables = create_test_table("tblIncome", &["Jan", "Feb"], "A1", 4);
    let mut parser = new_parser(worksheets.clone(), vec![], tables.clone());
    for sheet in &worksheets {
        let cell_reference = CellReferenceRC {
            sheet: sheet.clone(),
            row: 2,
            column: 9,
        };
        for typed in ["ROWS(tblIncome)", "ROWS(TBLINCOME)", "ROWS(tblincome[])"] {
            let t = parser.parse(typed, &cell_reference);
            assert_eq!(
                to_english_localized_string(&t, &cell_reference),
                "ROWS(tblIncome)",
                "{sheet}: {typed}"
            );
            assert_eq!(to_excel_string(&t, &cell_reference), "ROWS(tblIncome[])");
            assert_eq!(to_rc_format(&t), "ROWS(tblIncome[])");
        }
    }

    let name = ("tblIncome".to_string(), None, "Sheet One!$A$1".to_string());
    let mut parser = new_parser(worksheets, vec![name], tables);
    let cell_reference = CellReferenceRC {
        sheet: "Sheet One".to_string(),
        row: 2,
        column: 9,
    };
    let t = parser.parse("tblIncome", &cell_reference);
    assert!(matches!(t, Node::DefinedNameKind(_)));
}

// The name alone would read back as something else, so the brackets are shown.
#[test]
fn a_table_whose_name_alone_reads_otherwise_keeps_its_brackets() {
    let worksheets = vec!["Sheet One".to_string(), "Second Sheet".to_string()];
    let cell_reference = CellReferenceRC {
        sheet: "Sheet One".to_string(),
        row: 2,
        column: 9,
    };
    let scoped = |name: &str, sheet| (name.to_string(), sheet, "$A$1".to_string());
    let cases = [
        ("Tbl1", vec![]),
        ("Abc", vec![]),
        ("Rate", vec![scoped("RATE", None)]),
        ("Rate", vec![scoped("rate", Some(1))]),
    ];
    for (table_name, defined_names) in cases {
        let tables = create_test_table(table_name, &["Jan", "Feb"], "A1", 4);
        let mut parser = new_parser(worksheets.clone(), defined_names, tables);
        let formula = format!("ROWS({table_name}[])");
        let t = parser.parse(&formula, &cell_reference);
        assert_eq!(to_english_localized_string(&t, &cell_reference), formula);
    }

    let tables = create_test_table("Verdadero", &["Jan", "Feb"], "A1", 4);
    let mut parser = new_parser(worksheets, vec![], tables);
    let t = parser.parse("Verdadero[]", &cell_reference);
    let shown = |language| {
        let language = get_language(language).unwrap();
        to_localized_string(&t, &cell_reference, get_locale("en").unwrap(), language)
    };
    assert_eq!(shown("en"), "Verdadero");
    assert_eq!(shown("es"), "Verdadero[]");
}

// As the sheet of a table is often called like the table.
#[test]
fn a_sheet_comes_before_a_name_or_a_table_in_a_reference_over_several_sheets() {
    let worksheets = ["Sheet One", "Sales", "Empty", "Rate", "Costs"].map(str::to_string);
    let mut tables = create_test_table("Sales", &["Qty"], "A1", 3);
    tables.extend(create_test_table("Empty", &["Qty"], "C1", 1));
    let names = ["Rate", "last"]
        .map(|name| (name.to_string(), None, "Costs!$A$1".to_string()))
        .to_vec();
    let mut parser = new_parser(worksheets.to_vec(), names, tables);
    let cell = CellReferenceRC {
        sheet: "Sheet One".to_string(),
        row: 1,
        column: 5,
    };
    for (formula, over_sheets) in [
        ("Sales:Costs!A1", true),
        ("Empty:Costs!A1", true),
        ("Rate:Costs!A1:B2", true),
        ("last:Costs!B2", false),
        ("Rate:B2", false),
        ("Sales[Qty]:Costs!A1", false),
    ] {
        let Node::OpRangeKind { left, .. } = parser.parse(formula, &cell) else {
            panic!("{formula}");
        };
        let is_sheet = matches!(*left, Node::NamedVariableKind { id: None, .. });
        assert_eq!(is_sheet, over_sheets, "{formula}");
        let text = to_english_localized_string(&parser.parse(formula, &cell), &cell);
        assert_eq!(text, formula);
    }
}

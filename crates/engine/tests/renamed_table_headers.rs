// Spec: as in Excel, the text typed over the header of a table names its column. The table stays,
// and what reads the column by its name follows it (#1075).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32};

use rust_xlsxwriter::{Formula, Note, Table, TableColumn, Workbook as Source, Worksheet};
use zenkai_engine::find::{Case, Extent, Matcher, Replaced, Scope, replace_all};
use zenkai_engine::{
    Blanks, Engine, EngineError, FillMode, GoalSeek, MathPaste, Operand, Operation, Orientation,
    PasteContent, SaveTarget, TextToColumns, Unsupported, Workbook, YearlessDates, open_xlsx,
    save_xlsx,
};
use zenkai_types::{CellPos, Language, Range, SheetId};

const DATA: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);
const TABLE_PART: &str = "xl/tables/table1.xml";
const TYPED_IN_2026: YearlessDates = YearlessDates {
    language: Language::English,
    this_year: 2026,
};

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

// Data holds Ventas over A1:C4, with 2, 3 and 4 in Qty and its double in Twice, which the table
// calculates. Data!E1, Other!A1 and the name `sold` sum Qty, and Other!A2 shows its header.
fn opened(path: &Path) -> Workbook {
    opened_with(path, |_| {})
}

fn opened_with(path: &Path, more_in_data: impl FnOnce(&mut Worksheet)) -> Workbook {
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    let twice = Formula::new("=Ventas[[#This Row],[Qty]]*2");
    let columns = [
        TableColumn::new().set_header("Name"),
        TableColumn::new().set_header("Qty"),
        TableColumn::new().set_header("Twice").set_formula(twice),
    ];
    let table = Table::new().set_name("Ventas").set_columns(&columns);
    data.add_table(0, 0, 3, 2, &table).unwrap();
    for (row, value) in [(1, 2.0), (2, 3.0), (3, 4.0)] {
        data.write_string(row, 0, "x").unwrap();
        data.write_number(row, 1, value).unwrap();
    }
    let sum = || Formula::new("=SUM(Ventas[Qty])").set_result("9");
    data.write_formula(0, 4, sum()).unwrap();
    more_in_data(data);
    let other = source.add_worksheet().set_name("Other").unwrap();
    other.write_formula(0, 0, sum()).unwrap();
    let header = Formula::new("=Ventas[[#Headers],[Qty]]").set_result("Qty");
    other.write_formula(1, 0, header).unwrap();
    let of_name = Formula::new("=SUM(sold)").set_result("9");
    other.write_formula(2, 0, of_name).unwrap();
    source.define_name("sold", "=Ventas[Qty]").unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    let mut part = archive.by_name(name).unwrap();
    part.read_to_string(&mut text).unwrap();
    text
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

// The names of the columns in the saved table.
fn columns(path: &Path) -> Vec<String> {
    let xml = part(path, TABLE_PART);
    let doc = roxmltree::Document::parse(&xml).unwrap();
    doc.descendants()
        .filter(|node| node.tag_name().name() == "tableColumn")
        .map(|node| node.attribute("name").unwrap().to_string())
        .collect()
}

// Every formula that reads the second column names it as `column` writes it in brackets.
fn assert_reads(book: &Workbook, header: &str, column: &str) {
    assert_eq!(book.cell(DATA, at("B1")).text, header);
    for (sheet, cell, formula, shown) in [
        (DATA, "C2", format!("=Ventas[[#This Row],{column}]*2"), "4"),
        (DATA, "C4", format!("=Ventas[[#This Row],{column}]*2"), "8"),
        (OTHER, "A2", format!("=Ventas[[#Headers],{column}]"), header),
    ] {
        assert_eq!(book.input(sheet, at(cell)), formula, "{cell}");
        assert_eq!(book.cell(sheet, at(cell)).text, shown, "{cell}");
    }
    for (sheet, cell) in [(DATA, "E1"), (OTHER, "A1"), (OTHER, "A3")] {
        assert_eq!(book.cell(sheet, at(cell)).text, "9", "{cell}");
    }
}

#[test]
fn the_text_typed_over_a_header_names_the_column_in_the_saved_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(DATA, at("B1"), "Amount").unwrap();
    assert_reads(&book, "Amount", "[Amount]");
    assert_eq!(book.input(DATA, at("E1")), "=SUM(Ventas[Amount])");

    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "Amount", "Twice"]);
    let table = part(&path, TABLE_PART);
    let calculated = "<calculatedColumnFormula>Ventas[[#This Row],[Amount]]*2<";
    assert!(table.contains(calculated), "{table}");
    for name in [
        "xl/worksheets/sheet1.xml",
        "xl/worksheets/sheet2.xml",
        "xl/workbook.xml",
    ] {
        let xml = part(&path, name);
        assert!(!xml.contains("Qty"), "{name}: {xml}");
        assert!(xml.contains("[Amount]"), "{name}: {xml}");
    }
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_reads(&reopened, "Amount", "[Amount]");
    assert_eq!(save(&reopened, &path), []);
}

#[test]
fn undo_and_redo_take_the_name_with_them_before_and_after_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    let depth = book.undo_depth();
    book.set_input(DATA, at("B1"), "Amount").unwrap();
    assert_eq!(book.undo_depth(), depth + 1);
    for _ in 0..2 {
        book.undo().unwrap();
        assert_reads(&book, "Qty", "[Qty]");
        assert_eq!(save(&book, &path), []);
        assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
        assert!(part(&path, "xl/workbook.xml").contains("Ventas[Qty]"));
        book.redo().unwrap();
        assert_reads(&book, "Amount", "[Amount]");
        assert_eq!(save(&book, &path), []);
        assert_eq!(columns(&path), ["Name", "Amount", "Twice"]);
    }
}

// What Excel names the column for each, measured.
#[test]
fn a_header_is_named_as_excel_names_it() {
    let long = "x".repeat(300);
    let long = long.as_str();
    let cut = format!("[{}]", &long[..255]);
    for (typed, header, column) in [
        ("qty", "qty", "[qty]"),
        ("name", "name2", "[name2]"),
        ("5", "5", "[5]"),
        ("50%", "50%", "[50%]"),
        ("TRUE", "TRUE", "[TRUE]"),
        ("a]b", "a]b", "[a']b]"),
        ("it's #1 [x]", "it's #1 [x]", "[it''s '#1 '[x']]"),
        (" a ", " a ", "[ a ]"),
        ("a<b & \"c\"", "a<b & \"c\"", "[a<b & \"c\"]"),
        (long, &long[..255], cut.as_str()),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path);
        book.set_input(DATA, at("B1"), typed).unwrap();
        assert_reads(&book, header, column);
        assert_eq!(save(&book, &path), [], "{typed}");
        assert_eq!(columns(&path), ["Name", header, "Twice"]);
        let reopened = open_xlsx(&path).unwrap().workbook;
        assert_reads(&reopened, header, column);
        // The header is a text, so a formula over it does not count a number.
        let mut reopened = reopened;
        reopened.set_input(DATA, at("E2"), "=COUNT(B1)").unwrap();
        assert_eq!(reopened.cell(DATA, at("E2")).text, "0", "{typed}");
    }
}

#[test]
fn the_name_of_a_later_column_stays_where_it_is_typed_and_that_column_gets_a_number() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(DATA, at("E3"), "=SUM(Ventas[Twice])")
        .unwrap();
    book.set_input(DATA, at("B1"), "Twice").unwrap();
    assert_reads(&book, "Twice", "[Twice]");
    assert_eq!(book.cell(DATA, at("C1")).text, "Twice2");
    assert_eq!(book.input(DATA, at("E3")), "=SUM(Ventas[Twice2])");
    assert_eq!(book.cell(DATA, at("E3")).text, "18");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "Twice", "Twice2"]);

    book.undo().unwrap();
    assert_reads(&book, "Qty", "[Qty]");
    assert_eq!(book.cell(DATA, at("C1")).text, "Twice");
    assert_eq!(book.input(DATA, at("E3")), "=SUM(Ventas[Twice])");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
}

#[test]
fn a_column_named_twice_in_a_row_keeps_the_last_name_and_undoes_one_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(DATA, at("B1"), "Amount").unwrap();
    book.set_input(DATA, at("B1"), "Total").unwrap();
    assert_reads(&book, "Total", "[Total]");
    book.undo().unwrap();
    assert_reads(&book, "Amount", "[Amount]");
    book.undo().unwrap();
    assert_reads(&book, "Qty", "[Qty]");
    book.redo().unwrap();
    book.redo().unwrap();
    assert_reads(&book, "Total", "[Total]");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "Total", "Twice"]);
}

#[test]
fn a_command_taken_back_leaves_the_name_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    let failed: Result<(), EngineError> = book.as_one_undo_step_or_nothing(|book| {
        book.set_input(DATA, at("B1"), "Amount")?;
        Err(EngineError::Rejected("no".to_string()))
    });
    assert!(failed.is_err());
    assert_reads(&book, "Qty", "[Qty]");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
}

// Measured in Excel: only the name in the table part escapes the line break and the tab, and it
// writes the text of an escape in its own way.
#[test]
fn a_header_with_a_special_character_names_its_column() {
    for (typed, in_part, in_formulas) in [
        ("a\nb", "a_x000a_b", "a\nb"),
        ("a\tb", "a_x0009_b", "a\tb"),
        ("a_x000a_b", "a_x005f_x000a_b", "a_x005F_x000a_b"),
        ("@x", "@x", "@x"),
        ("a@b", "a@b", "a@b"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path);
        book.set_input(DATA, at("B1"), typed).unwrap();
        let column = format!("[{typed}]");
        assert_reads(&book, typed, &column);
        assert_eq!(save(&book, &path), [], "{typed:?}");
        let table = part(&path, TABLE_PART);
        assert!(table.contains(&format!("name=\"{in_part}\"")), "{table}");
        let calculated = format!("Ventas[[#This Row],[{in_formulas}]]*2<");
        assert!(table.contains(&calculated), "{table}");

        let mut again = open_xlsx(&path).unwrap().workbook;
        assert_reads(&again, typed, &column);
        again.set_input(DATA, at("B1"), "Plain").unwrap();
        assert_reads(&again, "Plain", "[Plain]");
        assert_eq!(save(&again, &path), [], "{typed:?}");
        let plain = open_xlsx(&path).unwrap().workbook;
        assert_reads(&plain, "Plain", "[Plain]");
        let table = part(&path, TABLE_PART);
        assert!(table.contains("Ventas[[#This Row],[Plain]]*2<"), "{table}");

        book.undo().unwrap();
        assert_reads(&book, "Qty", "[Qty]");
        book.redo().unwrap();
        assert_reads(&book, typed, &column);
    }
}

fn opened_with_columns(path: &Path, second: &str, third: &str) -> Workbook {
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    let columns = [
        TableColumn::new().set_header("Name"),
        TableColumn::new().set_header(second),
        TableColumn::new().set_header(third),
    ];
    let table = Table::new().set_name("Ventas").set_columns(&columns);
    data.add_table(0, 0, 3, 2, &table).unwrap();
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

// A formula kept as text could take one for the other.
#[test]
fn a_table_with_columns_that_read_alike_keeps_its_names_and_still_warns() {
    for (second, third) in [("x", "@x"), ("@x", "x"), ("a_x000a_b", "a\nb")] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened_with_columns(&path, second, third);
        book.set_input(DATA, at("B1"), "Plain").unwrap();
        assert!(
            save(&book, &path).contains(&Unsupported::Tables),
            "{second:?}"
        );
    }
}

// Excel leaves a 0 in place of a formula typed in a header, and the value of a copied one.
#[test]
fn a_formula_over_a_header_leaves_a_text_that_names_its_column() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(DATA, at("B1"), "=1+1").unwrap();
    assert_eq!(book.input(DATA, at("B1")), "'0");
    assert_reads(&book, "0", "[0]");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "0", "Twice"]);
    book.undo().unwrap();
    assert_reads(&book, "Qty", "[Qty]");

    book.set_number_format(DATA, range("B1"), "0%").unwrap();
    book.set_input(DATA, at("B1"), "=1+1").unwrap();
    assert_reads(&book, "0", "[0]");
    book.undo().unwrap();

    book.set_input(DATA, at("F1"), "=1+1").unwrap();
    let copied = book.copy(DATA, range("F1")).unwrap();
    book.paste(DATA, at("B1"), &copied, false).unwrap();
    assert_eq!(book.input(DATA, at("B1")), "'2");
    assert_reads(&book, "2", "[2]");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "2", "Twice"]);
}

// Excel names it `Column1`, in its language.
#[test]
fn a_header_left_blank_gets_a_name_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    for (language, name) in [
        (Language::English, "Column1"),
        (Language::Spanish, "Columna1"),
    ] {
        for deleted in [true, false] {
            let mut book = opened(&path);
            book.set_display_language(language);
            let depth = book.undo_depth();
            if deleted {
                book.clear(DATA, Range::single(at("B1"))).unwrap();
            } else {
                book.set_input(DATA, at("B1"), "").unwrap();
            }
            assert_eq!(book.undo_depth(), depth + 1);
            assert_reads(&book, name, &format!("[{name}]"));
            assert_eq!(save(&book, &path), []);
            assert_eq!(columns(&path), ["Name", name, "Twice"]);
            let reopened = open_xlsx(&path).unwrap().workbook;
            assert_reads(&reopened, name, &format!("[{name}]"));
            book.undo().unwrap();
            assert_reads(&book, "Qty", "[Qty]");
            assert_eq!(save(&book, &path), []);
            assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
        }
    }
}

#[test]
fn clearing_a_row_or_a_column_of_a_table_names_the_headers_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    for (cleared, names) in [
        ("A1:E1", ["Column1", "Column2", "Column3"]),
        ("B1:B9", ["Name", "Column1", "Twice"]),
        ("B2:B4", ["Name", "Qty", "Twice"]),
    ] {
        let mut book = opened(&path);
        let depth = book.undo_depth();
        book.clear(DATA, Range::parse_a1(cleared).unwrap()).unwrap();
        assert_eq!(book.undo_depth(), depth + 1, "{cleared}");
        let headers = ["A1", "B1", "C1"].map(|cell| book.cell(DATA, at(cell)).text);
        assert_eq!(headers, names, "{cleared}");
        assert_eq!(save(&book, &path), [], "{cleared}");
        assert_eq!(columns(&path), names, "{cleared}");
        book.undo().unwrap();
        assert_reads(&book, "Qty", "[Qty]");
        book.redo().unwrap();
        assert_eq!(save(&book, &path), [], "{cleared}");
        assert_eq!(columns(&path), names, "{cleared}");
    }
}

// It is called `Column1` by then, which is free once it is cleared.
#[test]
fn a_header_called_as_it_would_be_named_keeps_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(DATA, at("B1"), "").unwrap();
    book.clear(DATA, Range::parse_a1("B1:B2").unwrap()).unwrap();
    assert_eq!(book.cell(DATA, at("B1")).text, "Column1");
    assert_eq!(book.cell(DATA, at("B2")).text, "");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "Column1", "Twice"]);
}

#[test]
fn clear_all_over_a_header_names_its_column_in_one_step() {
    for (cleared, second) in [
        ("B1", "Column1"),
        ("B1:B1048576", "Column1"),
        ("A1:XFD1", "Column2"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path);
        let depth = book.undo_depth();
        book.clear_all(DATA, Range::parse_a1(cleared).unwrap())
            .unwrap();
        assert_eq!(book.undo_depth(), depth + 1, "{cleared}");
        assert_eq!(book.cell(DATA, at("B1")).text, second, "{cleared}");
        assert_eq!(save(&book, &path), [], "{cleared}");
        assert_eq!(columns(&path)[1], second, "{cleared}");
        book.undo().unwrap();
        assert_reads(&book, "Qty", "[Qty]");
        assert_eq!(save(&book, &path), [], "{cleared}");
        assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
    }
}

#[test]
fn the_note_of_a_header_stays_when_its_text_is_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened_with(&path, |data| {
        data.insert_note(0, 1, &Note::new("units sold")).unwrap();
    });
    let state = |book: &Workbook| {
        let notes = book.cell_notes(DATA).unwrap();
        (book.cell(DATA, at("B1")).text, notes.len())
    };
    let header = Range::parse_a1("B1").unwrap();
    book.clear(DATA, header).unwrap();
    assert_eq!(state(&book), ("Column1".to_string(), 1));
    book.clear_all(DATA, header).unwrap();
    assert_eq!(state(&book), ("Column1".to_string(), 0));
    book.undo().unwrap();
    assert_eq!(state(&book), ("Column1".to_string(), 1));
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "Column1", "Twice"]);
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(state(&reopened), ("Column1".to_string(), 1));
    book.undo().unwrap();
    assert_eq!(state(&book), ("Qty".to_string(), 1));
    assert_eq!(book.input(DATA, at("E1")), "=SUM(Ventas[Qty])");
}

#[test]
fn a_table_cleared_whole_still_warns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.clear(DATA, Range::parse_a1("A1:C4").unwrap()).unwrap();
    assert_eq!(book.cell(DATA, at("B1")).text, "");
    assert!(save(&book, &path).contains(&Unsupported::Tables));
}

// The app types through `enter_typed`, which gives a percent or a date its format first.
#[test]
fn what_the_app_types_over_a_header_names_the_column() {
    for typed in ["Amount", "50%", "3/15/2021", "7"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path);
        let depth = book.undo_depth();
        book.enter_typed(DATA, at("B1"), typed, TYPED_IN_2026)
            .unwrap();
        assert_eq!(book.undo_depth(), depth + 1, "{typed}");
        assert_reads(&book, typed, &format!("[{typed}]"));
        assert_eq!(save(&book, &path), [], "{typed}");
        assert_eq!(columns(&path), ["Name", typed, "Twice"]);
        book.undo().unwrap();
        assert_reads(&book, "Qty", "[Qty]");
        assert_eq!(save(&book, &path), [], "{typed}");
        assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
    }
}

#[test]
fn a_name_is_undone_among_edits_of_rows_columns_and_sheets() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    let depth = book.undo_depth();
    book.insert_columns(DATA, at("B1").col, 1).unwrap();
    book.set_input(DATA, at("B1"), "New").unwrap();
    book.insert_rows(DATA, at("A1").row, 1).unwrap();
    book.set_input(DATA, at("C2"), "Amount").unwrap();
    book.rename_sheet(DATA, "Sales").unwrap();
    assert_eq!(book.undo_depth(), depth + 5);
    for _ in 0..2 {
        assert_eq!(book.input(OTHER, at("A1")), "=SUM(Ventas[Amount])");
        assert_eq!(book.cell(OTHER, at("A3")).text, "9");
        assert_eq!(save(&book, &path), []);
        assert_eq!(columns(&path), ["Name", "New", "Amount", "Twice"]);
        for _ in 0..5 {
            book.undo().unwrap();
        }
        assert_reads(&book, "Qty", "[Qty]");
        assert_eq!(save(&book, &path), []);
        assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
        for _ in 0..5 {
            book.redo().unwrap();
        }
    }
}

#[test]
fn a_deleted_sheet_comes_back_with_the_name_typed_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(DATA, at("B1"), "Amount").unwrap();
    book.delete_sheet(DATA).unwrap();
    book.undo().unwrap();
    assert_reads(&book, "Amount", "[Amount]");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "Amount", "Twice"]);
    book.undo().unwrap();
    assert_reads(&book, "Qty", "[Qty]");
}

// The name of a later column, so that a table still known by its old names would read another.
#[test]
fn a_workbook_that_sleeps_wakes_with_the_name_and_can_undo_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(DATA, at("B1"), "Twice").unwrap();
    let dump = dir.path().join("dump.bin");
    let kept = book.hibernate(&dump).unwrap();
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    assert_reads(&woken, "Twice", "[Twice]");
    // Its formulas are calculated, not kept as the file had them.
    woken.set_input(DATA, at("B2"), "5").unwrap();
    for (sheet, cell, shown) in [(DATA, "C2", "10"), (DATA, "E1", "12"), (OTHER, "A3", "12")] {
        assert_eq!(woken.cell(sheet, at(cell)).text, shown, "{cell}");
    }
    woken.undo().unwrap();
    assert_eq!(save(&woken, &path), []);
    assert_eq!(columns(&path), ["Name", "Twice", "Twice2"]);
    woken.undo().unwrap();
    assert_reads(&woken, "Qty", "[Qty]");
    assert_eq!(save(&woken, &path), []);
    assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
}

#[test]
fn a_goal_is_sought_through_a_column_named_since() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&dir.path().join("book.xlsx"));
    book.set_input(DATA, at("B1"), "Amount").unwrap();
    let request = GoalSeek {
        sheet: DATA,
        set: at("E1"),
        target: 10.0,
        change: at("B2"),
    };
    let end = book.goal_seek(request, &AtomicBool::new(false)).unwrap();
    assert!(end.found, "{end:?}");
    assert!((end.reached.unwrap() - 10.0).abs() < 0.01, "{end:?}");
}

// Writes two headers over A1:B1, so that the columns are called `named`.
fn assert_written(
    path: &Path,
    beside: [&str; 2],
    named: [&str; 2],
    write: impl FnOnce(&mut Workbook) -> Result<(), EngineError>,
) {
    let mut book = opened(path);
    book.set_input(DATA, at("F1"), beside[0]).unwrap();
    book.set_input(DATA, at("G1"), beside[1]).unwrap();
    let depth = book.undo_depth();
    write(&mut book).unwrap();
    assert_eq!(book.undo_depth(), depth + 1, "{named:?}");
    let column = format!("[{}]", named[1]);
    for _ in 0..2 {
        assert_eq!(book.cell(DATA, at("A1")).text, named[0]);
        assert_reads(&book, named[1], &column);
        assert_eq!(save(&book, path), [], "{named:?}");
        assert_eq!(columns(path), [named[0], named[1], "Twice"]);
        book.undo().unwrap();
        assert_eq!(book.cell(DATA, at("A1")).text, "Name");
        assert_reads(&book, "Qty", "[Qty]");
        assert_eq!(save(&book, path), [], "{named:?}");
        assert_eq!(columns(path), ["Name", "Qty", "Twice"]);
        book.redo().unwrap();
    }
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

#[test]
fn the_cells_pasted_over_headers_name_their_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    for (beside, named) in [
        (["One", "Two"], ["One", "Two"]),
        (["Qty", "Name"], ["Qty", "Name"]),
        (["Same", "Same"], ["Same", "Same2"]),
        (["", ""], ["Column1", "Column2"]),
    ] {
        assert_written(&path, beside, named, |book| {
            let copied = book.copy(DATA, range("F1:G1"))?;
            book.paste(DATA, at("A1"), &copied, false)
        });
    }
}

// Measured in Excel, as the next one: the table stays and the names follow what was pasted.
#[test]
fn a_paste_over_a_whole_table_names_its_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let (turned, blanks) = (Orientation::AsCopied, Blanks::Paste);
    let content = PasteContent::All;
    for special in [false, true] {
        let mut book = opened(&path);
        let rows = [
            ["t", "t", "t"],
            ["a", "5", "1"],
            ["b", "6", "2"],
            ["c", "7", "3"],
        ]
        .map(|row| row.map(str::to_string).to_vec());
        book.set_inputs(DATA, at("F1"), &rows).unwrap();
        let depth = book.undo_depth();
        let copied = book.copy(DATA, range("F1:H4")).unwrap();
        if special {
            book.paste_special(DATA, range("A1:C4"), &copied, content, turned, blanks)
                .unwrap();
        } else {
            book.paste(DATA, at("A1"), &copied, false).unwrap();
        }
        assert_eq!(book.undo_depth(), depth + 1);
        for _ in 0..2 {
            assert_eq!(book.cell(DATA, at("C1")).text, "t3");
            assert_eq!(book.input(DATA, at("E1")), "=SUM(Ventas[t2])");
            assert_eq!(book.cell(DATA, at("E1")).text, "18");
            assert_eq!(book.cell(OTHER, at("A2")).text, "t2");
            assert_eq!(book.cell(OTHER, at("A3")).text, "18");
            assert_eq!(save(&book, &path), []);
            assert_eq!(columns(&path), ["t", "t2", "t3"]);
            book.undo().unwrap();
            assert_reads(&book, "Qty", "[Qty]");
            assert_eq!(save(&book, &path), []);
            assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
            book.redo().unwrap();
        }
    }
}

#[test]
fn a_cut_onto_a_header_names_its_column() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    for (beside, named) in [
        (["One", "Two"], ["One", "Two"]),
        (["Same", "Same"], ["Same", "Same2"]),
        (["5", "TRUE"], ["5", "TRUE"]),
    ] {
        assert_written(&path, beside, named, |book| {
            let cut = book.copy(DATA, range("F1:G1"))?;
            book.paste(DATA, at("A1"), &cut, true)
        });
    }
}

#[test]
fn what_reads_the_cell_cut_onto_a_header_follows_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(OTHER, at("D1"), "One").unwrap();
    book.set_input(OTHER, at("D2"), "=D1").unwrap();
    let cut = book.copy(OTHER, range("D1")).unwrap();
    let depth = book.undo_depth();
    book.paste(DATA, at("B1"), &cut, true).unwrap();
    assert_eq!(book.undo_depth(), depth + 1);
    for _ in 0..2 {
        assert_reads(&book, "One", "[One]");
        assert_eq!(book.input(OTHER, at("D1")), "");
        assert_eq!(book.input(OTHER, at("D2")), "=Data!B1");
        assert_eq!(save(&book, &path), []);
        assert_eq!(columns(&path), ["Name", "One", "Twice"]);
        book.undo().unwrap();
        assert_reads(&book, "Qty", "[Qty]");
        assert_eq!(book.input(OTHER, at("D1")), "One");
        assert_eq!(book.input(OTHER, at("D2")), "=D1");
        book.redo().unwrap();
    }
}

#[test]
fn a_whole_column_cut_onto_one_of_a_table_names_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    let rows = ["One", "5", "6", "7"].map(|input| vec![input.to_string()]);
    book.set_inputs(DATA, at("G1"), &rows).unwrap();
    let cut = book.copy(DATA, range("G1:G1048576")).unwrap();
    book.paste(DATA, at("B1"), &cut, true).unwrap();
    assert_eq!(book.cell(DATA, at("B1")).text, "One");
    assert_eq!(book.input(DATA, at("E1")), "=SUM(Ventas[One])");
    assert_eq!(book.cell(DATA, at("E1")).text, "18");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "One", "Twice"]);
    book.undo().unwrap();
    assert_reads(&book, "Qty", "[Qty]");
}

// Measured in Excel: a header is never left blank.
#[test]
fn a_header_cut_away_gets_a_name_of_its_own() {
    for (onto, named) in [
        ((DATA, "H1"), ["Name", "Column1", "Twice"]),
        ((OTHER, "H1"), ["Name", "Column1", "Twice"]),
        ((DATA, "C1"), ["Name", "Column1", "Qty"]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path);
        let depth = book.undo_depth();
        let cut = book.copy(DATA, range("B1")).unwrap();
        book.paste(onto.0, at(onto.1), &cut, true).unwrap();
        assert_eq!(book.undo_depth(), depth + 1);
        for _ in 0..2 {
            assert_eq!(book.cell(onto.0, at(onto.1)).text, "Qty");
            assert_eq!(book.cell(DATA, at("B1")).text, "Column1");
            assert_eq!(book.input(DATA, at("E1")), "=SUM(Ventas[Column1])");
            assert_eq!(book.cell(DATA, at("E1")).text, "9");
            assert_eq!(save(&book, &path), []);
            assert_eq!(columns(&path), named);
            book.undo().unwrap();
            assert_reads(&book, "Qty", "[Qty]");
            assert_eq!(save(&book, &path), []);
            assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
            book.redo().unwrap();
        }
    }
}

// Measured in Excel.
#[test]
fn a_header_called_as_a_blank_one_keeps_its_name_where_it_is_cut_to() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(DATA, at("A1"), "Column1").unwrap();
    let cut = book.copy(DATA, range("A1")).unwrap();
    book.paste(DATA, at("B1"), &cut, true).unwrap();
    assert_reads(&book, "Column1", "[Column1]");
    assert_eq!(book.cell(DATA, at("A1")).text, "Column2");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Column2", "Column1", "Twice"]);
}

#[test]
fn headers_cut_onto_their_neighbours_give_each_column_the_next_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    let cut = book.copy(DATA, range("A1:B1")).unwrap();
    book.paste(DATA, at("B1"), &cut, true).unwrap();
    for _ in 0..2 {
        assert_eq!(book.input(DATA, at("E1")), "=SUM(Ventas[Name])");
        assert_eq!(book.cell(DATA, at("E1")).text, "9");
        assert_eq!(save(&book, &path), []);
        assert_eq!(columns(&path), ["Column1", "Name", "Qty"]);
        book.undo().unwrap();
        assert_reads(&book, "Qty", "[Qty]");
        assert_eq!(save(&book, &path), []);
        assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
        book.redo().unwrap();
    }
}

#[test]
fn a_table_cut_whole_onto_the_headers_of_another_names_only_those() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened_with(&path, |data| {
        let columns = ["One", "Two"].map(|header| TableColumn::new().set_header(header));
        let table = Table::new().set_name("Otra").set_columns(&columns);
        data.add_table(0, 6, 2, 7, &table).unwrap();
        data.write_number(1, 7, 5.0).unwrap();
        data.write_number(2, 7, 6.0).unwrap();
    });
    let cut = book.copy(DATA, range("G1:H3")).unwrap();
    book.paste(DATA, at("A1"), &cut, true).unwrap();
    assert_eq!(book.input(DATA, at("E1")), "=SUM(Ventas[Two])");
    assert_eq!(book.cell(DATA, at("E1")).text, "15");
    assert_eq!(book.cell(DATA, at("G1")).text, "");
    assert!(save(&book, &path).contains(&Unsupported::Tables));
    book.undo().unwrap();
    assert_reads(&book, "Qty", "[Qty]");
    assert_eq!(book.cell(DATA, at("H1")).text, "Two");
}

// Runs `edit`, which leaves `names` in the headers, and checks them in the file, and then without
// them once it is undone in one step.
#[track_caller]
fn assert_names(names: [&str; 3], edit: impl FnOnce(&mut Workbook)) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(DATA, at("F1"), "Uno\tDos").unwrap();
    let depth = book.undo_depth();
    edit(&mut book);
    assert_eq!(book.undo_depth(), depth + 1);
    for _ in 0..2 {
        assert_reads(&book, names[1], &format!("[{}]", names[1]));
        for (cell, name) in ["A1", "B1", "C1"].into_iter().zip(names) {
            assert_eq!(book.cell(DATA, at(cell)).text, name, "{cell}");
        }
        assert_eq!(save(&book, &path), []);
        assert_eq!(columns(&path), names);
        book.undo().unwrap();
        assert_reads(&book, "Qty", "[Qty]");
        assert_eq!(save(&book, &path), []);
        assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
        book.redo().unwrap();
    }
}

fn split_over_the_headers() -> TextToColumns {
    TextToColumns {
        destination: at("A1"),
        ..TextToColumns::new(range("F1"), TYPED_IN_2026)
    }
}

// Measured in Excel.
#[test]
fn a_formula_entered_in_several_headers_numbers_the_later_ones() {
    assert_names(["0", "02", "Twice"], |book| {
        book.fill_typed(DATA, at("A1"), "=1+1", range("A1:B1"), TYPED_IN_2026)
            .unwrap();
        assert_eq!(book.input(DATA, at("A1")), "'0");
        assert_eq!(book.input(DATA, at("B1")), "'02");
    });
}

#[test]
fn a_formula_entered_in_a_header_and_below_stays_a_formula_below() {
    assert_names(["0", "Qty", "Twice"], |book| {
        book.fill_typed(DATA, at("A1"), "=1+1", range("A1:A3"), TYPED_IN_2026)
            .unwrap();
        assert_eq!(book.input(DATA, at("A1")), "'0");
        for below in ["A2", "A3"] {
            assert_eq!(book.input(DATA, at(below)), "=1+1");
        }
    });
}

// The name of the last column is what the formula gives.
#[test]
fn a_formula_entered_in_a_header_leaves_the_names_of_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened_with_columns(&path, "Qty", "2");
    book.fill_typed(DATA, at("A1"), "=1+1", range("A1:A2"), TYPED_IN_2026)
        .unwrap();
    assert_eq!(book.input(DATA, at("A2")), "=1+1");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["0", "Qty", "2"]);
}

#[test]
fn a_formula_entered_over_the_header_it_reads_follows_the_new_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&dir.path().join("book.xlsx"));
    let sum = "=SUM(Ventas[Qty])";
    book.fill_typed(DATA, at("B1"), sum, range("B1:D1"), TYPED_IN_2026)
        .unwrap();
    assert_eq!(book.cell(DATA, at("B1")).text, "0");
    assert_eq!(book.cell(DATA, at("C1")).text, "02");
    assert_eq!(book.input(DATA, at("D1")), "=SUM(Ventas[0])");
    assert_eq!(book.cell(DATA, at("D1")).text, "9");
}

#[test]
fn a_formula_in_a_block_entered_over_the_headers_leaves_its_text() {
    let rows = [["=1+1", "b"], ["=2+2", "2"]].map(|row| row.map(String::from).to_vec());
    assert_names(["0", "b", "Twice"], |book| {
        book.enter_block(DATA, at("A1"), &rows).unwrap();
        assert_eq!(book.input(DATA, at("A2")), "=2+2");
    });
}

#[test]
fn a_formula_entered_in_headers_formatted_as_text_is_their_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_number_format(DATA, range("A1:B1"), "@").unwrap();
    book.fill_typed(DATA, at("A1"), "=1+1", range("A1:B1"), TYPED_IN_2026)
        .unwrap();
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["=1+1", "=1+12", "Twice"]);
}

#[test]
fn a_text_split_over_the_headers_names_their_columns() {
    let job = split_over_the_headers();
    assert_names(["Uno", "Dos", "Twice"], |book| {
        book.text_to_columns(DATA, &job, &AtomicBool::new(false), &AtomicU32::new(0))
            .unwrap();
    });
}

#[test]
fn a_cancelled_split_leaves_the_names_of_the_headers() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&dir.path().join("book.xlsx"));
    book.set_input(DATA, at("F1"), "Uno\tDos").unwrap();
    let depth = book.undo_depth();
    let job = split_over_the_headers();
    let cancelled = book.text_to_columns(DATA, &job, &AtomicBool::new(true), &AtomicU32::new(0));
    assert!(cancelled.is_err());
    assert_eq!(book.undo_depth(), depth);
    assert_reads(&book, "Qty", "[Qty]");
}

#[test]
fn a_value_pasted_without_the_blanks_names_its_column() {
    let source = [vec![Operand::Blank, Operand::Text("Amount".to_string())]];
    let math = MathPaste {
        source: &source,
        orientation: Orientation::AsCopied,
        operation: Operation::None,
        blanks: Blanks::Skip,
    };
    assert_names(["Name", "Amount", "Twice"], |book| {
        book.paste_math(DATA, range("A1:B1"), &math, &[], &AtomicBool::new(false))
            .unwrap();
    });
}

#[test]
fn a_block_entered_over_the_headers_names_their_columns() {
    let rows = [["a", "b"], ["x", "2"]].map(|row| row.map(String::from).to_vec());
    assert_names(["a", "b", "Twice"], |book| {
        book.enter_block(DATA, at("A1"), &rows).unwrap();
    });
}

// Measured in Excel, which drops the table only when it is cleared.
#[test]
fn blank_cells_pasted_over_a_whole_table_give_its_columns_names() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    // A copy ends where the sheet does.
    book.set_input(DATA, at("J9"), "last").unwrap();
    let blank = book.copy(DATA, range("F1:H4")).unwrap();
    book.paste(DATA, at("A1"), &blank, false).unwrap();
    for (cell, name) in [("A1", "Column1"), ("B1", "Column2"), ("C1", "Column3")] {
        assert_eq!(book.cell(DATA, at(cell)).text, name);
    }
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Column1", "Column2", "Column3"]);
    book.undo().unwrap();
    assert_reads(&book, "Qty", "[Qty]");
}

// Excel moves the table, which is not done here.
#[test]
fn a_table_cut_whole_still_warns() {
    for onto in ["G1", "B1", "A2"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path);
        let cut = book.copy(DATA, range("A1:C4")).unwrap();
        book.paste(DATA, at(onto), &cut, true).unwrap();
        assert_eq!(book.cell(DATA, at("A1")).text, "", "{onto}");
        assert!(save(&book, &path).contains(&Unsupported::Tables), "{onto}");
    }
}

#[test]
fn paste_special_over_headers_names_their_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    for content in [PasteContent::All, PasteContent::Formulas] {
        assert_written(&path, ["One", "Two"], ["One", "Two"], |book| {
            let copied = book.copy(DATA, range("F1:G1"))?;
            let (turned, blanks) = (Orientation::AsCopied, Blanks::Skip);
            book.paste_special(DATA, range("A1:B1"), &copied, content, turned, blanks)
                .map(|_| ())
        });
    }
}

#[test]
fn a_fill_over_a_header_names_its_column() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    assert_written(&path, ["", ""], ["Name", "Name2"], |book| {
        book.extend(DATA, range("A1"), range("A1:B1"), FillMode::Auto)
    });
    assert_written(&path, ["", ""], ["Name", "Name2"], |book| {
        book.fill(DATA, range("A1:B1"), false)
    });
    assert_written(&path, ["", ""], ["Same", "Same2"], |book| {
        book.fill_with(DATA, at("A1"), "Same", range("A1:B1"))
    });
}

// What Ctrl+Enter and a single pasted value write, which have ways of their own.
#[test]
fn a_value_entered_in_several_headers_names_their_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    assert_written(&path, ["", ""], ["50%", "50%2"], |book| {
        book.fill_typed(DATA, at("A1"), "50%", range("A1:B1"), TYPED_IN_2026)
    });
    assert_written(&path, ["", ""], ["Same", "Same2"], |book| {
        book.fill_with_text(DATA, "Same", range("A1:B1"))
    });
}

#[test]
fn several_areas_over_a_table_name_its_columns_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    assert_written(&path, ["", ""], ["Column1", "Column2"], |book| {
        book.clear_all_areas(DATA, &[range("B1"), range("A1")])
    });
}

#[test]
fn a_header_the_paste_skips_keeps_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    assert_written(&path, ["One", ""], ["One", "Qty"], |book| {
        let copied = book.copy(DATA, range("F1:G1"))?;
        let (content, turned) = (PasteContent::All, Orientation::AsCopied);
        book.paste_special(DATA, range("A1:B1"), &copied, content, turned, Blanks::Skip)
            .map(|_| ())
    });
}

// A table cleared whole keeps its columns with their names, which the save warns about.
#[test]
fn formats_pasted_over_a_header_that_lost_its_text_name_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.clear(DATA, range("A1:C4")).unwrap();
    let sum = book.input(DATA, at("E1"));
    let formats = book.copy(DATA, range("F1")).unwrap();
    let (turned, blanks) = (Orientation::AsCopied, Blanks::Paste);
    let content = PasteContent::Formats;
    book.paste_special(DATA, range("B1"), &formats, content, turned, blanks)
        .unwrap();
    assert_eq!(book.cell(DATA, at("B1")).text, "");
    assert_eq!(book.input(DATA, at("E1")), sum);
    assert!(save(&book, &path).contains(&Unsupported::Tables));
}

#[test]
fn headers_left_blank_get_names_when_they_are_cleared_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.clear(DATA, range("A1:C4")).unwrap();
    let asked = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(asked.dropped().contains(&Unsupported::Tables));
    book.clear(DATA, range("A1:C1")).unwrap();
    assert_eq!(book.cell(DATA, at("B1")).text, "Column2");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Column1", "Column2", "Column3"]);
}

#[test]
fn a_paste_taken_back_leaves_the_names_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    let copied = book.copy(DATA, range("A1")).unwrap();
    let refused = book.as_one_undo_step_or_nothing(|book| {
        book.paste(DATA, at("B1"), &copied, false)?;
        assert_eq!(book.cell(DATA, at("B1")).text, "Name2");
        Err::<(), _>(EngineError::Rejected("refused".to_string()))
    });
    assert!(refused.is_err());
    assert_reads(&book, "Qty", "[Qty]");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
}

#[test]
fn an_error_pasted_over_a_header_still_warns() {
    for cut in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path);
        book.set_input(DATA, at("F1"), "=1/0").unwrap();
        let copied = book.copy(DATA, range("F1")).unwrap();
        book.paste(DATA, at("B1"), &copied, cut).unwrap();
        let dropped = save(&book, &path);
        assert!(dropped.contains(&Unsupported::Tables), "cut: {cut}");
    }
}

#[test]
fn a_cell_of_the_table_below_its_header_names_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(DATA, at("B2"), "5").unwrap();
    book.set_input(DATA, at("D1"), "Beside").unwrap();
    assert_eq!(book.cell(DATA, at("E1")).text, "12");
    assert_eq!(save(&book, &path), []);
    assert_eq!(columns(&path), ["Name", "Qty", "Twice"]);
}

// The cells replaced and skipped.
fn replaced(book: &mut Workbook, query: &str, with: &str, scope: &Scope) -> (usize, usize) {
    let matcher = Matcher::new(query, Case::Ignore, Extent::Part).unwrap();
    let never = AtomicBool::new(false);
    let (told, result) = replace_all(book, &matcher, with, scope, TYPED_IN_2026, &never);
    result.unwrap();
    match told {
        Replaced::All { cells, skipped } => (cells, skipped),
        other => panic!("{other:?}"),
    }
}

// Measured in Excel, but for the last one, where the new name holds the text looked for, and for
// the counts, which it does not tell a macro.
#[test]
fn replace_all_over_a_header_names_its_column_and_the_formulas_follow() {
    for (query, with, name) in [
        ("Qty", "Amount", "Amount"),
        ("Qty", "Name", "Name2"),
        ("Qty", "", "Column1"),
        ("Qty", "Qty2", "Qty2"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&path);
        let sheet = Scope::Sheets(vec![DATA]);
        let told = replaced(&mut book, query, with, &sheet);
        assert_eq!(told, (1, 0), "{with}");
        assert_reads(&book, name, &format!("[{name}]"));
        assert_eq!(book.undo_depth(), 1, "{with}");
        book.undo().unwrap();
        assert_reads(&book, "Qty", "[Qty]");
        book.redo().unwrap();
        assert_eq!(save(&book, &path), [], "{with}");
        assert_eq!(columns(&path), ["Name", name, "Twice"]);
    }
}

#[test]
fn replace_all_writes_what_the_new_names_leave_to_replace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(&path);
    book.set_input(DATA, at("G1"), "Qty").unwrap();
    book.set_input(DATA, at("G2"), "=SUM(Ventas[Qty])&\"Qty\"")
        .unwrap();
    let sheet = Scope::Sheets(vec![DATA]);
    assert_eq!(replaced(&mut book, "Qty", "Amount", &sheet), (3, 0));
    assert_eq!(book.cell(DATA, at("G1")).text, "Amount");
    assert_eq!(
        book.input(DATA, at("G2")),
        "=SUM(Ventas[Amount])&\"Amount\""
    );
    // Here G2 would be replaced twice where it reads the column, so the rest of it is left.
    assert_eq!(replaced(&mut book, "Amount", "Amount2", &sheet), (2, 1));
    assert_eq!(book.cell(DATA, at("G1")).text, "Amount2");
    assert_eq!(
        book.input(DATA, at("G2")),
        "=SUM(Ventas[Amount2])&\"Amount\""
    );
    assert_reads(&book, "Amount2", "[Amount2]");
}

// Measured in Excel: a formula alone cannot name a column the table does not have.
#[test]
fn replace_all_away_from_the_headers_names_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&dir.path().join("book.xlsx"));
    let away = Scope::Selection(DATA, vec![range("E1:E2")]);
    assert_eq!(replaced(&mut book, "Qty", "Amount", &away), (0, 1));
    assert_reads(&book, "Qty", "[Qty]");
    assert_eq!(book.input(DATA, at("E1")), "=SUM(Ventas[Qty])");
}

#[test]
fn a_formula_replaced_into_a_header_leaves_its_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&dir.path().join("book.xlsx"));
    let header = Scope::Selection(DATA, vec![range("B1")]);
    assert_eq!(replaced(&mut book, "Qty", "=1+1", &header), (1, 0));
    assert_reads(&book, "0", "[0]");
}

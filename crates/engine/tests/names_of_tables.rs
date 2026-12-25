// Spec: a name that reads a table keeps its text in the saved file while the file holds the table,
// and is written as the cells it reads once it does not: Excel repairs a file with a name that
// reads a table it lacks.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Formula, Table, TableColumn, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, RowIdx, SheetId};

const DATA: SheetId = SheetId(0);
const USES: SheetId = SheetId(1);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

// Sheet1 holds Table1 over A2:B5, with Qty 10, 12 and 14, and Sheet2 uses the names.
fn opened_with(path: &Path, names: &[(&str, &str)], formulas: [&str; 3]) -> Workbook {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (row, qty) in (2..).zip([10.0, 12.0, 14.0]) {
        sheet.write_string(row, 0, "x").unwrap();
        sheet.write_number(row, 1, qty).unwrap();
    }
    let columns = [
        TableColumn::new().set_header("Item"),
        TableColumn::new().set_header("Qty"),
    ];
    let table = Table::new().set_name("Table1").set_columns(&columns);
    sheet.add_table(1, 0, 4, 1, &table).unwrap();
    let uses = source.add_worksheet();
    for (row, formula) in (0..).zip(formulas) {
        uses.write_formula(row, 0, Formula::new(formula).set_result("0"))
            .unwrap();
    }
    for (name, formula) in names {
        source.define_name(*name, &format!("={formula}")).unwrap();
    }
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn opened(path: &Path) -> Workbook {
    let names = [("quantities", AS_WRITTEN[0]), ("total", AS_WRITTEN[1])];
    opened_with(path, &names, ["=SUM(quantities)", "=total", "=total*2"])
}

// The table by its name alone, which reads all its data.
const WHOLE_AS_WRITTEN: [&str; 3] = ["ROWS(Table1)", "SUM(Table1)+Sheet1!$B$5", "Table1"];

fn opened_whole(path: &Path) -> Workbook {
    let [height, plus, whole] = WHOLE_AS_WRITTEN;
    let names = [("height", height), ("plus", plus), ("whole", whole)];
    let formulas = ["=height", "=plus", "=SUM(whole)*10+COLUMNS(whole)"];
    opened_with(path, &names, formulas)
}

fn shown(book: &Workbook) -> [String; 3] {
    ["A1", "A2", "A3"].map(|cell| book.cell(USES, at(cell)).text)
}

fn part(path: &Path, name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    let mut part = archive.by_name(name).ok()?;
    part.read_to_string(&mut text).unwrap();
    Some(text)
}

// The formulas of the names of the workbook, in the order the file lists them.
fn saved_names(path: &Path) -> Vec<String> {
    let xml = part(path, "xl/workbook.xml").unwrap();
    xml.split("</definedName>")
        .filter(|name| name.contains("<definedName ") && !name.contains("localSheetId"))
        .map(|name| name.rsplit('>').next().unwrap().to_string())
        .collect()
}

fn holds_table(path: &Path) -> bool {
    part(path, "xl/worksheets/sheet1.xml")
        .unwrap()
        .contains("tablePart ")
}

// Saves, checks what the file holds and that it opens with the values shown.
fn saved<const N: usize>(
    book: &Workbook,
    path: &Path,
    target: SaveTarget,
    table: bool,
    names: [&str; N],
) {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
    assert_eq!(holds_table(path), table);
    assert_eq!(saved_names(path), names);
    let reopened = open_xlsx(path).unwrap().workbook;
    assert_eq!(shown(&reopened), shown(book));
}

const AS_WRITTEN: [&str; 2] = ["Table1[Qty]", "SUM(Table1[Qty])+Sheet1!$B$5"];
const TARGETS: [SaveTarget; 2] = [SaveTarget::Document, SaveTarget::Copy];

#[test]
fn a_file_that_keeps_the_table_keeps_the_names() {
    for target in TARGETS {
        let dir = tempfile::tempdir().unwrap();
        let mut book = opened(&dir.path().join("table.xlsx"));
        assert_eq!(shown(&book), ["36", "50", "100"]);
        book.set_input(DATA, at("B3"), "20").unwrap();
        assert_eq!(shown(&book), ["46", "60", "120"]);
        let path = dir.path().join("saved.xlsx");
        saved(&book, &path, target, true, AS_WRITTEN);

        // The table grows with the row, so its names read the new cell too.
        book.insert_rows(DATA, RowIdx::new(3).unwrap(), 1).unwrap();
        book.set_input(DATA, at("B4"), "1").unwrap();
        assert_eq!(shown(&book), ["47", "61", "122"]);
        let path = dir.path().join("grown.xlsx");
        let names = [AS_WRITTEN[0], "SUM(Table1[Qty])+Sheet1!$B$6"];
        saved(&book, &path, target, true, names);
    }
}

// A header the table does not know makes the save drop it.
#[test]
fn a_save_that_drops_the_table_writes_the_cells_it_covers_now() {
    for target in TARGETS {
        let dir = tempfile::tempdir().unwrap();
        let mut book = opened(&dir.path().join("table.xlsx"));
        book.insert_rows(DATA, RowIdx::new(0).unwrap(), 1).unwrap();
        book.set_input(DATA, at("B3"), "Renamed").unwrap();
        assert_eq!(shown(&book), ["36", "50", "100"]);
        let path = dir.path().join("saved.xlsx");
        let names = ["Sheet1!$B$4:$B$6", "SUM(Sheet1!$B$4:$B$6)+Sheet1!$B$6"];
        saved(&book, &path, target, false, names);
        assert_eq!(shown(&book), ["36", "50", "100"]);
    }
}

// Makes the next save write every part.
fn add_hidden_sheet(book: &mut Workbook) {
    let added = book.add_sheet().unwrap();
    book.hide_sheet(added).unwrap();
}

#[test]
fn a_save_that_writes_every_part_writes_the_cells_it_covers_now() {
    for target in TARGETS {
        let dir = tempfile::tempdir().unwrap();
        let mut book = opened(&dir.path().join("table.xlsx"));
        add_hidden_sheet(&mut book);
        let path = dir.path().join("saved.xlsx");
        let names = ["Sheet1!$B$3:$B$5", "SUM(Sheet1!$B$3:$B$5)+Sheet1!$B$5"];
        saved(&book, &path, target, false, names);

        // The file has no table by now, and the cells of the one of the workbook move.
        book.insert_rows(DATA, RowIdx::new(0).unwrap(), 1).unwrap();
        let path = dir.path().join("moved.xlsx");
        let names = ["Sheet1!$B$4:$B$6", "SUM(Sheet1!$B$4:$B$6)+Sheet1!$B$6"];
        saved(&book, &path, target, false, names);
        assert_eq!(shown(&book), ["36", "50", "100"]);
    }
}

#[test]
fn the_copy_of_the_sheet_is_saved_with_names_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&dir.path().join("table.xlsx"));
    book.duplicate_sheet(DATA).unwrap();
    let path = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let names = ["Sheet1!$B$3:$B$5", "SUM(Sheet1!$B$3:$B$5)+Sheet1!$B$5"];
    assert_eq!(saved_names(&path), names);
    let xml = part(&path, "xl/workbook.xml").unwrap();
    assert!(xml.contains("$B$3:$B$5</definedName>"), "{xml}");
    assert!(!xml.contains("Table1["), "{xml}");

    book.undo().unwrap();
    assert_eq!(shown(&book), ["36", "50", "100"]);
    let path = dir.path().join("undone.xlsx");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    assert!(!part(&path, "xl/workbook.xml").unwrap().contains("Table1["));
}

#[test]
fn deleting_the_column_a_name_reads_gives_ref_until_undone() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&dir.path().join("table.xlsx"));
    book.delete_columns(DATA, at("B1").col, 1).unwrap();
    assert_eq!(shown(&book), ["#REF!"; 3]);
    let path = dir.path().join("deleted.xlsx");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Copy).unwrap()).unwrap();
    assert_eq!(saved_names(&path), ["#REF!", "SUM(#REF!)+#REF!"]);
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(shown(&reopened), ["#REF!"; 3]);

    book.undo().unwrap();
    assert_eq!(shown(&book), ["36", "50", "100"]);
    let path = dir.path().join("undone.xlsx");
    saved(&book, &path, SaveTarget::Copy, true, AS_WRITTEN);
}

#[test]
fn a_file_that_keeps_the_table_keeps_the_names_of_all_of_it() {
    for target in TARGETS {
        let dir = tempfile::tempdir().unwrap();
        let mut book = opened_whole(&dir.path().join("table.xlsx"));
        assert_eq!(shown(&book), ["3", "50", "362"]);
        book.set_input(DATA, at("B3"), "20").unwrap();
        assert_eq!(shown(&book), ["3", "60", "462"]);
        let path = dir.path().join("saved.xlsx");
        saved(&book, &path, target, true, WHOLE_AS_WRITTEN);

        // One row above the table and one inside of it. A file keeps the brackets Excel hides.
        book.insert_rows(DATA, RowIdx::new(0).unwrap(), 1).unwrap();
        assert_eq!(shown(&book), ["3", "60", "462"]);
        book.insert_rows(DATA, RowIdx::new(4).unwrap(), 1).unwrap();
        book.set_input(DATA, at("B5"), "1").unwrap();
        assert_eq!(shown(&book), ["4", "61", "472"]);
        let path = dir.path().join("grown.xlsx");
        let [height, _, whole] = WHOLE_AS_WRITTEN;
        let names = [height, "SUM(Table1[])+Sheet1!$B$7", whole];
        saved(&book, &path, target, true, names);
    }
}

#[test]
fn a_save_that_drops_the_table_writes_all_its_cells_in_the_names() {
    let drops: [fn(&mut Workbook); 2] = [
        |book| book.set_input(DATA, at("B2"), "Renamed").unwrap(),
        add_hidden_sheet,
    ];
    for (target, drop_table) in TARGETS
        .into_iter()
        .flat_map(|target| drops.map(|d| (target, d)))
    {
        let dir = tempfile::tempdir().unwrap();
        let mut book = opened_whole(&dir.path().join("table.xlsx"));
        drop_table(&mut book);
        let path = dir.path().join("saved.xlsx");
        let names = [
            "ROWS(Sheet1!$A$3:$B$5)",
            "SUM(Sheet1!$A$3:$B$5)+Sheet1!$B$5",
            "Sheet1!$A$3:$B$5",
        ];
        saved(&book, &path, target, false, names);
        assert_eq!(shown(&book), ["3", "50", "362"]);

        book.insert_rows(DATA, RowIdx::new(0).unwrap(), 1).unwrap();
        let path = dir.path().join("moved.xlsx");
        let names = [
            "ROWS(Sheet1!$A$4:$B$6)",
            "SUM(Sheet1!$A$4:$B$6)+Sheet1!$B$6",
            "Sheet1!$A$4:$B$6",
        ];
        saved(&book, &path, target, false, names);
        assert_eq!(shown(&book), ["3", "50", "362"]);
    }
}

// The table keeps its other columns, and so do the names, as its name alone names no column.
#[test]
fn the_names_of_all_of_a_table_keep_the_columns_left_after_one_is_deleted() {
    for target in TARGETS {
        let dir = tempfile::tempdir().unwrap();
        let mut book = opened_whole(&dir.path().join("table.xlsx"));
        book.delete_columns(DATA, at("A1").col, 1).unwrap();
        assert_eq!(shown(&book), ["3", "50", "361"]);
        let path = dir.path().join("deleted.xlsx");
        // Only the name whose cell moved is written again, with the brackets Excel hides.
        let [height, _, whole] = WHOLE_AS_WRITTEN;
        let names = [height, "SUM(Table1[])+Sheet1!$A$5", whole];
        saved(&book, &path, target, true, names);

        book.undo().unwrap();
        assert_eq!(shown(&book), ["3", "50", "362"]);
        if target == SaveTarget::Copy {
            let path = dir.path().join("undone.xlsx");
            saved(&book, &path, target, true, WHOLE_AS_WRITTEN);
        }
    }
}

#[test]
fn deleting_the_header_row_drops_the_table_and_writes_its_cells_in_the_names() {
    for target in TARGETS {
        let dir = tempfile::tempdir().unwrap();
        let mut book = opened_whole(&dir.path().join("table.xlsx"));
        book.delete_rows(DATA, RowIdx::new(1).unwrap(), 1).unwrap();
        assert_eq!(shown(&book), ["3", "50", "362"]);
        let path = dir.path().join("deleted.xlsx");
        let names = [
            "ROWS(Sheet1!$A$2:$B$4)",
            "SUM(Sheet1!$A$2:$B$4)+Sheet1!$B$4",
            "Sheet1!$A$2:$B$4",
        ];
        saved(&book, &path, target, false, names);

        book.undo().unwrap();
        assert_eq!(shown(&book), ["3", "50", "362"]);
    }
}

// Structured references to a table read from the file, through the real open, edit and save.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Formula, Table, TableColumn, Workbook as Source};
use zenkai_engine::{
    Blanks, Engine, Orientation, PasteContent, SaveTarget, Workbook, XlsxReader, open_xlsx_with,
    save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

// A table over A1:B4 with Qty 10, 12 and 14, and D1 = SUM(<table>[Qty]) cached as 36, as
// Excel saves it: shared strings and the table in its own part.
fn table_book(path: &Path, table_name: &str) {
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    for (row, (item, qty)) in [("a", 10.0), ("b", 12.0), ("c", 14.0)].iter().enumerate() {
        let row = u32::try_from(row).unwrap() + 1;
        sheet.write_string(row, 0, *item).unwrap();
        sheet.write_number(row, 1, *qty).unwrap();
    }
    let columns = [
        TableColumn::new().set_header("Item"),
        TableColumn::new().set_header("Qty"),
    ];
    let table = Table::new().set_name("Table1").set_columns(&columns);
    sheet.add_table(0, 0, 3, 1, &table).unwrap();
    sheet
        .write_formula(0, 3, Formula::new("=SUM(Table1[Qty])").set_result("36"))
        .unwrap();
    book.save(path).unwrap();
    rename_table(path, table_name);
}

// rust_xlsxwriter refuses a table name that reads as a cell, so the name is set in the parts.
fn rename_table(path: &Path, table_name: &str) {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        let name = file.name().to_string();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        if name == "xl/tables/table1.xml" || name == "xl/worksheets/sheet1.xml" {
            let xml = String::from_utf8(bytes).unwrap();
            assert!(xml.contains("Table1"), "{name}: {xml}");
            bytes = xml.replace("Table1", table_name).into_bytes();
        }
        out.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        out.write_all(&bytes).unwrap();
    }
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

fn cell_element(path: &Path, cell: &str) -> String {
    cell_element_in(path, "xl/worksheets/sheet1.xml", cell)
}

fn cell_element_in(path: &Path, part: &str, cell: &str) -> String {
    let xml = part_text(path, part);
    let start = xml.find(&format!("<c r=\"{cell}\"")).unwrap();
    xml[start..start + xml[start..].find("</c>").unwrap()].to_string()
}

fn part_text(path: &Path, part: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut xml = String::new();
    archive
        .by_name(part)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn has_part(path: &Path, name: &str) -> bool {
    let archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    archive.file_names().any(|part| part == name)
}

// Only the fast reader keeps the file's parts to copy from. A book the IronCalc reader opened
// is saved whole, which drops the table, so a formula that named it is written as its range.
fn saved_sum(reader: XlsxReader, table_name: &str) -> String {
    match reader {
        XlsxReader::IronCalc => "SUM($B$2:$B$4)".to_string(),
        _ => format!("SUM({table_name}[Qty])"),
    }
}

fn sum_survives_open_edit_and_save(reader: XlsxReader, table_name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, table_name);

    let mut opened = open_xlsx_with(&path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    let book = &mut opened.workbook;
    assert_eq!(book.cell(SHEET, at("D1")).text, "36");

    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    let element = cell_element(&saved, "D1");
    assert!(element.contains("<v>36</v>"), "{element}");
    assert!(!element.contains("t=\"e\""), "{element}");
    assert!(
        element.contains(&format!("<f>{}</f>", saved_sum(reader, table_name))),
        "{element}"
    );
    assert_eq!(
        has_part(&saved, "xl/tables/table1.xml"),
        reader != XlsxReader::IronCalc
    );

    book.set_input(SHEET, at("E1"), &format!("=SUM({table_name}[Qty])"))
        .unwrap();
    book.set_input(
        SHEET,
        at("F1"),
        &format!("=SUM({table_name}[[#Data],[Qty]])"),
    )
    .unwrap();
    book.set_input(SHEET, at("B2"), "20").unwrap();
    for cell in ["D1", "E1", "F1"] {
        assert_eq!(book.cell(SHEET, at(cell)).text, "46", "{cell}");
    }
}

#[test]
fn fast_reader_sums_a_table_column() {
    sum_survives_open_edit_and_save(XlsxReader::Fast, "Table1");
}

#[test]
fn ironcalc_reader_sums_a_table_column() {
    sum_survives_open_edit_and_save(XlsxReader::IronCalc, "Table1");
}

#[test]
fn fast_reader_sums_a_table_named_like_a_cell() {
    sum_survives_open_edit_and_save(XlsxReader::Fast, "Tbl1");
}

#[test]
fn ironcalc_reader_sums_a_table_named_like_a_cell() {
    sum_survives_open_edit_and_save(XlsxReader::IronCalc, "Tbl1");
}

// A formula the parser cannot read keeps its text.
#[test]
fn unreadable_references_to_a_table_named_like_a_cell_keep_their_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, "Tbl1");
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    for formula in ["=SUM(A1[])", "=SUM(Tbl1[Missing])"] {
        book.set_input(SHEET, at("G1"), formula).unwrap();
        assert_eq!(book.input(SHEET, at("G1")), formula);
    }
}

// Excel ignores case in a table and column name and writes the table's own back.
#[test]
fn names_typed_in_any_case_are_saved_in_the_tables_case() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, "Tbl1");
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.set_input(SHEET, at("G1"), "=sum(tbl1[qty])").unwrap();
    assert_eq!(book.input(SHEET, at("G1")), "=SUM(Tbl1[Qty])");
    assert_eq!(book.cell(SHEET, at("G1")).text, "36");
}

// Every form typed next to the table, and the file's own formula in a row written again,
// is saved as written while the file keeps the table, which only the fast reader copies.
#[test]
fn fast_reader_saves_typed_structured_references_as_typed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, "Tbl1");
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    let typed = [
        ("F1", "SUM(Tbl1[Qty])", "36"),
        ("F2", "SUM(Tbl1[[#Data],[Qty]])", "36"),
        ("F3", "SUM(Tbl1[#Data])", "36"),
        ("F4", "SUM(Tbl1[#All])", "36"),
        ("F5", "COUNTA(Tbl1[#Headers])", "2"),
        ("F6", "COUNTA(Tbl1[[#Headers],[Qty]])", "1"),
        ("F7", "SUM(Tbl1[[Item]:[Qty]])", "36"),
        ("F8", "SUM(Tbl1[[#All],[Qty]])", "36"),
        ("G3", "Tbl1[[#This Row],[Qty]]*2", "24"),
        ("H3", "SUM(Tbl1[#This Row])", "12"),
        ("F9", "ROWS(Tbl1[])", "3"),
        ("F10", "VLOOKUP(\"b\",Tbl1[],2,FALSE)", "12"),
    ];
    for (cell, formula, _) in typed {
        book.set_input(SHEET, at(cell), &format!("={formula}"))
            .unwrap();
    }
    for (cell, formula, value) in typed {
        assert_eq!(book.cell(SHEET, at(cell)).text, value, "{cell}");
        assert_eq!(book.input(SHEET, at(cell)), format!("={formula}"), "{cell}");
    }

    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    assert!(has_part(&saved, "xl/tables/table1.xml"));
    for (cell, formula, value) in typed.into_iter().chain([("D1", "SUM(Tbl1[Qty])", "36")]) {
        let element = cell_element(&saved, cell);
        let formula = formula.replace('"', "&quot;");
        assert!(element.contains(&format!("<f>{formula}</f>")), "{element}");
        assert!(element.contains(&format!("<v>{value}</v>")), "{element}");
    }
}

// A save as another kind of file writes every part and drops the table, so a formula that named it is written as
// the range it reads: Excel would drop a formula naming a table the file lacks.
// A query table needs another part, so a save that writes every part leaves it out.
fn a_save_without_the_table_writes_ranges(reader: XlsxReader) {
    let dir = tempfile::tempdir().unwrap();
    let query = r#"<table tableType="queryTable" "#;
    let mut book = book_with_table_part(dir.path(), reader, "<table ", query);
    book.set_input(SHEET, at("F1"), "=SUM(Sales[[#Data],[Qty]])")
        .unwrap();
    book.set_input(SHEET, at("G3"), "=Sales[[#This Row],[Qty]]*2")
        .unwrap();
    assert_eq!(book.input(SHEET, at("D1")), "=SUM(Sales[Qty])");

    let saved = dir.path().join("saved.xlsm");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    assert!(!has_part(&saved, "xl/tables/table1.xml"));
    for (cell, formula, value) in [
        ("D1", "SUM($B$2:$B$4)", "36"),
        ("F1", "SUM($B$2:$B$4)", "36"),
        ("G3", "$B3*2", "24"),
    ] {
        let element = cell_element(&saved, cell);
        assert!(element.contains(&format!("<f>{formula}</f>")), "{element}");
        assert!(element.contains(&format!("<v>{value}</v>")), "{element}");
    }
}

#[test]
fn fast_reader_saves_ranges_once_the_table_is_dropped() {
    a_save_without_the_table_writes_ranges(XlsxReader::Fast);
}

#[test]
fn ironcalc_reader_saves_ranges_once_the_table_is_dropped() {
    a_save_without_the_table_writes_ranges(XlsxReader::IronCalc);
}

// Deliberate: as in Excel, a transposed column of the table still names the table, while
// [#This Row] moves with the transposed cell and is pasted as the range it reads.
#[test]
fn a_transposed_paste_keeps_only_references_that_stay_put() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, "Tbl1");
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.set_input(SHEET, at("G3"), "=Tbl1[[#This Row],[Qty]]*2")
        .unwrap();
    for (from, to) in [("D1", "D8"), ("G3", "G8")] {
        let copied = book.copy(SHEET, Range::single(at(from))).unwrap();
        book.paste_special(
            SHEET,
            Range::single(at(to)),
            &copied,
            PasteContent::All,
            Orientation::Transposed,
            Blanks::Paste,
        )
        .unwrap();
    }
    assert_eq!(book.input(SHEET, at("D8")), "=SUM(Tbl1[Qty])");
    let this_row = book.input(SHEET, at("G8"));
    assert!(!this_row.contains("Tbl1["), "{this_row}");
}

// A formula in a header makes a save that copies from the file drop the sheet's link to its table,
// so the sheet written again names no table: its formulas are written as ranges.
#[test]
fn a_patch_save_that_drops_the_table_writes_ranges() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, "Tbl1");
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.set_input(SHEET, at("A1"), "=\"Renamed\"").unwrap();

    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    let element = cell_element(&saved, "D1");
    assert!(element.contains("<f>SUM($B$2:$B$4)</f>"), "{element}");
    assert!(element.contains("<v>36</v>"), "{element}");
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(&saved).unwrap())).unwrap();
    let mut sheet = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut sheet)
        .unwrap();
    assert!(!sheet.contains("tableParts"), "{sheet}");
}

// Excel saves a formula over a table without a totals row as it was written, #REF! included.
#[test]
fn fast_reader_saves_a_reference_to_missing_totals_as_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, "Tbl1");
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    let typed = [
        ("F1", "SUM(Tbl1[#Totals])"),
        ("F2", "SUM(Tbl1[[#Totals],[Qty]])"),
    ];
    for (cell, formula) in typed {
        book.set_input(SHEET, at(cell), &format!("={formula}"))
            .unwrap();
        assert_eq!(book.cell(SHEET, at(cell)).text, "#REF!", "{cell}");
    }

    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    for (cell, formula) in typed {
        let element = cell_element(&saved, cell);
        assert!(element.contains(&format!("<f>{formula}</f>")), "{element}");
        assert!(element.contains("#REF!"), "{element}");
    }

    let reopened = open_xlsx_with(&saved, XlsxReader::Fast).unwrap().workbook;
    for (cell, formula) in typed {
        assert_eq!(reopened.input(SHEET, at(cell)), format!("={formula}"));
        assert_eq!(reopened.cell(SHEET, at(cell)).text, "#REF!", "{cell}");
    }
}

// A save that drops the table leaves nothing for the text of a reference to missing totals
// to name, so it is written as the error it evaluates to.
#[test]
fn a_patch_save_that_drops_the_table_writes_ref_for_missing_totals() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, "Tbl1");
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.set_input(SHEET, at("F1"), "=SUM(Tbl1[#Totals])")
        .unwrap();
    book.set_input(SHEET, at("A1"), "=\"Renamed\"").unwrap();

    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    let element = cell_element(&saved, "F1");
    assert!(element.contains("<f>SUM(#REF!)</f>"), "{element}");
}

// A table over A1:F5 holding 1 in each of its 24 data cells, with J3 = SUM(Table1[#All]).
fn wide_table_book(path: &Path) {
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    let headers = ["A", "B", "C", "D", "E", "F"];
    for row in 1..5 {
        for col in 0..6 {
            sheet.write_number(row, col, 1.0).unwrap();
        }
    }
    let columns: Vec<TableColumn> = headers
        .iter()
        .map(|header| TableColumn::new().set_header(*header))
        .collect();
    let table = Table::new().set_name("Table1").set_columns(&columns);
    sheet.add_table(0, 0, 4, 5, &table).unwrap();
    sheet
        .write_formula(2, 9, Formula::new("=SUM(Table1[#All])").set_result("24"))
        .unwrap();
    book.save(path).unwrap();
}

// Excel grows a table by a row inserted inside it and keeps the formulas naming it as written.
#[test]
fn a_row_inserted_inside_a_table_keeps_a_reference_to_all_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    wide_table_book(&path);
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(book.cell(SHEET, at("J3")).text, "24");

    book.insert_rows(SHEET, RowIdx::new(2).unwrap(), 1).unwrap();
    assert_eq!(book.input(SHEET, at("J4")), "=SUM(Table1[#All])");
    assert_eq!(book.cell(SHEET, at("J4")).text, "24");
    book.set_input(SHEET, at("A3"), "5").unwrap();
    assert_eq!(book.cell(SHEET, at("J4")).text, "29");

    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    let element = cell_element(&saved, "J4");
    assert!(element.contains("<f>SUM(Table1[#All])</f>"), "{element}");
    assert!(element.contains("<v>29</v>"), "{element}");
    let table = part_text(&saved, "xl/tables/table1.xml");
    assert!(table.contains(r#"ref="A1:F6""#), "{table}");
    let reopened = open_xlsx_with(&saved, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(reopened.input(SHEET, at("J4")), "=SUM(Table1[#All])");
    assert_eq!(reopened.cell(SHEET, at("J4")).text, "29");

    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("J3")), "=SUM(Table1[#All])");
    assert_eq!(book.cell(SHEET, at("J3")).text, "24");
}

// Sheet1 holds Table1 over A1:B4 and Sheet2 sums its Qty column in A1.
fn table_read_from_another_sheet(path: &Path) {
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    for (row, qty) in [10.0, 12.0, 14.0].iter().enumerate() {
        let row = u32::try_from(row).unwrap() + 1;
        sheet.write_string(row, 0, "x").unwrap();
        sheet.write_number(row, 1, *qty).unwrap();
    }
    let columns = [
        TableColumn::new().set_header("Item"),
        TableColumn::new().set_header("Qty"),
    ];
    let table = Table::new().set_name("Table1").set_columns(&columns);
    sheet.add_table(0, 0, 3, 1, &table).unwrap();
    book.add_worksheet()
        .write_formula(0, 0, Formula::new("=SUM(Table1[Qty])").set_result("36"))
        .unwrap();
    book.save(path).unwrap();
}

// A formula in a header unlinks the table of Sheet1. A copy of the rows of Sheet2 would name a table
// the file no longer holds, which Excel repairs, so its formula is written as the range.
fn unlinking_a_table_writes_ranges_on_another_sheet(edit_on_reader: Option<&str>) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_read_from_another_sheet(&path);
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    let reader = SheetId(1);
    assert_eq!(book.cell(reader, at("A1")).text, "36");
    book.set_input(SHEET, at("A1"), "=\"Renamed\"").unwrap();
    if let Some(cell) = edit_on_reader {
        book.set_input(reader, at(cell), "7").unwrap();
    }

    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    assert!(!part_text(&saved, "xl/worksheets/sheet1.xml").contains("tableParts"));
    let element = cell_element_in(&saved, "xl/worksheets/sheet2.xml", "A1");
    assert!(
        element.contains("<f>SUM(Sheet1!$B$2:$B$4)</f>"),
        "{element}"
    );
    assert!(element.contains("<v>36</v>"), "{element}");
    let reopened = open_xlsx_with(&saved, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(reopened.input(reader, at("A1")), "=SUM(Sheet1!$B$2:$B$4)");
    assert_eq!(reopened.cell(reader, at("A1")).text, "36");
}

#[test]
fn unlinking_a_table_writes_ranges_on_a_sheet_the_save_copies() {
    unlinking_a_table_writes_ranges_on_another_sheet(None);
}

#[test]
fn unlinking_a_table_writes_ranges_on_a_sheet_written_row_by_row() {
    unlinking_a_table_writes_ranges_on_another_sheet(Some("C40"));
}

// Excel reads a table name alone as the table's data, and shows it without brackets,
// which only the file has.
#[test]
fn a_table_name_alone_reads_the_data_in_every_function() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, "Sales");
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    let other = book.add_sheet().unwrap();
    let typed = [
        ("F1", "ROWS(Sales[])", "ROWS(Sales)", "3"),
        ("F2", "ROWS(Sales)", "ROWS(Sales)", "3"),
        ("F3", "ROWS(sales)", "ROWS(Sales)", "3"),
        ("F4", "rows(SALES[])", "ROWS(Sales)", "3"),
        ("F5", "COLUMNS(Sales)", "COLUMNS(Sales)", "2"),
        (
            "F6",
            "VLOOKUP(\"b\",Sales[],2,FALSE)",
            "VLOOKUP(\"b\",Sales,2,FALSE)",
            "12",
        ),
        ("F7", "INDEX(Sales,3,2)", "INDEX(Sales,3,2)", "14"),
        ("F8", "SUM(Sales,1)", "SUM(Sales,1)", "37"),
        ("F9", "COUNTA(Sales[])", "COUNTA(Sales)", "6"),
        (
            "F10",
            "SUMPRODUCT(--(Sales=12))",
            "SUMPRODUCT(--(Sales=12))",
            "1",
        ),
        ("F11", "SHEET(Sales)", "SHEET(Sales)", "1"),
        ("F12", "ISREF(Sales)", "ISREF(Sales)", "TRUE"),
    ];
    for sheet in [SHEET, other] {
        for (cell, formula, shown, value) in typed {
            book.set_input(sheet, at(cell), &format!("={formula}"))
                .unwrap();
            assert_eq!(book.input(sheet, at(cell)), format!("={shown}"));
            assert_eq!(book.cell(sheet, at(cell)).text, value, "{formula}");
            book.set_input(sheet, at(cell), &format!("={shown}"))
                .unwrap();
            assert_eq!(book.cell(sheet, at(cell)).text, value, "{shown}");
        }
    }
    book.set_input(SHEET, at("B3"), "20").unwrap();
    for sheet in [SHEET, other] {
        assert_eq!(book.cell(sheet, at("F6")).text, "20");
        assert_eq!(book.cell(sheet, at("F8")).text, "45");
    }

    // A save after adding a sheet writes every part and drops the table.
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    for (cell, formula, ..) in typed {
        book.set_input(SHEET, at(cell), &format!("={formula}"))
            .unwrap();
    }
    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    // The first cell of a run of equal formulas is the one that holds the text.
    let element = cell_element(&saved, "F1");
    assert!(element.contains(">ROWS(Sales[])</f>"), "{element}");
    let reopened = open_xlsx_with(&saved, XlsxReader::Fast).unwrap().workbook;
    for (cell, _, shown, value) in typed {
        assert_eq!(reopened.input(SHEET, at(cell)), format!("={shown}"));
        assert_eq!(reopened.cell(SHEET, at(cell)).text, value, "{shown}");
    }
}

// As in Excel, a column deleted at the edge of the table shrinks what the name reads, as the
// formula names no column.
#[test]
fn a_table_name_alone_shrinks_with_its_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    table_book(&path, "Sales");
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.set_input(SHEET, at("F1"), "=COLUMNS(Sales)").unwrap();
    book.delete_columns(SHEET, ColIdx::new(0).unwrap(), 1)
        .unwrap();
    assert_eq!(book.cell(SHEET, at("E1")).text, "1");
    book.undo().unwrap();
    assert_eq!(book.input(SHEET, at("F1")), "=COLUMNS(Sales)");
    assert_eq!(book.cell(SHEET, at("F1")).text, "2");
}

// Opens a table whose part says something no table can, with D1 = SUM(Sales[Qty]) from the
// file and the same formula and SUM(Sales[]) typed in E1 and E2.
// The save reads the opened file again, so it lives in the caller's directory.
fn book_with_table_part(dir: &Path, reader: XlsxReader, from: &str, to: &str) -> Workbook {
    let path = dir.join("table.xlsx");
    table_book(&path, "Sales");
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(&path).unwrap())).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        let name = file.name().to_string();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        if name == "xl/tables/table1.xml" {
            let xml = String::from_utf8(bytes).unwrap();
            assert!(xml.contains(from), "{xml}");
            bytes = xml.replacen(from, to, 1).into_bytes();
        }
        out.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        out.write_all(&bytes).unwrap();
    }
    std::fs::write(&path, out.finish().unwrap().into_inner()).unwrap();
    let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
    for (cell, formula) in [("E1", "=SUM(Sales[Qty])"), ("E2", "=SUM(Sales[])")] {
        book.set_input(SHEET, at(cell), formula).unwrap();
    }
    book
}

const TABLE_REF: &str = r#" ref="A1:B4""#;

#[test]
fn a_table_whose_range_does_not_read_keeps_the_formulas_naming_it() {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        for reference in [
            "",
            "nonsense",
            "A1",
            "A1:",
            "A1:XFE4",
            "A1:B1048577",
            "A0:B4",
        ] {
            let to = format!(r#" ref="{reference}""#);
            let dir = tempfile::tempdir().unwrap();
            let mut book = book_with_table_part(dir.path(), reader, TABLE_REF, &to);
            assert_eq!(book.cell(SHEET, at("D1")).text, "36", "{reference}");
            book.insert_rows(SHEET, RowIdx::new(9).unwrap(), 1).unwrap();
            for (cell, formula) in [
                ("D1", "=SUM(Sales[Qty])"),
                ("E1", "=SUM(Sales[Qty])"),
                ("E2", "=SUM(Sales[])"),
            ] {
                assert_eq!(book.input(SHEET, at(cell)), formula, "{reference}");
            }

            let saved = dir.path().join("saved.xlsx");
            save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
            let element = cell_element(&saved, "D1");
            assert!(element.contains("<f>SUM(Sales[Qty])</f>"), "{element}");
        }
    }
}

#[test]
fn a_table_with_more_rows_or_columns_than_its_range_reads_no_cell_outside_it() {
    let most = u32::MAX.to_string();
    let half = i32::MAX.to_string();
    let count = |name: &str, count: &str| format!(r#"{TABLE_REF} {name}="{count}""#);
    let cases = [
        (r#" ref="B4:A1""#.to_string(), "36", "36"),
        (r#" ref="A1:B1""#.to_string(), "#REF!", "#REF!"),
        (r#" ref="XFD1:XFD4""#.to_string(), "#REF!", "0"),
        (count("headerRowCount", &most), "#REF!", "#REF!"),
        (count("headerRowCount", &half), "#REF!", "#REF!"),
        (count("totalsRowCount", &most), "#REF!", "#REF!"),
        (count("totalsRowCount", &half), "#REF!", "#REF!"),
    ];
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        for (to, column, whole) in &cases {
            let dir = tempfile::tempdir().unwrap();
            let book = book_with_table_part(dir.path(), reader, TABLE_REF, to);
            assert_eq!(book.cell(SHEET, at("E1")).text, *column, "{to}");
            assert_eq!(book.cell(SHEET, at("E2")).text, *whole, "{to}");
            assert_eq!(book.input(SHEET, at("E1")), "=SUM(Sales[Qty])", "{to}");
        }
    }
}

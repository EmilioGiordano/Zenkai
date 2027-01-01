// Spec: once a cell was edited, a workbook with a data table, or with formulas that Excel can
// calculate and Zenkai cannot, asks Excel for a full calculation on opening, unless it keeps the
// value of a function that Excel may not know.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::Formula;
use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, Range, RowIdx, SheetId, StyleChange};

const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const WORKBOOK_PART: &str = "xl/workbook.xml";
// Each of the first three has a number in A1, and the formulas are in column A of the last one.
const SHEETS: [&str; 4] = ["Sheet1", "Sheet2", "My Sheet", "Total"];
const SHEET2: SheetId = SheetId(1);
const TOTAL: SheetId = SheetId(3);
const OPTIONS: &str = r#"<calcPr calcId="191029" iterate="1"/>"#;
const ASKS: &str = r#"fullCalcOnLoad="1""#;
// Only a save that copies the part from the file keeps it.
const COPIED: &str = "<fileVersion";

const SEVERAL: (&str, &str) = ("SUM(Sheet1:Sheet2!A1)", "11");
const ADD_IN: (&str, &str) = ("MYADDIN(1)", "5");
const OVER_PIVOT: (&str, &str) = ("GETPIVOTDATA(\"Sum\",$L$1)", "42");
const LINK: (&str, &str) = ("[1]Sheet1!A1", "7");
const NAMES: [(&str, &str); 5] = [
    ("Areas", "Total!$D$20,Total!$E$20:$E$21"),
    ("Twice", "SUM(Sheet1:Sheet2!$A$1)*2"),
    ("Added", "MYADDIN(1)+1"),
    ("Over", "Twice+1"),
    ("Three", "SUM('Sheet1:My Sheet'!$A$1)"),
];

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// The parts of the package with `edit` done to the one called `edited`, and the `added` ones.
fn edit_part(path: &Path, edited: &str, added: &[(&str, &str)], edit: impl Fn(&str) -> String) {
    let mut plain = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..plain.len() {
        let mut entry = plain.by_index(index).unwrap();
        let mut body = String::new();
        entry.read_to_string(&mut body).unwrap();
        if entry.name() == edited {
            body = edit(&body);
        }
        zip.start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    for (name, body) in added {
        zip.start_file(*name, zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    std::fs::write(path, zip.finish().unwrap().into_inner()).unwrap();
}

// The names go in by hand, as `rust_xlsxwriter` checks them.
fn file_with(dir: &Path, formulas: &[(&str, &str)], options: &str) -> PathBuf {
    let path = dir.join("book.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    for (name, number) in SHEETS.iter().zip([1, 10, 100, 0]) {
        let sheet = source.add_worksheet();
        sheet.set_name(*name).unwrap();
        sheet.write_number(0, 9, 3).unwrap();
        if *name != SHEETS[3] {
            sheet.write_number(0, 0, number).unwrap();
            continue;
        }
        for (row, (formula, value)) in (0..).zip(formulas) {
            let formula = Formula::new(*formula).set_result(*value);
            sheet.write_formula(row, 0, formula).unwrap();
        }
    }
    source.save(&path).unwrap();
    let names: String = NAMES
        .iter()
        .map(|(name, text)| format!(r#"<definedName name="{name}">{text}</definedName>"#))
        .collect();
    edit_part(&path, WORKBOOK_PART, &[], |part| {
        let start = part.find("<calcPr").unwrap();
        let end = start + part[start..].find("/>").unwrap() + "/>".len();
        assert!(part.contains(COPIED) && !part.contains("<definedNames>"));
        format!(
            "{}<definedNames>{names}</definedNames>{options}{}",
            &part[..start],
            &part[end..]
        )
    });
    path
}

// In the sheet with the formulas, which nothing but its relationships tells.
fn add_pivot_table(path: &Path) {
    let parts = [
        (
            "xl/pivotTables/pivotTable1.xml",
            r#"<pivotTableDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="Pivot1" cacheId="1" dataCaption="Values"><location ref="L1:M3" firstHeaderRow="1" firstDataRow="1" firstDataCol="1"/></pivotTableDefinition>"#,
        ),
        (
            "xl/worksheets/_rels/sheet4.xml.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotTable" Target="../pivotTables/pivotTable1.xml"/></Relationships>"#,
        ),
    ];
    edit_part(path, "[Content_Types].xml", &parts, |types| {
        types.replace(
            "</Types>",
            r#"<Override PartName="/xl/pivotTables/pivotTable1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotTable+xml"/></Types>"#,
        )
    });
}

// From A20 of the sheet: a data table of B20 for two values of J1, and its total beside it.
fn add_data_table(path: &Path, sheet: SheetId, attributes: &str) {
    let part = format!("xl/worksheets/sheet{}.xml", sheet.0 + 1);
    let table = format!(
        r#"<f t="dataTable" ref="B21:B22" dt2D="0" dtr="0" r1="J1"{attributes}/><v>10</v>"#
    );
    edit_part(path, &part, &[], |xml| {
        assert!(xml.contains("</sheetData>"), "{xml}");
        xml.replace(
            "</sheetData>",
            &format!(
                r#"<row r="20"><c r="B20"><f>Sheet2!A1*J1</f><v>30</v></c><c r="C20"><f>SUM(B21:B22)</f><v>30</v></c></row><row r="21"><c r="A21"><v>1</v></c><c r="B21">{table}</c></row><row r="22"><c r="A22"><v>2</v></c><c r="B22"><v>20</v></c></row></sheetData>"#
            ),
        )
    });
}

#[track_caller]
fn assert_data_table(book: &Workbook, sheet: SheetId) {
    assert_eq!(book.data_tables(), 1);
    for (cell, text) in [("B21", "10"), ("B22", "20"), ("C20", "30")] {
        assert_eq!(book.cell(sheet, at(cell)).text, text, "{cell}");
    }
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None, "{reader:?}");
    opened.workbook
}

fn save(book: &Workbook, path: &Path, target: SaveTarget) {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
}

fn workbook_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut part = String::new();
    archive
        .by_name(WORKBOOK_PART)
        .unwrap()
        .read_to_string(&mut part)
        .unwrap();
    part
}

fn asks(path: &Path) -> bool {
    workbook_part(path).contains(ASKS)
}

fn type_in(book: &mut Workbook, sheet: SheetId, cell: &str, text: &str) {
    book.set_input(sheet, at(cell), text).unwrap();
}

// Whether the book asks, which has to be the same whatever way it is saved. The document is the
// last one, as the next save starts from it.
#[track_caller]
fn asks_every_way(book: &Workbook, document: &Path) -> bool {
    let beside = |name: &str| document.with_file_name(name);
    let mut files = Vec::new();
    for name in ["recovery.xlsx", "recovery.zkr"] {
        save(book, &beside(name), SaveTarget::Copy);
        files.push(beside(name));
    }
    std::fs::write(beside("package.xlsx"), book.to_xlsx().unwrap()).unwrap();
    files.push(beside("package.xlsx"));
    save(book, document, SaveTarget::Document);
    files.push(document.to_path_buf());
    let answers: Vec<bool> = files.iter().map(|file| asks(file)).collect();
    assert!(
        answers.iter().all(|answer| *answer == answers[0]),
        "{files:?}: {answers:?}"
    );
    answers[0]
}

// Of a file with `formulas` and an edit in a cell beside them.
fn asks_after_an_edit(formulas: &[(&str, &str)], reader: XlsxReader) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), formulas, OPTIONS);
    let mut book = open(&path, reader);
    type_in(&mut book, SHEET2, "A1", "20");
    for (row, (_, value)) in (1..).zip(formulas) {
        let shown = book.cell(TOTAL, at(&format!("A{row}"))).text;
        assert_eq!(shown, *value, "{reader:?}: {formulas:?}");
    }
    asks_every_way(&book, &path)
}

#[test]
fn a_formula_that_only_excel_calculates_asks_after_an_edit() {
    for reader in READERS {
        for formula in [
            SEVERAL,
            ("SUM('Sheet1:My Sheet'!A1)", "111"),
            ("SUM(Areas)", "8"),
            ("Twice", "22"),
            ("Over", "23"),
            ("_xlfn.AGGREGATE(9,6,J1:J2)", "3"),
            ("AGGREGATE(9,6,J1:J2)+Twice", "25"),
            ("_xlfn.FORECAST.ETS(3,J1:J2,J1:J2)", "4"),
            ("USDOLLAR(J1)", "3"),
            ("PHONETIC(J1)", "3"),
        ] {
            assert!(
                asks_after_an_edit(&[formula], reader),
                "{reader:?} {formula:?}"
            );
        }
    }
}

#[test]
fn a_kept_value_of_a_function_excel_may_not_know_asks_for_nothing() {
    for reader in READERS {
        for formulas in [
            &[ADD_IN][..],
            &[ADD_IN, SEVERAL],
            &[("Added", "6"), SEVERAL],
            &[("_xll.MYADDIN(1)", "5"), SEVERAL],
            &[("_xlfn.STOCKHISTORY(\"MSFT\",1)", "9"), SEVERAL],
            &[("SUM(Sheet1:Sheet2!A1)+MYADDIN(1)", "16")],
            // The file has no pivot table for it.
            &[OVER_PIVOT, SEVERAL],
            // Formulas that are not read here at all.
            &[("SUM(D1:D2 D2:D3)+MYADDIN(1)", "5"), SEVERAL],
        ] {
            assert!(
                !asks_after_an_edit(formulas, reader),
                "{reader:?} {formulas:?}"
            );
        }
    }
}

// Without the pivot table, Excel would give #REF! for the value that the formula keeps.
#[test]
fn a_formula_over_a_pivot_table_asks_only_in_a_file_that_keeps_it() {
    for reader in READERS {
        // The first save of a file that IronCalc's reader opened writes it whole.
        let keeps_parts = matches!(reader, XlsxReader::Fast);
        for formulas in [&[OVER_PIVOT][..], &[OVER_PIVOT, SEVERAL]] {
            let dir = tempfile::tempdir().unwrap();
            let path = file_with(dir.path(), formulas, OPTIONS);
            add_pivot_table(&path);
            let mut book = open(&path, reader);
            let copy = path.with_file_name("recovery.xlsx");
            save(&book, &copy, SaveTarget::Copy);
            assert!(!asks(&copy), "{reader:?} {formulas:?}");
            for number in ["20", "30"] {
                type_in(&mut book, SHEET2, "A1", number);
                save(&book, &copy, SaveTarget::Copy);
                assert_eq!(asks(&copy), keeps_parts, "{reader:?} {formulas:?}");
                assert_eq!(workbook_part(&copy).contains(COPIED), keeps_parts);
                let whole = path.with_file_name("package.xlsx");
                std::fs::write(&whole, book.to_xlsx().unwrap()).unwrap();
                assert!(!asks(&whole), "{reader:?} {formulas:?}");
                save(&book, &path, SaveTarget::Document);
                assert_eq!(asks(&path), keeps_parts, "{reader:?} {formulas:?}");
            }
            // Another kind of file copies nothing, and the next save starts from it.
            let other = path.with_file_name("book.xlsm");
            for number in ["40", "50"] {
                type_in(&mut book, SHEET2, "A1", number);
                save(&book, &other, SaveTarget::Document);
                assert!(!asks(&other), "{reader:?} {formulas:?}");
            }
            assert_eq!(book.cell(TOTAL, at("A1")).text, OVER_PIVOT.1);
        }
    }
}

// The copy is written without the pivot table, and its formula reads the one it would have.
#[test]
fn a_copied_sheet_without_its_pivot_table_asks_for_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), &[OVER_PIVOT, SEVERAL], OPTIONS);
    add_pivot_table(&path);
    let mut book = open(&path, XlsxReader::Fast);
    book.duplicate_sheet(TOTAL).unwrap();
    for number in ["20", "30"] {
        type_in(&mut book, SHEET2, "A1", number);
        save(&book, &path, SaveTarget::Document);
        let part = workbook_part(&path);
        assert!(part.contains(COPIED) && !part.contains(ASKS), "{part}");
    }
}

#[test]
fn what_is_kept_for_another_reason_neither_asks_nor_stops_others() {
    for reader in READERS {
        for formula in [LINK, ("SUM(D1:D2 D2:D3)", "5"), ("J1*2", "6")] {
            assert!(!asks_after_an_edit(&[formula], reader), "{formula:?}");
            assert!(
                asks_after_an_edit(&[formula, SEVERAL], reader),
                "{formula:?}"
            );
        }
    }
}

#[test]
fn a_workbook_that_was_not_edited_asks_for_nothing() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), &[SEVERAL], OPTIONS);
        let mut book = open(&path, reader);
        assert!(!asks_every_way(&book, &path), "{reader:?}");
        // A format changes no value.
        book.apply_style(TOTAL, Range::single(at("A1")), StyleChange::Bold(true))
            .unwrap();
        assert!(!asks_every_way(&book, &path), "{reader:?}");
    }
}

#[test]
fn an_undo_of_every_edit_takes_the_request_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), &[SEVERAL], OPTIONS);
    let mut book = open(&path, XlsxReader::Fast);
    type_in(&mut book, SHEET2, "A1", "20");
    type_in(&mut book, SHEET2, "A1", "30");
    assert!(asks_every_way(&book, &path));
    let asking = OPTIONS.replace("/>", &format!(" {ASKS}/>"));
    assert!(workbook_part(&path).contains(&asking));
    book.undo().unwrap();
    assert!(asks_every_way(&book, &path));
    book.undo().unwrap();
    assert!(!asks_every_way(&book, &path));
    assert!(workbook_part(&path).contains(OPTIONS));
    book.redo().unwrap();
    assert!(asks_every_way(&book, &path));
}

#[test]
fn an_edit_of_the_rows_or_of_the_order_of_the_sheets_asks_too() {
    type Edit = fn(&mut Workbook);
    let edits: [(&str, Edit); 4] = [
        ("rows", |book| {
            book.insert_rows(SHEET2, RowIdx::clamped(0), 1).unwrap();
        }),
        ("rows deleted", |book| {
            book.delete_rows(SHEET2, RowIdx::clamped(0), 1).unwrap();
        }),
        ("sheets", |book| book.move_sheet(SheetId(2), 1).unwrap()),
        // Excel takes the row as hidden, which AGGREGATE may skip.
        ("row of height 0", |book| {
            book.set_row_height(SHEET2, RowIdx::clamped(0), 0.0)
                .unwrap();
        }),
    ];
    for (name, edit) in edits {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), &[SEVERAL], OPTIONS);
        let mut book = open(&path, XlsxReader::Fast);
        edit(&mut book);
        assert!(asks_every_way(&book, &path), "{name}");
    }
}

// Excel would show the old value, or the #NAME? of a formula that is left without an end.
#[test]
fn a_change_of_the_sheets_alone_asks_for_what_reads_several() {
    type Edit = fn(&mut Workbook);
    const THREE: (&str, &str) = ("SUM('Sheet1:My Sheet'!A1)", "111");
    let edits: [(&str, Edit); 9] = [
        ("first deleted", |book| {
            book.delete_sheet(SheetId(0)).unwrap()
        }),
        ("middle deleted", |book| book.delete_sheet(SHEET2).unwrap()),
        ("last deleted", |book| {
            book.delete_sheet(SheetId(2)).unwrap()
        }),
        ("first moved", |book| {
            book.move_sheet(SheetId(0), 3).unwrap()
        }),
        ("middle moved", |book| book.move_sheet(SHEET2, 3).unwrap()),
        ("last moved", |book| book.move_sheet(SheetId(2), 0).unwrap()),
        ("renamed", |book| book.rename_sheet(SHEET2, "Two").unwrap()),
        ("added", |book| {
            book.add_sheet().unwrap();
        }),
        ("duplicated", |book| book.duplicate_sheet(SHEET2).unwrap()),
    ];
    for reader in READERS {
        for (name, edit) in edits {
            for (formulas, asked) in [
                (&[THREE][..], true),
                (&[("Three", "111")][..], true),
                (&[THREE, ADD_IN][..], false),
            ] {
                let dir = tempfile::tempdir().unwrap();
                let path = file_with(dir.path(), formulas, OPTIONS);
                let mut book = open(&path, reader);
                assert!(!asks_every_way(&book, &path), "{reader:?} {name}");
                let part = workbook_part(&path);
                // The first save of a file that IronCalc's reader opened writes it whole.
                let copied = matches!(reader, XlsxReader::Fast);
                assert_eq!(part.contains(OPTIONS), copied, "{reader:?} {part}");
                edit(&mut book);
                let asks = asks_every_way(&book, &path);
                assert_eq!(asks, asked, "{reader:?} {name} {formulas:?}");
                let part = workbook_part(&path);
                assert_eq!(part.contains(COPIED), copied, "{reader:?} {name}: {part}");
                book.undo().unwrap();
                assert!(!asks_every_way(&book, &path), "{reader:?} {name} undone");
            }
        }
    }
}

#[test]
fn what_is_left_of_several_sheets_when_one_remains_is_calculated_here() {
    for reader in READERS {
        for (formula, left) in [(SEVERAL, "10"), (("Over", "23"), "21")] {
            let dir = tempfile::tempdir().unwrap();
            let path = file_with(dir.path(), &[formula], OPTIONS);
            let mut book = open(&path, reader);
            book.delete_sheet(SheetId(0)).unwrap();
            assert_eq!(book.cell(SheetId(2), at("A1")).text, left, "{reader:?}");
            assert!(!asks_every_way(&book, &path), "{reader:?} {formula:?}");
        }
    }
}

// It shows an error here, and Excel would take that from the file.
#[test]
fn a_formula_over_several_sheets_typed_here_asks_while_a_cell_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    for _ in 0..2 {
        book.add_sheet().unwrap();
    }
    type_in(&mut book, SheetId(0), "B1", "5");
    assert!(!asks_every_way(&book, &path));
    type_in(&mut book, SheetId(0), "B1", "=SUM(Sheet1:Sheet3!A1)");
    assert!(asks_every_way(&book, &path));
    // A function that nobody knows keeps no value of a file, so it stops nothing.
    type_in(&mut book, SheetId(0), "B2", "=MYADDIN(1)");
    assert!(asks_every_way(&book, &path));
    type_in(&mut book, SheetId(0), "B1", "5");
    assert!(!asks_every_way(&book, &path));
}

#[test]
fn a_request_of_the_file_stays_as_it_was() {
    let own = r#"<calcPr fullCalcOnLoad="1" iterate="1"/>"#;
    for formulas in [&[SEVERAL][..], &[ADD_IN], &[("J1*2", "6")]] {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), formulas, own);
        let mut book = open(&path, XlsxReader::Fast);
        assert!(asks_every_way(&book, &path), "{formulas:?}");
        type_in(&mut book, SHEET2, "A1", "20");
        assert!(asks_every_way(&book, &path), "{formulas:?}");
        assert!(workbook_part(&path).contains(own), "{formulas:?}");
    }
}

#[test]
fn a_file_saved_here_goes_on_asking_when_it_is_opened_again() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), &[SEVERAL], OPTIONS);
        let mut book = open(&path, reader);
        type_in(&mut book, SHEET2, "A1", "20");
        assert!(asks_every_way(&book, &path));
        for name in ["book.xlsx", "recovery.xlsx", "recovery.zkr"] {
            let saved = dir.path().join(name);
            let mut again = open(&saved, reader);
            assert_eq!(again.cell(TOTAL, at("A1")).text, SEVERAL.1);
            let copy = dir.path().join("again.xlsx");
            save(&again, &copy, SaveTarget::Document);
            assert_eq!(workbook_part(&copy).matches("fullCalcOnLoad").count(), 1);
            type_in(&mut again, SHEET2, "A1", "30");
            save(&again, &copy, SaveTarget::Document);
            assert_eq!(workbook_part(&copy).matches("fullCalcOnLoad").count(), 1);
            assert!(asks(&copy), "{name}");
        }
    }
}

#[test]
fn a_workbook_that_left_memory_asks_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), &[SEVERAL], OPTIONS);
    let mut book = open(&path, XlsxReader::Fast);
    type_in(&mut book, SHEET2, "A1", "20");
    let dump = dir.path().join("dump.bin");
    let kept = book.hibernate(&dump).unwrap();
    drop(book);
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    assert!(asks_every_way(&woken, &path));
    woken.undo().unwrap();
    assert!(!asks_every_way(&woken, &path));
}

// The request is not worth a save that fails, or one that writes everything and loses what
// Zenkai does not model.
#[test]
fn a_file_whose_options_cannot_be_edited_is_copied_without_the_request() {
    let wrapped = r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Fallback><calcPr iterate="1"/></mc:Fallback></mc:AlternateContent>"#;
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), &[SEVERAL], wrapped);
    let mut book = open(&path, XlsxReader::Fast);
    for number in ["20", "30"] {
        type_in(&mut book, SHEET2, "A1", number);
        save(&book, &path, SaveTarget::Document);
        let part = workbook_part(&path);
        assert!(part.contains(wrapped) && part.contains(COPIED), "{part}");
        assert_eq!(
            open(&path, XlsxReader::Fast).input(SHEET2, at("A1")),
            number
        );
    }
}

// Excel opens the file with the old values of the table, and of all that reads them.
#[test]
fn a_data_table_asks_after_an_edit_of_any_sheet() {
    for reader in READERS {
        for sheet in [SHEET2, TOTAL] {
            for attributes in ["", r#" ca="1""#] {
                let dir = tempfile::tempdir().unwrap();
                let path = file_with(dir.path(), &[("J1*2", "6")], OPTIONS);
                add_data_table(&path, sheet, attributes);
                let mut book = open(&path, reader);
                let context = format!("{reader:?} {sheet:?} {attributes}");
                assert!(!asks_every_way(&book, &path), "{context}");
                type_in(&mut book, SHEET2, "A1", "20");
                assert_eq!(book.cell(sheet, at("B20")).text, "60", "{context}");
                assert_data_table(&book, sheet);
                assert!(asks_every_way(&book, &path), "{context}");
                for name in ["book.xlsx", "package.xlsx", "recovery.xlsx", "recovery.zkr"] {
                    assert_data_table(&open(&dir.path().join(name), reader), sheet);
                }
            }
        }
    }
}

#[test]
fn a_formula_that_reads_a_data_table_from_another_sheet_asks_too() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), &[("SUM(Sheet2!B21:B22)+J1", "33")], OPTIONS);
        add_data_table(&path, SHEET2, "");
        let mut book = open(&path, reader);
        type_in(&mut book, TOTAL, "J1", "4");
        assert_eq!(book.cell(TOTAL, at("A1")).text, "34", "{reader:?}");
        assert!(asks_every_way(&book, &path), "{reader:?}");
    }
}

#[test]
fn the_request_goes_with_the_edits_and_with_the_data_table() {
    let sheet = SheetId(2);
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), &[], OPTIONS);
    add_data_table(&path, sheet, "");
    let mut book = open(&path, XlsxReader::Fast);
    type_in(&mut book, TOTAL, "J1", "4");
    assert!(asks_every_way(&book, &path));
    book.undo().unwrap();
    assert!(!asks_every_way(&book, &path));
    book.redo().unwrap();
    assert!(asks_every_way(&book, &path));
    book.clear(sheet, Range::new(at("B21"), at("B22"))).unwrap();
    assert!(!asks_every_way(&book, &path));
    book.undo().unwrap();
    assert!(asks_every_way(&book, &path));
    book.duplicate_sheet(sheet).unwrap();
    book.delete_sheet(sheet).unwrap();
    assert!(asks_every_way(&book, &path));
    book.delete_sheet(sheet).unwrap();
    assert!(!asks_every_way(&book, &path));
}

#[test]
fn a_data_table_changes_no_other_option_of_the_calculation() {
    for reader in READERS {
        for mode in ["manual", "autoNoTable"] {
            for own in ["", r#" fullCalcOnLoad="1""#] {
                let mode = format!(r#"calcMode="{mode}""#);
                let dir = tempfile::tempdir().unwrap();
                let path = file_with(dir.path(), &[], &format!("<calcPr {mode}{own}/>"));
                add_data_table(&path, TOTAL, "");
                let mut book = open(&path, reader);
                assert_eq!(asks_every_way(&book, &path), !own.is_empty(), "{mode}");
                type_in(&mut book, SHEET2, "A1", "20");
                assert!(asks_every_way(&book, &path), "{mode}{own}");
                let asking = format!(r#"<calcPr {mode} {ASKS}/>"#);
                for name in ["book.xlsx", "package.xlsx", "recovery.xlsx", "recovery.zkr"] {
                    let part = workbook_part(&dir.path().join(name));
                    assert!(part.contains(&asking), "{reader:?} {name}: {part}");
                }
            }
        }
    }
}

// Deliberate: F9 brings the values of a table, and nothing a value that became #NAME?.
#[test]
fn a_kept_value_that_excel_would_lose_goes_before_a_data_table() {
    for reader in READERS {
        for kept in [ADD_IN, OVER_PIVOT, ("TABLE(1,2)", "5")] {
            for sheet in [SHEET2, TOTAL] {
                let dir = tempfile::tempdir().unwrap();
                let path = file_with(dir.path(), &[kept], OPTIONS);
                add_data_table(&path, sheet, "");
                let mut book = open(&path, reader);
                type_in(&mut book, SHEET2, "A1", "20");
                assert!(!asks_every_way(&book, &path), "{reader:?} {kept:?}");
                let again = open(&path, reader);
                assert_eq!(again.cell(TOTAL, at("A1")).text, kept.1);
                assert_data_table(&again, sheet);
            }
        }
    }
}

#[test]
fn a_name_called_as_the_function_of_a_data_table_changes_nothing() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), &[], OPTIONS);
        add_data_table(&path, SHEET2, "");
        edit_part(&path, WORKBOOK_PART, &[], |part| {
            let name = r#"<definedName name="TABLE">_xlfn.LAMBDA(_xlpm.a,_xlpm.b,_xlpm.a+_xlpm.b)</definedName>"#;
            part.replace("</definedNames>", &format!("{name}</definedNames>"))
        });
        let mut book = open(&path, reader);
        type_in(&mut book, TOTAL, "J1", "4");
        assert_data_table(&book, SHEET2);
        assert!(asks_every_way(&book, &path), "{reader:?}");
    }
}

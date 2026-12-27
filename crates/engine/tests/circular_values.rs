// Spec: as Excel, the cells of a circular reference show and save the last value the file held,
// and what reads them calculates with it, until an edit changes something the circle reads.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;

use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, RowIdx, SheetId};

const INDEX: SheetId = SheetId(0);
const DATA: SheetId = SheetId(1);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

const TOTAL: &str = r#"<c r="A5"><f>SUM(Data!H:H)</f><v>0</v></c>"#;
const AMOUNT: &str = r#"<c r="H5"><f>D5*E5+N(Index!A5)</f><v>1203460.76</v></c>"#;

// The circle is Index!A5 and Data!H5; Index!B5 and Data!C6 only read it.
const SHOWN: [(SheetId, &str, &str); 5] = [
    (INDEX, "A5", "0"),
    (INDEX, "B5", "2406921.52"),
    (DATA, "H5", "1203460.76"),
    (DATA, "C6", "1"),
    (DATA, "C2", "40"),
];
const CIRCULAR: [(SheetId, &str, &str); 5] = [
    (INDEX, "A5", "#CIRC!"),
    (INDEX, "B5", "#CIRC!"),
    (DATA, "H5", "#CIRC!"),
    (DATA, "C6", "#CIRC!"),
    (DATA, "C2", "40"),
];

fn write_file(path: &Path, total: &str, amount: &str, calculation: &str) {
    let relationships = |list: &str| {
        format!(r#"<Relationships xmlns="{PACKAGE}/relationships">{list}</Relationships>"#)
    };
    let relationship = |id: u8, kind: &str, target: &str| {
        format!(r#"<Relationship Id="rId{id}" Type="{RELATIONSHIPS}/{kind}" Target="{target}"/>"#)
    };
    let sheet = |rows: &str| {
        format!(r#"<worksheet xmlns="{MAIN}"><sheetData>{rows}</sheetData></worksheet>"#)
    };
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                r#"<Types xmlns="{PACKAGE}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#
            ),
        ),
        (
            "_rels/.rels",
            relationships(&relationship(1, "officeDocument", "xl/workbook.xml")),
        ),
        (
            "xl/styles.xml",
            format!(
                r#"<styleSheet xmlns="{MAIN}"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="{MAIN}" xmlns:r="{RELATIONSHIPS}"><sheets><sheet name="Index" sheetId="1" r:id="rId1"/><sheet name="Data" sheetId="2" r:id="rId2"/></sheets>{calculation}</workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            relationships(
                &[
                    relationship(1, "worksheet", "worksheets/sheet1.xml"),
                    relationship(2, "worksheet", "worksheets/sheet2.xml"),
                ]
                .concat(),
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            sheet(&format!(
                r#"<row r="5">{total}<c r="B5"><f>Data!H5*2</f><v>2406921.52</v></c></row>"#
            )),
        ),
        (
            "xl/worksheets/sheet2.xml",
            sheet(&format!(
                r#"<row r="1"><c r="C1"><v>4</v></c></row><row r="2"><c r="C2"><f>C1*10</f><v>40</v></c></row><row r="5"><c r="D5"><v>1203460.76</v></c><c r="E5"><v>1</v></c>{amount}</row><row r="6"><c r="C6"><f>Index!A5+1</f><v>1</v></c></row><row r="40"><c r="A40"><v>40</v></c></row><row r="80"><c r="A80"><v>80</v></c></row>"#
            )),
        ),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in parts {
        zip.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    std::fs::write(path, zip.finish().unwrap().into_inner()).unwrap();
}

fn part(path: &Path, name: &str) -> String {
    let file = std::fs::File::open(path).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut xml = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

// The `<v>` a file holds for a cell of a sheet.
fn saved_value(path: &Path, sheet: SheetId, cell: &str) -> String {
    let xml = part(path, &format!("xl/worksheets/sheet{}.xml", sheet.0 + 1));
    let (_, after) = xml.split_once(&format!(r#"<c r="{cell}""#)).unwrap();
    let (cell, _) = after.split_once("</c>").unwrap();
    let (_, value) = cell.split_once("<v>").unwrap();
    value.split_once("</v>").unwrap().0.to_string()
}

fn asks_for_a_calculation(path: &Path) -> bool {
    part(path, "xl/workbook.xml").contains("fullCalcOnLoad")
}

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    opened.workbook
}

fn save(book: &Workbook, path: &Path, target: SaveTarget) {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
}

#[track_caller]
fn assert_shown(book: &Workbook, cells: &[(SheetId, &str, &str)]) {
    for (sheet, cell, text) in cells {
        assert_eq!(book.cell(*sheet, at(cell)).text, *text, "{sheet:?} {cell}");
    }
}

#[track_caller]
fn assert_all_kept(path: &Path, reader: XlsxReader) {
    for (sheet, cell, value) in SHOWN {
        assert_eq!(saved_value(path, sheet, cell), value, "{sheet:?} {cell}");
    }
    assert!(!asks_for_a_calculation(path));
    assert_shown(&open(path, reader), &SHOWN);
}

// A change in each block of rows makes the save write the sheet whole, not copy its rows.
fn edit_every_block(book: &mut Workbook) {
    for cell in ["B9", "C40", "C80"] {
        book.set_input(DATA, at(cell), "5").unwrap();
    }
}

fn with_each_reader(test: impl Fn(&Path, Workbook, XlsxReader)) {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("circle.xlsx");
        write_file(&path, TOTAL, AMOUNT, "");
        let book = open(&path, reader);
        assert_shown(&book, &SHOWN);
        test(&path, book, reader);
    }
}

#[test]
fn a_save_without_edits_keeps_the_values_of_the_circle() {
    with_each_reader(|path, book, reader| {
        let recovery = path.with_file_name("recovery.xlsx");
        save(&book, &recovery, SaveTarget::Copy);
        assert_all_kept(&recovery, reader);

        let package = path.with_file_name("package.xlsx");
        std::fs::write(&package, book.to_xlsx().unwrap()).unwrap();
        assert_all_kept(&package, reader);

        save(&book, path, SaveTarget::Document);
        assert_all_kept(path, reader);
    });
}

#[test]
fn a_file_that_calculates_circles_by_iteration_keeps_their_values() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("iterated.xlsx");
        let iterated = r#"<calcPr calcId="191029" iterate="1" iterateCount="50"/>"#;
        write_file(&path, TOTAL, AMOUNT, iterated);
        let mut book = open(&path, reader);
        assert_shown(&book, &SHOWN);
        edit_every_block(&mut book);
        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);
    }
}

#[test]
fn edits_the_circle_does_not_read_keep_its_values() {
    with_each_reader(|path, mut book, reader| {
        book.set_input(DATA, at("C1"), "4").unwrap();
        book.set_input(DATA, at("B7"), "=H5+A5").unwrap();
        assert_shown(&book, &SHOWN);
        assert_shown(&book, &[(DATA, "B7", "1203460.76")]);
        save(&book, path, SaveTarget::Document);
        assert_all_kept(path, reader);

        edit_every_block(&mut book);
        assert_shown(&book, &SHOWN);
        save(&book, path, SaveTarget::Document);
        assert_all_kept(path, reader);

        let recovery = path.with_file_name("recovery.xlsx");
        book.set_input(DATA, at("B9"), "6").unwrap();
        save(&book, &recovery, SaveTarget::Copy);
        assert_all_kept(&recovery, reader);
    });
}

#[test]
fn an_edit_the_circle_reads_ends_its_values_and_undo_gives_them_back() {
    with_each_reader(|path, mut book, reader| {
        // One read by a cell of the circle, and one that lands in the range it adds up.
        for cell in ["D5", "H9"] {
            book.set_input(DATA, at(cell), "2").unwrap();
            assert_shown(&book, &CIRCULAR);
            book.undo().unwrap();
            assert_shown(&book, &SHOWN);
            book.redo().unwrap();
            assert_shown(&book, &CIRCULAR);
            book.undo().unwrap();
        }
        edit_every_block(&mut book);
        save(&book, path, SaveTarget::Document);
        assert_all_kept(path, reader);

        book.set_input(DATA, at("D5"), "2").unwrap();
        save(&book, path, SaveTarget::Document);
        assert_eq!(saved_value(path, DATA, "H5"), "0");
        assert_eq!(saved_value(path, INDEX, "A5"), "0");
        assert!(asks_for_a_calculation(path));
        assert_shown(&open(path, reader), &CIRCULAR);

        book.undo().unwrap();
        save(&book, path, SaveTarget::Document);
        assert_all_kept(path, reader);
    });
}

#[test]
fn a_circle_that_is_broken_calculates() {
    with_each_reader(|_, mut book, _| {
        book.set_input(INDEX, at("A5"), "3").unwrap();
        let broken = [
            (INDEX, "A5", "3"),
            (INDEX, "B5", "2406927.52"),
            (DATA, "H5", "1203463.76"),
            (DATA, "C6", "4"),
        ];
        assert_shown(&book, &broken);
        book.undo().unwrap();
        assert_shown(&book, &SHOWN);

        book.set_input(DATA, at("H5"), "=D5*E5").unwrap();
        assert_shown(
            &book,
            &[(INDEX, "A5", "1203460.76"), (DATA, "C6", "1203461.76")],
        );
        book.undo().unwrap();
        assert_shown(&book, &SHOWN);
    });
}

#[test]
fn a_row_inserted_above_moves_the_circle_with_its_values() {
    with_each_reader(|path, mut book, reader| {
        book.insert_rows(DATA, RowIdx::clamped(0), 1).unwrap();
        book.insert_rows(INDEX, RowIdx::clamped(2), 2).unwrap();
        let moved = [
            (INDEX, "A7", "0"),
            (INDEX, "B7", "2406921.52"),
            (DATA, "H6", "1203460.76"),
            (DATA, "C7", "1"),
            (DATA, "C3", "40"),
        ];
        assert_shown(&book, &moved);
        assert_eq!(book.input(DATA, at("H6")), "=D6*E6+N(Index!A7)");
        save(&book, path, SaveTarget::Document);
        assert_eq!(saved_value(path, DATA, "H6"), "1203460.76");
        assert_eq!(saved_value(path, INDEX, "A7"), "0");
        assert_shown(&open(path, reader), &moved);

        // Where the cells are now, what they read still counts.
        book.set_input(DATA, at("D6"), "2").unwrap();
        assert_shown(&book, &[(DATA, "H6", "#CIRC!"), (INDEX, "A7", "#CIRC!")]);
        for _ in 0..3 {
            book.undo().unwrap();
        }
        assert_shown(&book, &SHOWN);
        book.set_input(DATA, at("D5"), "2").unwrap();
        assert_shown(&book, &CIRCULAR);
    });
}

#[test]
fn deleting_a_row_the_circle_adds_up_ends_its_values_until_undone() {
    with_each_reader(|_, mut book, _| {
        book.delete_rows(DATA, RowIdx::clamped(8), 1).unwrap();
        assert_shown(&book, &CIRCULAR);
        book.undo().unwrap();
        assert_shown(&book, &SHOWN);

        // The row of the circle itself.
        book.delete_rows(DATA, RowIdx::clamped(4), 1).unwrap();
        assert_shown(&book, &[(INDEX, "A5", "0"), (INDEX, "B5", "#REF!")]);
        book.undo().unwrap();
        assert_shown(&book, &SHOWN);
    });
}

#[test]
fn sheets_added_renamed_and_moved_keep_the_values_of_the_circle() {
    with_each_reader(|path, mut book, reader| {
        book.rename_sheet(DATA, "Datos").unwrap();
        assert_shown(&book, &SHOWN);
        book.add_sheet().unwrap();
        assert_shown(&book, &SHOWN);
        save(&book, path, SaveTarget::Document);
        assert_all_kept(path, reader);

        book.move_sheet(DATA, 0).unwrap();
        let swapped = SHOWN.map(|(sheet, cell, text)| (SheetId(1 - sheet.0), cell, text));
        assert_shown(&book, &swapped);
        book.set_input(SheetId(0), at("D5"), "2").unwrap();
        assert_shown(
            &book,
            &[(SheetId(0), "H5", "#CIRC!"), (SheetId(1), "A5", "#CIRC!")],
        );
        for _ in 0..4 {
            book.undo().unwrap();
        }
        assert_shown(&book, &SHOWN);
    });
}

#[test]
fn each_save_of_a_sheet_renamed_added_or_moved_keeps_the_values_of_the_circle() {
    with_each_reader(|path, mut book, reader| {
        book.rename_sheet(DATA, "Datos").unwrap();
        save(&book, path, SaveTarget::Document);
        assert_all_kept(path, reader);
        book.add_sheet().unwrap();
        save(&book, path, SaveTarget::Document);
        assert_all_kept(path, reader);
        book.move_sheet(DATA, 0).unwrap();
        save(&book, path, SaveTarget::Document);
        // Each sheet stays in its part, and only their order changes.
        for (sheet, cell, value) in SHOWN {
            assert_eq!(saved_value(path, sheet, cell), value, "{sheet:?} {cell}");
        }
        let swapped = SHOWN.map(|(sheet, cell, text)| (SheetId(1 - sheet.0), cell, text));
        assert_shown(&open(path, reader), &swapped);
    });
}

#[test]
fn deleting_the_sheet_of_the_circle_and_undoing_it_gives_its_values_back() {
    with_each_reader(|path, mut book, reader| {
        book.delete_sheet(DATA).unwrap();
        assert_shown(&book, &[(INDEX, "A5", "#REF!"), (INDEX, "B5", "#REF!")]);
        book.undo().unwrap();
        assert_shown(&book, &SHOWN);
        save(&book, path, SaveTarget::Document);
        assert_all_kept(path, reader);
        book.redo().unwrap();
        assert_shown(&book, &[(INDEX, "A5", "#REF!")]);
    });
}

#[test]
fn a_workbook_that_hibernates_keeps_the_values_of_its_circles() {
    with_each_reader(|path, mut book, reader| {
        let dump = path.with_file_name("dump");
        let kept = book.hibernate(&dump).unwrap();
        let woken = Workbook::wake(&dump, &kept).unwrap();
        assert_shown(&woken, &SHOWN);

        // Asleep with the values only in the history, which then ends them again.
        book.set_input(DATA, at("D5"), "2").unwrap();
        let kept = book.hibernate(&dump).unwrap();
        let mut woken = Workbook::wake(&dump, &kept).unwrap();
        assert_shown(&woken, &CIRCULAR);
        woken.undo().unwrap();
        assert_shown(&woken, &SHOWN);
        woken.set_input(DATA, at("E5"), "2").unwrap();
        assert_shown(&woken, &CIRCULAR);
        woken.undo().unwrap();
        save(&woken, path, SaveTarget::Document);
        assert_all_kept(path, reader);
    });
}

// I5 only reads the circle: the range ends before it.
#[test]
fn a_circle_through_a_range_to_index_on_another_sheet_keeps_its_values() {
    let total = r#"<c r="A5"><f>SUM(Data!H5:INDEX(Data!H5:I5,1))</f><v>0</v></c>"#;
    let amount = format!(r#"{AMOUNT}<c r="I5" t="e"><f>H5+"x"</f><v>#VALUE!</v></c>"#);
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.xlsx");
        write_file(&path, total, &amount, "");
        let mut book = open(&path, reader);
        assert_shown(&book, &SHOWN);
        assert_shown(&book, &[(DATA, "I5", "#VALUE!")]);
        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);
        edit_every_block(&mut book);
        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);
    }
}

// Kept in part, the cells of a circle would not go with each other.
#[test]
fn a_circle_whose_values_the_file_does_not_hold_is_circular() {
    let without = r#"<c r="A5"><f>SUM(Data!H:H)</f></c>"#;
    let replaced = r#"<c r="A5" t="e"><f>SUM(Data!H:H)</f><v>#VALUE!</v></c>"#;
    let of_zenkai = r#"<c r="A5" t="e"><f>SUM(Data!H:H)</f><v>#CIRC!</v></c>"#;
    for reader in READERS {
        for total in [without, replaced, of_zenkai] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("partial.xlsx");
            write_file(&path, total, AMOUNT, "");
            assert_shown(&open(&path, reader), &CIRCULAR);
        }
        // One Excel does leave in a circle.
        let divided = r#"<c r="A5" t="e"><f>SUM(Data!H:H)</f><v>#DIV/0!</v></c>"#;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("divided.xlsx");
        write_file(&path, divided, AMOUNT, "");
        let book = open(&path, reader);
        assert_shown(
            &book,
            &[(INDEX, "A5", "#DIV/0!"), (DATA, "H5", "1203460.76")],
        );
    }
}

// Spec: as Excel with its links not updated, a cell that reads another workbook shows and
// saves the last value the file held, and the cells that read it calculate with that value.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;

use zenkai_engine::{
    Engine, HeaderRow, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

// The links, with the values Excel cached: without quotes, with them beside a cell of this
// workbook, through names, two that are errors in the other workbook, and through a name over
// another name and one local to the sheet.
const LINKS: [&str; 8] = [
    r#"<c r="A1"><f>[1]Sheet1!A1</f><v>1.5</v></c>"#,
    r#"<c r="A3"><f>&apos;[1]My Sheet&apos;!A1*2+C1</f><v>7</v></c>"#,
    r#"<c r="A4"><f>SUM(Prices)</f><v>3</v></c>"#,
    r#"<c r="A5"><f>Rate</f><v>0.5</v></c>"#,
    r#"<c r="A6" t="e"><f>&apos;[1]My Sheet&apos;!B9</f><v>#N/A</v></c>"#,
    r#"<c r="A7" t="e"><f>[1]Sheet1!C9</f><v>#REF!</v></c>"#,
    r#"<c r="A8"><f>Twice</f><v>1</v></c>"#,
    r#"<c r="A9"><f>Local</f><v>6</v></c>"#,
];
const READS_LINK: &str = r#"<c r="A2"><f>A1*1260</f><v>1890</v></c>"#;
const SUM_OF_LINKS: &str = r#"<c r="B1"><f>SUM(A1:A5)</f><v>1902</v></c>"#;

const SHOWN: [(&str, &str); 10] = [
    ("A1", "1.5"),
    ("A2", "1890"),
    ("A3", "7"),
    ("A4", "3"),
    ("A5", "0.5"),
    ("A6", "#N/A"),
    ("A7", "#REF!"),
    ("A8", "1"),
    ("A9", "6"),
    ("B1", "1902"),
];

fn sheet_xml() -> String {
    let [a1, a3, a4, a5, a6, a7, a8, a9] = LINKS;
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="{MAIN}"><dimension ref="A1:C80"/><sheetData><row r="1">{a1}{SUM_OF_LINKS}<c r="C1"><v>4</v></c></row><row r="2">{READS_LINK}<c r="C2"><f>C1*10</f><v>40</v></c></row><row r="3">{a3}</row><row r="4">{a4}</row><row r="5">{a5}</row><row r="6">{a6}</row><row r="7">{a7}</row><row r="8">{a8}</row><row r="9">{a9}</row><row r="40"><c r="A40"><v>40</v></c></row><row r="80"><c r="A80"><v>80</v></c></row></sheetData></worksheet>"#
    )
}

fn write_linked_file(path: &Path) {
    write_file(path, sheet_xml());
}

fn write_file(path: &Path, sheet: String) {
    let relationships = |list: &str| {
        format!(r#"<Relationships xmlns="{PACKAGE}/relationships">{list}</Relationships>"#)
    };
    let relationship = |id: u8, kind: &str, target: &str| {
        format!(r#"<Relationship Id="rId{id}" Type="{RELATIONSHIPS}/{kind}" Target="{target}"/>"#)
    };
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                r#"<Types xmlns="{PACKAGE}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/externalLinks/externalLink1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml"/></Types>"#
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
                r#"<workbook xmlns="{MAIN}" xmlns:r="{RELATIONSHIPS}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets><externalReferences><externalReference r:id="rId2"/></externalReferences><definedNames><definedName name="Prices">'[1]My Sheet'!$A$1:$A$3</definedName><definedName name="Rate">[1]Sheet1!$B$1</definedName><definedName name="Twice">Rate*2</definedName><definedName name="Local" localSheetId="0">'[1]My Sheet'!$C$1</definedName></definedNames></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            relationships(
                &[
                    relationship(1, "worksheet", "worksheets/sheet1.xml"),
                    relationship(2, "externalLink", "externalLinks/externalLink1.xml"),
                ]
                .concat(),
            ),
        ),
        (
            "xl/externalLinks/externalLink1.xml",
            format!(
                r#"<externalLink xmlns="{MAIN}"><externalBook xmlns:r="{RELATIONSHIPS}" r:id="rId1"><sheetNames><sheetName val="Sheet1"/><sheetName val="My Sheet"/></sheetNames></externalBook></externalLink>"#
            ),
        ),
        (
            "xl/externalLinks/_rels/externalLink1.xml.rels",
            relationships(&format!(
                r#"<Relationship Id="rId1" Type="{RELATIONSHIPS}/externalLinkPath" Target="other.xlsx" TargetMode="External"/>"#
            )),
        ),
        ("xl/worksheets/sheet1.xml", sheet),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in parts {
        zip.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    std::fs::write(path, zip.finish().unwrap().into_inner()).unwrap();
}

fn saved_sheet(path: &Path) -> String {
    let file = std::fs::File::open(path).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut part = archive.by_name("xl/worksheets/sheet1.xml").unwrap();
    let mut xml = String::new();
    part.read_to_string(&mut xml).unwrap();
    xml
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

fn assert_shown(book: &Workbook, cells: &[(&str, &str)]) {
    for (cell, text) in cells {
        assert_eq!(book.cell(SHEET, at(cell)).text, *text, "{cell}");
    }
}

fn assert_saved(path: &Path, cells: &[&str]) {
    let saved = saved_sheet(path);
    for cell in cells {
        assert!(saved.contains(cell), "{cell} in {saved}");
    }
}

fn assert_all_kept(path: &Path, reader: XlsxReader) {
    assert_saved(path, &LINKS);
    assert_saved(path, &[READS_LINK, SUM_OF_LINKS]);
    assert_shown(&open(path, reader), &SHOWN);
}

// A change in each block of rows makes the save write the sheet whole, not copy its rows.
fn edit_every_block(book: &mut Workbook) {
    for cell in ["C9", "C40", "C80"] {
        book.set_input(SHEET, at(cell), "5").unwrap();
    }
}

#[test]
fn a_save_without_edits_keeps_the_values_of_the_links() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linked.xlsx");
        write_linked_file(&path);
        let book = open(&path, reader);
        assert_shown(&book, &SHOWN);

        let recovery = dir.path().join("recovery.xlsx");
        save(&book, &recovery, SaveTarget::Copy);
        assert_all_kept(&recovery, reader);

        let package = dir.path().join("package.xlsx");
        std::fs::write(&package, book.to_xlsx().unwrap()).unwrap();
        assert_all_kept(&package, reader);

        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);
        if reader == XlsxReader::Fast {
            assert_eq!(saved_sheet(&path), sheet_xml());
        }
    }
}

#[test]
fn edits_beside_a_link_and_of_a_cell_it_reads_keep_its_value() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linked.xlsx");
        write_linked_file(&path);

        let mut book = open(&path, reader);
        book.set_input(SHEET, at("C3"), "7").unwrap();
        assert_shown(&book, &SHOWN);
        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);

        // A3 reads C1 too: it is not calculated without the link, while C2 is.
        book.set_input(SHEET, at("C1"), "100").unwrap();
        assert_shown(&book, &SHOWN);
        assert_shown(&book, &[("C2", "1000")]);
        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);

        edit_every_block(&mut book);
        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);

        book.add_sheet().unwrap();
        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);
    }
}

// The other workbook has a sheet with the name this one loses, which stays in the links.
#[test]
fn a_sheet_renamed_added_or_moved_keeps_the_values_of_the_links() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linked.xlsx");
        write_linked_file(&path);
        let mut book = open(&path, reader);

        book.rename_sheet(SHEET, "Sales").unwrap();
        assert_shown(&book, &SHOWN);
        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);

        book.add_sheet().unwrap();
        assert_shown(&book, &SHOWN);
        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);

        book.move_sheet(SHEET, 1).unwrap();
        save(&book, &path, SaveTarget::Document);
        // The sheet stays in its part, second in the workbook.
        assert_saved(&path, &LINKS);
        assert_saved(&path, &[READS_LINK, SUM_OF_LINKS]);
        let reopened = open(&path, reader);
        assert_eq!(reopened.sheets()[1].name, "Sales");
        for (cell, text) in SHOWN {
            let shown = reopened.cell(SheetId(1), at(cell)).text;
            assert_eq!(shown, text, "{reader:?} {cell}");
        }
    }
}

#[test]
fn replacing_a_link_calculates_what_reads_it_and_undo_gives_its_value_back() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linked.xlsx");
        write_linked_file(&path);
        let mut book = open(&path, reader);

        let replaced = [("A1", "2"), ("A2", "2520"), ("B1", "2532.5")];
        book.set_input(SHEET, at("A1"), "2").unwrap();
        assert_shown(&book, &replaced);
        book.undo().unwrap();
        assert_shown(&book, &SHOWN);
        book.redo().unwrap();
        assert_shown(&book, &replaced);
        book.undo().unwrap();

        edit_every_block(&mut book);
        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);
    }
}

#[test]
fn a_row_inserted_above_moves_the_links_with_their_values() {
    let moved = SHOWN.map(|(cell, text)| {
        let row: u32 = cell[1..].parse().unwrap();
        (format!("{}{}", &cell[..1], row + 1), text)
    });
    let moved: Vec<(&str, &str)> = moved
        .iter()
        .map(|(cell, text)| (cell.as_str(), *text))
        .collect();
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linked.xlsx");
        write_linked_file(&path);
        let mut book = open(&path, reader);

        book.insert_rows(SHEET, RowIdx::clamped(0), 1).unwrap();
        assert_shown(&book, &moved);
        // The cells of the other workbook stay where they are; C1 of this one moved.
        assert_eq!(book.input(SHEET, at("A2")), "=[1]Sheet1!A1");
        assert_eq!(book.input(SHEET, at("A4")), "='[1]My Sheet'!A1*2+C2");
        save(&book, &path, SaveTarget::Document);
        assert_saved(
            &path,
            &[
                r#"<c r="A2"><f>[1]Sheet1!A1</f><v>1.5</v></c>"#,
                r#"<c r="A3"><f>A2*1260</f><v>1890</v></c>"#,
                r#"<c r="A4"><f>&apos;[1]My Sheet&apos;!A1*2+C2</f><v>7</v></c>"#,
                r#"<c r="A5"><f>SUM(Prices)</f><v>3</v></c>"#,
                r#"<c r="A8" t="e"><f>[1]Sheet1!C9</f><v>#REF!</v></c>"#,
            ],
        );
        assert_shown(&open(&path, reader), &moved);

        book.undo().unwrap();
        assert_shown(&book, &SHOWN);
        assert_eq!(book.input(SHEET, at("A3")), "='[1]My Sheet'!A1*2+C1");
    }
}

#[test]
fn a_formula_without_quotes_moves_its_own_cells_with_an_inserted_row() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linked.xlsx");
        write_linked_file(&path);
        let mut book = open(&path, reader);
        book.set_input(SHEET, at("D1"), "=[1]Sheet1!A1*2+C1")
            .unwrap();
        book.insert_rows(SHEET, RowIdx::clamped(0), 1).unwrap();
        assert_eq!(book.input(SHEET, at("D2")), "=[1]Sheet1!A1*2+C2");
    }
}

#[test]
fn a_workbook_that_hibernates_keeps_the_values_of_its_links() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linked.xlsx");
        write_linked_file(&path);
        let mut book = open(&path, reader);
        book.set_input(SHEET, at("A1"), "2").unwrap();

        let dump = dir.path().join("dump");
        let kept = book.hibernate(&dump).unwrap();
        let mut book = Workbook::wake(&dump, &kept).unwrap();
        book.undo().unwrap();
        assert_shown(&book, &SHOWN);
        book.set_input(SHEET, at("C1"), "100").unwrap();
        assert_shown(&book, &SHOWN);
        save(&book, &path, SaveTarget::Document);
        assert_all_kept(&path, reader);
    }
}

// The links row `linked` had, on row `row`, and a formula that reads one of them.
fn links_of(linked: u32, row: u32) -> [(&'static str, String, u32); 5] {
    let number = linked - 1;
    [
        ("B", format!("[1]Sheet1!B{linked}"), number * 10),
        ("C", format!("'[1]My Sheet'!A{linked}"), number * 10 + 1),
        (
            "D",
            format!("'[1]My Sheet'!A{linked}*2+A{row}"),
            number * 100,
        ),
        (
            "E",
            format!("SUM([1]Sheet1!A{linked}:B$9)"),
            number * 10 + 2,
        ),
        ("F", format!("B{row}*2"), number * 20),
    ]
}

fn stored_cell(column: &str, row: u32, formula: &str, value: u32) -> String {
    let formula = formula.replace('\'', "&apos;");
    format!(r#"<c r="{column}{row}"><f>{formula}</f><v>{value}</v></c>"#)
}

fn rows_of_links(keys: [u32; 3]) -> String {
    let rows: String = (2..)
        .zip(keys)
        .map(|(row, key)| {
            let cells: String = links_of(row, row)
                .iter()
                .map(|(column, formula, value)| stored_cell(column, row, formula, *value))
                .collect();
            format!(r#"<row r="{row}"><c r="A{row}"><v>{key}</v></c>{cells}</row>"#)
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="{MAIN}"><dimension ref="A2:F4"/><sheetData>{rows}</sheetData></worksheet>"#
    )
}

fn assert_links_at(book: &Workbook, rows: &[(u32, u32)]) {
    for (linked, row) in rows {
        for (column, formula, value) in links_of(*linked, *row) {
            let cell = format!("{column}{row}");
            assert_eq!(book.input(SHEET, at(&cell)), format!("={formula}"));
            assert_shown(book, &[(cell.as_str(), value.to_string().as_str())]);
        }
    }
}

// Each pair of `moved` is the row a link had in the file and the one `command` takes it to.
fn assert_rows_move_with_their_links(
    keys: [u32; 3],
    command: impl Fn(&mut Workbook),
    moved: &[(u32, u32)],
) {
    let unmoved = [(2, 2), (3, 3), (4, 4)];
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rows.xlsx");
        write_file(&path, rows_of_links(keys));
        let mut book = open(&path, reader);
        assert_links_at(&book, &unmoved);

        command(&mut book);
        assert_links_at(&book, moved);
        book.undo().unwrap();
        assert_links_at(&book, &unmoved);
        book.redo().unwrap();
        assert_links_at(&book, moved);

        save(&book, &path, SaveTarget::Document);
        for (linked, row) in moved {
            for (column, formula, value) in &links_of(*linked, *row)[..4] {
                let stored = stored_cell(column, *row, formula, *value);
                assert_saved(&path, &[stored.as_str()]);
            }
        }
        assert_links_at(&open(&path, reader), moved);

        book.undo().unwrap();
        save(&book, &path, SaveTarget::Document);
        assert_links_at(&open(&path, reader), &unmoved);
    }
}

#[test]
fn a_sort_moves_the_links_with_their_values() {
    let range = Range::new(at("A2"), at("F4"));
    assert_rows_move_with_their_links(
        [3, 2, 1],
        |book| {
            book.sort(SHEET, range, ColIdx::clamped(0), false).unwrap();
        },
        &[(4, 2), (3, 3), (2, 4)],
    );
}

#[test]
fn removing_duplicates_moves_the_links_with_their_values() {
    let range = Range::new(at("A2"), at("F4"));
    assert_rows_move_with_their_links(
        [1, 1, 2],
        |book| {
            book.remove_duplicate_rows(SHEET, range, HeaderRow::Absent, &[ColIdx::clamped(0)])
                .unwrap();
        },
        &[(2, 2), (4, 3)],
    );
}

// A copy is a new formula: it reads the cells beside those of the original, and has no value.
#[test]
fn a_filled_link_is_a_new_formula_without_a_value() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rows.xlsx");
        write_file(&path, rows_of_links([1, 2, 3]));
        let mut book = open(&path, reader);
        let copied = book.copy(SHEET, Range::new(at("B4"), at("B4"))).unwrap();
        book.paste(SHEET, at("B5"), &copied, false).unwrap();
        assert_eq!(book.input(SHEET, at("B5")), "=[1]Sheet1!B5");
        assert_shown(&book, &[("B4", "30"), ("B5", "#REF!")]);

        let cut = book.copy(SHEET, Range::new(at("B4"), at("B4"))).unwrap();
        book.paste(SHEET, at("B9"), &cut, true).unwrap();
        assert_eq!(book.input(SHEET, at("B9")), "=[1]Sheet1!B4");
        assert_shown(&book, &[("B9", "30")]);
    }
}

// A value saved for a typed link would be kept on the next open as if Excel had computed it.
#[test]
fn a_typed_link_is_saved_without_a_value() {
    let typed = [
        ("D1", "=[1]Sheet1!B2", "#REF!"),
        ("D2", "='[1]My Sheet'!B2+C1", "#REF!"),
        ("D3", "=Rate*2", "#REF!"),
        ("D4", "=Twice+1", "#REF!"),
        ("D5", "=Local", "#REF!"),
        ("D6", "=IFERROR([1]Sheet1!B2,0)", "0"),
    ];
    let shown = typed.map(|(cell, _, text)| (cell, text));
    // A typed formula whose name is not seen to be one cell is stored as a dynamic array.
    let without_value = [
        r#"<c r="D1"><f>[1]Sheet1!B2</f></c>"#,
        r#"<c r="D2"><f>&apos;[1]My Sheet&apos;!B2+C1</f></c>"#,
        r#"<c r="D3" cm="1"><f t="array" ref="D3:D3">Rate*2</f></c>"#,
        r#"<c r="D4" cm="1"><f t="array" ref="D4:D4">Twice+1</f></c>"#,
        r#"<c r="D5"><f>Local</f></c>"#,
        r#"<c r="D6"><f>IFERROR([1]Sheet1!B2,0)</f></c>"#,
    ];
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("linked.xlsx");
        write_linked_file(&path);
        let mut book = open(&path, reader);
        for (cell, formula, _) in typed {
            book.set_input(SHEET, at(cell), formula).unwrap();
        }
        assert_shown(&book, &shown);
        save(&book, &path, SaveTarget::Document);
        assert_saved(&path, &without_value);
        assert_all_kept(&path, reader);

        let mut book = open(&path, reader);
        assert_shown(&book, &shown);
        edit_every_block(&mut book);
        save(&book, &path, SaveTarget::Document);
        assert_saved(&path, &without_value);
        assert_all_kept(&path, reader);
    }
}

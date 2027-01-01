// Spec: a save that writes every part of the file writes its tables too, and tells of each one
// it leaves out (#1186).
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Formula, Note, Table, TableColumn, TableFunction, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, Range, RowIdx, SheetId};

type Edit<'a> = &'a dyn Fn(&str) -> String;
// The sheet, the name and the range of a table.
type Link = (usize, &'static str, &'static str);

const DATA: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);
const FIRST: &str = "xl/tables/table1.xml";
const SECOND: &str = "xl/tables/table2.xml";

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn row(index: u32) -> RowIdx {
    RowIdx::new(index).unwrap()
}

fn table(name: &str) -> Table {
    let columns = ["Item", "Qty"].map(|header| TableColumn::new().set_header(header));
    Table::new().set_name(name).set_columns(&columns)
}

// Data holds First over A1:B4, with 2, 3 and 4, and Second over A10:B14, with 5, 6 and 7 and
// their total, beside a note and a link. Other holds Third over A1:B4. Other!E1 and the name
// `sold` read First, Other!E2 reads Second and Data!E1 reads Third.
fn source(path: &Path) {
    source_with(path, true);
}

fn source_with(path: &Path, link: bool) {
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    data.add_table(0, 0, 3, 1, &table("First")).unwrap();
    let total = [
        TableColumn::new()
            .set_header("Item")
            .set_total_label("Total"),
        TableColumn::new()
            .set_header("Qty")
            .set_total_function(TableFunction::Sum),
    ];
    let second = Table::new()
        .set_name("Second")
        .set_columns(&total)
        .set_total_row(true);
    data.add_table(9, 0, 13, 1, &second).unwrap();
    for (row, value) in [
        (1, 2.0),
        (2, 3.0),
        (3, 4.0),
        (10, 5.0),
        (11, 6.0),
        (12, 7.0),
    ] {
        data.write_string(row, 0, "x").unwrap();
        data.write_number(row, 1, value).unwrap();
    }
    let note = Note::new("beside").add_author_prefix(false);
    data.insert_note(0, 7, &note).unwrap();
    if link {
        data.write_url(1, 7, "https://example.com/").unwrap();
    }
    let sum =
        |table: &str, value: &str| Formula::new(format!("=SUM({table}[Qty])")).set_result(value);
    data.write_formula(0, 4, sum("Third", "9")).unwrap();
    let other = source.add_worksheet().set_name("Other").unwrap();
    other.add_table(0, 0, 3, 1, &table("Third")).unwrap();
    for (row, value) in [(1, 2.0), (2, 3.0), (3, 4.0)] {
        other.write_number(row, 1, value).unwrap();
    }
    other.write_formula(0, 4, sum("First", "9")).unwrap();
    other.write_formula(1, 4, sum("Second", "18")).unwrap();
    source.define_name("sold", "=First[Qty]").unwrap();
    source.save(path).unwrap();
}

fn opened(path: &Path) -> Workbook {
    open_xlsx(path).unwrap().workbook
}

fn parts(path: &Path) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().to_string(), bytes)
        })
        .collect()
}

fn part(path: &Path, name: &str) -> String {
    let (_, bytes) = parts(path)
        .into_iter()
        .find(|(part, _)| part == name)
        .unwrap();
    String::from_utf8(bytes).unwrap()
}

// Wherever it is once the sheets are in another order.
fn part_of_first(path: &Path) -> String {
    parts(path)
        .into_iter()
        .filter(|(name, _)| name.starts_with("xl/tables/"))
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .find(|xml| xml.contains(r#"displayName="First""#))
        .unwrap()
}

fn edit_part(path: &Path, edited: &str, edit: impl Fn(&str) -> String) {
    let held = parts(path);
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, bytes) in held {
        let options = zip::write::FileOptions::default();
        let bytes = match name == edited {
            true => edit(std::str::from_utf8(&bytes).unwrap()).into_bytes(),
            false => bytes,
        };
        writer.start_file(name, options).unwrap();
        writer.write_all(&bytes).unwrap();
    }
    writer.finish().unwrap();
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

// The attributes `names` of each element called `tag`.
fn attributes<const N: usize>(xml: &str, tag: &str, names: [&str; N]) -> Vec<[String; N]> {
    let document = roxmltree::Document::parse(xml).unwrap();
    document
        .descendants()
        .filter(|node| node.tag_name().name() == tag)
        .map(|node| {
            names.map(|name| {
                let mut all = node.attributes();
                let found = all.find(|attribute| attribute.name() == name);
                found.map(|found| found.value()).unwrap_or("").to_string()
            })
        })
        .collect()
}

// Each table the file links, as its sheet, name and range, with every link and id checked.
fn linked_tables(path: &Path) -> Vec<(usize, String, String)> {
    let types = attributes(
        &part(path, "[Content_Types].xml"),
        "Override",
        ["PartName", "ContentType"],
    );
    let mut ids = BTreeSet::new();
    let mut linked = Vec::new();
    let sheets = (1..=2).map(|sheet| (sheet, format!("xl/worksheets/sheet{sheet}.xml")));
    let held: Vec<String> = parts(path).into_iter().map(|(name, _)| name).collect();
    for (sheet, name) in sheets.filter(|(_, name)| held.contains(name)) {
        let xml = part(path, &name);
        let listed = attributes(&xml, "tablePart", ["id"]);
        if listed.is_empty() {
            continue;
        }
        let rels = part(path, &format!("xl/worksheets/_rels/sheet{sheet}.xml.rels"));
        let rels = attributes(&rels, "Relationship", ["Id", "Type", "Target"]);
        for [id] in &listed {
            let found: Vec<_> = rels.iter().filter(|[rel, ..]| rel == id).collect();
            let [[_, kind, target]] = found[..] else {
                panic!("{id}: {rels:?}");
            };
            assert!(kind.ends_with("/table"), "{kind}");
            let name = target.replace("../", "/xl/");
            let typed: Vec<_> = types.iter().filter(|[part, _]| *part == name).collect();
            assert_eq!(typed.len(), 1, "{name}: {types:?}");
            assert!(typed[0][1].ends_with(".table+xml"), "{typed:?}");
            let table = part(path, name.trim_start_matches('/'));
            let found = attributes(&table, "table", ["id", "displayName", "ref"]);
            let [[id, name, range]] = &found[..] else {
                panic!("{table}");
            };
            assert!(ids.insert(id.clone()), "{id} twice");
            linked.push((sheet, name.clone(), range.clone()));
        }
    }
    linked
}

fn assert_linked(path: &Path, expected: &[(usize, &str, &str)]) {
    let linked = linked_tables(path);
    let linked: Vec<_> = linked
        .iter()
        .map(|(sheet, name, range)| (*sheet, name.as_str(), range.as_str()))
        .collect();
    assert_eq!(linked, expected);
}

const ALL: [(usize, &str, &str); 3] = [
    (1, "First", "A1:B4"),
    (1, "Second", "A10:B14"),
    (2, "Third", "A1:B4"),
];

fn assert_read_by_name(path: &Path) {
    let book = opened(path);
    for (sheet, cell, formula, value) in [
        (DATA, "E1", "=SUM(Third[Qty])", "9"),
        (OTHER, "E1", "=SUM(First[Qty])", "9"),
        (OTHER, "E2", "=SUM(Second[Qty])", "18"),
    ] {
        assert_eq!(book.input(sheet, at(cell)), formula, "{cell}");
        assert_eq!(book.cell(sheet, at(cell)).text, value, "{cell}");
    }
    let names = part(path, "xl/workbook.xml");
    assert!(names.contains(">First[Qty]</definedName>"), "{names}");
    // Its links share the part of those of the tables.
    let notes = book.cell_notes(DATA).unwrap();
    let notes: Vec<_> = notes.iter().map(|note| note.at).collect();
    assert_eq!(notes, [at("H1")]);
}

// Another kind of file than the one opened, so the save writes every part.
#[test]
fn a_whole_save_writes_the_tables_and_the_saves_after_it_keep_them() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("book.xlsx");
    source(&book);
    let mut book = opened(&book);
    let path = dir.path().join("whole.xlsm");
    let dropped = save(&book, &path);
    assert!(!dropped.contains(&Unsupported::Tables), "{dropped:?}");
    assert!(!dropped.contains(&Unsupported::Comments), "{dropped:?}");
    assert_linked(&path, &ALL);
    assert_read_by_name(&path);

    book.set_input(DATA, at("B2"), "1").unwrap();
    book.set_input(DATA, at("B2"), "2").unwrap();
    book.set_input(DATA, at("J9"), "edited").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_linked(&path, &ALL);
    assert_read_by_name(&path);

    let mut reopened = opened(&path);
    assert_eq!(save(&reopened, &path), []);
    reopened.set_input(OTHER, at("J9"), "edited").unwrap();
    assert_eq!(save(&reopened, &path), []);
    assert_linked(&path, &ALL);
    assert_read_by_name(&path);
}

#[test]
fn a_moved_table_and_a_new_column_name_are_written_as_they_are_now() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("book.xlsx");
    source(&book);
    let mut book = opened(&book);
    book.insert_rows(DATA, row(0), 2).unwrap();
    book.set_input(DATA, at("B3"), "Units").unwrap();
    let path = dir.path().join("whole.xlsm");
    let moved = [
        (1, "First", "A3:B6"),
        (1, "Second", "A12:B16"),
        (2, "Third", "A1:B4"),
    ];
    for _ in 0..2 {
        assert!(!save(&book, &path).contains(&Unsupported::Tables));
        assert_linked(&path, &moved);
        let columns = attributes(&part(&path, FIRST), "tableColumn", ["name"]);
        assert_eq!(columns, [["Item"], ["Units"]]);
        let reopened = opened(&path);
        assert_eq!(reopened.input(OTHER, at("E1")), "=SUM(First[Units])");
        assert_eq!(reopened.cell(OTHER, at("E1")).text, "9");
        assert_eq!(reopened.cell(OTHER, at("E2")).text, "18");
        book = reopened;
        book.set_input(OTHER, at("J9"), "edited").unwrap();
    }
}

// Formulas read a table by the name it shows, which a rename may leave apart from the other.
#[test]
fn a_table_keeps_both_of_its_names_and_follows_its_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("book.xlsx");
    source(&book);
    edit_part(&book, SECOND, |xml| {
        assert!(xml.contains(r#" name="Second""#), "{xml}");
        xml.replacen(r#" name="Second""#, r#" name="Before""#, 1)
    });
    let mut book = opened(&book);
    book.rename_sheet(DATA, "Renamed").unwrap();
    let path = dir.path().join("whole.xlsm");
    for _ in 0..2 {
        assert!(!save(&book, &path).contains(&Unsupported::Tables));
        assert_linked(&path, &ALL);
        let names = attributes(&part(&path, SECOND), "table", ["name", "displayName"]);
        assert_eq!(names, [["Before", "Second"]]);
        assert_read_by_name(&path);
        book = opened(&path);
    }
}

#[test]
fn a_table_that_an_undo_brings_back_is_written_again() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("book.xlsx");
    // The undo would bring the link back too, which a whole save does not write.
    source_with(&book, false);
    let path = dir.path().join("whole.xlsm");

    // Its header row is deleted.
    let mut deleted = opened(&book);
    deleted.delete_rows(DATA, row(9), 1).unwrap();
    assert!(save(&deleted, &path).contains(&Unsupported::Tables));
    assert_linked(&path, &[ALL[0], ALL[2]]);
    deleted.undo().unwrap();
    for _ in 0..2 {
        assert_eq!(save(&deleted, &path), []);
        assert_linked(&path, &ALL);
        assert_read_by_name(&path);
    }

    // Its headers name nothing, so the save leaves out both tables of the sheet.
    let mut cleared = opened(&book);
    let cells = Range::parse_a1("A1:B4").unwrap();
    cleared.clear(DATA, cells).unwrap();
    assert!(save(&cleared, &path).contains(&Unsupported::Tables));
    assert_linked(&path, &[ALL[2]]);
    cleared.undo().unwrap();
    assert_eq!(save(&cleared, &path), []);
    assert_linked(&path, &ALL);
    assert_read_by_name(&path);
}

// The name `sold` reads the table, so the save that loses it writes every part of the same file.
#[test]
fn a_table_a_name_reads_comes_back_into_its_own_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    let mut book = opened(&path);
    book.clear(DATA, Range::parse_a1("A1:B4").unwrap()).unwrap();
    assert!(save(&book, &path).contains(&Unsupported::Tables));
    assert_linked(&path, &[ALL[2]]);
    book.undo().unwrap();
    assert_eq!(save(&book, &path), []);
    assert_linked(&path, &ALL);
    assert_read_by_name(&path);
}

// One table of the sheet is written and one is not, and its links are made again without it.
#[test]
fn a_note_stays_beside_a_table_that_is_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("book.xlsx");
    // A note beside a link stays where it was read.
    source_with(&book, false);
    edit_part(&book, SECOND, |xml| {
        xml.replacen("<table ", r#"<table tableType="queryTable" "#, 1)
    });
    let mut book = opened(&book);
    let path = dir.path().join("whole.xlsm");
    for text in ["beside", "changed", "again"] {
        book.set_note_text(DATA, at("H1"), text).unwrap();
        let dropped = save(&book, &path);
        assert!(!dropped.contains(&Unsupported::Comments), "{dropped:?}");
        assert_linked(&path, &[ALL[0], ALL[2]]);
        let notes = opened(&path).cell_notes(DATA).unwrap();
        let notes: Vec<_> = notes.iter().map(|note| (note.at, &*note.text)).collect();
        assert_eq!(notes, [(at("H1"), text)]);
    }
}

// A whole save does not write the styles of the file before, so the table loses the one it names.
#[test]
fn a_table_with_a_style_of_its_file_is_written_and_told() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("book.xlsx");
    source(&book);
    edit_part(&book, FIRST, |xml| {
        assert!(xml.contains("TableStyleMedium9"), "{xml}");
        xml.replace("TableStyleMedium9", "Mine")
    });
    let path = dir.path().join("whole.xlsm");
    assert!(save(&opened(&book), &path).contains(&Unsupported::Tables));
    assert_linked(&path, &ALL);
}

// A query has another part, an id is taken once, and two tables never share a cell.
#[test]
fn a_table_that_cannot_be_written_is_told_and_read_as_its_cells() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("book.xlsx");
    let id = |xml: &str| attributes(xml, "table", ["id"])[0][0].clone();
    let cases: [(&str, Edit<'_>, &[Link]); 4] = [
        (
            "query",
            &|xml| xml.replacen("<table ", r#"<table tableType="queryTable" "#, 1),
            &[ALL[0], ALL[2]],
        ),
        (
            "field of a query",
            &|xml| xml.replacen("<tableColumn ", r#"<tableColumn queryTableFieldId="1" "#, 1),
            &[ALL[0], ALL[2]],
        ),
        (
            "id",
            &|xml| xml.replacen(&format!(r#" id="{}""#, id(xml)), r#" id="1""#, 1),
            &[ALL[0], ALL[2]],
        ),
        (
            "overlap",
            &|xml| {
                xml.replace("A10:B14", "A1:B4")
                    .replace("A10:B13", "A1:B4")
                    .replace(r#" totalsRowCount="1""#, "")
            },
            &[ALL[2]],
        ),
    ];
    for (case, edit, expected) in cases {
        source(&book);
        edit_part(&book, SECOND, edit);
        let opened_book = opened(&book);
        let path = dir.path().join("whole.xlsm");
        let dropped = save(&opened_book, &path);
        assert!(dropped.contains(&Unsupported::Tables), "{case}");
        assert_linked(&path, expected);
        let other = part(&path, "xl/worksheets/sheet2.xml");
        assert!(!other.contains("Second["), "{case}: {other}");
    }
}

#[test]
fn a_table_whose_formula_cannot_follow_its_sheets_is_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("book.xlsx");
    let path = dir.path().join("whole.xlsm");
    let calculated = |formula: &str| {
        source(&book);
        edit_part(&book, FIRST, |xml| {
            let column = format!(
                r#"name="Qty"><calculatedColumnFormula>{formula}</calculatedColumnFormula></tableColumn>"#
            );
            xml.replacen(r#"name="Qty"/>"#, &column, 1)
        });
        opened(&book)
    };

    let mut followed = calculated("Other!$H$1");
    followed.rename_sheet(OTHER, "Another").unwrap();
    assert!(!save(&followed, &path).contains(&Unsupported::Tables));
    assert_linked(&path, &ALL);
    let first = part(&path, FIRST);
    assert!(first.contains(">Another!$H$1</calc"), "{first}");

    let span = "SUM(Data:Other!$H$1)";
    let mut renamed = calculated(span);
    renamed.rename_sheet(OTHER, "Another").unwrap();
    let from_a_name = "SUM(Total:Other!$H$1)";
    let mut deleted = calculated(from_a_name);
    deleted.delete_sheet(OTHER).unwrap();
    for (mut book, left, formula) in [
        (renamed, &ALL[1..], span),
        (deleted, &ALL[1..2], from_a_name),
    ] {
        assert!(save(&book, &path).contains(&Unsupported::Tables));
        assert_linked(&path, left);
        book.undo().unwrap();
        assert!(!save(&book, &path).contains(&Unsupported::Tables));
        assert_linked(&path, &ALL);
        let first = part(&path, FIRST);
        assert!(first.contains(&format!(">{formula}</calc")), "{first}");
    }

    let mut moved_out = calculated(span);
    moved_out.add_sheet().unwrap();
    moved_out.move_sheet(OTHER, 2).unwrap();
    let mut moved_past = calculated(span);
    moved_past.move_sheet(OTHER, 0).unwrap();
    let mut deleted = calculated(span);
    deleted.delete_sheet(OTHER).unwrap();
    for (mut book, left) in [
        (moved_out, span),
        (moved_past, "SUM(Data!$H$1)"),
        (deleted, "SUM(Data!$H$1)"),
    ] {
        assert!(!save(&book, &path).contains(&Unsupported::Tables));
        let first = part_of_first(&path);
        assert!(first.contains(&format!(">{left}</calc")), "{first}");
        book.undo().unwrap();
        assert!(!save(&book, &path).contains(&Unsupported::Tables));
        let first = part_of_first(&path);
        assert!(first.contains(&format!(">{span}</calc")), "{first}");
    }
}

// Some programs, openpyxl among them, write the texts in the cells and no shared strings part
// (#521). A save after an edit adds the part and leaves the rest of the file as it is.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Chart, ChartType, Image, Note, Table, Workbook as Source, Worksheet};
use zenkai_engine::{
    Engine, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, RowIdx, SheetId};

mod support;
use support::pixel_png::PIXEL_PNG;

const STRINGS_PART: &str = "xl/sharedStrings.xml";
const TYPES_PART: &str = "[Content_Types].xml";
const LINKS_PART: &str = "xl/_rels/workbook.xml.rels";
const EDITED_PART: &str = "xl/worksheets/sheet1.xml";
const EDITED: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);

type Parts = Vec<(String, Vec<u8>)>;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn parts(path: &Path) -> Parts {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            (entry.name().to_string(), content)
        })
        .collect()
}

fn text(parts: &Parts, name: &str) -> String {
    let (_, content) = parts.iter().find(|(part, _)| part == name).unwrap();
    String::from_utf8(content.clone()).unwrap()
}

fn without_the_tag_naming(xml: &str, named: &str) -> String {
    let at = xml.find(named).unwrap();
    let start = xml[..at].rfind('<').unwrap();
    let end = at + xml[at..].find("/>").unwrap() + 2;
    format!("{}{}", &xml[..start], &xml[end..])
}

fn with_texts_in_the_cells(sheet: &str, strings: &[String]) -> String {
    let mut pieces = sheet.split(r#" t="s"><v>"#);
    let mut written = pieces.next().unwrap().to_string();
    for piece in pieces {
        let (index, rest) = piece.split_once("</v>").unwrap();
        let string = &strings[index.parse::<usize>().unwrap()];
        written.push_str(&format!(r#" t="inlineStr"><is><t>{string}</t></is>{rest}"#));
    }
    written
}

fn source(dir: &Path, add: impl FnOnce(&mut Worksheet)) -> PathBuf {
    let path = dir.join("inline.xlsx");
    let mut book = Source::new();
    for name in ["Edited", "Other"] {
        let sheet = book.add_worksheet().set_name(name).unwrap();
        for (column, header) in ["Name", "Total"].into_iter().enumerate() {
            let column = u16::try_from(column).unwrap();
            sheet.write_string(0, column, header).unwrap();
        }
        for row in 1..4 {
            sheet.write_string(row, 0, format!("{name} {row}")).unwrap();
            sheet.write_number(row, 1, f64::from(row)).unwrap();
        }
    }
    add(book.worksheet_from_index(0).unwrap());
    book.save(&path).unwrap();

    let mut parts = parts(&path);
    let shared = text(&parts, STRINGS_PART);
    let strings: Vec<String> = roxmltree::Document::parse(&shared)
        .unwrap()
        .descendants()
        .filter(|node| node.tag_name().name() == "t")
        .map(|node| node.text().unwrap().to_string())
        .collect();
    parts.retain(|(name, _)| name != STRINGS_PART);
    for (name, content) in &mut parts {
        let edited = match name.as_str() {
            TYPES_PART => |xml: &str, _: &[String]| {
                without_the_tag_naming(xml, r#"PartName="/xl/sharedStrings.xml""#)
            },
            LINKS_PART => |xml: &str, _: &[String]| {
                without_the_tag_naming(xml, r#"Target="sharedStrings.xml""#)
            },
            sheet if sheet.starts_with("xl/worksheets/sheet") => with_texts_in_the_cells,
            _ => continue,
        };
        *content = edited(std::str::from_utf8(content).unwrap(), &strings).into_bytes();
    }
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, content) in &parts {
        writer
            .start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(content).unwrap();
    }
    writer.finish().unwrap();
    path
}

fn dropped_by_saving(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

fn shown(book: &Workbook) -> Vec<String> {
    [EDITED, OTHER]
        .into_iter()
        .flat_map(|sheet| {
            (1..=8).flat_map(move |row| ['A', 'B', 'C', 'D'].map(|column| (sheet, column, row)))
        })
        .map(|(sheet, column, row)| book.input(sheet, at(&format!("{column}{row}"))))
        .collect()
}

// The file lists the part once, and both readers read from it what the workbook shows.
fn assert_reads_the_same(book: &Workbook, path: &Path) {
    let parts = parts(path);
    for (list, named) in [
        (TYPES_PART, r#"PartName="/xl/sharedStrings.xml""#),
        (LINKS_PART, "/relationships/sharedStrings\""),
    ] {
        let list = text(&parts, list);
        assert_eq!(list.matches(named).count(), 1, "{list}");
    }
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let opened = open_xlsx_with(path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        assert_eq!(shown(&opened.workbook), shown(book));
    }
}

#[test]
fn an_edit_keeps_the_notes_pictures_charts_and_tables_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |sheet| {
        sheet.insert_note(1, 1, &Note::new("checked")).unwrap();
        let pixel = Image::new_from_buffer(&PIXEL_PNG).unwrap();
        sheet.insert_image(10, 4, &pixel).unwrap();
        let mut chart = Chart::new(ChartType::Column);
        chart.add_series().set_values("Edited!$B$2:$B$4");
        sheet.insert_chart(14, 4, &chart).unwrap();
        sheet.add_table(0, 0, 3, 1, &Table::new()).unwrap();
    });
    let before = parts(&path);
    assert!(before.iter().all(|(name, _)| name != STRINGS_PART));
    assert!(text(&before, EDITED_PART).contains("inlineStr"));

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(EDITED, at("D2"), " first & <new> ").unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    let after = parts(&path);
    for (name, content) in &before {
        if ![TYPES_PART, LINKS_PART, EDITED_PART].contains(&name.as_str()) {
            let kept = after.iter().find(|(part, _)| part == name);
            assert_eq!(kept.map(|(_, kept)| kept), Some(content), "{name}");
        }
    }
    assert_reads_the_same(&book, &path);

    // The part is there by now, and the next save appends to it.
    book.set_input(OTHER, at("D3"), "second").unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    assert_reads_the_same(&book, &path);
}

#[test]
fn a_number_typed_beside_the_texts_keeps_the_notes() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |sheet| {
        sheet.insert_note(1, 1, &Note::new("checked")).unwrap();
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(EDITED, at("D2"), "5").unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    assert!(text(&parts(&path), EDITED_PART).contains("<legacyDrawing"));
    assert_reads_the_same(&book, &path);
}

#[test]
fn a_table_moves_with_its_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |sheet| {
        sheet.add_table(0, 0, 3, 1, &Table::new()).unwrap();
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_rows(EDITED, RowIdx::clamped(0), 1).unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    let table = text(&parts(&path), "xl/tables/table1.xml");
    assert!(table.contains(r#"ref="A2:B5""#), "{table}");
    assert_reads_the_same(&book, &path);
}

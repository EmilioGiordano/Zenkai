// The styles part is optional, and programs that write very small files leave it out (#1123).
// Such a file opens with the styles of a new workbook, and a save adds the part once an edit
// needs a format.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Chart, ChartType, Note, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, Range, SheetId, StyleChange};

mod support;
use support::{assert_counts_match, cell_xfs};

const SHEET: SheetId = SheetId(0);
const STYLES_PART: &str = "xl/styles.xml";
const TYPES_PART: &str = "[Content_Types].xml";
const LINKS_PART: &str = "xl/_rels/workbook.xml.rels";
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

type Part = (String, Vec<u8>);

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn parts(path: &Path) -> Vec<Part> {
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

fn write_parts(path: &Path, parts: &[Part]) {
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, content) in parts {
        writer
            .start_file(name.as_str(), zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(content).unwrap();
    }
    writer.finish().unwrap();
}

fn text(parts: &[Part], name: &str) -> String {
    let (_, content) = parts.iter().find(|(part, _)| part == name).unwrap();
    String::from_utf8(content.clone()).unwrap()
}

fn without_the_tag_naming(xml: &str, named: &str) -> String {
    let at = xml.find(named).unwrap();
    let start = xml[..at].rfind('<').unwrap();
    let end = at + xml[at..].find("/>").unwrap() + 2;
    format!("{}{}", &xml[..start], &xml[end..])
}

fn change(parts: &mut [Part], name: &str, edit: impl FnOnce(&str) -> String) {
    let (_, content) = parts.iter_mut().find(|(part, _)| part == name).unwrap();
    *content = edit(std::str::from_utf8(content).unwrap()).into_bytes();
}

// Numbers, a note and a chart in a package that neither holds nor names a styles part.
fn source(dir: &Path) -> PathBuf {
    let path = dir.join("plain.xlsx");
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    for row in 0..3 {
        sheet.write_number(row, 0, f64::from(row) + 1.0).unwrap();
    }
    sheet.insert_note(0, 0, &Note::new("checked")).unwrap();
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values("Sheet1!$A$1:$A$3");
    sheet.insert_chart(5, 4, &chart).unwrap();
    book.save(&path).unwrap();

    let mut parts = parts(&path);
    parts.retain(|(name, _)| name != STYLES_PART);
    change(&mut parts, TYPES_PART, |xml| {
        without_the_tag_naming(xml, r#"PartName="/xl/styles.xml""#)
    });
    change(&mut parts, LINKS_PART, |xml| {
        without_the_tag_naming(xml, r#"Target="styles.xml""#)
    });
    write_parts(&path, &parts);
    path
}

fn save(book: &Workbook, path: &Path) {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();
}

fn embolden(book: &mut Workbook, a1: &str) {
    let cell = Range::new(at(a1), at(a1));
    book.apply_style(SHEET, cell, StyleChange::Bold(true))
        .unwrap();
}

fn is_bold(book: &Workbook, a1: &str) -> bool {
    book.cell(SHEET, at(a1)).style.bold
}

#[test]
fn a_workbook_without_styles_opens_with_those_of_a_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    for reader in READERS {
        let opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        assert_eq!(opened.workbook.input(SHEET, at("A3")), "3");
        assert!(!is_bold(&opened.workbook, "A3"));
    }
}

#[test]
fn a_number_typed_adds_no_styles() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let before = parts(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(SHEET, at("A2"), "20").unwrap();
    save(&book, &path);
    let after = parts(&path);
    assert!(after.iter().all(|(name, _)| name != STYLES_PART));
    for (name, content) in &before {
        if name != SHEET_PART {
            let kept = after.iter().find(|(part, _)| part == name);
            assert_eq!(kept.map(|(_, kept)| kept), Some(content), "{name}");
        }
    }
    for reader in READERS {
        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(book.input(SHEET, at("A2")), "20");
    }
}

#[test]
fn a_format_adds_the_styles_and_keeps_the_note_and_the_chart() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let before = parts(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    embolden(&mut book, "A2");
    save(&book, &path);

    let after = parts(&path);
    for (name, content) in &before {
        if ![TYPES_PART, LINKS_PART, SHEET_PART].contains(&name.as_str()) {
            let kept = after.iter().find(|(part, _)| part == name);
            assert_eq!(kept.map(|(_, kept)| kept), Some(content), "{name}");
        }
    }
    for (list, named) in [
        (TYPES_PART, r#"PartName="/xl/styles.xml""#),
        (LINKS_PART, "/relationships/styles\""),
    ] {
        let list = text(&after, list);
        assert_eq!(list.matches(named).count(), 1, "{list}");
    }
    let styles = text(&after, STYLES_PART);
    assert_counts_match(&styles);
    assert_eq!(cell_xfs(&styles).len(), 2);

    // The part is there by now, and the next save appends to it.
    book.apply_style(
        SHEET,
        Range::new(at("A3"), at("A3")),
        StyleChange::Italic(true),
    )
    .unwrap();
    save(&book, &path);
    let styles = text(&parts(&path), STYLES_PART);
    assert_counts_match(&styles);
    assert_eq!(cell_xfs(&styles).len(), 3);
    for reader in READERS {
        let opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        let bold = ["A1", "A2", "A3"].map(|cell| is_bold(&opened.workbook, cell));
        assert_eq!(bold, [false, true, false]);
    }
}

// The first format added takes the index 1, which column C has pointed at all along.
#[test]
fn a_column_style_past_cell_xfs_is_not_copied_beside_new_styles() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let mut parts = parts(&path);
    change(&mut parts, SHEET_PART, |xml| {
        let cols = r#"<cols><col min="3" max="3" width="10" customWidth="1" style="1"/></cols><sheetData>"#;
        xml.replace("<sheetData>", cols)
    });
    write_parts(&path, &parts);
    let mut book = open_xlsx(&path).unwrap().workbook;
    embolden(&mut book, "A2");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    for reader in READERS {
        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(["A2", "C2"].map(|cell| is_bold(&book, cell)), [true, false]);
    }
}

// Opening it with the default styles would lose its own without a word.
#[test]
fn a_workbook_whose_styles_are_under_another_name_is_still_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let mut parts = parts(&path);
    change(&mut parts, LINKS_PART, |xml| {
        let styles = r#"<Relationship Id="rId90" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="formats.xml"/></Relationships>"#;
        xml.replace("</Relationships>", styles)
    });
    write_parts(&path, &parts);
    for reader in READERS {
        assert!(open_xlsx_with(&path, reader).is_err());
    }
}

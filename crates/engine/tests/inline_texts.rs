// Some programs, openpyxl among them, write the texts in the cells and no shared strings part
// (#521). A save after an edit adds the part and leaves the rest of the file as it is.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Chart, ChartType, Image, Note, Table, Workbook as Source, Worksheet};
use zenkai_engine::{
    Engine, EngineError, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx, open_xlsx_with,
    save_xlsx,
};
use zenkai_types::{CellPos, RowIdx, SheetId};

mod support;
use support::pixel_png::PIXEL_PNG;

const STRINGS_PART: &str = "xl/sharedStrings.xml";
const TYPES_PART: &str = "[Content_Types].xml";
const LINKS_PART: &str = "xl/_rels/workbook.xml.rels";
const EDITED_PART: &str = "xl/worksheets/sheet1.xml";
const OTHER_PART: &str = "xl/worksheets/sheet2.xml";
const EDITED: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);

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
    write_parts(&path, &parts);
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
            (1..=200).flat_map(move |row| ['A', 'B', 'C', 'D'].map(|column| (sheet, column, row)))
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

#[test]
fn rows_copied_with_their_texts_stand_beside_the_ones_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |sheet| {
        for row in 4..200 {
            sheet.write_string(row, 0, format!("name {row}")).unwrap();
        }
        sheet.insert_note(1, 1, &Note::new("checked")).unwrap();
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(EDITED, at("D2"), "first").unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    let sheet = text(&parts(&path), EDITED_PART);
    assert!(
        sheet.contains(r#"t="inlineStr""#),
        "the rows were not copied"
    );
    assert!(sheet.contains(r#"t="s""#), "the edited row is not shared");
    assert_reads_the_same(&book, &path);

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(EDITED, at("D190"), "second").unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    assert_reads_the_same(&book, &path);
}

// Both lists of the package get the new sheet and the part in the same save.
#[test]
fn a_sheet_added_with_the_first_text_is_listed_beside_the_part() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |sheet| {
        sheet.insert_note(1, 1, &Note::new("checked")).unwrap();
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    let added = book.add_sheet().unwrap();
    book.set_input(added, at("A1"), "first").unwrap();
    book.set_input(EDITED, at("A2"), "undone").unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    assert_reads_the_same(&book, &path);

    book.undo().unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    assert_eq!(book.input(EDITED, at("A2")), "Edited 1");
    assert_reads_the_same(&book, &path);
    assert_eq!(
        open_xlsx(&path).unwrap().workbook.input(added, at("A1")),
        "first"
    );
}

// The list of sheets and the package lists change in the same save.
#[test]
fn a_sheet_hidden_with_the_first_text_stays_hidden_beside_the_part() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |sheet| {
        sheet.insert_note(1, 1, &Note::new("checked")).unwrap();
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.hide_sheet(OTHER).unwrap();
    book.set_input(EDITED, at("D2"), "first").unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    let workbook = text(&parts(&path), "xl/workbook.xml");
    assert_eq!(
        workbook.matches(r#"state="hidden""#).count(),
        1,
        "{workbook}"
    );
    assert_reads_the_same(&book, &path);
}

// The file is as it was, and the next save, which the app makes at once, says what it drops.
#[test]
fn a_file_the_part_does_not_fit_in_is_written_whole_by_the_next_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |sheet| {
        sheet.insert_note(1, 1, &Note::new("checked")).unwrap();
    });
    let mut before = parts(&path);
    let types = before.iter_mut().find(|(name, _)| name == TYPES_PART);
    let (_, types) = types.unwrap();
    let as_another_part =
        r#"<Override PartName="/xl/sharedStrings.xml" ContentType="application/xml"/></Types>"#;
    *types = String::from_utf8(types.clone())
        .unwrap()
        .replace("</Types>", as_another_part)
        .into_bytes();
    write_parts(&path, &before);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(EDITED, at("D2"), "first").unwrap();
    let refused = save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap());
    assert!(
        matches!(refused, Err(EngineError::SheetListNotCopied { .. })),
        "{refused:?}"
    );
    assert_eq!(parts(&path), before);
    assert_eq!(dropped_by_saving(&book, &path), []);
    assert_written_whole(&path);
    assert_reads_the_same(&book, &path);
}

// A save that copies parts keeps the content types it was given.
fn assert_written_whole(path: &Path) {
    let types = text(&parts(path), TYPES_PART);
    let given = r#"PartName="/xl/sharedStrings.xml" ContentType="application/xml""#;
    assert!(!types.contains(given), "{types}");
}

const BOLD_WORD: &str = concat!(
    r#"<r><t xml:space="preserve">Edited </t></r>"#,
    r#"<r><rPr><b/><sz val="11"/><color rgb="FFFF0000"/></rPr><t>2</t></r>"#
);

// A3 and A4 show the same text, and only A3 holds a word in bold.
fn source_with_a_bold_word(dir: &Path) -> PathBuf {
    let path = source(dir, |sheet| {
        sheet.write_string(3, 0, "Edited 2").unwrap();
        sheet.insert_note(1, 1, &Note::new("checked")).unwrap();
    });
    let mut parts = parts(&path);
    let (_, sheet) = parts
        .iter_mut()
        .find(|(name, _)| name == EDITED_PART)
        .unwrap();
    let plain = "<is><t>Edited 2</t></is>";
    let xml = String::from_utf8(sheet.clone()).unwrap();
    assert_eq!(xml.matches(plain).count(), 2);
    *sheet = xml
        .replacen(plain, &format!("<is>{BOLD_WORD}</is>"), 1)
        .into_bytes();
    write_parts(&path, &parts);
    path
}

// The <si> of the shared string a cell of a part names.
fn shared_item(parts: &[Part], part: &str, cell: &str) -> String {
    let sheet = text(parts, part);
    let sheet = roxmltree::Document::parse(&sheet).unwrap();
    let cell = sheet
        .descendants()
        .find(|node| node.attribute("r") == Some(cell))
        .unwrap();
    assert_eq!(cell.attribute("t"), Some("s"));
    let value = cell.children().find(|node| node.has_tag_name("v")).unwrap();
    let index: usize = value.text().unwrap().parse().unwrap();
    let strings = text(parts, STRINGS_PART);
    let list = roxmltree::Document::parse(&strings).unwrap();
    let mut items = list.descendants().filter(|node| node.has_tag_name("si"));
    let item = items.nth(index).unwrap();
    strings[item.range()].to_string()
}

#[test]
fn a_word_in_bold_stays_when_its_row_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = source_with_a_bold_word(dir.path());
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(EDITED, at("D1"), "first").unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    let saved = parts(&path);
    let bold = format!("<si>{BOLD_WORD}</si>");
    let plain = "<si><t>Edited 2</t></si>";
    assert_eq!(shared_item(&saved, EDITED_PART, "A3"), bold);
    assert_eq!(shared_item(&saved, EDITED_PART, "A4"), plain);
    assert_reads_the_same(&book, &path);

    // Of the two, the one typed over is the only one that changes.
    book.set_input(EDITED, at("A3"), "typed").unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    let typed = "<si><t>typed</t></si>";
    assert_eq!(shared_item(&parts(&path), EDITED_PART, "A3"), typed);
    book.undo().unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    assert_eq!(shared_item(&parts(&path), EDITED_PART, "A3"), bold);
    assert_eq!(shared_item(&parts(&path), EDITED_PART, "A4"), plain);
    assert_reads_the_same(&book, &path);
}

// Typed where the only equal text of the file, and where the last one, holds a word in bold.
#[test]
fn a_text_typed_like_one_with_a_word_in_bold_is_plain() {
    for also_plain in ["", "A2"] {
        let dir = tempfile::tempdir().unwrap();
        let path = source_with_a_bold_word(dir.path());
        let mut listed = parts(&path);
        let (_, sheet) = listed
            .iter_mut()
            .find(|(name, _)| name == EDITED_PART)
            .unwrap();
        let xml = String::from_utf8(sheet.clone()).unwrap();
        let mut xml = xml.replace("<is><t>Edited 2</t></is>", "<is><t>other</t></is>");
        if also_plain == "A2" {
            xml = xml.replace("<is><t>Edited 1</t></is>", "<is><t>Edited 2</t></is>");
        }
        *sheet = xml.into_bytes();
        write_parts(&path, &listed);

        let mut book = open_xlsx(&path).unwrap().workbook;
        book.set_input(EDITED, at("D1"), "Edited 2").unwrap();
        assert_eq!(dropped_by_saving(&book, &path), []);
        let saved = parts(&path);
        let plain = "<si><t>Edited 2</t></si>";
        assert_eq!(shared_item(&saved, EDITED_PART, "D1"), plain);
        let bold = format!("<si>{BOLD_WORD}</si>");
        assert_eq!(shared_item(&saved, EDITED_PART, "A3"), bold);
        assert_reads_the_same(&book, &path);
    }
}

#[derive(Clone, Copy, Debug)]
enum Before {
    Opened,
    Saved,
    Reopened,
}

// Edited holds a word in bold, and Other a secret with one and a plain secret.
fn source_with_a_secret_sheet(dir: &Path) -> PathBuf {
    let path = source_with_a_bold_word(dir);
    let mut listed = parts(&path);
    let secret =
        r#"<is><r><t xml:space="preserve">SECRET </t></r><r><rPr><b/></rPr><t>word</t></r></is>"#;
    for (part, old, new) in [
        (
            EDITED_PART,
            "<is><t>Edited 2</t></is>",
            "<is><t>other</t></is>",
        ),
        (OTHER_PART, "<is><t>Other 1</t></is>", secret),
        (
            OTHER_PART,
            "<is><t>Other 2</t></is>",
            "<is><t>SECRET plain</t></is>",
        ),
    ] {
        let (_, sheet) = listed.iter_mut().find(|(name, _)| name == part).unwrap();
        let xml = String::from_utf8(sheet.clone()).unwrap();
        assert_eq!(xml.matches(old).count(), 1, "{old}");
        *sheet = xml.replace(old, new).into_bytes();
    }
    write_parts(&path, &listed);
    path
}

fn holds_a_secret(path: &Path) -> bool {
    parts(path)
        .iter()
        .any(|(_, content)| String::from_utf8_lossy(content).contains("SECRET"))
}

// What a text typed in a reopened file is saved as.
fn item_typed_after_a_reopen(path: &Path, typed: &str) -> String {
    let copy = path.with_file_name("reopened.xlsx");
    std::fs::copy(path, &copy).unwrap();
    let mut book = open_xlsx(&copy).unwrap().workbook;
    book.set_input(EDITED, at("D2"), typed).unwrap();
    assert_eq!(dropped_by_saving(&book, &copy), []);
    shared_item(&parts(&copy), EDITED_PART, "D2")
}

#[test]
fn a_word_in_bold_stays_when_a_deleted_sheet_takes_its_texts_out_of_the_file() {
    let bold = format!("<si>{BOLD_WORD}</si>");
    let bold_secret = r#"<r><rPr><b/></rPr><t>word</t></r></si>"#;
    for before in [Before::Opened, Before::Saved, Before::Reopened] {
        let dir = tempfile::tempdir().unwrap();
        let path = source_with_a_secret_sheet(dir.path());
        let mut book = open_xlsx(&path).unwrap().workbook;
        if !matches!(before, Before::Opened) {
            book.set_input(OTHER, at("D1"), "listed").unwrap();
            assert_eq!(dropped_by_saving(&book, &path), []);
            assert!(text(&parts(&path), STRINGS_PART).contains(bold_secret));
        }
        if matches!(before, Before::Reopened) {
            book = open_xlsx(&path).unwrap().workbook;
        }
        book.set_input(EDITED, at("D1"), "first").unwrap();
        assert!(holds_a_secret(&path));
        book.delete_sheet(OTHER).unwrap();
        assert_eq!(dropped_by_saving(&book, &path), [], "{before:?}");
        assert!(!holds_a_secret(&path), "{before:?}");
        assert_eq!(shared_item(&parts(&path), EDITED_PART, "A3"), bold);
        let typed = item_typed_after_a_reopen(&path, "Edited 2");
        assert_eq!(typed, "<si><t>Edited 2</t></si>", "{before:?}");
    }
}

#[test]
fn a_word_in_bold_comes_back_with_the_sheet_an_undo_restores() {
    let dir = tempfile::tempdir().unwrap();
    let path = source_with_a_secret_sheet(dir.path());
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(EDITED, at("D1"), "first").unwrap();
    book.delete_sheet(OTHER).unwrap();
    dropped_by_saving(&book, &path);
    assert!(!holds_a_secret(&path));
    book.undo().unwrap();
    dropped_by_saving(&book, &path);
    let strings = text(&parts(&path), STRINGS_PART);
    assert!(strings.contains("<rPr><b/></rPr><t>word</t>"), "{strings}");
    let typed = item_typed_after_a_reopen(&path, "SECRET word");
    assert_eq!(typed, "<si><t>SECRET word</t></si>");
}

// The first save copies the other sheet, whose plain text is then read beside the bold one.
#[test]
fn a_plain_text_copied_beside_one_with_a_word_in_bold_stays_plain() {
    let dir = tempfile::tempdir().unwrap();
    let path = source_with_a_bold_word(dir.path());
    let mut listed = parts(&path);
    let (_, sheet) = listed
        .iter_mut()
        .find(|(name, _)| name == OTHER_PART)
        .unwrap();
    let xml = String::from_utf8(sheet.clone()).unwrap();
    let same = xml.replace("<is><t>Other 2</t></is>", "<is><t>Edited 2</t></is>");
    assert_ne!(same, xml);
    *sheet = same.into_bytes();
    write_parts(&path, &listed);

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(EDITED, at("D1"), "first").unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(OTHER, at("D1"), "second").unwrap();
    assert_eq!(dropped_by_saving(&book, &path), []);
    let saved = parts(&path);
    let plain = "<si><t>Edited 2</t></si>";
    assert_eq!(shared_item(&saved, OTHER_PART, "A3"), plain);
    let bold = format!("<si>{BOLD_WORD}</si>");
    assert_eq!(shared_item(&saved, EDITED_PART, "A3"), bold);
    assert_reads_the_same(&book, &path);
}

#[test]
fn a_word_in_bold_stays_in_a_file_written_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = source_with_a_bold_word(dir.path());
    let mut listed = parts(&path);
    let (_, types) = listed
        .iter_mut()
        .find(|(name, _)| name == TYPES_PART)
        .unwrap();
    let as_another_part =
        r#"<Override PartName="/xl/sharedStrings.xml" ContentType="application/xml"/></Types>"#;
    *types = String::from_utf8(types.clone())
        .unwrap()
        .replace("</Types>", as_another_part)
        .into_bytes();
    write_parts(&path, &listed);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(EDITED, at("D1"), "first").unwrap();
    let refused = save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap());
    assert!(
        matches!(refused, Err(EngineError::SheetListNotCopied { .. })),
        "{refused:?}"
    );
    assert_eq!(dropped_by_saving(&book, &path), []);
    assert_written_whole(&path);
    let saved = parts(&path);
    let bold = format!("<si>{BOLD_WORD}</si>");
    assert_eq!(shared_item(&saved, EDITED_PART, "A3"), bold);
    assert_reads_the_same(&book, &path);
}

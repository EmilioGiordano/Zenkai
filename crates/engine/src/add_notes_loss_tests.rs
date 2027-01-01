// Notes written beside others that a save leaves out, takes to other parts or gets back from an
// undo: each one is in the file afterwards, or the save says that it is not.
use std::collections::HashSet;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Chart, ChartType, Image, Note, Table, Workbook as Source};
use zenkai_types::{RowIdx, SheetId};

use crate::add_notes_tests::{THREADED_B3, assert_valid_note_package, plain_xlsx};
use crate::file::{Unsupported, open_xlsx_with};
use crate::notes_test_fixture::{
    Fixture, SECOND, SHEET, at, note_summary, range, save_over, write_fixture,
};
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};
use crate::xlsx_read::XlsxReader;

const THIRD: SheetId = SheetId(2);

const PIXEL_PNG: [u8; 68] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0b, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x00, 0x02, 0x00,
    0x00, 0x05, 0x00, 0x01, 0x7a, 0x5e, 0xab, 0x3f, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44,
    0xae, 0x42, 0x60, 0x82,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Patched,
    Whole,
}

const WAYS: [Way; 2] = [Way::Patched, Way::Whole];

// A file of another kind than the one before is written whole.
fn saved_to(path: &Path, way: Way) -> PathBuf {
    let extension = path.extension().unwrap();
    match way {
        Way::Patched => path.to_path_buf(),
        Way::Whole if extension == "xlsx" => path.with_extension("xlsm"),
        Way::Whole => path.with_extension("xlsx"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Beside {
    Nothing,
    Picture,
}

// The first two sheets have a note in A3 that reads `one` and `two`; the third is plain.
fn noted(path: &Path, beside: Beside) {
    let mut source = Source::new();
    for text in ["one", "two"] {
        let sheet = source.add_worksheet();
        sheet.write_number(0, 0, 1.0).unwrap();
        let note = Note::new(text).add_author_prefix(false);
        sheet.insert_note(2, 0, &note).unwrap();
        if beside == Beside::Picture {
            let picture = Image::new_from_buffer(&PIXEL_PNG).unwrap();
            sheet.insert_image(6, 2, &picture).unwrap();
        }
    }
    source.add_worksheet().write_number(0, 0, 3.0).unwrap();
    source.save(path).unwrap();
}

fn open(path: &Path) -> Workbook {
    open_xlsx_with(path, XlsxReader::Fast).unwrap().workbook
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    assert_valid_note_package(path);
    dropped
}

fn texts(book: &Workbook, sheet: SheetId) -> Vec<(String, String)> {
    note_summary(book, sheet)
        .into_iter()
        .map(|(cell, _, text)| (cell.to_string(), text))
        .collect()
}

fn assert_file_holds_the_notes_of(book: &Workbook, path: &Path, case: &str) {
    let reopened = open(path);
    for sheet in [SHEET, SECOND, THIRD] {
        assert_eq!(
            texts(&reopened, sheet),
            texts(book, sheet),
            "{case} {sheet:?}"
        );
    }
}

#[test]
fn a_new_note_does_not_hide_that_older_ones_are_lost() {
    for way in WAYS {
        for noted_sheet in [SHEET, SECOND, THIRD] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("book.xlsx");
            noted(&path, Beside::Picture);
            let mut book = open(&path);
            book.insert_rows(SHEET, RowIdx::new(1).unwrap(), 1).unwrap();
            assert!(texts(&book, SHEET).is_empty());
            book.add_note(noted_sheet, at("D9"), None, "new").unwrap();
            let path = saved_to(&path, way);
            let dropped = save(&book, &path);
            assert!(
                dropped.contains(&Unsupported::Comments),
                "{way:?} {noted_sheet:?}: {dropped:?}"
            );
            assert_file_holds_the_notes_of(&book, &path, &format!("{way:?} {noted_sheet:?}"));
        }
    }
}

#[test]
fn notes_back_after_a_whole_save_do_not_take_the_parts_of_another_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    noted(&path, Beside::Nothing);
    let mut book = open(&path);
    book.delete_notes(SHEET, &[range("A1:D9")]).unwrap();
    let path = saved_to(&path, Way::Whole);
    save_over(&book, &path);
    assert_file_holds_the_notes_of(&book, &path, "deleted");
    book.undo().unwrap();
    assert_eq!(texts(&book, SHEET), [("A3".to_string(), "one".to_string())]);
    save_over(&book, &path);
    assert_valid_note_package(&path);
    assert_file_holds_the_notes_of(&book, &path, "undone");
    book.set_note_text(SHEET, at("A3"), "one again").unwrap();
    save_over(&book, &path);
    assert_valid_note_package(&path);
    assert_file_holds_the_notes_of(&book, &path, "edited");
    book.delete_notes(SHEET, &[range("A1:D9")]).unwrap();
    save_over(&book, &path);
    assert_file_holds_the_notes_of(&book, &path, "deleted again");
}

#[test]
fn the_notes_of_a_sheet_back_from_a_deletion_are_written_again() {
    for way in WAYS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        noted(&path, Beside::Nothing);
        let mut book = open(&path);
        book.delete_sheet(SHEET).unwrap();
        save_over(&book, &path);
        book.undo().unwrap();
        let path = saved_to(&path, way);
        save_over(&book, &path);
        assert_valid_note_package(&path);
        assert_eq!(texts(&book, SHEET).len(), 1);
        assert_file_holds_the_notes_of(&book, &path, &format!("{way:?}"));
    }
}

#[test]
fn a_note_added_where_a_save_left_the_others_out_is_saved_with_them() {
    for way in WAYS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        noted(&path, Beside::Picture);
        let mut book = open(&path);
        book.insert_rows(SHEET, RowIdx::new(1).unwrap(), 1).unwrap();
        assert!(save(&book, &path).contains(&Unsupported::Comments));
        book.undo().unwrap();
        book.add_note(SHEET, at("B2"), Some("Ann"), "new").unwrap();
        let path = saved_to(&path, way);
        let dropped = save(&book, &path);
        assert!(
            dropped.contains(&Unsupported::Images),
            "{way:?}: {dropped:?}"
        );
        assert!(
            !dropped.contains(&Unsupported::Comments),
            "{way:?}: {dropped:?}"
        );
        assert_eq!(texts(&book, SHEET).len(), 2);
        assert_file_holds_the_notes_of(&book, &path, &format!("{way:?}"));

        // The move drops them from parts that Zenkai wrote.
        book.insert_rows(SHEET, RowIdx::new(1).unwrap(), 1).unwrap();
        let dropped = save(&book, &path);
        assert!(
            dropped.contains(&Unsupported::Comments),
            "{way:?} moved: {dropped:?}"
        );
        assert_eq!(save(&book, &path), [], "{way:?} told twice");
    }
}

#[test]
fn a_note_beside_threads_no_save_can_write_is_told_each_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    write_fixture(
        &path,
        &Fixture {
            second_sheet: true,
            comments: concat!(
                r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
                r#"<authors><author>Ann</author></authors><commentList>"#,
                r#"<comment ref="B3" authorId="0"><text><t>thread</t></text></comment>"#,
                r#"</commentList></comments>"#,
            ),
            vml_cells: &["B3"],
            threaded: Some(THREADED_B3),
            ..Fixture::default()
        },
    );
    let mut book = open(&path);
    let path = saved_to(&path, Way::Whole);
    assert!(save(&book, &path).contains(&Unsupported::Comments));
    for cell in ["A1", "C5"] {
        book.add_note(SHEET, at(cell), None, "new").unwrap();
        let dropped = save(&book, &path);
        assert!(
            dropped.contains(&Unsupported::Comments),
            "{cell}: {dropped:?}"
        );
    }
}

#[test]
fn a_note_an_undo_takes_away_is_no_loss() {
    for way in WAYS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        plain_xlsx(&path, 3);
        let mut book = open(&path);
        book.add_note(SHEET, at("B2"), None, "gone").unwrap();
        save_over(&book, &path);
        book.undo().unwrap();
        let path = saved_to(&path, way);
        save_over(&book, &path);
        assert_valid_note_package(&path);
        assert_file_holds_the_notes_of(&book, &path, &format!("{way:?}"));
    }
}

fn parts(path: &Path) -> Vec<(String, Vec<u8>)> {
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut part = archive.by_index(index).unwrap();
            let mut body = Vec::new();
            part.read_to_end(&mut body).unwrap();
            (part.name().to_string(), body)
        })
        .collect()
}

fn edit_part(path: &Path, name: &str, edit: impl Fn(&str) -> String) {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut edited = false;
    for (part, body) in parts(path) {
        let body = match part == name {
            true => {
                let before = String::from_utf8(body).unwrap();
                let after = edit(&before);
                edited = after != before;
                after.into_bytes()
            }
            false => body,
        };
        out.start_file(part, zip::write::FileOptions::default())
            .unwrap();
        out.write_all(&body).unwrap();
    }
    assert!(edited, "{name} was not edited");
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

fn sheet_xml(path: &Path, name: &str) -> String {
    let (_, body) = parts(path)
        .into_iter()
        .find(|(part, _)| part == name)
        .unwrap();
    String::from_utf8(body).unwrap()
}

#[test]
fn a_picture_or_chart_lost_beside_notes_of_zenkai_is_told() {
    for way in WAYS {
        for with_chart in [false, true] {
            let case = format!("{way:?}, chart {with_chart}");
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("book.xlsx");
            let mut source = Source::new();
            let sheet = source.add_worksheet();
            sheet.write_number(0, 0, 1.0).unwrap();
            if with_chart {
                let mut chart = Chart::new(ChartType::Column);
                chart.add_series().set_values("Sheet2!$A$1:$A$1");
                sheet.insert_chart(6, 2, &chart).unwrap();
            } else {
                let picture = Image::new_from_buffer(&PIXEL_PNG).unwrap();
                sheet.insert_image(6, 2, &picture).unwrap();
            }
            for _ in 0..2 {
                let sheet = source.add_worksheet();
                sheet.write_number(0, 0, 2.0).unwrap();
            }
            source.save(&path).unwrap();

            let mut book = open(&path);
            book.add_note(SHEET, at("B2"), None, "new").unwrap();
            assert_eq!(save(&book, &path), [], "{case}");
            assert!(sheet_xml(&path, "xl/worksheets/sheet1.xml").contains("<drawing "));

            let moved = if with_chart { SECOND } else { SHEET };
            book.insert_rows(moved, RowIdx::new(0).unwrap(), 1).unwrap();
            let path = saved_to(&path, way);
            let dropped = save(&book, &path);
            assert!(!sheet_xml(&path, "xl/worksheets/sheet1.xml").contains("<drawing "));
            assert!(
                dropped.contains(&Unsupported::Images) || dropped.contains(&Unsupported::Charts),
                "{case}: {dropped:?}"
            );
            assert!(
                !dropped.contains(&Unsupported::Comments),
                "{case}: {dropped:?}"
            );
            assert_file_holds_the_notes_of(&book, &path, &case);
            assert_eq!(save(&book, &path), [], "{case} told twice");
        }
    }
}

#[test]
fn notes_written_from_a_file_with_an_unknown_layout_are_no_loss() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    sheet.write_string(0, 0, "label").unwrap();
    let note = Note::new("one").add_author_prefix(false);
    sheet.insert_note(2, 0, &note).unwrap();
    for _ in 0..2 {
        source.add_worksheet().write_number(0, 0, 2.0).unwrap();
    }
    source.save(&path).unwrap();
    edit_part(&path, "xl/sharedStrings.xml", |xml| {
        xml.replace("<t>label</t>", "<t><![CDATA[label]]></t>")
    });
    let book = open(&path);
    assert_eq!(texts(&book, SHEET), [("A3".to_string(), "one".to_string())]);
    let dropped = save(&book, &path);
    assert!(!dropped.contains(&Unsupported::Comments), "{dropped:?}");
    assert_file_holds_the_notes_of(&book, &path, "unknown layout");
}

#[test]
fn notes_taken_to_other_parts_lose_no_image() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    sheet.add_table(5, 0, 7, 1, &Table::new()).unwrap();
    let note = Note::new("one").add_author_prefix(false);
    sheet.insert_note(2, 0, &note).unwrap();
    for _ in 0..2 {
        source.add_worksheet().write_number(0, 0, 2.0).unwrap();
    }
    source.save(&path).unwrap();
    let mut book = open(&path);
    book.set_input(SHEET, at("A6"), "").unwrap();
    let dropped = save(&book, &path);
    assert!(!dropped.contains(&Unsupported::Images), "{dropped:?}");
    assert!(!dropped.contains(&Unsupported::Comments), "{dropped:?}");
    assert_file_holds_the_notes_of(&book, &path, "header written over");
}

// Returns how many shapes the drawings hold.
fn assert_shape_ids_apart(path: &Path, case: &str) -> usize {
    let mut ids = HashSet::new();
    for (name, body) in parts(path) {
        if !name.ends_with(".vml") {
            continue;
        }
        let text = String::from_utf8(body).unwrap();
        let document = roxmltree::Document::parse(&text).unwrap();
        let block: u32 = document
            .descendants()
            .find(|node| node.tag_name().name() == "idmap")
            .and_then(|node| node.attribute("data"))
            .unwrap()
            .parse()
            .unwrap();
        for shape in document
            .descendants()
            .filter(|node| node.tag_name().name() == "shape")
        {
            let id = shape.attribute("id").unwrap();
            let number: u32 = id.strip_prefix("_x0000_s").unwrap().parse().unwrap();
            assert_eq!(number / 1024, block, "{case} {name} {id}");
            assert!(ids.insert(number), "{case} {name} repeats {id}");
        }
    }
    ids.len()
}

#[test]
fn the_shapes_of_each_new_drawing_have_ids_of_their_own() {
    for way in WAYS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        plain_xlsx(&path, 3);
        let mut book = open(&path);
        for sheet in [SHEET, SECOND, THIRD] {
            for cell in ["A1", "B2"] {
                book.add_note(sheet, at(cell), None, "new").unwrap();
            }
        }
        let path = saved_to(&path, way);
        save_over(&book, &path);
        book.add_note(SHEET, at("C3"), None, "later").unwrap();
        save_over(&book, &path);
        assert_eq!(assert_shape_ids_apart(&path, &format!("{way:?}")), 7);
    }
}

#[test]
fn a_new_drawing_takes_no_shape_ids_of_one_in_the_file() {
    for way in WAYS {
        for block in [1, 2] {
            let case = format!("{way:?}, block {block}");
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("book.xlsx");
            let mut source = Source::new();
            source.add_worksheet().write_number(0, 0, 1.0).unwrap();
            let sheet = source.add_worksheet();
            let note = Note::new("two").add_author_prefix(false);
            sheet.insert_note(2, 0, &note).unwrap();
            source.add_worksheet().write_number(0, 0, 3.0).unwrap();
            source.save(&path).unwrap();
            if block == 2 {
                edit_part(&path, "xl/drawings/vmlDrawing1.vml", |vml| {
                    vml.replace(r#"data="1""#, r#"data="2""#)
                        .replace("_x0000_s1025", "_x0000_s2049")
                });
            }
            let mut book = open(&path);
            for sheet in [SHEET, THIRD] {
                book.add_note(sheet, at("B2"), None, "new").unwrap();
            }
            let path = saved_to(&path, way);
            save_over(&book, &path);
            assert_eq!(assert_shape_ids_apart(&path, &case), 3, "{case}");
            assert_file_holds_the_notes_of(&book, &path, &case);
        }
    }
}

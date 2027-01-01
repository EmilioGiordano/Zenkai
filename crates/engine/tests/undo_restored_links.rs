// Spec: a save warns before losing content. An undo after a save that left out charts, images
// or notes brings them back in the workbook, not in the file, so the next save must say again
// that it cannot write them.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Chart, ChartType, Image, Note, Table, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, RowIdx, SheetId};

mod support;
use support::pixel_png::PIXEL_PNG;

const DRAWN: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);

#[derive(Clone, Copy, Debug)]
enum Drawn {
    Chart,
    Image,
    ImageAndNote,
}

impl Drawn {
    fn kinds(self) -> &'static [Unsupported] {
        match self {
            Drawn::Chart => &[Unsupported::Charts],
            Drawn::Image => &[Unsupported::Images],
            Drawn::ImageAndNote => &[Unsupported::Images, Unsupported::Comments],
        }
    }
}

fn workbook_with(dir: &Path, drawn: Drawn) -> PathBuf {
    let path = dir.join(format!("{drawn:?}.xlsx"));
    let mut book = Source::new();
    let sheet = book.add_worksheet().set_name("Drawn").unwrap();
    for row in 0..4 {
        sheet.write_number(row, 0, f64::from(row)).unwrap();
    }
    if let Drawn::Chart = drawn {
        let mut chart = Chart::new(ChartType::Column);
        chart.add_series().set_values("Drawn!$A$1:$A$4");
        sheet.insert_chart(6, 2, &chart).unwrap();
    } else {
        let image = Image::new_from_buffer(&PIXEL_PNG).unwrap();
        sheet.insert_image(6, 2, &image).unwrap();
    }
    if let Drawn::ImageAndNote = drawn {
        sheet.insert_note(1, 0, &Note::new("a note")).unwrap();
    }
    let other = book.add_worksheet().set_name("Other").unwrap();
    other.write_number(0, 0, 1.0).unwrap();
    book.save(&path).unwrap();
    path
}

fn tables_of_first_sheet(path: &Path) -> usize {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut sheet = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut sheet)
        .unwrap();
    sheet.matches("<tablePart ").count()
}

// A form control hangs from a relationship of a type the reader does not list, and then what
// else the sheet points at is not known.
fn add_a_control(path: &Path) {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut parts = Vec::new();
    for index in 0..archive.len() {
        let mut part = archive.by_index(index).unwrap();
        let mut bytes = Vec::new();
        part.read_to_end(&mut bytes).unwrap();
        parts.push((part.name().to_string(), bytes));
    }
    drop(archive);
    let (_, links) = parts
        .iter_mut()
        .find(|(name, _)| name == "xl/worksheets/_rels/sheet1.xml.rels")
        .unwrap();
    let control = r#"<Relationship Id="rId99" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/ctrlProp" Target="../ctrlProps/ctrlProp1.xml"/></Relationships>"#;
    let text = String::from_utf8(links.clone()).unwrap();
    assert!(text.contains("</Relationships>"), "{text}");
    *links = text.replace("</Relationships>", control).into_bytes();
    let properties = r#"<formControlPr xmlns="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" objectType="Button"/>"#;
    parts.push((
        "xl/ctrlProps/ctrlProp1.xml".to_string(),
        properties.as_bytes().to_vec(),
    ));
    let mut out = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, bytes) in parts {
        out.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        out.write_all(&bytes).unwrap();
    }
    out.finish().unwrap();
}

// The parts of a chart stay in the file, so only the sheet tells whether it still shows it.
fn drawn_sheet(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

// Notes alone can be written again, and then there is nothing to tell of them.
fn assert_save_tells(book: &Workbook, path: &Path, drawn: Drawn, when: &str) {
    let dropped = save(book, path);
    for kind in drawn.kinds() {
        let told = dropped.contains(kind);
        let written = *kind == Unsupported::Comments && holds_its_note(path);
        assert_ne!(told, written, "{drawn:?} {kind:?} {when}: {dropped:?}");
    }
}

fn holds_its_note(path: &Path) -> bool {
    let book = open_xlsx(path).unwrap().workbook;
    !book.cell_notes(DRAWN).unwrap().is_empty()
}

#[test]
fn what_an_undo_brings_back_after_a_save_left_it_out_is_told_again() {
    let dir = tempfile::tempdir().unwrap();
    for drawn in [Drawn::Chart, Drawn::Image, Drawn::ImageAndNote] {
        let path = workbook_with(dir.path(), drawn);
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.insert_rows(DRAWN, RowIdx::new(1).unwrap(), 1).unwrap();
        assert_save_tells(&book, &path, drawn, "after the move");
        book.undo().unwrap();
        assert_save_tells(&book, &path, drawn, "after the undo");
    }
}

#[test]
fn a_chart_a_move_on_another_sheet_left_out_is_told_again_after_an_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = workbook_with(dir.path(), Drawn::Chart);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_rows(OTHER, RowIdx::new(0).unwrap(), 1).unwrap();
    assert_save_tells(&book, &path, Drawn::Chart, "after the move");
    book.undo().unwrap();
    assert_save_tells(&book, &path, Drawn::Chart, "after the undo");
}

#[test]
fn an_undo_before_any_save_loses_nothing_and_tells_nothing() {
    let dir = tempfile::tempdir().unwrap();
    for drawn in [Drawn::Chart, Drawn::Image, Drawn::ImageAndNote] {
        let path = workbook_with(dir.path(), drawn);
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.insert_rows(DRAWN, RowIdx::new(1).unwrap(), 1).unwrap();
        book.undo().unwrap();
        book.set_input(DRAWN, CellPos::parse_a1("D1").unwrap(), "5")
            .unwrap();
        let dropped = save(&book, &path);
        assert!(dropped.is_empty(), "{drawn:?}: {dropped:?}");
        let reopened = open_xlsx(&path).unwrap();
        for kind in drawn.kinds() {
            assert!(reopened.unsupported.contains(kind), "{drawn:?}");
        }
    }
}

#[test]
fn an_undo_beside_a_form_control_tells_everything_the_sheet_points_at() {
    let dir = tempfile::tempdir().unwrap();
    for drawn in [Drawn::Chart, Drawn::ImageAndNote] {
        let path = workbook_with(dir.path(), drawn);
        add_a_control(&path);
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.insert_rows(DRAWN, RowIdx::new(1).unwrap(), 1).unwrap();
        assert_save_tells(&book, &path, drawn, "after the move");
        book.undo().unwrap();
        assert_save_tells(&book, &path, drawn, "after the undo");
    }
}

#[test]
fn what_an_undo_brings_back_is_told_once_and_not_after_a_redo() {
    let dir = tempfile::tempdir().unwrap();
    for drawn in [Drawn::Chart, Drawn::Image, Drawn::ImageAndNote] {
        let path = workbook_with(dir.path(), drawn);
        assert!(drawn_sheet(&path).contains("rawing "), "{drawn:?}");
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.insert_rows(DRAWN, RowIdx::new(1).unwrap(), 1).unwrap();
        save(&book, &path);
        book.undo().unwrap();
        book.redo().unwrap();
        let dropped = save(&book, &path);
        assert!(dropped.is_empty(), "{drawn:?} redone: {dropped:?}");

        book.undo().unwrap();
        assert_save_tells(&book, &path, drawn, "after the undo");
        let sheet = drawn_sheet(&path);
        assert!(!sheet.contains("<drawing "), "{drawn:?} written: {sheet}");
        let dropped = save(&book, &path);
        assert!(dropped.is_empty(), "{drawn:?} told twice: {dropped:?}");
    }
}

// Saving as .xlsm writes every part again, so nothing the file holds of the sheet is left.
#[test]
fn a_deleted_sheet_an_undo_brings_back_is_told_once() {
    let dir = tempfile::tempdir().unwrap();
    for drawn in [Drawn::Chart, Drawn::Image, Drawn::ImageAndNote] {
        let path = workbook_with(dir.path(), drawn);
        let mut book = open_xlsx(&path).unwrap().workbook;
        let whole = path.with_extension("xlsm");
        book.delete_sheet(DRAWN).unwrap();
        save(&book, &whole);
        book.undo().unwrap();
        assert_save_tells(&book, &whole, drawn, "after the undo");
        let dropped = save(&book, &whole);
        assert!(dropped.is_empty(), "{drawn:?} told twice: {dropped:?}");
    }
}

// A save that copies the parts of an .xlsx does not bring the table back, one that writes every
// part does.
#[test]
fn a_table_of_a_deleted_sheet_an_undo_brings_back_is_told_once_or_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet().set_name("Drawn").unwrap();
    for row in 1..4 {
        sheet.write_number(row, 0, f64::from(row)).unwrap();
    }
    sheet.add_table(0, 0, 3, 1, &Table::new()).unwrap();
    source.add_worksheet().set_name("Other").unwrap();
    source.save(&path).unwrap();

    let told = [Unsupported::Tables];
    for (extension, told, written) in [("xlsx", &told[..], 0), ("xlsm", &[][..], 1)] {
        let mut book = open_xlsx(&path).unwrap().workbook;
        let saved = dir.path().join("saved").with_extension(extension);
        std::fs::copy(&path, &saved).unwrap();
        book.delete_sheet(DRAWN).unwrap();
        save(&book, &saved);
        book.undo().unwrap();
        for told in [told, &[][..]] {
            assert_eq!(save(&book, &saved), told, "{extension}");
            let tables = tables_of_first_sheet(&saved);
            assert_eq!(tables, written, "{extension}");
        }
    }
}

#[test]
fn undoing_a_deletion_before_any_save_loses_nothing_and_tells_nothing() {
    let dir = tempfile::tempdir().unwrap();
    for drawn in [Drawn::Chart, Drawn::Image, Drawn::ImageAndNote] {
        let path = workbook_with(dir.path(), drawn);
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.delete_sheet(DRAWN).unwrap();
        book.undo().unwrap();
        book.set_input(DRAWN, CellPos::parse_a1("D1").unwrap(), "5")
            .unwrap();
        let dropped = save(&book, &path);
        assert!(dropped.is_empty(), "{drawn:?}: {dropped:?}");
        assert!(drawn_sheet(&path).contains("rawing "), "{drawn:?}");
    }
}

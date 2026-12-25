// Spec: a save warns before losing content. An undo after a save that left out charts, images
// or notes brings them back in the workbook, not in the file, so the next save must say again
// that it cannot write them.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Chart, ChartType, Image, Note, Workbook as Source};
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

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

fn assert_tells(dropped: &[Unsupported], drawn: Drawn, when: &str) {
    for kind in drawn.kinds() {
        assert!(dropped.contains(kind), "{drawn:?} {when}: {dropped:?}");
    }
}

#[test]
fn what_an_undo_brings_back_after_a_save_left_it_out_is_told_again() {
    let dir = tempfile::tempdir().unwrap();
    for drawn in [Drawn::Chart, Drawn::Image, Drawn::ImageAndNote] {
        let path = workbook_with(dir.path(), drawn);
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.insert_rows(DRAWN, RowIdx::new(1).unwrap(), 1).unwrap();
        assert_tells(&save(&book, &path), drawn, "after the move");
        book.undo().unwrap();
        assert_tells(&save(&book, &path), drawn, "after the undo");
    }
}

#[test]
fn a_chart_a_move_on_another_sheet_left_out_is_told_again_after_an_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = workbook_with(dir.path(), Drawn::Chart);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_rows(OTHER, RowIdx::new(0).unwrap(), 1).unwrap();
    assert_tells(&save(&book, &path), Drawn::Chart, "after the move");
    book.undo().unwrap();
    assert_tells(&save(&book, &path), Drawn::Chart, "after the undo");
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

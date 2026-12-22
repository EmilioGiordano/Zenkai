// Each sheet opens at the zoom its file holds, keeps its own while the workbook is open, and a
// save writes the zooms that changed in place, leaving every other byte of the sheet alone.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::{Sparkline, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId, SheetZoom};

const PLAIN: SheetId = SheetId(0);
const DETAIL: SheetId = SheetId(1);
const PAGES: SheetId = SheetId(2);
const DETAIL_PART: &str = "xl/worksheets/sheet2.xml";
const PAGES_PART: &str = "xl/worksheets/sheet3.xml";
const PARTS: [&str; 3] = ["xl/worksheets/sheet1.xml", DETAIL_PART, PAGES_PART];

fn zoom(percent: u16) -> SheetZoom {
    SheetZoom::new(percent).unwrap()
}

fn set(book: &mut Workbook, sheet: SheetId, percent: u16) {
    let key = book.sheet_key(sheet).unwrap();
    book.set_zoom(key, zoom(percent));
}

// The second sheet holds a sparkline, which a sheet written whole does not keep byte for byte.
fn source(path: &Path) {
    let mut book = Source::new();
    book.add_worksheet().write_string(0, 0, "plain").unwrap();
    let detail = book.add_worksheet();
    for row in 0..200u32 {
        detail.write_number(row, 0, f64::from(row)).unwrap();
    }
    let range = ("Sheet2", 0, 0, 9, 0);
    detail
        .add_sparkline(0, 3, &Sparkline::new().set_range(range))
        .unwrap();
    detail.set_zoom(85);
    let pages = book.add_worksheet();
    pages.write_string(0, 0, "pages").unwrap();
    pages.set_zoom(70);
    pages.set_view_page_layout();
    book.save(path).unwrap();
}

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn edit_part(path: &Path, part: &str, edit: impl Fn(String) -> String) {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        if name == part {
            data = edit(String::from_utf8(data).unwrap()).into_bytes();
        }
        out.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        out.write_all(&data).unwrap();
    }
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

fn zooms(book: &Workbook) -> Vec<u16> {
    book.sheets()
        .iter()
        .map(|sheet| book.zoom(sheet.id).percent())
        .collect()
}

#[test]
fn each_sheet_opens_at_the_zoom_of_its_normal_view() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    for reader in [XlsxReader::IronCalc, XlsxReader::Fast] {
        let opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        assert_eq!(zooms(&opened.workbook), [100, 85, 100]);
    }
}

#[test]
fn the_ends_of_the_range_open_and_an_invalid_zoom_is_100() {
    let dir = tempfile::tempdir().unwrap();
    for (written, opened) in [
        ("10", 10),
        ("400", 400),
        ("9", 100),
        ("0", 100),
        ("401", 100),
        ("70000", 100),
        ("-85", 100),
        ("wide", 100),
        ("", 100),
    ] {
        let path = dir.path().join("book.xlsx");
        source(&path);
        edit_part(&path, DETAIL_PART, |xml| {
            let edited = xml.replace(r#"zoomScale="85""#, &format!(r#"zoomScale="{written}""#));
            assert_ne!(xml, edited);
            edited
        });
        let book = open_xlsx(&path).unwrap().workbook;
        assert_eq!(book.zoom(DETAIL).percent(), opened, "{written}");
    }
}

#[test]
fn a_save_that_touched_no_zoom_leaves_every_sheet_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    let before = PARTS.map(|name| part(&path, name));
    let mut book = open_xlsx(&path).unwrap().workbook;
    set(&mut book, DETAIL, 120);
    set(&mut book, DETAIL, 85);
    save(&book, &path);
    assert_eq!(PARTS.map(|name| part(&path, name)), before);
}

#[test]
fn a_changed_zoom_is_the_only_thing_a_save_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    let [plain, detail, pages] = PARTS.map(|name| part(&path, name));
    let mut book = open_xlsx(&path).unwrap().workbook;
    set(&mut book, DETAIL, 150);
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();

    let expected = detail
        .replace(r#"zoomScale="85""#, r#"zoomScale="150""#)
        .replace(r#"zoomScaleNormal="85""#, r#"zoomScaleNormal="150""#);
    assert_ne!(expected, detail);
    assert_eq!(
        PARTS.map(|name| part(&path, name)),
        [plain, expected.clone(), pages]
    );
    let again = open_xlsx(&path).unwrap().workbook;
    assert_eq!(zooms(&again), [100, 150, 100]);

    save(&book, &path);
    assert_eq!(part(&path, DETAIL_PART), expected);
    set(&mut book, DETAIL, 85);
    save(&book, &path);
    assert_eq!(part(&path, DETAIL_PART), detail);
}

#[test]
fn a_sheet_that_held_no_zoom_gets_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    set(&mut book, PLAIN, 60);
    save(&book, &path);
    assert_eq!(zooms(&open_xlsx(&path).unwrap().workbook), [60, 85, 100]);
}

#[test]
fn a_page_view_keeps_its_own_zoom() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    set(&mut book, PAGES, 130);
    save(&book, &path);
    let xml = part(&path, PAGES_PART);
    for kept in [
        r#"view="pageLayout""#,
        r#"zoomScale="70""#,
        r#"zoomScaleNormal="130""#,
    ] {
        assert!(xml.contains(kept), "{kept}: {xml}");
    }
    assert_eq!(open_xlsx(&path).unwrap().workbook.zoom(PAGES), zoom(130));
}

#[test]
fn an_edit_and_a_zoom_are_saved_together() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let edited = CellPos::parse_a1("A150").unwrap();
    book.set_input(DETAIL, edited, "7.5").unwrap();
    set(&mut book, DETAIL, 40);
    save(&book, &path);
    assert!(part(&path, DETAIL_PART).contains("sparkline"));
    let again = open_xlsx(&path).unwrap().workbook;
    assert_eq!(again.input(DETAIL, edited), "7.5");
    assert_eq!(zooms(&again), [100, 40, 100]);
}

#[test]
fn a_save_that_writes_every_part_writes_the_zooms() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    set(&mut book, PLAIN, 10);
    set(&mut book, DETAIL, 400);
    set(&mut book, PAGES, 55);
    // `from_xlsx_bytes` reads no sheet settings, so the bytes go through the app's open path.
    let whole = dir.path().join("whole.xlsx");
    std::fs::write(&whole, book.to_xlsx().unwrap()).unwrap();
    assert_eq!(zooms(&open_xlsx(&whole).unwrap().workbook), [10, 400, 55]);

    let mut new = Workbook::new_empty().unwrap();
    assert_eq!(zooms(&new), [100]);
    set(&mut new, PLAIN, 175);
    let path = dir.path().join("new.xlsx");
    save(&new, &path);
    assert_eq!(zooms(&open_xlsx(&path).unwrap().workbook), [175]);
    set(&mut new, PLAIN, 90);
    save(&new, &path);
    assert_eq!(zooms(&open_xlsx(&path).unwrap().workbook), [90]);
}

#[test]
fn undo_does_not_see_a_zoom() {
    let mut book = Workbook::new_empty().unwrap();
    let at = CellPos::default();
    book.set_input(PLAIN, at, "1").unwrap();
    let depth = book.undo_depth();
    set(&mut book, PLAIN, 140);
    assert_eq!(book.undo_depth(), depth);
    book.undo().unwrap();
    assert_eq!(book.input(PLAIN, at), "");
    assert_eq!(zooms(&book), [140]);
    set(&mut book, PLAIN, 50);
    book.redo().unwrap();
    assert_eq!(book.input(PLAIN, at), "1");
    assert_eq!(zooms(&book), [50]);
}

#[test]
fn a_copy_of_a_sheet_starts_at_its_zoom_and_then_has_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.duplicate_sheet(DETAIL).unwrap();
    assert_eq!(zooms(&book), [100, 85, 85, 100]);
    set(&mut book, SheetId(2), 30);
    assert_eq!(zooms(&book), [100, 85, 30, 100]);
    save(&book, &path);
    assert_eq!(
        zooms(&open_xlsx(&path).unwrap().workbook),
        [100, 85, 30, 100]
    );
}

#[test]
fn the_zoom_of_a_deleted_sheet_comes_back_with_it_and_never_goes_to_another() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    set(&mut book, PAGES, 130);
    book.delete_sheet(PAGES).unwrap();
    let added = book.add_sheet().unwrap();
    assert_eq!(zooms(&book), [100, 85, 100]);
    set(&mut book, added, 250);
    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(zooms(&book), [100, 85, 130]);
    book.redo().unwrap();
    book.redo().unwrap();
    assert_eq!(zooms(&book), [100, 85, 250]);
    book.undo().unwrap();
    book.add_sheet().unwrap();
    assert_eq!(zooms(&book), [100, 85, 100]);
}

#[test]
fn a_zoom_follows_a_sheet_that_moves() {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    set(&mut book, SheetId(1), 70);
    book.move_sheet(SheetId(1), 0).unwrap();
    assert_eq!(zooms(&book), [70, 100]);
    book.undo().unwrap();
    assert_eq!(zooms(&book), [100, 70]);
}

#[test]
fn a_hibernated_workbook_wakes_with_its_zooms_and_saves_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    source(&path);
    let mut book = open_xlsx(&path).unwrap().workbook;
    set(&mut book, DETAIL, 35);
    let dump = dir.path().join("book.zkh");
    let kept = book.hibernate(&dump).unwrap();
    drop(book);
    let woken = Workbook::wake(&dump, &kept).unwrap();
    assert_eq!(zooms(&woken), [100, 35, 100]);
    save(&woken, &path);
    assert_eq!(zooms(&open_xlsx(&path).unwrap().workbook), [100, 35, 100]);
}

#[derive(Clone, Debug)]
enum Step {
    Zoom(u32, u16),
    Type(u32, i64, u8),
    Duplicate(u32),
    Undo,
    Redo,
    Save,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => (0..3u32, 10..=400u16).prop_map(|(sheet, percent)| Step::Zoom(sheet, percent)),
        3 => (0..3u32, 0..200i64, any::<u8>())
            .prop_map(|(sheet, row, value)| Step::Type(sheet, row, value)),
        1 => (0..3u32).prop_map(Step::Duplicate),
        2 => Just(Step::Undo),
        1 => Just(Step::Redo),
        2 => Just(Step::Save),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn a_saved_file_reopens_with_the_zooms_and_cells_on_screen(
        steps in proptest::collection::vec(step(), 1..14)
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        source(&path);
        let mut book = open_xlsx(&path).unwrap().workbook;
        for step in steps.into_iter().chain([Step::Save]) {
            match step {
                Step::Zoom(sheet, percent) => set(&mut book, SheetId(sheet), percent),
                Step::Type(sheet, row, value) => {
                    let at = CellPos::new(
                        zenkai_types::RowIdx::clamped(row),
                        zenkai_types::ColIdx::clamped(0),
                    );
                    book.set_input(SheetId(sheet), at, &value.to_string()).unwrap();
                }
                Step::Duplicate(sheet) => book.duplicate_sheet(SheetId(sheet)).unwrap(),
                Step::Undo => book.undo().unwrap(),
                Step::Redo => book.redo().unwrap(),
                Step::Save => {
                    save(&book, &path);
                    let again = open_xlsx(&path).unwrap().workbook;
                    prop_assert_eq!(zooms(&again), zooms(&book));
                    for sheet in book.sheets() {
                        prop_assert_eq!(
                            again.filled_cells(sheet.id),
                            book.filled_cells(sheet.id)
                        );
                    }
                }
            }
        }
    }
}

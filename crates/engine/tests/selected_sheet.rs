// Spec: a workbook opens on the sheet its file has in front, as in Excel, and a save leaves in
// front the one on screen, without losing or rewriting anything else for it.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Chart, ChartType, Sparkline, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, ColIdx, SheetId};

const READERS: [XlsxReader; 2] = [XlsxReader::IronCalc, XlsxReader::Fast];
const WORKBOOK_PART: &str = "xl/workbook.xml";
const CHART: &str = "xl/charts/chart1.xml";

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
            let before = String::from_utf8(data).unwrap();
            let after = edit(before.clone());
            assert_ne!(before, after, "{part}");
            data = after.into_bytes();
        }
        out.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        out.write_all(&data).unwrap();
    }
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    open_xlsx_with(path, reader).unwrap().workbook
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

// Sheets One to Four, the first with a chart and a sparkline, saved with Two in front.
fn four_sheets(dir: &Path) -> PathBuf {
    let path = dir.join("book.xlsx");
    let mut book = Source::new();
    let one = book.add_worksheet().set_name("One").unwrap();
    for row in 0..5u32 {
        one.write_number(row, 0, f64::from(row)).unwrap();
    }
    let mut chart = Chart::new(ChartType::Line);
    chart.add_series().set_values("One!$A$1:$A$5");
    one.insert_chart(1, 3, &chart).unwrap();
    let line = Sparkline::new().set_range("One!A1:A5");
    one.add_sparkline(0, 1, &line).unwrap();
    for name in ["Two", "Three", "Four"] {
        let sheet = book.add_worksheet().set_name(name).unwrap();
        sheet.write_string(0, 0, name).unwrap();
    }
    book.worksheet_from_index(1).unwrap().set_active(true);
    book.save(&path).unwrap();
    path
}

// Where each window of the file opens.
fn active(path: &Path) -> Vec<usize> {
    let text = part(path, WORKBOOK_PART);
    let document = roxmltree::Document::parse(&text).unwrap();
    document
        .descendants()
        .filter(|node| {
            node.has_tag_name((
                "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
                "workbookView",
            ))
        })
        .map(|view| view.attribute("activeTab").unwrap_or("0").parse().unwrap())
        .collect()
}

// The worksheet parts, by number, whose tab is selected in the first window.
fn selected(path: &Path, sheets: usize) -> Vec<usize> {
    let is_selected = |number: &usize| {
        let text = part(path, &format!("xl/worksheets/sheet{number}.xml"));
        let document = roxmltree::Document::parse(&text).unwrap();
        document.descendants().any(|node| {
            node.tag_name().name() == "sheetView"
                && node.attribute("workbookViewId") == Some("0")
                && node.attribute("tabSelected") == Some("1")
        })
    };
    (1..=sheets).filter(is_selected).collect()
}

// The sheet in front of the workbook, told by a copy that writes every part.
fn front_of(book: &Workbook, dir: &Path) -> usize {
    let copy = dir.join("front.xlsx");
    std::fs::write(&copy, book.to_xlsx().unwrap()).unwrap();
    active(&copy)[0]
}

#[test]
fn a_file_with_grouped_sheets_opens_on_the_one_in_front() {
    let dir = tempfile::tempdir().unwrap();
    let path = four_sheets(dir.path());
    for sheet in ["xl/worksheets/sheet3.xml", "xl/worksheets/sheet4.xml"] {
        edit_part(&path, sheet, |xml| {
            xml.replace("<sheetView ", "<sheetView tabSelected=\"1\" ")
        });
    }
    for reader in READERS {
        let book = open(&path, reader);
        assert_eq!(front_of(&book, dir.path()), 1, "{reader:?}");
    }
}

#[test]
fn a_hidden_sheet_in_front_gives_its_place_to_a_visible_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = four_sheets(dir.path());
    edit_part(&path, WORKBOOK_PART, |xml| {
        xml.replace("name=\"Two\"", "name=\"Two\" state=\"hidden\"")
    });
    for reader in READERS {
        let book = open(&path, reader);
        assert_eq!(front_of(&book, dir.path()), 0, "{reader:?}");
    }
}

#[test]
fn a_save_leaves_in_front_the_sheet_on_screen() {
    let dir = tempfile::tempdir().unwrap();
    for with_an_edit in [true, false] {
        let path = four_sheets(dir.path());
        let (chart, first) = (part(&path, CHART), part(&path, "xl/worksheets/sheet1.xml"));
        let mut book = open(&path, XlsxReader::Fast);
        book.select_sheet(SheetId(3));
        if with_an_edit {
            book.set_input(SheetId(3), CellPos::default(), "edited")
                .unwrap();
        }
        save(&book, &path);
        assert_eq!(active(&path), [3], "{with_an_edit}");
        assert_eq!(selected(&path, 4), [4], "{with_an_edit}");
        assert_eq!(part(&path, CHART), chart);
        assert_eq!(part(&path, "xl/worksheets/sheet1.xml"), first);

        book.select_sheet(SheetId(2));
        save(&book, &path);
        assert_eq!(active(&path), [2], "{with_an_edit}");
        assert_eq!(selected(&path, 4), [3], "{with_an_edit}");
        let reopened = open(&path, XlsxReader::Fast);
        assert_eq!(front_of(&reopened, dir.path()), 2);
    }
}

#[test]
fn a_new_sheet_on_screen_is_in_front_of_the_saved_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = four_sheets(dir.path());
    let mut book = open(&path, XlsxReader::Fast);
    let added = book.add_sheet().unwrap();
    book.select_sheet(added);
    save(&book, &path);
    assert_eq!(active(&path), [4]);
    assert_eq!(selected(&path, 5), [5]);
}

#[test]
fn a_deletion_leaves_in_front_the_sheet_on_screen() {
    let dir = tempfile::tempdir().unwrap();
    let path = four_sheets(dir.path());
    let mut book = open(&path, XlsxReader::Fast);
    book.delete_sheet(SheetId(1)).unwrap();
    book.select_sheet(SheetId(0));
    save(&book, &path);
    assert_eq!(active(&path), [0]);
}

#[test]
fn a_save_without_a_change_of_sheet_leaves_the_tabs_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let path = four_sheets(dir.path());
    let grouped = "xl/worksheets/sheet3.xml";
    edit_part(&path, grouped, |xml| {
        xml.replace("<sheetView ", "<sheetView tabSelected=\"1\" ")
    });
    let mut book = open(&path, XlsxReader::Fast);
    book.select_sheet(SheetId(3));
    book.select_sheet(SheetId(1));
    book.set_input(SheetId(0), CellPos::default(), "8").unwrap();
    save(&book, &path);
    assert_eq!(active(&path), [1]);
    assert_eq!(selected(&path, 4), [2, 3]);
}

#[test]
fn only_the_first_window_follows_the_sheet_on_screen() {
    let dir = tempfile::tempdir().unwrap();
    let path = four_sheets(dir.path());
    edit_part(&path, WORKBOOK_PART, |xml| {
        xml.replace(
            "</bookViews>",
            "<workbookView activeTab=\"2\"/></bookViews>",
        )
    });
    let mut book = open(&path, XlsxReader::Fast);
    book.select_sheet(SheetId(3));
    save(&book, &path);
    assert_eq!(active(&path), [3, 2]);
}

fn chart_sheet_in_front(dir: &Path) -> PathBuf {
    let path = dir.join("chart_sheet.xlsx");
    let mut source = Source::new();
    source.add_worksheet().set_name("Data").unwrap();
    let mut chart = Chart::new(ChartType::Line);
    chart.add_series().set_values("Data!$A$1:$A$3");
    let shown = source.add_chartsheet().set_name("Chart1").unwrap();
    shown.insert_chart(0, 0, &chart).unwrap();
    shown.set_active(true);
    source.add_worksheet().set_name("Other").unwrap();
    source.save(&path).unwrap();
    path
}

// The model holds no chart sheets, so the first worksheet is on screen.
#[test]
fn a_chart_sheet_in_front_stays_there_until_another_sheet_is_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let path = chart_sheet_in_front(dir.path());
    let mut book = open(&path, XlsxReader::Fast);
    book.select_sheet(SheetId(0));
    book.set_input(SheetId(0), CellPos::default(), "8").unwrap();
    save(&book, &path);
    assert_eq!(active(&path), [1]);

    book.select_sheet(SheetId(1));
    save(&book, &path);
    assert_eq!(active(&path), [2]);
    let chart_sheet = part(&path, "xl/chartsheets/sheet1.xml");
    assert!(!chart_sheet.contains("tabSelected=\"1\""), "{chart_sheet}");
    assert!(part(&path, CHART).contains("Data!$A$1:$A$3"));
}

#[test]
fn a_chart_sheet_whose_tab_cannot_be_changed_stays_in_front_and_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = chart_sheet_in_front(dir.path());
    let part_name = "xl/chartsheets/sheet1.xml";
    edit_part(&path, part_name, |xml| {
        xml.replace("<sheetViews>", "<sheetViews><!DOCTYPE x>")
    });
    let held = part(&path, part_name);
    let mut book = open(&path, XlsxReader::Fast);
    book.select_sheet(SheetId(1));
    book.set_input(SheetId(0), CellPos::default(), "8").unwrap();
    save(&book, &path);
    assert_eq!(active(&path), [1]);
    assert_eq!(selected(&path, 2), [0; 0]);
    assert_eq!(part(&path, part_name), held);
}

// The views come after an element the schema puts them before, so the mark of the tab has no place.
#[test]
fn a_tab_with_no_place_in_the_file_fails_no_save_and_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = four_sheets(dir.path());
    edit_part(&path, "xl/worksheets/sheet4.xml", |xml| {
        let start = xml.find("<sheetViews>").unwrap();
        let end = xml.find("</sheetViews>").unwrap() + "</sheetViews>".len();
        let views = xml[start..end].to_string();
        let rest = format!("{}{}", &xml[..start], &xml[end..]);
        rest.replace("<sheetData>", &format!("{views}<sheetData>"))
    });
    let (chart, first) = (part(&path, CHART), part(&path, "xl/worksheets/sheet1.xml"));
    let mut book = open(&path, XlsxReader::Fast);
    book.select_sheet(SheetId(3));
    book.set_input(SheetId(1), CellPos::default(), "edited")
        .unwrap();
    save(&book, &path);
    assert_eq!(active(&path), [1]);
    assert_eq!(selected(&path, 4), [2]);
    assert_eq!(part(&path, CHART), chart);
    assert_eq!(part(&path, "xl/worksheets/sheet1.xml"), first);
    let reopened = open(&path, XlsxReader::Fast);
    assert_eq!(
        reopened.input(SheetId(1), CellPos::default()),
        "edited",
        "the edit is saved"
    );

    // A width has the sheet written whole, which gives its views a place.
    book.set_column_width(SheetId(3), ColIdx::clamped(1), 120.0)
        .unwrap();
    save(&book, &path);
    save(&book, &path);
    assert_eq!(active(&path), [3]);
    assert_eq!(selected(&path, 4), [4]);
}

#[test]
fn a_window_that_names_no_tab_has_the_first_sheet_in_front() {
    let dir = tempfile::tempdir().unwrap();
    let path = four_sheets(dir.path());
    edit_part(&path, WORKBOOK_PART, |xml| {
        xml.replace(" activeTab=\"1\"", "")
    });
    for reader in READERS {
        let book = open(&path, reader);
        assert_eq!(book.selected_sheet(), SheetId(0), "{reader:?}");
    }
}

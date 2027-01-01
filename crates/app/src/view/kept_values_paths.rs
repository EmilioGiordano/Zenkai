use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use gpui_kit::TestAppContext;
use rust_xlsxwriter::Formula;
use zenkai_engine::{Engine, Operation, Workbook};
use zenkai_i18n::t;
use zenkai_types::CellPos;
use zip::write::SimpleFileOptions;

use super::harness::Harness;
use crate::actions::{ApplyPasteSpecial, Copy, PasteSpecial};

fn notices_on_opening(cx: &mut TestAppContext, formulas: &[&str]) -> Vec<String> {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("kept.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    for (row, formula) in (0..).zip(formulas) {
        let formula = Formula::new(*formula).set_result("7");
        sheet.write_formula(row, 0, formula).unwrap();
    }
    source.save(&path).unwrap();
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update_in(|workspace, window, cx| workspace.open_path(path, window, cx));
    app.settle();
    app.notice_texts()
}

#[gpui_kit::test]
fn opening_a_file_tells_how_many_formulas_cannot_be_read(cx: &mut TestAppContext) {
    let notices = notices_on_opening(cx, &["=D1:D2 D2:D3", "=E1:E2 E2:E3", "=1+1"]);
    let told = t!("notice.unparsed_formulas", count = 2);
    assert!(notices.contains(&told), "{notices:?}");
}

#[gpui_kit::test]
fn opening_a_file_counts_the_formulas_that_read_several_sheets(cx: &mut TestAppContext) {
    let notices = notices_on_opening(
        cx,
        &["=SUM(Sheet1:Sheet2!B1)", "=SUM('Sheet1:My Sheet'!B1)"],
    );
    let told = t!("notice.unparsed_formulas", count = 2);
    assert!(notices.contains(&told), "{notices:?}");
}

#[gpui_kit::test]
fn one_notice_tells_of_unknown_functions_and_of_formulas_that_cannot_be_read(
    cx: &mut TestAppContext,
) {
    let notices = notices_on_opening(cx, &["=BDP(1)", "=D1:D2 D2:D3"]);
    let unknown = t!("notice.unknown_functions", names = "BDP");
    let unparsed = t!("notice.unparsed_formulas", count = 1);
    assert!(
        notices.contains(&format!("{unknown} {unparsed}")),
        "{notices:?}"
    );
}

// A1 is 5 and a data table with the results 6 and 9, or 6 alone, is over `range`.
fn open_with_a_data_table<'a>(cx: &'a mut TestAppContext, range: &str) -> Harness<'a> {
    let directory = tempfile::tempdir().unwrap();
    let plain = directory.path().join("plain.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    for (row, column, value) in [(0, 0, 5.0), (3, 2, 6.0), (4, 2, 9.0)] {
        sheet.write_number(row, column, value).unwrap();
    }
    source.save(&plain).unwrap();
    let path = directory.path().join("tables.xlsx");
    with_a_data_table(&plain, &path, range);
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update_in(|workspace, window, cx| workspace.open_path(path, window, cx));
    app.settle();
    app
}

#[gpui_kit::test]
fn opening_a_file_tells_how_many_data_tables_keep_their_values(cx: &mut TestAppContext) {
    let mut app = open_with_a_data_table(cx, "C4:C5");
    let told = t!("notice.data_tables", count = 1);
    let notices = app.notice_texts();
    assert!(notices.contains(&told), "{notices:?}");
}

#[gpui_kit::test]
fn the_formula_of_a_data_table_is_not_entered_by_ctrl_enter(cx: &mut TestAppContext) {
    for (range, selected) in [("C4", "C4"), ("C4:C5", "C4:C5"), ("C4", "C4:D6")] {
        let mut app = open_with_a_data_table(cx, range);
        app.select(selected);
        app.press("f2");
        app.press("ctrl-enter");
        app.press("escape");
        assert_eq!(app.input("C4"), "=TABLE(,A1)", "{range} {selected}");
        let (shown, depth) = app.with_workbook(|book, sheet| {
            let first = CellPos::parse_a1("C4").unwrap();
            (book.cell(sheet, first).text, book.undo_depth())
        });
        assert_eq!((shown.as_str(), depth), ("6", 0), "{range} {selected}");
    }
}

#[gpui_kit::test]
fn paste_special_adds_nothing_to_a_data_table_of_one_cell(cx: &mut TestAppContext) {
    let mut app = open_with_a_data_table(cx, "C4");
    app.select("A1");
    app.dispatch(Copy);
    app.select("C4");
    app.dispatch(PasteSpecial);
    app.update_in_window(|workspace, window, cx| {
        workspace.pick_paste_special_operation(Operation::Add, window, cx);
    });
    app.dispatch(ApplyPasteSpecial);
    assert_eq!(app.input("C4"), "=TABLE(,A1)");
    let told = t!("notice.array_cells_kept").to_string();
    assert!(app.notice_texts().contains(&told));
}

// Writes the first sheet of `from` with a data table over `range`, from C4.
fn with_a_data_table(from: &Path, to: &Path, range: &str) {
    let mut archive = zip::ZipArchive::new(File::open(from).unwrap()).unwrap();
    let mut written = zip::ZipWriter::new(File::create(to).unwrap());
    for index in 0..archive.len() {
        let mut part = archive.by_index(index).unwrap();
        let name = part.name().unwrap().to_string();
        let mut body = String::new();
        part.read_to_string(&mut body).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            let cell = r#"<c r="C4">"#;
            assert!(body.contains(cell), "{body}");
            let table = format!(r#"<f t="dataTable" ref="{range}" dt2D="0" dtr="0" r1="A1"/>"#);
            body = body.replace(cell, &format!("{cell}{table}"));
        }
        written
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        written.write_all(body.as_bytes()).unwrap();
    }
    written.finish().unwrap();
}

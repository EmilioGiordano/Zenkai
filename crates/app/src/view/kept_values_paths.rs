use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use gpui_kit::TestAppContext;
use rust_xlsxwriter::Formula;
use zenkai_engine::Workbook;
use zenkai_i18n::t;
use zip::write::SimpleFileOptions;

use super::harness::Harness;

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

#[gpui_kit::test]
fn opening_a_file_tells_how_many_data_tables_keep_their_values(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let plain = directory.path().join("plain.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    for (row, column, value) in [(0, 0, 5.0), (3, 2, 6.0), (4, 2, 9.0)] {
        sheet.write_number(row, column, value).unwrap();
    }
    source.save(&plain).unwrap();
    let path = directory.path().join("tables.xlsx");
    with_a_data_table(&plain, &path);
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update_in(|workspace, window, cx| workspace.open_path(path, window, cx));
    app.settle();
    let told = t!("notice.data_tables", count = 1);
    let notices = app.notice_texts();
    assert!(notices.contains(&told), "{notices:?}");
}

// Writes the first sheet of `from` with a data table over C4:C5.
fn with_a_data_table(from: &Path, to: &Path) {
    let mut archive = zip::ZipArchive::new(File::open(from).unwrap()).unwrap();
    let mut written = zip::ZipWriter::new(File::create(to).unwrap());
    for index in 0..archive.len() {
        let mut part = archive.by_index(index).unwrap();
        let name = part.name().to_string();
        let mut body = String::new();
        part.read_to_string(&mut body).unwrap();
        if name == "xl/worksheets/sheet1.xml" {
            let cell = r#"<c r="C4">"#;
            assert!(body.contains(cell), "{body}");
            let table = r#"<f t="dataTable" ref="C4:C5" dt2D="0" dtr="0" r1="A1"/>"#;
            body = body.replace(cell, &format!("{cell}{table}"));
        }
        written
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        written.write_all(body.as_bytes()).unwrap();
    }
    written.finish().unwrap();
}

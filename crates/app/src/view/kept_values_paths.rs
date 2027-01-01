use gpui_kit::TestAppContext;
use rust_xlsxwriter::Formula;
use zenkai_engine::Workbook;
use zenkai_i18n::t;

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

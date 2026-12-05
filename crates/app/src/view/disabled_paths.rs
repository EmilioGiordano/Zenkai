use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

use super::dialog_controls::take_disabled_announced;
use super::harness::Harness;
use crate::actions;

fn numbers() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = ["1", "2", ""].iter().map(|n| vec![n.to_string()]).collect();
    book.set_inputs(SheetId(0), CellPos::default(), &rows)
        .unwrap();
    book
}

// The controls a frame announced as disabled: the accessibility tree is not built under
// test, so this counts what render asked for.
fn announced(app: &mut Harness<'_>) -> usize {
    take_disabled_announced();
    app.settle();
    take_disabled_announced()
}

#[gpui_kit::test]
fn paste_special_after_a_copy_announces_nothing(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.select("A1:A2");
    app.dispatch(actions::Copy);
    app.dispatch(actions::PasteSpecial);
    assert_eq!(announced(&mut app), 0);
}

#[gpui_kit::test]
fn paste_special_after_a_cut_announces_its_unavailable_options_and_checks(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.select("A1:A2");
    app.dispatch(actions::Cut);
    app.dispatch(actions::PasteSpecial);
    assert!(announced(&mut app) > 0);
}

#[gpui_kit::test]
fn the_wizard_announces_the_back_button_on_the_first_step_and_the_next_one_on_the_last(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    app.select("A1:A3");
    app.dispatch(actions::TextToColumns);
    assert!(announced(&mut app) > 0, "Back on step one");
    app.dispatch(actions::TextToColumnsNext);
    assert_eq!(announced(&mut app), 0, "both buttons work on step two");
    app.dispatch(actions::TextToColumnsNext);
    assert!(announced(&mut app) > 0, "Next on step three");
}

#[gpui_kit::test]
fn series_announces_the_date_unit_group_while_the_type_is_not_a_date(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, numbers());
    app.select("A1:A3");
    app.dispatch(actions::FillSeries);
    assert!(announced(&mut app) > 0);
}

#[gpui_kit::test]
fn the_wizard_announces_the_date_order_only_while_the_column_is_not_a_date(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, numbers());
    app.select("A1:A3");
    app.dispatch(actions::TextToColumns);
    app.dispatch(actions::TextToColumnsNext);
    app.dispatch(actions::TextToColumnsNext);
    let general = announced(&mut app);
    app.dispatch(actions::TextToColumnsFormatDate);
    let date = announced(&mut app);
    assert_eq!(
        general,
        date + 1,
        "the date order is announced only for a general column"
    );
}

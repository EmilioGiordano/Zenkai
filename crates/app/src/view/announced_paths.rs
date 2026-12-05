use gpui_kit::TestAppContext;
use zenkai_engine::Workbook;

use super::dialog_controls::take_toggles_announced;
use super::harness::Harness;
use crate::actions;
use crate::format_category::FormatCategory;

fn announced_categories(app: &mut Harness<'_>) -> Vec<bool> {
    take_toggles_announced();
    app.settle();
    let frame = take_toggles_announced();
    frame[frame.len() - FormatCategory::ALL.len()..].to_vec()
}

fn chosen(category: FormatCategory) -> Vec<bool> {
    FormatCategory::ALL.map(|row| row == category).to_vec()
}

#[gpui_kit::test]
fn the_format_cells_categories_announce_which_one_is_selected(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select("A1");
    app.dispatch(actions::FormatCells);
    assert_eq!(
        announced_categories(&mut app),
        chosen(FormatCategory::General)
    );
    app.update_in(|workspace, window, cx| {
        let dialog = workspace
            .format_dialog
            .as_ref()
            .expect("the dialog is open");
        dialog
            .code
            .update(cx, |code, cx| code.set_value("0.00%", window, cx));
    });
    app.settle();
    assert_eq!(
        announced_categories(&mut app),
        chosen(FormatCategory::Percentage)
    );
}

use gpui_kit::TestAppContext;
use zenkai_engine::Workbook;

use super::harness::Harness;

#[gpui_kit::test]
fn the_chat_of_a_test_leaves_the_history_of_the_user_alone(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let panel = app.update_in(|workspace, window, cx| workspace.chat_panel(window, cx));
    app.settle();
    assert!(!app.update(|_, cx| panel.read(cx).writes_history()));
}

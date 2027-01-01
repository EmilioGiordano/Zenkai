use gpui_kit::{AppContext as _, TestAppContext};
use zenkai_engine::Workbook;

use super::harness::Harness;
use crate::chat::ChatPanel;

#[gpui_kit::test]
fn the_chat_of_a_test_leaves_the_history_of_the_user_alone(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let panel = app.update_in(|workspace, window, cx| workspace.chat_panel(window, cx));
    app.settle();
    assert!(!app.update(|_, cx| panel.read(cx).writes_history()));
}

#[gpui_kit::test]
fn the_chat_reads_and_writes_the_history_file_it_is_given(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("chat-history.json");
    std::fs::write(&path, "{ damaged").unwrap();
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let given = path.clone();
    let panel = app.update_in(|workspace, window, cx| {
        let this = cx.weak_entity();
        let endpoint = workspace.agent.endpoint();
        cx.new(|cx| ChatPanel::new(this, endpoint, Some(given), window, cx))
    });
    app.settle();
    assert!(!path.exists());
    assert!(path.with_extension("json.bak").exists());
    assert!(app.update(|_, cx| panel.read(cx).writes_history()));
}

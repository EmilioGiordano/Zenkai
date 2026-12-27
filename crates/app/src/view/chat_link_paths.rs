use gpui_kit::TestAppContext;
use zenkai_engine::Workbook;
use zenkai_i18n::t;

use super::harness::Harness;
use crate::markdown_links::shown_target;

// The whole answer is the link, long enough to be under its middle.
fn click_a_link_of_the_agent<'a>(cx: &'a mut TestAppContext, url: &str) -> Harness<'a> {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update_in_window(|workspace, window, cx| {
        let panel = workspace.chat_panel(window, cx);
        workspace.chat.open = true;
        let answer = format!("[{}]({url})", "report ".repeat(120).trim_end());
        panel.update(cx, |panel, cx| panel.answer_in_test(&answer, cx));
        cx.notify();
    });
    // The answer is handed to the text view in the frame after its first one.
    app.update_in_window(|_, window, cx| window.simulate_next_frame(cx));
    app.click_center("chat-answer");
    app
}

#[gpui_kit::test]
fn a_link_of_the_agent_that_is_not_for_zenkai_is_refused(cx: &mut TestAppContext) {
    for url in [
        "file:///C:/none/report.txt",
        "//localhost/none/report.xlsx",
        "https:evil.example/a://bank.com",
        "report.xlsx",
        "mailto:someone@example.com",
    ] {
        let mut app = click_a_link_of_the_agent(cx, url);
        assert_eq!(app.opened_url(), None, "{url}");
        let refused = t!("markdown.link.refused", target = shown_target(url)).to_string();
        assert!(app.notice_texts().contains(&refused), "{url}");
    }
}

#[gpui_kit::test]
fn a_web_link_of_the_agent_asks_first(cx: &mut TestAppContext) {
    let url = "https://example.com/report";
    let mut app = click_a_link_of_the_agent(cx, url);
    assert_eq!(app.opened_url(), None);
    app.answer_prompt(&t!("button.cancel"));
    assert_eq!(app.opened_url(), None);
    app.click_center("chat-answer");
    app.answer_prompt(&t!("markdown.link.open_browser"));
    assert_eq!(app.opened_url().as_deref(), Some(url));
}

#[gpui_kit::test]
fn a_workbook_linked_by_the_agent_opens_in_zenkai(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    source.add_worksheet();
    source.save(&path).unwrap();
    let url = path.to_str().unwrap().replace('\\', "/");
    let mut app = click_a_link_of_the_agent(cx, &url);
    for _ in 0..5 {
        app.settle();
    }
    assert_eq!(app.opened_url(), None);
    let shown = app.update(|workspace, _| workspace.documents.active().unwrap().path.clone());
    assert_eq!(shown.as_deref(), Some(path.as_path()));
}

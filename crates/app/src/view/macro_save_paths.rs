// Spec: the question before a save that leaves the macros out names what else that save drops,
// the same as the notice after it (#1194).
use std::fs::OpenOptions;
use std::path::Path;

use gpui_kit::TestAppContext;
use rust_xlsxwriter::{Note, Workbook as Source};
use zenkai_engine::{Unsupported, Workbook};
use zenkai_i18n::t;

use super::harness::Harness;
use crate::actions;
use crate::document;

#[derive(PartialEq, Eq)]
enum Beside {
    Link,
    Macros,
}

// The file has a note, and a link or macros beside it. Zenkai finds macros by the name of their
// part.
fn opened<'a>(path: &Path, beside: Beside, cx: &'a mut TestAppContext) -> Harness<'a> {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    sheet.write_string(0, 0, "text").unwrap();
    sheet.insert_note(0, 0, &Note::new("kept")).unwrap();
    if beside == Beside::Link {
        sheet.write_url(1, 0, "https://example.com/").unwrap();
    }
    source.save(path).unwrap();
    if beside == Beside::Macros {
        let file = OpenOptions::new().read(true).write(true).open(path);
        let mut file = zip::ZipWriter::new_append(file.unwrap()).unwrap();
        let options = zip::write::SimpleFileOptions::default();
        file.start_file("xl/vbaProject.bin", options).unwrap();
        file.finish().unwrap();
    }
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let path = path.to_path_buf();
    app.update_in(|workspace, window, cx| workspace.open_path(path, window, cx));
    app.settle();
    assert_eq!(app.input("A1"), "text");
    app
}

fn detail(app: &Harness<'_>) -> String {
    let (title, detail) = app.question().expect("the app asks before the save");
    assert_eq!(title, t!("save.cannot_save_title"));
    detail
}

#[gpui_kit::test]
fn the_question_names_what_the_notice_names_after_the_save(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = opened(&dir.path().join("book.xlsm"), Beside::Link, cx);
    app.dispatch(actions::Save);
    let list = document::labels(&[Unsupported::Hyperlinks]);
    let also_lost = t!("save.also_lost", list = list);
    let expected = format!("{} {also_lost}", t!("save.macros_detail"));
    assert_eq!(detail(&app), expected);

    app.answer_prompt(t!("button.save_as"));
    app.choose_new_path(&dir.path().join("copy.xlsx"));
    let told = t!("notice.copy_lacks", list = list);
    let notices = app.notice_texts();
    assert!(notices.contains(&told), "{notices:?}");
}

#[gpui_kit::test]
fn a_file_that_loses_only_its_macros_is_told_so_each_time(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = opened(&dir.path().join("book.xlsm"), Beside::Macros, cx);
    for _ in 0..2 {
        app.dispatch(actions::Save);
        assert_eq!(detail(&app), t!("save.macros_detail"));
        app.answer_prompt(t!("button.cancel"));
        assert!(app.question().is_none());
    }
}

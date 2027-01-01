use gpui_kit::{BorrowAppContext, Bounds, Pixels, TestAppContext, px};
use zenkai_agent::preferences::InterfaceScale;
use zenkai_engine::{Engine, Workbook};

use super::harness::Harness;
use crate::interface_scale;
use crate::updates::{Note, Notes, Updates, Version};

const PREVIEW_WIDTH: f32 = 860.0;

fn notes_shown(cx: &mut TestAppContext) -> Harness<'_> {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.update_in(|workspace, window, cx| {
        cx.update_global::<Updates, _>(|updates, _| {
            updates.load_notes(Notes::from_releases(vec![Note {
                version: Version::parse_bare("99.0.0").unwrap(),
                published: None,
                body: Some("A note\n\n```\nsome code\n```".to_string()),
            }]))
        });
        workspace.show_whats_new(window, cx);
    });
    for _ in 0..5 {
        app.settle();
    }
    app
}

fn drawn(app: &mut Harness<'_>, selector: &'static str) -> Bounds<Pixels> {
    app.drawn_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

fn assert_column(app: &mut Harness<'_>, width: f32) {
    let tab = drawn(app, "whats-new-scroll");
    let column = drawn(app, "whats-new-column");
    assert!(
        (column.size.width - px(width)).abs() < px(1.0),
        "{column:?} is not {width} wide in {tab:?}"
    );
    assert!(
        (column.center().x - tab.center().x).abs() < px(1.0),
        "{column:?} is not centred in {tab:?}"
    );
}

fn at_150_percent(app: &mut Harness<'_>) {
    let scale = InterfaceScale::from_percent(150);
    app.update_app(|cx| interface_scale::show_for_test(scale, cx));
}

#[gpui_kit::test]
fn the_notes_are_as_wide_as_a_markdown_preview_in_a_wide_window(cx: &mut TestAppContext) {
    let mut app = notes_shown(cx);
    app.resize(1800.0, 800.0);
    assert_column(&mut app, PREVIEW_WIDTH);
}

#[gpui_kit::test]
fn the_notes_take_all_of_a_tab_narrower_than_their_line(cx: &mut TestAppContext) {
    let mut app = notes_shown(cx);
    app.resize(760.0, 800.0);
    let tab = f32::from(drawn(&mut app, "whats-new-scroll").size.width);
    assert!(tab < PREVIEW_WIDTH, "{tab}");
    assert_column(&mut app, tab);
}

#[gpui_kit::test]
fn a_larger_interface_grows_the_text_of_the_notes_with_their_column(cx: &mut TestAppContext) {
    let mut app = notes_shown(cx);
    app.resize(2200.0, 1000.0);
    let before = drawn(&mut app, "whats-new-text-0").size.height;
    at_150_percent(&mut app);
    app.resize(2200.0, 1001.0);
    assert_column(&mut app, PREVIEW_WIDTH * 1.5);
    let after = drawn(&mut app, "whats-new-text-0").size.height;
    assert!(
        (after - before * 1.5).abs() < px(3.0),
        "{before:?} became {after:?}"
    );
}

#[gpui_kit::test]
fn the_zoom_grows_the_column_with_the_text(cx: &mut TestAppContext) {
    let mut app = notes_shown(cx);
    app.resize(2200.0, 1000.0);
    app.update(|workspace, cx| {
        let view = workspace.shown_notes_view().expect("the notes are shown");
        view.update(cx, |view, cx| {
            for _ in 0..3 {
                view.zoom_in(cx);
            }
        });
    });
    app.resize(2200.0, 1001.0);
    assert_column(&mut app, PREVIEW_WIDTH * 1.5);
}

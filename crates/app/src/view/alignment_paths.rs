use gpui_kit::{Action, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, HAlign, SheetId, VAlign};

use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);

#[derive(Debug, PartialEq)]
enum Alignment {
    Horizontal(HAlign),
    Vertical(VAlign),
}

fn two_cells() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows = vec![vec!["a".to_string()], vec!["b".to_string()]];
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn alignment_of(app: &mut Harness<'_>, a1: &str, kind: &Alignment) -> Alignment {
    app.with_workbook(|workbook, sheet| {
        let style = workbook.cell(sheet, CellPos::parse_a1(a1).unwrap()).style;
        match kind {
            Alignment::Horizontal(_) => Alignment::Horizontal(style.align),
            Alignment::Vertical(_) => Alignment::Vertical(style.valign),
        }
    })
}

fn assert_applies_in_one_undo_step<A: Action>(
    cx: &mut TestAppContext,
    action: A,
    chosen: Alignment,
    before: Alignment,
) {
    let name = action.name();
    let mut app = Harness::open(cx, two_cells());
    app.select("A1:A2");
    app.dispatch(action);
    for a1 in ["A1", "A2"] {
        assert_eq!(alignment_of(&mut app, a1, &chosen), chosen, "{name} {a1}");
    }
    app.undo();
    for a1 in ["A1", "A2"] {
        assert_eq!(alignment_of(&mut app, a1, &before), before, "{name} {a1}");
    }
}

#[gpui_kit::test]
fn align_left_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(
        cx,
        actions::AlignLeft,
        Alignment::Horizontal(HAlign::Left),
        Alignment::Horizontal(HAlign::General),
    );
}

#[gpui_kit::test]
fn align_center_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(
        cx,
        actions::AlignCenter,
        Alignment::Horizontal(HAlign::Center),
        Alignment::Horizontal(HAlign::General),
    );
}

#[gpui_kit::test]
fn align_right_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(
        cx,
        actions::AlignRight,
        Alignment::Horizontal(HAlign::Right),
        Alignment::Horizontal(HAlign::General),
    );
}

#[gpui_kit::test]
fn center_across_selection_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(
        cx,
        actions::AlignCenterAcrossSelection,
        Alignment::Horizontal(HAlign::CenterContinuous),
        Alignment::Horizontal(HAlign::General),
    );
}

#[gpui_kit::test]
fn align_top_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(
        cx,
        actions::AlignTop,
        Alignment::Vertical(VAlign::Top),
        Alignment::Vertical(VAlign::Bottom),
    );
}

#[gpui_kit::test]
fn align_middle_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(
        cx,
        actions::AlignMiddle,
        Alignment::Vertical(VAlign::Center),
        Alignment::Vertical(VAlign::Bottom),
    );
}

#[gpui_kit::test]
fn align_bottom_sets_both_cells_and_one_undo_restores_the_top_they_had(cx: &mut TestAppContext) {
    let top = Alignment::Vertical(VAlign::Top);
    let bottom = Alignment::Vertical(VAlign::Bottom);
    let mut app = Harness::open(cx, two_cells());
    app.select("A1:A2");
    app.dispatch(actions::AlignTop);
    app.dispatch(actions::AlignBottom);
    for a1 in ["A1", "A2"] {
        assert_eq!(alignment_of(&mut app, a1, &bottom), bottom, "{a1}");
    }
    app.undo();
    for a1 in ["A1", "A2"] {
        assert_eq!(alignment_of(&mut app, a1, &top), top, "{a1}");
    }
}

#[gpui_kit::test]
fn a_read_only_workbook_refuses_every_alignment_and_writes_nothing(cx: &mut TestAppContext) {
    let horizontal = Alignment::Horizontal(HAlign::General);
    let vertical = Alignment::Vertical(VAlign::Bottom);
    let mut app = Harness::open(cx, two_cells());
    app.update(|workspace, _| workspace.documents.active_mut().unwrap().read_only = true);
    app.select("A1:A2");
    app.dispatch(actions::AlignRight);
    app.dispatch(actions::AlignTop);
    assert!(
        app.notice_texts()
            .iter()
            .any(|text| text == t!("notice.read_only_refused"))
    );
    for a1 in ["A1", "A2"] {
        assert_eq!(alignment_of(&mut app, a1, &horizontal), horizontal, "{a1}");
        assert_eq!(alignment_of(&mut app, a1, &vertical), vertical, "{a1}");
    }
}

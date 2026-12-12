use gpui_kit::{Action, TestAppContext};
use zenkai_engine::{Engine, Workbook};
use zenkai_i18n::t;
use zenkai_types::{CellPos, HAlign, SheetId, VAlign};

use super::harness::Harness;
use crate::actions;

const SHEET: SheetId = SheetId(0);
const DEFAULT: (HAlign, VAlign) = (HAlign::General, VAlign::Bottom);

fn two_cells() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    let rows = vec![vec!["a".to_string()], vec!["b".to_string()]];
    book.set_inputs(SHEET, CellPos::default(), &rows).unwrap();
    book
}

fn alignment_of(app: &mut Harness<'_>, a1: &str) -> (HAlign, VAlign) {
    app.with_workbook(|workbook, sheet| {
        let style = workbook.cell(sheet, CellPos::parse_a1(a1).unwrap()).style;
        (style.align, style.valign)
    })
}

fn assert_applies_in_one_undo_step<A: Action>(
    cx: &mut TestAppContext,
    action: A,
    chosen: (HAlign, VAlign),
) {
    let name = action.name();
    let mut app = Harness::open(cx, two_cells());
    app.select("A1:A2");
    app.dispatch(action);
    for a1 in ["A1", "A2"] {
        assert_eq!(alignment_of(&mut app, a1), chosen, "{name} {a1}");
    }
    app.undo();
    for a1 in ["A1", "A2"] {
        assert_eq!(alignment_of(&mut app, a1), DEFAULT, "{name} {a1}");
    }
}

#[gpui_kit::test]
fn align_left_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(cx, actions::AlignLeft, (HAlign::Left, VAlign::Bottom));
}

#[gpui_kit::test]
fn align_center_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(cx, actions::AlignCenter, (HAlign::Center, VAlign::Bottom));
}

#[gpui_kit::test]
fn align_right_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(cx, actions::AlignRight, (HAlign::Right, VAlign::Bottom));
}

#[gpui_kit::test]
fn center_across_selection_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(
        cx,
        actions::AlignCenterAcrossSelection,
        (HAlign::CenterContinuous, VAlign::Bottom),
    );
}

#[gpui_kit::test]
fn align_top_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(cx, actions::AlignTop, (HAlign::General, VAlign::Top));
}

#[gpui_kit::test]
fn align_middle_sets_both_cells_and_one_undo_restores_them(cx: &mut TestAppContext) {
    assert_applies_in_one_undo_step(cx, actions::AlignMiddle, (HAlign::General, VAlign::Center));
}

#[gpui_kit::test]
fn align_bottom_sets_both_cells_and_one_undo_restores_the_top_they_had(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, two_cells());
    app.select("A1:A2");
    app.dispatch(actions::AlignTop);
    app.dispatch(actions::AlignBottom);
    for a1 in ["A1", "A2"] {
        assert_eq!(alignment_of(&mut app, a1), DEFAULT, "{a1}");
    }
    app.undo();
    for a1 in ["A1", "A2"] {
        assert_eq!(
            alignment_of(&mut app, a1),
            (HAlign::General, VAlign::Top),
            "{a1}"
        );
    }
}

#[gpui_kit::test]
fn a_read_only_workbook_refuses_every_alignment_and_writes_nothing(cx: &mut TestAppContext) {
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
        assert_eq!(alignment_of(&mut app, a1), DEFAULT, "{a1}");
    }
}

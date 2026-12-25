use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook};
use zenkai_grid::EditMode;
use zenkai_i18n::t;
use zenkai_types::SheetId;

use super::error_convert::{Conversion, ConversionPhase, ConversionSlot, ScanKind};
use super::harness::Harness;
use crate::actions::{
    CloseLineSizeDialog, ConfirmMoveOrCopy, HideSheet, MoveCopyDown, MoveCopyFirst, MoveCopyLast,
    MoveCopyPageDown, MoveCopyPageUp, MoveCopyUp, MoveOrCopySheet, NewSheet, PasteSpecial,
    RowHeight, ToggleMoveCopy, UnhideSheet,
};
use crate::palette;

fn three_sheets() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    book.add_sheet().unwrap();
    book
}

fn names(app: &mut Harness<'_>) -> Vec<String> {
    app.with_workbook(|workbook, _| {
        workbook
            .sheets()
            .iter()
            .map(|sheet| sheet.name.clone())
            .collect()
    })
}

fn active(app: &mut Harness<'_>) -> SheetId {
    app.with_workbook(|_, sheet| sheet)
}

fn undo_depth(app: &mut Harness<'_>) -> usize {
    app.with_workbook(|workbook, _| workbook.undo_depth())
}

fn is_open(app: &mut Harness<'_>) -> bool {
    app.update(|workspace, _| workspace.move_copy.is_some())
}

fn selected(app: &mut Harness<'_>) -> Option<usize> {
    app.update(|workspace, _| workspace.move_copy.as_ref().map(|dialog| dialog.selected))
}

fn copies(app: &mut Harness<'_>) -> Option<bool> {
    app.update(|workspace, _| workspace.move_copy.as_ref().map(|dialog| dialog.copy))
}

fn choose(app: &mut Harness<'_>, row: usize, copy: bool) {
    app.update(|workspace, _| {
        if let Some(dialog) = workspace.move_copy.as_mut() {
            dialog.selected = row;
            dialog.copy = copy;
        }
    });
}

// A running numbers job, which blocks every edit until it ends.
pub(super) fn block_editing(app: &mut Harness<'_>) {
    app.update(|workspace, _| {
        let id = workspace.documents.active_id().unwrap();
        let sheet = workspace.documents.active().unwrap().sheet;
        let mark = workspace.documents.active_mut().unwrap().edit_mark();
        workspace.conversion = Some(Conversion {
            document: id,
            sheet,
            slot: ConversionSlot::new(),
            mark,
            cancel: Arc::new(AtomicBool::new(false)),
            request: 0,
            phase: ConversionPhase::Scanning,
            kind: ScanKind::Convert,
        });
    });
}

pub(super) fn unblock_editing(app: &mut Harness<'_>) {
    app.update(|workspace, _| workspace.conversion = None);
}

#[gpui_kit::test]
fn move_before_a_chosen_sheet_keeps_the_moved_sheet_active(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    let before = names(&mut app);
    assert_eq!(active(&mut app), SheetId(0));
    app.dispatch(MoveOrCopySheet);
    assert!(is_open(&mut app));
    assert_eq!(selected(&mut app), Some(0));
    choose(&mut app, 2, false);
    let depth = undo_depth(&mut app);
    app.dispatch(ConfirmMoveOrCopy);
    assert!(!is_open(&mut app));
    assert_eq!(
        names(&mut app),
        [before[1].clone(), before[0].clone(), before[2].clone()]
    );
    assert_eq!(active(&mut app), SheetId(1));
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(names(&mut app), before);
}

#[gpui_kit::test]
fn copy_to_a_chosen_slot_is_one_undo_step_named_like_duplicate(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    let before = names(&mut app);
    app.dispatch(MoveOrCopySheet);
    choose(&mut app, 3, true);
    let depth = undo_depth(&mut app);
    app.dispatch(ConfirmMoveOrCopy);
    assert!(!is_open(&mut app));
    let copy = format!("{} (1)", before[0]);
    assert_eq!(
        names(&mut app),
        [
            before[0].clone(),
            before[1].clone(),
            before[2].clone(),
            copy.clone()
        ]
    );
    assert_eq!(active(&mut app), SheetId(3));
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(names(&mut app), before);
    app.update(|workspace, _| {
        workspace.documents.active_mut().unwrap().sheet = SheetId(0);
    });
    app.dispatch(MoveOrCopySheet);
    choose(&mut app, 3, true);
    app.dispatch(ConfirmMoveOrCopy);
    assert_eq!(active(&mut app), SheetId(3));
    app.update(|workspace, _| {
        workspace.documents.active_mut().unwrap().sheet = SheetId(0);
    });
    app.dispatch(MoveOrCopySheet);
    choose(&mut app, 4, true);
    app.dispatch(ConfirmMoveOrCopy);
    let again = format!("{} (2)", before[0]);
    assert_eq!(
        names(&mut app),
        [
            before[0].clone(),
            before[1].clone(),
            before[2].clone(),
            copy,
            again
        ]
    );
    assert_eq!(active(&mut app), SheetId(4));
}

#[gpui_kit::test]
fn choosing_its_own_slot_or_the_next_one_is_no_edit(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    let before = names(&mut app);
    let depth = undo_depth(&mut app);
    for row in [0, 1] {
        app.dispatch(MoveOrCopySheet);
        assert!(is_open(&mut app));
        choose(&mut app, row, false);
        app.dispatch(ConfirmMoveOrCopy);
        assert!(!is_open(&mut app));
        assert_eq!(names(&mut app), before);
        assert_eq!(undo_depth(&mut app), depth);
    }
}

#[gpui_kit::test]
fn the_list_moves_with_the_keys_and_the_checkbox_toggles(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    app.dispatch(MoveOrCopySheet);
    app.dispatch(MoveCopyDown);
    assert_eq!(selected(&mut app), Some(1));
    app.dispatch(MoveCopyUp);
    assert_eq!(selected(&mut app), Some(0));
    app.dispatch(MoveCopyPageDown);
    assert_eq!(selected(&mut app), Some(3));
    app.dispatch(MoveCopyPageUp);
    assert_eq!(selected(&mut app), Some(0));
    app.dispatch(MoveCopyLast);
    assert_eq!(selected(&mut app), Some(3));
    app.dispatch(MoveCopyFirst);
    assert_eq!(selected(&mut app), Some(0));
    assert_eq!(copies(&mut app), Some(false));
    app.dispatch(ToggleMoveCopy);
    assert_eq!(copies(&mut app), Some(true));
}

#[gpui_kit::test]
fn a_changed_sheet_list_closes_the_dialog_with_no_change(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    let mut before = names(&mut app);
    app.dispatch(MoveOrCopySheet);
    assert!(is_open(&mut app));
    app.dispatch(NewSheet);
    assert!(!is_open(&mut app));
    before.push(names(&mut app).last().cloned().unwrap());
    assert_eq!(names(&mut app), before);
    app.dispatch(ConfirmMoveOrCopy);
    assert_eq!(names(&mut app), before);
}

#[gpui_kit::test]
fn a_blocked_edit_refuses_to_open_and_keeps_the_dialog_open_on_confirm(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    let before = names(&mut app);
    block_editing(&mut app);
    app.dispatch(MoveOrCopySheet);
    assert!(!is_open(&mut app));
    unblock_editing(&mut app);
    app.dispatch(MoveOrCopySheet);
    assert!(is_open(&mut app));
    choose(&mut app, 2, false);
    block_editing(&mut app);
    app.dispatch(ConfirmMoveOrCopy);
    assert!(is_open(&mut app));
    assert_eq!(names(&mut app), before);
    unblock_editing(&mut app);
    app.dispatch(ConfirmMoveOrCopy);
    assert!(!is_open(&mut app));
    assert_eq!(
        names(&mut app),
        [before[1].clone(), before[0].clone(), before[2].clone()]
    );
}

#[gpui_kit::test]
fn choosing_from_the_palette_commits_an_open_cell_edit_first(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    app.select("A1");
    app.update_in(|workspace, _, cx| {
        let pos = workspace.grid.read(cx).selection().active;
        workspace.grid.update(cx, |grid, cx| {
            grid.begin_edit(pos, "9".to_string(), 1, EditMode::Enter, cx);
        });
    });
    block_editing(&mut app);
    app.dispatch(MoveOrCopySheet);
    assert!(!is_open(&mut app));
    assert_eq!(app.input("A1"), "");
    unblock_editing(&mut app);
    app.dispatch(MoveOrCopySheet);
    assert!(is_open(&mut app));
    assert_eq!(app.input("A1"), "9");
}

#[gpui_kit::test]
fn read_only_refuses_with_a_notice_and_no_dialog(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    app.update(|workspace, _| {
        workspace.documents.active_mut().unwrap().read_only = true;
    });
    app.dispatch(MoveOrCopySheet);
    assert!(!is_open(&mut app));
    assert!(
        app.notice_texts()
            .iter()
            .any(|notice| notice == t!("notice.read_only_refused"))
    );
    app.update(|workspace, _| {
        workspace.documents.active_mut().unwrap().read_only = false;
    });
    app.dispatch(MoveOrCopySheet);
    assert!(is_open(&mut app));
}

#[gpui_kit::test]
fn an_open_row_height_dialog_blocks_the_palette_path(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    app.select("A1");
    app.dispatch(RowHeight);
    assert!(app.update(|workspace, _| workspace.size_dialog.is_some()));
    app.dispatch(MoveOrCopySheet);
    assert!(!is_open(&mut app));
    app.dispatch(CloseLineSizeDialog);
    app.dispatch(MoveOrCopySheet);
    assert!(is_open(&mut app));
}

fn make_active(app: &mut Harness<'_>, sheet: SheetId) {
    app.update(|workspace, _| {
        workspace.documents.active_mut().unwrap().sheet = sheet;
    });
}

fn four_sheets() -> Workbook {
    let mut book = three_sheets();
    book.add_sheet().unwrap();
    book
}

fn hide_middle_sheets(app: &mut Harness<'_>) {
    for sheet in [SheetId(1), SheetId(2)] {
        make_active(app, sheet);
        app.dispatch(HideSheet);
    }
    make_active(app, SheetId(0));
}

fn visibility(app: &mut Harness<'_>) -> Vec<(String, bool)> {
    app.with_workbook(|workbook, _| {
        workbook
            .sheets()
            .iter()
            .map(|sheet| {
                (
                    sheet.name.clone(),
                    sheet.visibility == zenkai_types::SheetVisibility::Visible,
                )
            })
            .collect()
    })
}

#[gpui_kit::test]
fn move_to_end_puts_the_sheet_last_in_one_undo_step(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    let before = names(&mut app);
    app.dispatch(MoveOrCopySheet);
    choose(&mut app, 3, false);
    let depth = undo_depth(&mut app);
    app.dispatch(ConfirmMoveOrCopy);
    assert_eq!(
        names(&mut app),
        [before[1].clone(), before[2].clone(), before[0].clone()]
    );
    assert_eq!(active(&mut app), SheetId(2));
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(names(&mut app), before);
}

#[gpui_kit::test]
fn a_move_steps_over_hidden_sheets_and_keeps_them_hidden(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, four_sheets());
    let before = names(&mut app);
    hide_middle_sheets(&mut app);
    let hidden_before = visibility(&mut app);
    assert_eq!(
        hidden_before
            .iter()
            .map(|(_, shown)| *shown)
            .collect::<Vec<_>>(),
        [true, false, false, true]
    );
    app.dispatch(MoveOrCopySheet);
    assert_eq!(
        app.update(|workspace, _| workspace.move_copy.as_ref().map(|dialog| dialog.rows())),
        Some(3)
    );
    choose(&mut app, 2, false);
    let depth = undo_depth(&mut app);
    app.dispatch(ConfirmMoveOrCopy);
    assert_eq!(
        visibility(&mut app),
        [
            (before[1].clone(), false),
            (before[2].clone(), false),
            (before[3].clone(), true),
            (before[0].clone(), true)
        ]
    );
    assert_eq!(active(&mut app), SheetId(3));
    assert_eq!(undo_depth(&mut app), depth + 1);
}

#[gpui_kit::test]
fn a_copy_before_a_visible_sheet_lands_before_it_past_hidden_sheets(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, four_sheets());
    let before = names(&mut app);
    hide_middle_sheets(&mut app);
    app.dispatch(MoveOrCopySheet);
    choose(&mut app, 1, true);
    let depth = undo_depth(&mut app);
    app.dispatch(ConfirmMoveOrCopy);
    let copy = format!("{} (1)", before[0]);
    assert_eq!(
        visibility(&mut app),
        [
            (before[0].clone(), true),
            (before[1].clone(), false),
            (before[2].clone(), false),
            (copy, true),
            (before[3].clone(), true)
        ]
    );
    assert_eq!(active(&mut app), SheetId(3));
    assert_eq!(undo_depth(&mut app), depth + 1);
    app.undo();
    assert_eq!(names(&mut app), before);
}

#[gpui_kit::test]
fn a_copy_to_the_end_lands_after_the_hidden_sheets(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, four_sheets());
    let before = names(&mut app);
    hide_middle_sheets(&mut app);
    app.dispatch(MoveOrCopySheet);
    choose(&mut app, 2, true);
    app.dispatch(ConfirmMoveOrCopy);
    let copy = format!("{} (1)", before[0]);
    assert_eq!(
        visibility(&mut app),
        [
            (before[0].clone(), true),
            (before[1].clone(), false),
            (before[2].clone(), false),
            (before[3].clone(), true),
            (copy, true)
        ]
    );
    assert_eq!(active(&mut app), SheetId(4));
}

#[gpui_kit::test]
fn the_palette_item_opens_the_dialog(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    let entry = palette::table()
        .into_iter()
        .flat_map(|group| group.entries)
        .find(|entry| entry.label == t!("palette.move_or_copy_sheet"))
        .unwrap();
    app.dispatch_boxed(entry.action);
    assert!(is_open(&mut app));
}

#[gpui_kit::test]
fn confirming_on_a_workbook_that_turned_read_only_shows_the_notice_and_writes_nothing(
    cx: &mut TestAppContext,
) {
    let mut app = Harness::open(cx, three_sheets());
    let before = names(&mut app);
    app.dispatch(MoveOrCopySheet);
    choose(&mut app, 2, false);
    app.update(|workspace, _| {
        workspace.documents.active_mut().unwrap().read_only = true;
    });
    let depth = undo_depth(&mut app);
    app.dispatch(ConfirmMoveOrCopy);
    assert!(!is_open(&mut app));
    assert_eq!(names(&mut app), before);
    assert_eq!(undo_depth(&mut app), depth);
    assert!(
        app.notice_texts()
            .iter()
            .any(|notice| notice == t!("notice.read_only_refused"))
    );
}

#[gpui_kit::test]
fn an_open_unhide_dialog_closes_when_move_or_copy_opens(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    make_active(&mut app, SheetId(1));
    app.dispatch(HideSheet);
    make_active(&mut app, SheetId(0));
    app.dispatch(UnhideSheet);
    assert!(app.update(|workspace, _| workspace.unhide.is_some()));
    app.dispatch(MoveOrCopySheet);
    assert!(is_open(&mut app));
    assert!(app.update(|workspace, _| workspace.unhide.is_none()));
}

#[gpui_kit::test]
fn an_open_move_or_copy_blocks_paste_special_from_the_palette(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    app.dispatch(MoveOrCopySheet);
    assert!(is_open(&mut app));
    app.dispatch(PasteSpecial);
    assert!(app.update(|workspace, _| workspace.paste_special.is_none()));
    assert!(is_open(&mut app));
}

#[gpui_kit::test]
fn space_on_the_copy_check_toggles_it_once_per_press(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, three_sheets());
    app.dispatch(MoveOrCopySheet);
    app.update_in(|workspace, window, cx| {
        let focus = workspace.move_copy.as_ref().unwrap().check_focus.clone();
        window.focus(&focus, cx);
    });
    assert_eq!(copies(&mut app), Some(false));
    app.press("space");
    assert_eq!(copies(&mut app), Some(true));
    app.press("space");
    assert_eq!(copies(&mut app), Some(false));
}

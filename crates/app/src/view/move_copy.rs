use std::ops::Range;

use gpui_kit::base::h_flex;
use gpui_kit::component::scroll::ScrollbarAxis;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::Engine;
use zenkai_i18n::t;
use zenkai_types::{CellPos, SheetId};

use super::dialog_button::{ButtonLook, dialog_button};
use super::dialog_controls::dialog_panel;
use super::remove_duplicates::Duplicates;
use super::text_columns_widgets::{check_row, footer};
use super::{Severity, Workspace};
use crate::actions::{
    CloseMoveOrCopy, ConfirmMoveOrCopy, FocusNextControl, FocusPreviousControl, MoveCopyDown,
    MoveCopyFirst, MoveCopyLast, MoveCopyPageDown, MoveCopyPageUp, MoveCopyUp, ToggleMoveCopy,
};
use crate::calm::Calm;
use crate::dialog_focus;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::move_copy_dialog::{MoveCopyDialog, listed_sheets};
use crate::scroll_thumb;
use crate::sheet_tabs;
use crate::unhide_dialog::{ROW_HEIGHT, rows_shown};

const DIALOG_WIDTH: f32 = 400.0;
const DIALOG_TOP: f32 = 96.0;
const DIALOG_BOTTOM_MARGIN: f32 = 16.0;
// Everything in the dialog that is not the list: title, two labels, checkbox, footer,
// padding, gaps.
const CHROME_HEIGHT: f32 = 284.0;
const ROW_PADDING: f32 = 8.0;
const SCROLL_GUTTER: f32 = 12.0;

impl Workspace {
    // Excel's sheet tab menu, Move or copy: the active sheet moves before the chosen one,
    // or the copy it makes takes that slot. Sheet dialogs never stack, so an open Tab
    // color or Unhide closes instead of piling up.
    pub(super) fn open_move_or_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = &self.move_copy {
            window.focus(&dialog.list_focus, cx);
            return;
        }
        if self.move_copy_blocked_by_modal() || self.editing_blocked() {
            return;
        }
        if !self.commit_open_edit(window, cx) {
            return;
        }
        let Some(document) = self.documents.active() else {
            return;
        };
        if document.read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        let sheets = listed_sheets(&document.sheets);
        let own = sheets.iter().position(|sheet| sheet.id == document.sheet);
        let Some(own) = own else {
            return;
        };
        let Some(current) = sheets.get(own) else {
            return;
        };
        let name = current.name.clone();
        let dialog = MoveCopyDialog {
            generation: document.generation(),
            sheets_version: document.sheets_version(),
            sheet: document.sheet,
            sheet_name: name,
            selected: own,
            copy: false,
            sheets,
            dialog_focus: cx.focus_handle(),
            list_focus: cx.focus_handle().tab_stop(true),
            check_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
        };
        dialog.scroll.scroll_to_item(own, ScrollStrategy::Nearest);
        self.tab_color = None;
        self.unhide = None;
        window.focus(&dialog.list_focus, cx);
        self.move_copy = Some(dialog);
        cx.notify();
    }

    // Every open dialog but the sheet ones: the palette stays live while one is open, and
    // choosing Move or copy there must not pile another dialog on top of it.
    fn move_copy_blocked_by_modal(&self) -> bool {
        self.format_dialog.is_some()
            || self.size_dialog.is_some()
            || self.paste_special.is_some()
            || self.paste_run.is_some()
            || !matches!(self.duplicates, Duplicates::Idle)
            || self.condfmt_sheet_locked()
            || !matches!(self.text_columns, super::text_columns::Session::Idle)
            || !matches!(self.goal_seek, super::goal_seek::Session::Idle)
            || self.fill_series_is_open()
            || self.generate.is_some()
    }

    // A cell being edited is committed first, as clicking another cell commits it. When
    // the commit is refused the edit stays open and the caller opens nothing.
    pub(super) fn commit_open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.grid.read(cx).editor().is_none() && self.formula_bar.is_none() {
            return true;
        }
        if self.prompts.blocks_input() || self.editing_blocked() {
            return false;
        }
        let Some(document) = self.documents.active() else {
            return false;
        };
        if document.read_only {
            return false;
        }
        self.commit_edit_text(window, cx);
        true
    }

    pub(super) fn commit_edit_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_formula_bar(true, window, cx);
        if let Some(sheet) = self.active_sheet()
            && let Some((pos, text)) = self.grid.update(cx, |grid, cx| grid.take_edit(cx))
            && !self.holds_text(sheet, pos, &text)
        {
            self.commit_text(sheet, pos, text, window, cx);
        }
    }

    // A cell opened and left as it was is no edit, as in the formula bar. A workbook that is
    // calculating cannot tell, and then the text is entered.
    fn holds_text(&self, sheet: SheetId, pos: CellPos, text: &str) -> bool {
        let language = zenkai_i18n::active().language();
        self.documents
            .active()
            .and_then(|document| document.workbook())
            .is_some_and(|workbook| workbook.edit_text(sheet, pos, language) == text)
    }

    // For what would drop the text being typed: false when it cannot be entered now, and then
    // the caller does nothing.
    pub(super) fn enter_typed_text(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let entered = self.commit_open_edit(window, cx);
        if !entered {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
        }
        entered
    }

    // A refused cell commit keeps the edit open, and then the tab menu stays closed.
    pub(super) fn tab_menu_suppressed(&self, cx: &App) -> bool {
        self.formula_bar.is_some() || self.grid.read(cx).editor().is_some()
    }

    pub(super) fn close_move_or_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.move_copy.take().is_none() {
            return;
        }
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    // A running job that blocks edits keeps the dialog open, so nothing is dropped silently
    // and OK works once the job ends.
    pub(super) fn confirm_move_or_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.move_copy.is_some() && (self.prompts.blocks_input() || self.editing_blocked()) {
            return;
        }
        let Some(dialog) = self.move_copy.take() else {
            return;
        };
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
        // Chosen from a sheet list that has changed since cannot be applied, as the sheets
        // it names may have moved: it closes with no change.
        let unchanged = self.documents.active().is_some_and(|document| {
            document.generation() == dialog.generation
                && document.sheets_version() == dialog.sheets_version
                && document.sheet == dialog.sheet
        });
        if !unchanged {
            return;
        }
        let Some(document) = self.documents.active() else {
            return;
        };
        let listed = dialog.listed_ids();
        let sheets = document.sheets.len();
        let (from, row) = (dialog.sheet, dialog.selected);
        if dialog.copy {
            let to = sheet_tabs::copy_slot(&listed, sheets, row);
            if self.edit(window, cx, move |wb| {
                wb.as_one_undo_step(|wb| {
                    wb.duplicate_sheet(from)?;
                    wb.move_sheet(SheetId(from.0 + 1), to)
                })
            }) && let Some(document) = self.documents.active_mut()
            {
                document.show_sheet_after_edit(SheetId(to));
            }
        } else {
            let Some(to) = sheet_tabs::move_slot(&listed, from, sheets, row) else {
                return;
            };
            if self.edit(window, cx, move |wb| wb.move_sheet(from, to))
                && let Some(document) = self.documents.active_mut()
            {
                document.show_sheet_after_edit(SheetId(to));
            }
        }
    }

    pub(super) fn toggle_move_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.move_copy.as_mut() else {
            return;
        };
        dialog.copy = !dialog.copy;
        let focus = dialog.check_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn change_move_copy_selection(
        &mut self,
        change: impl FnOnce(&mut MoveCopyDialog),
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.move_copy.as_mut() else {
            return;
        };
        change(dialog);
        dialog
            .scroll
            .scroll_to_item(dialog.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn click_move_copy_row(
        &mut self,
        row: usize,
        double: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_move_copy_selection(|dialog| dialog.click(row), cx);
        if let Some(dialog) = &self.move_copy {
            window.focus(&dialog.list_focus, cx);
        }
        if double {
            self.confirm_move_or_copy(window, cx);
        }
    }

    // Tab wraps around inside the dialog; focus never lands on the window behind it.
    fn cycle_move_copy_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.move_copy.as_ref() else {
            return;
        };
        dialog_focus::cycle(&dialog.dialog_focus, 4, forward, window, cx);
    }

    // The keys of the list, which the dialog's own context does not bind.
    pub(super) fn with_move_copy_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(cx.listener(|this, _: &MoveCopyUp, _, cx| {
            this.change_move_copy_selection(|dialog| dialog.step(-1), cx)
        }))
        .on_action(cx.listener(|this, _: &MoveCopyDown, _, cx| {
            this.change_move_copy_selection(|dialog| dialog.step(1), cx)
        }))
        .on_action(cx.listener(|this, _: &MoveCopyFirst, _, cx| {
            this.change_move_copy_selection(MoveCopyDialog::first, cx)
        }))
        .on_action(cx.listener(|this, _: &MoveCopyLast, _, cx| {
            this.change_move_copy_selection(MoveCopyDialog::last, cx)
        }))
        .on_action(cx.listener(|this, _: &MoveCopyPageUp, _, cx| {
            this.change_move_copy_selection(|dialog| dialog.page(-1), cx)
        }))
        .on_action(cx.listener(|this, _: &MoveCopyPageDown, _, cx| {
            this.change_move_copy_selection(|dialog| dialog.page(1), cx)
        }))
        .on_action(
            cx.listener(|this, _: &ToggleMoveCopy, window, cx| this.toggle_move_copy(window, cx)),
        )
        .on_action(cx.listener(|this, _: &ConfirmMoveOrCopy, window, cx| {
            this.confirm_move_or_copy(window, cx)
        }))
        .on_action(
            cx.listener(|this, _: &CloseMoveOrCopy, window, cx| {
                this.close_move_or_copy(window, cx)
            }),
        )
    }

    fn render_move_copy_rows(
        &self,
        range: Range<usize>,
        right_pad: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let Some(dialog) = self.move_copy.as_ref() else {
            return Vec::new();
        };
        let calm = Calm::of(cx);
        let wash = calm.row_wash;
        let list_ring = keyboard_focus(&dialog.list_focus, window, cx);
        range
            .filter_map(|row| {
                let label: SharedString = match dialog.row_sheet(row) {
                    Some(sheet) => sheet.name.clone(),
                    None if row < dialog.rows() => t!("move_copy.move_to_end").into(),
                    None => return None,
                };
                let selected = dialog.selected == row;
                let focused = list_ring && dialog.selected == row;
                Some(
                    h_flex()
                        .id(("move-copy-row", row))
                        .role(Role::ListBoxOption)
                        .aria_label(label.clone())
                        .aria_selected(selected)
                        .h(rem_px(ROW_HEIGHT))
                        .w_full()
                        .flex_none()
                        .pl(rem_px(ROW_PADDING))
                        .pr(rem_px(right_pad))
                        .gap_2()
                        .items_center()
                        .when(selected, |el| el.bg(calm.secondary_active))
                        .when(!selected, |el| el.hover(move |style| style.bg(wash)))
                        .when(focused, |el| el.shadow(calm.inset_focus()))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            this.click_move_copy_row(row, event.click_count() >= 2, window, cx)
                        }))
                        .child(
                            div()
                                .w(rem_px(16.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .children(selected.then(|| {
                                    Icon::new(IconName::Check).size_3p5().text_color(calm.ink)
                                })),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_sm()
                                .text_color(calm.ink)
                                .child(label),
                        ),
                )
            })
            .collect()
    }

    pub(super) fn render_move_copy(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let dialog = self.move_copy.as_ref()?;
        let calm = Calm::of(cx);
        let unit = f32::from(rem_px(1.0).to_pixels(window.rem_size()));
        let room = f32::from(window.viewport_size().height) / unit
            - DIALOG_TOP
            - DIALOG_BOTTOM_MARGIN
            - CHROME_HEIGHT;
        let total = dialog.rows();
        let shown = rows_shown(total, room);
        let right_pad = if total > shown {
            ROW_PADDING + SCROLL_GUTTER
        } else {
            ROW_PADDING
        };
        let list_ring = keyboard_focus(&dialog.list_focus, window, cx);
        let list = div()
            .id("move-copy-list-box")
            .key_context("MoveOrCopyList")
            .track_focus(&dialog.list_focus)
            .role(Role::ListBox)
            .aria_label(t!("move_copy.before_sheet"))
            .relative()
            .h(rem_px(ROW_HEIGHT * shown as f32 + 2.0))
            .flex_none()
            .border_1()
            .border_color(if list_ring {
                calm.keyboard_border()
            } else {
                calm.control_border
            })
            .rounded_md()
            .overflow_hidden()
            .bg(calm.field_bg)
            .when(list_ring, |frame| frame.shadow(calm.flush_focus()))
            .child(
                uniform_list(
                    "move-copy-list",
                    total,
                    cx.processor(move |this, range: Range<usize>, window, cx| {
                        this.render_move_copy_rows(range, right_pad, window, cx)
                    }),
                )
                .track_scroll(&dialog.scroll)
                .size_full(),
            )
            .child(scroll_thumb::overlay(
                &dialog.scroll,
                "move-copy-scrollbar",
                ScrollbarAxis::Vertical,
                calm.muted_text,
            ));
        let footer = footer(&calm)
            .child(
                dialog_button(
                    "move-copy-cancel",
                    t!("button.cancel"),
                    &dialog.cancel_focus,
                    ButtonLook::Standard,
                    (window, cx),
                    || Box::new(CloseMoveOrCopy),
                )
                .key_context("MoveOrCopyButton"),
            )
            .child(div().flex_1())
            .child(
                dialog_button(
                    "move-copy-ok",
                    t!("button.ok"),
                    &dialog.ok_focus,
                    ButtonLook::Primary,
                    (window, cx),
                    || Box::new(ConfirmMoveOrCopy),
                )
                .key_context("MoveOrCopyButton"),
            );
        let panel = dialog_panel(&calm, DIALOG_WIDTH)
            .id("move-copy-dialog")
            .key_context("MoveOrCopyDialog")
            .track_focus(&dialog.dialog_focus)
            .role(Role::Dialog)
            .aria_label(t!("move_copy.title"))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_move_copy_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_move_copy_focus(false, window, cx)
            }))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(calm.ink)
                    .child(t!("move_copy.title")),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_sm()
                    .text_color(calm.muted_text)
                    .child(t!(
                        "move_copy.selected_sheet",
                        name = dialog.sheet_name.to_string()
                    )),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(calm.muted_text)
                    .child(t!("move_copy.before_sheet")),
            )
            .child(list)
            .child(
                check_row(
                    "move-copy-copy",
                    &dialog.check_focus,
                    dialog.copy,
                    t!("move_copy.create_copy"),
                    window,
                    cx,
                    || Box::new(ToggleMoveCopy),
                )
                .key_context("MoveOrCopyCheck"),
            )
            .child(footer);
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.dispatch_action(Box::new(CloseMoveOrCopy), cx)
                })
                .on_mouse_down(MouseButton::Right, |_, window, cx| {
                    window.dispatch_action(Box::new(CloseMoveOrCopy), cx)
                })
                .child(
                    div()
                        .absolute()
                        .top(rem_px(DIALOG_TOP))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(panel),
                ),
        )
    }
}

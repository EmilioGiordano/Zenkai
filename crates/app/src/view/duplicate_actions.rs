use gpui_kit::*;

use super::Workspace;
use super::remove_duplicates::{Choice, Duplicates};
use crate::actions::{
    ApplyRemoveDuplicates, CloseRemoveDuplicates, ConfirmDuplicateWarning, DuplicateChoiceDown,
    DuplicateChoiceUp, DuplicateColumnDown, DuplicateColumnFirst, DuplicateColumnLast,
    DuplicateColumnPageDown, DuplicateColumnPageUp, DuplicateColumnUp, RemoveDuplicates,
    SelectAllDuplicateColumns, ToggleDuplicateColumn, ToggleDuplicateHeaders,
    UnselectAllDuplicateColumns,
};
use crate::dedupe::{DialogState, NoColumn};
use crate::dialog_focus;

// Rows a Page Up or Page Down moves, which is what a full-height list shows.
const PAGE_ROWS: isize = 5;
const WARNING_STOPS: usize = 3;
const DIALOG_STOPS: usize = 6;

impl Workspace {
    pub(super) fn pick_duplicate_choice(
        &mut self,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Duplicates::Warning(warning) = &mut self.duplicates {
            warning.choice = choice;
            window.focus(&warning.choices_focus, cx);
            cx.notify();
        }
    }

    pub(super) fn step_duplicate_choice(&mut self, cx: &mut Context<Self>) {
        if let Duplicates::Warning(warning) = &mut self.duplicates {
            warning.choice = match warning.choice {
                Choice::Expand => Choice::Continue,
                Choice::Continue => Choice::Expand,
            };
            cx.notify();
        }
    }

    fn change_duplicate_columns(
        &mut self,
        change: impl FnOnce(&mut DialogState),
        cx: &mut Context<Self>,
    ) {
        let Duplicates::Dialog(dialog) = &mut self.duplicates else {
            return;
        };
        change(&mut dialog.state);
        dialog
            .scroll
            .scroll_to_item(dialog.state.focused(), ScrollStrategy::Nearest);
        cx.notify();
    }

    pub(super) fn click_duplicate_column(
        &mut self,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_duplicate_columns(
            |state| {
                state.focus(column);
                state.toggle(column);
            },
            cx,
        );
        if let Duplicates::Dialog(dialog) = &self.duplicates {
            window.focus(&dialog.list_focus, cx);
        }
    }

    pub(super) fn click_duplicate_headers(
        &mut self,
        has_headers: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let headers = if has_headers {
            zenkai_engine::HeaderRow::Present
        } else {
            zenkai_engine::HeaderRow::Absent
        };
        self.change_duplicate_columns(|state| state.set_headers(headers), cx);
        if let Duplicates::Dialog(dialog) = &self.duplicates {
            window.focus(&dialog.headers_focus, cx);
        }
    }

    pub(super) fn apply_duplicates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Duplicates::Dialog(dialog) = &mut self.duplicates else {
            return;
        };
        let origin = dialog.origin;
        let chosen = match dialog.state.chosen() {
            Ok(chosen) => chosen,
            Err(NoColumn) => {
                window.focus(&dialog.list_focus, cx);
                dialog
                    .scroll
                    .scroll_to_item(dialog.state.focused(), ScrollStrategy::Nearest);
                cx.notify();
                return;
            }
        };
        self.duplicates = Duplicates::Idle;
        self.focus_grid(window, cx);
        self.start_removal(origin, chosen, window, cx);
    }

    pub(super) fn cycle_duplicates_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (focus, stops) = match &self.duplicates {
            Duplicates::Dialog(dialog) => (dialog.focus.clone(), DIALOG_STOPS),
            Duplicates::Warning(warning) => (warning.focus.clone(), WARNING_STOPS),
            Duplicates::Idle | Duplicates::Inspecting { .. } => return,
        };
        dialog_focus::cycle(&focus, stops, forward, window, cx);
    }

    pub(super) fn with_duplicates_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(
            cx.listener(|this, _: &RemoveDuplicates, window, cx| {
                this.remove_duplicates(window, cx)
            }),
        )
        .on_action(cx.listener(|this, _: &CloseRemoveDuplicates, window, cx| {
            this.close_duplicates(window, cx)
        }))
        .on_action(cx.listener(|this, _: &ApplyRemoveDuplicates, window, cx| {
            this.apply_duplicates(window, cx)
        }))
        .on_action(cx.listener(|this, _: &SelectAllDuplicateColumns, _, cx| {
            this.change_duplicate_columns(DialogState::select_all, cx)
        }))
        .on_action(cx.listener(|this, _: &UnselectAllDuplicateColumns, _, cx| {
            this.change_duplicate_columns(DialogState::unselect_all, cx)
        }))
        .on_action(cx.listener(|this, _: &ToggleDuplicateHeaders, _, cx| {
            this.change_duplicate_columns(DialogState::toggle_headers, cx)
        }))
        .on_action(cx.listener(|this, _: &ToggleDuplicateColumn, _, cx| {
            this.change_duplicate_columns(DialogState::toggle_focused, cx)
        }))
        .on_action(cx.listener(|this, _: &DuplicateColumnUp, _, cx| {
            this.change_duplicate_columns(|state| state.move_focus(-1), cx)
        }))
        .on_action(cx.listener(|this, _: &DuplicateColumnDown, _, cx| {
            this.change_duplicate_columns(|state| state.move_focus(1), cx)
        }))
        .on_action(cx.listener(|this, _: &DuplicateColumnPageUp, _, cx| {
            this.change_duplicate_columns(|state| state.move_focus(-PAGE_ROWS), cx)
        }))
        .on_action(cx.listener(|this, _: &DuplicateColumnPageDown, _, cx| {
            this.change_duplicate_columns(|state| state.move_focus(PAGE_ROWS), cx)
        }))
        .on_action(cx.listener(|this, _: &DuplicateColumnFirst, _, cx| {
            this.change_duplicate_columns(DialogState::focus_first, cx)
        }))
        .on_action(cx.listener(|this, _: &DuplicateColumnLast, _, cx| {
            this.change_duplicate_columns(DialogState::focus_last, cx)
        }))
        .on_action(cx.listener(|this, _: &DuplicateChoiceUp, _, cx| this.step_duplicate_choice(cx)))
        .on_action(
            cx.listener(|this, _: &DuplicateChoiceDown, _, cx| this.step_duplicate_choice(cx)),
        )
        .on_action(
            cx.listener(|this, _: &ConfirmDuplicateWarning, window, cx| {
                this.confirm_duplicate_warning(window, cx)
            }),
        )
    }
}

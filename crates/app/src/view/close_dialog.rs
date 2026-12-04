use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{ButtonLook, dialog_button, disabled_dialog_button};
use super::dialog_controls::dialog_panel;
use super::text_columns_widgets::footer;
use crate::actions::{
    CancelCloseDialog, ConfirmCloseDialog, DiscardCloseDialog, FocusNextControl,
    FocusPreviousControl,
};
use crate::calm::Calm;
use crate::close_prompt::{Choices, CloseGoal, ClosePlan, Departure, Purpose};
use crate::dialog_focus;
use crate::document::Document;

mod app;
mod tab;

const PANEL_WIDTH: f32 = 520.0;
const BUTTONS: usize = 3;

pub(super) struct CloseDialog {
    purpose: Purpose,
    choices: Choices,
    // The edit count of the workbook when its tab was asked about, to notice later edits.
    edits: Option<u64>,
    focus: FocusHandle,
    discard_focus: FocusHandle,
    cancel_focus: FocusHandle,
    save_focus: FocusHandle,
    select_all_focus: FocusHandle,
    row_focuses: Vec<FocusHandle>,
    reopen_focus: FocusHandle,
}

impl CloseDialog {
    fn save_enabled(&self) -> bool {
        self.purpose != Purpose::App || self.choices.selected_count() > 0
    }

    fn tab_stops(&self) -> usize {
        let buttons = if self.save_enabled() {
            BUTTONS
        } else {
            BUTTONS - 1
        };
        match self.purpose {
            Purpose::Tab(_) => buttons,
            Purpose::App => {
                buttons + 1 + self.choices.items().len() + usize::from(self.choices.reopen_offered)
            }
        }
    }
}

// Cancel and Don't Save sit in a `CloseButton` context so Enter activates them, not Save.
fn button_row(
    dialog: &CloseDialog,
    save_label: String,
    save_enabled: bool,
    window: &Window,
    cx: &App,
) -> Div {
    let calm = Calm::of(cx);
    let save = if save_enabled {
        dialog_button(
            "close-save",
            save_label,
            &dialog.save_focus,
            ButtonLook::Primary,
            (window, cx),
            || Box::new(ConfirmCloseDialog),
        )
    } else {
        disabled_dialog_button("close-save", save_label, ButtonLook::Standard, cx)
    };
    footer(&calm)
        .justify_end()
        .child(div().key_context("CloseButton").child(dialog_button(
            "close-discard",
            t!("close.dont_save"),
            &dialog.discard_focus,
            ButtonLook::Standard,
            (window, cx),
            || Box::new(DiscardCloseDialog),
        )))
        .child(div().key_context("CloseButton").child(dialog_button(
            "close-cancel",
            t!("button.cancel"),
            &dialog.cancel_focus,
            ButtonLook::Standard,
            (window, cx),
            || Box::new(CancelCloseDialog),
        )))
        .child(save)
}

impl Workspace {
    fn open_close_dialog(
        &mut self,
        purpose: Purpose,
        choices: Choices,
        edits: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        let discard_focus = cx.focus_handle().tab_stop(true);
        let cancel_focus = cx.focus_handle().tab_stop(true);
        let save_focus = cx.focus_handle().tab_stop(true);
        let select_all_focus = cx.focus_handle().tab_stop(true);
        let row_focuses = (0..choices.items().len())
            .map(|_| cx.focus_handle().tab_stop(true))
            .collect();
        let reopen_focus = cx.focus_handle().tab_stop(true);
        window.focus(&focus, cx);
        self.close_dialog = Some(CloseDialog {
            purpose,
            choices,
            edits,
            focus,
            discard_focus,
            cancel_focus,
            save_focus,
            select_all_focus,
            row_focuses,
            reopen_focus,
        });
        cx.notify();
    }

    fn dismiss_close_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<CloseDialog> {
        let dialog = self.close_dialog.take()?;
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
        Some(dialog)
    }

    pub(super) fn confirm_close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.close_dialog.as_ref() else {
            return;
        };
        if !dialog.save_enabled() {
            return;
        }
        let Some(dialog) = self.dismiss_close_dialog(window, cx) else {
            return;
        };
        let departure = match dialog.purpose {
            Purpose::Tab(id) => Departure::closing_tab(id),
            Purpose::App => Departure::closing_app(
                dialog.choices.ids_to_save(),
                ClosePlan {
                    discard: dialog.choices.ids_to_discard(),
                    start_empty: dialog.choices.starts_empty(),
                    goal: dialog.choices.goal,
                },
            ),
        };
        self.begin_departure(departure, window, cx);
    }

    pub(super) fn discard_close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.dismiss_close_dialog(window, cx) else {
            return;
        };
        match dialog.purpose {
            Purpose::Tab(id) => {
                let edits = self.documents.get(id).map(Document::edit_count);
                if edits == dialog.edits {
                    self.finish_close(id, window, cx);
                } else {
                    self.close_document(id, window, cx);
                }
            }
            Purpose::App => self.run_close(
                ClosePlan {
                    discard: dialog.choices.all_ids(),
                    start_empty: dialog.choices.starts_empty(),
                    goal: dialog.choices.goal,
                },
                window,
                cx,
            ),
        }
    }

    #[cfg(windows)]
    pub(super) fn close_dialog_purpose(&self) -> Option<(Purpose, CloseGoal)> {
        let dialog = self.close_dialog.as_ref()?;
        Some((dialog.purpose, dialog.choices.goal))
    }

    pub(super) fn retarget_close_dialog(&mut self, goal: CloseGoal) {
        if let Some(dialog) = self.close_dialog.as_mut() {
            dialog.choices.goal = dialog.choices.goal.outranking(goal);
        }
    }

    pub(super) fn focus_close_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.close_dialog.as_ref() {
            window.focus(&dialog.focus, cx);
        }
    }

    pub(super) fn cancel_close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_close_dialog(window, cx);
        self.close_called_off(cx);
    }

    fn cycle_close_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.close_dialog.as_ref() else {
            return;
        };
        dialog_focus::cycle(&dialog.focus, dialog.tab_stops(), forward, window, cx);
    }

    pub(super) fn render_close_dialog(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let dialog = self.close_dialog.as_ref()?;
        let calm = Calm::of(cx);
        let panel = dialog_panel(&calm, PANEL_WIDTH)
            .max_w_full()
            .key_context("CloseDialog")
            .track_focus(&dialog.focus)
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_close_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_close_focus(false, window, cx)
            }));
        let panel = match dialog.purpose {
            Purpose::Tab(_) => self.tab_content(panel, dialog, window, cx),
            Purpose::App => self.app_content(panel, dialog, window, cx),
        };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(cx.theme().overlay)
                .occlude()
                .child(panel),
        )
    }
}

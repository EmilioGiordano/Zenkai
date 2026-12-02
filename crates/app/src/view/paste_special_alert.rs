use gpui_kit::*;
use zenkai_engine::Loss;

use super::Workspace;
use super::paste_special_run::{Alert, PasteRun, Stage};

impl Workspace {
    pub(super) fn open_paste_alert(&mut self, losses: Vec<Loss>, cx: &mut Context<Self>) {
        let Some(run) = self.paste_run.as_mut() else {
            return;
        };
        run.stage = Stage::Alert(Alert {
            losses,
            focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle().tab_stop(true),
            continue_focus: cx.focus_handle().tab_stop(true),
            focus_pending: true,
        });
        cx.notify();
    }

    pub(super) fn close_paste_warning(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(
            self.paste_run,
            Some(PasteRun {
                stage: Stage::Alert(_),
                ..
            })
        ) {
            return;
        }
        if let Some(PasteRun { pasting, .. }) = self.paste_run.take() {
            self.reopen_paste_special(pasting.state, pasting.clip, window, cx);
        }
    }

    pub(super) fn confirm_paste_warning(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(PasteRun {
            stage: Stage::Alert(alert),
            ..
        }) = &self.paste_run
        else {
            return;
        };
        let approved = alert.losses.clone();
        self.focus_grid(window, cx);
        self.write_paste_special(approved, window, cx);
    }

    pub(super) fn cycle_paste_warning_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(PasteRun {
            stage: Stage::Alert(alert),
            ..
        }) = &self.paste_run
        {
            crate::dialog_focus::cycle(&alert.focus, 2, forward, window, cx);
        }
    }

    // Called each frame: a warning that opened without a window takes its focus here.
    pub(super) fn focus_pending_paste_alert(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(PasteRun {
            stage: Stage::Alert(alert),
            ..
        }) = &mut self.paste_run
            && std::mem::take(&mut alert.focus_pending)
        {
            window.focus(&alert.cancel_focus, cx);
        }
    }
}

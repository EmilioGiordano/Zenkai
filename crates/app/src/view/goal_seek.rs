use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, GoalSeekEnd};
use zenkai_i18n::t;
use zenkai_types::WorkbookId;

use super::remove_duplicates::{Duplicates, Origin};
use super::{SAVE_AGAIN_POLL, Severity, Workspace};
use crate::actions::{ApplyGoalSeek, CloseGoalSeek, GoalSeek, KeepGoalSeek};
use crate::document::{self, EditMark, FileJob, SharedWorkbook};
use crate::goal_seek::{Checked, Field, Fields, Place, Refusal, check};
use crate::job_pill::SHOW_AFTER;
use crate::line_size::Separator;

pub(super) struct Seek {
    pub(super) checked: Checked,
    pub(super) original: String,
}

pub(super) struct Entry {
    pub(super) origin: Origin,
    pub(super) set: Entity<InputState>,
    pub(super) to: Entity<InputState>,
    pub(super) by: Entity<InputState>,
    pub(super) refused: Option<Refusal>,
    pub(super) focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
    _typing: [Subscription; 3],
}

pub(super) struct Solving {
    request: u64,
    origin: Origin,
    seek: Seek,
    cancel: Arc<AtomicBool>,
    pub(super) focus: FocusHandle,
}

// The solution written into the workbook while the status dialog is open, and what taking it
// back needs: the undo depth before it and the document's state before it.
pub(super) struct Preview {
    depth: Arc<OnceLock<usize>>,
    mark: EditMark,
}

pub(super) struct Status {
    pub(super) origin: Origin,
    pub(super) seek: Seek,
    pub(super) end: GoalSeekEnd,
    preview: Preview,
    pub(super) focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
}

#[derive(Default)]
pub(super) enum Session {
    #[default]
    Idle,
    Entry(Box<Entry>),
    Solving(Solving),
    Status(Box<Status>),
}

enum Next {
    Stale,
    Busy,
    Refused(Refusal),
    Go(Seek, SharedWorkbook),
}

fn field_state(
    initial: String,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).default_value(initial))
}

impl Workspace {
    pub(super) fn open_goal_seek(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.goal_seek {
            Session::Entry(_) => {
                self.focus_goal_field(Field::Set, window, cx);
                return;
            }
            Session::Solving(_) | Session::Status(_) => return,
            Session::Idle => {}
        }
        if self.format_dialog.is_some()
            || self.fill_series_is_open()
            || self.size_dialog.is_some()
            || self.unhide.is_some()
            || self.tab_color.is_some()
            || self.move_copy.is_some()
            || self.generate.is_some()
            || !matches!(self.duplicates, Duplicates::Idle)
            || self.condfmt_sheet_locked()
            || !matches!(self.text_columns, super::text_columns::Session::Idle)
            || self.user_is_editing(cx)
        {
            return;
        }
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        let selection = self.grid.read(cx).selection();
        let origin = Origin::of(document, selection);
        let (read_only, ready) = (
            document.read_only,
            document.workbook().is_some() && !document.has_pending(),
        );
        if read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        if !ready {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        let prefilled = selection.active == selection.corner;
        let set_text = if prefilled {
            selection.active.to_string()
        } else {
            String::new()
        };
        let set = field_state(set_text, window, cx);
        let to = field_state(String::new(), window, cx);
        let by = field_state(String::new(), window, cx);
        let typing = [&set, &to, &by].map(|input| {
            cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.apply_goal_seek(window, cx),
                InputEvent::Change => {
                    if let Session::Entry(entry) = &mut this.goal_seek {
                        entry.refused = None;
                    }
                    cx.notify();
                }
                _ => {}
            })
        });
        self.goal_seek = Session::Entry(Box::new(Entry {
            origin,
            set,
            to,
            by,
            refused: None,
            focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            _typing: typing,
        }));
        self.focus_goal_field(if prefilled { Field::To } else { Field::Set }, window, cx);
        cx.notify();
    }

    fn focus_goal_field(&self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Entry(entry) = &self.goal_seek else {
            return;
        };
        let input = match field {
            Field::Set => &entry.set,
            Field::To => &entry.to,
            Field::By => &entry.by,
        };
        input.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
    }

    pub(super) fn apply_goal_seek(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Entry(entry) = &self.goal_seek else {
            return;
        };
        let origin = entry.origin;
        let texts =
            [&entry.set, &entry.to, &entry.by].map(|input| input.read(cx).value().to_string());
        let next = match self.documents.active().filter(|d| origin.is_current(d)) {
            None => Next::Stale,
            Some(document) => match document.workbook() {
                None => Next::Busy,
                Some(workbook) => {
                    let sheet = document.sheet;
                    let names = workbook.defined_names();
                    let checked = check(
                        Fields {
                            set: &texts[0],
                            to: &texts[1],
                            by: &texts[2],
                        },
                        Place {
                            sheet,
                            sheets: &document.sheets,
                            names: &names,
                        },
                        Separator::of(zenkai_i18n::active().language()),
                        |pos| workbook.goal_seek_cell(sheet, pos),
                    );
                    match (checked, document.begin_read()) {
                        (Err(refusal), _) => Next::Refused(refusal),
                        (Ok(_), None) => Next::Busy,
                        (Ok(checked), Some(shared)) => {
                            let original = workbook
                                .cell(sheet, checked.request.change)
                                .text
                                .to_string();
                            Next::Go(Seek { checked, original }, shared)
                        }
                    }
                }
            },
        };
        match next {
            Next::Stale => {
                self.goal_seek = Session::Idle;
                self.notify(Severity::Warning, t!("goal.stale"), cx);
                self.focus_grid(window, cx);
            }
            Next::Busy => self.notify(Severity::Warning, t!("notice.still_calculating"), cx),
            Next::Refused(refusal) => {
                if let Session::Entry(entry) = &mut self.goal_seek {
                    entry.refused = Some(refusal);
                }
                self.focus_goal_field(refusal.field(), window, cx);
                cx.notify();
            }
            Next::Go(seek, shared) => self.start_goal_seek(origin, seek, shared, window, cx),
        }
    }

    fn start_goal_seek(
        &mut self,
        origin: Origin,
        seek: Seek,
        shared: SharedWorkbook,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.goal_seek_requests += 1;
        let request = self.goal_seek_requests;
        let cancel = Arc::new(AtomicBool::new(false));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let asked = seek.checked.request;
        let stop = Arc::clone(&cancel);
        self.goal_seek = Session::Solving(Solving {
            request,
            origin,
            seek,
            cancel,
            focus,
        });
        let label = t!("busy.goal_seeking");
        self.show_goal_seeking_after_delay(request, label, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { document::read_shared(&shared).goal_seek(asked, &stop) })
                .await;
            // A save that is running could still read the preview into its file.
            while let Ok(true) = this.update(cx, |this, _| this.goal_seek_waits_for_save(request)) {
                cx.background_executor().timer(SAVE_AGAIN_POLL).await;
            }
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_goal_seek(request, label, result, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while Goal Seek ran");
            }
        })
        .detach();
        cx.notify();
    }

    // A solve that ends within the stock delay never shows its pill.
    fn show_goal_seeking_after_delay(
        &mut self,
        request: u64,
        label: &'static str,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            let update = this.update(cx, |this, cx| {
                if matches!(&this.goal_seek, Session::Solving(solving) if solving.request == request)
                {
                    this.busy = Some(label.into());
                    cx.notify();
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed before the Goal Seek pill");
            }
        })
        .detach();
    }

    fn goal_seek_waits_for_save(&self, request: u64) -> bool {
        let Session::Solving(solving) = &self.goal_seek else {
            return false;
        };
        solving.request == request
            && self
                .documents
                .get(solving.origin.document)
                .is_some_and(|document| document.file_job() == FileJob::Saving)
    }

    fn finish_goal_seek(
        &mut self,
        request: u64,
        label: &str,
        result: Result<GoalSeekEnd, EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_busy(label, cx);
        if !matches!(&self.goal_seek, Session::Solving(solving) if solving.request == request) {
            return;
        }
        let Session::Solving(solving) = std::mem::take(&mut self.goal_seek) else {
            return;
        };
        let Solving { origin, seek, .. } = solving;
        let current = self
            .documents
            .active()
            .is_some_and(|document| origin.is_current(document));
        if !current {
            self.notify(Severity::Warning, t!("goal.stale"), cx);
            self.focus_grid(window, cx);
            return;
        }
        match result {
            Ok(end) => {
                let Some(preview) = self.write_goal_seek_preview(&origin, &seek, &end, window, cx)
                else {
                    self.focus_grid(window, cx);
                    return;
                };
                let status = Status {
                    origin,
                    seek,
                    end,
                    preview,
                    focus: cx.focus_handle(),
                    cancel_focus: cx.focus_handle().tab_stop(true),
                    ok_focus: cx.focus_handle().tab_stop(true),
                };
                window.focus(&status.ok_focus, cx);
                self.goal_seek = Session::Status(Box::new(status));
                cx.notify();
            }
            Err(EngineError::Cancelled) => self.focus_grid(window, cx),
            Err(EngineError::TooLarge(_)) => {
                self.notify(Severity::Warning, t!("goal.too_large"), cx);
                self.focus_grid(window, cx);
            }
            Err(error) => {
                tracing::warn!(%error, "Goal Seek could not finish");
                self.notify(Severity::Error, t!("goal.recalc_failed"), cx);
                self.focus_grid(window, cx);
            }
        }
    }

    // Cancel and Esc on either dialog, and Esc while solving. Only the status dialog has
    // written anything, and that is taken back.
    pub(super) fn close_goal_seek(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.goal_seek, Session::Idle) {
            return;
        }
        self.reset_goal_seek(window, cx);
        self.focus_grid(window, cx);
    }

    pub(super) fn reset_goal_seek(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::take(&mut self.goal_seek) {
            Session::Solving(solving) => {
                solving.cancel.store(true, Ordering::Relaxed);
                self.clear_busy(t!("busy.goal_seeking"), cx);
            }
            Session::Status(status) => {
                self.take_back_goal_seek_preview(status.origin, status.preview, window, cx)
            }
            Session::Idle | Session::Entry(_) => {}
        }
        cx.notify();
    }

    // The solution goes into the workbook as one edit, so the grid shows what the dialog
    // says. The search itself ran on a copy that is already gone. `None` when the edit was
    // refused, with the user told why.
    fn write_goal_seek_preview(
        &mut self,
        origin: &Origin,
        seek: &Seek,
        end: &GoalSeekEnd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Preview> {
        let mark = self.documents.get(origin.document)?.edit_mark();
        let depth = Arc::new(OnceLock::new());
        let request = seek.checked.request;
        let text = end.input_text.clone();
        let recorded = Arc::clone(&depth);
        let written = self.edit_on(request.sheet, window, cx, move |workbook, sheet| {
            recorded.get_or_init(|| workbook.undo_depth());
            let written = workbook.set_input(sheet, request.change, &text);
            // Cancel takes it back in an edit of its own.
            workbook.hold_dropped_steps();
            written
        });
        if !written {
            self.notify(Severity::Warning, t!("goal.not_shown"), cx);
            return None;
        }
        Some(Preview { depth, mark })
    }

    fn take_back_goal_seek_preview(
        &mut self,
        origin: Origin,
        preview: Preview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Preview { depth, mark } = preview;
        let queued = self.edit_document(origin.document, window, cx, move |workbook| {
            match depth.get() {
                Some(&depth) => workbook.take_back_past(depth),
                None => Ok(()),
            }
        });
        let forgotten = queued
            && self
                .documents
                .get_mut(origin.document)
                .is_some_and(|document| document.forget_edit_taken_back(mark));
        if forgotten {
            self.retitle = true;
        }
    }

    // OK on the status dialog: the solution is already in the workbook as one undo step.
    pub(super) fn keep_goal_seek(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Status(status) = &self.goal_seek else {
            return;
        };
        // When a job has the workbook, the steps wait for one edit more.
        if let Some(mut workbook) = self
            .documents
            .get(status.origin.document)
            .and_then(|document| document.workbook_mut())
        {
            workbook.release_dropped_steps();
        }
        self.goal_seek = Session::Idle;
        self.focus_grid(window, cx);
        cx.notify();
    }

    // The solution is in the workbook until OK or Cancel, so nothing may stack on it, be
    // saved with it, or undo it: Cancel must take back exactly that edit.
    pub(super) fn goal_seek_previews(&self, document: WorkbookId) -> bool {
        matches!(&self.goal_seek, Session::Status(status) if status.origin.document == document)
    }

    pub(super) fn goal_seek_previews_active(&self) -> bool {
        self.documents
            .active_id()
            .is_some_and(|id| self.goal_seek_previews(id))
    }

    // For Save and Save As: false, with the user told what to do, while the preview is there.
    pub(super) fn refuse_during_goal_seek_preview(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.goal_seek_previews_active() {
            return false;
        }
        self.notify(Severity::Warning, t!("goal.finish_first"), cx);
        true
    }

    // The preview can come up while a save waits for another job, a file dialog or a question,
    // so every step that goes on with a save asks this, and not only its start.
    pub(super) fn refuse_to_save_a_preview(
        &mut self,
        id: WorkbookId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.goal_seek_previews(id) {
            return false;
        }
        self.notify(Severity::Warning, t!("goal.finish_first"), cx);
        self.save_ended(id, false, window, cx);
        true
    }

    pub(super) fn goal_seek_is_solving(&self) -> bool {
        match (&self.goal_seek, self.documents.active_id()) {
            (Session::Solving(solving), Some(id)) => solving.origin.document == id,
            _ => false,
        }
    }

    pub(super) fn with_goal_seek_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(
            cx.listener(|this, _: &GoalSeek, window, cx| this.open_goal_seek(window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &ApplyGoalSeek, window, cx| this.apply_goal_seek(window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &KeepGoalSeek, window, cx| this.keep_goal_seek(window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &CloseGoalSeek, window, cx| this.close_goal_seek(window, cx)),
        )
    }
}

use gpui_kit::*;
use zenkai_engine::EngineError;
use zenkai_grid::Selection;
use zenkai_i18n::t;
use zenkai_types::{SheetId, WorkbookId};

use super::{Severity, Workspace};
use crate::dedupe::{
    self, DialogState, Inspected, Prepared, Refusal, refusal_text, stale_inspect_text, stale_text,
};
use crate::document::{self, Document};
use crate::job_pill::SHOW_AFTER;

// Where the dialog was opened from. Anything that changed it since makes the choice stale.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Origin {
    pub(super) document: WorkbookId,
    pub(super) sheet: SheetId,
    generation: u64,
    sheets_version: u64,
    edits: u64,
    pub(super) before: Selection,
}

impl Origin {
    pub(super) fn of(document: &Document, before: Selection) -> Origin {
        Origin {
            document: document.id,
            sheet: document.sheet,
            generation: document.generation(),
            sheets_version: document.sheets_version(),
            edits: document.edit_count(),
            before,
        }
    }

    pub(super) fn is_current(&self, document: &Document) -> bool {
        document.id == self.document
            && document.sheet == self.sheet
            && document.generation() == self.generation
            && document.edit_count() == self.edits
    }

    // The sheets of its document are not those it had: `sheet` may name another one.
    pub(super) fn sheets_changed(&self, generation: u64, version: u64) -> bool {
        self.generation == generation && self.sheets_version != version
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    Expand,
    Continue,
}

pub(super) struct Warning {
    pub(super) origin: Origin,
    pub(super) selected: Prepared,
    pub(super) expanded: Result<Prepared, Refusal>,
    pub(super) choice: Choice,
    pub(super) focus: FocusHandle,
    pub(super) choices_focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) confirm_focus: FocusHandle,
}

pub(super) struct Dialog {
    pub(super) origin: Origin,
    pub(super) state: DialogState,
    pub(super) focus: FocusHandle,
    pub(super) all_focus: FocusHandle,
    pub(super) none_focus: FocusHandle,
    pub(super) headers_focus: FocusHandle,
    pub(super) list_focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
    pub(super) scroll: UniformListScrollHandle,
}

#[derive(Default)]
pub(super) enum Duplicates {
    #[default]
    Idle,
    Inspecting {
        request: u64,
    },
    Warning(Box<Warning>),
    Dialog(Box<Dialog>),
}

impl Workspace {
    pub(super) fn remove_duplicates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.duplicates {
            Duplicates::Dialog(dialog) => {
                window.focus(&dialog.list_focus, cx);
                return;
            }
            Duplicates::Inspecting { .. } | Duplicates::Warning(_) => return,
            Duplicates::Idle => {}
        }
        if self.format_dialog.is_some()
            || self.fill_series_is_open()
            || self.size_dialog.is_some()
            || self.paste_special.is_some()
            || self.unhide.is_some()
            || self.tab_color.is_some()
            || self.move_copy.is_some()
            || self.generate.is_some()
            || self.condfmt_sheet_locked()
            || !matches!(self.text_columns, super::text_columns::Session::Idle)
            || self.user_is_editing(cx)
        {
            return;
        }
        if self.refuse_several_areas(cx) {
            return;
        }
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        let selection = self.grid.read(cx).selection();
        let origin = Origin::of(document, selection);
        let sheet = origin.sheet;
        let (read_only, shared) = (document.read_only, document.begin_read());
        let sheet_name = document
            .sheets
            .iter()
            .find(|info| info.id == sheet)
            .map(|info| info.name.clone())
            .unwrap_or_default();
        if read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        let Some(shared) = shared else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        self.duplicates_requests += 1;
        let request = self.duplicates_requests;
        self.duplicates = Duplicates::Inspecting { request };
        let label = t!("busy.reading", name = sheet_name);
        self.show_inspecting_after_delay(request, label.clone(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let inspected = cx
                .background_executor()
                .spawn(async move {
                    dedupe::inspect(
                        &document::read_shared(&shared),
                        sheet,
                        selection.range(),
                        selection.active,
                    )
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_inspecting(request, &label, origin, inspected, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while duplicates were inspected");
            }
        })
        .detach();
    }

    // A read that ends within the stock delay never shows its pill.
    fn show_inspecting_after_delay(&mut self, request: u64, label: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            let update = this.update(cx, |this, cx| {
                if matches!(this.duplicates, Duplicates::Inspecting { request: now } if now == request)
                {
                    this.busy = Some(label.into());
                    cx.notify();
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed before the reading pill");
            }
        })
        .detach();
    }

    fn finish_inspecting(
        &mut self,
        request: u64,
        label: &str,
        origin: Origin,
        inspected: Result<Inspected, EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_busy(label, cx);
        if !matches!(self.duplicates, Duplicates::Inspecting { request: now } if now == request) {
            return;
        }
        self.duplicates = Duplicates::Idle;
        let current = self
            .documents
            .active()
            .is_some_and(|document| origin.is_current(document));
        if !current {
            self.notify(Severity::Warning, stale_inspect_text(), cx);
            return;
        }
        match inspected {
            Err(error) => self.notify(Severity::Error, error.to_string(), cx),
            Ok(Inspected::Refused(refusal)) => self.refuse_duplicates(refusal, cx),
            Ok(Inspected::Ready(prepared)) => {
                self.open_duplicates_dialog(origin, prepared, window, cx)
            }
            Ok(Inspected::Adjacent { selected, expanded }) => {
                self.open_duplicates_warning(origin, selected, expanded, window, cx)
            }
        }
    }

    pub(super) fn refuse_duplicates(&mut self, refusal: Refusal, cx: &mut Context<Self>) {
        let severity = match refusal {
            Refusal::Empty => Severity::Info,
            Refusal::Merged(_) | Refusal::TooLarge | Refusal::Array(_) | Refusal::TooManyCells => {
                Severity::Warning
            }
        };
        self.notify(severity, refusal_text(refusal), cx);
    }

    fn open_duplicates_warning(
        &mut self,
        origin: Origin,
        selected: Prepared,
        expanded: Result<Prepared, Refusal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let warning = Warning {
            origin,
            selected,
            expanded,
            choice: Choice::Expand,
            focus: cx.focus_handle(),
            choices_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            confirm_focus: cx.focus_handle().tab_stop(true),
        };
        window.focus(&warning.choices_focus, cx);
        self.duplicates = Duplicates::Warning(Box::new(warning));
        cx.notify();
    }

    fn open_duplicates_dialog(
        &mut self,
        origin: Origin,
        prepared: Prepared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = prepared.range;
        self.grid
            .update(cx, |grid, cx| grid.select(range.start, range.end, cx));
        let dialog = Dialog {
            origin,
            state: DialogState::new(prepared),
            focus: cx.focus_handle(),
            all_focus: cx.focus_handle().tab_stop(true),
            none_focus: cx.focus_handle().tab_stop(true),
            headers_focus: cx.focus_handle().tab_stop(true),
            list_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
        };
        window.focus(&dialog.list_focus, cx);
        self.duplicates = Duplicates::Dialog(Box::new(dialog));
        cx.notify();
    }

    pub(super) fn confirm_duplicate_warning(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.duplicates, Duplicates::Warning(_)) {
            return;
        }
        let Duplicates::Warning(warning) = std::mem::take(&mut self.duplicates) else {
            return;
        };
        let Warning {
            origin,
            selected,
            expanded,
            choice,
            ..
        } = *warning;
        let current = self
            .documents
            .active()
            .is_some_and(|document| origin.is_current(document));
        if !current {
            self.notify(Severity::Warning, stale_text(), cx);
            self.focus_grid(window, cx);
            return;
        }
        let chosen = match choice {
            Choice::Continue => Ok(selected),
            Choice::Expand => expanded,
        };
        match chosen {
            Ok(prepared) => self.open_duplicates_dialog(origin, prepared, window, cx),
            Err(refusal) => {
                self.refuse_duplicates(refusal, cx);
                self.focus_grid(window, cx);
            }
        }
    }

    pub(super) fn focus_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    // Cancel, Esc and a window close: the selection goes back to what it was before the
    // dialog selected the target, also after Expand redrew it.
    pub(super) fn close_duplicates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::take(&mut self.duplicates) {
            Duplicates::Idle => return,
            Duplicates::Dialog(dialog) => {
                let before = dialog.origin.before;
                self.grid
                    .update(cx, |grid, cx| grid.select(before.active, before.corner, cx));
            }
            Duplicates::Inspecting { .. } | Duplicates::Warning(_) => {}
        }
        self.focus_grid(window, cx);
    }
}

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32};

use gpui_kit::*;
use zenkai_engine::{ColumnFormat, EngineError, SplitPlan, SplitRefusal, TextToColumns};
use zenkai_i18n::t;
use zenkai_types::{CellPos, MAX_COLS, MAX_ROWS, Range};

use super::remove_duplicates::Origin;
use super::text_columns::{Phase, Session, Step, absolute, field_text};
use super::text_columns_report::plan_is_clean;
use super::{Severity, Workspace};
use crate::document::{self, SharedWorkbook};
use crate::job_pill::SHOW_AFTER;

impl Workspace {
    pub(super) fn text_finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(_) = &self.text_columns else {
            return;
        };
        if self.text_wizard_busy_or_advanced() {
            return;
        }
        let origin = match &self.text_columns {
            Session::Open(wizard) => wizard.origin,
            Session::Idle => return,
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        if !origin.is_current(document) {
            self.text_columns = Session::Idle;
            self.notify(Severity::Warning, t!("ttc.refuse.stale"), cx);
            self.focus_grid(window, cx);
            return;
        }
        let sheet = document.sheet;
        let sheet_name = document
            .sheets
            .iter()
            .find(|info| info.id == sheet)
            .map(|info| info.name.clone())
            .unwrap_or_default();
        let Some(shared) = document.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let typed = match &self.text_columns {
            Session::Open(wizard) => field_text(&wizard.destination_text, cx),
            Session::Idle => return,
        };
        let destination = {
            let workbook = document::read_shared(&shared);
            match workbook.text_to_columns_destination(sheet, typed.trim()) {
                Ok(destination) => destination,
                Err(SplitRefusal::OtherSheet) => {
                    self.fail_text_destination(
                        t!("ttc.dest.other_sheet", sheet = sheet_name).to_string(),
                        window,
                        cx,
                    );
                    return;
                }
                Err(_) => {
                    self.fail_text_destination(t!("ttc.dest.invalid").to_string(), window, cx);
                    return;
                }
            }
        };
        if let Session::Open(wizard) = &mut self.text_columns {
            wizard.destination = destination;
            wizard.destination_error = None;
        }
        let (job, all_skipped) = match &self.text_columns {
            Session::Open(wizard) => {
                let mut job = wizard.job();
                job.destination = destination;
                let widest = wizard.widest();
                let kept = (0..widest)
                    .filter(|piece| wizard.format(*piece) != ColumnFormat::Skip)
                    .count();
                (job, widest > 0 && kept == 0)
            }
            Session::Idle => return,
        };
        if all_skipped {
            self.fail_text_all_skipped(window, cx);
            return;
        }
        self.start_text_scan(job, origin, shared, window, cx);
    }

    fn text_wizard_busy_or_advanced(&self) -> bool {
        match &self.text_columns {
            Session::Open(wizard) => wizard.phase != Phase::Editing || wizard.advanced_open,
            Session::Idle => true,
        }
    }

    fn fail_text_destination(
        &mut self,
        error: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.step = Step::Three;
        wizard.destination_error = Some(error);
        wizard.all_skipped = false;
        let focus = wizard.destination_text.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn fail_text_all_skipped(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.step = Step::Three;
        wizard.all_skipped = true;
        wizard.destination_error = None;
        let focus = wizard.columns_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn start_text_scan(
        &mut self,
        job: TextToColumns,
        origin: Origin,
        shared: SharedWorkbook,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text_columns_requests += 1;
        let request = self.text_columns_requests;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        if let Session::Open(wizard) = &mut self.text_columns {
            wizard.phase = Phase::Scanning;
            wizard.cancel = Arc::clone(&cancel);
            wizard.plan = None;
            wizard.job = Some(job.clone());
        }
        let sheet = origin.sheet;
        let label = t!("busy.checking_selection");
        let label_text = label.to_string();
        let show_label = label_text.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            let update = this.update(cx, |this, cx| {
                if matches!(&this.text_columns, Session::Open(wizard) if wizard.phase == Phase::Scanning)
                {
                    this.busy = Some(show_label.into());
                    cx.notify();
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed before the Text to Columns scan pill");
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let planned = cx
                .background_executor()
                .spawn(async move {
                    let workbook = document::read_shared(&shared);
                    workbook.plan_text_to_columns(sheet, &job, &stop, &AtomicU32::new(0))
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_text_scan(request, label, planned, window, cx);
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while Text to Columns scanned");
            }
        })
        .detach();
        cx.notify();
    }

    fn finish_text_scan(
        &mut self,
        request: u64,
        label: &str,
        planned: Result<SplitPlan, EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_busy(label, cx);
        if request != self.text_columns_requests {
            return;
        }
        let Session::Open(_) = &self.text_columns else {
            return;
        };
        let Some(document) = self.documents.active() else {
            self.text_columns = Session::Idle;
            return;
        };
        let origin = match &self.text_columns {
            Session::Open(wizard) => wizard.origin,
            Session::Idle => return,
        };
        if !origin.is_current(document) {
            self.text_columns = Session::Idle;
            self.notify(Severity::Warning, t!("ttc.refuse.stale"), cx);
            self.focus_grid(window, cx);
            return;
        }
        match planned {
            Err(EngineError::Cancelled) => {
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                    wizard.plan = None;
                }
                self.notify(Severity::Info, t!("ttc.cancelled"), cx);
            }
            Err(EngineError::TextToColumns(refusal)) => self.fail_text_scan(refusal, window, cx),
            Err(error) => {
                tracing::warn!(%error, "Text to Columns scan failed");
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                }
                self.notify(Severity::Warning, error.to_string(), cx);
            }
            Ok(plan) => {
                if plan_is_clean(&plan) {
                    let job = match &self.text_columns {
                        Session::Open(wizard) => wizard.job.clone(),
                        Session::Idle => None,
                    };
                    if let Some(job) = job {
                        self.start_text_split(job, plan, origin, window, cx);
                    }
                } else if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Confirming;
                    wizard.plan = Some(plan);
                    let focus = wizard.confirm_cancel_focus.clone();
                    window.focus(&focus, cx);
                    cx.notify();
                }
            }
        }
    }

    fn fail_text_scan(
        &mut self,
        refusal: SplitRefusal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = |range: Range| range.to_string();
        match refusal {
            SplitRefusal::EverySkipped => self.fail_text_all_skipped(window, cx),
            SplitRefusal::Merged(range) => {
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                    wizard.step = Step::Three;
                }
                self.notify(
                    Severity::Warning,
                    t!("ttc.dest.merged", range = name(range)),
                    cx,
                );
                self.focus_text_destination(window, cx);
            }
            SplitRefusal::Array(range) => {
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                    wizard.step = Step::Three;
                }
                self.notify(
                    Severity::Warning,
                    t!("ttc.dest.array", range = name(range)),
                    cx,
                );
                self.focus_text_destination(window, cx);
            }
            SplitRefusal::Overlap => {
                let error = self.text_overlap_text();
                self.fail_text_destination(error, window, cx);
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                }
                cx.notify();
            }
            SplitRefusal::PastLastColumn => {
                let error = self.text_past_end_text();
                self.fail_text_destination(error, window, cx);
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                }
                cx.notify();
            }
            SplitRefusal::PastLastRow => {
                let error = self.text_past_rows_text();
                self.fail_text_destination(error, window, cx);
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                }
                cx.notify();
            }
            SplitRefusal::TooLarge => {
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                    let focus = wizard.finish_focus.clone();
                    window.focus(&focus, cx);
                }
                self.notify(Severity::Warning, t!("ttc.refuse.too_large"), cx);
            }
            SplitRefusal::OtherSheet | SplitRefusal::InvalidDestination => {
                self.fail_text_destination(t!("ttc.dest.invalid").to_string(), window, cx);
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                }
                cx.notify();
            }
            SplitRefusal::SeveralColumns | SplitRefusal::Nothing | SplitRefusal::Filtered => {
                self.text_columns = Session::Idle;
                self.notify(Severity::Warning, t!("ttc.refuse.stale"), cx);
                self.focus_grid(window, cx);
            }
        }
    }

    fn focus_text_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        let focus = wizard.destination_text.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn text_overlap_text(&self) -> String {
        let (destination, source, widest) = match &self.text_columns {
            Session::Open(wizard) => (wizard.destination, wizard.source, wizard.widest().max(1)),
            Session::Idle => return t!("ttc.dest.invalid").to_string(),
        };
        let written = Range::new(
            destination,
            CellPos::new(
                destination.row.offset(i64::from(source.rows()) - 1),
                destination.col.offset(widest as i64 - 1),
            ),
        );
        let meeting = Range::new(
            CellPos::new(
                written.start.row.max(source.start.row),
                written.start.col.max(source.start.col),
            ),
            CellPos::new(
                written.end.row.min(source.end.row),
                written.end.col.min(source.end.col),
            ),
        );
        t!(
            "ttc.dest.overlap",
            dest = absolute(destination),
            written = meeting.to_string(),
            src = source.to_string(),
            def = absolute(source.start)
        )
        .to_string()
    }

    fn text_past_end_text(&self) -> String {
        let (destination, widest) = match &self.text_columns {
            Session::Open(wizard) => (wizard.destination, wizard.widest().max(1)),
            Session::Idle => return t!("ttc.dest.invalid").to_string(),
        };
        let fit = u32::from(MAX_COLS).saturating_sub(u32::from(destination.col.get()));
        t!(
            "ttc.dest.past_end",
            n = widest as u64,
            m = u64::from(fit),
            dest = absolute(destination)
        )
        .to_string()
    }

    fn text_past_rows_text(&self) -> String {
        let (destination, rows) = match &self.text_columns {
            Session::Open(wizard) => (wizard.destination, wizard.source.rows()),
            Session::Idle => return t!("ttc.dest.invalid").to_string(),
        };
        let fit = MAX_ROWS.saturating_sub(destination.row.get());
        t!(
            "ttc.dest.past_rows",
            n = u64::from(rows),
            m = u64::from(fit),
            dest = absolute(destination)
        )
        .to_string()
    }
}

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32};

use gpui_kit::*;
use zenkai_engine::{ColumnFormat, EngineError, SplitPlan, SplitRefusal, TextToColumns, Workbook};
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId};

use super::format_painter::edit_error_text;
use super::remove_duplicates::Origin;
use super::text_columns::{Phase, Session, Step, field_text};
use super::text_columns_report::{overlap_text, past_end_text, past_rows_text, plan_is_clean};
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
        if let Session::Open(wizard) = &mut self.text_columns {
            wizard.open_list = None;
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
            .map(|info| info.name.clone());
        let Some(shared) = document.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let typed = match &self.text_columns {
            Session::Open(wizard) => field_text(&wizard.destination_text, cx),
            Session::Idle => return,
        };
        let found = document
            .workbook()
            .map(|workbook| workbook.text_to_columns_destination(sheet, typed.trim()));
        let destination = {
            let Some(found) = found else {
                self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
                return;
            };
            match found {
                Ok(destination) => destination,
                Err(SplitRefusal::OtherSheet) => {
                    let error = match sheet_name {
                        Some(name) => t!("ttc.dest.other_sheet", sheet = name).to_string(),
                        None => t!("ttc.dest.invalid").to_string(),
                    };
                    self.fail_text_destination(error, window, cx);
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
        wizard.phase = Phase::Editing;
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
            wizard.open_list = None;
            wizard.scan_request = request;
            wizard.cancel = Arc::clone(&cancel);
            wizard.plan = None;
            wizard.job = Some(job.clone());
            // Esc cancels the scan only from inside the dialog, not from a field that was focused.
            window.focus(&wizard.focus.clone(), cx);
        }
        let sheet = origin.sheet;
        let label = t!("busy.checking_selection");
        let show_label = label.to_string();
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
            let (planned, columns) = cx
                .background_executor()
                .spawn(async move {
                    let workbook = document::read_shared(&shared);
                    let planned =
                        workbook.plan_text_to_columns(sheet, &job, &stop, &AtomicU32::new(0));
                    let columns = refused_width(&workbook, sheet, &job, &stop, &planned);
                    (planned, columns)
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_text_scan(request, label, (planned, columns), window, cx);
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
        (planned, columns): (Result<SplitPlan, EngineError>, Option<usize>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_busy(label, cx);
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        if !scan_is_current(wizard.phase, wizard.scan_request, request)
            || request != self.text_columns_requests
        {
            return;
        }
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
                    window.focus(&wizard.finish_focus.clone(), cx);
                }
                self.notify(Severity::Info, t!("ttc.cancelled"), cx);
            }
            Err(EngineError::TextToColumns(refusal)) => {
                self.fail_text_scan(refusal, columns, window, cx)
            }
            Err(error) => {
                tracing::warn!(%error, "Text to Columns scan failed");
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                    window.focus(&wizard.finish_focus.clone(), cx);
                }
                self.notify(Severity::Warning, edit_error_text(&error), cx);
            }
            Ok(plan) => {
                if plan_is_clean(&plan) {
                    let job = match &self.text_columns {
                        Session::Open(wizard) => wizard.job.clone(),
                        Session::Idle => None,
                    };
                    if let Some(job) = job {
                        self.start_text_split(job, origin, window, cx);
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
        columns: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        let (destination, source) = (wizard.destination, wizard.source);
        let columns = columns.unwrap_or_else(|| wizard.widest());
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
                let error = overlap_text(destination, source, columns);
                self.refuse_text_destination(error, window, cx);
            }
            SplitRefusal::PastLastColumn => {
                let error = past_end_text(destination, columns);
                self.refuse_text_destination(error, window, cx);
            }
            SplitRefusal::PastLastRow => {
                let error = past_rows_text(destination, source.rows());
                self.refuse_text_destination(error, window, cx);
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
                let error = t!("ttc.dest.invalid").to_string();
                self.refuse_text_destination(error, window, cx);
            }
            SplitRefusal::SeveralColumns | SplitRefusal::Nothing | SplitRefusal::Filtered => {
                self.text_columns = Session::Idle;
                self.notify(Severity::Warning, t!("ttc.refuse.stale"), cx);
                self.focus_grid(window, cx);
            }
        }
    }

    fn refuse_text_destination(
        &mut self,
        error: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fail_text_destination(error, window, cx);
        if let Session::Open(wizard) = &mut self.text_columns {
            wizard.phase = Phase::Editing;
        }
        cx.notify();
    }

    fn focus_text_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        let focus = wizard.destination_text.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }
}

// A scan result lands only on the wizard that is still waiting for that very scan.
fn scan_is_current(phase: Phase, waiting_for: u64, request: u64) -> bool {
    phase == Phase::Scanning && waiting_for == request
}

// The refusals that quote a column count need the whole selection's, not the preview's. The
// scan stopped before it could report them, so the same selection is planned in place, where
// nothing overlaps and the destination cannot run out of columns.
fn refused_width(
    workbook: &Workbook,
    sheet: SheetId,
    job: &TextToColumns,
    stop: &AtomicBool,
    planned: &Result<SplitPlan, EngineError>,
) -> Option<usize> {
    let quotes_columns = matches!(
        planned,
        Err(EngineError::TextToColumns(
            SplitRefusal::Overlap | SplitRefusal::PastLastColumn
        ))
    );
    if !quotes_columns {
        return None;
    }
    let mut in_place = job.clone();
    in_place.destination = job.source.start;
    workbook
        .plan_text_to_columns(sheet, &in_place, stop, &AtomicU32::new(0))
        .ok()
        .map(|plan| usize::from(plan.widest))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use zenkai_engine::{
        Consecutive, Delimiter, Engine, EngineError, Qualifier, Split, SplitRefusal, TextToColumns,
        Workbook, YearlessDates,
    };
    use zenkai_types::{CellPos, Language, Range};

    use super::{refused_width, scan_is_current};
    use crate::view::text_columns::Phase;

    const IN_2026: YearlessDates = YearlessDates {
        language: Language::English,
        this_year: 2026,
    };

    #[test]
    fn a_scan_result_lands_only_on_the_wizard_still_waiting_for_it() {
        assert!(scan_is_current(Phase::Scanning, 4, 4));
        assert!(!scan_is_current(Phase::Scanning, 5, 4));
        assert!(!scan_is_current(Phase::Editing, 4, 4));
        assert!(!scan_is_current(Phase::Confirming, 4, 4));
    }

    #[test]
    fn a_refusal_that_quotes_columns_gets_the_width_of_the_whole_selection() {
        let mut workbook = Workbook::new_empty().unwrap();
        let sheet = workbook.sheets().remove(0).id;
        for (row, text) in ["a;b", "c;d;e;f"].iter().enumerate() {
            let at = CellPos::parse_a1(&format!("A{}", row + 1)).unwrap();
            workbook.set_input(sheet, at, text).unwrap();
        }
        let mut job = TextToColumns::new(Range::parse_a1("A1:A2").unwrap(), IN_2026);
        job.destination = CellPos::parse_a1("A2").unwrap();
        job.split = Split::Delimited {
            delimiters: vec![Delimiter::Semicolon],
            consecutive: Consecutive::EachSplits,
            qualifier: Qualifier::None,
        };
        let stop = AtomicBool::new(false);
        let planned = workbook.plan_text_to_columns(sheet, &job, &stop, &Default::default());
        assert!(matches!(
            planned,
            Err(EngineError::TextToColumns(SplitRefusal::Overlap))
        ));
        assert_eq!(
            refused_width(&workbook, sheet, &job, &stop, &planned),
            Some(4)
        );
        let refused_elsewhere = Err(EngineError::TextToColumns(SplitRefusal::TooLarge));
        assert_eq!(
            refused_width(&workbook, sheet, &job, &stop, &refused_elsewhere),
            None
        );
    }
}

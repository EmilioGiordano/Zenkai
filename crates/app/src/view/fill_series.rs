use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use zenkai_engine::{Engine, SeriesReach, SeriesRefusal, SeriesRequest, is_date_format};
use zenkai_i18n::t;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, ValueKind, WorkbookId};

use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::fill_series::{Axis, FocusTarget, Kind, Unit, array_text, merged_text};

#[derive(Clone, Debug)]
pub(super) struct FilledStats {
    pub(super) written: Range,
    pub(super) reach: SeriesReach,
    pub(super) columns: bool,
}

#[derive(Clone, Debug)]
pub(super) enum RunOutcome {
    Waiting,
    Cancelled,
    Failed(String),
    Unchanged,
    Filled(FilledStats),
}

pub(super) struct Dialog {
    pub(super) origin: Origin,
    pub(super) axis: Axis,
    pub(super) kind: Kind,
    pub(super) unit: Unit,
    pub(super) step: Entity<InputState>,
    pub(super) stop: Entity<InputState>,
    pub(super) refused: Option<String>,
    pub(super) refused_target: Option<FocusTarget>,
    pub(super) focus: FocusHandle,
    pub(super) axis_focus: FocusHandle,
    pub(super) kind_focus: FocusHandle,
    pub(super) unit_focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) ok_focus: FocusHandle,
    _typing: [Subscription; 2],
}

pub(super) struct Warning {
    pub(super) dialog: Box<Dialog>,
    pub(super) request: SeriesRequest,
    pub(super) total: u64,
    pub(super) count: String,
    pub(super) back_to: FocusTarget,
    pub(super) focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) replace_focus: FocusHandle,
}

pub(super) struct Planning {
    pub(super) id: u64,
    pub(super) dialog: Box<Dialog>,
    pub(super) request: SeriesRequest,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) focus: FocusHandle,
}

pub(super) struct Running {
    pub(super) id: WorkbookId,
    pub(super) origin: Origin,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) outcome: Arc<Mutex<RunOutcome>>,
    pub(super) mark: crate::document::EditMark,
    pub(super) focus: FocusHandle,
}

#[derive(Default)]
pub(super) enum Session {
    #[default]
    Idle,
    Entry(Box<Dialog>),
    Warning(Box<Warning>),
    Planning(Planning),
    Running(Running),
}

fn field_state(
    initial: String,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).default_value(initial))
}

// The engine checks a single cell without a Stop value before its seeds; the
// dialog names a bad seed first, as Validation.html draws, so only that case
// is checked here and the plan answers everything else.
pub(super) fn seed_cells(range: Range, axis: Axis, skipped: &HashSet<u32>) -> Vec<CellPos> {
    match axis {
        Axis::Columns => (range.start.col.get()..=range.end.col.get())
            .map(|col| CellPos::new(range.start.row, ColIdx::clamped(i64::from(col))))
            .collect(),
        Axis::Rows => (range.start.row.get()..=range.end.row.get())
            .filter(|row| !skipped.contains(row))
            .map(|row| CellPos::new(RowIdx::clamped(i64::from(row)), range.start.col))
            .collect(),
    }
}

impl Workspace {
    pub(super) fn fill_series_running(&self) -> bool {
        matches!(self.fill_series, Session::Planning(_) | Session::Running(_))
    }

    pub(super) fn open_fill_series(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.fill_series {
            Session::Entry(dialog) => {
                window.focus(&dialog.axis_focus, cx);
                return;
            }
            Session::Warning(warning) => {
                window.focus(&warning.cancel_focus, cx);
                return;
            }
            Session::Planning(_) | Session::Running(_) => {
                self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
                return;
            }
            Session::Idle => {}
        }
        if self.fill_run.is_some()
            || self.format_dialog.is_some()
            || self.size_dialog.is_some()
            || self.paste_special.is_some()
            || self.unhide.is_some()
            || self.tab_color.is_some()
            || self.generate.is_some()
            || !matches!(self.duplicates, super::remove_duplicates::Duplicates::Idle)
            || !matches!(self.goal_seek, super::goal_seek::Session::Idle)
            || self.user_is_editing(cx)
        {
            return;
        }
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        let selection = self.grid.read(cx).selection();
        let origin = Origin::of(document, selection);
        if document.read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        let (sheet, range) = (origin.sheet, origin.before.range());
        if document.has_pending() {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        let Some(workbook) = document.workbook() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let blocker = workbook.fill_blocker(sheet, range);
        let first = workbook.cell(sheet, range.start);
        drop(workbook);
        match blocker {
            Ok(None) => {}
            Ok(Some(SeriesRefusal::Merged(hit))) => {
                self.notify(Severity::Warning, merged_text(hit), cx);
                return;
            }
            Ok(Some(SeriesRefusal::Array(hit))) => {
                self.notify(Severity::Warning, array_text(hit), cx);
                return;
            }
            Ok(Some(_)) | Err(_) => {
                self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
                return;
            }
        }
        let axis = Axis::of(range);
        let kind = if first.kind == ValueKind::Number
            && first.number.is_some()
            && is_date_format(&first.style.num_fmt)
        {
            Kind::Date
        } else {
            Kind::Linear
        };
        let step = field_state("1".to_string(), window, cx);
        let stop = field_state(String::new(), window, cx);
        let typing = [&step, &stop].map(|input| {
            cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.apply_fill_series(window, cx),
                InputEvent::Change => {
                    if let Session::Entry(dialog) = &mut this.fill_series {
                        dialog.refused = None;
                        dialog.refused_target = None;
                    }
                    cx.notify();
                }
                _ => {}
            })
        });
        let dialog = Dialog {
            origin,
            axis,
            kind,
            unit: Unit::Day,
            step,
            stop,
            refused: None,
            refused_target: None,
            focus: cx.focus_handle(),
            axis_focus: cx.focus_handle().tab_stop(true),
            kind_focus: cx.focus_handle().tab_stop(true),
            unit_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            _typing: typing,
        };
        window.focus(&dialog.axis_focus, cx);
        self.fill_series = Session::Entry(Box::new(dialog));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use zenkai_types::{CellPos, ColIdx, Range, RowIdx};

    use super::seed_cells;
    use crate::fill_series::Axis;

    fn at(row: i64, col: i64) -> CellPos {
        CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
    }

    #[test]
    fn a_series_in_columns_seeds_from_the_first_row_of_each_column() {
        let range = Range::new(at(1, 0), at(4, 2));
        let seeds = seed_cells(range, Axis::Columns, &HashSet::new());
        assert_eq!(seeds, [at(1, 0), at(1, 1), at(1, 2)]);
    }

    #[test]
    fn a_series_in_rows_seeds_from_the_first_column_and_skips_filtered_rows() {
        let range = Range::new(at(0, 1), at(3, 3));
        let skipped = HashSet::from([1, 2]);
        let seeds = seed_cells(range, Axis::Rows, &skipped);
        assert_eq!(seeds, [at(0, 1), at(3, 1)]);
    }
}

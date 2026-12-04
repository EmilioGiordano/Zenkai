use gpui_kit::*;
use zenkai_engine::{EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::Range;

use super::{Severity, Workspace};

// Runs `apply` on every area in one undo step. When a later area fails, the earlier ones
// are taken back, so a command never leaves some areas changed and others not.
pub(super) fn in_every_area(
    wb: &mut Workbook,
    areas: &[Range],
    mut apply: impl FnMut(&mut Workbook, Range) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    if let [only] = areas {
        return apply(wb, *only);
    }
    let depth = wb.undo_depth();
    let applied = wb.as_one_undo_step(|wb| areas.iter().try_for_each(|area| apply(wb, *area)));
    if applied.is_err() {
        wb.take_back_past(depth)?;
    }
    applied
}

impl Workspace {
    // Every selected area, the one holding the active cell first: for the commands Excel
    // applies to all of them. The others go through `single_area` or `refuse_several_areas`.
    pub(super) fn selected_areas(&self, cx: &App) -> Vec<Range> {
        self.grid.read(cx).selected_areas()
    }

    // The area holding the active cell, for what is about the active cell and not about
    // the commands the selection is applied to.
    pub(super) fn primary_area(&self, cx: &App) -> Range {
        self.grid.read(cx).selection().range()
    }

    // For the commands Excel refuses on several areas: the only area, or a notice and no
    // command at all, so nothing ever acts on one area while all are highlighted.
    pub(super) fn single_area(&mut self, cx: &mut Context<Self>) -> Option<Range> {
        if self.refuse_several_areas(cx) {
            return None;
        }
        Some(self.primary_area(cx))
    }

    pub(super) fn refuse_several_areas(&mut self, cx: &mut Context<Self>) -> bool {
        if self.grid.read(cx).selected_areas().len() < 2 {
            return false;
        }
        self.notify(Severity::Warning, t!("notice.multiple_selections"), cx);
        true
    }
}

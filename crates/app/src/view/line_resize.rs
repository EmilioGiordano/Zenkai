use std::rc::Rc;

use gpui_kit::*;
use zenkai_grid::{LineResize, SizeTip};
use zenkai_types::Range;

use super::Workspace;
use crate::calm::Calm;
use crate::line_size::{LineRuns, Separator, Size};
use crate::line_size_apply;
use crate::line_size_text;

pub(super) fn size_tip() -> SizeTip {
    Rc::new(|axis, pixels, cx| {
        let separator = Separator::of(zenkai_i18n::active().language());
        Calm::of(cx)
            .tip(div())
            .child(line_size_text::size_tip(axis, pixels, separator))
            .into_any_element()
    })
}

impl Workspace {
    // The end of a border drag: every line it applies to takes the dragged line's size in
    // one undo step. When nothing is written the dragged line goes back to its size.
    pub(super) fn resize_lines(
        &mut self,
        resize: LineResize,
        areas: &[Range],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self.active_sheet().zip(LineRuns::of(resize.axis(), areas));
        let written = target.is_some_and(|(sheet, lines)| {
            let size = Size::Pixels(resize.size());
            self.edit_on(sheet, window, cx, move |workbook, sheet| {
                line_size_apply::apply_runs(workbook, sheet, &lines, size)
            })
        });
        if !written {
            self.grid
                .update(cx, |grid, cx| grid.revert_resize(resize, cx));
        }
    }
}

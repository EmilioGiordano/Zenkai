use gpui_kit::*;

use super::CsvPreview;
use super::fit;
use super::render::RING_ROOM;

const AROUND_THE_TABLE: [usize; 4] = [0, 1, 2, 4];
const GAPS_IN_THE_SECTION: f32 = 4.0;
const GAP_BETWEEN_BLOCKS: f32 = 12.0;

impl CsvPreview {
    // The height the preview may take: what the middle part of the dialog has, less the blocks
    // around the preview and the gaps between all five, as the previous frame laid them out.
    // None until a frame has been laid out.
    fn free_height(&self, scale: f32) -> Option<f32> {
        let viewport = f32::from(self.section_scroll.bounds().size.height);
        if viewport <= 0.0 {
            return None;
        }
        let mut taken = 2.0 * RING_ROOM + GAPS_IN_THE_SECTION * GAP_BETWEEN_BLOCKS * scale;
        for block in AROUND_THE_TABLE {
            taken += f32::from(self.section_scroll.bounds_for_item(block)?.size.height);
        }
        Some(viewport - taken)
    }

    fn measured_fit(&self, scale: f32) -> Option<(usize, bool)> {
        let free = self.free_height(scale)?;
        Some((fit::rows_for(free, scale), fit::scrolls(free, scale)))
    }

    pub(super) fn fit_to_measure(&mut self, scale: f32) {
        if let Some((rows, scrolls)) = self.measured_fit(scale) {
            self.rows_changed(rows);
            self.section_scrolls = scrolls;
        }
    }

    fn measure_changed(&self, scale: f32) -> bool {
        self.measured_fit(scale).is_some_and(|(rows, scrolls)| {
            rows != self.rows_shown || scrolls != self.section_scrolls
        })
    }
}

// The rows follow the layout of the frame before, so a frame whose layout asks for another
// count is followed by one that has it. The count depends on no block it changes, so it settles.
pub(super) fn measure_listener(preview: Entity<CsvPreview>) -> impl IntoElement {
    canvas(
        move |_, window, cx| {
            let scale = f32::from(window.rem_size()) / 16.0;
            let preview = preview.clone();
            cx.defer(move |cx| {
                preview.update(cx, |this, cx| {
                    if this.measure_changed(scale) {
                        cx.notify();
                    }
                });
            });
        },
        |_, (), _, _| (),
    )
    .absolute()
    .size_0()
}

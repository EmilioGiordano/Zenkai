use gpui_kit::component::RopeExt;
use gpui_kit::{ClickEvent, Context, TextLayout, Window, point, px};

use super::Workspace;

// Where in the text shown in the bar the click fell, in bytes: the end past the text. A key
// that clicks has no place.
pub(super) fn caret_at(layout: &TextLayout, event: &ClickEvent) -> Option<usize> {
    if matches!(event, ClickEvent::Keyboard(_)) {
        return None;
    }
    let bounds = layout.bounds();
    let clicked = event.position();
    // The bar is taller than its text, and above or below it the layout answers with an end of
    // the text. Its last pixel row is already below.
    let bottom = (bounds.bottom() - px(1.0)).max(bounds.top());
    let clicked = point(clicked.x, clicked.y.clamp(bounds.top(), bottom));
    let before = match layout.index_for_position(clicked) {
        Ok(before) => before,
        Err(nearest) => return Some(nearest),
    };
    let after = layout
        .text()
        .get(before..)
        .and_then(|rest| rest.chars().next())
        .map(|clicked| before + clicked.len_utf8());
    let edges = after.and_then(|after| {
        let left = layout.position_for_index(before)?;
        let right = layout.position_for_index(after)?;
        (left.y == right.y).then_some((after, (left.x + right.x) / 2.0))
    });
    Some(match edges {
        Some((after, middle)) if clicked.x > middle => after,
        _ => before,
    })
}

impl Workspace {
    pub(super) fn click_formula_bar(
        &mut self,
        caret: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_formula_bar(window, cx);
        let Some(bar) = self.formula_bar.as_ref() else {
            return;
        };
        bar.input.update(cx, |input, cx| {
            let end = input.text().len();
            let caret = caret.map_or(end, |caret| caret.min(end));
            let place = input.text().offset_to_position(caret);
            input.set_cursor_position(place, window, cx);
        });
    }
}

use gpui_kit::component::scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode, ScrollbarThumbStyle};
use gpui_kit::{Div, Hsla, ParentElement, Styled, div, px};

// The overlay `ScrollableElement::vertical_scrollbar` adds, with a thumb of the given color
// that stays on screen, so a list or grid that scrolls says so without being scrolled first.
pub(crate) fn overlay<H: ScrollbarHandle + Clone>(
    handle: &H,
    id: &'static str,
    thumb: Hsla,
) -> Div {
    let style = |style: ScrollbarThumbStyle| style.bg(thumb).radius(px(3.0)).inset(px(2.0));
    div().absolute().inset_0().child(
        Scrollbar::vertical(handle)
            .id(id)
            .mode(ScrollbarMode::Always)
            .viewport_from_layout()
            .styles(|styles| styles.thumb(style).thumb_hover(style).thumb_active(style)),
    )
}

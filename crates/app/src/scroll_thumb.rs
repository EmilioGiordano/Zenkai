use gpui_kit::component::scroll::{
    Scrollbar, ScrollbarAxis, ScrollbarHandle, ScrollbarMode, ScrollbarThumbStyle,
};
use gpui_kit::{Div, Hsla, ParentElement, Styled, div, px};

// The overlay `ScrollableElement::vertical_scrollbar` adds, with a thumb of the given color
// that stays on screen, so a list or grid that scrolls says so without being scrolled first.
pub(crate) fn overlay<H: ScrollbarHandle + Clone>(
    handle: &H,
    id: &'static str,
    thumb: Hsla,
) -> Div {
    with_style(handle, id, ScrollbarAxis::Vertical, move |style| {
        style.bg(thumb).radius(px(3.0)).inset(px(2.0))
    })
}

// The same overlay on both axes, for content that is wider and taller than its frame.
pub(crate) fn overlay_both<H: ScrollbarHandle + Clone>(
    handle: &H,
    id: &'static str,
    thumb: Hsla,
) -> Div {
    with_style(handle, id, ScrollbarAxis::Both, move |style| {
        style.bg(thumb).radius(px(3.0)).inset(px(2.0))
    })
}

// The same overlay with a thumb of one width in every state, hovered and dragged too, so it
// stays inside a gutter of `width` plus its 2 px inset on each side.
pub(crate) fn overlay_of_width<H: ScrollbarHandle + Clone>(
    handle: &H,
    id: &'static str,
    thumb: Hsla,
    width: f32,
) -> Div {
    with_style(handle, id, ScrollbarAxis::Vertical, move |style| {
        style
            .bg(thumb)
            .radius(px(3.0))
            .inset(px(2.0))
            .width(px(width))
    })
}

fn with_style<H: ScrollbarHandle + Clone>(
    handle: &H,
    id: &'static str,
    axis: ScrollbarAxis,
    style: impl Fn(ScrollbarThumbStyle) -> ScrollbarThumbStyle + Copy + 'static,
) -> Div {
    div().absolute().inset_0().child(
        Scrollbar::new(handle)
            .axis(axis)
            .id(id)
            .mode(ScrollbarMode::Always)
            .viewport_from_layout()
            .styles(|styles| styles.thumb(style).thumb_hover(style).thumb_active(style)),
    )
}

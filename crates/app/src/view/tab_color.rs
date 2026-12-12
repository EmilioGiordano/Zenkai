use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::scroll::ScrollbarAxis;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::Rgb;

use super::Workspace;
use super::dialog_controls::dialog_panel;
use crate::actions::{
    ApplyTabColor, CloseTabColor, FocusNextControl, FocusPreviousControl, TabColorDown,
    TabColorEnd, TabColorHome, TabColorLeft, TabColorRight, TabColorUp,
};
use crate::calm::{Calm, FieldMode, field_surface};
use crate::document::Document;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::scroll_thumb;
use crate::sheet_tabs;
use crate::tab_color_card::{
    Caption, CardFocus, Focus, LABEL_GAP, LABEL_HEIGHT, Move, REGION_PADDING, SCROLL_GUTTER,
    SECTION_GAP, SWATCH_GAP, SWATCH_SIZE, TINT_GAP, TabColorCard, card_width, region_scrolls,
    scrolled_to, top_of,
};
use crate::tab_colors::{COLUMNS, SWATCHES, Swatch, THEME_ROWS, glyph_color, hex};

const CARD_TOP: f32 = 96.0;
const CARD_BOTTOM_MARGIN: f32 = 16.0;
const NONE_ROW_HEIGHT: f32 = 28.0;
// Everything in the card outside the swatch region: title, caption, No color, hint, padding, gaps.
const CARD_CHROME_HEIGHT: f32 = 196.0;

fn paint(color: Rgb) -> Hsla {
    rgb(color.0).into()
}

fn spacer(height: f32) -> Div {
    div().h(rem_px(height)).flex_none()
}

impl Workspace {
    pub(super) fn open_tab_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fill_series_is_open() || self.condfmt_sheet_locked() {
            return;
        }
        let Some(document) = self.documents.active() else {
            return;
        };
        let (sheet, generation) = (document.sheet, document.generation());
        let sheets_version = document.sheets_version();
        let (sheet_name, color) = document
            .sheets
            .iter()
            .find(|info| info.id == sheet)
            .map_or_else(
                || (SharedString::default(), None),
                |info| (info.name.clone().into(), info.color),
            );
        let swatch_focus = (0..SWATCHES).map(|_| cx.focus_handle()).collect();
        let card = TabColorCard::new(
            sheet,
            sheet_name,
            generation,
            sheets_version,
            color,
            CardFocus {
                card: cx.focus_handle(),
                swatches: swatch_focus,
                none: cx.focus_handle(),
            },
        );
        self.unhide = None;
        self.move_copy = None;
        if let Some(handle) = card.grid_handle() {
            window.focus(handle, cx);
        }
        self.tab_color = Some(card);
        // The card is laid out two frames from now; only then can it know how far to scroll.
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |this, window, cx| {
                this.reveal_focused_swatch(window, cx)
            });
        });
        cx.notify();
    }

    pub(super) fn close_tab_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_color.take().is_none() {
            return;
        }
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn reveal_focused_swatch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = &self.tab_color
            && let Focus::Swatch(swatch) = card.state.focus
        {
            reveal(card, swatch, window);
            cx.notify();
        }
    }

    // The card applies to the sheet it opened on; anything else makes it a no-op.
    pub(super) fn apply_tab_color(
        &mut self,
        color: Option<Rgb>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = &self.tab_color else {
            return;
        };
        let (sheet, generation, version) = (card.sheet, card.generation, card.sheets_version);
        let sheet_name = card.sheet_name.to_string();
        let unchanged = self.documents.active().is_some_and(|document: &Document| {
            document.generation() == generation
                && document.sheet == sheet
                && document.sheets_version() == version
        });
        self.close_tab_color(window, cx);
        if unchanged {
            self.edit(window, cx, move |wb| {
                sheet_tabs::set_color_by_name(wb, sheet, &sheet_name, color)
            });
        }
    }

    pub(super) fn apply_focused_tab_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = &self.tab_color else {
            return;
        };
        let color = match card.state.focus {
            Focus::Swatch(swatch) => Some(swatch.rgb()),
            Focus::NoColor => None,
        };
        self.apply_tab_color(color, window, cx);
    }

    pub(super) fn move_tab_color(
        &mut self,
        key: Move,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.tab_color.as_mut() else {
            return;
        };
        card.state.move_focus(key);
        let focus = card.state.focus;
        let handle = match focus {
            Focus::Swatch(swatch) => card.handle_of(swatch).cloned(),
            Focus::NoColor => Some(card.focus.none.clone()),
        };
        if let Focus::Swatch(swatch) = focus {
            reveal(card, swatch, window);
        }
        if let Some(handle) = handle {
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    // Tab has two stops, the grid and No color, and both directions switch between them.
    pub(super) fn cycle_tab_color_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.tab_color.as_mut() else {
            return;
        };
        card.state.cycle_focus();
        let handle = match card.state.focus {
            Focus::Swatch(swatch) => card.handle_of(swatch).cloned(),
            Focus::NoColor => Some(card.focus.none.clone()),
        };
        if let Focus::Swatch(swatch) = card.state.focus {
            reveal(card, swatch, window);
        }
        if let Some(handle) = handle {
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    // The keys of the card, which its own context binds to these actions.
    pub(super) fn with_tab_color_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(cx.listener(|this, _: &TabColorLeft, window, cx| {
            this.move_tab_color(Move::Left, window, cx)
        }))
        .on_action(cx.listener(|this, _: &TabColorRight, window, cx| {
            this.move_tab_color(Move::Right, window, cx)
        }))
        .on_action(
            cx.listener(|this, _: &TabColorUp, window, cx| {
                this.move_tab_color(Move::Up, window, cx)
            }),
        )
        .on_action(cx.listener(|this, _: &TabColorDown, window, cx| {
            this.move_tab_color(Move::Down, window, cx)
        }))
        .on_action(cx.listener(|this, _: &TabColorHome, window, cx| {
            this.move_tab_color(Move::Home, window, cx)
        }))
        .on_action(cx.listener(|this, _: &TabColorEnd, window, cx| {
            this.move_tab_color(Move::End, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ApplyTabColor, window, cx| {
            this.apply_focused_tab_color(window, cx)
        }))
        .on_action(
            cx.listener(|this, _: &CloseTabColor, window, cx| this.close_tab_color(window, cx)),
        )
    }

    fn hover_swatch(&mut self, swatch: Swatch, hovered: bool, cx: &mut Context<Self>) {
        let Some(card) = self.tab_color.as_mut() else {
            return;
        };
        if hovered {
            card.state.hovered = Some(swatch);
        } else if card.state.hovered == Some(swatch) {
            card.state.hovered = None;
        }
        cx.notify();
    }

    fn render_swatch(
        &self,
        card: &TabColorCard,
        swatch: Swatch,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let color = swatch.rgb();
        let marked = card.state.marked() == Some(swatch);
        let focused = card
            .handle_of(swatch)
            .is_some_and(|handle| keyboard_focus(handle, window, cx));
        let mut element =
            div()
                .id(("tab-swatch", swatch.index()))
                .role(Role::Button)
                .aria_label(card.state.name_of(swatch))
                .w(rem_px(SWATCH_SIZE))
                .h(rem_px(SWATCH_SIZE))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .bg(paint(color))
                .border_1()
                .border_color(calm.control_border)
                .cursor_pointer()
                .when(marked, |el| el.border_2().border_color(calm.ink))
                .when(focused, |el| el.shadow(calm.gap_focus(calm.dialog_bg)))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.hover_swatch(swatch, *hovered, cx)
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.apply_tab_color(Some(color), window, cx)
                }))
                .when(marked, |el| {
                    el.child(
                        Icon::new(IconName::Check)
                            .size_3()
                            .text_color(paint(glyph_color(color))),
                    )
                });
        if let Some(handle) = card.handle_of(swatch) {
            element = element.track_focus(handle);
        }
        element
    }

    fn render_swatch_row(
        &self,
        card: &TabColorCard,
        swatches: impl Iterator<Item = Swatch>,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .gap(rem_px(SWATCH_GAP))
            .h(rem_px(SWATCH_SIZE))
            .flex_none()
            .children(
                swatches
                    .map(|swatch| self.render_swatch(card, swatch, window, cx))
                    .collect::<Vec<_>>(),
            )
    }

    fn render_swatch_region(
        &self,
        card: &TabColorCard,
        scrolls: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let label = |text: &'static str| {
            div()
                .h(rem_px(LABEL_HEIGHT))
                .flex_none()
                .flex()
                .items_center()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(calm.muted_text)
                .child(text)
        };
        let mut region = v_flex()
            .id("tab-color-region")
            .role(Role::Grid)
            .aria_label(t!("tab_color.theme"))
            .track_scroll(&card.scroll)
            .overflow_y_scroll()
            .min_h_0()
            .p(rem_px(REGION_PADDING))
            .when(scrolls, |el| el.pr(rem_px(REGION_PADDING + SCROLL_GUTTER)))
            .child(label(t!("tab_color.theme")))
            .child(spacer(LABEL_GAP));
        let thumb = calm.muted_text;
        for row in 0..THEME_ROWS {
            if row == 1 {
                region = region.child(spacer(SWATCH_GAP + TINT_GAP));
            } else if row > 1 {
                region = region.child(spacer(SWATCH_GAP));
            }
            let cells = (0..COLUMNS).map(move |col| Swatch::Theme { row, col });
            region = region.child(self.render_swatch_row(card, cells, window, cx));
        }
        let region = region
            .child(spacer(SECTION_GAP))
            .child(label(t!("tab_color.standard")))
            .child(spacer(LABEL_GAP))
            .child(self.render_swatch_row(
                card,
                (0..COLUMNS).map(|col| Swatch::Standard { col }),
                window,
                cx,
            ));
        v_flex()
            .relative()
            .min_h_0()
            .overflow_hidden()
            .child(region)
            .child(scroll_thumb::overlay(
                &card.scroll,
                "tab-color-scrollbar",
                ScrollbarAxis::Vertical,
                thumb,
            ))
    }

    pub(super) fn render_tab_color(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let card = self.tab_color.as_ref()?;
        let unit = f32::from(rem_px(1.0).to_pixels(window.rem_size()));
        let cap = window.viewport_size().height
            - rem_px(CARD_TOP + CARD_BOTTOM_MARGIN).to_pixels(window.rem_size());
        let cap_units = f32::from(cap) / unit;
        let scrolls =
            region_scrolls(cap_units, CARD_CHROME_HEIGHT) || card.scroll.max_offset().y > px(0.0);
        let region = self.render_swatch_region(card, scrolls, window, cx);
        let calm = Calm::of(cx);
        let caption = match card.state.caption() {
            Caption::Swatch(swatch) => card.state.name_of(swatch),
            Caption::Outside(color) => {
                SharedString::from(t!("tab_color.current", hex = hex(color)))
            }
            Caption::Blank => SharedString::default(),
        };
        let none_focused = keyboard_focus(&card.focus.none, window, cx);
        let none_row = field_surface(
            h_flex()
                .id("tab-color-none")
                .track_focus(&card.focus.none)
                .role(Role::Button)
                .aria_label(t!("tab_color.none"))
                .h(rem_px(NONE_ROW_HEIGHT))
                .flex_none()
                .px_2()
                .gap_2()
                .items_center()
                .cursor_pointer(),
            &calm,
            if none_focused {
                FieldMode::KeyboardFocused
            } else {
                FieldMode::Rest
            },
        )
        .on_click(cx.listener(|this, _, window, cx| this.apply_tab_color(None, window, cx)))
        .child(
            div()
                .w(rem_px(SWATCH_SIZE * 0.8))
                .flex()
                .items_center()
                .justify_center()
                .children(
                    card.state
                        .no_color_marked()
                        .then(|| Icon::new(IconName::Check).size_3p5().text_color(calm.ink)),
                ),
        )
        .child(
            div()
                .text_sm()
                .text_color(calm.ink)
                .child(t!("tab_color.none")),
        );
        let panel = dialog_panel(&calm, card_width(scrolls))
            .id("tab-color-card")
            .key_context("TabColorCard")
            .track_focus(&card.focus.card)
            .role(Role::Dialog)
            .aria_label(t!("tab_color.title"))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_tab_color_focus(window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_tab_color_focus(window, cx)
            }))
            .max_h(cap)
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(calm.ink)
                    .child(t!("tab_color.title")),
            )
            .child(region)
            .child(
                div()
                    .h(rem_px(LABEL_HEIGHT))
                    .flex_none()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_sm()
                    .text_color(calm.muted_text)
                    .child(caption),
            )
            .child(none_row)
            .child(
                div()
                    .text_xs()
                    .text_color(calm.muted_text)
                    .child(t!("tab_color.hint")),
            );
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.dispatch_action(Box::new(CloseTabColor), cx)
                })
                .on_mouse_down(MouseButton::Right, |_, window, cx| {
                    window.dispatch_action(Box::new(CloseTabColor), cx)
                })
                .child(
                    div()
                        .absolute()
                        .top(rem_px(CARD_TOP))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(panel),
                ),
        )
    }
}

// Brings the swatch fully into view, ring included.
fn reveal(card: &TabColorCard, swatch: Swatch, window: &Window) {
    let unit = f32::from(rem_px(1.0).to_pixels(window.rem_size()));
    let view = f32::from(card.scroll.bounds().size.height) / unit;
    if view <= 0.0 {
        return;
    }
    let offset = -f32::from(card.scroll.offset().y) / unit;
    let top = top_of(swatch);
    let next = scrolled_to(offset, view, top, top + SWATCH_SIZE);
    if (next - offset).abs() > f32::EPSILON {
        card.scroll.set_offset(point(px(0.0), px(-next * unit)));
    }
}

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::{ColumnFormat, Qualifier};
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::{Phase, Session, Wizard, date_orders, order_label};
use super::text_columns_widgets::{FIELD_HEIGHT, ROW_HEIGHT};
use crate::focus_ring::{focus_ring, keyboard_focus};
use crate::interface_scale::rem_px;

const QUALIFIER_WIDTH: f32 = 120.0;
const DATE_ORDER_WIDTH: f32 = 96.0;
const SIDE_GAP: f32 = 8.0;
const GLYPH_SIZE: f32 = 18.0;
const QUALIFIERS: [Qualifier; 3] = [
    Qualifier::DoubleQuote,
    Qualifier::SingleQuote,
    Qualifier::None,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Combo {
    Qualifier,
    DateOrder,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct OpenList {
    combo: Combo,
    highlighted: usize,
}

#[derive(Clone, Copy)]
pub(super) enum ListMove {
    Up,
    Down,
    First,
    Last,
}

// A quote is drawn large so the two can be told apart, and carries its name for a screen
// reader; the other items are their own text.
enum Item {
    Quote {
        glyph: &'static str,
        name: &'static str,
    },
    Text(&'static str),
}

impl Item {
    fn name(&self) -> &'static str {
        match self {
            Item::Quote { name, .. } => name,
            Item::Text(text) => text,
        }
    }

    fn drawn(&self) -> Div {
        match self {
            Item::Quote { glyph, .. } => div()
                .font_family("monospace")
                .text_size(rem_px(GLYPH_SIZE))
                .line_height(rem_px(GLYPH_SIZE + 2.0))
                .child(*glyph),
            Item::Text(text) => div().child(*text),
        }
    }
}

impl Combo {
    fn len(self) -> usize {
        match self {
            Combo::Qualifier => QUALIFIERS.len(),
            Combo::DateOrder => date_orders().len(),
        }
    }

    fn item(self, index: usize) -> Item {
        match self {
            Combo::Qualifier => match QUALIFIERS[index] {
                Qualifier::DoubleQuote => Item::Quote {
                    glyph: t!("ttc.qualifier.double"),
                    name: t!("ttc.qualifier.double.name"),
                },
                Qualifier::SingleQuote => Item::Quote {
                    glyph: t!("ttc.qualifier.single"),
                    name: t!("ttc.qualifier.single.name"),
                },
                Qualifier::None => Item::Text(t!("ttc.qualifier.none")),
            },
            Combo::DateOrder => Item::Text(order_label(date_orders()[index])),
        }
    }

    fn selected(self, wizard: &Wizard) -> usize {
        match self {
            Combo::Qualifier => QUALIFIERS
                .iter()
                .position(|candidate| *candidate == wizard.qualifier)
                .unwrap_or(0),
            Combo::DateOrder => {
                let order = wizard.order(wizard.selected_column);
                date_orders()
                    .iter()
                    .position(|candidate| *candidate == order)
                    .unwrap_or(0)
            }
        }
    }

    fn enabled(self, wizard: &Wizard) -> bool {
        let usable = wizard.phase == Phase::Editing && !wizard.advanced_open;
        match self {
            Combo::Qualifier => usable,
            Combo::DateOrder => usable && matches!(wizard.selected_format(), ColumnFormat::Date(_)),
        }
    }

    fn focus(self, wizard: &Wizard) -> &FocusHandle {
        match self {
            Combo::Qualifier => &wizard.qualifier_focus,
            Combo::DateOrder => &wizard.date_order_focus,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Combo::Qualifier => "ttc-qualifier",
            Combo::DateOrder => "ttc-date-order",
        }
    }

    fn list_id(self) -> &'static str {
        match self {
            Combo::Qualifier => "ttc-qualifier-list",
            Combo::DateOrder => "ttc-date-order-list",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Combo::Qualifier => t!("ttc.qualifier").trim_end_matches(':'),
            Combo::DateOrder => t!("ttc.format.date_order.name"),
        }
    }

    fn width(self) -> f32 {
        match self {
            Combo::Qualifier => QUALIFIER_WIDTH,
            Combo::DateOrder => DATE_ORDER_WIDTH,
        }
    }

    // The date order opens beside its field, so the radios it belongs to stay readable.
    fn opens_beside(self) -> bool {
        self == Combo::DateOrder
    }
}

impl Workspace {
    pub(super) fn open_text_list(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        let combo = [Combo::Qualifier, Combo::DateOrder]
            .into_iter()
            .find(|combo| combo.enabled(wizard) && combo.focus(wizard).is_focused(window));
        if let Some(combo) = combo {
            wizard.open_list = Some(OpenList {
                combo,
                highlighted: combo.selected(wizard),
            });
            cx.notify();
        }
    }

    fn toggle_text_list(&mut self, combo: Combo, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if !combo.enabled(wizard) {
            return;
        }
        window.focus(combo.focus(wizard), cx);
        let closing = wizard.open_list.is_some_and(|open| open.combo == combo);
        wizard.open_list = (!closing).then(|| OpenList {
            combo,
            highlighted: combo.selected(wizard),
        });
        cx.notify();
    }

    pub(super) fn close_text_list(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.open_list.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn move_text_list(&mut self, movement: ListMove, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        let Some(open) = wizard.open_list.as_mut() else {
            return;
        };
        let last = open.combo.len() - 1;
        open.highlighted = match movement {
            ListMove::Up => open.highlighted.saturating_sub(1),
            ListMove::Down => (open.highlighted + 1).min(last),
            ListMove::First => 0,
            ListMove::Last => last,
        };
        cx.notify();
    }

    pub(super) fn pick_text_list_highlighted(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        if let Some(open) = wizard.open_list {
            self.pick_text_list_item(open.combo, open.highlighted, window, cx);
        }
    }

    fn pick_text_list_item(
        &mut self,
        combo: Combo,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.open_list = None;
        if !combo.enabled(wizard) {
            return;
        }
        window.focus(combo.focus(wizard), cx);
        match combo {
            Combo::Qualifier => {
                if let Some(qualifier) = QUALIFIERS.get(index).copied() {
                    self.text_set_qualifier(qualifier, cx);
                }
            }
            Combo::DateOrder => {
                if let Some(order) = date_orders().get(index).copied() {
                    self.text_set_order(order, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn text_combo(
        &self,
        combo: Combo,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let enabled = combo.enabled(wizard);
        let open = wizard.open_list.filter(|open| open.combo == combo);
        let selected = combo.selected(wizard);
        let current = combo.item(selected);
        let focus = combo.focus(wizard);
        let field = h_flex()
            .id(combo.id())
            .debug_selector(|| combo.id().to_string())
            .role(Role::ComboBox)
            .aria_label(combo.name())
            .aria_value(current.name())
            .aria_expanded(open.is_some() && enabled)
            .when(!enabled && combo == Combo::DateOrder, |field| {
                field.aria_description(t!("ttc.format.date_order.off"))
            })
            .w(rem_px(combo.width()))
            .h(rem_px(FIELD_HEIGHT))
            .px(rem_px(8.0))
            .gap_2()
            .items_center()
            .justify_between()
            .rounded_md()
            .border_1()
            .border_color(theme.muted_foreground)
            .bg(theme.popover)
            .text_sm()
            .when(!enabled, |field| field.opacity(0.45))
            .when(enabled, |field| {
                field
                    .key_context(if open.is_some() {
                        "TextColumnsComboOpen"
                    } else {
                        "TextColumnsCombo"
                    })
                    .track_focus(focus)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            this.toggle_text_list(combo, window, cx);
                            cx.stop_propagation();
                        }),
                    )
            })
            .when(enabled && keyboard_focus(focus, window, cx), |field| {
                field.shadow(focus_ring(theme))
            })
            .child(current.drawn())
            .child(
                Icon::new(IconName::ChevronDown)
                    .size_3p5()
                    .text_color(theme.muted_foreground),
            );
        let layers = open
            .filter(|_| enabled)
            .map(|open| self.text_combo_list(combo, open, selected, window, cx));
        div()
            .relative()
            .child(field)
            .children(layers.into_iter().flatten())
            .into_any_element()
    }

    // Drawn in the window's overlay layer, so no group box clips it; anchored, so it flips
    // above the field when the window has no room below.
    fn text_combo_list(
        &self,
        combo: Combo,
        open: OpenList,
        selected: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> [AnyElement; 2] {
        let theme = cx.theme();
        let offset = if combo.opens_beside() {
            let gap = rem_px(combo.width() + SIDE_GAP).to_pixels(window.rem_size());
            point(gap, px(0.0))
        } else {
            point(
                px(0.0),
                rem_px(FIELD_HEIGHT + 2.0).to_pixels(window.rem_size()),
            )
        };
        let viewport = window.viewport_size();
        let swallow = cx.listener(|this, _: &MouseDownEvent, _, cx| {
            this.close_text_list(cx);
            cx.stop_propagation();
        });
        let backdrop = div()
            .occlude()
            .w(viewport.width)
            .h(viewport.height)
            .on_mouse_down(MouseButton::Left, swallow)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.close_text_list(cx);
                    cx.stop_propagation();
                }),
            );
        let list = v_flex()
            .id(combo.list_id())
            .role(Role::ListBox)
            .aria_label(combo.name())
            .occlude()
            .min_w(rem_px(combo.width()))
            .p_1()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .shadow_md()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children((0..combo.len()).map(|index| {
                let item = combo.item(index);
                let highlighted = open.highlighted == index;
                h_flex()
                    .id((combo.list_id(), index))
                    .role(Role::ListBoxOption)
                    .aria_label(item.name())
                    .aria_selected(index == selected)
                    .h(rem_px(ROW_HEIGHT))
                    .px(rem_px(8.0))
                    .gap_3()
                    .items_center()
                    .justify_between()
                    .rounded_sm()
                    .border_1()
                    .border_color(if highlighted {
                        theme.foreground
                    } else {
                        transparent_black()
                    })
                    .text_sm()
                    .cursor_pointer()
                    .when(index == selected, |row| {
                        row.font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(highlighted, |row| {
                        row.bg(theme.accent).text_color(theme.accent_foreground)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            this.pick_text_list_item(combo, index, window, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(item.drawn())
                    .child(div().w(rem_px(14.0)).flex_none().children(
                        (index == selected).then(|| Icon::new(IconName::Check).size_3p5()),
                    ))
            }));
        [
            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .position(point(px(0.0), px(0.0)))
                    .child(backdrop),
            )
            .priority(1)
            .into_any_element(),
            deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .offset(offset)
                    .child(list),
            )
            .priority(2)
            .into_any_element(),
        ]
    }
}

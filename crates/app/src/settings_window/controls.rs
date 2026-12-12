use gpui_kit::assets::IconName;
use gpui_kit::base::{Disableable, Selectable, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_agent::preferences::ColorMode;
use zenkai_grid::HighContrast;
use zenkai_i18n::t;

use super::rows::RowInfo;
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::view::dialog_button::{pressable, stop_of};
use crate::view::dialog_controls::toggled;

const NARROW_CONTROL: f32 = 170.0;

pub fn group_title(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .pl_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub fn card(rows: Vec<AnyElement>, cx: &App) -> Div {
    let contrast = cx.try_global::<HighContrast>().is_some_and(|high| high.0);
    v_flex()
        .rounded_xl()
        .bg(cx.theme().title_bar)
        .when(contrast, |this| {
            this.border_1().border_color(cx.theme().border)
        })
        .children(rows)
}

pub struct RowParts {
    pub modified: bool,
    pub first: bool,
    pub control: Option<AnyElement>,
    pub status_line: Option<AnyElement>,
    pub below: Option<AnyElement>,
    pub overlay: Option<AnyElement>,
    pub code: Option<String>,
}

pub fn row(
    id: usize,
    info: &RowInfo,
    parts: RowParts,
    on_reset: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let title = info.title;
    let heading = h_flex()
        .gap_2()
        .items_center()
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .when(parts.modified, |this| {
            this.child(
                div()
                    .size(rem_px(6.0))
                    .rounded_full()
                    .bg(theme.warning)
                    .flex_shrink_0(),
            )
            .child(
                Button::new(("reset", id))
                    .ghost()
                    .compact()
                    .label(t!("settings.reset"))
                    .accessibility_label(t!("settings.reset_row", title = title))
                    .on_click(move |_, window, cx| on_reset(window, cx)),
            )
        });
    let text = v_flex()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(heading)
        .when(!info.description.is_empty(), |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(info.description),
            )
        })
        .children(parts.code.map(|code| {
            div()
                .mt_1()
                .font_family("monospace")
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(code)
        }))
        .children(parts.status_line.map(|line| div().mt_1().child(line)));
    v_flex()
        .relative()
        .w_full()
        .gap_3()
        .px_4()
        .py_3p5()
        .when(!parts.first, |this| {
            this.border_t_1().border_color(theme.background)
        })
        .child(
            h_flex()
                .gap_4()
                .items_center()
                .child(text)
                .children(parts.control),
        )
        .children(parts.below)
        .children(parts.overlay.map(|overlay| {
            deferred(
                div()
                    .absolute()
                    .top(rem_px(52.0))
                    .right(rem_px(16.0))
                    .w(rem_px(380.0))
                    .occlude()
                    .shadow_lg()
                    .child(overlay),
            )
            .with_priority(1)
        }))
        .into_any_element()
}

pub fn switch(
    id: impl Into<ElementId>,
    label: &'static str,
    on: bool,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    Switch::new(id)
        .checked(on)
        .accessibility_label(label)
        .on_click(move |checked, window, cx| on_change(*checked, window, cx))
        .into_any_element()
}

pub fn select(
    id: impl Into<ElementId>,
    label: &'static str,
    value: impl Into<SharedString>,
    open: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    Button::new(id)
        .w(rem_px(NARROW_CONTROL))
        .selected(open)
        .accessibility_label(t!("settings.choose", label = label))
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(div().flex_1().text_left().child(value.into()))
                .child(Icon::new(IconName::ChevronDown).size_3()),
        )
        .into_any_element()
}

pub fn stepper(
    id: &'static str,
    label: &'static str,
    value: impl Into<SharedString>,
    can_decrease: bool,
    can_increase: bool,
    on_step: impl Fn(bool, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    let down = on_step.clone();
    h_flex()
        .items_center()
        .gap_1()
        .child(
            Button::new((id, 0usize))
                .ghost()
                .compact()
                .label("−")
                .accessibility_label(t!("settings.decrease", label = label))
                .disabled(!can_decrease)
                .on_click(move |_, window, cx| down(false, window, cx)),
        )
        .child(
            div()
                .min_w(rem_px(52.0))
                .text_center()
                .font_family("monospace")
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(value.into()),
        )
        .child(
            Button::new((id, 1usize))
                .ghost()
                .compact()
                .label("+")
                .accessibility_label(t!("settings.increase", label = label))
                .disabled(!can_increase)
                .on_click(move |_, window, cx| on_step(true, window, cx)),
        )
        .into_any_element()
}

pub fn segmented<T: Copy + 'static>(
    id: &'static str,
    options: Vec<(T, &'static str, bool)>,
    on_pick: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    h_flex()
        .self_start()
        .gap_0p5()
        .p_0p5()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .children(
            options
                .into_iter()
                .enumerate()
                .map(|(index, (value, label, selected))| {
                    let on_pick = on_pick.clone();
                    Button::new((id, index))
                        .ghost()
                        .selected(selected)
                        .label(if selected {
                            format!("✓ {label}")
                        } else {
                            label.to_string()
                        })
                        .on_click(move |_, window, cx| on_pick(value, window, cx))
                }),
        )
}

pub fn explanation(text: &'static str, cx: &App) -> Div {
    h_flex()
        .gap_2()
        .items_center()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(IconName::Info).size_3p5())
        .child(text)
}

struct Half {
    page: u32,
    side: u32,
    line: u32,
}

const LIGHT_HALF: Half = Half {
    page: 0xff_ff_ff,
    side: 0xec_ec_ee,
    line: 0x55_58_5e,
};
const DARK_HALF: Half = Half {
    page: 0x18_19_1b,
    side: 0x26_27_2a,
    line: 0xa3_a5_ab,
};

fn half(shade: &Half) -> Div {
    h_flex()
        .flex_1()
        .h_full()
        .bg(rgb(shade.page))
        .child(div().w(relative(0.26)).h_full().bg(rgb(shade.side)))
        .child(
            v_flex()
                .flex_1()
                .gap(rem_px(6.0))
                .px(rem_px(8.0))
                .py(rem_px(10.0))
                .child(
                    div()
                        .h(rem_px(5.0))
                        .w(relative(0.7))
                        .rounded(rem_px(3.0))
                        .bg(rgb(shade.line)),
                )
                .child(
                    div()
                        .h(rem_px(5.0))
                        .w(relative(0.45))
                        .rounded(rem_px(3.0))
                        .bg(rgb(shade.line))
                        .opacity(0.6),
                )
                .child(
                    div()
                        .h(rem_px(10.0))
                        .w(relative(0.36))
                        .rounded(rem_px(3.0))
                        .border_2()
                        .border_color(rgb(0x4c_af_7a)),
                ),
        )
}

pub fn mode_cards(
    selected: ColorMode,
    on_pick: impl Fn(ColorMode, &mut Window, &mut App) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let calm = Calm::of(cx);
    let page = cx.theme().title_bar;
    h_flex().gap_3p5().children(ColorMode::ALL.map(|mode| {
        let on_pick = on_pick.clone();
        let chosen = selected == mode;
        let id = ("color-mode", mode as usize);
        let focus = stop_of(id, window, cx);
        let ring = keyboard_focus(&focus, window, cx);
        let (outline, hover) = if chosen {
            (
                if calm.high_contrast {
                    calm.focus_border
                } else {
                    calm.ink
                },
                None,
            )
        } else {
            (calm.control_border, Some(calm.border_hover))
        };
        let group = format!("color-mode-{}", mode as usize);
        let thumbnail = h_flex()
            .w(rem_px(124.0))
            .h(rem_px(78.0))
            .rounded_lg()
            .overflow_hidden()
            .border_color(outline)
            .when_some(hover, |this, hover| {
                this.group_hover(group.clone(), move |style| style.border_color(hover))
            })
            .map(|this| match mode {
                ColorMode::Light => this.child(half(&LIGHT_HALF)),
                ColorMode::Dark => this.child(half(&DARK_HALF)),
                ColorMode::System => this.child(half(&LIGHT_HALF)).child(half(&DARK_HALF)),
            });
        let thumbnail = if calm.high_contrast {
            thumbnail.border_2()
        } else {
            thumbnail.border_1()
        };
        let card = v_flex()
            .id(id)
            .debug_selector(|| format!("color-mode-{}", mode as usize))
            .group(group)
            .role(Role::Button)
            .aria_label(mode.label())
            .aria_toggled(toggled(chosen))
            .items_center()
            .gap_2()
            .p_1()
            .rounded_lg()
            .bg(if chosen { calm.secondary_active } else { page })
            .cursor_pointer()
            .child(thumbnail)
            .child(
                div()
                    .font_weight(if chosen {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .child(if chosen {
                        format!("✓ {}", mode.label())
                    } else {
                        mode.label().to_string()
                    }),
            );
        let card = if ring {
            card.shadow(calm.gap_focus(page))
        } else {
            card
        };
        pressable(card, &focus, move |window, cx| on_pick(mode, window, cx))
    }))
}

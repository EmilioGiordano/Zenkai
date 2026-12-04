use gpui_kit::assets::IconName;
use gpui_kit::base::{Selectable, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::*;
use zenkai_i18n::t;

use crate::calm::Calm;
use crate::contrast::readable;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::space_appearance::{
    ApplyTo, Intensity, Look, MAX_INTENSITY, Opacity, Resolved, Rgba, SpaceStyle,
};
use crate::space_parts::{Contrast, Fill, parts};
use crate::space_settings;
use crate::spaces::SpaceColor;
use crate::view::dialog_button::{
    ButtonLook, choice_surface, disabled_dialog_button, press_button, pressable,
};
use crate::view::dialog_controls::{OPTION_GAP, OPTION_HEIGHT, check_box, option_row, toggled};

const SWATCH_SIZE: f32 = 26.0;

const SAMPLE: u32 = 0x5b8def;

pub fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(Calm::of(cx).muted_text)
        .child(text.into())
}

fn paint_or(fill: Option<Fill>, fallback: Hsla) -> Hsla {
    fill.map_or(fallback, space_settings::paint)
}

// The sidebar's own rules draw the preview, so a card shows what the style will look like.
fn preview(look: Look, contrast: Contrast, cx: &App) -> Div {
    let theme = cx.theme();
    let shape = parts(
        &Resolved {
            look,
            tint: Some(Rgba::new(SAMPLE, Opacity::OPAQUE)),
        },
        contrast,
    );
    let (idle, ink, surface) = (theme.sidebar_accent, theme.muted_foreground, theme.sidebar);
    let clear = gpui_kit::transparent_black();
    let row = move || {
        div()
            .h(rem_px(12.0))
            .rounded(rem_px(4.0))
            .bg(paint_or(shape.row_fill, idle))
    };
    v_flex()
        .h(rem_px(60.0))
        .p(px(5.0))
        .gap(rem_px(4.0))
        .rounded(rem_px(7.0))
        .border_1()
        .border_color(paint_or(shape.outline, clear))
        .bg(paint_or(shape.container_fill, surface))
        .child(
            h_flex()
                .h(rem_px(14.0))
                .px(rem_px(5.0))
                .gap(rem_px(5.0))
                .items_center()
                .rounded(rem_px(4.0))
                .bg(paint_or(shape.header_fill, clear))
                .children(shape.dot.map(|dot| {
                    div()
                        .size(rem_px(6.0))
                        .rounded_full()
                        .bg(space_settings::paint(dot))
                }))
                .child(
                    div()
                        .h(rem_px(4.0))
                        .w(rem_px(28.0))
                        .rounded(rem_px(2.0))
                        .bg(ink),
                ),
        )
        .child(row())
        .child(row())
}

pub fn style_cards(
    prefix: &'static str,
    look: Look,
    on_select: impl Fn(SpaceStyle, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    let contrast = space_settings::contrast(cx);
    h_flex().gap_2().children(SpaceStyle::ALL.map(|style| {
        let selected = look.style == style;
        let on_select = on_select.clone();
        Button::new((prefix, style as usize))
            .ghost()
            .selected(selected)
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .h(rem_px(150.0))
            .p_2()
            .on_click(move |_, window, cx| on_select(style, window, cx))
            .child(card_body(
                look,
                style,
                contrast,
                Calm::of(cx).muted_text,
                cx,
            ))
    }))
}

// The same cards as buttons of the calm dialogs: outlined, the chosen one filled neutrally and
// ringed on its own border when the keyboard is on it. The preview keeps its colours.
pub fn calm_style_cards(
    prefix: &'static str,
    look: Look,
    stops: &[FocusHandle],
    on_select: impl Fn(SpaceStyle, &mut Window, &mut App) + Clone + 'static,
    (window, cx): (&Window, &App),
) -> Div {
    let calm = Calm::of(cx);
    let contrast = space_settings::contrast(cx);
    let muted_on_fill = readable(calm.muted_text, calm.secondary_active, calm.ink, 4.5);
    h_flex().gap_2().children(
        SpaceStyle::ALL
            .into_iter()
            .zip(stops)
            .map(|(style, focus)| {
                let selected = look.style == style;
                let ring = keyboard_focus(focus, window, cx);
                let on_select = on_select.clone();
                let muted = if selected {
                    muted_on_fill
                } else {
                    calm.muted_text
                };
                let card = div()
                    .id((prefix, style as usize))
                    .role(Role::Button)
                    .aria_label(style.label())
                    .aria_toggled(toggled(selected))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .h(rem_px(150.0))
                    .p_2()
                    .rounded_md()
                    .border_1();
                pressable(
                    choice_surface(card, selected, ring, &calm),
                    focus,
                    move |window, cx| on_select(style, window, cx),
                )
                .child(card_body(look, style, contrast, muted, cx))
            }),
    )
}

fn card_body(look: Look, style: SpaceStyle, contrast: Contrast, muted: Hsla, cx: &App) -> Div {
    let name = if look.style == style {
        format!("✓ {}", style.label())
    } else {
        style.label().to_string()
    };
    v_flex()
        .size_full()
        .gap_1p5()
        .items_start()
        .justify_start()
        .child(preview(Look { style, ..look }, contrast, cx).w_full())
        .child(div().font_weight(FontWeight::MEDIUM).child(name))
        .child(
            caption(style.description(), cx)
                .text_color(muted)
                .w_full()
                .whitespace_normal()
                .text_left(),
        )
}

pub fn swatch_color(color: SpaceColor, cx: &App) -> Hsla {
    color
        .rgb()
        .map_or(cx.theme().muted_foreground, |value| rgb(value).into())
}

pub fn swatch_dot(color: SpaceColor, selected: bool, cx: &App) -> Div {
    let ink = swatch_color(color, cx);
    let dot = div()
        .flex()
        .items_center()
        .justify_center()
        .size(rem_px(16.0))
        .rounded_full()
        .border_1()
        .border_color(ink);
    let dot = match color.rgb() {
        Some(_) => dot.bg(ink),
        None => dot,
    };
    let mark = if color.rgb().is_some() {
        cx.theme().background
    } else {
        cx.theme().foreground
    };
    if selected {
        dot.child(Icon::new(IconName::Check).size_3().text_color(mark))
    } else {
        dot
    }
}

pub fn swatch(
    id: (&'static str, usize),
    color: SpaceColor,
    selected: bool,
    focus: &FocusHandle,
    on_select: impl Fn(&mut Window, &mut App) + 'static,
    (window, cx): (&Window, &App),
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let ring = keyboard_focus(focus, window, cx);
    let label = color.label();
    let face = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .aria_toggled(toggled(selected))
        .size(rem_px(SWATCH_SIZE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_1()
        .tooltip(move |window, cx| Tooltip::new(label).build(window, cx));
    pressable(
        choice_surface(face, selected, ring, &calm),
        focus,
        on_select,
    )
    .child(swatch_dot(color, selected, cx))
}

pub fn intensity_row(
    slider: &Entity<SliderState>,
    intensity: Intensity,
    (down_focus, up_focus): (&FocusHandle, &FocusHandle),
    on_step: impl Fn(bool, &mut Window, &mut App) + Clone + 'static,
    (window, cx): (&Window, &App),
) -> Div {
    // A step button at its limit turns into a disabled one that takes no focus, and Escape
    // needs the focus to stay inside the panel: hand it to the other button.
    let (to_down, to_up) = (down_focus.clone(), up_focus.clone());
    let step = move |up: bool, window: &mut Window, cx: &mut App| {
        on_step(up, window, cx);
        match intensity.stepped(up).percent() {
            0 => window.focus(&to_up, cx),
            MAX_INTENSITY => window.focus(&to_down, cx),
            _ => {}
        }
    };
    let down = step.clone();
    let less = if intensity.percent() == 0 {
        disabled_dialog_button("intensity-down", "−", ButtonLook::Square, cx)
    } else {
        press_button(
            "intensity-down",
            "−",
            down_focus,
            ButtonLook::Square,
            (window, cx),
            move |window, cx| down(false, window, cx),
        )
        .debug_selector(|| "intensity-down".to_string())
    };
    let more = if intensity.percent() == MAX_INTENSITY {
        disabled_dialog_button("intensity-up", "+", ButtonLook::Square, cx)
    } else {
        press_button(
            "intensity-up",
            "+",
            up_focus,
            ButtonLook::Square,
            (window, cx),
            move |window, cx| step(true, window, cx),
        )
        .debug_selector(|| "intensity-up".to_string())
    };
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .justify_between()
                .child(caption(t!("space.intensity"), cx))
                .child(div().text_xs().child(format!("{}%", intensity.percent()))),
        )
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(less.aria_label(t!("space.less_intensity")))
                .child(div().flex_1().child(Slider::new(slider)))
                .child(more.aria_label(t!("space.more_intensity"))),
        )
}

fn apply_check(
    id: (&'static str, usize),
    (label, checked, next): (&'static str, bool, ApplyTo),
    focus: &FocusHandle,
    on_change: impl Fn(ApplyTo, &mut Window, &mut App) + Clone + 'static,
    (window, cx): (&Window, &App),
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let ring = keyboard_focus(focus, window, cx);
    let on_key = on_change.clone();
    option_row(
        div()
            .id(id)
            .track_focus(focus)
            .role(Role::CheckBox)
            .aria_label(label)
            .aria_toggled(toggled(checked))
            .self_start()
            .min_h(rem_px(OPTION_HEIGHT))
            .flex()
            .items_center()
            .gap(rem_px(OPTION_GAP))
            .cursor_pointer(),
        ring,
        &calm,
    )
    .on_click(move |_, window, cx| on_change(next, window, cx))
    .on_key_down(move |event: &KeyDownEvent, window, cx| {
        if event.keystroke.key.as_str() == "space" {
            on_key(next, window, cx);
            cx.stop_propagation();
        }
    })
    .child(check_box(checked, ring, &calm))
    .child(div().text_sm().text_color(calm.ink).child(label))
}

pub fn apply_to_checkboxes(
    prefix: &'static str,
    apply_to: ApplyTo,
    (header_focus, workbooks_focus): (&FocusHandle, &FocusHandle),
    on_change: impl Fn(ApplyTo, &mut Window, &mut App) + Clone + 'static,
    window: &Window,
    cx: &App,
) -> Div {
    v_flex()
        .gap_1()
        .child(caption(t!("space.apply_to"), cx))
        .child(apply_check(
            (prefix, 0usize),
            (
                t!("space.apply_header"),
                apply_to.header(),
                ApplyTo::of(!apply_to.header(), apply_to.workbooks()),
            ),
            header_focus,
            on_change.clone(),
            (window, cx),
        ))
        .child(apply_check(
            (prefix, 1usize),
            (
                t!("space.apply_workbooks"),
                apply_to.workbooks(),
                ApplyTo::of(apply_to.header(), !apply_to.workbooks()),
            ),
            workbooks_focus,
            on_change,
            (window, cx),
        ))
}

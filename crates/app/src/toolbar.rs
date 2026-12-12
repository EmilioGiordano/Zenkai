use gpui_kit::assets::IconName;
use gpui_kit::base::{Disableable, Selectable, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme, FocusableExt, Sizable, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_agent::preferences::InterfaceScale;
use zenkai_i18n::t;
use zenkai_types::{CellStyle, HAlign, Rotation, Underline, VAlign};

use crate::actions::*;
use crate::condfmt::menus::condfmt_menu;
use crate::focus_ring::{inset_focus_ring, keyboard_in_use};
use crate::interface_scale::{self, rem_px};
use crate::keymap;

pub(crate) mod more_menu;
mod overflow;

use more_menu::{MoreState, borders_rows, more_menu, orientation_rows};
use overflow::{Slot, drawn, moved_controls};

fn tool(
    cx: &App,
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    action: impl Action + Clone,
) -> Button {
    Button::new(id)
        .ghost()
        .compact()
        .icon(icon)
        .accessibility_label(tooltip)
        .tooltip(keymap::labeled(cx, tooltip, &action))
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

// gpui-component's Button takes a role and a toggled state but not a position in the set.
fn exclusive_choice(button: Button, checked: bool) -> Button {
    #[cfg(test)]
    tests::note_choice(checked);
    button
        .role(Role::RadioButton)
        .toggled(checked)
        .selected(checked)
}

fn horizontal_alignment(cx: &App, align: HAlign) -> [Button; 4] {
    [
        exclusive_choice(
            tool(
                cx,
                "align-left",
                IconName::TextAlignStart,
                t!("toolbar.align_left"),
                AlignLeft,
            ),
            align == HAlign::Left,
        ),
        exclusive_choice(
            tool(
                cx,
                "align-center",
                IconName::TextAlignCenter,
                t!("toolbar.align_center"),
                AlignCenter,
            ),
            align == HAlign::Center,
        ),
        exclusive_choice(
            tool(
                cx,
                "align-right",
                IconName::TextAlignEnd,
                t!("toolbar.align_right"),
                AlignRight,
            ),
            align == HAlign::Right,
        ),
        exclusive_choice(
            tool(
                cx,
                "align-center-across-selection",
                IconName::UnfoldHorizontal,
                t!("toolbar.align_center_across_selection"),
                AlignCenterAcrossSelection,
            ),
            align == HAlign::CenterContinuous,
        ),
    ]
}

fn vertical_alignment(cx: &App, valign: VAlign) -> [Button; 3] {
    [
        exclusive_choice(
            tool(
                cx,
                "align-top",
                IconName::AlignVerticalJustifyStart,
                t!("toolbar.align_top"),
                AlignTop,
            ),
            valign == VAlign::Top,
        ),
        exclusive_choice(
            tool(
                cx,
                "align-middle",
                IconName::AlignVerticalJustifyCenter,
                t!("toolbar.align_middle"),
                AlignMiddle,
            ),
            valign == VAlign::Center,
        ),
        exclusive_choice(
            tool(
                cx,
                "align-bottom",
                IconName::AlignVerticalJustifyEnd,
                t!("toolbar.align_bottom"),
                AlignBottom,
            ),
            valign == VAlign::Bottom,
        ),
    ]
}

fn separator(cx: &App) -> Div {
    div()
        .w(px(1.0))
        .h(rem_px(18.0))
        .mx_1()
        .bg(cx.theme().border)
}

fn shortcut_row(label: &'static str, keys: String, muted: Hsla) -> impl IntoElement {
    h_flex()
        .justify_between()
        .gap_4()
        .child(label)
        .child(div().text_color(muted).child(keys))
}

fn keys_of(cx: &App, action: &dyn Action) -> String {
    keymap::shortcut(cx, action).unwrap_or_else(|| t!("settings.no_shortcut").to_string())
}

// Shown only while the interface is not at 100%, so the state is visible and one click away
// from the controls that change it.
fn interface_size(cx: &App) -> Option<impl IntoElement> {
    let scale = interface_scale::shown(cx);
    if scale == InterfaceScale::default() {
        return None;
    }
    let percent = scale.percent();
    let muted = cx.theme().muted_foreground;
    let smaller_keys = keys_of(cx, &InterfaceSmaller);
    let larger_keys = keys_of(cx, &InterfaceLarger);
    let reset_keys = keys_of(cx, &InterfaceReset);
    Some(
        Popover::new("interface-size")
            .anchor(Anchor::TopRight)
            .trigger(
                Button::new("interface-size-trigger")
                    .ghost()
                    .compact()
                    .label(t!("interface.pill", percent = percent)),
            )
            .content(move |_, _, _| {
                v_flex()
                    .w(rem_px(280.0))
                    .gap_2()
                    .text_sm()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(t!("interface.title"))
                            .child(
                                h_flex()
                                    .gap_1()
                                    .items_center()
                                    .child(
                                        Button::new("interface-smaller")
                                            .compact()
                                            .icon(IconName::Minus)
                                            .accessibility_label(t!("interface.smaller"))
                                            .tooltip(t!("interface.smaller"))
                                            .on_click(|_, window, cx| {
                                                window.dispatch_action(
                                                    InterfaceSmaller.boxed_clone(),
                                                    cx,
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .w(rem_px(44.0))
                                            .text_center()
                                            .child(format!("{percent}%")),
                                    )
                                    .child(
                                        Button::new("interface-larger")
                                            .compact()
                                            .icon(IconName::Plus)
                                            .accessibility_label(t!("interface.larger"))
                                            .tooltip(t!("interface.larger"))
                                            .on_click(|_, window, cx| {
                                                window.dispatch_action(
                                                    InterfaceLarger.boxed_clone(),
                                                    cx,
                                                )
                                            }),
                                    ),
                            ),
                    )
                    .child(shortcut_row(
                        t!("interface.smaller"),
                        smaller_keys.clone(),
                        muted,
                    ))
                    .child(shortcut_row(
                        t!("interface.larger"),
                        larger_keys.clone(),
                        muted,
                    ))
                    .child(shortcut_row(
                        t!("interface.reset"),
                        reset_keys.clone(),
                        muted,
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t!("interface.note")),
                    )
            }),
    )
}

pub struct ColorPickers {
    pub font: Entity<ColorPickerState>,
    pub fill: Entity<ColorPickerState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatPainterButton {
    Off,
    Armed,
    Locked,
    Disabled,
}

pub fn format_painter_button(
    state: FormatPainterButton,
    on_click: impl Fn(&u8, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let foreground = cx.theme().foreground;
    let disabled = state == FormatPainterButton::Disabled;
    let active = matches!(
        state,
        FormatPainterButton::Armed | FormatPainterButton::Locked
    );
    let locked = state == FormatPainterButton::Locked;
    let label = if locked {
        t!("toolbar.format_painter_locked")
    } else {
        t!("toolbar.format_painter")
    };
    let tooltip = match state {
        FormatPainterButton::Disabled => {
            keymap::labeled(cx, t!("toolbar.format_painter"), &FormatPainter)
        }
        FormatPainterButton::Off => format!(
            "{}. {}",
            keymap::labeled(cx, t!("toolbar.format_painter"), &FormatPainter),
            t!("toolbar.format_painter_tip")
        ),
        FormatPainterButton::Armed => format!(
            "{}. {}",
            keymap::labeled(cx, t!("toolbar.format_painter_on"), &FormatPainter),
            t!("toolbar.format_painter_stop")
        ),
        FormatPainterButton::Locked => format!(
            "{}. {}",
            keymap::labeled(cx, t!("toolbar.format_painter_locked"), &FormatPainter),
            t!("toolbar.format_painter_stop")
        ),
    };
    let button = Button::new("format-painter")
        .ghost()
        .compact()
        .icon(IconName::Paintbrush)
        .accessibility_label(label)
        .tooltip(tooltip)
        .disabled(disabled)
        .selected(active)
        .toggled(active)
        .when(active, |button| button.border_1().border_color(foreground))
        .on_click(move |event, window, cx| {
            if event.standard_click() {
                let count = u8::try_from(event.click_count()).unwrap_or(u8::MAX);
                on_click(&count, window, cx);
            }
        });
    div().relative().child(button).when(locked, |wrap| {
        wrap.child(
            div()
                .absolute()
                .left(rem_px(8.0))
                .right(rem_px(8.0))
                .bottom(rem_px(3.0))
                .h(rem_px(2.0))
                .rounded(px(1.0))
                .bg(foreground),
        )
    })
}

// Each half of the AutoSum button sits in a wrapper that owns a handle, so the toolbar can
// tell when the button inside holds the keyboard focus and draw the app's ring around it.
pub struct AutoSumFocus {
    sum: FocusHandle,
    menu: FocusHandle,
}

impl AutoSumFocus {
    pub fn new(cx: &App) -> AutoSumFocus {
        AutoSumFocus {
            sum: cx.focus_handle(),
            menu: cx.focus_handle(),
        }
    }
}

fn ring_layers(theme: &Theme, focused: bool) -> Option<Vec<BoxShadow>> {
    focused.then(|| inset_focus_ring(theme))
}

fn aggregate_rows() -> [(&'static str, Box<dyn Action>); 5] {
    [
        (t!("autosum.sum"), Box::new(AutoSum)),
        (t!("autosum.average"), Box::new(AutoSumAverage)),
        (t!("autosum.count"), Box::new(AutoSumCountNumbers)),
        (t!("autosum.max"), Box::new(AutoSumMax)),
        (t!("autosum.min"), Box::new(AutoSumMin)),
    ]
}

// Rows carry a click handler and no action, so the menu draws no shortcut hint on them.
pub(crate) fn menu_items() -> Vec<PopupMenuItem> {
    aggregate_rows()
        .into_iter()
        .map(|(label, action)| {
            PopupMenuItem::new(label)
                .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
        })
        .collect()
}

fn autosum(focus: &AutoSumFocus, window: &Window, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let typing = keyboard_in_use(cx);
    let sum_ring = ring_layers(theme, typing && focus.sum.contains_focused(window, cx));
    let menu_ring = ring_layers(theme, typing && focus.menu.contains_focused(window, cx));
    h_flex()
        .gap_0p5()
        .child(
            div().id("autosum-focus").track_focus(&focus.sum).child(
                tool(
                    cx,
                    "autosum",
                    IconName::Sigma,
                    t!("toolbar.autosum"),
                    AutoSum,
                )
                .focus_ring(false)
                .when_some(sum_ring, |button, layers| button.shadow(layers)),
            ),
        )
        .child(
            div()
                .id("autosum-menu-focus")
                .track_focus(&focus.menu)
                .child(
                    Button::new("autosum-menu")
                        .ghost()
                        .compact()
                        .xsmall()
                        .icon(IconName::ChevronDown)
                        .w(rem_px(24.0))
                        .h(rem_px(32.0))
                        .focus_ring(false)
                        .when_some(menu_ring, |button, layers| button.shadow(layers))
                        .accessibility_label(t!("toolbar.autosum_menu"))
                        .tooltip(t!("toolbar.autosum_menu"))
                        .dropdown_menu(|menu, _, _| {
                            menu_items()
                                .into_iter()
                                .fold(menu, |menu, item| menu.item(item))
                        }),
                ),
        )
}

pub struct BarState<'a> {
    pub style: &'a CellStyle,
    pub filtered: bool,
    pub painter: FormatPainterButton,
    pub side_panels_px: f32,
}

struct Control {
    id: &'static str,
    slot: Slot,
    element: AnyElement,
}

impl Control {
    fn button(id: &'static str, element: AnyElement) -> Control {
        Control {
            id,
            slot: Slot::Control,
            element,
        }
    }

    fn gap(id: &'static str, element: AnyElement) -> Control {
        Control {
            id,
            slot: Slot::Separator,
            element,
        }
    }
}

pub fn render(
    state: BarState<'_>,
    colors: &ColorPickers,
    painter: impl IntoElement,
    autosum_focus: &AutoSumFocus,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let BarState {
        style,
        filtered,
        painter: painter_state,
        side_panels_px,
    } = state;
    let theme = cx.theme();
    let rotation = style.rotation;
    let scale = interface_scale::shown(cx);
    let window_px = f32::from(window.viewport_size().width);
    let moved = moved_controls(
        scale.percent(),
        window_px,
        side_panels_px,
        scale != InterfaceScale::default(),
    );
    let show = |id: &str| !moved.contains(&id);
    let [left, center, right, center_across_selection] = horizontal_alignment(cx, style.align);
    let [top, middle, bottom] = vertical_alignment(cx, style.valign);
    // In toolbar order; a separator shows only with a shown control on both sides.
    let items: Vec<Control> = vec![
        Control::button(
            "new",
            tool(
                cx,
                "new",
                IconName::FilePlus,
                t!("toolbar.new"),
                NewWorkbook,
            )
            .into_any_element(),
        ),
        Control::button(
            "open",
            tool(cx, "open", IconName::FolderOpen, t!("toolbar.open"), Open).into_any_element(),
        ),
        Control::button(
            "save",
            tool(cx, "save", IconName::Save, t!("toolbar.save"), Save).into_any_element(),
        ),
        Control::gap("sep0", separator(cx).into_any_element()),
        Control::button(
            "undo",
            tool(cx, "undo", IconName::Undo2, t!("toolbar.undo"), Undo).into_any_element(),
        ),
        Control::button(
            "redo",
            tool(cx, "redo", IconName::Redo2, t!("toolbar.redo"), Redo).into_any_element(),
        ),
        Control::gap("sep1", separator(cx).into_any_element()),
        Control::button("painter", painter.into_any_element()),
        Control::gap("sep2", separator(cx).into_any_element()),
        Control::button(
            "bold",
            tool(cx, "bold", IconName::Bold, t!("toolbar.bold"), ToggleBold)
                .selected(style.bold)
                .into_any_element(),
        ),
        Control::button(
            "italic",
            tool(
                cx,
                "italic",
                IconName::Italic,
                t!("toolbar.italic"),
                ToggleItalic,
            )
            .selected(style.italic)
            .into_any_element(),
        ),
        Control::button(
            "underline",
            tool(
                cx,
                "underline",
                IconName::Underline,
                t!("toolbar.underline"),
                ToggleUnderline,
            )
            .selected(style.underline != Underline::None)
            .into_any_element(),
        ),
        Control::gap("sep3", separator(cx).into_any_element()),
        Control::button(
            "font-color",
            ColorPicker::new(&colors.font)
                .icon(IconName::Baseline)
                .accessibility_label(t!("toolbar.font_color"))
                .small()
                .into_any_element(),
        ),
        Control::button(
            "fill-color",
            ColorPicker::new(&colors.fill)
                .icon(IconName::PaintBucket)
                .accessibility_label(t!("toolbar.fill_color"))
                .small()
                .into_any_element(),
        ),
        Control::button(
            "borders",
            Button::new("borders")
                .ghost()
                .compact()
                .icon(IconName::Grid2x2)
                .accessibility_label(t!("toolbar.borders"))
                .tooltip(t!("toolbar.borders"))
                .dropdown_menu(|menu, _, _| borders_rows(menu))
                .into_any_element(),
        ),
        Control::gap("sep4", separator(cx).into_any_element()),
        Control::button("align-left", left.into_any_element()),
        Control::button("align-center", center.into_any_element()),
        Control::button("align-right", right.into_any_element()),
        Control::button(
            "align-center-across-selection",
            center_across_selection.into_any_element(),
        ),
        Control::gap("sep5", separator(cx).into_any_element()),
        Control::button("align-top", top.into_any_element()),
        Control::button("align-middle", middle.into_any_element()),
        Control::button("align-bottom", bottom.into_any_element()),
        Control::button(
            "wrap",
            tool(
                cx,
                "wrap",
                IconName::TextWrap,
                t!("toolbar.wrap_text"),
                ToggleWrapText,
            )
            .selected(style.wrap)
            .into_any_element(),
        ),
        Control::button(
            "shrink-to-fit",
            tool(
                cx,
                "shrink-to-fit",
                IconName::Shrink,
                t!("toolbar.shrink_to_fit"),
                ToggleShrinkToFit,
            )
            .selected(style.shrink)
            .into_any_element(),
        ),
        Control::button(
            "orientation",
            Button::new("orientation")
                .ghost()
                .compact()
                .icon(IconName::ArrowUpRight)
                .accessibility_label(t!("toolbar.orientation"))
                .tooltip(t!("toolbar.orientation"))
                .selected(matches!(rotation, Rotation::Degrees(_) | Rotation::Stacked))
                .dropdown_menu(move |menu, _, _| orientation_rows(menu, rotation))
                .into_any_element(),
        ),
        Control::gap("sep6", separator(cx).into_any_element()),
        Control::button(
            "general",
            tool(
                cx,
                "general",
                IconName::CaseSensitive,
                t!("toolbar.format_general"),
                FormatGeneral,
            )
            .into_any_element(),
        ),
        Control::button(
            "increase",
            tool(
                cx,
                "more-decimals",
                IconName::DecimalsArrowRight,
                t!("toolbar.increase_decimal"),
                IncreaseDecimal,
            )
            .into_any_element(),
        ),
        Control::button(
            "decrease",
            tool(
                cx,
                "fewer-decimals",
                IconName::DecimalsArrowLeft,
                t!("toolbar.decrease_decimal"),
                DecreaseDecimal,
            )
            .into_any_element(),
        ),
        Control::button(
            "number",
            tool(
                cx,
                "number",
                IconName::Hash,
                t!("toolbar.format_number"),
                FormatNumber,
            )
            .into_any_element(),
        ),
        Control::button(
            "currency",
            tool(
                cx,
                "currency",
                IconName::DollarSign,
                t!("toolbar.format_currency"),
                FormatCurrency,
            )
            .into_any_element(),
        ),
        Control::button(
            "percent",
            tool(
                cx,
                "percent",
                IconName::Percent,
                t!("toolbar.format_percent"),
                FormatPercent,
            )
            .into_any_element(),
        ),
        Control::button(
            "date",
            tool(
                cx,
                "date",
                IconName::Calendar,
                t!("toolbar.format_date"),
                FormatDate,
            )
            .into_any_element(),
        ),
        Control::gap("sep7", separator(cx).into_any_element()),
        Control::button(
            "condfmt",
            Button::new("condfmt")
                .ghost()
                .compact()
                .icon(IconName::Highlighter)
                .accessibility_label(t!("toolbar.conditional_formatting"))
                .tooltip(t!("toolbar.conditional_formatting"))
                .dropdown_menu(condfmt_menu)
                .into_any_element(),
        ),
        Control::button(
            "filter",
            tool(
                cx,
                "filter",
                IconName::Funnel,
                t!("toolbar.filter"),
                ToggleAutoFilter,
            )
            .selected(filtered)
            .into_any_element(),
        ),
        Control::button(
            "autosum",
            autosum(autosum_focus, window, cx).into_any_element(),
        ),
        Control::button(
            "chart",
            tool(
                cx,
                "chart",
                IconName::ChartColumn,
                t!("toolbar.chart"),
                InsertChart,
            )
            .into_any_element(),
        ),
        Control::gap("sep8", separator(cx).into_any_element()),
        Control::button(
            "zoom-out",
            tool(
                cx,
                "zoom-out",
                IconName::ZoomOut,
                t!("toolbar.zoom_out"),
                ZoomOut,
            )
            .into_any_element(),
        ),
        Control::button(
            "zoom-in",
            tool(
                cx,
                "zoom-in",
                IconName::ZoomIn,
                t!("toolbar.zoom_in"),
                ZoomIn,
            )
            .into_any_element(),
        ),
        Control::button(
            "theme",
            tool(
                cx,
                "theme",
                IconName::SunMoon,
                t!("toolbar.theme"),
                ToggleTheme,
            )
            .into_any_element(),
        ),
    ];
    let slots: Vec<(Slot, bool)> = items
        .iter()
        .map(|control| (control.slot, show(control.id)))
        .collect();
    let keep = drawn(&slots);
    let mut bar = h_flex()
        .h(rem_px(36.0))
        .px_2()
        .gap_0p5()
        .items_center()
        .bg(theme.title_bar)
        .border_b_1()
        .border_color(theme.border);
    for (control, keep) in items.into_iter().zip(keep) {
        if keep {
            bar = bar.child(control.element);
        }
    }
    bar = bar.child(div().flex_1());
    if let Some(pill) = interface_size(cx) {
        bar = bar.child(pill.into_any_element());
    }
    if !moved.is_empty() {
        let kept = moved.clone();
        let more_state = MoreState {
            style: style.clone(),
            filtered,
            painter: painter_state,
        };
        bar = bar.child(
            Button::new("more")
                .ghost()
                .compact()
                .label("»")
                .accessibility_label(t!("toolbar.more"))
                .tooltip(t!("toolbar.more"))
                .dropdown_menu(move |menu, window, cx| {
                    more_menu(&kept, &more_state, menu, window, cx)
                }),
        );
    }
    bar
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Theme;
    use gpui_kit::component::menu::PopupMenuItem;
    use gpui_kit::{Action, TestAppContext, px};
    use zenkai_types::{HAlign, VAlign};

    use super::{
        aggregate_rows, horizontal_alignment, menu_items, overflow, ring_layers, vertical_alignment,
    };
    use crate::actions::{AutoSum, AutoSumAverage, AutoSumCountNumbers, AutoSumMax, AutoSumMin};

    // What the alignment groups marked as radio buttons, in drawing order: the accessibility
    // tree is not built under test.
    thread_local! {
        static CHOICES: std::cell::RefCell<Vec<bool>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    pub(super) fn note_choice(checked: bool) {
        CHOICES.with(|choices| choices.borrow_mut().push(checked));
    }

    fn checked_after(draw: impl FnOnce()) -> Vec<bool> {
        CHOICES.with(|choices| choices.borrow_mut().clear());
        draw();
        CHOICES.with(|choices| choices.take())
    }

    #[gpui_kit::test]
    fn the_horizontal_group_marks_only_the_button_of_the_cells_alignment(cx: &mut TestAppContext) {
        let checked =
            |align| checked_after(|| cx.update(|cx| drop(horizontal_alignment(cx, align))));
        assert_eq!(checked(HAlign::Left), [true, false, false, false]);
        assert_eq!(checked(HAlign::Center), [false, true, false, false]);
        assert_eq!(checked(HAlign::Right), [false, false, true, false]);
        assert_eq!(
            checked(HAlign::CenterContinuous),
            [false, false, false, true]
        );
        assert_eq!(checked(HAlign::General), [false; 4]);
    }

    #[gpui_kit::test]
    fn the_vertical_group_marks_only_the_button_of_the_cells_alignment(cx: &mut TestAppContext) {
        let checked =
            |valign| checked_after(|| cx.update(|cx| drop(vertical_alignment(cx, valign))));
        assert_eq!(checked(VAlign::Top), [true, false, false]);
        assert_eq!(checked(VAlign::Center), [false, true, false]);
        assert_eq!(checked(VAlign::Bottom), [false, false, true]);
        assert_eq!(checked(VAlign::Justify), [false; 3]);
        assert_eq!(checked(VAlign::Distributed), [false; 3]);
    }

    #[test]
    fn the_menu_rows_run_the_five_functions_in_excels_order() {
        let rows = aggregate_rows();
        let labels: Vec<&str> = rows.iter().map(|(label, _)| *label).collect();
        assert_eq!(labels, ["Sum", "Average", "Count Numbers", "Max", "Min"]);
        let actions: Vec<&str> = rows.iter().map(|(_, action)| action.name()).collect();
        assert_eq!(
            actions,
            [
                AutoSum.name(),
                AutoSumAverage.name(),
                AutoSumCountNumbers.name(),
                AutoSumMax.name(),
                AutoSumMin.name()
            ]
        );
    }

    #[test]
    fn no_menu_row_carries_an_action_so_none_draws_a_shortcut_hint() {
        let items = menu_items();
        assert_eq!(items.len(), 5);
        for item in &items {
            assert!(matches!(
                item,
                PopupMenuItem::Item {
                    action: None,
                    handler: Some(_),
                    ..
                }
            ));
        }
    }

    #[test]
    fn the_ring_is_drawn_inside_the_button_only_while_it_holds_the_focus() {
        let theme = Theme::default();
        assert!(ring_layers(&theme, false).is_none());
        let layers = ring_layers(&theme, true).unwrap();
        let spreads: Vec<_> = layers.iter().map(|layer| layer.spread_radius).collect();
        assert_eq!(spreads, [px(1.0)]);
        assert!(layers.iter().all(|layer| layer.inset));
    }

    // The ids the bar draws are only in `render`, so the list the overflow model uses is
    // compared with them in the source: a control added to one and not the other fails here.
    #[test]
    fn the_bar_draws_the_controls_the_overflow_model_counts_in_the_same_order() {
        let source = include_str!("toolbar.rs");
        let render = source.split("#[cfg(test)]\nmod tests").next().unwrap();
        let mut drawn = Vec::new();
        for kind in ["Control::button(", "Control::gap("] {
            for (at, _) in render.match_indices(kind) {
                let rest = render[at + kind.len()..].trim_start();
                if let Some(quoted) = rest.strip_prefix('"') {
                    let id = &quoted[..quoted.find('"').unwrap()];
                    drawn.push((at, id));
                }
            }
        }
        drawn.sort();
        let drawn: Vec<&str> = drawn.into_iter().map(|(_, id)| id).collect();
        assert_eq!(drawn, overflow::bar_ids());
    }
}

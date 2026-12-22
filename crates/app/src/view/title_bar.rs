use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::h_flex;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, FocusableExt, Icon, TitleBar, window_paddings};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use zenkai_i18n::t;

use super::{Workspace, sidebar};
use crate::actions::{SelectTheme, TogglePalette, ToggleSidebar};
use crate::calm::Calm;
use crate::focus_ring;
use crate::interface_scale::rem_px;
use crate::keymap;
use crate::pane_cycle::Step;
use crate::theme;

pub(super) const CONTEXT: &str = "TitleBar";

const BAR_HEIGHT: f32 = 34.0;
const BUTTON_WIDTH: f32 = 32.0;
const BUTTON_HEIGHT: f32 = 28.0;
const FIELD_HEIGHT: f32 = 25.0;
const FIELD_TOP: f32 = 4.0;
const NAME_GAP: f32 = 16.0;
const NAME_HEIGHT: f32 = 20.0;
const FULLSCREEN_INSET: f32 = 12.0;
#[cfg(target_os = "macos")]
const LEFT_PADDING: Pixels = px(80.0);
#[cfg(not(target_os = "macos"))]
const LEFT_PADDING: Pixels = px(12.0);

// What gpui-component draws around the app when it also draws the window's frame.
const FRAME_BORDER: Pixels = px(1.0);

const PALETTE_WIDTH: f32 = 560.0;
const PALETTE_LIST_HEIGHT: f32 = 420.0;
const PALETTE_MIN_LIST_HEIGHT: f32 = 96.0;
const PALETTE_SEARCH_HEIGHT: f32 = 38.0;
pub(super) const WINDOW_MARGIN: f32 = 8.0;

// The size of the window at 100% interface size, which is what the breakpoints are written
// for: a larger interface runs out of room sooner.
pub(super) fn interface_size(window: &Window) -> Size<f32> {
    let viewport = window.viewport_size();
    let frame = frame_edges(window);
    let scale = 1.0 / rem_px(1.0).to_pixels(window.rem_size()).as_f32();
    size(
        (viewport.width - frame.left - frame.right).as_f32() * scale,
        (viewport.height - frame.top - frame.bottom).as_f32() * scale,
    )
}

// On Linux the app may draw its own shadow and border, and the viewport counts them.
fn frame_edges(window: &Window) -> Edges<Pixels> {
    with_border(window_paddings(window), window.window_decorations())
}

fn with_border(shadow: Edges<Pixels>, decorations: Decorations) -> Edges<Pixels> {
    let Decorations::Client { tiling } = decorations else {
        return Edges::default();
    };
    let border = |tiled: bool| if tiled { px(0.0) } else { FRAME_BORDER };
    Edges {
        top: shadow.top + border(tiling.top),
        right: shadow.right + border(tiling.right),
        bottom: shadow.bottom + border(tiling.bottom),
        left: shadow.left + border(tiling.left),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CommandField {
    WithShortcut,
    LabelOnly,
    Icon,
}

impl CommandField {
    pub(super) fn for_width(window_width: f32) -> CommandField {
        if window_width >= 1000.0 {
            CommandField::WithShortcut
        } else if window_width >= 720.0 {
            CommandField::LabelOnly
        } else {
            CommandField::Icon
        }
    }

    fn width(self) -> Option<f32> {
        match self {
            CommandField::WithShortcut => Some(360.0),
            CommandField::LabelOnly => Some(220.0),
            CommandField::Icon => None,
        }
    }
}

// Where the palette opens: over the field it grows out of, or under the bar when the field is
// only an icon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PalettePlace {
    pub top: f32,
    pub width: f32,
    pub list_height: f32,
}

impl PalettePlace {
    pub(super) fn in_window(window: Size<f32>) -> PalettePlace {
        let (top, room) = match CommandField::for_width(window.width) {
            CommandField::WithShortcut => (3.0, PALETTE_WIDTH),
            CommandField::LabelOnly => (3.0, window.width - 220.0),
            CommandField::Icon => (38.0, window.width - 2.0 * WINDOW_MARGIN),
        };
        let below = window.height - top - PALETTE_SEARCH_HEIGHT - WINDOW_MARGIN;
        PalettePlace {
            top,
            width: room.min(PALETTE_WIDTH),
            list_height: below.clamp(PALETTE_MIN_LIST_HEIGHT, PALETTE_LIST_HEIGHT),
        }
    }
}

const PICKER_WIDTH: f32 = 336.0;
const PICKER_TOP: f32 = 38.0;
const PICKER_AROUND_LIST: f32 = 76.0;

// The theme picker hangs from its button; in a narrow window it goes to the window's edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PickerPlace {
    pub top: f32,
    pub width: f32,
    pub list_height: f32,
    pub under_its_button: bool,
}

impl PickerPlace {
    pub(super) fn in_window(window: Size<f32>) -> PickerPlace {
        let below = window.height - PICKER_TOP - PICKER_AROUND_LIST - WINDOW_MARGIN;
        PickerPlace {
            top: PICKER_TOP,
            width: PICKER_WIDTH.min(window.width - 2.0 * WINDOW_MARGIN),
            list_height: below.max(PALETTE_MIN_LIST_HEIGHT),
            under_its_button: CommandField::for_width(window.width) != CommandField::Icon,
        }
    }
}

// The bar itself never tracks the focus: a tracked element takes it on a mouse press, and
// dragging the window would pull it out of the sheet. Two empty marks stand at its ends
// instead, and the key context says whether the focus is between them.
pub(super) struct TitleBarFocus {
    start: FocusHandle,
    pub field: FocusHandle,
    pub theme: FocusHandle,
    // How far the theme button ends from the right edge of the window, as last drawn: the
    // window buttons beside it differ from one system to another.
    pub theme_edge: Rc<Cell<Pixels>>,
    end: FocusHandle,
}

impl TitleBarFocus {
    pub(super) fn new(cx: &mut App) -> TitleBarFocus {
        TitleBarFocus {
            start: cx.focus_handle(),
            field: cx.focus_handle().tab_stop(true),
            theme: cx.focus_handle().tab_stop(true),
            theme_edge: Rc::default(),
            end: cx.focus_handle(),
        }
    }

    pub(super) fn is_inside(window: &Window) -> bool {
        window
            .context_stack()
            .iter()
            .any(|context| context.contains(CONTEXT))
    }

    pub(super) fn focus_first(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.start, cx);
        window.focus_next(cx);
    }

    fn focus_last(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.end, cx);
        window.focus_prev(cx);
    }

    pub(super) fn step_within(&self, step: Step, window: &mut Window, cx: &mut App) {
        match step {
            Step::Next => window.focus_next(cx),
            Step::Previous => window.focus_prev(cx),
        }
        if Self::is_inside(window) {
            return;
        }
        match step {
            Step::Next => self.focus_first(window, cx),
            Step::Previous => self.focus_last(window, cx),
        }
    }
}

// Every button of the bar lights up the same way, whichever element draws it.
struct BarFills {
    hover: Hsla,
    pressed: Hsla,
}

impl BarFills {
    fn of(cx: &App) -> BarFills {
        let calm = Calm::of(cx);
        BarFills {
            hover: cx.theme().secondary_hover,
            pressed: if calm.high_contrast {
                calm.row_wash
            } else {
                cx.theme().secondary_active
            },
        }
    }
}

// A button of the bar: 28 px high so its focus line, drawn inside its edge, clears the bar.
pub(super) fn bar_button(button: Button, cx: &App) -> Button {
    let line = Calm::of(cx).inset_line();
    let fills = BarFills::of(cx);
    let look = ButtonCustomVariant::new(cx)
        .hover(fills.hover)
        .active(fills.pressed);
    button
        .custom(look)
        .compact()
        .w(rem_px(BUTTON_WIDTH))
        .h(rem_px(BUTTON_HEIGHT))
        .focus_ring(false)
        .focus_visible(move |style| style.shadow(line))
}

impl Workspace {
    pub(super) fn render_title_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let window_width = interface_size(window).width;
        let field = CommandField::for_width(window_width);
        let field_left = field.width().map(|width| (window_width - width) / 2.0);
        let inset = if window.is_fullscreen() {
            FULLSCREEN_INSET
        } else {
            0.0
        };
        let cycles = self.pane_cycle_applies();
        let command_field = self.render_command_field(field, window, cx);
        let theme_button = self.render_theme_button(window, cx);
        let (centred, beside_buttons) = match field_left {
            Some(left) => (
                Some(
                    div()
                        .absolute()
                        .top(rem_px(FIELD_TOP))
                        .left(rem_px(left - inset))
                        .child(command_field),
                ),
                None,
            ),
            None => (None, Some(command_field)),
        };
        TitleBar::new()
            .h(rem_px(BAR_HEIGHT))
            .pl_0()
            .bg(cx.theme().title_bar)
            .child(
                h_flex()
                    .relative()
                    .size_full()
                    .items_center()
                    .text_sm()
                    .when(cycles, |bar| {
                        bar.key_context(format!("PaneStop {CONTEXT}").as_str())
                    })
                    .child(div().track_focus(&self.panes.title_bar.start))
                    .child(
                        h_flex()
                            .pl(LEFT_PADDING)
                            .min_w_0()
                            .gap_2()
                            .items_center()
                            .map(|left| match field_left {
                                Some(field_left) => {
                                    left.flex_none().w(rem_px(field_left - inset - NAME_GAP))
                                }
                                None => left.flex_1(),
                            })
                            .child(self.render_sidebar_toggle(cx))
                            .child(self.render_document_name()),
                    )
                    .children(centred)
                    .when(field_left.is_some(), |bar| bar.child(div().flex_1()))
                    .child(
                        h_flex()
                            .flex_none()
                            .items_center()
                            .gap_0p5()
                            .children(beside_buttons)
                            .child(theme_button)
                            .child(self.render_chat_toggle(cx)),
                    )
                    .child(div().track_focus(&self.panes.title_bar.end)),
            )
    }

    fn render_sidebar_toggle(&self, cx: &App) -> impl IntoElement + use<> {
        let (icon, label) = if self.sidebar.visible {
            (IconName::PanelLeftClose, t!("sidebar.hide_tooltip"))
        } else {
            (IconName::PanelLeftOpen, t!("sidebar.show_tooltip"))
        };
        div().flex_none().occlude().child(
            bar_button(Button::new("toggle-sidebar"), cx)
                .icon(icon)
                .accessibility_label(label)
                .tooltip(keymap::labeled(cx, label, &ToggleSidebar))
                .on_click(|event, window, cx| {
                    if sidebar::is_primary_click(event) {
                        window.dispatch_action(ToggleSidebar.boxed_clone(), cx)
                    }
                }),
        )
    }

    // Out of the flow, so a long name is cut to the room there is: the bar of gpui-component
    // never shrinks and would grow with it instead.
    fn render_document_name(&self) -> impl IntoElement + use<> {
        let name = self
            .documents
            .shown_name_with_marker()
            .unwrap_or_else(|| "Zenkai".to_string());
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h(rem_px(NAME_HEIGHT))
            .child(
                div()
                    .debug_selector(|| "document-name".into())
                    .absolute()
                    .inset_0()
                    .line_height(rem_px(NAME_HEIGHT))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(name),
            )
    }

    // One element at every width, so a window that is resized never drops its focus.
    fn render_command_field(
        &self,
        layout: CommandField,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let calm = Calm::of(cx);
        let handle = &self.panes.title_bar.field;
        let label = t!("palette.placeholder");
        let shortcut = keymap::shortcut(cx, &TogglePalette);
        let ring = focus_ring::keyboard_focus(handle, window, cx);
        let open = self.palette.is_some();
        let covered = self.an_overlay_is_open();
        let field = opener("command-field", handle, label.to_string(), open)
            .when_some(shortcut.clone(), |field, keys| {
                field.aria_keyshortcuts(keys)
            })
            .when(layout != CommandField::WithShortcut && !covered, |field| {
                with_tip(field, move |cx| keymap::labeled(cx, label, &TogglePalette))
            })
            .on_click(cx.listener(|this, event, window, cx| {
                if sidebar::is_primary_click(event) {
                    this.toggle_palette(window, cx);
                }
            }));
        let Some(width) = layout.width() else {
            return icon_face(field, IconName::Search, open, ring, cx);
        };
        field
            .w(rem_px(width))
            .h(rem_px(FIELD_HEIGHT))
            .px(rem_px(10.0))
            .gap(rem_px(8.0))
            .border_1()
            .bg(cx.theme().background)
            .text_size(rem_px(13.0))
            .map(|field| field_face(field, ring, calm))
            .child(Icon::new(IconName::Search).size(rem_px(14.0)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(label),
            )
            .when(layout == CommandField::WithShortcut, |field| {
                field.children(shortcut.map(|keys| {
                    div()
                        .flex_none()
                        .text_size(rem_px(12.0))
                        .whitespace_nowrap()
                        .child(keys)
                }))
            })
    }

    fn render_theme_button(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let handle = &self.panes.title_bar.theme;
        let edge = self.panes.title_bar.theme_edge.clone();
        let name = t!("theme_picker.button", name = theme::kept_theme(cx).name()).to_string();
        let ring = focus_ring::keyboard_focus(handle, window, cx);
        let open = self.theme_picker.is_some();
        let button = opener("theme-button", handle, name, open)
            .when_some(keymap::shortcut(cx, &SelectTheme), |button, keys| {
                button.aria_keyshortcuts(keys)
            })
            .when(!self.an_overlay_is_open(), |button| {
                with_tip(button, |cx| {
                    keymap::labeled(cx, t!("theme_picker.label"), &SelectTheme)
                })
            })
            .on_click(cx.listener(|this, event, window, cx| {
                if sidebar::is_primary_click(event) {
                    this.toggle_theme_picker(window, cx);
                }
            }));
        icon_face(button, IconName::Palette, open, ring, cx)
            .relative()
            .child(
                canvas(
                    move |bounds, window, _| {
                        let frame = frame_edges(window).right;
                        edge.set(window.viewport_size().width - frame - bounds.right());
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
    }
}

// A control of the bar that opens a list: a press never takes the focus from the sheet.
fn opener(id: &'static str, handle: &FocusHandle, name: String, expanded: bool) -> Stateful<Div> {
    h_flex()
        .id(id)
        .debug_selector(move || id.into())
        .track_focus(handle)
        .occlude()
        .role(Role::Button)
        .aria_label(name)
        .aria_expanded(expanded)
        .flex_none()
        .items_center()
        .cursor_default()
        .rounded(rem_px(6.0))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

// Left out while an overlay is open: gpui paints a tooltip over everything, even when the
// control it belongs to is covered.
fn with_tip(control: Stateful<Div>, tip: impl Fn(&App) -> String + 'static) -> Stateful<Div> {
    control.tooltip(move |window, cx| {
        let text = SharedString::from(tip(cx));
        Tooltip::element(move |_, _| {
            div()
                .debug_selector(|| "title-bar-tip".into())
                .child(text.clone())
        })
        .build(window, cx)
    })
}

fn icon_face(
    control: Stateful<Div>,
    icon: IconName,
    open: bool,
    ring: bool,
    cx: &App,
) -> Stateful<Div> {
    let calm = Calm::of(cx);
    let fills = BarFills::of(cx);
    control
        .justify_center()
        .w(rem_px(BUTTON_WIDTH))
        .h(rem_px(BUTTON_HEIGHT))
        .text_color(calm.ink)
        .map(|control| {
            if open {
                control.bg(fills.pressed)
            } else {
                control
                    .hover(|style| style.bg(fills.hover))
                    .active(|style| style.bg(fills.pressed))
            }
        })
        .when(ring, |control| control.shadow(calm.inset_focus()))
        .child(Icon::new(icon).size(rem_px(16.0)))
}

fn field_face(field: Stateful<Div>, ring: bool, calm: Calm) -> Stateful<Div> {
    if ring {
        return field
            .border_color(calm.keyboard_border())
            .text_color(calm.ink)
            .shadow(calm.flush_focus());
    }
    field
        .border_color(calm.title_field_border)
        .text_color(calm.title_field_text)
        .hover(|style| {
            let style = style
                .border_color(calm.title_field_hover)
                .text_color(calm.ink);
            if calm.high_contrast {
                style.bg(calm.row_wash)
            } else {
                style
            }
        })
        .active(|style| style.bg(calm.row_wash))
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Decorations, Edges, Tiling, px};

    use super::with_border;

    #[test]
    fn a_frame_the_app_draws_is_left_out_of_its_size_except_on_tiled_sides() {
        let floating = Decorations::Client {
            tiling: Tiling::default(),
        };
        assert_eq!(
            with_border(Edges::all(px(20.0)), floating),
            Edges::all(px(21.0))
        );
        let maximized = Decorations::Client {
            tiling: Tiling::tiled(),
        };
        assert_eq!(with_border(Edges::default(), maximized), Edges::default());
        assert_eq!(
            with_border(Edges::default(), Decorations::Server),
            Edges::default()
        );
    }
}

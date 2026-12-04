use std::ops::Range;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::{Rgb, Underline};

use super::Workspace;
use super::format_dialog_view::secondary_text;
use crate::contrast::readable;
use crate::focus_ring::{focus_field, focus_ring, inset_focus_ring, keyboard_focus};
use crate::font_draft::{Check, FontStyle, STANDARD_SIZES, parse_size, standard_row};
use crate::format_dialog::FormatDialog;
use crate::format_font::{ColorAt, ColorCard, FontPane, Hint};
use crate::interface_scale::rem_px;
use crate::scroll_thumb;
use crate::tab_colors::{Swatch, glyph_color, hex};

pub(super) type ClickCheck = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);

pub(super) struct CheckRow<'a> {
    pub id: &'static str,
    pub text: &'static str,
    pub check: Check,
    pub focus: &'a FocusHandle,
    pub click: ClickCheck,
}

const FONT_COLUMN: f32 = 240.0;
const STYLE_COLUMN: f32 = 136.0;
const SIZE_COLUMN: f32 = 88.0;
const EFFECTS_COLUMN: f32 = 264.0;
const PREVIEW_COLUMN: f32 = 232.0;
const FIELD_HEIGHT: f32 = 32.0;
const LABEL_HEIGHT: f32 = 20.0;
const ROW_HEIGHT: f32 = 28.0;
// Five rows and the border of the box.
const SHORT_LIST_HEIGHT: f32 = 142.0;
const STYLE_LIST_HEIGHT: f32 = 178.0;
const PREVIEW_HEIGHT: f32 = 124.0;
// Two lines of the hint in every language, so nothing moves when the language changes.
const SLOT_HEIGHT: f32 = 34.0;
const SCROLL_GUTTER: f32 = 8.0;
const THUMB_INSET: f32 = 2.0;
const PREVIEW_MAX_SIZE: f32 = 36.0;
const CHECK_BOX: f32 = 16.0;
const SWATCH_BOX: f32 = 16.0;
const CARD_WIDTH: f32 = 300.0;
const CARD_SWATCH: f32 = 20.0;
const CARD_GAP: f32 = 6.0;
const ICON_CONTRAST: f32 = 3.0;

fn paint(color: Rgb) -> Hsla {
    rgb(color.0).into()
}

fn label(text: &'static str, color: Hsla) -> Div {
    div()
        .h(rem_px(LABEL_HEIGHT))
        .flex_none()
        .text_sm()
        .text_color(color)
        .child(text)
}

impl Workspace {
    pub(super) fn render_font_tab(
        &self,
        dialog: &FormatDialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let pane = &dialog.font;
        let secondary = secondary_text(theme);
        let several_cells = dialog
            .areas
            .iter()
            .map(|area| area.cell_count())
            .sum::<u64>()
            > 1;
        let hint = pane.hint(self.system_fonts.is_empty_list(), several_cells);
        let fonts = v_flex()
            .w(rem_px(FONT_COLUMN))
            .flex_none()
            .gap_1()
            .child(label(t!("format.font.family"), secondary))
            .child(self.input_field(&pane.name, t!("format.font.family"), false, window, cx))
            .child(self.render_font_list(pane, window, cx));
        let styles = v_flex()
            .w(rem_px(STYLE_COLUMN))
            .flex_none()
            .gap_1()
            .child(label(t!("format.font.style"), secondary))
            .child(self.render_style_list(pane, window, cx));
        let sizes = v_flex()
            .w(rem_px(SIZE_COLUMN))
            .flex_none()
            .gap_1()
            .child(label(t!("format.font.size"), secondary))
            .child(self.input_field(
                &pane.size,
                t!("format.font.size"),
                pane.size_refused,
                window,
                cx,
            ))
            .child(self.render_size_list(pane, cx));
        let effects = v_flex()
            .w(rem_px(EFFECTS_COLUMN))
            .flex_none()
            .child(
                v_flex()
                    .gap_1()
                    .child(label(t!("format.font.effects"), secondary))
                    .child(
                        v_flex()
                            .child(self.render_check(
                                CheckRow {
                                    id: "format-underline",
                                    text: t!("format.font.underline"),
                                    check: pane.draft.underline_check(),
                                    focus: &pane.underline_focus,
                                    click: Workspace::click_underline,
                                },
                                window,
                                cx,
                            ))
                            .child(self.render_check(
                                CheckRow {
                                    id: "format-strikethrough",
                                    text: t!("format.font.strikethrough"),
                                    check: pane.draft.strike_check(),
                                    focus: &pane.strike_focus,
                                    click: Workspace::click_strikethrough,
                                },
                                window,
                                cx,
                            )),
                    ),
            )
            .child(
                v_flex()
                    .mt_3()
                    .gap_1()
                    .child(label(t!("format.font.color"), secondary))
                    .child(self.render_color_field(pane, window, cx)),
            );
        let preview = v_flex()
            .w(rem_px(PREVIEW_COLUMN))
            .flex_none()
            .gap_1()
            .child(label(t!("format.font.preview"), secondary))
            .child(self.render_preview(pane, cx));
        v_flex()
            .size_full()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(fonts)
                    .child(styles)
                    .child(sizes),
            )
            .child(h_flex().gap_3().items_start().child(effects).child(preview))
            .child(self.render_hint(hint, theme))
    }

    fn render_hint(&self, hint: Option<Hint>, theme: &Theme) -> impl IntoElement {
        let (text, warning) = match hint {
            Some(Hint::NotInstalled(name)) => (t!("format.font.not_installed", name = name), true),
            Some(Hint::NoFonts) => (t!("format.font.no_fonts").to_string(), true),
            Some(Hint::KeptUnderline(kind)) => (
                t!("format.font.underline_kept", kind = underline_kind(kind)),
                false,
            ),
            Some(Hint::Mixed) => (t!("format.font.mixed").to_string(), false),
            Some(Hint::OnlyChanges) => (t!("format.font.only_changes").to_string(), false),
            None => (String::new(), false),
        };
        let icon = readable(
            theme.warning,
            theme.background,
            theme.foreground,
            ICON_CONTRAST,
        );
        h_flex()
            .id("format-font-hint")
            .h(rem_px(SLOT_HEIGHT))
            .flex_none()
            .overflow_hidden()
            .items_start()
            .gap(rem_px(7.0))
            .text_xs()
            .line_height(rem_px(17.0))
            .text_color(secondary_text(theme))
            .children(warning.then(|| {
                Icon::new(IconName::TriangleAlert)
                    .size_3p5()
                    .flex_none()
                    .mt_0p5()
                    .text_color(icon)
            }))
            .child(div().flex_1().min_w_0().child(text))
    }

    // A text field whose border takes the ring colour on focus; a field the user got wrong carries an icon too.
    pub(super) fn input_field(
        &self,
        state: &Entity<InputState>,
        aria: &'static str,
        invalid: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let focused = state.focus_handle(cx).is_focused(window);
        let danger = readable(
            theme.danger,
            theme.background,
            theme.foreground,
            ICON_CONTRAST,
        );
        h_flex()
            .items_center()
            .gap_1()
            .h(rem_px(FIELD_HEIGHT))
            .flex_none()
            .px(rem_px(8.0))
            .rounded_md()
            .border_1()
            .border_color(if invalid {
                danger
            } else {
                theme.muted_foreground
            })
            .bg(theme.background)
            .when(focused && !invalid, |field| focus_field(field, theme, cx))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(state)
                        .px_0()
                        .appearance(false)
                        .bordered(false)
                        .focus_bordered(false)
                        .aria_label(aria),
                ),
            )
            .children(invalid.then(|| {
                Icon::new(IconName::TriangleAlert)
                    .size_3p5()
                    .flex_none()
                    .text_color(danger)
            }))
    }

    fn list_box(
        &self,
        id: &'static str,
        aria: &'static str,
        width: f32,
        height: f32,
        theme: &Theme,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::ListBox)
            .aria_label(aria)
            .relative()
            .w(rem_px(width))
            .h(rem_px(height))
            .flex_none()
            .border_1()
            .border_color(theme.muted_foreground)
            .rounded_md()
            .bg(theme.background)
            .overflow_hidden()
    }

    pub(super) fn list_row(
        &self,
        id: (&'static str, usize),
        text: String,
        current: bool,
        ring: bool,
        theme: &Theme,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::ListBoxOption)
            .aria_selected(current)
            .h(rem_px(ROW_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .text_sm()
            .cursor_pointer()
            .when(current, |row| {
                row.bg(theme.list_hover).font_weight(FontWeight::MEDIUM)
            })
            .when(ring, |row| row.shadow(inset_focus_ring(theme)))
            .hover(|row| row.bg(theme.list_hover))
            .child(
                div()
                    .w(rem_px(14.0))
                    .flex_none()
                    .children(current.then(|| Icon::new(IconName::Check).size_3p5())),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(text),
            )
    }

    fn render_font_list(
        &self,
        pane: &FontPane,
        _window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let list = self.list_box(
            "format-font-list",
            t!("format.font.list_fonts"),
            FONT_COLUMN,
            SHORT_LIST_HEIGHT,
            theme,
        );
        if self.system_fonts.is_empty_list() {
            return list.child(
                div()
                    .p_2()
                    .text_sm()
                    .text_color(secondary_text(theme))
                    .child(t!("format.font.no_fonts_list")),
            );
        }
        list.child(
            div().size_full().pr(rem_px(SCROLL_GUTTER)).child(
                uniform_list(
                    "format-font-rows",
                    self.system_fonts.names().len(),
                    cx.processor(|this, range: Range<usize>, _window, cx| {
                        this.render_font_rows(range, cx)
                    }),
                )
                .track_scroll(&pane.font_scroll)
                .size_full(),
            ),
        )
        .child(scroll_thumb::overlay_of_width(
            &pane.font_scroll,
            "format-font-scrollbar",
            theme.muted_foreground,
            SCROLL_GUTTER - 2.0 * THUMB_INSET,
        ))
    }

    fn render_font_rows(&self, range: Range<usize>, cx: &Context<Self>) -> Vec<Stateful<Div>> {
        let theme = cx.theme();
        let current = self
            .format_dialog
            .as_ref()
            .and_then(|dialog| dialog.font.font_row);
        let names = self.system_fonts.names();
        range
            .filter_map(|index| Some((index, names.get(index)?)))
            .map(|(index, name)| {
                self.list_row(
                    ("format-font-row", index),
                    name.clone(),
                    current == Some(index),
                    false,
                    theme,
                )
                .on_click(cx.listener(move |this, _, window, cx| this.pick_font(index, window, cx)))
            })
            .collect()
    }

    fn render_style_list(
        &self,
        pane: &FontPane,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let focused = keyboard_focus(&pane.style_focus, window, cx);
        let shown = pane.draft.style();
        self.list_box(
            "format-style-list",
            t!("format.font.list_styles"),
            STYLE_COLUMN,
            STYLE_LIST_HEIGHT,
            theme,
        )
        .key_context("FormatStyleList")
        .track_focus(&pane.style_focus)
        .children(FontStyle::ALL.map(|style| {
            let current = shown == Some(style);
            self.list_row(
                ("format-style-row", style as usize),
                style.label().to_string(),
                current,
                focused && current,
                theme,
            )
            .on_click(cx.listener(move |this, _, window, cx| this.pick_style(style, window, cx)))
        }))
    }

    fn render_size_list(&self, pane: &FontPane, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        self.list_box(
            "format-size-list",
            t!("format.font.list_sizes"),
            SIZE_COLUMN,
            SHORT_LIST_HEIGHT,
            theme,
        )
        .child(
            div().size_full().pr(rem_px(SCROLL_GUTTER)).child(
                uniform_list(
                    "format-size-rows",
                    STANDARD_SIZES.len(),
                    cx.processor(|this, range: Range<usize>, _window, cx| {
                        this.render_size_rows(range, cx)
                    }),
                )
                .track_scroll(&pane.size_scroll)
                .size_full(),
            ),
        )
        .child(scroll_thumb::overlay_of_width(
            &pane.size_scroll,
            "format-size-scrollbar",
            theme.muted_foreground,
            SCROLL_GUTTER - 2.0 * THUMB_INSET,
        ))
    }

    fn render_size_rows(&self, range: Range<usize>, cx: &Context<Self>) -> Vec<Stateful<Div>> {
        let theme = cx.theme();
        let current = self.format_dialog.as_ref().and_then(|dialog| {
            parse_size(&dialog.font.size.read(cx).value()).and_then(standard_row)
        });
        range
            .filter_map(|index| Some((index, *STANDARD_SIZES.get(index)?)))
            .map(|(index, points)| {
                self.list_row(
                    ("format-size-row", index),
                    points.to_string(),
                    current == Some(index),
                    false,
                    theme,
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.pick_size(points, window, cx)),
                )
            })
            .collect()
    }

    pub(super) fn render_check(
        &self,
        row: CheckRow,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let CheckRow {
            id,
            text,
            check,
            focus,
            click,
        } = row;
        let theme = cx.theme();
        let focused = keyboard_focus(focus, window, cx);
        let toggled = match check {
            Check::Unchecked => Toggled::False,
            Check::Checked => Toggled::True,
            Check::Mixed => Toggled::Mixed,
        };
        let mark = match check {
            Check::Unchecked => None,
            Check::Checked => Some(IconName::Check),
            Check::Mixed => Some(IconName::Minus),
        };
        div()
            .id(id)
            .key_context("FormatCheck")
            .track_focus(focus)
            .role(Role::CheckBox)
            .aria_label(text)
            .aria_toggled(toggled)
            .self_start()
            .h(rem_px(ROW_HEIGHT))
            .flex()
            .items_center()
            .gap_2()
            .pr_2()
            .rounded_sm()
            .cursor_pointer()
            .when(focused, |row| row.shadow(focus_ring(theme)))
            .on_click(cx.listener(move |this, _, window, cx| click(this, window, cx)))
            .child(
                div()
                    .size(rem_px(CHECK_BOX))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .border_1()
                    .border_color(if mark.is_some() {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .when(mark.is_some(), |boxed| boxed.bg(theme.primary))
                    .children(mark.map(|name| {
                        Icon::new(name)
                            .size_3()
                            .text_color(theme.primary_foreground)
                    })),
            )
            .child(div().text_sm().child(text))
    }

    fn render_color_field(
        &self,
        pane: &FontPane,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let shown = pane.draft.color();
        let name = match shown {
            None => String::new(),
            Some(None) => t!("format.font.automatic").to_string(),
            Some(Some(color)) => Swatch::of(color).map_or_else(
                || t!("format.font.color_custom", hex = hex(color)),
                Swatch::name,
            ),
        };
        let focused = keyboard_focus(&pane.color_focus, window, cx);
        let mixed = shown.is_none();
        let fill = match shown {
            Some(Some(color)) => Some(paint(color)),
            Some(None) => Some(theme.foreground),
            None => None,
        };
        let aria = format!("{}: {}", t!("format.font.color"), name);
        let field = h_flex()
            .id("format-color")
            .key_context("FormatColorButton")
            .track_focus(&pane.color_focus)
            .role(Role::Button)
            .aria_label(aria)
            .aria_expanded(pane.color.is_some())
            .h(rem_px(FIELD_HEIGHT))
            .flex_none()
            .px(rem_px(8.0))
            .gap_2()
            .items_center()
            .rounded_md()
            .border_1()
            .border_color(theme.muted_foreground)
            .bg(theme.background)
            .cursor_pointer()
            .when(focused, |field| field.shadow(focus_ring(theme)))
            .on_click(cx.listener(|this, _, window, cx| this.open_font_color(window, cx)))
            .child(
                div()
                    .size(rem_px(SWATCH_BOX))
                    .flex_none()
                    .rounded_sm()
                    .border_1()
                    .border_color(theme.foreground)
                    .when(mixed, |swatch| swatch.border_dashed())
                    .when_some(fill, |swatch, color| swatch.bg(color)),
            )
            .child(div().flex_1().min_w_0().text_sm().child(name))
            .child(
                Icon::new(IconName::ChevronDown)
                    .size_3p5()
                    .text_color(theme.muted_foreground),
            );
        div().relative().child(field).children(
            pane.color
                .as_ref()
                .map(|card| self.render_color_card(card, pane, window, cx)),
        )
    }

    fn render_color_card(
        &self,
        card: &ColorCard,
        pane: &FontPane,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let at = card.at;
        let ring = keyboard_focus(&card.focus, window, cx);
        let secondary = secondary_text(theme);
        let shown = pane.draft.color();
        let marked = shown.and_then(|color| color.and_then(Swatch::of));
        let swatch = |swatch: Swatch| {
            let color = swatch.rgb();
            let is_marked = marked == Some(swatch);
            div()
                .id(("format-color-swatch", swatch.index()))
                .role(Role::Button)
                .aria_label(swatch.name())
                .size(rem_px(CARD_SWATCH))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .bg(paint(color))
                .border_1()
                .border_color(theme.muted_foreground)
                .cursor_pointer()
                .when(is_marked, |el| el.border_2().border_color(theme.foreground))
                .when(ring && at == ColorAt::Swatch(swatch), |el| {
                    el.shadow(focus_ring(theme))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_font_color(Some(color), window, cx)
                }))
                .children(is_marked.then(|| {
                    div()
                        .text_xs()
                        .text_color(paint(glyph_color(color)))
                        .child("✓")
                }))
        };
        let row = |cells: Vec<Swatch>| {
            h_flex()
                .gap(rem_px(CARD_GAP))
                .flex_none()
                .children(cells.into_iter().map(swatch).collect::<Vec<_>>())
        };
        let theme_rows = (0..crate::tab_colors::THEME_ROWS).map(|theme_row| {
            row((0..crate::tab_colors::COLUMNS)
                .map(|col| Swatch::Theme {
                    row: theme_row,
                    col,
                })
                .collect())
        });
        let standard = row((0..crate::tab_colors::COLUMNS)
            .map(|col| Swatch::Standard { col })
            .collect());
        let automatic_marked = shown == Some(None);
        let automatic = h_flex()
            .id("format-color-automatic")
            .role(Role::Button)
            .h(rem_px(ROW_HEIGHT))
            .flex_none()
            .px_2()
            .gap_2()
            .items_center()
            .rounded_md()
            .border_1()
            .border_color(theme.muted_foreground)
            .cursor_pointer()
            .when(ring && at == ColorAt::Automatic, |el| {
                el.shadow(focus_ring(theme))
            })
            .on_click(cx.listener(|this, _, window, cx| this.pick_font_color(None, window, cx)))
            .child(
                div()
                    .size(rem_px(SWATCH_BOX))
                    .flex_none()
                    .rounded_sm()
                    .border_1()
                    .border_color(theme.foreground)
                    .bg(theme.foreground),
            )
            .child(div().flex_1().text_sm().child(t!("format.font.automatic")))
            .children(automatic_marked.then(|| Icon::new(IconName::Check).size_3p5()));
        v_flex()
            .id("format-color-card")
            .key_context("FormatColorCard")
            .track_focus(&card.focus)
            .role(Role::Dialog)
            .aria_label(t!("format.font.color"))
            .absolute()
            .bottom(relative(1.0))
            .left_0()
            .w(rem_px(CARD_WIDTH))
            .p_3()
            .gap_2()
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_font_color(window, cx)))
            .child(automatic)
            .child(
                div()
                    .text_xs()
                    .text_color(secondary)
                    .child(t!("format.font.color_theme")),
            )
            .child(
                v_flex()
                    .gap(rem_px(CARD_GAP))
                    .children(theme_rows.collect::<Vec<_>>()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(secondary)
                    .child(t!("format.font.color_standard")),
            )
            .child(standard)
            .child(
                div()
                    .text_xs()
                    .text_color(secondary)
                    .child(t!("format.font.color_hint")),
            )
    }

    fn render_preview(&self, pane: &FontPane, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let name = pane.name.read(cx).value().trim().to_string();
        let frame = div()
            .id("format-font-preview")
            .role(Role::Image)
            .aria_label(t!("format.font.preview"))
            .h(rem_px(PREVIEW_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .px_2()
            .rounded_md()
            .border_1()
            .border_color(theme.muted_foreground)
            .bg(theme.background);
        if name.is_empty() {
            return frame;
        }
        let draft = &pane.draft;
        let color = draft.color().flatten().map_or(theme.foreground, paint);
        let points = (pane.preview_size.points() as f32).min(PREVIEW_MAX_SIZE);
        frame.child(
            div()
                .whitespace_nowrap()
                .font_family(SharedString::from(name))
                .text_size(px(points))
                .text_color(color)
                .when(draft.bold(), |text| text.font_weight(FontWeight::BOLD))
                .when(draft.italic(), |text| text.italic())
                .when(
                    draft
                        .underline()
                        .is_some_and(|kind| kind != Underline::None),
                    |text| text.underline(),
                )
                .when(draft.strike_check() == Check::Checked, |text| {
                    text.line_through()
                })
                .child(t!("format.font.preview_text")),
        )
    }
}

fn underline_kind(kind: Underline) -> &'static str {
    match kind {
        Underline::Double => t!("format.font.kind.double"),
        Underline::SingleAccounting => t!("format.font.kind.single_accounting"),
        Underline::DoubleAccounting => t!("format.font.kind.double_accounting"),
        Underline::None | Underline::Single => "",
    }
}

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::input::{MoveDown, MovePageDown, MovePageUp, MoveUp};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{ButtonLook, dialog_button};
use crate::actions::{
    ApplyFormatColor, ApplyNumberFormat, CloseFormatColor, CloseFormatDialog, FocusNextControl,
    FocusPreviousControl, FormatListDown, FormatListEnd, FormatListHome, FormatListLeft,
    FormatListPageDown, FormatListPageUp, FormatListRight, FormatListUp, NextFormatTab,
    OpenFormatColor, PreviousFormatTab, ToggleFormatCheck,
};
use crate::contrast::readable;
use crate::focus_ring::{focus_ring, keyboard_focus};
use crate::format_dialog::{self, FormatDialog, FormatTab};
use crate::format_font::Move;
use crate::interface_scale::rem_px;

const DIALOG_TOP: f32 = 96.0;
const DIALOG_WIDTH: f32 = 560.0;
// Both tabs share it, so switching never moves the buttons.
const BODY_HEIGHT: f32 = 408.0;
const TABS_HEIGHT: f32 = 36.0;
const TEXT_CONTRAST: f32 = 4.5;

pub(super) fn secondary_text(theme: &gpui_kit::component::Theme) -> Hsla {
    readable(
        theme.muted_foreground,
        theme.background,
        theme.foreground,
        TEXT_CONTRAST,
    )
}

impl Workspace {
    fn render_format_tabs(
        &self,
        dialog: &FormatDialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let secondary = secondary_text(theme);
        h_flex()
            .id("format-tabs")
            .key_context("FormatTabStrip")
            .role(Role::TabList)
            .aria_label(t!("format.tabs"))
            .h(rem_px(TABS_HEIGHT))
            .flex_none()
            .gap_1()
            .border_b_1()
            .border_color(theme.border)
            .children(FormatTab::ALL.map(|tab| {
                let selected = dialog.tab == tab;
                let handle = dialog.tab_focus(tab).clone().tab_stop(selected);
                let focused = keyboard_focus(&handle, window, cx);
                div()
                    .id(("format-tab", tab as usize))
                    .track_focus(&handle)
                    .role(Role::Tab)
                    .aria_label(tab.label())
                    .aria_selected(selected)
                    .h_full()
                    .px_4()
                    .flex()
                    .items_center()
                    .text_sm()
                    .rounded_t_md()
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(if selected {
                        theme.primary
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .text_color(if selected {
                        theme.foreground
                    } else {
                        secondary
                    })
                    .when(selected, |el| el.font_weight(FontWeight::MEDIUM))
                    .when(focused, |el| el.shadow(focus_ring(theme)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_format_tab(tab, true, window, cx)
                    }))
                    .child(tab.label())
            }))
    }

    pub(super) fn render_format_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let dialog = self.format_dialog.as_ref()?;
        let theme = cx.theme();
        let (title, body) = match dialog.tab {
            FormatTab::Number => {
                let code = dialog.code.read(cx).value().to_string();
                let preview =
                    zenkai_engine::format_preview(dialog.sample, &code, dialog.date_system)
                        .unwrap_or_else(|_| t!("format.invalid_preview").to_string());
                let input = dialog.code.clone();
                let on_category = move |code: &'static str, window: &mut Window, cx: &mut App| {
                    input.update(cx, |state, cx| state.set_value(code, window, cx));
                };
                let category = format_dialog::current_category(dialog, cx).label();
                (
                    t!("format.title", category = category),
                    format_dialog::number_body(dialog, preview, on_category, cx).into_any_element(),
                )
            }
            FormatTab::Font => (
                t!("format.title.font").to_string(),
                self.render_font_tab(dialog, window, cx).into_any_element(),
            ),
            FormatTab::Alignment => (
                t!("format.title.alignment").to_string(),
                self.render_alignment_tab(dialog, window, cx)
                    .into_any_element(),
            ),
        };
        let buttons = h_flex()
            .gap_2()
            .justify_end()
            .mt(rem_px(2.0))
            .py(rem_px(4.0))
            .pr(rem_px(5.0))
            .child(div().key_context("FormatButton").child(dialog_button(
                ("format-cancel", "format-cancel-button"),
                t!("button.cancel"),
                &dialog.cancel_focus,
                ButtonLook::Standard,
                (window, theme, cx),
                || Box::new(CloseFormatDialog),
            )))
            .child(div().key_context("FormatButton").child(dialog_button(
                ("format-ok", "format-ok-button"),
                t!("button.ok"),
                &dialog.ok_focus,
                ButtonLook::Primary,
                (window, theme, cx),
                || Box::new(ApplyNumberFormat),
            )));
        let panel =
            v_flex()
                .id("format-dialog")
                .key_context("FormatDialog")
                .track_focus(&dialog.focus)
                .role(Role::Dialog)
                .aria_label(SharedString::from(title.clone()))
                // Clicks on the dialog must not reach the grid underneath.
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                    this.cycle_format_focus(true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                    this.cycle_format_focus(false, window, cx)
                }))
                .on_action(cx.listener(|this, _: &NextFormatTab, window, cx| {
                    this.step_format_tab(true, window, cx)
                }))
                .on_action(cx.listener(|this, _: &PreviousFormatTab, window, cx| {
                    this.step_format_tab(false, window, cx)
                }))
                .on_action(cx.listener(|this, _: &ToggleFormatCheck, window, cx| {
                    this.toggle_format_check(window, cx)
                }))
                .on_action(cx.listener(|this, _: &OpenFormatColor, window, cx| {
                    this.open_font_color(window, cx)
                }))
                .on_action(cx.listener(|this, _: &ApplyFormatColor, window, cx| {
                    this.apply_font_color(window, cx)
                }))
                .on_action(cx.listener(|this, _: &CloseFormatColor, window, cx| {
                    this.close_font_color(window, cx)
                }))
                .on_action(cx.listener(|this, _: &FormatListUp, window, cx| {
                    this.move_format_list(Move::Up, window, cx)
                }))
                .on_action(cx.listener(|this, _: &FormatListDown, window, cx| {
                    this.move_format_list(Move::Down, window, cx)
                }))
                .on_action(cx.listener(|this, _: &FormatListPageUp, window, cx| {
                    this.move_format_list(Move::PageUp, window, cx)
                }))
                .on_action(cx.listener(|this, _: &FormatListPageDown, window, cx| {
                    this.move_format_list(Move::PageDown, window, cx)
                }))
                .on_action(cx.listener(|this, _: &FormatListHome, window, cx| {
                    this.move_format_list(Move::Home, window, cx)
                }))
                .on_action(cx.listener(|this, _: &FormatListEnd, window, cx| {
                    this.move_format_list(Move::End, window, cx)
                }))
                .on_action(cx.listener(|this, _: &FormatListLeft, window, cx| {
                    this.move_format_list(Move::Left, window, cx)
                }))
                .on_action(cx.listener(|this, _: &FormatListRight, window, cx| {
                    this.move_format_list(Move::Right, window, cx)
                }))
                // The font and size fields are inputs, which keep Up and Down for themselves; here
                // those keys drive the list under the field instead.
                .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                    this.drive_list_from_field(Move::Up, window, cx)
                }))
                .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                    this.drive_list_from_field(Move::Down, window, cx)
                }))
                .capture_action(cx.listener(|this, _: &MovePageUp, window, cx| {
                    this.drive_list_from_field(Move::PageUp, window, cx)
                }))
                .capture_action(cx.listener(|this, _: &MovePageDown, window, cx| {
                    this.drive_list_from_field(Move::PageDown, window, cx)
                }))
                .w(rem_px(DIALOG_WIDTH))
                .p_4()
                .gap_3()
                .bg(theme.background)
                .text_color(theme.foreground)
                .border_1()
                .border_color(theme.border)
                .rounded_lg()
                .shadow_lg()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(self.render_format_tabs(dialog, window, cx))
                .child(
                    div()
                        .relative()
                        .h(rem_px(BODY_HEIGHT))
                        .flex_none()
                        .child(body),
                )
                .child(buttons);
        Some(
            div()
                .absolute()
                .top(rem_px(DIALOG_TOP))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(panel),
        )
    }

    fn drive_list_from_field(&mut self, key: Move, window: &mut Window, cx: &mut Context<Self>) {
        if self.font_field_focused(window, cx) {
            self.move_format_list(key, window, cx);
            cx.stop_propagation();
            return;
        }
        let degrees_focused = self.format_dialog.as_ref().is_some_and(|dialog| {
            dialog.tab == FormatTab::Alignment
                && dialog.align.degrees.focus_handle(cx).is_focused(window)
        });
        if degrees_focused {
            self.step_dialog_degrees(key, window, cx);
            cx.stop_propagation();
        }
    }
}

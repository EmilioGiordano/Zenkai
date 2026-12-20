use gpui_kit::base::h_flex;
use gpui_kit::component::input::{MoveDown, MovePageDown, MovePageUp, MoveUp};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{ButtonLook, dialog_button};
use super::dialog_controls::dialog_panel;
use super::text_columns_widgets::footer;
use crate::actions::{
    ApplyFormatColor, ApplyNumberFormat, CloseFormatColor, CloseFormatDialog, FocusNextControl,
    FocusPreviousControl, FormatListDown, FormatListEnd, FormatListHome, FormatListLeft,
    FormatListPageDown, FormatListPageUp, FormatListRight, FormatListUp, NextFormatTab,
    OpenFormatColor, PreviousFormatTab, ToggleFormatCheck,
};
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::format_dialog::{self, FormatDialog, FormatTab};
use crate::format_font::Move;
use crate::interface_scale::rem_px;

const DIALOG_TOP: f32 = 96.0;
const DIALOG_WIDTH: f32 = 560.0;
// Both tabs share it, so switching never moves the buttons.
const BODY_HEIGHT: f32 = 408.0;
const TABS_HEIGHT: f32 = 36.0;

impl Workspace {
    fn render_format_tabs(
        &self,
        dialog: &FormatDialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let wash = calm.row_wash;
        let underline = if calm.high_contrast {
            calm.primary_bg
        } else {
            calm.ink
        };
        h_flex()
            .id("format-tabs")
            .key_context("FormatTabStrip")
            .role(Role::TabList)
            .aria_label(t!("format.tabs"))
            .h(rem_px(TABS_HEIGHT))
            .flex_none()
            .gap_1()
            .border_b_1()
            .border_color(calm.hairline)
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
                    .bg(calm.dialog_bg)
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(if selected {
                        underline
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .text_color(if selected { calm.ink } else { calm.muted_text })
                    .when(selected, |el| el.font_weight(FontWeight::MEDIUM))
                    .when(!selected, |el| el.hover(move |style| style.bg(wash)))
                    .when(focused, |el| el.shadow(calm.flush_focus()))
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
        let calm = Calm::of(cx);
        let (title, body) = match dialog.tab {
            FormatTab::Number => {
                let code = dialog.code.read(cx).value().to_string();
                let preview = zenkai_engine::format_preview(
                    dialog.sample,
                    &code,
                    dialog.date_system,
                    zenkai_i18n::active().language(),
                )
                .unwrap_or_else(|_| t!("format.invalid_preview").to_string());
                let input = dialog.code.clone();
                let on_category = move |code: &'static str, window: &mut Window, cx: &mut App| {
                    input.update(cx, |state, cx| state.set_value(code, window, cx));
                };
                let category = format_dialog::current_category(dialog, cx).label();
                (
                    t!("format.title", category = category),
                    format_dialog::number_body(dialog, preview, on_category, window, cx)
                        .into_any_element(),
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
        let buttons = footer(&calm)
            .justify_end()
            .child(div().key_context("FormatButton").child(dialog_button(
                "format-cancel",
                t!("button.cancel"),
                &dialog.cancel_focus,
                ButtonLook::Standard,
                (window, cx),
                || Box::new(CloseFormatDialog),
            )))
            .child(div().key_context("FormatButton").child(dialog_button(
                "format-ok",
                t!("button.ok"),
                &dialog.ok_focus,
                ButtonLook::Primary,
                (window, cx),
                || Box::new(ApplyNumberFormat),
            )));
        let panel =
            dialog_panel(&calm, DIALOG_WIDTH)
                .id("format-dialog")
                .key_context("FormatDialog")
                .track_focus(&dialog.focus)
                .role(Role::Dialog)
                .aria_label(SharedString::from(title.clone()))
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
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(calm.ink)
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

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::Operation;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{ButtonLook, dialog_button};
use super::dialog_controls::{
    OPTION_GAP, announce_disabled, check_box, dialog_panel, group_box, option_row, radio_circle,
    toggled, unavailable_option_row,
};
use super::paste_special_dialog::PasteSpecialDialog;
use super::text_columns_widgets::{columns, legend};
use crate::actions::{
    ApplyPasteSpecial, ClosePasteSpecial, FocusNextControl, FocusPreviousControl,
};
use crate::calm::Calm;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::internal_clip::special::Content;
use crate::paste_special::State;

const DIALOG_WIDTH: f32 = 440.0;
const DIALOG_TOP: f32 = 96.0;
const ROW_HEIGHT: f32 = 28.0;
const ROW_GAP: f32 = 12.0;
const TEXT_LINE_HEIGHT: f32 = 20.0;

fn label_of(content: Content) -> &'static str {
    match content {
        Content::All => t!("paste_special.all"),
        Content::Formulas => t!("paste_special.formulas"),
        Content::Values => t!("paste_special.values"),
        Content::Formats => t!("paste_special.formats"),
    }
}

fn operation_label(operation: Operation) -> &'static str {
    match operation {
        Operation::None => t!("paste_special.op_none"),
        Operation::Add => t!("paste_special.op_add"),
        Operation::Subtract => t!("paste_special.op_subtract"),
        Operation::Multiply => t!("paste_special.op_multiply"),
        Operation::Divide => t!("paste_special.op_divide"),
    }
}

struct Check {
    id: &'static str,
    context: &'static str,
    label: &'static str,
    checked: bool,
}

impl Workspace {
    fn paste_special_operation_option(
        &self,
        dialog: &PasteSpecialDialog,
        operation: Operation,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let offered = dialog.state.offers_operations();
        let calm = if offered {
            Calm::of(cx)
        } else {
            Calm::of(cx).unavailable_tone()
        };
        let label = operation_label(operation);
        let selected = dialog.state.choice().operation == operation;
        let ring = selected && offered && keyboard_focus(&dialog.operation_focus, window, cx);
        let row = h_flex()
            .id(("paste-special-operation-option", operation as usize))
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_toggled(toggled(selected))
            .self_start()
            .h(rem_px(ROW_HEIGHT))
            .gap(rem_px(ROW_GAP))
            .text_sm()
            .text_color(calm.ink);
        let row = if offered {
            option_row(row, ring, &calm).on_click(cx.listener(move |this, _, window, cx| {
                this.pick_paste_special_operation(operation, window, cx)
            }))
        } else {
            unavailable_option_row(row)
        };
        row.child(radio_circle(selected, ring, &calm)).child(label)
    }

    fn paste_special_option(
        &self,
        dialog: &PasteSpecialDialog,
        content: Content,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let offered = dialog.state.offers(content);
        let calm = if offered {
            Calm::of(cx)
        } else {
            Calm::of(cx).unavailable_tone()
        };
        let label = label_of(content);
        let selected = dialog.state.choice().content == content;
        let ring = selected && keyboard_focus(&dialog.group_focus, window, cx);
        let row = h_flex()
            .id(("paste-special-option", content as usize))
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_toggled(toggled(selected))
            .self_start()
            .h(rem_px(ROW_HEIGHT))
            .gap(rem_px(ROW_GAP))
            .text_sm()
            .text_color(calm.ink);
        let row =
            if offered {
                option_row(row, ring, &calm).on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_paste_special(content, window, cx)
                }))
            } else {
                calm.unavailable(unavailable_option_row(row))
                    .aria_description(t!("paste_special.cut_only_all"))
            };
        row.child(radio_circle(selected, ring, &calm)).child(label)
    }

    // Cut leaves the two checks on screen and dimmed, with no click.
    fn paste_special_check(
        &self,
        check: Check,
        focus: &FocusHandle,
        cut: bool,
        (window, cx): (&Window, &Context<Self>),
        click: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) -> Stateful<Div> {
        let calm = if cut {
            Calm::of(cx).unavailable_tone()
        } else {
            Calm::of(cx)
        };
        let ring = keyboard_focus(focus, window, cx);
        let row = div()
            .id(check.id)
            .key_context(check.context)
            .track_focus(focus)
            .role(Role::CheckBox)
            .aria_label(check.label)
            .aria_toggled(toggled(check.checked))
            .self_start()
            .h(rem_px(ROW_HEIGHT))
            .flex()
            .items_center()
            .gap(rem_px(OPTION_GAP))
            .text_sm()
            .text_color(calm.ink);
        let row = if cut {
            calm.unavailable(unavailable_option_row(row))
        } else {
            option_row(row, ring, &calm)
                .on_click(cx.listener(move |this, _, window, cx| click(this, window, cx)))
        };
        row.child(check_box(check.checked, ring, &calm))
            .child(check.label)
    }

    pub(super) fn render_paste_special(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let dialog = self.paste_special.as_ref()?;
        let calm = Calm::of(cx);
        let cut = dialog.state.is_cut();
        let operations_offered = dialog.state.offers_operations();
        let options = v_flex()
            .id("paste-special-options")
            .key_context("PasteSpecialGroup")
            .track_focus(&dialog.group_focus)
            .role(Role::RadioGroup)
            .aria_label(t!("paste_special.paste"))
            .children(
                State::contents()
                    .into_iter()
                    .map(|content| self.paste_special_option(dialog, content, window, cx)),
            );
        let operation_focus = dialog.operation_focus.clone().tab_stop(operations_offered);
        let operations = v_flex()
            .id("paste-special-operations")
            .key_context("PasteSpecialOperation")
            .track_focus(&operation_focus)
            .role(Role::RadioGroup)
            .aria_label(t!("paste_special.operation"))
            .when(!operations_offered, |group| {
                calm.unavailable(announce_disabled(group))
                    .aria_description(if cut {
                        t!("paste_special.cut_only_all")
                    } else {
                        t!("paste_special.operation_unavailable_formats")
                    })
            })
            .children(State::operations().into_iter().map(|operation| {
                self.paste_special_operation_option(dialog, operation, window, cx)
            }));
        let section = |calm: &Calm, title: &'static str, options: Stateful<Div>| {
            group_box(calm)
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(legend(title, calm))
                .child(options)
        };
        let operations_calm = if operations_offered {
            calm
        } else {
            calm.unavailable_tone()
        };
        let groups = columns(
            &calm,
            section(&calm, t!("paste_special.paste"), options),
            section(&operations_calm, t!("paste_special.operation"), operations),
        );
        let checks = h_flex()
            .gap_4()
            .child(self.paste_special_check(
                Check {
                    id: "paste-special-skip-blanks",
                    context: "PasteSpecialSkipBlanks",
                    label: t!("paste_special.skip_blanks"),
                    checked: dialog.state.skips_blanks(),
                },
                &dialog.skip_focus,
                cut,
                (window, cx),
                Self::click_paste_special_skip_blanks,
            ))
            .child(self.paste_special_check(
                Check {
                    id: "paste-special-transpose",
                    context: "PasteSpecialTranspose",
                    label: t!("paste_special.transpose"),
                    checked: dialog.state.is_transposed(),
                },
                &dialog.transpose_focus,
                cut,
                (window, cx),
                Self::click_paste_special_transpose,
            ));
        let reason = if cut {
            Some(t!("paste_special.cut_only_all"))
        } else if !operations_offered {
            Some(t!("paste_special.operation_unavailable_formats"))
        } else {
            None
        };
        let footer = h_flex()
            .gap_2()
            .justify_end()
            .mt(rem_px(2.0))
            .py(rem_px(4.0))
            .pr(rem_px(5.0))
            .child(dialog_button(
                "paste-special-cancel",
                t!("button.cancel"),
                &dialog.cancel_focus,
                ButtonLook::Standard,
                (window, cx),
                || Box::new(ClosePasteSpecial),
            ))
            .child(dialog_button(
                "paste-special-ok",
                t!("button.ok"),
                &dialog.ok_focus,
                ButtonLook::Primary,
                (window, cx),
                || Box::new(ApplyPasteSpecial),
            ));
        let panel = dialog_panel(&calm, DIALOG_WIDTH)
            .id("paste-special-dialog")
            .key_context("PasteSpecialDialog")
            .track_focus(&dialog.focus)
            .role(Role::Dialog)
            .aria_label(t!("paste_special.title"))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_paste_special_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_paste_special_focus(false, window, cx)
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.press_paste_special_letter(event, window, cx)
            }))
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(calm.ink)
                    .child(t!("paste_special.title")),
            )
            .children(reason.map(|reason| {
                div()
                    .text_sm()
                    .line_height(rem_px(TEXT_LINE_HEIGHT))
                    .text_color(calm.muted_text)
                    .child(reason)
            }))
            .child(groups)
            .child(checks)
            .child(footer);
        // The scrim keeps clicks and the wheel from reaching the sheet behind the dialog.
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .absolute()
                        .top(rem_px(DIALOG_TOP))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(panel),
                ),
        )
    }
}

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, FocusableExt, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::Engine;
use zenkai_i18n::t;
use zenkai_types::{LineAxis, Range, SheetId};

use super::areas::{Budget, in_areas_step};
use super::dialog_button::{ButtonLook, dialog_button};
use super::dialog_controls::SECTION_GAP;
use super::{Severity, Workspace};
use crate::actions::{ApplyLineSize, CloseLineSizeDialog, FocusNextControl, FocusPreviousControl};
use crate::autofit;
use crate::calm::{Calm, FieldMode, field_surface};
use crate::contrast::readable;
use crate::dialog_focus;
use crate::interface_scale::rem_px;
use crate::line_size::{LineRuns, Lines, Outcome, Prefill, Refusal, Separator, Slot, outcome};
use crate::line_size_apply;
use crate::line_size_text;

const DIALOG_WIDTH: f32 = 380.0;
const FIELD_HEIGHT: f32 = 30.0;
const SLOT_HEIGHT: f32 = 36.0;
const SLOT_LINE_HEIGHT: f32 = 17.0;
// The field, Cancel and OK.
const TAB_STOPS: usize = 3;
// WCAG AA for the error text, and for its icon as a graphic.
const ERROR_TEXT_CONTRAST: f32 = 4.5;
const ERROR_ICON_CONTRAST: f32 = 3.0;

pub(super) struct SizeDialog {
    lines: LineRuns,
    sheet: SheetId,
    generation: u64,
    input: Entity<InputState>,
    prefill: Prefill,
    prefill_text: String,
    separator: Separator,
    refused: Option<Refusal>,
    focus: FocusHandle,
    cancel_focus: FocusHandle,
    ok_focus: FocusHandle,
    _typing: Subscription,
}

impl Workspace {
    // Excel's Row Height and Column Width: one size for every row or column the selected
    // areas touch.
    pub(super) fn open_size_dialog(
        &mut self,
        axis: LineAxis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self
            .size_dialog
            .as_ref()
            .map(|dialog| (dialog.lines.axis(), dialog.input.clone()));
        match open {
            // The command again: back to the field, as the text selected in it.
            Some((open_axis, input)) if open_axis == axis => {
                input.update(cx, |state, cx| {
                    state.focus(window, cx);
                    state.select_all(window, cx);
                });
                return;
            }
            Some(_) => self.close_size_dialog(window, cx),
            None => {}
        }
        if self.format_dialog.is_some()
            || self.paste_special.is_some()
            || self.condfmt_sheet_locked()
            || self.fill_series_is_open()
            || self.user_is_editing(cx)
        {
            return;
        }
        let Some(lines) = LineRuns::of(axis, &self.selected_areas(cx)) else {
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        let (sheet, generation) = (document.sheet, document.generation());
        let sizes = document.workbook().map(|workbook| workbook.sizes(sheet));
        let Some(sizes) = sizes else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let separator = Separator::of(zenkai_i18n::active().language());
        let prefill = Prefill::of(&lines, &sizes);
        let prefill_text = prefill.text(axis, separator);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(prefill_text.clone()));
        let typing = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.apply_size_dialog(window, cx),
            InputEvent::Change => {
                if let Some(dialog) = this.size_dialog.as_mut() {
                    dialog.refused = None;
                }
                cx.notify();
            }
            _ => {}
        });
        input.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        self.size_dialog = Some(SizeDialog {
            lines,
            sheet,
            generation,
            input,
            prefill,
            prefill_text,
            separator,
            refused: None,
            focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            _typing: typing,
        });
        cx.notify();
    }

    pub(super) fn apply_size_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.size_dialog.as_ref() else {
            return;
        };
        let text = dialog.input.read(cx).value().to_string();
        let (lines, sheet, generation) = (dialog.lines.clone(), dialog.sheet, dialog.generation);
        match outcome(&lines, &text, dialog.separator) {
            Outcome::Refuse(refusal) => self.refuse_size(refusal, window, cx),
            Outcome::Close => self.close_size_dialog(window, cx),
            Outcome::Apply(size) => {
                // Applied where it was opened, never to another sheet or document.
                let unchanged = self.documents.active().is_some_and(|document| {
                    document.sheet == sheet && document.generation() == generation
                });
                self.close_size_dialog(window, cx);
                if !unchanged {
                    self.notify(
                        Severity::Warning,
                        line_size_text::stale_notice(lines.axis()),
                        cx,
                    );
                    return;
                }
                self.edit_on(sheet, window, cx, move |workbook, sheet| {
                    line_size_apply::apply_runs(workbook, sheet, &lines, size)
                });
            }
        }
    }

    fn refuse_size(&mut self, refusal: Refusal, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.size_dialog.as_mut() else {
            return;
        };
        dialog.refused = Some(refusal);
        dialog.input.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        cx.notify();
    }

    pub(super) fn close_size_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.size_dialog.take().is_none() {
            return;
        }
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn cycle_size_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.size_dialog.as_ref() else {
            return;
        };
        dialog_focus::cycle(&dialog.focus, TAB_STOPS, forward, window, cx);
    }

    pub(super) fn auto_fit_selection(
        &mut self,
        axis: LineAxis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let areas = self.selected_areas(cx);
        self.auto_fit(axis, &areas, window, cx);
    }

    // Each row or column the areas touch to its own content, in one undo step.
    pub(super) fn auto_fit(
        &mut self,
        axis: LineAxis,
        areas: &[Range],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        let lines = Lines::union_of(axis, areas);
        self.edit_on(sheet, window, cx, move |workbook, sheet| {
            in_areas_step(workbook, &[], Budget::Unlimited, |workbook| {
                autofit::fit_lines(workbook, sheet, axis, &lines)
            })
        });
    }

    pub(super) fn render_size_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let dialog = self.size_dialog.as_ref()?;
        let theme = cx.theme();
        let calm = Calm::of(cx);
        let axis = dialog.lines.axis();
        let text = dialog.input.read(cx).value().to_string();
        let slot = Slot::of(
            &dialog.lines,
            dialog.prefill,
            &dialog.prefill_text,
            &text,
            dialog.refused,
        );
        let error_text = readable(
            theme.danger,
            theme.popover,
            theme.foreground,
            ERROR_TEXT_CONTRAST,
        );
        let error_icon = readable(
            theme.danger,
            theme.popover,
            theme.foreground,
            ERROR_ICON_CONTRAST,
        );
        let (icon, icon_color, slot_color) = match slot {
            Slot::ZeroNote | Slot::HiddenNote => {
                (Some(IconName::EyeOff), calm.muted_text, calm.muted_text)
            }
            Slot::Refusal(_) => (Some(IconName::CircleX), error_icon, error_text),
            Slot::Hint | Slot::EveryLineHiddenNote => (None, calm.muted_text, calm.muted_text),
        };
        let field_focused = dialog.input.focus_handle(cx).is_focused(window);
        let field = field_surface(
            h_flex()
                .id("line-size-field")
                .items_center()
                .gap_2()
                .h(rem_px(FIELD_HEIGHT))
                .px(rem_px(10.0)),
            &calm,
            FieldMode::of(field_focused, false),
        )
        .child(
            div().flex_1().min_w_0().child(
                Input::new(&dialog.input)
                    .px_0()
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false)
                    .focus_ring(false)
                    .aria_label(line_size_text::field_label(axis)),
            ),
        )
        .child(
            div()
                .text_xs()
                .text_color(calm.muted_text)
                .child(line_size_text::unit(axis)),
        );
        let slot_row = h_flex()
            .id("line-size-slot")
            .h(rem_px(SLOT_HEIGHT))
            .overflow_hidden()
            .items_start()
            .gap(rem_px(7.0))
            .text_xs()
            .line_height(rem_px(SLOT_LINE_HEIGHT))
            .text_color(slot_color)
            .when(slot.is_alert(), |row| row.role(Role::Alert))
            .children(icon.map(|name| {
                Icon::new(name)
                    .size_3p5()
                    .flex_none()
                    .mt_0p5()
                    .text_color(icon_color)
            }))
            .child(div().flex_1().min_w_0().child(line_size_text::slot(
                &dialog.lines,
                slot,
                dialog.separator,
            )));
        let buttons = h_flex()
            .gap_2()
            .justify_end()
            .mt(rem_px(2.0))
            .py(rem_px(4.0))
            .pr(rem_px(5.0))
            .child(dialog_button(
                "line-size-cancel",
                t!("button.cancel"),
                &dialog.cancel_focus,
                ButtonLook::Standard,
                (window, cx),
                || Box::new(CloseLineSizeDialog),
            ))
            .child(dialog_button(
                "line-size-ok",
                t!("button.ok"),
                &dialog.ok_focus,
                ButtonLook::Primary,
                (window, cx),
                || Box::new(ApplyLineSize),
            ));
        let panel = calm
            .shell(v_flex())
            .id("line-size-dialog")
            .key_context("LineSizeDialog")
            .track_focus(&dialog.focus)
            .role(Role::Dialog)
            .aria_label(line_size_text::title(axis))
            // Clicks on the dialog must not reach the grid underneath.
            .occlude()
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_size_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_size_focus(false, window, cx)
            }))
            .w(rem_px(DIALOG_WIDTH))
            .gap(rem_px(SECTION_GAP))
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(calm.ink)
                            .child(line_size_text::title(axis)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(calm.muted_text)
                            .child(line_size_text::scope(&dialog.lines, dialog.prefill)),
                    ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_sm()
                            .text_color(calm.muted_text)
                            .child(line_size_text::label(axis)),
                    )
                    .child(field)
                    .child(slot_row),
            )
            .child(buttons);
        Some(
            div()
                .absolute()
                .top(rem_px(96.0))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(panel),
        )
    }
}

#[cfg(test)]
impl Workspace {
    // What the open dialog reads: its scope line, the text in its field and the slot under it.
    pub(super) fn size_dialog_texts(&self, cx: &App) -> Option<[String; 3]> {
        let dialog = self.size_dialog.as_ref()?;
        let text = dialog.input.read(cx).value().to_string();
        let slot = Slot::of(
            &dialog.lines,
            dialog.prefill,
            &dialog.prefill_text,
            &text,
            dialog.refused,
        );
        Some([
            line_size_text::scope(&dialog.lines, dialog.prefill),
            text,
            line_size_text::slot(&dialog.lines, slot, dialog.separator),
        ])
    }
}

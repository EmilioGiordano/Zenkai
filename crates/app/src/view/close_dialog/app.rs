use std::time::Duration;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::{CloseDialog, button_row};
use crate::calm::Calm;
use crate::close_prompt::{Age, Choices, CloseGoal, Purpose};
use crate::documents::Unsaved;
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::view::Workspace;
use crate::view::dialog_controls::{OPTION_GAP, OPTION_HEIGHT, check_box, option_row, washed_row};
use crate::view::remove_duplicates_warning::toggled;

fn age_text(since_edit: Option<Duration>) -> String {
    match since_edit.map(Age::of) {
        None => t!("close.edited_earlier").to_string(),
        Some(Age::Now) => t!("close.edited_now").to_string(),
        Some(Age::Minutes(count)) => t!("close.edited_minutes", count = count),
        Some(Age::Hours(count)) => t!("close.edited_hours", count = count),
        Some(Age::Days(count)) => t!("close.edited_days", count = count),
    }
}

impl Workspace {
    pub(in crate::view) fn ask_to_close_app(
        &mut self,
        items: Vec<Unsaved>,
        reopen_offered: bool,
        goal: CloseGoal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_close_dialog(
            Purpose::App,
            Choices::new(items, reopen_offered).closing_to(goal),
            None,
            window,
            cx,
        );
    }

    fn toggle_close_row(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(dialog) = self.close_dialog.as_mut() {
            dialog.choices.toggle(index);
            cx.notify();
        }
    }

    fn toggle_close_all(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.close_dialog.as_mut() {
            dialog.choices.toggle_all();
            cx.notify();
        }
    }

    fn toggle_close_reopen(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.close_dialog.as_mut() {
            dialog.choices.reopen = !dialog.choices.reopen;
            cx.notify();
        }
    }

    pub(super) fn app_content(
        &self,
        panel: Div,
        dialog: &CloseDialog,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let calm = Calm::of(cx);
        let choices = &dialog.choices;
        let total = choices.items().len();
        let rows = choices
            .items()
            .iter()
            .enumerate()
            .zip(&dialog.row_focuses)
            .map(|((index, item), focus)| {
                self.close_row(index, item, choices.is_selected(index), focus, window, cx)
            });
        let all_checked = choices.all_selected();
        let all_ring = keyboard_focus(&dialog.select_all_focus, window, cx);
        let select_all = h_flex()
            .items_center()
            .gap_3()
            .px_2()
            .py_1()
            .text_sm()
            .text_color(calm.muted_text)
            .child(
                washed_row(
                    div()
                        .id("close-all")
                        .track_focus(&dialog.select_all_focus)
                        .role(Role::CheckBox)
                        .aria_label(t!("close.select_all"))
                        .aria_toggled(toggled(all_checked))
                        .flex_1()
                        .min_h(rem_px(OPTION_HEIGHT))
                        .px_1p5()
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .gap(rem_px(OPTION_GAP))
                        .cursor_pointer(),
                    all_ring,
                    &calm,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_close_all(cx)))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key.as_str() == "space" {
                        this.toggle_close_all(cx);
                        cx.stop_propagation();
                    }
                }))
                .child(check_box(all_checked, all_ring, &calm))
                .child(div().text_color(calm.ink).child(t!("close.select_all"))),
            )
            .child(div().px_1().child(t!(
                "close.selected_count",
                selected = choices.selected_count(),
                total = total
            )));
        let reopen_ring = keyboard_focus(&dialog.reopen_focus, window, cx);
        panel
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(calm.ink)
                            .child(t!("close.title", count = total)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(calm.muted_text)
                            .child(t!("close.detail")),
                    ),
            )
            .child(
                v_flex()
                    .p_1()
                    .rounded_md()
                    .bg(calm.field_bg)
                    .border_1()
                    .border_color(calm.hairline)
                    .child(select_all)
                    .child(div().h_px().mx_2().bg(calm.hairline))
                    .children(rows),
            )
            .when(choices.reopen_offered, |panel| {
                panel.child(
                    option_row(
                        div()
                            .id("close-reopen")
                            .track_focus(&dialog.reopen_focus)
                            .role(Role::CheckBox)
                            .aria_label(t!("close.reopen"))
                            .aria_toggled(toggled(choices.reopen))
                            .self_start()
                            .min_h(rem_px(OPTION_HEIGHT))
                            .flex()
                            .items_center()
                            .gap(rem_px(OPTION_GAP))
                            .cursor_pointer(),
                        reopen_ring,
                        &calm,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_close_reopen(cx)))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if event.keystroke.key.as_str() == "space" {
                            this.toggle_close_reopen(cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(check_box(choices.reopen, reopen_ring, &calm))
                    .child(
                        div()
                            .text_sm()
                            .text_color(calm.ink)
                            .child(t!("close.reopen")),
                    ),
                )
            })
            .child(button_row(
                dialog,
                t!("close.save_selected").to_string(),
                dialog.save_enabled(),
                window,
                cx,
            ))
    }

    fn close_row(
        &self,
        index: usize,
        item: &Unsaved,
        selected: bool,
        focus: &FocusHandle,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let ring = keyboard_focus(focus, window, cx);
        let place = match &item.folder {
            Some(folder) => folder.display().to_string(),
            None => t!("close.never_saved").to_string(),
        };
        washed_row(
            div()
                .id(("close-row", index))
                .track_focus(focus)
                .role(Role::CheckBox)
                .aria_label(item.name.clone())
                .aria_toggled(toggled(selected))
                .w_full()
                .px_3()
                .py_2()
                .rounded_sm()
                .flex()
                .items_start()
                .gap(rem_px(OPTION_GAP))
                .cursor_pointer(),
            ring,
            &calm,
        )
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_close_row(index, cx)))
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
            if event.keystroke.key.as_str() == "space" {
                this.toggle_close_row(index, cx);
                cx.stop_propagation();
            }
        }))
        .child(
            div()
                .mt(rem_px(2.0))
                .child(check_box(selected, ring, &calm)),
        )
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_3()
                .items_start()
                .justify_between()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .text_color(calm.ink)
                                .child(item.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(calm.muted_text)
                                .truncate()
                                .child(place),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(calm.muted_text)
                        .child(age_text(item.since_edit)),
                ),
        )
    }
}

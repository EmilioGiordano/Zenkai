use std::ops;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::HeaderRow;
use zenkai_i18n::t;

use super::Workspace;
use super::dialog_button::{ButtonLook, dialog_button};
use super::dialog_controls::{OPTION_GAP, check_box, dialog_panel, option_row, washed_row};
use super::remove_duplicates::{Dialog, Duplicates};
use super::remove_duplicates_warning::toggled;
use crate::actions::{
    ApplyRemoveDuplicates, CloseRemoveDuplicates, FocusNextControl, FocusPreviousControl,
    SelectAllDuplicateColumns, UnselectAllDuplicateColumns,
};
use crate::calm::Calm;
use crate::dedupe::{DIALOG_TOP, LIST_ROW_HEIGHT, list_height, list_rows};
use crate::focus_ring::keyboard_focus;
use crate::interface_scale::rem_px;
use crate::scroll_thumb;

// Deviations from Row Height: 487 px tall at 100% and Spanish strings that need the room.
const DEDUPE_WIDTH: f32 = 420.0;
const INTRO_HEIGHT: f32 = 40.0;
const TEXT_LINE_HEIGHT: f32 = 20.0;
const CONTROL_ROW_HEIGHT: f32 = 28.0;
// Three lines in every language, so nothing moves when the interface language changes.
const SLOT_HEIGHT: f32 = 51.0;
const SLOT_LINE_HEIGHT: f32 = 17.0;
const ROW_PADDING: f32 = 8.0;
// Kept free on the right of the rows for the overlay scrollbar.
const SCROLL_GUTTER: f32 = 8.0;
// The scrollbar's own inset on each side of its thumb.
const THUMB_INSET: f32 = 2.0;

impl Workspace {
    pub(super) fn render_duplicates(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match &self.duplicates {
            Duplicates::Dialog(dialog) => Some(
                self.render_duplicates_dialog(dialog, window, cx)
                    .into_any_element(),
            ),
            Duplicates::Warning(warning) => Some(
                self.render_duplicates_warning(warning, window, cx)
                    .into_any_element(),
            ),
            Duplicates::Idle | Duplicates::Inspecting { .. } => None,
        }
    }

    fn render_duplicate_rows(
        &self,
        rows: ops::Range<usize>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let Duplicates::Dialog(dialog) = &self.duplicates else {
            return Vec::new();
        };
        let calm = Calm::of(cx);
        let list_focused = dialog.list_focus.is_focused(window);
        let list_ring = keyboard_focus(&dialog.list_focus, window, cx);
        rows.map(|index| {
            let label = dialog.state.label(index);
            let focused = list_focused && dialog.state.focused() == index;
            let checked = dialog.state.is_checked(index);
            washed_row(
                div()
                    .id(("duplicate-column", index))
                    .role(Role::ListBoxOption)
                    .aria_selected(checked)
                    .aria_label(label.accessible)
                    .when(dialog.state.focused() == index, |row| {
                        row.aria_active_descendant()
                    })
                    .w_full()
                    .h(rem_px(LIST_ROW_HEIGHT))
                    .flex_none()
                    .px(rem_px(ROW_PADDING))
                    .flex()
                    .items_center()
                    .gap(rem_px(OPTION_GAP))
                    .rounded_sm(),
                focused,
                &calm,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.click_duplicate_column(index, window, cx)
            }))
            .child(check_box(checked, focused && list_ring, &calm))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .text_sm()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(label.text),
                    )
                    .children(label.letter.map(|letter_text| {
                        div()
                            .flex_none()
                            .text_color(calm.muted_text)
                            .child(format!("({letter_text})"))
                    })),
            )
        })
        .collect()
    }

    fn render_duplicates_dialog(
        &self,
        dialog: &Dialog,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let calm = Calm::of(cx);
        let state = &dialog.state;
        let unit = f32::from(rem_px(1.0).to_pixels(window.rem_size()));
        let shown_rows = list_rows(f32::from(window.viewport_size().height) / unit);
        let refused = state.refused();
        let slot_color = if refused {
            calm.danger_text
        } else {
            calm.muted_text
        };
        let slot = h_flex()
            .id("duplicates-slot")
            .h(rem_px(SLOT_HEIGHT))
            .flex_none()
            .overflow_hidden()
            .items_start()
            .gap(rem_px(7.0))
            .text_xs()
            .line_height(rem_px(SLOT_LINE_HEIGHT))
            .text_color(slot_color)
            .when(refused, |row| row.role(Role::Alert))
            .children(refused.then(|| {
                Icon::new(IconName::CircleX)
                    .size_3p5()
                    .flex_none()
                    .mt_0p5()
                    .text_color(calm.danger_text)
            }))
            .child(div().flex_1().min_w_0().child(if refused {
                t!("dedupe.no_column")
            } else {
                t!("dedupe.hint")
            }));
        let has_headers = state.headers() == HeaderRow::Present;
        let headers_ring = keyboard_focus(&dialog.headers_focus, window, cx);
        let headers_check = option_row(
            div()
                .id("duplicates-headers")
                .key_context("RemoveDuplicatesHeaders")
                .track_focus(&dialog.headers_focus)
                .role(Role::CheckBox)
                .aria_label(t!("dedupe.has_headers"))
                .aria_toggled(toggled(has_headers))
                .self_start()
                .h(rem_px(CONTROL_ROW_HEIGHT))
                .flex()
                .items_center()
                .gap(rem_px(OPTION_GAP))
                .text_sm(),
            headers_ring,
            &calm,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.click_duplicate_headers(!has_headers, window, cx)
        }))
        .child(check_box(has_headers, headers_ring, &calm))
        .child(t!("dedupe.has_headers"));
        let list_ring = keyboard_focus(&dialog.list_focus, window, cx);
        let list = div()
            .id("duplicates-list-box")
            .key_context("RemoveDuplicatesList")
            .track_focus(&dialog.list_focus)
            .role(Role::ListBox)
            .aria_label(t!("dedupe.list_label"))
            .a11y_synthetic_children(|builder| builder.parent_node().set_multiselectable())
            .relative()
            .h(rem_px(list_height(shown_rows)))
            .flex_none()
            .border_1()
            .border_color(if list_ring {
                calm.keyboard_border()
            } else {
                calm.hairline
            })
            .rounded_md()
            .overflow_hidden()
            .bg(calm.field_bg)
            .when(list_ring, |frame| frame.shadow(calm.flush_focus()))
            .child(
                div().size_full().pr(rem_px(SCROLL_GUTTER)).child(
                    uniform_list(
                        "duplicates-list",
                        state.columns(),
                        cx.processor(|this, rows: ops::Range<usize>, window, cx| {
                            this.render_duplicate_rows(rows, window, cx)
                        }),
                    )
                    .track_scroll(&dialog.scroll)
                    .size_full(),
                ),
            )
            .child(scroll_thumb::overlay_of_width(
                &dialog.scroll,
                "duplicates-scrollbar",
                calm.muted_text,
                SCROLL_GUTTER - 2.0 * THUMB_INSET,
            ));
        let footer = h_flex()
            .items_center()
            .gap_2()
            .mt(rem_px(2.0))
            .py(rem_px(4.0))
            .pr(rem_px(5.0))
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .text_color(calm.muted_text)
                    .child(state.counter()),
            )
            .child(dialog_button(
                "duplicates-cancel",
                t!("button.cancel"),
                &dialog.cancel_focus,
                ButtonLook::Standard,
                (window, cx),
                || Box::new(CloseRemoveDuplicates),
            ))
            .child(dialog_button(
                "duplicates-ok",
                t!("button.ok"),
                &dialog.ok_focus,
                ButtonLook::Primary,
                (window, cx),
                || Box::new(ApplyRemoveDuplicates),
            ));
        let panel = dialog_panel(&calm, DEDUPE_WIDTH)
            .id("duplicates-dialog")
            .key_context("RemoveDuplicatesDialog")
            .track_focus(&dialog.focus)
            .role(Role::Dialog)
            .aria_label(t!("dedupe.title"))
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_duplicates_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_duplicates_focus(false, window, cx)
            }))
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(calm.ink)
                            .child(t!("dedupe.title")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .line_height(rem_px(TEXT_LINE_HEIGHT))
                            .text_color(calm.muted_text)
                            .child(state.scope()),
                    ),
            )
            .child(
                div()
                    .h(rem_px(INTRO_HEIGHT))
                    .flex_none()
                    .text_sm()
                    .line_height(rem_px(TEXT_LINE_HEIGHT))
                    .text_color(calm.ink)
                    .child(t!("dedupe.intro")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(dialog_button(
                        "duplicates-all",
                        t!("dedupe.select_all"),
                        &dialog.all_focus,
                        ButtonLook::Compact,
                        (window, cx),
                        || Box::new(SelectAllDuplicateColumns),
                    ))
                    .child(dialog_button(
                        "duplicates-none",
                        t!("dedupe.unselect_all"),
                        &dialog.none_focus,
                        ButtonLook::Compact,
                        (window, cx),
                        || Box::new(UnselectAllDuplicateColumns),
                    )),
            )
            .child(headers_check)
            .child(list)
            .child(slot)
            .child(footer);
        // The scrim keeps clicks and the wheel from reaching the sheet behind the dialog.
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
            )
    }
}

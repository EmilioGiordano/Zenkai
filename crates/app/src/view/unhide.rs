use std::ops::Range;

use gpui_kit::base::{Disableable, h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::scroll::ScrollbarAxis;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::{Severity, Workspace};
use crate::actions::{
    CancelUnhide, ConfirmUnhide, FocusNextControl, FocusPreviousControl, UnhideExtendDown,
    UnhideExtendUp, UnhideFirstRow, UnhideFocusDown, UnhideFocusUp, UnhideLastRow, UnhideMoveDown,
    UnhideMoveUp, UnhideSelectAll, UnhideToggleRow,
};
use crate::focus_ring::{focus_ring, inset_focus_ring, keyboard_focus};
use crate::interface_scale::rem_px;
use crate::scroll_thumb;
use crate::sheet_tabs;
use crate::unhide_dialog::{ROW_HEIGHT, Selection, UnhideDialog, hidden_sheets, rows_shown};

const DIALOG_WIDTH: f32 = 400.0;
const DIALOG_TOP: f32 = 96.0;
const DIALOG_BOTTOM_MARGIN: f32 = 16.0;
// Everything in the dialog that is not the list: title, label, footer, hint, padding, gaps.
const CHROME_HEIGHT: f32 = 230.0;
const ROW_PADDING: f32 = 8.0;
const SCROLL_GUTTER: f32 = 12.0;
const CHECK: &str = "✓";

#[derive(Clone, Copy)]
enum ButtonEmphasis {
    Standard,
    Primary,
}

#[derive(Clone, Copy)]
enum ButtonState<'a> {
    Enabled(&'a FocusHandle),
    Disabled,
}

// A button the dialog focuses itself, so its ring is the shared one and not the widget's own.
fn dialog_button(
    id: &'static str,
    label: &'static str,
    state: ButtonState<'_>,
    emphasis: ButtonEmphasis,
    action: Box<dyn Action>,
    (window, theme, cx): (&Window, &gpui_kit::component::Theme, &App),
) -> impl IntoElement {
    let focused = match state {
        ButtonState::Enabled(handle) => keyboard_focus(handle, window, cx),
        ButtonState::Disabled => false,
    };
    let on_key = action.boxed_clone();
    let on_click = action;
    let mut wrapper = div()
        .id(id)
        .key_context("UnhideButton")
        .role(Role::Button)
        .aria_label(label)
        .rounded_md()
        .when(focused, |el| el.shadow(focus_ring(theme)))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if super::activates_button(event) {
                window.dispatch_action(on_key.boxed_clone(), cx);
            }
        });
    let disabled = match state {
        ButtonState::Enabled(handle) => {
            wrapper = wrapper.track_focus(handle);
            false
        }
        ButtonState::Disabled => {
            wrapper = wrapper.a11y_synthetic_children(|builder| {
                builder.parent_node().set_disabled();
            });
            true
        }
    };
    let button = Button::new((id, 1usize))
        .label(label)
        .tab_stop(false)
        .disabled(disabled)
        .on_click(move |_, window, cx| window.dispatch_action(on_click.boxed_clone(), cx));
    let button = match emphasis {
        ButtonEmphasis::Standard => button,
        ButtonEmphasis::Primary => button.primary(),
    };
    wrapper.child(button)
}

impl Workspace {
    pub(super) fn open_unhide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fill_series_is_open() || self.condfmt_sheet_locked() {
            return;
        }
        let Some(document) = self.documents.active() else {
            return;
        };
        let sheets = hidden_sheets(&document.sheets);
        if sheets.is_empty() {
            self.notify(Severity::Info, t!("notice.no_hidden_sheets"), cx);
            return;
        }
        let dialog = UnhideDialog {
            generation: document.generation(),
            sheets_version: document.sheets_version(),
            selection: Selection::new(sheets.len()),
            sheets,
            dialog_focus: cx.focus_handle(),
            list_focus: cx.focus_handle().tab_stop(true),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
        };
        self.tab_color = None;
        window.focus(&dialog.list_focus, cx);
        self.unhide = Some(dialog);
        cx.notify();
    }

    pub(super) fn close_unhide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unhide.take().is_none() {
            return;
        }
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn confirm_unhide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.unhide else {
            return;
        };
        let chosen = dialog.chosen();
        if chosen.is_empty() {
            return;
        }
        let unchanged = self.documents.active().is_some_and(|document| {
            document.generation() == dialog.generation
                && document.sheets_version() == dialog.sheets_version
        });
        self.close_unhide(window, cx);
        if !unchanged {
            return;
        }
        if let Some(document) = self.documents.active_mut()
            && !document.has_pending()
        {
            let ids = chosen.iter().map(|sheet| sheet.id).collect();
            document.note_unhide(ids);
        }
        let targets: Vec<(zenkai_types::SheetId, String)> = chosen
            .into_iter()
            .map(|sheet| (sheet.id, sheet.name.to_string()))
            .collect();
        self.edit(window, cx, move |wb| {
            sheet_tabs::unhide_by_name(wb, &targets)
        });
    }

    fn change_unhide_selection(
        &mut self,
        change: impl FnOnce(&mut Selection),
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.unhide.as_mut() else {
            return;
        };
        change(&mut dialog.selection);
        dialog
            .scroll
            .scroll_to_item(dialog.selection.focus(), ScrollStrategy::Nearest);
        cx.notify();
    }

    fn click_unhide_row(
        &mut self,
        row: usize,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = event.modifiers();
        let double = event.click_count() >= 2;
        self.change_unhide_selection(
            |selection| {
                if double {
                    selection.click(row, false, false);
                } else {
                    selection.click(row, modifiers.secondary(), modifiers.shift);
                }
            },
            cx,
        );
        if let Some(dialog) = &self.unhide {
            window.focus(&dialog.list_focus, cx);
        }
        if double {
            self.confirm_unhide(window, cx);
        }
    }

    // Tab wraps around inside the dialog; focus never lands on the window behind it.
    fn cycle_unhide_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.unhide.as_ref() else {
            return;
        };
        let focus = dialog.dialog_focus.clone();
        let stops = if dialog.selection.count() > 0 { 3 } else { 2 };
        if forward {
            window.focus_next(cx);
            if !focus.contains_focused(window, cx) {
                window.focus(&focus, cx);
                window.focus_next(cx);
            }
        } else {
            window.focus_prev(cx);
            if !focus.contains_focused(window, cx) {
                window.focus(&focus, cx);
                for _ in 0..stops {
                    window.focus_next(cx);
                }
            }
        }
    }

    // The keys of the list, which the dialog's own context does not bind.
    pub(super) fn with_unhide_actions<E: InteractiveElement>(root: E, cx: &mut Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &UnhideMoveUp, _, cx| {
            this.change_unhide_selection(|selection| selection.step(-1), cx)
        }))
        .on_action(cx.listener(|this, _: &UnhideMoveDown, _, cx| {
            this.change_unhide_selection(|selection| selection.step(1), cx)
        }))
        .on_action(cx.listener(|this, _: &UnhideExtendUp, _, cx| {
            this.change_unhide_selection(|selection| selection.extend(-1), cx)
        }))
        .on_action(cx.listener(|this, _: &UnhideExtendDown, _, cx| {
            this.change_unhide_selection(|selection| selection.extend(1), cx)
        }))
        .on_action(cx.listener(|this, _: &UnhideFocusUp, _, cx| {
            this.change_unhide_selection(|selection| selection.move_focus(-1), cx)
        }))
        .on_action(cx.listener(|this, _: &UnhideFocusDown, _, cx| {
            this.change_unhide_selection(|selection| selection.move_focus(1), cx)
        }))
        .on_action(cx.listener(|this, _: &UnhideToggleRow, _, cx| {
            this.change_unhide_selection(Selection::toggle_focused, cx)
        }))
        .on_action(cx.listener(|this, _: &UnhideSelectAll, _, cx| {
            this.change_unhide_selection(Selection::select_all, cx)
        }))
        .on_action(cx.listener(|this, _: &UnhideFirstRow, _, cx| {
            this.change_unhide_selection(Selection::first, cx)
        }))
        .on_action(cx.listener(|this, _: &UnhideLastRow, _, cx| {
            this.change_unhide_selection(Selection::last, cx)
        }))
        .on_action(
            cx.listener(|this, _: &ConfirmUnhide, window, cx| this.confirm_unhide(window, cx)),
        )
        .on_action(cx.listener(|this, _: &CancelUnhide, window, cx| this.close_unhide(window, cx)))
    }

    fn render_unhide_rows(
        &self,
        range: Range<usize>,
        right_pad: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let Some(dialog) = self.unhide.as_ref() else {
            return Vec::new();
        };
        let theme = cx.theme();
        let list_ring = keyboard_focus(&dialog.list_focus, window, cx);
        range
            .filter_map(|row| {
                let sheet = dialog.sheets.get(row)?;
                let selected = dialog.selection.is_selected(row);
                let focused = list_ring && dialog.selection.focus() == row;
                Some(
                    h_flex()
                        .id(("unhide-row", row))
                        .role(Role::ListBoxOption)
                        .aria_label(sheet.name.clone())
                        .aria_selected(selected)
                        .h(rem_px(ROW_HEIGHT))
                        .w_full()
                        .flex_none()
                        .pl(rem_px(ROW_PADDING))
                        .pr(rem_px(right_pad))
                        .gap_2()
                        .items_center()
                        .when(selected, |el| el.bg(theme.list_active))
                        .when(focused, |el| el.shadow(inset_focus_ring(theme)))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            this.click_unhide_row(row, event, window, cx)
                        }))
                        .child(
                            div()
                                .w(rem_px(16.0))
                                .child(if selected { CHECK } else { "" }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_sm()
                                .child(sheet.name.clone()),
                        ),
                )
            })
            .collect()
    }

    pub(super) fn render_unhide(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        let dialog = self.unhide.as_ref()?;
        let theme = cx.theme();
        let unit = f32::from(rem_px(1.0).to_pixels(window.rem_size()));
        let room = f32::from(window.viewport_size().height) / unit
            - DIALOG_TOP
            - DIALOG_BOTTOM_MARGIN
            - CHROME_HEIGHT;
        let total = dialog.selection.rows();
        let shown = rows_shown(total, room);
        let right_pad = if total > shown {
            ROW_PADDING + SCROLL_GUTTER
        } else {
            ROW_PADDING
        };
        let chosen = dialog.selection.count();
        let count = if chosen == 1 {
            t!("unhide.count_one", n = chosen, m = total)
        } else {
            t!("unhide.count_other", n = chosen, m = total)
        };
        let list = div()
            .id("unhide-list-box")
            .key_context("UnhideList")
            .track_focus(&dialog.list_focus)
            .role(Role::ListBox)
            .aria_label(t!("unhide.label"))
            .relative()
            .h(rem_px(ROW_HEIGHT * shown as f32 + 2.0))
            .flex_none()
            .border_1()
            .border_color(theme.muted_foreground)
            .rounded_md()
            .overflow_hidden()
            .child(
                uniform_list(
                    "unhide-list",
                    total,
                    cx.processor(move |this, range: Range<usize>, window, cx| {
                        this.render_unhide_rows(range, right_pad, window, cx)
                    }),
                )
                .track_scroll(&dialog.scroll)
                .size_full(),
            )
            .child(scroll_thumb::overlay(
                &dialog.scroll,
                "unhide-scrollbar",
                ScrollbarAxis::Vertical,
                theme.muted_foreground,
            ));
        let footer = h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(count),
            )
            .child(dialog_button(
                "unhide-cancel",
                t!("button.cancel"),
                ButtonState::Enabled(&dialog.cancel_focus),
                ButtonEmphasis::Standard,
                Box::new(CancelUnhide),
                (window, theme, cx),
            ))
            .child(dialog_button(
                "unhide-ok",
                t!("button.ok"),
                if chosen > 0 {
                    ButtonState::Enabled(&dialog.ok_focus)
                } else {
                    ButtonState::Disabled
                },
                ButtonEmphasis::Primary,
                Box::new(ConfirmUnhide),
                (window, theme, cx),
            ));
        let panel = v_flex()
            .id("unhide-dialog")
            .key_context("UnhideDialog")
            .track_focus(&dialog.dialog_focus)
            .role(Role::Dialog)
            .aria_label(t!("unhide.title"))
            .occlude()
            .on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
                this.cycle_unhide_focus(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
                this.cycle_unhide_focus(false, window, cx)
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
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("unhide.title")),
            )
            .child(div().text_sm().child(t!("unhide.label")))
            .child(list)
            .child(footer)
            .child(
                div()
                    .h(rem_px(32.0))
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t!("unhide.hint")),
            );
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.dispatch_action(Box::new(CancelUnhide), cx)
                })
                .on_mouse_down(MouseButton::Right, |_, window, cx| {
                    window.dispatch_action(Box::new(CancelUnhide), cx)
                })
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

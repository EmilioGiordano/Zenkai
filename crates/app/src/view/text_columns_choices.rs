use gpui_kit::*;
use zenkai_engine::{ColumnFormat, ImportDateOrder, NumberMarks, TrailingMinus};
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::{Phase, Session, date_orders, field_text};

impl Workspace {
    pub(super) fn text_select_column(&mut self, column: usize, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.selected_column = column.min(wizard.shown_columns().saturating_sub(1));
        wizard.all_skipped = false;
        cx.notify();
    }

    pub(super) fn text_step_column(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        let shown = wizard.shown_columns().max(1);
        let next = (wizard.selected_column as i32 + delta).clamp(0, shown as i32 - 1);
        wizard.selected_column = next as usize;
        cx.notify();
    }

    pub(super) fn text_set_format(&mut self, format: ColumnFormat, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.set_selected_format(format);
        wizard.refresh_examples();
        wizard.all_skipped = false;
        cx.notify();
    }

    pub(super) fn text_step_order(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        let orders = date_orders();
        let current = orders
            .iter()
            .position(|order| *order == wizard.order(wizard.selected_column))
            .unwrap_or(0);
        let next = (current as i32 + delta).clamp(0, orders.len() as i32 - 1) as usize;
        self.text_set_order(orders[next], cx);
    }

    pub(super) fn text_set_order(&mut self, order: ImportDateOrder, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.set_selected_order(order);
        cx.notify();
    }

    pub(super) fn set_text_advanced(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.advanced_open == open || wizard.phase != Phase::Editing {
            return;
        }
        wizard.advanced_open = open;
        wizard.advanced_error = None;
        if open {
            let focus = wizard.decimal_text.focus_handle(cx);
            window.focus(&focus, cx);
        } else {
            let decimal = wizard.marks.decimal().to_string();
            let thousands = wizard.marks.thousands().to_string();
            wizard.trailing_minus = wizard.marks.trailing_minus() == TrailingMinus::Negative;
            wizard.decimal_text.update(cx, |state, cx| {
                state.set_value(decimal, window, cx);
            });
            wizard.thousands_text.update(cx, |state, cx| {
                state.set_value(thousands, window, cx);
            });
            let focus = wizard.advanced_focus.clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    pub(super) fn apply_text_advanced(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if !wizard.advanced_open {
            return;
        }
        let decimal = field_text(&wizard.decimal_text, cx);
        let thousands = field_text(&wizard.thousands_text, cx);
        let decimal = decimal.trim().chars().next();
        let thousands = thousands.trim().chars().next();
        let marks = match (decimal, thousands) {
            (Some(decimal), Some(thousands)) => NumberMarks::new(
                decimal,
                thousands,
                if wizard.trailing_minus {
                    TrailingMinus::Negative
                } else {
                    TrailingMinus::KeptAsText
                },
            )
            .ok(),
            _ => None,
        };
        let Some(marks) = marks else {
            wizard.advanced_error = Some(t!("ttc.adv.separators_equal").to_string());
            let focus = wizard.decimal_text.focus_handle(cx);
            window.focus(&focus, cx);
            cx.notify();
            return;
        };
        wizard.marks = marks;
        wizard.advanced_open = false;
        wizard.advanced_error = None;
        wizard.refresh_examples();
        let focus = wizard.advanced_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_date_order(&self) -> ImportDateOrder {
        match &self.text_columns {
            Session::Open(wizard) => wizard.order(wizard.selected_column),
            Session::Idle => super::text_columns::default_order(),
        }
    }

    pub(super) fn text_toggle_trailing(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.trailing_minus = !wizard.trailing_minus;
        wizard.advanced_error = None;
        cx.notify();
    }
}

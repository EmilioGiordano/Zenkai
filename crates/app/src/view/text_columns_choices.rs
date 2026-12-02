use gpui_kit::*;
use zenkai_engine::{ColumnFormat, ImportDateOrder, NumberMarks, TrailingMinus};
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::{Phase, Session, date_orders, default_order, field_text};

impl Workspace {
    pub(super) fn text_ruler_click(&mut self, at: usize, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.delimited {
            return;
        }
        let at = at as u32;
        if wizard.breaks.contains(&at) {
            wizard.selected_break = Some(at);
        } else {
            wizard.breaks.push(at);
            wizard.breaks.sort_unstable();
            wizard.selected_break = Some(at);
            wizard.breaks_touched = true;
        }
        wizard.caret = at as usize;
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_ruler_remove(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.delimited {
            return;
        }
        let Some(selected) = wizard.selected_break else {
            return;
        };
        wizard.breaks.retain(|kept| *kept != selected);
        wizard.selected_break = wizard.breaks.first().copied();
        wizard.breaks_touched = true;
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_ruler_move(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.delimited {
            return;
        }
        let longest = wizard.longest_line();
        wizard.caret = (wizard.caret as i32 + delta).clamp(0, longest as i32) as usize;
        cx.notify();
    }

    pub(super) fn text_ruler_shift(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.delimited {
            return;
        }
        let Some(selected) = wizard.selected_break else {
            return;
        };
        let Some(moved) = shifted_break(&wizard.breaks, selected, delta, wizard.longest_line())
        else {
            return;
        };
        wizard.breaks.retain(|kept| *kept != selected);
        wizard.breaks.push(moved);
        wizard.breaks.sort_unstable();
        wizard.selected_break = Some(moved);
        wizard.caret = moved as usize;
        wizard.breaks_touched = true;
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_ruler_insert(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.delimited || wizard.caret == 0 {
            return;
        }
        let at = wizard.caret as u32;
        if !wizard.breaks.contains(&at) {
            wizard.breaks.push(at);
            wizard.breaks.sort_unstable();
            wizard.breaks_touched = true;
        }
        wizard.selected_break = Some(at);
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_select_column(&mut self, column: usize, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.selected_column = column.min(wizard.widest().saturating_sub(1));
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
        let widest = wizard.widest().max(1);
        let next = (wizard.selected_column as i32 + delta).clamp(0, widest as i32 - 1);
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
        let selected = wizard.selected_column;
        while wizard.formats.len() <= selected {
            wizard.formats.push(ColumnFormat::General);
        }
        while wizard.orders.len() <= selected {
            wizard.orders.push(default_order());
        }
        wizard.formats[selected] = format;
        wizard.all_skipped = false;
        cx.notify();
    }

    pub(super) fn text_step_order(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        let orders = date_orders();
        let current = orders
            .iter()
            .position(|order| *order == wizard.order(wizard.selected_column))
            .unwrap_or(0);
        let next = (current as i32 + delta).clamp(0, orders.len() as i32 - 1) as usize;
        let selected = wizard.selected_column;
        while wizard.orders.len() <= selected {
            wizard.orders.push(default_order());
        }
        wizard.orders[selected] = orders[next];
        while wizard.formats.len() <= selected {
            wizard.formats.push(ColumnFormat::General);
        }
        if matches!(wizard.formats[selected], ColumnFormat::Date(_)) {
            wizard.formats[selected] = ColumnFormat::Date(orders[next]);
        }
        cx.notify();
    }

    pub(super) fn text_set_order(&mut self, order: ImportDateOrder, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        let selected = wizard.selected_column;
        while wizard.orders.len() <= selected {
            wizard.orders.push(default_order());
        }
        wizard.orders[selected] = order;
        while wizard.formats.len() <= selected {
            wizard.formats.push(ColumnFormat::General);
        }
        if matches!(wizard.formats[selected], ColumnFormat::Date(_)) {
            wizard.formats[selected] = ColumnFormat::Date(order);
        }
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
            let focus = wizard.decimal_focus.clone();
            window.focus(&focus, cx);
        } else {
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
        let (Some(decimal), Some(thousands)) = (decimal, thousands) else {
            wizard.advanced_error = Some(t!("ttc.adv.separators_equal").to_string());
            let focus = wizard.decimal_focus.clone();
            window.focus(&focus, cx);
            cx.notify();
            return;
        };
        match NumberMarks::new(
            decimal,
            thousands,
            if wizard.trailing_minus {
                TrailingMinus::Negative
            } else {
                TrailingMinus::KeptAsText
            },
        ) {
            Ok(marks) => {
                wizard.marks = marks;
                wizard.advanced_open = false;
                wizard.advanced_error = None;
                let focus = wizard.advanced_focus.clone();
                window.focus(&focus, cx);
                cx.notify();
                self.refresh_text_preview(cx);
            }
            Err(_) => {
                wizard.advanced_error = Some(t!("ttc.adv.separators_equal").to_string());
                let focus = wizard.decimal_focus.clone();
                window.focus(&focus, cx);
                cx.notify();
            }
        }
    }

    pub(super) fn text_date_order(&self) -> ImportDateOrder {
        match &self.text_columns {
            Session::Open(wizard) => wizard.order(wizard.selected_column),
            Session::Idle => default_order(),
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

fn shifted_break(breaks: &[u32], selected: u32, delta: i32, longest: usize) -> Option<u32> {
    let moved = u32::try_from(i64::from(selected) + i64::from(delta)).ok()?;
    (moved >= 1 && moved as usize <= longest && !breaks.contains(&moved)).then_some(moved)
}

#[cfg(test)]
mod tests {
    use super::shifted_break;

    #[test]
    fn shift_arrows_move_the_selected_break_one_column() {
        assert_eq!(shifted_break(&[3, 8], 3, 1, 12), Some(4));
        assert_eq!(shifted_break(&[3, 8], 8, -1, 12), Some(7));
    }

    #[test]
    fn a_break_stays_between_the_first_and_last_character_and_off_other_breaks() {
        assert_eq!(shifted_break(&[1], 1, -1, 12), None);
        assert_eq!(shifted_break(&[12], 12, 1, 12), None);
        assert_eq!(shifted_break(&[3, 4], 3, 1, 12), None);
    }
}

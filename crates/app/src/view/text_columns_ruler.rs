use gpui_kit::*;

use super::Workspace;
use super::text_columns::{Phase, Session, Wizard};
use super::text_columns_model::Kind;

fn ruler_is_live(wizard: &Wizard) -> bool {
    wizard.phase == Phase::Editing && wizard.kind == Kind::FixedWidth
}

// A break line goes before the character at its index, and the indexes count characters.
fn shifted_break(breaks: &[u32], selected: u32, delta: i32, longest: usize) -> Option<u32> {
    let moved = u32::try_from(i64::from(selected) + i64::from(delta)).ok()?;
    (moved >= 1 && moved as usize <= longest && !breaks.contains(&moved)).then_some(moved)
}

// A dragged line follows the pointer but stops at its neighbours instead of passing them.
fn dragged_break(breaks: &[u32], selected: u32, target: u32, longest: usize) -> Option<u32> {
    let lowest = breaks
        .iter()
        .copied()
        .filter(|at| *at < selected)
        .max()
        .map_or(1, |before| before + 1);
    let highest = breaks
        .iter()
        .copied()
        .filter(|at| *at > selected)
        .min()
        .map_or(longest as u32, |after| after - 1);
    if lowest > highest {
        return None;
    }
    let moved = target.clamp(lowest, highest);
    (moved != selected).then_some(moved)
}

impl Workspace {
    // The mouse: a click on an empty cell makes a line and holds it for a drag, a click on a
    // line selects it and holds it, a double click on a line deletes it.
    pub(super) fn text_ruler_press(
        &mut self,
        at: usize,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if !ruler_is_live(wizard) {
            return;
        }
        let at = at as u32;
        let focus = wizard.ruler_focus.clone();
        window.focus(&focus, cx);
        wizard.caret = at as usize;
        if wizard.breaks.contains(&at) {
            wizard.selected_break = Some(at);
            if clicks >= 2 {
                wizard.breaks.retain(|kept| *kept != at);
                wizard.selected_break = wizard.breaks.first().copied();
                wizard.breaks_touched = true;
            } else {
                wizard.dragging = true;
            }
        } else if at >= 1 {
            wizard.breaks.push(at);
            wizard.breaks.sort_unstable();
            wizard.selected_break = Some(at);
            wizard.breaks_touched = true;
            wizard.dragging = true;
        }
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_ruler_drag(&mut self, over: usize, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if !ruler_is_live(wizard) || !wizard.dragging {
            return;
        }
        let Some(selected) = wizard.selected_break else {
            return;
        };
        let Some(moved) = dragged_break(
            &wizard.breaks,
            selected,
            over as u32,
            wizard.preview.longest,
        ) else {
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

    pub(super) fn text_ruler_release(&mut self) {
        if let Session::Open(wizard) = &mut self.text_columns {
            wizard.dragging = false;
        }
    }

    pub(super) fn text_ruler_remove(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if !ruler_is_live(wizard) {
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
        if !ruler_is_live(wizard) {
            return;
        }
        let longest = wizard.preview.longest as i32;
        wizard.caret = (wizard.caret as i32 + delta).clamp(0, longest) as usize;
        wizard.ruler_scroll.scroll_to_item(wizard.caret);
        cx.notify();
    }

    pub(super) fn text_ruler_shift(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if !ruler_is_live(wizard) {
            return;
        }
        let Some(selected) = wizard.selected_break else {
            return;
        };
        let Some(moved) = shifted_break(&wizard.breaks, selected, delta, wizard.preview.longest)
        else {
            return;
        };
        wizard.breaks.retain(|kept| *kept != selected);
        wizard.breaks.push(moved);
        wizard.breaks.sort_unstable();
        wizard.selected_break = Some(moved);
        wizard.caret = moved as usize;
        wizard.ruler_scroll.scroll_to_item(wizard.caret);
        wizard.breaks_touched = true;
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_ruler_insert(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if !ruler_is_live(wizard) || wizard.caret == 0 {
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
}

#[cfg(test)]
mod tests {
    use super::{dragged_break, shifted_break};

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

    #[test]
    fn a_dragged_line_follows_the_pointer_inside_its_neighbours() {
        assert_eq!(dragged_break(&[3, 8], 3, 6, 20), Some(6));
        assert_eq!(dragged_break(&[3, 8], 8, 5, 20), Some(5));
    }

    #[test]
    fn a_dragged_line_stops_at_its_neighbours_and_at_the_ends_of_the_line() {
        assert_eq!(dragged_break(&[3, 8], 3, 15, 20), Some(7));
        assert_eq!(dragged_break(&[3, 8], 8, 0, 20), Some(4));
        assert_eq!(dragged_break(&[3], 3, 99, 20), Some(20));
        assert_eq!(dragged_break(&[3], 3, 0, 20), Some(1));
    }

    #[test]
    fn a_dragged_line_that_cannot_move_stays_where_it_is() {
        assert_eq!(dragged_break(&[3, 4], 3, 9, 20), None);
        assert_eq!(dragged_break(&[3, 8], 3, 3, 20), None);
    }
}

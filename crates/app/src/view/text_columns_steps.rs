use gpui_kit::*;
use zenkai_engine::{Delimiter, PreviewRow, Qualifier};

use super::Workspace;
use super::text_columns::{Phase, Session, Step};
use super::text_columns_model::{Control, Kind, first_control, propose_breaks};

fn sniff_delimiters(rows: &[PreviewRow]) -> Vec<Delimiter> {
    let mut counts = [
        (Delimiter::Semicolon, 0usize),
        (Delimiter::Comma, 0),
        (Delimiter::Tab, 0),
    ];
    let mut spaces = 0usize;
    for row in rows.iter().filter(|row| row.is_text) {
        for c in row.text.chars() {
            match c {
                ';' => counts[0].1 += 1,
                ',' => counts[1].1 += 1,
                '\t' => counts[2].1 += 1,
                ' ' => spaces += 1,
                _ => {}
            }
        }
    }
    let best = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
    if best == 0 {
        return Vec::new();
    }
    let mut found: Vec<Delimiter> = counts
        .into_iter()
        .filter(|(_, n)| *n == best)
        .map(|(delimiter, _)| delimiter)
        .collect();
    if spaces > best {
        found.push(Delimiter::Space);
    }
    found
}

impl Workspace {
    pub(super) fn text_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.advanced_open {
            return;
        }
        wizard.open_list = None;
        match wizard.step {
            Step::One => {
                if wizard.kind == Kind::Delimited && !wizard.delimiters_touched {
                    let found = sniff_delimiters(&wizard.preview.rows);
                    if !found.is_empty() {
                        wizard.separators.choose(&found);
                        wizard.delimiters_touched = true;
                    }
                }
                if wizard.kind == Kind::FixedWidth && !wizard.breaks_touched {
                    wizard.breaks = propose_breaks(&wizard.preview.longest_line);
                    wizard.selected_break = wizard.breaks.first().copied();
                }
                wizard.step = Step::Two;
                wizard.destination_error = None;
                let focus = wizard.focus_for(first_control(Step::Two, wizard.kind));
                window.focus(&focus, cx);
            }
            Step::Two => {
                wizard.step = Step::Three;
                wizard.destination_error = None;
                let focus = wizard.focus_for(first_control(Step::Three, wizard.kind));
                window.focus(&focus, cx);
            }
            Step::Three => {}
        }
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.advanced_open {
            return;
        }
        wizard.open_list = None;
        match wizard.step {
            Step::One => {}
            Step::Two => {
                wizard.step = Step::One;
                let focus = wizard.focus_for(first_control(Step::One, wizard.kind));
                window.focus(&focus, cx);
            }
            Step::Three => {
                wizard.step = Step::Two;
                let focus = wizard.focus_for(first_control(Step::Two, wizard.kind));
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn text_set_kind(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.step != Step::One {
            return;
        }
        let changed = wizard.kind != kind;
        if changed {
            wizard.kind = kind;
            wizard.destination_error = None;
        }
        let focus = wizard.focus_for(Control::Choice);
        window.focus(&focus, cx);
        cx.notify();
        if changed {
            self.refresh_text_preview(cx);
        }
    }

    pub(super) fn text_toggle_delimiter(&mut self, delimiter: Delimiter, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.separators.toggle(delimiter);
        if let Some(at) = group_position(delimiter) {
            wizard.delimiter_cursor = at;
        }
        wizard.delimiters_touched = true;
        wizard.destination_error = None;
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_toggle_consecutive(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.consecutive = !wizard.consecutive;
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_set_qualifier(&mut self, qualifier: Qualifier, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.qualifier = qualifier;
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_toggle_other(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.separators.other_on = !wizard.separators.other_on;
        wizard.delimiters_touched = true;
        if wizard.separators.other_on && wizard.separators.other.is_none() {
            let focus = wizard.other.focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
        self.refresh_text_preview(cx);
    }

    // Enter is the default button, or the button that has the focus; in the Other field it does
    // nothing, and the Destination field runs Finish through its own Enter event.
    pub(super) fn text_default(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        if wizard.other.focus_handle(cx).is_focused(window)
            || wizard.destination_text.focus_handle(cx).is_focused(window)
        {
            return;
        }
        let on_cancel = wizard.cancel_focus.is_focused(window);
        let on_back = wizard.back_focus.is_focused(window);
        let on_advanced = wizard.advanced_focus.is_focused(window);
        let on_finish = wizard.finish_focus.is_focused(window);
        let step = wizard.step;
        if on_cancel {
            self.close_text_columns(window, cx);
        } else if on_back {
            self.text_back(window, cx);
        } else if on_advanced {
            self.set_text_advanced(true, window, cx);
        } else if on_finish || step == Step::Three {
            self.text_finish(window, cx);
        } else {
            self.text_next(window, cx);
        }
    }

    // Arrows move the focus between the delimiter checkboxes and never change them.
    pub(super) fn text_focus_delimiter(
        &mut self,
        delta: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        let group = [
            wizard.tab_focus.clone(),
            wizard.semicolon_focus.clone(),
            wizard.comma_focus.clone(),
            wizard.space_focus.clone(),
        ];
        let Some(current) = group.iter().position(|handle| handle.is_focused(window)) else {
            cx.propagate();
            return;
        };
        let target = neighbour(current, delta, group.len());
        wizard.delimiter_cursor = target;
        window.focus(&group[target], cx);
        cx.notify();
    }
}

fn group_position(delimiter: Delimiter) -> Option<usize> {
    match delimiter {
        Delimiter::Tab => Some(0),
        Delimiter::Semicolon => Some(1),
        Delimiter::Comma => Some(2),
        Delimiter::Space => Some(3),
        Delimiter::Other(_) => None,
    }
}

fn neighbour(current: usize, delta: i32, count: usize) -> usize {
    (current as i32 + delta).clamp(0, count as i32 - 1) as usize
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Delimiter, PreviewRow};

    use super::{group_position, neighbour, sniff_delimiters};

    fn text(line: &str) -> PreviewRow {
        PreviewRow {
            text: line.to_string(),
            is_text: true,
            pieces: Vec::new(),
        }
    }

    #[test]
    fn arrows_move_the_focus_one_checkbox_and_stop_at_the_ends() {
        assert_eq!(neighbour(0, 1, 4), 1);
        assert_eq!(neighbour(3, -1, 4), 2);
        assert_eq!(neighbour(0, -1, 4), 0);
        assert_eq!(neighbour(3, 1, 4), 3);
    }

    #[test]
    fn the_checkbox_group_holds_four_delimiters_and_not_other() {
        assert_eq!(group_position(Delimiter::Tab), Some(0));
        assert_eq!(group_position(Delimiter::Space), Some(3));
        assert_eq!(group_position(Delimiter::Other('|')), None);
    }

    #[test]
    fn the_sniffer_picks_the_delimiter_that_appears_most() {
        let rows = [text("a;b;c"), text("d;e;f")];
        assert_eq!(sniff_delimiters(&rows), [Delimiter::Semicolon]);
        let rows = [text("a,b"), text("c,d")];
        assert_eq!(sniff_delimiters(&rows), [Delimiter::Comma]);
    }

    #[test]
    fn a_tie_checks_every_tied_delimiter_and_spaces_only_when_they_outnumber_them() {
        let tied = [text("a;b,c")];
        assert_eq!(
            sniff_delimiters(&tied),
            [Delimiter::Semicolon, Delimiter::Comma]
        );
        let spaced = [text("a b c d;e")];
        assert_eq!(
            sniff_delimiters(&spaced),
            [Delimiter::Semicolon, Delimiter::Space]
        );
    }

    #[test]
    fn no_delimiter_found_and_cells_that_are_not_text_choose_nothing() {
        assert!(sniff_delimiters(&[text("plain words here")]).is_empty());
        let number = PreviewRow {
            text: "1;2;3".to_string(),
            is_text: false,
            pieces: Vec::new(),
        };
        assert!(sniff_delimiters(&[number]).is_empty());
        assert!(sniff_delimiters(&[]).is_empty());
    }
}

use gpui_kit::*;
use zenkai_engine::{Delimiter, PreviewRow, Qualifier};

use super::Workspace;
use super::text_columns::{PREVIEW_ROWS, Phase, Session, Step};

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

fn propose_breaks(rows: &[PreviewRow]) -> Vec<u32> {
    let longest = rows
        .iter()
        .filter(|row| row.is_text)
        .map(|row| row.text.len())
        .max()
        .unwrap_or(0);
    let line = rows
        .iter()
        .filter(|row| row.is_text)
        .find(|row| row.text.len() == longest)
        .map(|row| row.text.as_str())
        .unwrap_or("");
    let chars: Vec<char> = line.chars().collect();
    let mut breaks = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == ' ' {
            let mut end = index;
            while end < chars.len() && chars[end] == ' ' {
                end += 1;
            }
            if end - index >= 2 && end < chars.len() {
                breaks.push(index as u32);
            }
            index = end;
        } else {
            index += 1;
        }
    }
    breaks
}

impl Workspace {
    pub(super) fn text_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.advanced_open {
            return;
        }
        match wizard.step {
            Step::One => {
                if wizard.delimited && !wizard.delimiters_touched {
                    let found = sniff_delimiters(&wizard.preview);
                    if !found.is_empty() {
                        wizard.tab = false;
                        wizard.semicolon = false;
                        wizard.comma = false;
                        wizard.space = false;
                        for delimiter in found {
                            match delimiter {
                                Delimiter::Tab => wizard.tab = true,
                                Delimiter::Semicolon => wizard.semicolon = true,
                                Delimiter::Comma => wizard.comma = true,
                                Delimiter::Space => wizard.space = true,
                                Delimiter::Other(_) => {}
                            }
                        }
                        wizard.delimiters_touched = true;
                    }
                }
                if !wizard.delimited && !wizard.breaks_touched {
                    wizard.breaks = propose_breaks(&wizard.preview);
                    wizard.selected_break = wizard.breaks.first().copied();
                }
                wizard.step = Step::Two;
                wizard.destination_error = None;
                let focus = if wizard.delimited {
                    wizard.tab_focus.clone()
                } else {
                    wizard.ruler_focus.clone()
                };
                window.focus(&focus, cx);
            }
            Step::Two => {
                wizard.step = Step::Three;
                wizard.destination_error = None;
                let focus = wizard.columns_focus.clone();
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
        match wizard.step {
            Step::One => {}
            Step::Two => {
                wizard.step = Step::One;
                let focus = wizard.choice_focus.clone();
                window.focus(&focus, cx);
            }
            Step::Three => {
                wizard.step = Step::Two;
                let focus = wizard.columns_focus.clone();
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn text_toggle_delimited(&mut self, delimited: bool, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.delimited == delimited {
            return;
        }
        wizard.delimited = delimited;
        wizard.destination_error = None;
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_toggle_delimiter(&mut self, delimiter: Delimiter, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        match delimiter {
            Delimiter::Tab => wizard.tab = !wizard.tab,
            Delimiter::Semicolon => wizard.semicolon = !wizard.semicolon,
            Delimiter::Comma => wizard.comma = !wizard.comma,
            Delimiter::Space => wizard.space = !wizard.space,
            Delimiter::Other(_) => wizard.other_on = !wizard.other_on,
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
        wizard.other_on = !wizard.other_on;
        wizard.delimiters_touched = true;
        if wizard.other_on && wizard.other_char.is_none() {
            let focus = wizard.other.focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn refresh_text_preview(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        if !wizard.origin.is_current(document) {
            return;
        }
        let Some(workbook) = document.workbook() else {
            return;
        };
        let job = wizard.job();
        match workbook.text_to_columns_preview(document.sheet, &job, PREVIEW_ROWS) {
            Ok(preview) => wizard.preview = preview,
            Err(error) => {
                tracing::warn!(%error, "Text to Columns preview failed");
                wizard.preview = Vec::new();
            }
        }
        let widest = wizard.widest();
        if widest > 0 {
            wizard.selected_column = wizard.selected_column.min(widest - 1);
        }
        cx.notify();
    }

    // Enter is always the default button, or the button that has the focus; in the Other and
    // Destination fields it does nothing.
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
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        let group = [
            &wizard.tab_focus,
            &wizard.semicolon_focus,
            &wizard.comma_focus,
            &wizard.space_focus,
            &wizard.other_check_focus,
        ];
        let Some(current) = group.iter().position(|handle| handle.is_focused(window)) else {
            cx.propagate();
            return;
        };
        let target = group[neighbour(current, delta, group.len())].clone();
        window.focus(&target, cx);
    }
}

fn neighbour(current: usize, delta: i32, count: usize) -> usize {
    (current as i32 + delta).clamp(0, count as i32 - 1) as usize
}

#[cfg(test)]
mod tests {
    use super::neighbour;

    #[test]
    fn arrows_move_the_focus_one_checkbox_and_stop_at_the_ends() {
        assert_eq!(neighbour(0, 1, 5), 1);
        assert_eq!(neighbour(3, -1, 5), 2);
        assert_eq!(neighbour(0, -1, 5), 0);
        assert_eq!(neighbour(4, 1, 5), 4);
    }
}

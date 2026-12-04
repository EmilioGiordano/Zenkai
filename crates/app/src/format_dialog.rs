use gpui_kit::base::{Selectable, h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;
use zenkai_engine::DateSystem;
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId};

use crate::format_alignment::AlignmentPane;
use crate::format_category::FormatCategory;
use crate::format_font::FontPane;
use crate::interface_scale::rem_px;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormatTab {
    Number,
    Alignment,
    Font,
}

impl FormatTab {
    // Excel's order.
    pub(crate) const ALL: [FormatTab; 3] =
        [FormatTab::Number, FormatTab::Alignment, FormatTab::Font];

    pub(crate) fn label(self) -> &'static str {
        match self {
            FormatTab::Number => t!("format.tab.number"),
            FormatTab::Alignment => t!("format.tab.alignment"),
            FormatTab::Font => t!("format.tab.font"),
        }
    }

    pub(crate) fn step(self, forward: bool) -> FormatTab {
        let at = FormatTab::ALL
            .iter()
            .position(|tab| *tab == self)
            .unwrap_or(0);
        let last = FormatTab::ALL.len() - 1;
        FormatTab::ALL[if forward {
            (at + 1) % FormatTab::ALL.len()
        } else {
            at.checked_sub(1).unwrap_or(last)
        }]
    }

    // The arrow keys on the tab strip stop at the ends; Ctrl+Tab wraps through `step`.
    pub(crate) fn step_within(self, forward: bool) -> FormatTab {
        let at = FormatTab::ALL
            .iter()
            .position(|tab| *tab == self)
            .unwrap_or(0);
        let next = if forward {
            (at + 1).min(FormatTab::ALL.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        FormatTab::ALL[next]
    }
}

pub(crate) struct FormatDialog {
    pub(crate) tab: FormatTab,
    pub(crate) code: Entity<InputState>,
    // The cell's own code, so OK writes the number format only when it was edited.
    pub(crate) code_original: String,
    pub(crate) sample: f64,
    // The sample is a serial of the workbook's date system when the code shows a date.
    pub(crate) date_system: DateSystem,
    // Every selected area: OK applies to all of them. The fields open from all of them, blank where they differ.
    pub(crate) areas: Vec<Range>,
    pub(crate) sheet: SheetId,
    pub(crate) generation: u64,
    pub(crate) focus: FocusHandle,
    pub(crate) number_tab_focus: FocusHandle,
    pub(crate) alignment_tab_focus: FocusHandle,
    pub(crate) font_tab_focus: FocusHandle,
    pub(crate) cancel_focus: FocusHandle,
    pub(crate) ok_focus: FocusHandle,
    pub(crate) font: FontPane,
    pub(crate) align: AlignmentPane,
    // Redraw the sample and the preview as the fields are typed; dropped with the dialog.
    pub(crate) _subscriptions: Vec<Subscription>,
}

impl FormatDialog {
    pub(crate) fn tab_focus(&self, tab: FormatTab) -> &FocusHandle {
        match tab {
            FormatTab::Number => &self.number_tab_focus,
            FormatTab::Alignment => &self.alignment_tab_focus,
            FormatTab::Font => &self.font_tab_focus,
        }
    }

    pub(crate) fn number_edited(&self, cx: &App) -> bool {
        self.code.read(cx).value().trim() != self.code_original.trim()
    }

    // Every tab stop of the tab shown, which Shift+Tab wraps around.
    pub(crate) fn tab_stops(&self) -> usize {
        match self.tab {
            FormatTab::Number => FormatCategory::ALL.len() + 4,
            FormatTab::Font => 9,
            // The dial and the Degrees field leave the order while Vertical text is
            // checked.
            FormatTab::Alignment => {
                if self.align.draft.stacked() {
                    8
                } else {
                    10
                }
            }
        }
    }
}

pub(crate) fn number_body(
    dialog: &FormatDialog,
    preview: String,
    on_category: impl Fn(&'static str, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let current = dialog.code.read(cx).value().to_string();
    let current_category = FormatCategory::of(&current);
    let categories = FormatCategory::ALL.map(|category| {
        let on_category = on_category.clone();
        let label = category.label();
        let selected = current_category == category;
        Button::new(label)
            .ghost()
            .label(if selected {
                format!("✓ {label}")
            } else {
                label.to_string()
            })
            .selected(selected)
            .on_click(move |_, window, cx| {
                if let Some(code) = category.start_code() {
                    on_category(code, window, cx);
                }
            })
    });
    h_flex()
        .gap_4()
        .items_start()
        .child(v_flex().w(rem_px(150.0)).gap_0p5().children(categories))
        .child(
            v_flex()
                .flex_1()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(t!("format.sample")),
                )
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .border_1()
                        .border_color(theme.border)
                        .rounded_md()
                        .child(preview),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(t!("format.type")),
                )
                .child(Input::new(&dialog.code)),
        )
}

pub(crate) fn current_category(dialog: &FormatDialog, cx: &App) -> FormatCategory {
    FormatCategory::of(&dialog.code.read(cx).value())
}

#[cfg(test)]
mod tests {
    use super::FormatTab;

    #[test]
    fn the_arrows_on_the_tab_strip_stop_at_the_ends_and_ctrl_tab_wraps() {
        let all = FormatTab::ALL;
        let (first, last) = (all[0], all[all.len() - 1]);
        assert_eq!(first.step_within(false), first);
        assert_eq!(last.step_within(true), last);
        assert_eq!(first.step_within(true), all[1]);
        assert_eq!(last.step_within(false), all[all.len() - 2]);
        assert_eq!(first.step(false), last);
        assert_eq!(last.step(true), first);
    }
}

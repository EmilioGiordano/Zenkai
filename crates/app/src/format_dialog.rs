use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::DateSystem;
use zenkai_i18n::t;
use zenkai_types::{Range, SheetId};

use crate::calm::{Calm, FieldMode, field_surface};
use crate::focus_ring::keyboard_focus;
use crate::format_alignment::AlignmentPane;
use crate::format_category::FormatCategory;
use crate::format_font::FontPane;
use crate::interface_scale::rem_px;
use crate::view::dialog_controls::announce_toggled;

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
    pub(crate) category_focuses: Vec<FocusHandle>,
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
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let calm = Calm::of(cx);
    let wash = calm.row_wash;
    let current = dialog.code.read(cx).value().to_string();
    let current_category = FormatCategory::of(&current);
    let categories = FormatCategory::ALL
        .into_iter()
        .enumerate()
        .zip(&dialog.category_focuses)
        .map(|((index, category), focus)| {
            let on_click_category = on_category.clone();
            let on_key_category = on_category.clone();
            let label = category.label();
            let selected = current_category == category;
            let ring = keyboard_focus(focus, window, cx);
            announce_toggled(
                h_flex()
                    .id(("format-category", index))
                    .track_focus(focus)
                    .role(Role::Button)
                    .aria_label(label),
                selected,
            )
                .h(rem_px(28.0))
                .flex_none()
                .px_2()
                .gap_2()
                .items_center()
                .rounded_sm()
                .text_sm()
                .text_color(calm.ink)
                .cursor_pointer()
                .when(selected, |row| {
                    row.bg(calm.secondary_active)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!selected, |row| row.hover(move |style| style.bg(wash)))
                .when(ring, |row| row.shadow(calm.inset_focus()))
                .on_click(move |_, window, cx| {
                    if let Some(code) = category.start_code() {
                        on_click_category(code, window, cx);
                    }
                })
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key.as_str() == "space" {
                        if let Some(code) = category.start_code() {
                            on_key_category(code, window, cx);
                        }
                        cx.stop_propagation();
                    }
                })
                .child(div().w(rem_px(14.0)).flex_none().children(
                    selected.then(|| Icon::new(IconName::Check).size_3p5().text_color(calm.ink)),
                ))
                .child(label)
        });
    let code_focused = dialog.code.focus_handle(cx).is_focused(window);
    h_flex()
        .gap_4()
        .items_start()
        .child(
            v_flex()
                .w(rem_px(160.0))
                .p_1()
                .gap_0p5()
                .rounded_md()
                .border_1()
                .border_color(calm.hairline)
                .bg(calm.field_bg)
                .children(categories),
        )
        .child(
            v_flex()
                .flex_1()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .text_color(calm.muted_text)
                        .child(t!("format.sample")),
                )
                .child(
                    div()
                        .px_2()
                        .py_1p5()
                        .border_1()
                        .border_color(calm.hairline)
                        .rounded_md()
                        .bg(calm.field_bg)
                        .text_sm()
                        .text_color(calm.ink)
                        .child(preview),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(calm.muted_text)
                        .child(t!("format.type")),
                )
                .child(
                    field_surface(
                        div()
                            .id("format-code")
                            .h(rem_px(32.0))
                            .px(rem_px(8.0))
                            .flex()
                            .items_center(),
                        &calm,
                        FieldMode::of(code_focused, false),
                    )
                    .child(
                        Input::new(&dialog.code)
                            .px_0()
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .aria_label(t!("format.type")),
                    ),
                ),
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

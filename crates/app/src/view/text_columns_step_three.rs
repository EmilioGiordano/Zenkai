use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::{Phase, Wizard, absolute};
use super::text_columns_table::format_name;
use super::text_columns_widgets::{
    FieldState, FieldWidth, SECTION_GAP, TEXT_CONTRAST, field_row, lead, legend, section_divider,
};
use crate::calm::Calm;
use crate::contrast::readable;
use crate::interface_scale::rem_px;

impl Workspace {
    pub(super) fn render_text_step_three(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let calm = Calm::of(theme, cx);
        v_flex()
            .gap(rem_px(SECTION_GAP))
            .child(lead(t!("ttc.step3.select"), &calm))
            .child(self.render_text_format_group(wizard, window, cx))
            .children(section_divider(&calm))
            .child(self.render_text_columns_list(wizard, window, cx))
            .child(self.render_text_destination(wizard, window, cx))
            .when(wizard.extra_columns(), |step| {
                step.child(
                    div()
                        .text_xs()
                        .text_color(calm.muted_text)
                        .child(t!("ttc.format.extra_columns")),
                )
            })
            .into_any_element()
    }

    fn render_text_columns_list(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let calm = Calm::of(theme, cx);
        let table = self.text_table(wizard, true, window, cx);
        let headers = self.text_table_headers(wizard, window, cx);
        let frame = self.text_table_frame(
            &wizard.columns_scroll,
            ("ttc-columns", "ttc-columns-thumb"),
            (Some(headers), table),
            |region| {
                region
                    .key_context("TextColumnsColumns")
                    .track_focus(&wizard.columns_focus)
                    .role(Role::ListBox)
                    .aria_label(t!("ttc.step3.columns_name"))
            },
            cx,
        );
        v_flex()
            .gap_1()
            .p(rem_px(8.0))
            .rounded_md()
            .border_1()
            .border_color(calm.hairline)
            .child(legend(t!("ttc.step3.columns_name"), &calm))
            .child(frame)
            .child(
                div()
                    .id("ttc-column-of")
                    .role(Role::Status)
                    .text_xs()
                    .text_color(calm.muted_text)
                    .child(column_line(wizard)),
            )
            .when(wizard.all_skipped, |columns| {
                columns.child(
                    div()
                        .text_sm()
                        .text_color(readable(
                            theme.danger,
                            theme.popover,
                            theme.foreground,
                            TEXT_CONTRAST,
                        ))
                        .id("ttc-all-skipped")
                        .role(Role::Alert)
                        .child(t!("ttc.format.all_skipped")),
                )
            })
            .into_any_element()
    }

    fn render_text_destination(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let calm = Calm::of(theme, cx);
        let note = match (&wizard.destination_error, &wizard.destination_valid) {
            (Some(error), _) => h_flex()
                .id("ttc-destination-error")
                .role(Role::Alert)
                .gap(rem_px(7.0))
                .text_sm()
                .text_color(readable(
                    theme.danger,
                    theme.popover,
                    theme.foreground,
                    TEXT_CONTRAST,
                ))
                .child(Icon::new(IconName::CircleX).size_3p5().flex_none().mt_0p5())
                .child(div().flex_1().min_w_0().child(error.clone())),
            (None, Some(dest)) if *dest != absolute(wizard.source.start) => h_flex()
                .id("ttc-destination-note")
                .text_xs()
                .text_color(calm.muted_text)
                .child(t!("ttc.dest.valid", dest = dest)),
            _ => h_flex()
                .id("ttc-destination-note")
                .text_xs()
                .text_color(calm.muted_text)
                .child(t!("ttc.dest.default")),
        };
        v_flex()
            .gap_1()
            .child(field_row(
                t!("ttc.destination"),
                &wizard.destination_text,
                (
                    FieldWidth::Fill,
                    if wizard.destination_error.is_some() {
                        FieldState::Invalid
                    } else if wizard.phase != Phase::Editing {
                        FieldState::Disabled
                    } else {
                        FieldState::Editable
                    },
                ),
                window,
                cx,
            ))
            .child(note)
            .into_any_element()
    }
}

pub(super) fn column_line(wizard: &Wizard) -> String {
    t!(
        "ttc.step3.column_of",
        n = wizard.selected_column + 1,
        total = wizard.shown_columns().max(1),
        format = format_name(wizard, wizard.selected_column)
    )
    .to_string()
}

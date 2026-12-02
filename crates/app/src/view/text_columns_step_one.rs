use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::Wizard;
use super::text_columns_widgets::{muted, radio_row};
use crate::actions::{TextToColumnsDelimited, TextToColumnsFixed};

impl Workspace {
    pub(super) fn render_text_step_one(
        &self,
        wizard: &Wizard,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .gap_2()
            .child(div().text_sm().child(t!("ttc.step1.question")))
            .child(
                div()
                    .text_xs()
                    .text_color(muted(theme))
                    .child(t!("ttc.step1.original_type")),
            )
            .child(
                div()
                    .id("ttc-original-type")
                    .role(Role::RadioGroup)
                    .aria_label(t!("ttc.step1.original_type"))
                    .child(radio_row(
                        "ttc-delimited",
                        &wizard.choice_focus,
                        wizard.delimited,
                        (t!("ttc.step1.delimited"), t!("ttc.step1.delimited.desc")),
                        (window, theme),
                        || Box::new(TextToColumnsDelimited),
                    ))
                    .child(radio_row(
                        "ttc-fixed",
                        &wizard.tab_focus,
                        !wizard.delimited,
                        (t!("ttc.step1.fixed"), t!("ttc.step1.fixed.desc")),
                        (window, theme),
                        || Box::new(TextToColumnsFixed),
                    )),
            )
            .child(self.render_text_preview(wizard, cx))
            .into_any_element()
    }
}

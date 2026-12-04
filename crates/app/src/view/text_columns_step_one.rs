use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use zenkai_i18n::t;

use super::Workspace;
use super::text_columns::Wizard;
use super::text_columns_model::Kind;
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
        let delimited = wizard.kind == Kind::Delimited;
        let delimited_focus = wizard.choice_focus.clone().tab_stop(delimited);
        let fixed_focus = wizard.fixed_focus.clone().tab_stop(!delimited);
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
                    .on_key_down(|event: &KeyDownEvent, window, cx| {
                        let action: Box<dyn Action> = match event.keystroke.key.as_str() {
                            "up" | "left" => Box::new(TextToColumnsDelimited),
                            "down" | "right" => Box::new(TextToColumnsFixed),
                            _ => return,
                        };
                        window.dispatch_action(action, cx);
                        cx.stop_propagation();
                    })
                    .child(radio_row(
                        "ttc-delimited",
                        &delimited_focus,
                        delimited,
                        (t!("ttc.step1.delimited"), t!("ttc.step1.delimited.desc")),
                        (window, theme, cx),
                        || Box::new(TextToColumnsDelimited),
                    ))
                    .child(radio_row(
                        "ttc-fixed",
                        &fixed_focus,
                        !delimited,
                        (t!("ttc.step1.fixed"), t!("ttc.step1.fixed.desc")),
                        (window, theme, cx),
                        || Box::new(TextToColumnsFixed),
                    )),
            )
            .child(self.render_text_preview(wizard, window, cx))
            .into_any_element()
    }
}

use gpui_kit::InteractiveElement;
use gpui_kit::*;

use super::Workspace;
use crate::actions::{
    ApplyCondFmt, CancelCondFmt, ClearCondRules, CloseCondFmt, CondBetween, CondDuplicates,
    CondEqual, CondFmtPresetDown, CondFmtPresetUp, CondFmtToggleUnique, CondGreaterThan,
    CondLessThan, CondTextContains, ConfirmClearCondRules,
};
use crate::condfmt::RuleKind;

impl Workspace {
    pub(super) fn with_condfmt_actions<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        root.on_action(cx.listener(|this, _: &CondGreaterThan, window, cx| {
            this.open_condfmt(RuleKind::GreaterThan, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CondLessThan, window, cx| {
            this.open_condfmt(RuleKind::LessThan, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CondBetween, window, cx| {
            this.open_condfmt(RuleKind::Between, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CondEqual, window, cx| {
            this.open_condfmt(RuleKind::EqualTo, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CondTextContains, window, cx| {
            this.open_condfmt(RuleKind::TextContains, window, cx);
        }))
        .on_action(cx.listener(|this, _: &CondDuplicates, window, cx| {
            this.open_condfmt(RuleKind::Duplicates, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ClearCondRules, window, cx| {
            this.open_clear_condfmt(window, cx);
        }))
        .on_action(cx.listener(|this, _: &CancelCondFmt, window, cx| {
            this.cancel_condfmt(window, cx);
        }))
        .on_action(cx.listener(|this, _: &CloseCondFmt, window, cx| {
            this.close_condfmt(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ApplyCondFmt, window, cx| {
            this.apply_condfmt(window, cx);
        }))
        .on_action(cx.listener(|this, _: &CondFmtPresetUp, _, cx| {
            this.step_condfmt_preset(-1, cx);
        }))
        .on_action(cx.listener(|this, _: &CondFmtPresetDown, _, cx| {
            this.step_condfmt_preset(1, cx);
        }))
        .on_action(cx.listener(|this, _: &CondFmtToggleUnique, _, cx| {
            this.toggle_condfmt_unique(cx);
        }))
        .on_action(cx.listener(|this, _: &ConfirmClearCondRules, window, cx| {
            this.confirm_clear_condfmt(window, cx);
        }))
    }
}

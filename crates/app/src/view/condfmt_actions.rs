use gpui_kit::*;

use super::Workspace;
use super::condfmt_combo::ListMove;
use crate::actions::{
    ApplyCondFmt, CancelCondFmt, ClearCondRules, CloseCondFmt, CloseCondFmtList, CondBetween,
    CondDuplicates, CondEqual, CondFmtListDown, CondFmtListFirst, CondFmtListLast, CondFmtListUp,
    CondGreaterThan, CondLessThan, CondTextContains, ConfirmClearCondRules, OpenCondFmtList,
    PickCondFmtListItem,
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
        .on_action(cx.listener(|this, _: &OpenCondFmtList, window, cx| {
            this.open_condfmt_list(window, cx);
        }))
        .on_action(cx.listener(|this, _: &CloseCondFmtList, _, cx| {
            this.close_condfmt_list(cx);
        }))
        .on_action(cx.listener(|this, _: &CondFmtListUp, _, cx| {
            this.move_condfmt_list(ListMove::Up, cx);
        }))
        .on_action(cx.listener(|this, _: &CondFmtListDown, _, cx| {
            this.move_condfmt_list(ListMove::Down, cx);
        }))
        .on_action(cx.listener(|this, _: &CondFmtListFirst, _, cx| {
            this.move_condfmt_list(ListMove::First, cx);
        }))
        .on_action(cx.listener(|this, _: &CondFmtListLast, _, cx| {
            this.move_condfmt_list(ListMove::Last, cx);
        }))
        .on_action(cx.listener(|this, _: &PickCondFmtListItem, window, cx| {
            this.pick_condfmt_highlighted(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ConfirmClearCondRules, window, cx| {
            this.confirm_clear_condfmt(window, cx);
        }))
    }
}

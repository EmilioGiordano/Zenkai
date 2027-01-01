use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use zenkai_agent::tools::{shown_entry, shown_text};
use zenkai_engine::{EngineError, Workbook};
use zenkai_grid::PENDING_COLOR;
use zenkai_i18n::t;
use zenkai_types::{CellRef, Range, SheetId, WorkbookId};

use super::dialog_button::{ButtonLook, bar_button, click_button, in_place, with_shortcut_tip};
use super::{Severity, Workspace};
use crate::actions::*;
use crate::agent_review::{Batch, CaughtUp, Written};
use crate::calm::Calm;
use crate::interface_scale::rem_px;
use crate::keymap;

const POPOVER_WIDTH: f32 = 300.0;
const POPOVER_PADDING: f32 = 12.0;
const POPOVER_RADIUS: f32 = 8.0;
const BAR_RADIUS: f32 = 8.0;
const AMBER_BAR: f32 = 4.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Resolution {
    Keep,
    Reject,
}

pub(super) struct AgentWrite {
    pub id: WorkbookId,
    pub generation: u64,
    pub agent: String,
    pub description: String,
    pub sheet_name: String,
}

fn shown_input(input: &str) -> String {
    if input.is_empty() {
        t!("review.empty").to_string()
    } else {
        shown_entry(input)
    }
}

impl Workspace {
    pub(super) fn record_agent_review(
        &mut self,
        write: AgentWrite,
        written: Written,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self
            .documents
            .get_mut(write.id)
            .filter(|document| document.is_current(write.generation))
        else {
            return;
        };
        let dropped =
            document
                .review
                .record(write.agent, write.sheet_name, write.description, written);
        self.tell_changes_kept(dropped, cx);
        self.sync_review_marks(cx);
        self.flush_edits(write.id, cx);
    }

    pub(super) fn review_caught_up(&mut self, caught_up: CaughtUp, cx: &mut Context<Self>) {
        let CaughtUp { lost, replaced, .. } = caught_up;
        cx.background_executor()
            .spawn(async move { drop(replaced) })
            .detach();
        self.tell_changes_kept(lost, cx);
    }

    fn tell_changes_kept(&mut self, count: usize, cx: &mut Context<Self>) {
        if count > 0 {
            self.notify(
                Severity::Info,
                t!("notice.agent_changes_kept", count = count),
                cx,
            );
        }
    }

    pub(super) fn sync_review_marks(&mut self, cx: &mut Context<Self>) {
        let marks = self
            .documents
            .active()
            .map(|document| document.review.marks(document.sheet))
            .unwrap_or_default();
        self.grid
            .update(cx, |grid, cx| grid.set_review_marks(marks, cx));
        cx.notify();
    }

    pub(super) fn follow_review(&mut self, cx: &mut Context<Self>) {
        let active = self.grid.read(cx).selection().active;
        let Some(document) = self.documents.active_mut() else {
            return;
        };
        if document.review.is_empty() {
            return;
        }
        let cell = CellRef {
            sheet: document.sheet,
            pos: active,
        };
        document.review.follow(cell);
        cx.notify();
    }

    // An edit of what the user enters or pastes, which settles the changes of agents in the areas
    // it returns, the ones it wrote: those of the cells that are there when it runs, which edits
    // before it may have moved.
    pub(super) fn edit_over(
        &mut self,
        sheet: SheetId,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Workbook, SheetId) -> Result<Vec<Range>, EngineError> + Send + 'static,
    ) -> bool {
        self.edit_on(sheet, window, cx, move |workbook, sheet| {
            let written = edit(workbook, sheet)?;
            workbook.log_overwritten(sheet, written);
            Ok(())
        })
    }

    // Find stays open beside the grid while the user works, as in Excel, so it refuses nothing.
    fn refuse_review_while_typing(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.typing_outside_find(cx) {
            return false;
        }
        let pending = self
            .documents
            .active()
            .is_some_and(|document| !document.review.is_empty());
        if pending {
            self.notify(Severity::Warning, t!("notice.review_while_typing"), cx);
        }
        true
    }

    // Until the edits that wait have run a mark may be where its cell was, and a reject among
    // them would write over what was kept. Reject all may wait with them: it follows its cells.
    fn refuse_review_while_calculating(&mut self, cx: &mut Context<Self>) -> bool {
        let calculating = self
            .documents
            .active()
            .is_some_and(|document| !document.review.is_empty() && document.has_pending());
        if calculating {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
        }
        calculating
    }

    pub(super) fn step_review(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_review_while_typing(cx) {
            return;
        }
        let active = self.grid.read(cx).selection().active;
        let Some(document) = self.documents.active_mut() else {
            return;
        };
        let at_cursor = document.review.cursor_cell()
            == Some(CellRef {
                sheet: document.sheet,
                pos: active,
            });
        let target = if at_cursor {
            document.review.step(forward)
        } else {
            document.review.cursor_cell()
        };
        let Some(target) = target else {
            return;
        };
        if target.sheet != document.sheet && !self.show_sheet(target.sheet, window, cx) {
            return;
        }
        self.grid
            .update(cx, |grid, cx| grid.select(target.pos, target.pos, cx));
        cx.notify();
    }

    fn resolve_review_cell(
        &mut self,
        resolution: Resolution,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_review_while_typing(cx) || self.refuse_review_while_calculating(cx) {
            return;
        }
        let active = self.grid.read(cx).selection().active;
        let Some(document) = self.documents.active_mut() else {
            return;
        };
        let cell = CellRef {
            sheet: document.sheet,
            pos: active,
        };
        let Some(changes) = document.review.change_at(cell) else {
            return;
        };
        // Several cells can leave at once, and the next one is the first after them.
        if let Some(first) = changes.cells().first() {
            document.review.follow(first.cell);
        }
        match resolution {
            Resolution::Keep => {
                document.review.keep(cell);
                self.sync_review_marks(cx);
                self.release_review_focus(window, cx);
            }
            Resolution::Reject => self.reject_changes(changes, window, cx),
        }
    }

    fn resolve_all_review(
        &mut self,
        resolution: Resolution,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_review_while_typing(cx) {
            return;
        }
        if resolution == Resolution::Keep && self.refuse_review_while_calculating(cx) {
            return;
        }
        let Some(document) = self.documents.active_mut() else {
            return;
        };
        match resolution {
            Resolution::Keep => {
                document.review.keep_all();
                self.sync_review_marks(cx);
                self.release_review_focus(window, cx);
            }
            Resolution::Reject => {
                if let Some(changes) = document.review.current().cloned() {
                    self.reject_changes(changes, window, cx);
                }
            }
        }
    }

    // The changes stay in the review until the batch that writes them back ends, so a reject
    // that cannot run, or that the engine refuses, loses none.
    fn reject_changes(&mut self, changes: Batch, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuse_during_goal_seek_preview(cx) {
            return;
        }
        if let Some(document) = self.documents.active_mut() {
            document.review.read_every_cell_next();
        }
        let queued = self.edit(window, cx, move |workbook| changes.reject(workbook));
        if !queued && self.editing_blocked() {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
        }
    }

    // A button of the bar that held the focus goes away with the bar; the grid takes it.
    pub(super) fn release_review_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self
            .documents
            .active()
            .is_some_and(|document| document.review.current().is_some());
        if !shown && self.review_focus.contains_focused(window, cx) {
            window.focus(&self.grid.focus_handle(cx), cx);
        }
    }

    pub(super) fn keep_review_cell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.resolve_review_cell(Resolution::Keep, window, cx)
    }

    pub(super) fn reject_review_cell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.resolve_review_cell(Resolution::Reject, window, cx)
    }

    pub(super) fn keep_all_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.resolve_all_review(Resolution::Keep, window, cx)
    }

    pub(super) fn reject_all_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.resolve_all_review(Resolution::Reject, window, cx)
    }

    pub(super) fn render_agent_review(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let document = self.documents.active()?;
        let batch = document.review.current()?;
        let position = document.review.position()?;
        let total = batch.cells().len();
        let writes = document.review.batch_count();
        let progress = if writes > 1 {
            t!(
                "review.progress_waiting",
                position = position,
                total = total,
                writes = writes
            )
        } else {
            t!("review.progress", position = position, total = total)
        };
        let headline = t!(
            "review.headline",
            count = total,
            agent = batch.agent,
            sheet = shown_text(&batch.sheet_name)
        );
        let undo_hint = t!("review.undo_hint", description = batch.description);
        let calm = Calm::of(cx);
        let amber: Hsla = rgb(PENDING_COLOR).into();
        let previous = bar_button(
            "review-previous",
            keymap::labeled(cx, t!("review.previous"), &PreviousAgentChange),
            ButtonLook::Compact,
            window,
            cx,
            || Box::new(PreviousAgentChange),
        );
        let next = bar_button(
            "review-next",
            keymap::labeled(cx, t!("review.next"), &NextAgentChange),
            ButtonLook::Compact,
            window,
            cx,
            || Box::new(NextAgentChange),
        );
        let reject_all = bar_button(
            "review-reject-all",
            keymap::labeled(cx, t!("review.reject_all"), &RejectAllAgentChanges),
            ButtonLook::Compact,
            window,
            cx,
            || Box::new(RejectAllAgentChanges),
        );
        let keep_all = bar_button(
            "review-keep-all",
            keymap::labeled(cx, t!("review.keep_all"), &KeepAllAgentChanges),
            ButtonLook::CompactPrimaryOnWash,
            window,
            cx,
            || Box::new(KeepAllAgentChanges),
        );
        let bar = h_flex().id("agent-review");
        Some(
            in_place(bar)
                .role(Role::Region)
                .aria_label(t!("review.region"))
                .track_focus(&self.review_focus)
                .mx_3()
                .mt_2()
                .rounded(rem_px(BAR_RADIUS))
                .overflow_hidden()
                .border_1()
                .border_color(calm.hairline)
                .bg(calm.row_wash)
                .text_color(calm.ink)
                .child(
                    div()
                        .debug_selector(|| "review-amber".to_string())
                        .w(px(AMBER_BAR))
                        .flex_none()
                        .self_stretch()
                        .bg(amber),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(headline))
                                .child(
                                    div().text_sm().text_color(calm.muted_text).child(undo_hint),
                                ),
                        )
                        .child(div().text_sm().text_color(calm.muted_text).child(progress))
                        .child(previous)
                        .child(next)
                        .child(reject_all)
                        .child(keep_all),
                ),
        )
    }

    pub(super) fn render_review_popover(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let document = self.documents.active()?;
        if self.user_is_editing(cx) {
            return None;
        }
        let grid = self.grid.read(cx);
        let cell = CellRef {
            sheet: document.sheet,
            pos: grid.selection().active,
        };
        let (batch, change) = document.review.find(cell)?;
        let corner = grid.active_cell_corner()?;
        let agent = batch.agent.clone();
        let calm = Calm::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let reject = with_shortcut_tip(
            click_button(
                "review-reject",
                keymap::labeled(cx, t!("review.reject"), &RejectAgentChange),
                ButtonLook::Compact,
                &calm,
                || Box::new(RejectAgentChange),
            ),
            t!("review.reject"),
            &RejectAgentChange,
            cx,
        );
        let keep = with_shortcut_tip(
            click_button(
                "review-keep",
                keymap::labeled(cx, t!("review.keep"), &KeepAgentChange),
                ButtonLook::CompactPrimary,
                &calm,
                || Box::new(KeepAgentChange),
            ),
            t!("review.keep"),
            &KeepAgentChange,
            cx,
        );
        Some(
            calm.float(v_flex().id("review-popover"), POPOVER_RADIUS)
                .occlude()
                .role(Role::Dialog)
                .aria_label(t!("review.popover", cell = cell.pos))
                .absolute()
                .left(corner.x)
                .top(corner.y + px(2.0))
                .w(rem_px(POPOVER_WIDTH))
                .p(rem_px(POPOVER_PADDING))
                .gap_2()
                .child(div().text_xs().text_color(calm.muted_text).child(t!(
                    "review.changed_by",
                    cell = cell.pos,
                    agent = agent
                )))
                .child(
                    v_flex()
                        .gap_1()
                        .font_family(mono)
                        .text_sm()
                        .child(
                            div()
                                .text_color(calm.muted_text)
                                .line_through()
                                .child(t!("review.was", value = shown_input(&change.old))),
                        )
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(t!("review.now", value = shown_input(&change.new))),
                        ),
                )
                .child(h_flex().justify_end().gap_2().child(reject).child(keep)),
        )
    }
}

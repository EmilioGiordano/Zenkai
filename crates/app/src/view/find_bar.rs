use std::sync::atomic::Ordering;

use gpui_kit::component::input::{InputEvent, InputState, Position};
use gpui_kit::*;
use zenkai_types::WorkbookId;

use super::Workspace;
use crate::actions::{
    CancelFind, CloseFind, Find, FindAll, FindNext, FindPrevious, FocusNextControl,
    FocusPreviousControl, Replace, ReplaceAllMatches, ReplaceMatch, ToggleFindOptions,
};
use crate::find::{
    Direction, FindBar, FindCombo, FindFocus, Job, Message, Mode, OpenList, OptionsRow,
};

#[derive(Clone, Copy)]
pub(super) enum ListMove {
    Up,
    Down,
    First,
    Last,
}

impl Workspace {
    pub(super) fn find_bar(&self) -> Option<&FindBar> {
        self.documents.active()?.find.as_ref()
    }

    pub(super) fn find_bar_mut(&mut self) -> Option<&mut FindBar> {
        self.documents.active_mut()?.find.as_mut()
    }

    // The bar while no job runs: a running job locks every option.
    fn idle_find_bar_mut(&mut self) -> Option<&mut FindBar> {
        self.find_bar_mut()
            .filter(|bar| bar.job.running().is_none())
    }

    pub(super) fn forget_find_results(&mut self) {
        if let Some(bar) = self.find_bar_mut() {
            bar.results = None;
        }
    }

    pub(super) fn a_modal_is_open(&self) -> bool {
        self.prompts.blocks_input() || self.paste_special.is_some() || self.another_dialog_is_open()
    }

    // Every option change and a new query make the results stale, and the scope pinned by them.
    fn forget_find_outcome(bar: &mut FindBar) {
        bar.results = None;
        bar.message = Message::None;
    }

    // An edit batch of `id` ended: its matches may be gone, shown or not.
    pub(super) fn forget_find_results_of(&mut self, id: WorkbookId) {
        if let Some(bar) = self
            .documents
            .get_mut(id)
            .and_then(|document| document.find.as_mut())
        {
            bar.results = None;
        }
    }

    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.a_modal_is_open() {
            return;
        }
        self.palette = None;
        self.revert_theme_preview(cx);
        if self.find_in_text(false, window, cx) {
            return;
        }
        if self.forward_to_pdf(window, cx, |view, window, cx| view.open_find(window, cx)) {
            return;
        }
        self.show_find_bar(Mode::Find, window, cx);
    }

    pub(super) fn open_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.a_modal_is_open() {
            return;
        }
        self.palette = None;
        self.revert_theme_preview(cx);
        if self.find_in_text(true, window, cx) {
            return;
        }
        if self.forward_to_pdf(window, cx, |view, window, cx| view.open_find(window, cx)) {
            return;
        }
        self.show_find_bar(Mode::Replace, window, cx);
    }

    // Ctrl+H adds the Replace row; it stays until the bar closes, as Ctrl+F does not take it away.
    fn show_find_bar(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_note_hover(cx);
        let Some(document) = self.documents.active() else {
            return;
        };
        // While a job runs the fields are locked and Cancel has the focus; Esc must still reach it.
        if document
            .find
            .as_ref()
            .is_some_and(|bar| bar.job.running().is_some())
        {
            return;
        }
        if document.find.is_none() {
            let bar = self.new_find_bar(mode, window, cx);
            if let Some(document) = self.documents.active_mut() {
                document.find = Some(bar);
            }
            self.reveal_active_after_resize(window, cx);
        }
        let Some(bar) = self.find_bar_mut() else {
            return;
        };
        if bar.mode == Mode::Find && mode == Mode::Replace {
            bar.mode = Mode::Replace;
            bar.open_list = None;
            self.reveal_active_after_resize(window, cx);
        }
        self.focus_find_field(window, cx);
        cx.notify();
    }

    fn new_find_bar(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) -> FindBar {
        let input = cx.new(|cx| InputState::new(window, cx));
        let replace = cx.new(|cx| InputState::new(window, cx));
        let subscriptions =
            [&input, &replace].map(|field| cx.subscribe_in(field, window, Self::on_find_event));
        FindBar {
            input,
            replace,
            mode,
            options: self.find_memory.options,
            row: self.find_memory.row,
            open_list: None,
            results: None,
            message: Message::None,
            job: Job::Idle,
            focus: FindFocus::new(cx),
            _subscriptions: subscriptions,
        }
    }

    // Find what takes the focus with its text selected, so typing replaces the old query.
    pub(super) fn focus_find_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.find_bar().map(|bar| bar.input.clone()) else {
            return;
        };
        input.update(cx, |state, cx| {
            state.select_all(window, cx);
            state.focus(window, cx);
        });
    }

    // After a job Find what gets the focus back with the caret at the end, as Excel leaves it.
    pub(super) fn return_to_find_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.find_bar().map(|bar| bar.input.clone()) else {
            return;
        };
        input.update(cx, |state, cx| {
            state.set_cursor_position(Position::new(0, u32::MAX), window, cx)
        });
    }

    // Esc closes an open list first, then cancels a running job, and only then the bar.
    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.find_bar_mut() else {
            return;
        };
        if bar.open_list.take().is_some() {
            cx.notify();
            return;
        }
        if let Some(running) = bar.job.running() {
            running.cancel.store(true, Ordering::Relaxed);
            return;
        }
        if let Some(document) = self.documents.active_mut() {
            document.find = None;
        }
        self.reveal_active_after_resize(window, cx);
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn cancel_find_job(&mut self) {
        if let Some(running) = self.find_bar().and_then(|bar| bar.job.running()) {
            running.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn on_find_event(
        &mut self,
        field: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::PressEnter { shift, .. } => {
                let direction = if *shift {
                    Direction::Previous
                } else {
                    Direction::Next
                };
                self.find_step(direction, window, cx);
            }
            // The buttons that need a query are drawn from its text; an empty query goes back
            // to asking for one.
            InputEvent::Change => {
                if let Some(bar) = self.find_bar_mut()
                    && bar.input == *field
                    && bar.input.read(cx).value().is_empty()
                {
                    Self::forget_find_outcome(bar);
                }
                cx.notify();
            }
            InputEvent::Focus | InputEvent::Blur => {}
        }
    }

    fn remember_find_options(&mut self) {
        if let Some((options, row)) = self.find_bar().map(|bar| (bar.options, bar.row)) {
            self.find_memory.options = options;
            self.find_memory.row = row;
        }
    }

    pub(super) fn toggle_find_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bar) = self.idle_find_bar_mut() else {
            return;
        };
        bar.row = match bar.row {
            OptionsRow::Collapsed => OptionsRow::Expanded,
            OptionsRow::Expanded => OptionsRow::Collapsed,
        };
        bar.open_list = None;
        self.remember_find_options();
        self.reveal_active_after_resize(window, cx);
        cx.notify();
    }

    pub(super) fn toggle_find_case(&mut self, cx: &mut Context<Self>) {
        let Some(bar) = self.idle_find_bar_mut() else {
            return;
        };
        bar.toggle_case();
        bar.open_list = None;
        Self::forget_find_outcome(bar);
        self.remember_find_options();
        cx.notify();
    }

    pub(super) fn toggle_find_extent(&mut self, cx: &mut Context<Self>) {
        let Some(bar) = self.idle_find_bar_mut() else {
            return;
        };
        bar.toggle_extent();
        bar.open_list = None;
        Self::forget_find_outcome(bar);
        self.remember_find_options();
        cx.notify();
    }

    pub(super) fn toggle_find_list(
        &mut self,
        combo: FindCombo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = self.idle_find_bar_mut() else {
            return;
        };
        window.focus(find_combo_focus(bar, combo), cx);
        let closing = bar.open_list.is_some_and(|open| open.combo == combo);
        let highlighted = combo.selected(&bar.options, bar.mode);
        bar.open_list = (!closing).then_some(OpenList { combo, highlighted });
        cx.notify();
    }

    pub(super) fn close_find_list(&mut self, cx: &mut Context<Self>) {
        if let Some(bar) = self.find_bar_mut()
            && bar.open_list.take().is_some()
        {
            cx.notify();
        }
    }

    pub(super) fn move_find_list(&mut self, movement: ListMove, cx: &mut Context<Self>) {
        let Some(open) = self
            .idle_find_bar_mut()
            .and_then(|bar| bar.open_list.as_mut())
        else {
            return;
        };
        let last = open.combo.labels().len() - 1;
        open.highlighted = match movement {
            ListMove::Up => open.highlighted.saturating_sub(1),
            ListMove::Down => (open.highlighted + 1).min(last),
            ListMove::First => 0,
            ListMove::Last => last,
        };
        cx.notify();
    }

    pub(super) fn pick_find_item(
        &mut self,
        combo: FindCombo,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = self.idle_find_bar_mut() else {
            return;
        };
        combo.pick(&mut bar.options, index);
        bar.open_list = None;
        Self::forget_find_outcome(bar);
        window.focus(find_combo_focus(bar, combo), cx);
        self.remember_find_options();
        cx.notify();
    }

    pub(super) fn cycle_find_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = self
            .find_bar()
            .and_then(|bar| self.find_list_height(bar, window))
            .is_some();
        let Some(document) = self.documents.active_mut() else {
            return;
        };
        let read_only = document.read_only;
        let Some(bar) = document.find.as_mut() else {
            return;
        };
        bar.open_list = None;
        let has_query = !bar.input.read(cx).value().is_empty();
        let stops = bar.tab_stops(has_query, read_only, list);
        let focus = bar.focus.bar.clone();
        crate::dialog_focus::cycle(&focus, stops, forward, window, cx);
        cx.notify();
    }

    // The grid keeps the active cell in sight when the bar above it changes height. Two frames
    // on: the first draws the bar at its new height, the second lays the grid out under it.
    fn reveal_active_after_resize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |this, _, cx| {
                let grid = this.grid.read(cx);
                if grid.selected_areas().len() > 1 {
                    return;
                }
                let selection = grid.selection();
                this.grid.update(cx, |grid, cx| {
                    grid.select(selection.active, selection.corner, cx)
                });
            });
        });
    }

    pub(super) fn with_find_actions<E: InteractiveElement>(root: E, cx: &mut Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &Find, window, cx| this.open_find(window, cx)))
            .on_action(cx.listener(|this, _: &Replace, window, cx| this.open_replace(window, cx)))
            .on_action(cx.listener(|this, _: &CloseFind, window, cx| this.close_find(window, cx)))
            .on_action(cx.listener(|this, _: &CancelFind, _, _| this.cancel_find_job()))
            .on_action(cx.listener(|this, _: &FindNext, window, cx| {
                this.find_step(Direction::Next, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FindPrevious, window, cx| {
                this.find_step(Direction::Previous, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &ReplaceMatch, window, cx| this.replace_match(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ReplaceAllMatches, window, cx| {
                this.replace_all_matches(window, cx)
            }))
            .on_action(cx.listener(|this, _: &FindAll, window, cx| this.find_all(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleFindOptions, window, cx| {
                this.toggle_find_options(window, cx)
            }))
    }

    // Tab and Shift+Tab wrap inside the bar, as in Excel's modeless Find and Replace dialog.
    pub(super) fn with_find_bar_focus<E: InteractiveElement>(root: E, cx: &mut Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &FocusNextControl, window, cx| {
            this.cycle_find_focus(true, window, cx)
        }))
        .on_action(cx.listener(|this, _: &FocusPreviousControl, window, cx| {
            this.cycle_find_focus(false, window, cx)
        }))
    }
}

pub(super) fn find_combo_focus(bar: &FindBar, combo: FindCombo) -> &FocusHandle {
    match combo {
        FindCombo::Within => &bar.focus.within,
        FindCombo::Search => &bar.focus.search,
        FindCombo::LookIn => &bar.focus.look_in,
    }
}

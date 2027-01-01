use gpui_kit::base::GlobalState;
use gpui_kit::component::RopeExt;
use gpui_kit::*;
use zenkai_i18n::t;

use super::title_bar::TitleBarFocus;
use super::{Severity, Workspace, display};
use crate::pane_cycle::{self, Pane, Shown, Step};
use crate::tab_wrap;

const OVERLAY_CONTEXTS: [&str; 21] = [
    "Palette",
    "FindBar",
    "RenameBar",
    "ThemePicker",
    "SearchOverlay",
    "CloseDialog",
    "Menu",
    "Slash",
    "AgentLaunchGate",
    "SpaceRename",
    "SpacePanel",
    "MessagesPanel",
    "NoticeCard",
    "HeldSettings",
    "AgentApproval",
    "PdfFindBar",
    "PdfOutline",
    "NameBox",
    "FilterList",
    "ChartOpen",
    "NoteDialog",
];

pub(super) struct PaneFocus {
    pub title_bar: TitleBarFocus,
    pub toolbar: FocusHandle,
    pub name_box: FocusHandle,
    pub formula_input: FocusHandle,
    pub sheet_tabs: FocusHandle,
    pub add_sheet: FocusHandle,
    pub tabs_scroll: ScrollHandle,
}

impl PaneFocus {
    pub fn new(cx: &mut App) -> PaneFocus {
        PaneFocus {
            title_bar: TitleBarFocus::new(cx),
            toolbar: cx.focus_handle(),
            name_box: cx.focus_handle().tab_stop(true),
            formula_input: cx.focus_handle().tab_stop(true),
            sheet_tabs: cx.focus_handle().tab_stop(true),
            add_sheet: cx.focus_handle().tab_stop(true),
            tabs_scroll: ScrollHandle::new(),
        }
    }

    pub fn in_formula_bar(&self, window: &Window) -> bool {
        self.name_box.is_focused(window) || self.formula_input.is_focused(window)
    }

    fn in_sheet_tabs(&self, window: &Window) -> bool {
        self.sheet_tabs.is_focused(window) || self.add_sheet.is_focused(window)
    }
}

fn typed_text(keystroke: &Keystroke) -> Option<String> {
    let modifiers = &keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
        return None;
    }
    keystroke
        .key_char
        .clone()
        .filter(|text| !text.chars().any(char::is_control))
}

fn is_plain_enter(keystroke: &Keystroke) -> bool {
    keystroke.key == "enter" && !keystroke.modifiers.modified()
}

impl Workspace {
    // The cycle belongs to a workbook; any other document keeps the old jump to the sidebar.
    pub(super) fn pane_cycle_applies(&self) -> bool {
        self.documents.active().is_some() && self.csv_preview.is_none()
    }

    fn shown_panes(&self, cx: &App) -> Shown {
        Shown {
            formula_bar: display::formula_bar_shown(cx),
            sidebar: self.sidebar.visible,
            chat: self.chat.open
                && self
                    .chat
                    .panel
                    .as_ref()
                    .is_some_and(|panel| panel.read(cx).composer_shown()),
        }
    }

    // None while the focus is inside an overlay, a dialog, a menu or a rename: the cycle
    // leaves those alone.
    pub(super) fn focused_pane(&self, window: &Window, cx: &App) -> Option<Pane> {
        if self.grid.focus_handle(cx).contains_focused(window, cx)
            || self.note_editor_holds_focus(window, cx)
            || self.note_card_holds_focus(window)
        {
            return Some(Pane::Grid);
        }
        if TitleBarFocus::is_inside(window) {
            return Some(Pane::TitleBar);
        }
        if self.panes.toolbar.contains_focused(window, cx) {
            return Some(Pane::Toolbar);
        }
        let editing_bar = self
            .formula_bar
            .as_ref()
            .is_some_and(|bar| bar.input.focus_handle(cx).contains_focused(window, cx));
        if self.panes.in_formula_bar(window) || editing_bar {
            return Some(Pane::FormulaBar);
        }
        if self.panes.in_sheet_tabs(window) {
            return Some(Pane::SheetTabs);
        }
        if self.sidebar.visible
            && self.sidebar.renaming.is_none()
            && self.sidebar.focus.contains_focused(window, cx)
        {
            return Some(Pane::Sidebar);
        }
        let in_chat = self.chat.panel.as_ref().is_some_and(|panel| {
            let panel = panel.read(cx);
            panel.has_focus(window, cx) && panel.at_rest(cx)
        });
        (self.chat.open && in_chat).then_some(Pane::Chat)
    }

    // A toolbar menu, colour picker or popover holds the keys while it is open.
    fn popup_is_open(cx: &App) -> bool {
        GlobalState::is_in_deferred_context(cx)
    }

    pub(super) fn palette_holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.palette.is_some() && self.overlay_holds_focus(window, cx)
    }

    fn focus_is_in_overlay(window: &Window) -> bool {
        window.context_stack().iter().any(|context| {
            OVERLAY_CONTEXTS
                .iter()
                .any(|overlay| context.contains(overlay))
        })
    }

    // Running the command from the palette starts from the grid, where closing the palette
    // would have put the focus.
    pub(super) fn step_pane(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_fills_window()
            || Self::popup_is_open(cx)
            || self.panels.sidebar_edge_is_focused(window)
        {
            return;
        }
        let from_palette = self.palette_holds_focus(window, cx);
        if !self.pane_cycle_applies() {
            if from_palette || !Self::focus_is_in_overlay(window) {
                self.focus_sidebar(window, cx);
            }
            return;
        }
        let from = if from_palette {
            Some(Pane::Grid)
        } else {
            self.focused_pane(window, cx)
        };
        let Some(from) = from else {
            return;
        };
        match from {
            Pane::Grid if !self.commit_grid_edit(window, cx) => return,
            Pane::FormulaBar if !self.leave_formula_bar_edit(window, cx) => return,
            _ => {}
        }
        let to = pane_cycle::step(from, self.shown_panes(cx), step);
        self.focus_pane(to, window, cx);
    }

    // What an entry needs to be written: the workbook is not read-only and no job holds it.
    pub(super) fn can_enter_text(&self) -> bool {
        !self.prompts.blocks_input()
            && !self.editing_blocked()
            && self
                .documents
                .active()
                .is_some_and(|document| !document.read_only)
    }

    fn refuse_text_entry(&mut self, cx: &mut Context<Self>) {
        if self
            .documents
            .active()
            .is_some_and(|document| document.read_only)
        {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
        }
    }

    // The cell being typed in is entered as Enter would, without moving. When the workbook
    // would refuse it the draft stays in the cell, the focus stays, and this says false.
    fn commit_grid_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.close_note_editor(window, cx) {
            return false;
        }
        if self.grid.read(cx).editor().is_none() {
            return true;
        }
        if !self.can_enter_text() {
            self.refuse_text_entry(cx);
            return false;
        }
        let Some((pos, text)) = self.grid.update(cx, |grid, cx| grid.take_edit(cx)) else {
            return true;
        };
        let Some(sheet) = self.active_sheet() else {
            return true;
        };
        self.commit_text(sheet, pos, text, window, cx)
    }

    // The bar's text is entered as leaving it does; when the workbook would refuse it the
    // bar stays open with its text and keeps the focus.
    fn leave_formula_bar_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(bar) = &self.formula_bar else {
            return true;
        };
        let enters = bar.input.read(cx).value() != bar.original
            && self
                .documents
                .active()
                .is_some_and(|document| document.generation() == bar.generation);
        if enters && !self.can_enter_text() {
            self.refuse_text_entry(cx);
            return false;
        }
        self.close_formula_bar(true, window, cx);
        // A text the engine refuses is now in the editor of the cell.
        self.grid.read(cx).editor().is_none()
    }

    fn focus_pane(&mut self, pane: Pane, window: &mut Window, cx: &mut Context<Self>) {
        match pane {
            Pane::Grid => {
                let grid = self.grid.focus_handle(cx);
                window.focus(&grid, cx);
            }
            Pane::TitleBar => self.panes.title_bar.focus_first(window, cx),
            Pane::Toolbar => self.focus_first_tool(window, cx),
            Pane::FormulaBar => window.focus(&self.panes.name_box, cx),
            Pane::SheetTabs => window.focus(&self.panes.sheet_tabs, cx),
            Pane::Sidebar => self.enter_sidebar(window, cx),
            Pane::Chat => {
                if let Some(panel) = self.chat.panel.clone() {
                    panel.update(cx, |panel, cx| panel.focus_composer(window, cx));
                }
            }
        }
        cx.notify();
    }

    pub(super) fn leave_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if Self::popup_is_open(cx) {
            cx.propagate();
            return;
        }
        window.focus(&self.resting_focus(cx), cx);
    }

    pub(super) fn an_overlay_is_open(&self) -> bool {
        self.palette.is_some() || self.search.is_some() || self.theme_picker.is_some()
    }

    // One overlay opened from another keeps what the first one covered: the focus it would
    // see belongs to an element that is about to go.
    pub(super) fn remember_focus_under_overlay(&mut self, window: &Window, cx: &App) {
        if !self.an_overlay_is_open() {
            self.focus_under_overlay = window.focused(cx).filter(|_| self.a_modal_is_open());
        }
    }

    // The overlay is painted over the dialogs, so one that opens and takes the focus, such as
    // the question to save when the window closes, ends it. Focus events do not tell: they
    // only come while the window is active.
    pub(super) fn close_overlay_under_dialog(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.a_modal_is_open() && !self.overlay_holds_focus(window, cx) {
            self.palette = None;
            self.search = None;
            self.revert_theme_preview(cx);
        }
    }

    // One that was just opened is not in the frame yet, so its list is asked too.
    pub(super) fn overlay_holds_focus(&self, window: &Window, cx: &App) -> bool {
        if self.overlay_focus.contains_focused(window, cx) {
            return true;
        }
        [
            self.palette.as_ref(),
            self.search.as_ref().map(|search| &search.state),
            self.theme_picker.as_ref().map(|picker| &picker.state),
        ]
        .into_iter()
        .flatten()
        .any(|state| state.focus_handle(cx).contains_focused(window, cx))
    }

    // Back to the dialog under the overlay while it is still open.
    pub(super) fn leave_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self
            .focus_under_overlay
            .take()
            .filter(|_| self.a_modal_is_open())
            .unwrap_or_else(|| self.resting_focus(cx));
        window.focus(&focus, cx);
    }

    // The sheet, or what is drawn in its place: focusing an element that is not on screen
    // would leave every shortcut dead.
    pub(super) fn resting_focus(&self, cx: &App) -> FocusHandle {
        if let Some(preview) = self.csv_preview_focus(cx) {
            return preview;
        }
        if let Some(panel) = &self.chat.panel
            && self.chat_fills_window()
        {
            return panel.read(cx).resting_focus(cx);
        }
        if self.documents.active().is_some() {
            self.grid.focus_handle(cx)
        } else if let Some(entry) = self.shown_pane() {
            entry.pane.read(cx).focus_target(cx)
        } else if let Some(view) = self.shown_pdf_view() {
            view.read(cx).focus_target(cx)
        } else if let Some(view) = self.shown_notes_view() {
            view.read(cx).focus_target()
        } else {
            self.focus.clone()
        }
    }

    fn focus_first_tool(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        tab_wrap::focus_first(&self.panes.toolbar, window, cx);
    }

    // Tab and Shift+Tab stay inside the pane and wrap at its edges; only F6 leaves it.
    pub(super) fn step_pane_control(
        &mut self,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if Self::popup_is_open(cx) {
            cx.propagate();
            return;
        }
        match self.focused_pane(window, cx) {
            Some(Pane::TitleBar) => self.panes.title_bar.step_within(step, window, cx),
            Some(Pane::Toolbar) => tab_wrap::step_within(&self.panes.toolbar, step, window, cx),
            Some(Pane::FormulaBar) => {
                let target = if self.panes.name_box.is_focused(window) {
                    &self.panes.formula_input
                } else {
                    &self.panes.name_box
                };
                window.focus(target, cx);
            }
            Some(Pane::SheetTabs) => {
                let target = if self.panes.sheet_tabs.is_focused(window) {
                    &self.panes.add_sheet
                } else {
                    &self.panes.sheet_tabs
                };
                window.focus(target, cx);
            }
            Some(Pane::Sidebar) => tab_wrap::step_within(&self.sidebar.focus, step, window, cx),
            Some(Pane::Chat) => {
                if let Some(panel) = self.chat.panel.clone() {
                    panel.update(cx, |panel, cx| panel.tab_within(step, window, cx));
                }
            }
            Some(Pane::Grid) | None => {
                cx.propagate();
                return;
            }
        }
        cx.notify();
    }

    // Enter, or a typed character, on the idle formula input starts editing as a click does.
    pub(super) fn formula_stop_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = if is_plain_enter(&event.keystroke) {
            None
        } else {
            let Some(text) = typed_text(&event.keystroke) else {
                return;
            };
            Some(text)
        };
        self.open_formula_bar(window, cx);
        let Some(bar) = self.formula_bar.as_ref() else {
            if self.grid.read(cx).editor().is_some() {
                cx.stop_propagation();
                if let Some(text) = typed {
                    self.grid
                        .update(cx, |grid, cx| grid.type_in_editor(&text, cx));
                }
            }
            return;
        };
        cx.stop_propagation();
        bar.input.update(cx, |input, cx| {
            let end = input.text().offset_to_position(input.text().len());
            input.set_cursor_position(end, window, cx);
            if let Some(text) = typed {
                input.insert(text, window, cx);
            }
        });
    }

    // The sheet switch gives the focus to the grid; from the tab strip it stays on the strip,
    // which scrolls the new active tab into view.
    pub(super) fn settle_tab_strip(
        &mut self,
        keep_focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(document) = self.documents.active()
            && let Some(index) = document
                .strip_ids()
                .iter()
                .position(|sheet| *sheet == document.sheet)
        {
            self.panes.tabs_scroll.scroll_to_item(index);
        }
        if keep_focus {
            window.focus(&self.panes.sheet_tabs, cx);
        }
    }
}

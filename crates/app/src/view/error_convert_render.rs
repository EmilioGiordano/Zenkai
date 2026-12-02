use std::sync::atomic::Ordering;

use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::Engine;
use zenkai_grid::{Grid, HighContrast};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, SheetId, WorkbookId};

use super::error_convert::{ActiveError, ErrorMenuItem, ErrorState};
use super::{Severity, Workspace};
use crate::actions::{
    ActivateErrorItem, CancelConvert, CloseErrorOptions, ConvertToNumber, ErrorMenuDown,
    ErrorMenuEnd, ErrorMenuHome, ErrorMenuUp, IgnoreError, OpenErrorOptions,
};
use crate::focus_ring::inset_focus_ring;
use crate::keymap;

const TAG_SIZE: f32 = 14.0;

// The cell the error tag sits on: the flagged active cell, else the first flagged
// cell of the selection that is on screen, so a whole column still converts.
// Reads the grid cache only, never the engine.
pub(super) fn error_tag_at(grid: &Grid) -> Option<CellPos> {
    let selection = grid.selection();
    if grid.number_as_text_at(selection.active) {
        return Some(selection.active);
    }
    let range = selection.range();
    grid.cached_ranges()
        .iter()
        .flat_map(Range::positions)
        .find(|pos| range.contains(*pos) && grid.number_as_text_at(*pos))
}

fn status_text(sheet: Option<&str>, active: CellPos, flag: &str) -> String {
    match sheet {
        Some(name) => format!("{name}   {active}   {flag}"),
        None => format!("{active}   {flag}"),
    }
}

impl Workspace {
    pub(super) fn conversion_origin(&self, cx: &App) -> Option<(WorkbookId, SheetId, Range)> {
        let document = self.documents.sheet_on_screen()?;
        Some((
            document.id,
            document.sheet,
            self.grid.read(cx).selection().range(),
        ))
    }

    // The active cell's error state for the status bar and context menu: the engine
    // answers here, outside render, and render only reads the cached value.
    pub(super) fn refresh_error_state(&mut self, cx: &App) {
        let Some(document) = self.documents.sheet_on_screen() else {
            self.error_state = None;
            return;
        };
        let grid = self.grid.read(cx);
        let selection = grid.selection();
        let sheet = document.sheet;
        let state = if grid.number_as_text_at(selection.active) {
            Some(ActiveError::Flagged)
        } else {
            document.workbook().and_then(|workbook| {
                workbook
                    .number_text_ignored(sheet, selection.active)
                    .then_some(ActiveError::Ignored)
            })
        };
        self.error_state = state.map(|state| ErrorState {
            selection,
            sheet,
            state,
        });
    }

    pub(super) fn error_tag_cell(&self, cx: &App) -> Option<CellPos> {
        self.documents.sheet_on_screen()?;
        error_tag_at(self.grid.read(cx))
    }

    // What the status bar names after the sheet and selection: the cached state of the
    // active cell, refreshed when the selection or the grid cache changes.
    pub(super) fn error_status(&self, cx: &App) -> Option<String> {
        let cached = self.error_state?;
        let document = self.documents.sheet_on_screen()?;
        if cached.selection != self.grid.read(cx).selection() || cached.sheet != document.sheet {
            return None;
        }
        let name = document
            .sheets
            .iter()
            .find(|info| info.id == cached.sheet)
            .map(|info| info.name.as_str());
        let flag = match cached.state {
            ActiveError::Flagged => t!("error_checking.number_as_text"),
            ActiveError::Ignored => t!("error_checking.number_as_text_ignored"),
        };
        Some(status_text(name, cached.selection.active, flag))
    }

    pub(super) fn open_error_options(
        &mut self,
        _: &OpenErrorOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.user_is_editing(cx) {
            return;
        }
        if self.conversion.is_some() {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        if self.error_tag_cell(cx).is_none() {
            self.notify(Severity::Info, t!("error_checking.none_found"), cx);
            return;
        }
        self.error_menu = self.error_tag_cell(cx);
        self.error_item = ErrorMenuItem::default();
        window.focus(&self.error_focus, cx);
        cx.notify();
    }

    pub(super) fn close_error_options(
        &mut self,
        _: &CloseErrorOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_error_menu(window, cx);
    }

    pub(super) fn dismiss_error_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error_tag_hovered = false;
        self.close_error_menu(window, cx);
    }

    fn close_error_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.error_menu.take().is_some() {
            let focus = self.grid.focus_handle(cx);
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    fn move_error_item(
        &mut self,
        to: impl FnOnce(ErrorMenuItem) -> ErrorMenuItem,
        cx: &mut Context<Self>,
    ) {
        if self.error_menu.is_some() {
            self.error_item = to(self.error_item);
            cx.notify();
        }
    }

    fn activate_error_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.error_menu.is_some() {
            window.dispatch_action(self.error_item.command(), cx);
        }
    }

    pub(super) fn convert_to_number(
        &mut self,
        _: &ConvertToNumber,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_error_menu(window, cx);
        self.start_conversion(window, cx);
    }

    pub(super) fn ignore_error(
        &mut self,
        _: &IgnoreError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_error_menu(window, cx);
        self.start_ignore(window, cx);
    }

    pub(super) fn cancel_convert(
        &mut self,
        _: &CancelConvert,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_scanning_conversion(cx);
    }

    pub(super) fn cancel_scanning_conversion(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(conversion) = &self.conversion else {
            return false;
        };
        if !conversion.cancellable() {
            return false;
        }
        conversion.cancel.store(true, Ordering::Relaxed);
        cx.notify();
        true
    }

    fn error_tag_rect(&self, cx: &App) -> Option<(Point<Pixels>, bool)> {
        if self.user_is_editing(cx) {
            return None;
        }
        let cell = self.error_tag_cell(cx)?;
        let grid = self.grid.read(cx);
        let corner = grid.cell_corner(cell)?;
        let zoom = grid.zoom();
        let height = grid.layout().row_height(cell.row) * zoom;
        let width = grid.layout().col_width(cell.col) * zoom;
        let inside = f32::from(corner.x) < TAG_SIZE + 4.0;
        let left = match inside {
            true => corner.x + px(width) - px(TAG_SIZE),
            false => corner.x - px(TAG_SIZE),
        };
        let top = corner.y - px(height / 2.0) - px(TAG_SIZE / 2.0);
        Some((point(left, top), inside))
    }

    pub(super) fn render_error_tag(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (at, _) = self.error_tag_rect(cx)?;
        let high_contrast = cx.try_global::<HighContrast>().is_some_and(|high| high.0);
        let (face, ink, line) = match high_contrast {
            true => (rgb(0x00_00_00), rgb(0xFF_FF_00), rgb(0xFF_FF_00)),
            false => (rgb(0xFF_C0_00), rgb(0x11_11_11), rgb(0x8A_6D_00)),
        };
        let tip = t!("error_checking.tooltip").to_string();
        let description = t!(
            "error_checking.cell_description",
            flag = t!("error_checking.number_as_text")
        );
        Some(
            div()
                .id("error-tag")
                .role(Role::Button)
                .aria_label(description)
                .absolute()
                .left(at.x)
                .top(at.y)
                .w(px(TAG_SIZE))
                .h(px(TAG_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .bg(Hsla::from(face))
                .text_color(Hsla::from(ink))
                .border_1()
                .border_color(Hsla::from(line))
                .cursor_pointer()
                .child("!")
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_hover(cx.listener(|this, hovered: &bool, _, _| {
                    this.error_tag_hovered = *hovered;
                }))
                .on_click(cx.listener(|this, _, window, cx| this.open_error_tag_menu(window, cx))),
        )
    }

    fn open_error_tag_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.error_menu.is_some() {
            self.close_error_options(&CloseErrorOptions, window, cx);
            return;
        }
        self.open_error_options(&OpenErrorOptions, window, cx);
    }

    pub(super) fn render_error_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (at, _) = self.error_tag_rect(cx)?;
        self.error_menu?;
        let left = at.x;
        let top = at.y + px(TAG_SIZE + 4.0);
        let selection = self.grid.read(cx).selection().range();
        let label = t!(
            "error_checking.menu_label",
            cell = selection,
            flag = t!("error_checking.number_as_text")
        );
        let theme = cx.theme();
        Some(
            v_flex()
                .id("error-menu")
                .role(Role::Menu)
                .aria_label(label)
                .key_context("ErrorMenu")
                .track_focus(&self.error_focus)
                .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    if !this.error_tag_hovered {
                        this.close_error_menu(window, cx);
                    }
                }))
                .absolute()
                .left(left)
                .top(top)
                .w(px(236.0))
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .shadow_md()
                .child(
                    div()
                        .px_3()
                        .py_1()
                        .text_color(theme.muted_foreground)
                        .child(t!("error_checking.number_as_text")),
                )
                .child(div().h(px(1.0)).mx_2().bg(theme.border))
                .child(self.error_menu_row(ErrorMenuItem::Convert, cx))
                .child(self.error_menu_row(ErrorMenuItem::Ignore, cx)),
        )
    }

    fn error_menu_row(&self, item: ErrorMenuItem, cx: &App) -> Stateful<Div> {
        let (id, label, position) = match item {
            ErrorMenuItem::Convert => ("error-convert", t!("menu.convert_to_number"), 1),
            ErrorMenuItem::Ignore => ("error-ignore", t!("menu.ignore_error"), 2),
        };
        let focused = self.error_item == item;
        let theme = cx.theme();
        let tip = keymap::labeled(cx, label, &*item.command());
        div()
            .id(id)
            .role(Role::MenuItem)
            .aria_label(label)
            .aria_selected(focused)
            .aria_position_in_set(position)
            .aria_size_of_set(ErrorMenuItem::COUNT)
            .mx_1()
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .hover(|row| row.bg(theme.accent))
            .when(focused, |row| {
                row.bg(theme.accent)
                    .text_color(theme.accent_foreground)
                    .shadow(inset_focus_ring(theme))
            })
            .child(label)
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(move |_, window, cx| window.dispatch_action(item.command(), cx))
    }

    pub(super) fn with_error_actions<E: InteractiveElement>(root: E, cx: &mut Context<Self>) -> E {
        root.on_action(cx.listener(|this, _: &OpenErrorOptions, window, cx| {
            this.open_error_options(&OpenErrorOptions, window, cx)
        }))
        .on_action(cx.listener(|this, _: &CloseErrorOptions, window, cx| {
            this.close_error_options(&CloseErrorOptions, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ErrorMenuUp, _, cx| {
            this.move_error_item(ErrorMenuItem::above, cx)
        }))
        .on_action(cx.listener(|this, _: &ErrorMenuDown, _, cx| {
            this.move_error_item(ErrorMenuItem::below, cx)
        }))
        .on_action(cx.listener(|this, _: &ErrorMenuHome, _, cx| {
            this.move_error_item(|_| ErrorMenuItem::default(), cx)
        }))
        .on_action(cx.listener(|this, _: &ErrorMenuEnd, _, cx| {
            this.move_error_item(|_| ErrorMenuItem::last(), cx)
        }))
        .on_action(cx.listener(|this, _: &ActivateErrorItem, window, cx| {
            this.activate_error_item(window, cx)
        }))
        .on_action(cx.listener(|this, _: &ConvertToNumber, window, cx| {
            this.convert_to_number(&ConvertToNumber, window, cx)
        }))
        .on_action(cx.listener(|this, _: &IgnoreError, window, cx| {
            this.ignore_error(&IgnoreError, window, cx)
        }))
        .on_action(cx.listener(|this, _: &CancelConvert, window, cx| {
            this.cancel_convert(&CancelConvert, window, cx)
        }))
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, ColIdx, RowIdx};

    use super::status_text;

    #[test]
    fn the_status_line_names_the_sheet_when_it_is_known() {
        let at = CellPos::new(RowIdx::clamped(1), ColIdx::clamped(1));
        assert_eq!(
            status_text(Some("Sales"), at, "Number stored as text"),
            format!("Sales   {at}   Number stored as text")
        );
    }

    #[test]
    fn the_status_line_drops_the_sheet_instead_of_leaving_it_empty() {
        let at = CellPos::new(RowIdx::clamped(1), ColIdx::clamped(1));
        assert_eq!(
            status_text(None, at, "Number stored as text"),
            format!("{at}   Number stored as text")
        );
    }
}

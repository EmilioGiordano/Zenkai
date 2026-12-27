use std::rc::Rc;
use std::sync::PoisonError;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{
    AlignmentSummary, CellView, FontSize, FontSummary, HAlign, MAX_FONT_NAME_CHARS, Range, Rgb,
    Rotation, SheetId, StyleChange, Uniform, VAlign,
};

use super::areas::{Budget, in_areas_step};
use super::format_summary::{alignment_across_areas, font_across_areas};
use super::{Severity, Workspace, widen_for_numbers};
use crate::autofit::grow_rows;
use crate::dialog_focus;
use crate::font_draft::{self, FontDraft, FontStyle, InvalidFont, size_text};
use crate::font_names::{self, SystemFonts};
use crate::format_alignment::{
    AlignList, AlignmentDraft, AlignmentPane, parse_degrees, stepped_degrees,
};
use crate::format_dialog::{FormatDialog, FormatTab};
use crate::format_font::{ColorAt, ColorCard, FontPane, Move, stepped_row};
use crate::line_size::Separator;

const PAGE_ROWS: usize = 5;
const DEFAULT_PREVIEW_SIZE: u16 = 11;

// What the dialog needs from the cell and the selection it opens on.
struct Opening {
    tab: FormatTab,
    view: CellView,
    date_system: zenkai_engine::DateSystem,
    areas: Vec<Range>,
    sheet: SheetId,
    generation: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focused {
    Strip,
    Style,
    Name,
    Size,
    HAlign,
    VAlign,
    Dial,
    Elsewhere,
}

// One OK is one undo step over every area: the number format when it was edited, then each
// font and alignment setting that was, then the column and row sizes they call for.
pub(super) fn apply_format(
    wb: &mut Workbook,
    sheet: SheetId,
    areas: &[Range],
    number: Option<&str>,
    font: &[StyleChange],
    alignment: &[StyleChange],
) -> Result<(), EngineError> {
    in_areas_step(wb, areas, Budget::Styled, |wb| {
        for range in areas {
            if let Some(code) = number {
                wb.set_number_format(sheet, *range, code)?;
            }
            for change in font.iter().chain(alignment) {
                wb.apply_style(sheet, *range, change.clone())?;
            }
        }
        if number.is_some() {
            widen_for_numbers(wb, sheet, areas)?;
        }
        if alignment
            .iter()
            .any(|change| matches!(change, StyleChange::Wrap(true) | StyleChange::Rotation(_)))
        {
            grow_rows(wb, sheet, areas)?;
        }
        Ok(())
    })
}

fn decimal_comma() -> bool {
    Separator::of(zenkai_i18n::active().language()) == Separator::Comma
}

impl Workspace {
    // Excel's Ctrl+1 opens on the tab used last, Ctrl+Shift+F on the Font tab.
    pub(super) fn open_format_dialog(
        &mut self,
        tab: Option<FormatTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.size_dialog.is_some() || self.fill_series_is_open() || self.condfmt_sheet_locked() {
            return;
        }
        // The dialog is modal: the key again only brings it to the front, edits kept.
        if let Some(open) = self.format_dialog.as_ref().map(|dialog| dialog.tab) {
            self.set_format_tab(tab.unwrap_or(open), false, window, cx);
            return;
        }
        let tab = tab.unwrap_or(self.format_tab);
        let active = self.grid.read(cx).selection().active;
        let areas = self.selected_areas(cx);
        let Some(document) = self.documents.active() else {
            return;
        };
        let (sheet, generation) = (document.sheet, document.generation());
        let (view, date_system) = document
            .workbook()
            .map(|wb| (wb.cell(sheet, active), wb.date_system()))
            .unwrap_or_default();
        // Edits still queued leave the fields blank, which applies nothing and is always safe.
        let shared = document.begin_read();
        self.read_system_fonts(window, cx);
        let opening = Opening {
            tab,
            view,
            date_system,
            areas: areas.clone(),
            sheet,
            generation,
        };
        cx.spawn_in(window, async move |this, cx| {
            let (font, alignment) = match shared {
                Some(shared) => {
                    cx.background_executor()
                        .spawn(async move {
                            let workbook = shared.read().unwrap_or_else(PoisonError::into_inner);
                            let font = font_across_areas(&workbook, sheet, &areas)
                                .unwrap_or_else(|error| {
                                    tracing::warn!(%error, "could not summarise the fonts of the selection");
                                    None
                                });
                            let alignment = alignment_across_areas(&workbook, sheet, &areas)
                                .unwrap_or_else(|error| {
                                    tracing::warn!(%error, "could not summarise the alignment of the selection");
                                    None
                                });
                            (font, alignment)
                        })
                        .await
                }
                None => (None, None),
            };
            let update = this.update_in(cx, |this, window, cx| {
                this.show_format_dialog(opening, font, alignment, window, cx)
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while Format Cells opened");
            }
        })
        .detach();
    }

    fn show_format_dialog(
        &mut self,
        opening: Opening,
        summary: Option<FontSummary>,
        alignment: Option<AlignmentSummary>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.documents.active().is_some_and(|document| {
            document.sheet == opening.sheet && document.generation() == opening.generation
        });
        if !current || self.size_dialog.is_some() {
            return;
        }
        if self.format_dialog.is_some() {
            self.set_format_tab(opening.tab, false, window, cx);
            return;
        }
        let draft = FontDraft::open(summary);
        let comma = decimal_comma();
        let name_text = draft.name_original.clone().unwrap_or_default();
        let size_shown = draft
            .size_original
            .map(|size| size_text(size, comma))
            .unwrap_or_default();
        let preview_size = draft
            .size_original
            .unwrap_or(FontSize::from_whole_points(DEFAULT_PREVIEW_SIZE));
        let size_row = draft.size_original.and_then(font_draft::standard_row);
        let code_original = opening.view.style.num_fmt.clone();
        let code = cx.new(|cx| InputState::new(window, cx).default_value(code_original.clone()));
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name_text.clone()));
        let size = cx.new(|cx| InputState::new(window, cx).default_value(size_shown));
        let degrees_text = match alignment.as_ref().map(|seen| &seen.rotation) {
            Some(Uniform::Same(Rotation::Degrees(angle))) => angle.to_string(),
            Some(Uniform::Same(Rotation::Off)) => "0".to_string(),
            _ => String::new(),
        };
        let degrees = cx.new(|cx| InputState::new(window, cx).default_value(degrees_text));
        let subscriptions = vec![
            cx.subscribe_in(&code, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.apply_format_dialog(window, cx),
                _ => cx.notify(),
            }),
            cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.apply_format_dialog(window, cx),
                InputEvent::Change => this.font_name_changed(window, cx),
                _ => cx.notify(),
            }),
            cx.subscribe_in(&size, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.apply_format_dialog(window, cx),
                InputEvent::Change => this.font_size_changed(cx),
                _ => cx.notify(),
            }),
            cx.subscribe_in(&degrees, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.apply_format_dialog(window, cx),
                InputEvent::Change => this.degrees_changed(cx),
                InputEvent::Blur => this.validate_degrees(cx),
                _ => cx.notify(),
            }),
        ];
        let font = FontPane {
            draft,
            name,
            size,
            last_name: name_text,
            font_row: None,
            missing: None,
            preview_size,
            size_refused: false,
            color: None,
            font_scroll: UniformListScrollHandle::new(),
            size_scroll: UniformListScrollHandle::new(),
            style_focus: cx.focus_handle().tab_stop(true),
            underline_focus: cx.focus_handle().tab_stop(true),
            strike_focus: cx.focus_handle().tab_stop(true),
            color_focus: cx.focus_handle().tab_stop(true),
        };
        if let Some(row) = size_row {
            font.size_scroll
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
        let align = AlignmentPane {
            draft: AlignmentDraft::open(alignment),
            degrees,
            degrees_refused: false,
            open: None,
            horizontal_focus: cx.focus_handle().tab_stop(true),
            vertical_focus: cx.focus_handle().tab_stop(true),
            wrap_focus: cx.focus_handle().tab_stop(true),
            shrink_focus: cx.focus_handle().tab_stop(true),
            dial_focus: cx.focus_handle().tab_stop(true),
            dial_bounds: Rc::default(),
            dial_dragging: false,
            vertical_text_focus: cx.focus_handle().tab_stop(true),
        };
        self.format_tab = opening.tab;
        self.format_dialog = Some(FormatDialog {
            tab: opening.tab,
            code,
            code_original,
            sample: opening.view.number.unwrap_or(1234.5678),
            date_system: opening.date_system,
            areas: opening.areas,
            sheet: opening.sheet,
            generation: opening.generation,
            focus: cx.focus_handle(),
            number_tab_focus: cx.focus_handle().tab_stop(true),
            font_tab_focus: cx.focus_handle().tab_stop(true),
            alignment_tab_focus: cx.focus_handle().tab_stop(true),
            category_focuses: (0..crate::format_category::FormatCategory::ALL.len())
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            cancel_focus: cx.focus_handle().tab_stop(true),
            ok_focus: cx.focus_handle().tab_stop(true),
            font,
            align,
            _subscriptions: subscriptions,
        });
        self.refresh_font_name(true, cx);
        self.focus_format_body(window, cx);
        cx.notify();
    }

    // The installed font families are read once per session, off the UI thread.
    fn read_system_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.system_fonts, SystemFonts::NotRead) {
            return;
        }
        self.system_fonts = SystemFonts::Reading;
        let text_system = cx.text_system().clone();
        cx.spawn_in(window, async move |this, cx| {
            let names = cx
                .background_executor()
                .spawn(async move { font_names::sorted(text_system.all_font_names()) })
                .await;
            let update = this.update_in(cx, |this, _, cx| {
                this.system_fonts = SystemFonts::Read(names);
                this.refresh_font_name(true, cx);
                cx.notify();
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while the fonts were listed");
            }
        })
        .detach();
    }

    // Where the name in the field sits in the installed list, and whether it is installed at all.
    fn refresh_font_name(&mut self, reveal: bool, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        let pane = &mut dialog.font;
        let text = pane.name.read(cx).value().trim().to_string();
        let names = self.system_fonts.names();
        pane.font_row = font_names::position(names, &text);
        pane.missing = (!names.is_empty() && !text.is_empty() && pane.font_row.is_none())
            .then(|| text.clone());
        if reveal && let Some(row) = pane.font_row {
            pane.font_scroll
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn font_name_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        let pane = &mut dialog.font;
        let mut text = pane.name.read(cx).value().to_string();
        if text.chars().count() > MAX_FONT_NAME_CHARS {
            text = text.chars().take(MAX_FONT_NAME_CHARS).collect();
            let shortened = text.clone();
            pane.name
                .update(cx, |state, cx| state.set_value(shortened, window, cx));
        }
        let typing = text.chars().count() > pane.last_name.chars().count();
        pane.last_name = text.clone();
        let names = self.system_fonts.names();
        if typing && let Some(row) = font_names::completion(names, &text) {
            let full = names[row].clone();
            let typed_bytes = full
                .char_indices()
                .nth(text.chars().count())
                .map_or(full.len(), |(at, _)| at);
            if typed_bytes < full.len() {
                pane.name.update(cx, |state, cx| {
                    state.set_value(full.clone(), window, cx);
                    state.set_selected_range(typed_bytes..full.len(), cx);
                });
            }
        }
        self.refresh_font_name(true, cx);
    }

    fn font_size_changed(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        let pane = &mut dialog.font;
        if let Some(size) = font_draft::parse_size(&pane.size.read(cx).value()) {
            pane.preview_size = size;
        }
        pane.size_refused = false;
        cx.notify();
    }

    fn set_font_name(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        dialog.font.last_name = name.clone();
        dialog
            .font
            .name
            .update(cx, |state, cx| state.set_value(name, window, cx));
        self.refresh_font_name(true, cx);
    }

    fn set_font_size(&mut self, size: FontSize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        let pane = &mut dialog.font;
        pane.preview_size = size;
        pane.size_refused = false;
        let shown = size_text(size, decimal_comma());
        pane.size
            .update(cx, |state, cx| state.set_value(shown, window, cx));
        if let Some(row) = font_draft::standard_row(size) {
            pane.size_scroll
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    // A click on a row of the font list names it in the field and moves focus there.
    pub(super) fn pick_font(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.system_fonts.names().get(row).cloned() else {
            return;
        };
        self.set_font_name(name, window, cx);
        self.focus_font_name(window, cx);
    }

    pub(super) fn pick_size(&mut self, points: u16, window: &mut Window, cx: &mut Context<Self>) {
        self.set_font_size(FontSize::from_whole_points(points), window, cx);
        self.focus_font_size(window, cx);
    }

    pub(super) fn pick_style(
        &mut self,
        style: FontStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        dialog.font.draft.pick_style(style);
        let focus = dialog.font.style_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn toggle_format_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        let pane = &mut dialog.font;
        if pane.underline_focus.is_focused(window) {
            pane.draft.toggle_underline();
        } else if pane.strike_focus.is_focused(window) {
            pane.draft.toggle_strike();
        } else if dialog.align.wrap_focus.is_focused(window) {
            dialog.align.draft.toggle_wrap();
        } else if dialog.align.shrink_focus.is_focused(window) {
            dialog.align.draft.toggle_shrink();
        } else if dialog.align.vertical_text_focus.is_focused(window) {
            Self::flip_vertical_text(dialog, window, cx);
        }
        cx.notify();
    }

    pub(super) fn click_underline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        dialog.font.draft.toggle_underline();
        let focus = dialog.font.underline_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn click_strikethrough(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        dialog.font.draft.toggle_strike();
        let focus = dialog.font.strike_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn open_font_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        let pane = &mut dialog.font;
        let card = ColorCard::new(cx.focus_handle(), pane.draft.color());
        window.focus(&card.focus, cx);
        pane.color = Some(card);
        cx.notify();
    }

    pub(super) fn close_font_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        if dialog.font.color.take().is_none() {
            return;
        }
        let focus = dialog.font.color_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn pick_font_color(
        &mut self,
        color: Option<Rgb>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.font.draft.pick_color(color);
        }
        self.close_font_color(window, cx);
    }

    pub(super) fn apply_font_color(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self
            .format_dialog
            .as_ref()
            .and_then(|dialog| dialog.font.color.as_ref())
        else {
            return;
        };
        let color = match card.at {
            ColorAt::Automatic => None,
            ColorAt::Swatch(swatch) => Some(swatch.rgb()),
        };
        self.pick_font_color(color, window, cx);
    }

    fn focused_in_format(&self, window: &Window, cx: &App) -> Focused {
        let Some(dialog) = self.format_dialog.as_ref() else {
            return Focused::Elsewhere;
        };
        let pane = &dialog.font;
        if dialog.tab_focus(dialog.tab).is_focused(window) {
            Focused::Strip
        } else if dialog.tab == FormatTab::Font && pane.style_focus.is_focused(window) {
            Focused::Style
        } else if dialog.tab == FormatTab::Font && pane.name.focus_handle(cx).is_focused(window) {
            Focused::Name
        } else if dialog.tab == FormatTab::Font && pane.size.focus_handle(cx).is_focused(window) {
            Focused::Size
        } else if dialog.tab == FormatTab::Alignment
            && dialog.align.horizontal_focus.is_focused(window)
        {
            Focused::HAlign
        } else if dialog.tab == FormatTab::Alignment
            && dialog.align.vertical_focus.is_focused(window)
        {
            Focused::VAlign
        } else if dialog.tab == FormatTab::Alignment && dialog.align.dial_focus.is_focused(window) {
            Focused::Dial
        } else {
            Focused::Elsewhere
        }
    }

    // The font and size fields hold arrow keys of their own; Up and Down there drive their lists.
    pub(super) fn font_field_focused(&self, window: &Window, cx: &App) -> bool {
        matches!(
            self.focused_in_format(window, cx),
            Focused::Name | Focused::Size
        )
    }

    pub(super) fn move_format_list(
        &mut self,
        key: Move,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self.focused_in_format(window, cx);
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        let open = dialog.tab;
        if let Some(card) = dialog.font.color.as_mut() {
            card.go(key);
            cx.notify();
            return;
        }
        match focused {
            // The arrows stop at the ends here; Ctrl+Tab and Ctrl+PageDown wrap from anywhere.
            Focused::Strip => {
                let last = FormatTab::ALL.len() - 1;
                let tab = match key {
                    Move::Home => FormatTab::ALL[0],
                    Move::End => FormatTab::ALL[last],
                    Move::Left => open.step_within(false),
                    Move::Right => open.step_within(true),
                    _ => return,
                };
                self.set_format_tab(tab, true, window, cx);
            }
            Focused::Style => self.step_font_style(key, cx),
            Focused::Name => self.step_font_name(key, window, cx),
            Focused::Size => self.step_dialog_font_size(key, window, cx),
            Focused::HAlign => self.step_align_list(AlignList::Horizontal, key, cx),
            Focused::VAlign => self.step_align_list(AlignList::Vertical, key, cx),
            Focused::Dial => self.step_dialog_degrees(key, window, cx),
            Focused::Elsewhere => {}
        }
    }

    fn step_font_style(&mut self, key: Move, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        let draft = &mut dialog.font.draft;
        let current = draft
            .style()
            .and_then(|style| FontStyle::ALL.iter().position(|each| *each == style));
        if let Some(row) = stepped_row(current, key, FontStyle::ALL.len(), PAGE_ROWS) {
            draft.pick_style(FontStyle::ALL[row]);
            cx.notify();
        }
    }

    fn step_font_name(&mut self, key: Move, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_ref() else {
            return;
        };
        let names = self.system_fonts.names();
        let Some(row) = stepped_row(dialog.font.font_row, key, names.len(), PAGE_ROWS) else {
            return;
        };
        let name = names[row].clone();
        self.set_font_name(name, window, cx);
    }

    fn step_dialog_font_size(&mut self, key: Move, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_ref() else {
            return;
        };
        let up = match key {
            Move::Up | Move::PageUp => true,
            Move::Down | Move::PageDown => false,
            Move::Left | Move::Right | Move::Home | Move::End => return,
        };
        let text = dialog.font.size.read(cx).value().to_string();
        if let Some(size) = font_draft::stepped_size(&text, up) {
            self.set_font_size(size, window, cx);
        }
    }

    fn focus_font_name(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_ref() {
            dialog.font.name.update(cx, |state, cx| {
                state.focus(window, cx);
                state.select_all(window, cx);
            });
        }
    }

    fn focus_font_size(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_ref() {
            dialog.font.size.update(cx, |state, cx| {
                state.focus(window, cx);
                state.select_all(window, cx);
            });
        }
    }

    fn focus_degrees(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_ref() {
            dialog.align.degrees.update(cx, |state, cx| {
                state.focus(window, cx);
                state.select_all(window, cx);
            });
        }
    }

    fn degrees_changed(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.align.draft.degrees_touched = true;
            dialog.align.degrees_refused = false;
            cx.notify();
        }
    }

    // Validation runs on blur or OK, never on every keystroke: the field keeps the
    // typed text and a single inline alert announces it.
    fn validate_degrees(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            let text = dialog.align.degrees.read(cx).value().to_string();
            dialog.align.degrees_refused = dialog.align.draft.degrees_refused(parse_degrees(&text));
            cx.notify();
        }
    }

    pub(super) fn step_dialog_degrees(
        &mut self,
        key: Move,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        if dialog.tab != FormatTab::Alignment {
            return;
        }
        let typed = parse_degrees(&dialog.align.degrees.read(cx).value());
        let stacked = dialog.align.draft.stacked();
        let previous = dialog.align.draft.previous_degrees;
        if let Some(next) = stepped_degrees(key, typed.or(previous), stacked) {
            self.set_dialog_degrees(next, window, cx);
        }
    }

    pub(super) fn set_dialog_degrees(
        &mut self,
        degrees: i16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        dialog.align.degrees.update(cx, |state, cx| {
            state.set_value(degrees.to_string(), window, cx)
        });
        dialog.align.draft.degrees_touched = true;
        dialog.align.degrees_refused = false;
        cx.notify();
    }

    pub(super) fn click_align_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.align.draft.toggle_wrap();
            let focus = dialog.align.wrap_focus.clone();
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    pub(super) fn click_align_shrink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.align.draft.toggle_shrink();
            let focus = dialog.align.shrink_focus.clone();
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    // Checking keeps the degrees shown for unchecking, which puts them back in the field.
    fn flip_vertical_text(dialog: &mut FormatDialog, window: &mut Window, cx: &mut Context<Self>) {
        let previous = parse_degrees(&dialog.align.degrees.read(cx).value());
        dialog.align.draft.toggle_stacked(previous);
        if !dialog.align.draft.stacked() {
            let restored = dialog
                .align
                .draft
                .previous_degrees
                .map(|angle| angle.to_string())
                .unwrap_or_default();
            dialog
                .align
                .degrees
                .update(cx, |state, cx| state.set_value(restored, window, cx));
        }
        dialog.align.degrees_refused = false;
    }

    pub(super) fn click_vertical_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            Self::flip_vertical_text(dialog, window, cx);
            let focus = dialog.align.vertical_text_focus.clone();
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    pub(super) fn pick_dialog_h_align(&mut self, align: HAlign, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.align.draft.pick_horizontal(align);
            cx.notify();
        }
    }

    pub(super) fn pick_dialog_v_align(&mut self, align: VAlign, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.align.draft.pick_vertical(align);
            cx.notify();
        }
    }

    // The first field of the tab shown.
    fn focus_format_body(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.format_dialog.as_ref() else {
            return;
        };
        match dialog.tab {
            FormatTab::Number => dialog.code.update(cx, |state, cx| state.focus(window, cx)),
            // Focus opens on the tab strip, the first Tab stop.
            FormatTab::Alignment => {
                let focus = dialog.tab_focus(dialog.tab).clone();
                window.focus(&focus, cx);
            }
            FormatTab::Font => self.focus_font_name(window, cx),
        }
    }

    // Ctrl+Tab lands on the first field of the new tab; the arrows on the strip stay on it.
    pub(super) fn set_format_tab(
        &mut self,
        tab: FormatTab,
        keep_on_strip: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.format_dialog.as_mut() else {
            return;
        };
        dialog.tab = tab;
        dialog.font.color = None;
        dialog.align.open = None;
        self.format_tab = tab;
        if keep_on_strip {
            let focus = dialog.tab_focus(tab).clone();
            window.focus(&focus, cx);
        } else {
            self.focus_format_body(window, cx);
        }
        cx.notify();
    }

    pub(super) fn step_format_tab(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on_strip = self.focused_in_format(window, cx) == Focused::Strip;
        let Some(tab) = self
            .format_dialog
            .as_ref()
            .map(|dialog| dialog.tab.step(forward))
        else {
            return;
        };
        self.set_format_tab(tab, on_strip, window, cx);
    }

    pub(super) fn cycle_format_focus(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.format_dialog.as_ref() else {
            return;
        };
        dialog_focus::cycle(&dialog.focus, dialog.tab_stops(), forward, window, cx);
    }

    pub(super) fn apply_format_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.last_style = None;
        let Some(dialog) = &self.format_dialog else {
            return;
        };
        let areas = dialog.areas.clone();
        let number = dialog
            .number_edited(cx)
            .then(|| dialog.code.read(cx).value().trim().to_string());
        // A fixed in-range sample: a date code is valid even when the active cell holds
        // a number no date can show, as Excel accepts it and shows ####.
        if let Some(code) = &number
            && let Err(error) = zenkai_engine::format_preview(
                1234.5678,
                code,
                dialog.date_system,
                zenkai_i18n::active().language(),
            )
        {
            self.notify(
                Severity::Warning,
                t!("notice.invalid_number_format", error = error),
                cx,
            );
            return;
        }
        let name = dialog.font.name.read(cx).value().to_string();
        let size = dialog.font.size.read(cx).value().to_string();
        let font = match dialog.font.draft.changes(&name, &size) {
            Ok(font) => font,
            Err(refused) => {
                self.refuse_font(refused, window, cx);
                return;
            }
        };
        let degrees_text = dialog.align.degrees.read(cx).value().to_string();
        let degrees = parse_degrees(&degrees_text);
        if dialog.align.draft.degrees_refused(degrees) {
            self.refuse_degrees(window, cx);
            return;
        }
        let alignment = dialog.align.draft.changes(degrees);
        // Applied where it was opened, never to another sheet or document.
        let unchanged = self.documents.active().is_some_and(|document| {
            dialog.sheet == document.sheet && dialog.generation == document.generation()
        });
        if !unchanged {
            self.close_format_dialog(window, cx);
            self.notify(
                Severity::Warning,
                t!("notice.sheet_changed_reopen_format"),
                cx,
            );
            return;
        }
        let Some(sheet) = self.active_sheet() else {
            return;
        };
        if number.is_some() || !font.is_empty() || !alignment.is_empty() {
            self.edit_on(sheet, window, cx, move |wb, sheet| {
                apply_format(wb, sheet, &areas, number.as_deref(), &font, &alignment)
            });
        }
        self.close_format_dialog(window, cx);
    }

    fn refuse_degrees(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.tab = FormatTab::Alignment;
            dialog.align.degrees_refused = true;
        }
        self.format_tab = FormatTab::Alignment;
        self.focus_degrees(window, cx);
        cx.notify();
    }

    fn refuse_font(&mut self, refused: InvalidFont, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.format_dialog.as_mut() {
            dialog.tab = FormatTab::Font;
            dialog.font.size_refused = refused == InvalidFont::Size;
            dialog.font.color = None;
        }
        self.format_tab = FormatTab::Font;
        match refused {
            InvalidFont::Size => {
                self.focus_font_size(window, cx);
                self.notify(Severity::Warning, t!("notice.invalid_font_size"), cx);
            }
            InvalidFont::Name => {
                self.focus_font_name(window, cx);
                self.notify(Severity::Warning, t!("notice.invalid_font_name"), cx);
            }
        }
    }

    pub(super) fn close_format_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.format_dialog = None;
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Engine, Workbook};
    use zenkai_types::{
        CellPos, FontName, FontSize, Range, Rgb, Rotation, SheetId, StyleChange, Underline,
    };

    use super::apply_format;
    use crate::font_draft::{FontDraft, FontStyle};

    const SHEET: SheetId = SheetId(0);

    fn at(text: &str) -> CellPos {
        CellPos::parse_a1(text).unwrap()
    }

    fn range(text: &str) -> Range {
        Range::parse_a1(text).unwrap()
    }

    fn name(text: &str) -> StyleChange {
        StyleChange::FontName(FontName::new(text).unwrap())
    }

    fn size(points: f64) -> FontSize {
        FontSize::from_points(points).unwrap()
    }

    // A1 is Georgia 14 bold, A2 is Arial 9 italic, as two cells a user formatted by hand.
    fn two_fonts() -> Workbook {
        let mut book = Workbook::new_empty().unwrap();
        for (cell, text) in [("A1", "one"), ("A2", "two")] {
            book.set_input(SHEET, at(cell), text).unwrap();
        }
        let first = [
            name("Georgia"),
            StyleChange::FontSize(size(14.0)),
            StyleChange::Bold(true),
        ];
        for change in first {
            book.apply_style(SHEET, Range::single(at("A1")), change)
                .unwrap();
        }
        let second = [
            name("Arial"),
            StyleChange::FontSize(size(9.0)),
            StyleChange::Italic(true),
        ];
        for change in second {
            book.apply_style(SHEET, Range::single(at("A2")), change)
                .unwrap();
        }
        book
    }

    fn opened(book: &Workbook, cells: &str) -> FontDraft {
        FontDraft::open(book.font_summary(SHEET, range(cells)).unwrap())
    }

    fn apply(book: &mut Workbook, cells: &str, draft: &FontDraft, name: &str, size: &str) {
        let changes = draft.changes(name, size).unwrap();
        apply_format(book, SHEET, &[range(cells)], None, &changes, &[]).unwrap();
    }

    #[test]
    fn an_ok_with_only_the_size_changed_leaves_the_name_and_bold_as_they_were() {
        let mut book = two_fonts();
        let draft = opened(&book, "A1");
        apply(&mut book, "A1", &draft, "Georgia", "20");
        let style = book.cell(SHEET, at("A1")).style;
        assert_eq!(style.font_size, Some(20.0));
        assert_eq!(style.font_name, "Georgia");
        assert!(style.bold);
        assert!(!style.italic);
    }

    #[test]
    fn mixed_settings_stay_untouched_on_ok() {
        let mut book = two_fonts();
        let draft = opened(&book, "A1:A2");
        assert_eq!(draft.style(), None);
        assert_eq!(draft.name_original, None);
        apply(&mut book, "A1:A2", &draft, "", "");
        let first = book.cell(SHEET, at("A1")).style;
        let second = book.cell(SHEET, at("A2")).style;
        assert_eq!(
            (first.font_name.as_str(), first.font_size),
            ("Georgia", Some(14.0))
        );
        assert_eq!(
            (second.font_name.as_str(), second.font_size),
            ("Arial", Some(9.0))
        );
        assert!(first.bold && !first.italic);
        assert!(second.italic && !second.bold);
    }

    #[test]
    fn touching_one_mixed_setting_applies_it_to_every_cell_and_only_it() {
        let mut book = two_fonts();
        let mut draft = opened(&book, "A1:A2");
        draft.toggle_strike();
        apply(&mut book, "A1:A2", &draft, "", "");
        for cell in ["A1", "A2"] {
            assert!(book.cell(SHEET, at(cell)).style.strike, "{cell}");
        }
        let first = book.cell(SHEET, at("A1")).style;
        assert_eq!(first.font_name, "Georgia");
        assert!(first.bold);
    }

    #[test]
    fn a_style_picked_sets_bold_and_italic_for_the_whole_selection() {
        let mut book = two_fonts();
        let mut draft = opened(&book, "A1:A2");
        draft.pick_style(FontStyle::BoldItalic);
        apply(&mut book, "A1:A2", &draft, "", "");
        for cell in ["A1", "A2"] {
            let style = book.cell(SHEET, at(cell)).style;
            assert!(style.bold && style.italic, "{cell}");
        }
    }

    #[test]
    fn one_ok_is_one_undo_step() {
        let mut book = two_fonts();
        let mut draft = opened(&book, "A1");
        draft.pick_style(FontStyle::Italic);
        draft.toggle_underline();
        draft.pick_color(Some(Rgb(0xC0_00_00)));
        apply(&mut book, "A1", &draft, "Verdana", "12.5");
        let after = book.cell(SHEET, at("A1")).style;
        assert_eq!(after.font_name, "Verdana");
        assert_eq!(after.font_size, Some(12.5));
        assert!(after.italic && !after.bold);
        assert_eq!(after.underline, Underline::Single);
        assert_eq!(after.font_color, Some(Rgb(0xC0_00_00)));

        book.undo().unwrap();
        let before = book.cell(SHEET, at("A1")).style;
        assert_eq!(before.font_name, "Georgia");
        assert_eq!(before.font_size, Some(14.0));
        assert!(before.bold && !before.italic);
        assert_eq!(before.underline, Underline::None);
        assert_eq!(before.font_color, None);
    }

    #[test]
    fn the_number_format_goes_in_the_same_undo_step_when_it_was_edited() {
        let mut book = two_fonts();
        let changes = [StyleChange::Strike(true)];
        apply_format(
            &mut book,
            SHEET,
            &[range("A1")],
            Some("0.00%"),
            &changes,
            &[],
        )
        .unwrap();
        let after = book.cell(SHEET, at("A1")).style;
        assert_eq!(after.num_fmt, "0.00%");
        assert!(after.strike);
        book.undo().unwrap();
        let before = book.cell(SHEET, at("A1")).style;
        assert_ne!(before.num_fmt, "0.00%");
        assert!(!before.strike);
    }

    #[test]
    fn an_ok_without_a_number_format_leaves_mixed_formats_alone() {
        let mut book = two_fonts();
        book.apply_style(
            SHEET,
            Range::single(at("A1")),
            StyleChange::NumberFormat(zenkai_types::NumberFormat::Percent),
        )
        .unwrap();
        let draft = opened(&book, "A1:A2");
        apply(&mut book, "A1:A2", &draft, "Verdana", "");
        assert_eq!(book.cell(SHEET, at("A1")).style.num_fmt, "0.00%");
        assert_ne!(book.cell(SHEET, at("A2")).style.num_fmt, "0.00%");
    }

    fn row_pixels(book: &Workbook, a1: &str) -> f32 {
        book.row_sizes(SHEET, &[at(a1).row])[0].pixels
    }

    #[test]
    fn an_ok_with_wrap_and_rotation_gives_the_row_the_taller_of_the_two_in_one_undo_step() {
        let mut book = Workbook::new_empty().unwrap();
        book.set_input(SHEET, at("A1"), "Quarterly revenue")
            .unwrap();
        let depth = book.undo_depth();
        let alignment = [
            StyleChange::Wrap(true),
            StyleChange::Rotation(Rotation::Degrees(90)),
        ];
        apply_format(&mut book, SHEET, &[range("A1")], None, &[], &alignment).unwrap();
        let turned = crate::autofit::rotated_height(Rotation::Degrees(90), "Quarterly revenue");
        assert!((row_pixels(&book, "A1") - turned.unwrap()).abs() <= 1.0);
        assert!(!book.row_sizes(SHEET, &[at("A1").row])[0].own);
        assert_eq!(book.undo_depth(), depth + 1);
        book.undo().unwrap();
        assert_eq!(row_pixels(&book, "A1"), zenkai_types::DEFAULT_ROW_HEIGHT);
    }

    #[test]
    fn wrap_shrink_and_rotation_from_one_ok_are_one_undo_step() {
        let mut book = two_fonts();
        book.apply_style(SHEET, range("A1"), StyleChange::ShrinkToFit(true))
            .unwrap();
        let alignment = [
            StyleChange::Wrap(true),
            StyleChange::ShrinkToFit(false),
            StyleChange::Rotation(Rotation::Degrees(45)),
        ];
        apply_format(&mut book, SHEET, &[range("A1")], None, &[], &alignment).unwrap();
        let after = book.cell(SHEET, at("A1")).style;
        assert!(after.wrap && !after.shrink);
        assert_eq!(after.rotation, Rotation::Degrees(45));

        book.undo().unwrap();
        let before = book.cell(SHEET, at("A1")).style;
        assert!(!before.wrap && before.shrink);
        assert_eq!(before.rotation, Rotation::Off);
    }
}

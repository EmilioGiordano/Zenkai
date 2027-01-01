use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::base::{GlobalState, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::{CellNote, CellPos, CellRef, ColIdx, NoteKind, RowIdx};

use super::Workspace;
use super::note_editor_signature::{
    SIGNATURE_BACK_PADDING, SIGNATURE_BUTTON_RESERVE, SIGNATURE_ROW_HEIGHT,
};
use crate::actions::{CloseNoteCard, Copy, Cut, Paste, Redo, Undo};
use crate::calm::Calm;
use crate::note_card::{
    AUTHOR_FONT_SIZE, AUTHOR_LINE_HEIGHT, BORDER, CardPlacement, EDGE, FONT_SIZE, HINT_FONT_SIZE,
    HINT_GAP, HINT_LINE_HEIGHT, LINE_HEIGHT, MAX_BODY_HEIGHT, MAX_WIDTH, MIN_WIDTH, NoteHover,
    PADDING_X, PADDING_Y, RADIUS, Rect, Side, THREAD_GAP, find_note, find_note_in_range,
    note_description, place, shown_thread,
};
use crate::scroll_thumb;

const SCROLL_GUTTER: f32 = 8.0;
const SCROLL_THUMB_WIDTH: f32 = 4.0;
const MAX_MEASURED_BYTES: usize = 2_000;

struct ShownComment {
    author: SharedString,
    text: SharedString,
}

enum CardContent {
    Note {
        author: Option<SharedString>,
        body: SharedString,
    },
    Thread {
        comments: Vec<ShownComment>,
        more: Option<SharedString>,
        hint: SharedString,
    },
}

struct ShownCard {
    cell: CellPos,
    content: CardContent,
    description: SharedString,
    measured: RefCell<Option<(SharedString, MeasuredCard)>>,
}

impl ShownCard {
    fn of(note: &CellNote) -> ShownCard {
        let content = match note.kind {
            NoteKind::Threaded if !note.thread.is_empty() => {
                let shown = shown_thread(&note.thread, t!("note.thread_unknown_author"));
                let comments = shown
                    .comments
                    .into_iter()
                    .map(|comment| ShownComment {
                        author: SharedString::from(comment.author),
                        text: SharedString::from(comment.text),
                    })
                    .collect();
                let more = (shown.hidden > 0)
                    .then(|| SharedString::from(t!("note.thread_more", count = shown.hidden)));
                CardContent::Thread {
                    comments,
                    more,
                    hint: SharedString::from(t!("note.threaded")),
                }
            }
            NoteKind::Threaded => CardContent::Note {
                author: None,
                body: SharedString::from(t!("note.threaded")),
            },
            NoteKind::Note => CardContent::Note {
                author: note
                    .author
                    .as_deref()
                    .filter(|author| !author.is_empty())
                    .map(|author| SharedString::from(author.to_string())),
                body: SharedString::from(note.text.to_string()),
            },
        };
        ShownCard {
            cell: note.at,
            content,
            description: SharedString::from(note_description(note)),
            measured: RefCell::new(None),
        }
    }

    fn measure(&self, window: &Window, cx: &App) -> MeasuredCard {
        let family = &cx.theme().font_family;
        let cached = self
            .measured
            .borrow()
            .as_ref()
            .and_then(|(cached_family, measured)| (cached_family == family).then_some(*measured));
        if let Some(measured) = cached {
            return measured;
        }
        let measured = match &self.content {
            CardContent::Note { author, body } => {
                let author = author
                    .as_ref()
                    .map_or(CardAuthor::None, CardAuthor::Existing);
                measure_card(author, body, None, 0.0, window, cx)
            }
            CardContent::Thread {
                comments,
                more,
                hint,
            } => measure_thread_card(comments, more.as_ref(), hint, window, cx),
        };
        *self.measured.borrow_mut() = Some((family.clone(), measured));
        measured
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ShownCardContent {
    Note {
        author: Option<String>,
        body: String,
    },
    Thread {
        comments: Vec<(String, String)>,
        more: Option<String>,
        hint: String,
    },
}

pub(super) struct NoteCardState {
    notes: Arc<[CellNote]>,
    hover: NoteHover,
    shown: Option<ShownCard>,
    timer_generation: u64,
    scroll: ScrollHandle,
    scrolled_cell: Option<CellPos>,
    fade_scheduled: Cell<bool>,
    focus: FocusHandle,
    // The sheet scroll origin when the keyboard card opened, so the viewport event from
    // scrolling the active cell into view does not dismiss it.
    pinned_view: Option<(RowIdx, ColIdx)>,
}

impl NoteCardState {
    pub(super) fn new(cx: &mut App) -> NoteCardState {
        NoteCardState {
            notes: Arc::default(),
            hover: NoteHover::default(),
            shown: None,
            timer_generation: 0,
            scroll: ScrollHandle::new(),
            scrolled_cell: None,
            fade_scheduled: Cell::new(false),
            focus: cx.focus_handle(),
            pinned_view: None,
        }
    }

    pub(super) fn notes(&self) -> &[CellNote] {
        &self.notes
    }
}

#[derive(Clone, Copy)]
pub(super) struct MeasuredCard {
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) author_height: f32,
    pub(super) body_height: f32,
    pub(super) hint_height: f32,
}

#[derive(Clone, Copy)]
pub(super) enum CardAuthor<'a> {
    None,
    Existing(&'a SharedString),
    Signature(&'a SharedString),
}

fn measure_single_line(
    text: &SharedString,
    font_size: f32,
    weight: FontWeight,
    max_text_w: f32,
    window: &Window,
    cx: &App,
) -> f32 {
    let mut line_font = font(cx.theme().font_family.clone());
    line_font.weight = weight;
    let run = TextRun {
        len: text.len(),
        font: line_font,
        color: cx.theme().foreground,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.clone(), px(font_size), &[run], None);
    f32::from(line.width).min(max_text_w)
}

fn measure_wrapped_text(text: &SharedString, wrap_w: f32, window: &Window, cx: &App) -> (f32, f32) {
    let run = TextRun {
        len: text.len(),
        font: font(cx.theme().font_family.clone()),
        color: cx.theme().foreground,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    match window.text_system().shape_text(
        text.clone(),
        px(FONT_SIZE),
        &[run],
        Some(px(wrap_w)),
        None,
    ) {
        Ok(lines) => {
            let mut widest = 0.0_f32;
            let mut total_h = 0.0_f32;
            for line in lines {
                let measured = line.size(px(LINE_HEIGHT));
                widest = widest.max(f32::from(measured.width));
                total_h += f32::from(measured.height);
            }
            (widest.min(wrap_w), total_h.max(LINE_HEIGHT))
        }
        Err(error) => {
            tracing::debug!(%error, "could not measure note card text");
            (wrap_w, MAX_BODY_HEIGHT)
        }
    }
}

pub(super) fn measure_card(
    author: CardAuthor<'_>,
    text: &SharedString,
    hint: Option<&str>,
    right_margin: f32,
    window: &Window,
    cx: &App,
) -> MeasuredCard {
    let chrome_x = 2.0 * (PADDING_X + BORDER);
    let chrome_y = 2.0 * (PADDING_Y + BORDER);
    let max_text_w = (MAX_WIDTH - chrome_x).max(1.0);
    let family = cx.theme().font_family.clone();
    let color = cx.theme().foreground;

    let (author_w, author_h) = match author {
        CardAuthor::None => (0.0, 0.0),
        CardAuthor::Existing(author) => (
            measure_single_line(
                author,
                AUTHOR_FONT_SIZE,
                FontWeight::SEMIBOLD,
                max_text_w,
                window,
                cx,
            ),
            AUTHOR_LINE_HEIGHT,
        ),
        CardAuthor::Signature(name) => {
            let mut signed_font = font(family.clone());
            signed_font.weight = FontWeight::SEMIBOLD;
            let signed_run = TextRun {
                len: name.len(),
                font: signed_font,
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let signed_line = window.text_system().shape_line(
                name.clone(),
                px(AUTHOR_FONT_SIZE),
                &[signed_run],
                None,
            );
            let signed_w = f32::from(signed_line.width) + SIGNATURE_BUTTON_RESERVE;

            let restore = SharedString::from(t!("note.sign_as", name = name.as_ref()));
            let restore_run = TextRun {
                len: restore.len(),
                font: font(family),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let restore_line = window.text_system().shape_line(
                restore,
                px(AUTHOR_FONT_SIZE),
                &[restore_run],
                None,
            );
            let restore_w = f32::from(restore_line.width) + SIGNATURE_BACK_PADDING;

            (
                signed_w.max(restore_w).min(max_text_w),
                SIGNATURE_ROW_HEIGHT,
            )
        }
    };

    let (hint_w, hint_h) = match hint {
        Some(hint) => {
            let hint_str = SharedString::from(hint.to_string());
            (
                measure_single_line(
                    &hint_str,
                    HINT_FONT_SIZE,
                    FontWeight::NORMAL,
                    max_text_w,
                    window,
                    cx,
                ),
                HINT_GAP + HINT_LINE_HEIGHT,
            )
        }
        None => (0.0, 0.0),
    };

    let (body_w, body_h) = if text.is_empty() {
        (0.0, LINE_HEIGHT)
    } else if text.len() > MAX_MEASURED_BYTES {
        (max_text_w, MAX_BODY_HEIGHT + LINE_HEIGHT)
    } else {
        measure_wrapped_text(text, max_text_w - right_margin, window, cx)
    };

    let gutter = if body_h > MAX_BODY_HEIGHT {
        right_margin.max(SCROLL_GUTTER)
    } else {
        right_margin
    };
    let content_w = body_w.max(author_w).max(hint_w) + gutter + 2.0;
    let width = (content_w.ceil() + chrome_x).clamp(MIN_WIDTH, MAX_WIDTH);
    let height = (chrome_y + author_h + body_h.min(MAX_BODY_HEIGHT) + hint_h).ceil();
    MeasuredCard {
        width,
        height,
        author_height: author_h,
        body_height: body_h,
        hint_height: hint_h,
    }
}

fn measure_thread_card(
    comments: &[ShownComment],
    more: Option<&SharedString>,
    hint: &SharedString,
    window: &Window,
    cx: &App,
) -> MeasuredCard {
    let chrome_x = 2.0 * (PADDING_X + BORDER);
    let chrome_y = 2.0 * (PADDING_Y + BORDER);
    let max_text_w = (MAX_WIDTH - chrome_x).max(1.0);

    let (more_w, more_h) = match more {
        Some(more) => (
            measure_single_line(
                more,
                HINT_FONT_SIZE,
                FontWeight::NORMAL,
                max_text_w,
                window,
                cx,
            ),
            HINT_GAP + HINT_LINE_HEIGHT,
        ),
        None => (0.0, 0.0),
    };
    let hint_w = measure_single_line(
        hint,
        HINT_FONT_SIZE,
        FontWeight::NORMAL,
        max_text_w,
        window,
        cx,
    );
    let hint_h = more_h + HINT_GAP + HINT_LINE_HEIGHT;

    let mut widest = 0.0_f32;
    let mut body_h = 0.0_f32;
    let mut measured_bytes = 0usize;
    for (index, comment) in comments.iter().enumerate() {
        if index > 0 {
            body_h += THREAD_GAP;
        }
        let author_w = measure_single_line(
            &comment.author,
            AUTHOR_FONT_SIZE,
            FontWeight::SEMIBOLD,
            max_text_w,
            window,
            cx,
        );
        widest = widest.max(author_w);
        body_h += AUTHOR_LINE_HEIGHT;
        if !comment.text.is_empty() {
            measured_bytes = measured_bytes.saturating_add(comment.text.len());
            if measured_bytes > MAX_MEASURED_BYTES {
                widest = max_text_w;
                body_h = body_h.max(MAX_BODY_HEIGHT + LINE_HEIGHT);
                break;
            }
            let (text_w, text_h) = measure_wrapped_text(&comment.text, max_text_w, window, cx);
            widest = widest.max(text_w);
            body_h += text_h;
        }
        if body_h > MAX_BODY_HEIGHT && widest >= max_text_w {
            break;
        }
    }

    let gutter = if body_h > MAX_BODY_HEIGHT {
        SCROLL_GUTTER
    } else {
        0.0
    };
    let content_w = widest.max(more_w).max(hint_w) + gutter + 2.0;
    let width = (content_w.ceil() + chrome_x).clamp(MIN_WIDTH, MAX_WIDTH);
    let height = (chrome_y + body_h.min(MAX_BODY_HEIGHT) + hint_h).ceil();
    MeasuredCard {
        width,
        height,
        author_height: 0.0,
        body_height: body_h,
        hint_height: hint_h,
    }
}

impl Workspace {
    pub(super) fn apply_sheet_notes(&mut self, notes: Arc<[CellNote]>, cx: &mut Context<Self>) {
        let same = Arc::ptr_eq(&self.note_card.notes, &notes) || *self.note_card.notes == *notes;
        self.note_card.notes = notes;
        self.follow_note_editor(cx);
        if same {
            return;
        }
        self.note_card.shown = None;
        let marks: HashSet<CellPos> = self.note_card.notes.iter().map(|note| note.at).collect();
        self.grid
            .update(cx, |grid, cx| grid.set_note_marks(marks, cx));
        let before = self.note_card.hover.shown_cell();
        let was_pinned = self.note_card.hover.is_pinned();
        let notes = Arc::clone(&self.note_card.notes);
        self.note_card.hover.retain_notes(|pos| {
            find_note(&notes, pos).is_some_and(|note| {
                !was_pinned || (note.kind == NoteKind::Threaded && !note.thread.is_empty())
            })
        });
        if !self.note_card.hover.is_pinned() {
            self.note_card.pinned_view = None;
        }
        self.sync_note_outline(cx);
        self.schedule_note_hover_timer(cx);
        if before != self.note_card.hover.shown_cell() {
            cx.notify();
        }
    }

    pub(super) fn note_card_is_keyboard_open(&self) -> bool {
        self.note_card.hover.is_pinned()
    }

    pub(super) fn note_card_holds_focus(&self, window: &Window) -> bool {
        self.note_card.focus.is_focused(window)
    }

    pub(super) fn open_thread_card_from_keyboard(
        &mut self,
        note: &CellNote,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.grid.update(cx, |grid, cx| grid.scroll_to_active(cx));
        let view = self.grid.read(cx).view_state();
        self.note_card.pinned_view = Some((view.top, view.left));
        self.note_card.hover.open_from_keyboard(note.at);
        self.note_card.shown = Some(ShownCard::of(note));
        self.note_card.timer_generation += 1;
        self.note_card.scroll.set_offset(point(px(0.0), px(0.0)));
        self.note_card.scrolled_cell = Some(note.at);
        self.note_card.fade_scheduled.set(false);
        self.sync_note_outline(cx);
        window.focus(&self.note_card.focus, cx);
        cx.notify();
    }

    pub(super) fn close_keyboard_note_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.note_card.hover.is_pinned() {
            return;
        }
        self.note_card.hover.hide_for_interaction();
        self.note_card.pinned_view = None;
        self.note_card.timer_generation += 1;
        self.note_card.fade_scheduled.set(false);
        self.sync_note_outline(cx);
        if self.note_card_holds_focus(window) {
            let focus = self.grid.focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    pub(super) fn release_note_card_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.note_card_holds_focus(window) && !self.note_card.hover.is_pinned() {
            let focus = self.grid.focus_handle(cx);
            window.focus(&focus, cx);
        }
    }

    // The keys of the card are its own only while it is drawn with the focus.
    pub(super) fn close_lost_note_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.note_card.hover.is_pinned() {
            return;
        }
        if !self.note_card_holds_focus(window) {
            self.close_keyboard_note_card(window, cx);
            return;
        }
        // The grid knows where its cells are only after it draws them.
        let this = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            if let Err(error) = this.update(cx, |this, cx| {
                if this.placed_note_card(window, cx).is_none() {
                    this.close_keyboard_note_card(window, cx);
                }
            }) {
                tracing::debug!(%error, "workspace closed while a comment was open");
            }
        });
    }

    pub(super) fn dismiss_note_hover_on_viewport(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pinned) = self.note_card.pinned_view {
            let view = self.grid.read(cx).view_state();
            if (view.top, view.left) == pinned {
                return;
            }
        }
        self.dismiss_note_hover(cx);
        self.release_note_card_focus(window, cx);
    }

    fn on_note_card_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.note_card.hover.is_pinned() {
            return;
        }
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if !modifiers.control && !modifiers.alt && !modifiers.platform && !modifiers.shift {
            let offset = self.note_card.scroll.offset();
            let furthest = self.note_card.scroll.max_offset().y;
            let page = self
                .note_card
                .scroll
                .bounds()
                .size
                .height
                .max(px(LINE_HEIGHT));
            let line = px(LINE_HEIGHT);
            let target = match keystroke.key.as_str() {
                "down" => Some(offset.y - line),
                "up" => Some(offset.y + line),
                "pagedown" => Some(offset.y - page),
                "pageup" => Some(offset.y + page),
                "home" => Some(px(0.0)),
                "end" => Some(-furthest),
                _ => None,
            };
            if let Some(target) = target {
                self.note_card
                    .scroll
                    .set_offset(point(offset.x, target.max(-furthest).min(px(0.0))));
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        if !modifiers.control
            && !modifiers.alt
            && !modifiers.platform
            && !modifiers.function
            && keystroke
                .key_char
                .as_deref()
                .is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
        {
            self.close_keyboard_note_card(window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn clear_sheet_notes(&mut self, cx: &mut Context<Self>) {
        self.reset_note_hover(cx);
        self.note_card.notes = Arc::default();
        self.grid.update(cx, |grid, cx| {
            grid.set_note_marks(HashSet::new(), cx);
            grid.set_active_note_description(SharedString::default(), cx);
        });
    }

    pub(super) fn reset_note_hover(&mut self, cx: &mut Context<Self>) {
        let was_shown = self.note_card.hover.shown_cell().is_some();
        self.note_card.hover.reset();
        self.note_card.pinned_view = None;
        self.note_card.timer_generation += 1;
        self.note_card.scrolled_cell = None;
        self.note_card.fade_scheduled.set(false);
        self.sync_note_outline(cx);
        if was_shown {
            cx.notify();
        }
    }

    pub(super) fn dismiss_note_hover(&mut self, cx: &mut Context<Self>) {
        let was_shown = self.note_card.hover.shown_cell().is_some();
        self.note_card.hover.hide_for_interaction();
        self.note_card.pinned_view = None;
        self.note_card.timer_generation += 1;
        self.note_card.fade_scheduled.set(false);
        self.sync_note_outline(cx);
        if was_shown {
            cx.notify();
        }
    }

    pub(super) fn dismiss_note_card_on_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.note_card.hover.escape() {
            return false;
        }
        self.note_card.pinned_view = None;
        self.note_card.timer_generation += 1;
        self.note_card.fade_scheduled.set(false);
        self.sync_note_outline(cx);
        cx.notify();
        true
    }

    pub(super) fn dismiss_note_hover_if_blocked(&mut self, cx: &mut Context<Self>) {
        let active = self.note_card.hover.shown_cell().is_some()
            || self.note_card.hover.next_deadline().is_some();
        if active && self.note_hover_blocked(cx) {
            self.dismiss_note_hover(cx);
        }
    }

    pub(super) fn sync_active_note_description(&mut self, cx: &mut Context<Self>) {
        let grid = self.grid.read(cx);
        let active = grid.selection().active;
        let note = match grid.merge_at(active) {
            Some(merge) => find_note_in_range(&self.note_card.notes, merge),
            None => find_note(&self.note_card.notes, active),
        };
        let description: SharedString = note
            .map(note_description)
            .map(SharedString::from)
            .unwrap_or_default();
        self.grid.update(cx, |grid, cx| {
            grid.set_active_note_description(description, cx)
        });
    }

    pub(super) fn on_note_hover_cell(&mut self, cell: Option<CellPos>, cx: &mut Context<Self>) {
        if self.note_hover_blocked(cx) {
            self.dismiss_note_hover(cx);
            return;
        }
        let before = self.note_card.hover.shown_cell();
        let now = cx.background_executor().now();
        self.note_card.hover.pointer_cell(cell, now);
        self.sync_note_outline(cx);
        self.schedule_note_hover_timer(cx);
        if before != self.note_card.hover.shown_cell() {
            cx.notify();
        }
    }

    fn on_note_card_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.note_hover_blocked(cx) {
            self.dismiss_note_hover(cx);
            return;
        }
        let now = cx.background_executor().now();
        self.note_card.hover.pointer_card(hovered, now);
        self.schedule_note_hover_timer(cx);
    }

    fn schedule_note_hover_timer(&mut self, cx: &mut Context<Self>) {
        self.note_card.timer_generation += 1;
        let Some(deadline) = self.note_card.hover.next_deadline() else {
            return;
        };
        let generation = self.note_card.timer_generation;
        let now = cx.background_executor().now();
        let delay = deadline.saturating_duration_since(now);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let update = this.update(cx, |this, cx| {
                if this.note_card.timer_generation != generation {
                    return;
                }
                if this.note_hover_blocked(cx) {
                    this.dismiss_note_hover(cx);
                    return;
                }
                let before = this.note_card.hover.shown_cell();
                let now = cx.background_executor().now();
                this.note_card.hover.advance(now);
                let after = this.note_card.hover.shown_cell();
                if after != this.note_card.scrolled_cell {
                    this.note_card.scroll.set_offset(point(px(0.0), px(0.0)));
                    this.note_card.scrolled_cell = after;
                }
                this.sync_note_outline(cx);
                this.schedule_note_hover_timer(cx);
                if before != after {
                    cx.notify();
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed before note hover timer");
            }
        })
        .detach();
    }

    fn sync_shown_card(&mut self) {
        let Some(cell) = self.note_card.hover.shown_cell() else {
            self.note_card.shown = None;
            return;
        };
        if self
            .note_card
            .shown
            .as_ref()
            .is_some_and(|card| card.cell == cell)
        {
            return;
        }
        self.note_card.shown = find_note(&self.note_card.notes, cell).map(ShownCard::of);
    }

    pub(super) fn sync_note_outline(&mut self, cx: &mut Context<Self>) {
        self.sync_shown_card();
        let shown = self
            .note_editor_outline_cell()
            .or_else(|| self.note_card.hover.shown_cell());
        self.grid
            .update(cx, |grid, cx| grid.set_note_outline(shown, cx));
    }

    fn click_through_note_card(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_note_hover(cx);
        self.grid
            .update(cx, |grid, cx| grid.click_under(event, window, cx));
    }

    fn right_click_through_note_card(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_note_hover(cx);
        self.grid
            .update(cx, |grid, cx| grid.right_click_under(event, window, cx));
    }

    fn review_popover_open(&self, cx: &App) -> bool {
        let Some(document) = self.documents.active() else {
            return false;
        };
        let cell = CellRef {
            sheet: document.sheet,
            pos: self.grid.read(cx).selection().active,
        };
        document.review.find(cell).is_some()
    }

    fn note_hover_blocked(&self, cx: &App) -> bool {
        self.documents.sheet_on_screen().is_none()
            || self.chat_fills_window()
            || self.user_is_editing(cx)
            || self.grid.read(cx).is_pointer_busy()
            || self.panels_dragging()
            || self.prompts.blocks_input()
            || self.a_dialog_covers_the_cells()
            || self.filter_list.is_some()
            || self.error_menu.is_some()
            || self.palette.is_some()
            || self.search.is_some()
            || self.theme_picker.is_some()
            || self.messages.is_some()
            || self.rename.is_some()
            || self.go_to.is_some()
            || self.review_popover_open(cx)
            || GlobalState::is_in_deferred_context(cx)
    }

    #[cfg(test)]
    pub(super) fn shown_note_card_measured(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<MeasuredCard> {
        self.note_card
            .shown
            .as_ref()
            .map(|card| card.measure(window, cx))
    }

    #[cfg(test)]
    pub(super) fn shown_note_card_content(&self) -> Option<ShownCardContent> {
        let shown = self.note_card.shown.as_ref()?;
        Some(match &shown.content {
            CardContent::Note { author, body } => ShownCardContent::Note {
                author: author.as_ref().map(ToString::to_string),
                body: body.to_string(),
            },
            CardContent::Thread {
                comments,
                more,
                hint,
            } => ShownCardContent::Thread {
                comments: comments
                    .iter()
                    .map(|comment| (comment.author.to_string(), comment.text.to_string()))
                    .collect(),
                more: more.as_ref().map(ToString::to_string),
                hint: hint.to_string(),
            },
        })
    }

    #[cfg(test)]
    pub(super) fn shown_note_card_description(&self) -> Option<String> {
        self.note_card
            .shown
            .as_ref()
            .map(|card| card.description.to_string())
    }

    #[cfg(test)]
    pub(super) fn note_card_scroll_offset_y(&self) -> f32 {
        f32::from(self.note_card.scroll.offset().y)
    }

    #[cfg(test)]
    pub(super) fn note_card_max_scroll_y(&self) -> f32 {
        f32::from(self.note_card.scroll.max_offset().y)
    }

    #[cfg(test)]
    pub(super) fn note_card_focus_handle(&self) -> FocusHandle {
        self.note_card.focus.clone()
    }

    fn placed_note_card(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<(&ShownCard, MeasuredCard, CardPlacement)> {
        let cell = self.note_card.hover.shown_cell()?;
        let shown = self
            .note_card
            .shown
            .as_ref()
            .filter(|card| card.cell == cell)?;
        let grid = self.grid.read(cx);
        let (left, top, right, bottom) = grid.note_cell_rect(cell)?;
        let (grid_w, grid_h) = grid.grid_size();
        let measured = shown.measure(window, cx);
        let placed = place(
            Rect {
                left,
                top,
                right,
                bottom,
            },
            grid_w,
            grid_h,
            measured.width,
            measured.height,
        )?;
        Some((shown, measured, placed))
    }

    pub(super) fn render_note_card(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if self.note_hover_blocked(cx) {
            return None;
        }
        let (shown, measured, placed) = self.placed_note_card(window, cx)?;
        let (grid_w, grid_h) = self.grid.read(cx).grid_size();
        let pinned = self.note_card.hover.is_pinned();

        let opacity = self
            .note_card
            .hover
            .opacity(cx.background_executor().now(), cx.reduce_motion());
        if opacity < 1.0 && !self.note_card.fade_scheduled.get() {
            self.note_card.fade_scheduled.set(true);
            let this = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                if let Err(error) = this.update(cx, |this, cx| {
                    this.note_card.fade_scheduled.set(false);
                    cx.notify();
                }) {
                    tracing::debug!(%error, "workspace closed during note card fade");
                }
            });
        }

        let calm = Calm::of(cx);
        let chrome_y = 2.0 * (PADDING_Y + BORDER);
        let body_max_h =
            (placed.max_height - chrome_y - measured.author_height - measured.hint_height)
                .clamp(1.0, MAX_BODY_HEIGHT);
        let scrolls = measured.body_height > body_max_h;

        let outside_click = pinned.then(|| {
            let workspace = cx.entity().downgrade();
            canvas(
                |bounds, _, _| bounds,
                move |bounds, _, window, _| {
                    let workspace = workspace.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture || bounds.contains(&event.position) {
                            return;
                        }
                        if let Err(error) = workspace.update(cx, |this, cx| {
                            this.close_keyboard_note_card(window, cx);
                        }) {
                            tracing::debug!(
                                %error,
                                "workspace closed before note card outside click"
                            );
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });

        let card = calm
            .float(v_flex().id("note-card"), RADIUS)
            .debug_selector(|| "note-card".to_string())
            .occlude()
            .absolute()
            .px(px(PADDING_X))
            .py(px(PADDING_Y))
            .w(px(placed.max_width))
            .max_w(px(placed.max_width))
            .max_h(px(placed.max_height))
            .overflow_hidden()
            .opacity(opacity)
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .when(pinned, |card| {
                card.key_context("NoteCard")
                    .track_focus(&self.note_card.focus)
                    .role(Role::Dialog)
                    .aria_label(shown.description.clone())
                    .border_color(calm.keyboard_border())
                    .shadow([calm.lift(), calm.field_focus()].concat())
                    .on_action(cx.listener(|this, _: &CloseNoteCard, window, cx| {
                        this.close_keyboard_note_card(window, cx);
                    }))
                    .on_key_down(cx.listener(Self::on_note_card_key_down))
                    .on_action(|_: &Undo, _, _| {})
                    .on_action(|_: &Redo, _, _| {})
                    .on_action(|_: &Copy, _, _| {})
                    .on_action(|_: &Cut, _, _| {})
                    .on_action(|_: &Paste, _, _| {})
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            })
            .when(!pinned, |card| {
                card.on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    this.on_note_card_hover(*hovered, cx);
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.click_through_note_card(event, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        this.right_click_through_note_card(event, window, cx);
                    }),
                )
            });

        let card = match placed.side {
            Side::Right | Side::Below => card.left(px(placed.x)).top(px(placed.y)),
            Side::Left => card
                .right(px((grid_w - (placed.x + placed.max_width)).max(EDGE)))
                .top(px(placed.y)),
            Side::Above => card
                .left(px(placed.x))
                .bottom(px((grid_h - (placed.y + placed.max_height)).max(EDGE))),
        };

        let (author, body_content, more, hint) = match &shown.content {
            CardContent::Note { author, body } => {
                (author.clone(), body.clone().into_any_element(), None, None)
            }
            CardContent::Thread {
                comments,
                more,
                hint,
            } => {
                let list = v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(THREAD_GAP))
                    .children(comments.iter().enumerate().map(|(index, comment)| {
                        v_flex()
                            .debug_selector(move || format!("note-card-comment-{index}"))
                            .w_full()
                            .min_w_0()
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(AUTHOR_FONT_SIZE))
                                    .line_height(px(AUTHOR_LINE_HEIGHT))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(calm.muted_text)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(comment.author.clone()),
                            )
                            .when(!comment.text.is_empty(), |block| {
                                block.child(
                                    div()
                                        .min_w_0()
                                        .text_size(px(FONT_SIZE))
                                        .line_height(px(LINE_HEIGHT))
                                        .child(comment.text.clone()),
                                )
                            })
                    }))
                    .into_any_element();
                (None, list, more.clone(), Some(hint.clone()))
            }
        };

        let body_scroll = div()
            .id("note-card-body")
            .debug_selector(|| "note-card-body".to_string())
            .track_scroll(&self.note_card.scroll)
            .overflow_y_scroll()
            .min_h_0()
            .min_w_0()
            .max_h(px(body_max_h))
            .text_size(px(FONT_SIZE))
            .line_height(px(LINE_HEIGHT))
            .when(scrolls, |body| body.pr(px(SCROLL_GUTTER)))
            .child(body_content);

        let body = v_flex()
            .relative()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(body_scroll)
            .when(scrolls, |container| {
                container.child(scroll_thumb::overlay_of_width(
                    &self.note_card.scroll,
                    "note-card-scrollbar",
                    calm.muted_text,
                    SCROLL_THUMB_WIDTH,
                ))
            });

        Some(
            card.children(outside_click)
                .children(author.map(|author| {
                    div()
                        .flex_none()
                        .text_size(px(AUTHOR_FONT_SIZE))
                        .line_height(px(AUTHOR_LINE_HEIGHT))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(calm.muted_text)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(author)
                }))
                .child(body)
                .children(more.map(|more| {
                    div()
                        .debug_selector(|| "note-card-thread-more".to_string())
                        .flex_none()
                        .mt(px(HINT_GAP))
                        .text_size(px(HINT_FONT_SIZE))
                        .line_height(px(HINT_LINE_HEIGHT))
                        .text_color(calm.muted_text)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(more)
                }))
                .children(hint.map(|hint| {
                    div()
                        .debug_selector(|| "note-card-hint".to_string())
                        .flex_none()
                        .mt(px(HINT_GAP))
                        .text_size(px(HINT_FONT_SIZE))
                        .line_height(px(HINT_LINE_HEIGHT))
                        .text_color(calm.muted_text)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(hint)
                })),
        )
    }
}

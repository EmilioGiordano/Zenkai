use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::Arc;

use gpui_kit::base::{GlobalState, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::{CellNote, CellPos, CellRef, NoteKind};

use super::Workspace;
use super::note_editor_signature::{
    SIGNATURE_BACK_PADDING, SIGNATURE_BUTTON_RESERVE, SIGNATURE_ROW_HEIGHT,
};
use crate::calm::Calm;
use crate::note_card::{
    AUTHOR_FONT_SIZE, AUTHOR_LINE_HEIGHT, BORDER, EDGE, FONT_SIZE, HINT_FONT_SIZE, HINT_GAP,
    HINT_LINE_HEIGHT, LINE_HEIGHT, MAX_BODY_HEIGHT, MAX_WIDTH, MIN_WIDTH, NoteHover, PADDING_X,
    PADDING_Y, RADIUS, Rect, Side, find_note, find_note_in_range, note_description, place,
};
use crate::scroll_thumb;

const SCROLL_GUTTER: f32 = 8.0;
const SCROLL_THUMB_WIDTH: f32 = 4.0;
const MAX_MEASURED_BYTES: usize = 2_000;

struct ShownCard {
    cell: CellPos,
    author: Option<SharedString>,
    body: SharedString,
    measured: RefCell<Option<(SharedString, MeasuredCard)>>,
}

impl ShownCard {
    fn of(note: &CellNote) -> ShownCard {
        let (author, body) = match note.kind {
            NoteKind::Threaded => (None, SharedString::from(t!("note.threaded"))),
            NoteKind::Note => (
                note.author
                    .as_deref()
                    .filter(|author| !author.is_empty())
                    .map(|author| SharedString::from(author.to_string())),
                SharedString::from(note.text.to_string()),
            ),
        };
        ShownCard {
            cell: note.at,
            author,
            body,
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
        let author = self
            .author
            .as_ref()
            .map_or(CardAuthor::None, CardAuthor::Existing);
        let measured = measure_card(author, &self.body, None, 0.0, window, cx);
        *self.measured.borrow_mut() = Some((family.clone(), measured));
        measured
    }
}

pub(super) struct NoteCardState {
    notes: Arc<[CellNote]>,
    hover: NoteHover,
    shown: Option<ShownCard>,
    timer_generation: u64,
    scroll: ScrollHandle,
    scrolled_cell: Option<CellPos>,
    fade_scheduled: Cell<bool>,
}

impl NoteCardState {
    pub(super) fn notes(&self) -> &[CellNote] {
        &self.notes
    }
}

impl Default for NoteCardState {
    fn default() -> NoteCardState {
        NoteCardState {
            notes: Arc::default(),
            hover: NoteHover::default(),
            shown: None,
            timer_generation: 0,
            scroll: ScrollHandle::new(),
            scrolled_cell: None,
            fade_scheduled: Cell::new(false),
        }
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
        CardAuthor::Existing(author) => {
            let mut author_font = font(family.clone());
            author_font.weight = FontWeight::SEMIBOLD;
            let run = TextRun {
                len: author.len(),
                font: author_font,
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line =
                window
                    .text_system()
                    .shape_line(author.clone(), px(AUTHOR_FONT_SIZE), &[run], None);
            (f32::from(line.width).min(max_text_w), AUTHOR_LINE_HEIGHT)
        }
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
                font: font(family.clone()),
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
            let run = TextRun {
                len: hint_str.len(),
                font: font(family.clone()),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(hint_str, px(HINT_FONT_SIZE), &[run], None);
            (
                f32::from(line.width).min(max_text_w),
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
        let run = TextRun {
            len: text.len(),
            font: font(family),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        match window.text_system().shape_text(
            text.clone(),
            px(FONT_SIZE),
            &[run],
            Some(px(max_text_w - right_margin)),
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
                (
                    widest.min(max_text_w - right_margin),
                    total_h.max(LINE_HEIGHT),
                )
            }
            Err(error) => {
                tracing::debug!(%error, "could not measure note card text");
                (max_text_w, MAX_BODY_HEIGHT)
            }
        }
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
        let notes = Arc::clone(&self.note_card.notes);
        self.note_card
            .hover
            .retain_notes(|pos| find_note(&notes, pos).is_some());
        self.sync_note_outline(cx);
        self.schedule_note_hover_timer(cx);
        if before != self.note_card.hover.shown_cell() {
            cx.notify();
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

    pub(super) fn render_note_card(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if self.note_hover_blocked(cx) {
            return None;
        }
        let (cell, _) = self.note_card.hover.shown()?;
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
            (placed.max_height - chrome_y - measured.author_height).clamp(1.0, MAX_BODY_HEIGHT);
        let scrolls = measured.body_height > body_max_h;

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
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.on_note_card_hover(*hovered, cx);
            }))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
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
            );

        let card = match placed.side {
            Side::Right | Side::Below => card.left(px(placed.x)).top(px(placed.y)),
            Side::Left => card
                .right(px((grid_w - (placed.x + placed.max_width)).max(EDGE)))
                .top(px(placed.y)),
            Side::Above => card
                .left(px(placed.x))
                .bottom(px((grid_h - (placed.y + placed.max_height)).max(EDGE))),
        };

        let author = shown.author.clone();
        let body_text = shown.body.clone();

        let body_scroll = div()
            .id("note-card-body")
            .track_scroll(&self.note_card.scroll)
            .overflow_y_scroll()
            .min_h_0()
            .min_w_0()
            .max_h(px(body_max_h))
            .text_size(px(FONT_SIZE))
            .line_height(px(LINE_HEIGHT))
            .when(scrolls, |body| body.pr(px(SCROLL_GUTTER)))
            .child(body_text);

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
            card.children(author.map(|author| {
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
            .child(body),
        )
    }
}

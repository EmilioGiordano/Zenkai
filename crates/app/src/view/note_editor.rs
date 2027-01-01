use gpui_kit::base::v_flex;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Sizable, Size};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_engine::{Engine, EngineError};
use zenkai_grid::Grid;
use zenkai_i18n::t;
use zenkai_types::{
    CellPos, ColIdx, NoteEdit, NoteKind, NotesDeleted, RowIdx, SheetId, WorkbookId,
};

use super::note_card::{CardAuthor, measure_card};
use super::note_editor_dialog::{NoteDialog, NoteQuestion};
use super::note_editor_signature::{SignatureMode, note_signature, render_signature_row};
use super::{Severity, Workspace};
use crate::actions::{Copy, Cut, FocusPreviousControl, Paste, Redo, Undo};
use crate::calm::Calm;
use crate::note_card::{
    AUTHOR_FONT_SIZE, AUTHOR_LINE_HEIGHT, BORDER, EDGE, FONT_SIZE, HINT_FONT_SIZE, HINT_GAP,
    HINT_LINE_HEIGHT, LINE_HEIGHT, MAX_BODY_HEIGHT, MAX_EDITOR_LINES, MAX_NOTE_UTF16, PADDING_X,
    PADDING_Y, RADIUS, Rect, Side, cut_to_utf16_limit, find_active_note, place,
};
use crate::selection_menu::NoteEntry;

// The text box of gpui-component wraps this much before its right edge, for the caret and the
// scroll bar.
const INPUT_RIGHT_MARGIN: f32 = 10.0;

#[derive(Clone)]
pub(super) struct Theirs {
    pub(super) at: CellPos,
    pub(super) text: SharedString,
    pub(super) author: Option<SharedString>,
    pub(super) styled: bool,
}

pub(super) enum NoteTarget {
    New {
        signature: SignatureMode,
    },
    Existing {
        author: Option<SharedString>,
        original: SharedString,
        styled: bool,
        style_confirmed: bool,
    },
}

pub(super) struct NoteEditor {
    pub(super) document: WorkbookId,
    pub(super) generation: u64,
    pub(super) sheet: SheetId,
    pub(super) cell: CellPos,
    pub(super) target: NoteTarget,
    pub(super) gone: bool,
    pub(super) conflict: Option<Theirs>,
    pub(super) moves_seen: u64,
    pub(super) input: Entity<TextareaState>,
    pub(super) signature_focus: FocusHandle,
    pub(super) dialog: Option<NoteDialog>,
    // Where the system has no menus, as on Linux, the one of the text box is drawn in the
    // window, outside the card: the next click is on it or only closes it.
    pub(super) menu_asked: bool,
    pub(super) _subscription: Subscription,
}

impl NoteEditor {
    pub(super) fn is_new(&self) -> bool {
        matches!(self.target, NoteTarget::New { .. })
    }

    pub(super) fn original(&self) -> &str {
        match &self.target {
            NoteTarget::New { .. } => "",
            NoteTarget::Existing { original, .. } => original.as_ref(),
        }
    }

    pub(super) fn has_signature_row(&self, cx: &App) -> bool {
        self.is_new() && note_signature(cx).is_some()
    }

    pub(super) fn is_new_signed(&self, cx: &App) -> bool {
        matches!(
            self.target,
            NoteTarget::New {
                signature: SignatureMode::Signed
            }
        ) && note_signature(cx).is_some()
    }

    pub(super) fn author_prefix_utf16(&self, cx: &App) -> usize {
        let author = match &self.target {
            NoteTarget::New { signature } => signature.author(cx),
            NoteTarget::Existing { author, .. } => author.as_deref(),
        };
        author_prefix_utf16(author)
    }
}

fn cell_is_hidden(grid: &Grid, pos: CellPos) -> bool {
    let layout = grid.layout();
    match grid.merge_at(pos) {
        Some(merge) => {
            let rows_hidden = (merge.start.row.get()..=merge.end.row.get())
                .all(|row| layout.row_height(RowIdx::clamped(i64::from(row))) <= 0.0);
            let cols_hidden = (merge.start.col.get()..=merge.end.col.get())
                .all(|col| layout.col_width(ColIdx::clamped(i64::from(col))) <= 0.0);
            rows_hidden || cols_hidden
        }
        None => layout.row_height(pos.row) <= 0.0 || layout.col_width(pos.col) <= 0.0,
    }
}

fn author_prefix_utf16(author: Option<&str>) -> usize {
    author.map_or(0, |author| {
        (author.encode_utf16().count() + 2).min(MAX_NOTE_UTF16)
    })
}

impl Workspace {
    pub(super) fn active_cell_note_menu(&self, cx: &App) -> NoteEntry {
        let grid = self.grid.read(cx);
        let active = grid.selection().active;
        if cell_is_hidden(grid, active) {
            return NoteEntry::None;
        }
        let Some(document) = self.documents.active() else {
            return NoteEntry::None;
        };
        let Some(workbook) = document.workbook() else {
            return NoteEntry::None;
        };
        let notes = self.note_card.notes();
        let active_note = find_active_note(notes, active, grid.merge_at(active));
        if let Some(note) = active_note
            && note.kind == NoteKind::Threaded
        {
            return if note.thread.is_empty() {
                NoteEntry::None
            } else {
                NoteEntry::ShowComment
            };
        }
        if !notes.is_empty() && !workbook.saves_notes(document.sheet) {
            return NoteEntry::None;
        }
        match active_note {
            None => NoteEntry::New,
            Some(_) => NoteEntry::Edit,
        }
    }

    pub(super) fn note_editor_read_only(&self) -> bool {
        self.documents
            .active()
            .is_some_and(|document| document.read_only)
    }

    pub(super) fn note_editor_has_dialog(&self) -> bool {
        self.note_editor
            .as_ref()
            .is_some_and(|editor| editor.dialog.is_some())
    }

    pub(super) fn note_editor_holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.note_editor.as_ref().is_some_and(|editor| {
            editor.dialog.is_none()
                && (editor.input.focus_handle(cx).contains_focused(window, cx)
                    || editor.signature_focus.is_focused(window))
        })
    }

    pub(super) fn note_editor_outline_cell(&self) -> Option<CellPos> {
        self.note_editor
            .as_ref()
            .filter(|editor| !editor.gone)
            .map(|editor| editor.cell)
    }

    pub(super) fn open_note_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.note_editor.is_some() {
            self.close_note_editor(window, cx);
            return;
        }
        if self.note_card_is_keyboard_open() {
            self.close_keyboard_note_card(window, cx);
            return;
        }
        if self.a_modal_is_open()
            || self.grid.read(cx).editor().is_some()
            || self.formula_bar.is_some()
            || self.documents.sheet_on_screen().is_none()
        {
            return;
        }
        let (active, merge, hidden) = {
            let grid = self.grid.read(cx);
            let active = grid.selection().active;
            (active, grid.merge_at(active), cell_is_hidden(grid, active))
        };
        if hidden {
            return;
        }
        let Some((doc_id, generation, sheet, read_only)) = self
            .documents
            .active()
            .map(|doc| (doc.id, doc.generation(), doc.sheet, doc.read_only))
        else {
            return;
        };
        let busy = if read_only {
            self.prompts.blocks_input() || self.editing_blocked()
        } else {
            !self.can_enter_text()
        };
        if busy {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        }
        let read = self
            .documents
            .active()
            .and_then(|document| document.workbook())
            .map(|wb| {
                (
                    wb.cell_notes(sheet),
                    wb.saves_notes(sheet),
                    wb.takes_new_notes(sheet),
                    wb.moves_seen(),
                )
            });
        let Some((notes, saves_notes, takes_new_notes, moves_seen)) = read else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let notes = match notes {
            Ok(notes) => notes,
            Err(EngineError::NotesUnreadable) => {
                self.notify(Severity::Warning, t!("note.unreadable"), cx);
                return;
            }
            Err(error) => {
                self.notify(Severity::Error, error.to_string(), cx);
                return;
            }
        };
        let (cell, text, placeholder, target) = match find_active_note(&notes, active, merge) {
            Some(note) => {
                if note.kind == NoteKind::Threaded {
                    if note.thread.is_empty() {
                        self.notify(Severity::Info, t!("note.threaded"), cx);
                    } else {
                        self.open_thread_card_from_keyboard(note, window, cx);
                    }
                    return;
                }
                if !saves_notes && !read_only {
                    self.notify(Severity::Warning, t!("note.not_saved"), cx);
                    return;
                }
                let text = note.text.to_string();
                let author = note
                    .author
                    .as_deref()
                    .filter(|author| !author.is_empty())
                    .map(|author| SharedString::from(author.to_string()));
                let target = NoteTarget::Existing {
                    author,
                    original: SharedString::from(text.clone()),
                    styled: note.styled,
                    style_confirmed: false,
                };
                (note.at, text, None, target)
            }
            None => {
                if read_only {
                    self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
                    return;
                }
                if let Err(error) = takes_new_notes {
                    self.notify_edit_error(&error, cx);
                    return;
                }
                let cell = merge.map_or(active, |range| range.start);
                let target = NoteTarget::New {
                    signature: SignatureMode::Signed,
                };
                (cell, String::new(), Some(t!("note.placeholder")), target)
            }
        };
        let input = self.new_note_textarea(&text, placeholder, window, cx);
        let subscription = cx.subscribe_in(&input, window, Self::on_note_editor_event);
        self.dismiss_note_hover(cx);
        self.note_editor = Some(NoteEditor {
            document: doc_id,
            generation,
            sheet,
            cell,
            target,
            gone: false,
            conflict: None,
            moves_seen,
            input: input.clone(),
            signature_focus: cx.focus_handle().tab_stop(true),
            dialog: None,
            menu_asked: false,
            _subscription: subscription,
        });
        self.sync_note_outline(cx);
        input.update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    pub(super) fn new_note_textarea(
        &self,
        text: &str,
        placeholder: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        let initial = text.to_string();
        let end = initial.len();
        cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(1, MAX_EDITOR_LINES);
            if let Some(placeholder) = placeholder {
                state = state.placeholder(placeholder);
            }
            state.set_value(initial, window, cx);
            state.set_selected_range(end..end, cx);
            state
        })
    }

    // Single close-and-save path: unchanged writes nothing; busy or an open dialog keeps the
    // editor open and returns false so the caller stops.
    pub(super) fn close_note_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self.note_editor.as_ref() else {
            return true;
        };
        if editor.dialog.is_some() {
            self.focus_note_dialog(window, cx);
            return false;
        }
        if self.note_editor_read_only() {
            self.finish_closing_note_editor(window, cx);
            return true;
        }
        let text = editor.input.read(cx).value();
        if editor.gone {
            if text.is_empty() {
                self.finish_closing_note_editor(window, cx);
                return true;
            }
            self.ask_about_note(NoteQuestion::CellGone, cx);
            return false;
        }
        if text.as_ref() == editor.original() {
            self.finish_closing_note_editor(window, cx);
            return true;
        }
        if let Some(theirs) = editor.conflict.clone() {
            self.ask_about_note(NoteQuestion::ChangedMeanwhile(theirs), cx);
            return false;
        }
        if !self.can_enter_text() {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return false;
        }
        if !self
            .documents
            .active()
            .is_some_and(|doc| doc.id == editor.document && doc.generation() == editor.generation)
        {
            self.note_editor_cell_gone(cx);
            return false;
        }
        let (sheet, at, text) = (editor.sheet, editor.cell, text.to_string());
        let refused = self.refused_texts.clone();
        let queued = match &editor.target {
            NoteTarget::New { signature } => {
                let author = signature.author(cx).map(str::to_string);
                let Some(place) = self.documents.active().map(|doc| doc.place_of(sheet)) else {
                    return false;
                };
                self.edit(window, cx, move |wb| {
                    refused.keep_if_refused(&text, wb, |wb| {
                        let sheet = place.now(wb)?;
                        wb.add_note(sheet, at, author.as_deref(), &text)
                    })
                })
            }
            NoteTarget::Existing { .. } if text.is_empty() => {
                self.delete_notes_with(sheet, window, cx, move |wb, sheet| {
                    let deleted = match wb.set_note_text(sheet, at, "")? {
                        NoteEdit::Deleted => vec![at],
                        NoteEdit::Unchanged | NoteEdit::Written => Vec::new(),
                    };
                    Ok(NotesDeleted {
                        deleted,
                        threads_kept: 0,
                    })
                })
            }
            NoteTarget::Existing { .. } => {
                let Some(place) = self.documents.active().map(|doc| doc.place_of(sheet)) else {
                    return false;
                };
                self.edit(window, cx, move |wb| {
                    refused
                        .keep_if_refused(&text, wb, |wb| {
                            let sheet = place.now(wb)?;
                            wb.set_note_text(sheet, at, &text)
                        })
                        .map(|_| ())
                })
            }
        };
        if !queued {
            return false;
        }
        self.finish_closing_note_editor(window, cx);
        true
    }

    pub(super) fn finish_closing_note_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.note_editor = None;
        self.sync_note_outline(cx);
        let focus = self.grid.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn on_note_editor_event(
        &mut self,
        _: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let Some(editor) = self.note_editor.as_ref() else {
            return;
        };
        let current = editor.input.read(cx).value();
        let needs_style_confirm = matches!(
            &editor.target,
            NoteTarget::Existing {
                styled: true,
                style_confirmed: false,
                original,
                ..
            } if current != *original
        );
        if needs_style_confirm {
            if editor.dialog.is_none() {
                self.ask_about_note(NoteQuestion::LosesStyle, cx);
            }
            return;
        }
        if current.as_ref() != editor.original() {
            self.enforce_note_length_limit(&current, window, cx);
        }
        cx.notify();
    }

    pub(super) fn enforce_note_length_limit(
        &mut self,
        current: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.note_editor.as_ref() else {
            return;
        };
        let max_utf16 = MAX_NOTE_UTF16.saturating_sub(editor.author_prefix_utf16(cx));
        if let Some(cut) = cut_to_utf16_limit(current, max_utf16) {
            self.replace_note_editor_text(SharedString::from(cut), window, cx);
            self.notify(
                Severity::Warning,
                t!(
                    "note.cut_to_limit",
                    max = zenkai_i18n::number(MAX_NOTE_UTF16 as u64)
                ),
                cx,
            );
        }
    }

    pub(super) fn replace_note_editor_text(
        &mut self,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.note_editor.as_ref().map(|editor| editor.input.clone()) else {
            return;
        };
        input.update(cx, |state, cx| {
            let mut cursor = state.cursor().min(text.len());
            while cursor > 0 && !text.is_char_boundary(cursor) {
                cursor -= 1;
            }
            state.set_value(text, window, cx);
            state.set_selected_range(cursor..cursor, cx);
        });
    }

    pub(super) fn render_note_editor(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let editor = self.note_editor.as_ref()?;
        let read_only = self.note_editor_read_only();
        let grid = self.grid.read(cx);
        let (grid_w, grid_h) = grid.grid_size();
        let cell_rect = if editor.gone {
            Rect {
                left: EDGE,
                top: EDGE,
                right: EDGE,
                bottom: EDGE,
            }
        } else {
            let (left, top, right, bottom) = grid.note_cell_rect_clamped(editor.cell)?;
            Rect {
                left,
                top,
                right,
                bottom,
            }
        };
        let current_text = editor.input.read(cx).value();
        let hint = if read_only {
            t!("note.read_only_hint")
        } else {
            t!("note.close_hint")
        };
        let signature_name = match &editor.target {
            NoteTarget::New { .. } => {
                note_signature(cx).map(|name| SharedString::from(name.to_string()))
            }
            NoteTarget::Existing { .. } => None,
        };
        let card_author = match (&editor.target, &signature_name) {
            (NoteTarget::New { .. }, Some(name)) => CardAuthor::Signature(name),
            (NoteTarget::New { .. }, None) => CardAuthor::None,
            (
                NoteTarget::Existing {
                    author: Some(author),
                    ..
                },
                _,
            ) => CardAuthor::Existing(author),
            (NoteTarget::Existing { author: None, .. }, _) => CardAuthor::None,
        };
        let measured = measure_card(
            card_author,
            &current_text,
            Some(hint),
            INPUT_RIGHT_MARGIN,
            window,
            cx,
        );
        let placed = place(cell_rect, grid_w, grid_h, measured.width, measured.height)?;

        let calm = Calm::of(cx);
        let chrome_y = 2.0 * (PADDING_Y + BORDER);
        let body_max_h =
            (placed.max_height - chrome_y - measured.author_height - measured.hint_height)
                .clamp(LINE_HEIGHT, MAX_BODY_HEIGHT);

        let workspace = cx.entity().downgrade();
        let outside_click = canvas(
            |bounds, _, _| bounds,
            move |bounds, _, window, _| {
                let workspace = workspace.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || bounds.contains(&event.position) {
                        return;
                    }
                    let closed = workspace.update(cx, |this, cx| {
                        if this.note_editor_has_dialog() {
                            return true;
                        }
                        let in_menu = !this.note_editor_holds_focus(window, cx)
                            && this
                                .note_editor
                                .as_mut()
                                .is_some_and(|editor| std::mem::take(&mut editor.menu_asked));
                        if in_menu {
                            return true;
                        }
                        this.close_note_editor(window, cx)
                    });
                    if matches!(closed, Ok(false)) {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let card = calm
            .float(v_flex().id("note-editor"), RADIUS)
            .debug_selector(|| "note-editor".to_string())
            .key_context("NoteEditor")
            .border_color(calm.keyboard_border())
            .shadow([calm.lift(), calm.field_focus()].concat())
            .occlude()
            .absolute()
            .px(px(PADDING_X))
            .py(px(PADDING_Y))
            .w(px(placed.max_width))
            .max_w(px(placed.max_width))
            .max_h(px(placed.max_height))
            .overflow_hidden()
            .capture_action(cx.listener(Self::unsign_on_backspace))
            .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| {
                if let Some(editor) = this.note_editor.as_mut() {
                    editor.menu_asked = event.button == MouseButton::Right;
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_action(|_: &Undo, _, _| {})
            .on_action(|_: &Redo, _, _| {})
            .on_action(|_: &Copy, _, _| {})
            .on_action(|_: &Cut, _, _| {})
            .on_action(|_: &Paste, _, _| {});

        let card = match placed.side {
            Side::Right | Side::Below => card.left(px(placed.x)).top(px(placed.y)),
            Side::Left => card
                .right(px((grid_w - (placed.x + placed.max_width)).max(EDGE)))
                .top(px(placed.y)),
            Side::Above => card
                .left(px(placed.x))
                .bottom(px((grid_h - (placed.y + placed.max_height)).max(EDGE))),
        };

        let header = match (&editor.target, signature_name) {
            (NoteTarget::New { signature }, Some(name)) => Some(
                render_signature_row(name, *signature, &editor.signature_focus, window, cx)
                    .into_any_element(),
            ),
            (NoteTarget::New { .. }, None) => None,
            (NoteTarget::Existing { author, .. }, _) => author.clone().map(|author| {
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
                    .into_any_element()
            }),
        };
        let has_signature_row = editor.has_signature_row(cx);
        let label = t!("note.editor_label", cell = editor.cell);

        Some(
            card.child(outside_click)
                .children(header)
                .child(
                    div()
                        .id("note-editor-body")
                        .when(has_signature_row, |body| {
                            body.key_context("NoteText").on_action(cx.listener(
                                |this, _: &FocusPreviousControl, window, cx| {
                                    this.focus_note_signature(window, cx);
                                },
                            ))
                        })
                        .min_h(px(LINE_HEIGHT))
                        .max_h(px(body_max_h))
                        .overflow_hidden()
                        .min_w_0()
                        .mx(-Size::XSmall.input_px())
                        .child(
                            Textarea::new(&editor.input)
                                .with_size(Size::XSmall)
                                .text_size(px(FONT_SIZE))
                                .line_height(px(LINE_HEIGHT))
                                .appearance(false)
                                .bordered(false)
                                .readonly(read_only)
                                .aria_label(label),
                        ),
                )
                .child(
                    div()
                        .debug_selector(|| "note-editor-hint".to_string())
                        .flex_none()
                        .mt(px(HINT_GAP))
                        .text_size(px(HINT_FONT_SIZE))
                        .line_height(px(HINT_LINE_HEIGHT))
                        .text_color(calm.muted_text)
                        .child(hint),
                ),
        )
    }
}

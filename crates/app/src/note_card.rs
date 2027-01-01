use std::sync::Arc;
use std::time::{Duration, Instant};

use zenkai_engine::Unfollowed;
use zenkai_i18n::t;
use zenkai_types::{CellNote, CellPos, NoteKind, Range, ThreadComment};

const HOVER_DELAY: Duration = Duration::from_millis(300);
const LEAVE_DELAY: Duration = Duration::from_millis(150);
const FADE_IN: Duration = Duration::from_millis(90);

pub const EDGE: f32 = 8.0;
const GAP: f32 = 6.0;
pub const MAX_WIDTH: f32 = 280.0;
pub const MIN_WIDTH: f32 = 120.0;
pub const FONT_SIZE: f32 = 13.0;
pub const LINE_HEIGHT: f32 = 19.0;
const MAX_LINES: usize = 12;
pub const MAX_BODY_HEIGHT: f32 = LINE_HEIGHT * MAX_LINES as f32;
pub const MAX_EDITOR_LINES: usize = MAX_LINES;
pub const AUTHOR_FONT_SIZE: f32 = 12.0;
pub const AUTHOR_LINE_HEIGHT: f32 = 18.0;
pub const HINT_FONT_SIZE: f32 = 11.0;
pub const HINT_LINE_HEIGHT: f32 = 16.0;
pub const HINT_GAP: f32 = 4.0;
pub const PADDING_X: f32 = 12.0;
pub const PADDING_Y: f32 = 9.0;
pub const BORDER: f32 = 1.0;
pub const RADIUS: f32 = 8.0;
pub const MAX_DESCRIPTION_CHARS: usize = 1_000;
pub const MAX_NOTE_UTF16: usize = 32_767;
pub const MAX_THREAD_COMMENTS: usize = 100;
pub const MAX_THREAD_CHARS: usize = MAX_NOTE_UTF16;
pub const MAX_THREAD_LINES: usize = 2_000;
pub const THREAD_GAP: f32 = 8.0;

pub fn find_active_note(
    notes: &[CellNote],
    active: CellPos,
    merge: Option<Range>,
) -> Option<&CellNote> {
    match merge {
        Some(range) => find_note_in_range(notes, range),
        None => find_note(notes, active),
    }
}

pub fn cut_to_utf16_limit(text: &str, max_utf16: usize) -> Option<String> {
    let mut utf16 = 0;
    let mut cut_at = None;
    for (index, ch) in text.char_indices() {
        let units = ch.len_utf16();
        if utf16 + units > max_utf16 {
            cut_at = Some(index);
            break;
        }
        utf16 += units;
    }
    cut_at.map(|index| text[..index].to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteFollow {
    At(CellPos),
    ChangedMeanwhile {
        at: CellPos,
        text: Arc<str>,
        author: Option<Arc<str>>,
        styled: bool,
    },
    Gone,
}

fn note_author(note: &CellNote) -> Option<&str> {
    note.author.as_deref().filter(|author| !author.is_empty())
}

fn matches_original(note: &CellNote, author: Option<&str>, text: &str) -> bool {
    note.kind == NoteKind::Note && note.text.as_ref() == text && note_author(note) == author
}

// `place` is where the moves since say its cell is now. When they cannot tell, as after a sort,
// only a note like no other on the sheet is taken for it.
pub fn relocate_note(
    notes: &[CellNote],
    place: Result<CellPos, Unfollowed>,
    original_author: Option<&str>,
    original_text: &str,
) -> NoteFollow {
    let is_original = |note: &&CellNote| matches_original(note, original_author, original_text);
    let at = match place {
        Ok(at) => at,
        Err(Unfollowed::Gone) => return NoteFollow::Gone,
        Err(Unfollowed::Lost) => {
            let mut alike = notes.iter().filter(is_original);
            return match (alike.next(), alike.next()) {
                (Some(note), None) => NoteFollow::At(note.at),
                _ => NoteFollow::Gone,
            };
        }
    };
    match find_note(notes, at).filter(|note| note.kind == NoteKind::Note) {
        None => NoteFollow::Gone,
        Some(note) if is_original(&note) => NoteFollow::At(at),
        Some(note) => NoteFollow::ChangedMeanwhile {
            at,
            text: Arc::clone(&note.text),
            author: note.author.clone(),
            styled: note.styled,
        },
    }
}

pub fn relocate_new_note(notes: &[CellNote], place: Result<CellPos, Unfollowed>) -> NoteFollow {
    let Ok(at) = place else {
        return NoteFollow::Gone;
    };
    match find_note(notes, at) {
        None => NoteFollow::At(at),
        Some(note) if note.kind == NoteKind::Note => NoteFollow::ChangedMeanwhile {
            at,
            text: Arc::clone(&note.text),
            author: note.author.clone(),
            styled: note.styled,
        },
        Some(_) => NoteFollow::Gone,
    }
}

pub fn find_note(notes: &[CellNote], pos: CellPos) -> Option<&CellNote> {
    notes
        .binary_search_by_key(&(pos.row, pos.col), |note| (note.at.row, note.at.col))
        .ok()
        .map(|index| &notes[index])
}

pub fn find_note_in_range(notes: &[CellNote], range: Range) -> Option<&CellNote> {
    if let Some(first) = find_note(notes, range.start) {
        return Some(first);
    }
    let start = notes
        .partition_point(|note| (note.at.row, note.at.col) < (range.start.row, range.start.col));
    notes[start..]
        .iter()
        .take_while(|note| note.at.row <= range.end.row)
        .find(|note| range.contains(note.at))
}

fn prefix_chars(text: &str, max_chars: usize) -> &str {
    match text.char_indices().nth(max_chars) {
        Some((cut, _)) => &text[..cut],
        None => text,
    }
}

fn cut_with_ellipsis(text: String, max_chars: usize) -> String {
    if text.chars().nth(max_chars).is_none() {
        return text;
    }
    let keep = max_chars.saturating_sub(1);
    let cut = text
        .char_indices()
        .nth(keep)
        .map_or(text.len(), |(index, _)| index);
    let mut out = String::with_capacity(cut + '…'.len_utf8());
    out.push_str(&text[..cut]);
    out.push('…');
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownThreadComment {
    pub author: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownThread {
    pub comments: Vec<ShownThreadComment>,
    pub hidden: usize,
}

fn comment_author<'a>(comment: &'a ThreadComment, unknown_author: &'a str) -> &'a str {
    comment
        .author
        .as_deref()
        .filter(|author| !author.is_empty())
        .unwrap_or(unknown_author)
}

fn fit_comment_text(
    text: &str,
    max_chars: usize,
    max_lines: usize,
) -> (String, usize, usize, bool) {
    let mut chars = 0usize;
    let mut lines = 1usize;
    let mut cut_at: Option<usize> = None;
    let mut last_char_index = 0usize;
    let mut prev_lines_at_last = 1usize;

    for (index, ch) in text.char_indices() {
        if (ch == '\n' && lines >= max_lines) || chars >= max_chars {
            cut_at = Some(index);
            break;
        }
        last_char_index = index;
        prev_lines_at_last = lines;
        chars += 1;
        if ch == '\n' {
            lines += 1;
        }
    }

    let Some(mut cut) = cut_at else {
        return (text.to_string(), chars, lines, false);
    };

    if text[..cut].ends_with('\r') && text[cut..].starts_with('\n') {
        cut -= 1;
        chars -= 1;
    }
    if chars >= max_chars && chars > 0 {
        cut = last_char_index;
        chars -= 1;
        lines = prev_lines_at_last;
        if text[..cut].ends_with('\r') && text[cut..].starts_with('\n') {
            cut -= 1;
            chars -= 1;
        }
    }
    let mut out = String::with_capacity(cut + '…'.len_utf8());
    out.push_str(&text[..cut]);
    out.push('…');
    (out, chars + 1, lines, true)
}

pub fn shown_thread(thread: &[ThreadComment], unknown_author: &str) -> ShownThread {
    let mut comments = Vec::new();
    let mut used_chars = 0usize;
    let mut used_lines = 0usize;

    for comment in thread.iter().take(MAX_THREAD_COMMENTS) {
        let remaining_lines = MAX_THREAD_LINES.saturating_sub(used_lines);
        let remaining_chars = MAX_THREAD_CHARS.saturating_sub(used_chars);
        if !comments.is_empty()
            && (remaining_lines == 0 || (remaining_chars == 0 && !comment.text.is_empty()))
        {
            break;
        }
        let (text, chars, lines, cut) =
            fit_comment_text(&comment.text, remaining_chars, remaining_lines);
        used_chars += chars;
        used_lines += lines;
        comments.push(ShownThreadComment {
            author: comment_author(comment, unknown_author).to_string(),
            text,
        });
        if cut {
            break;
        }
    }

    let hidden = thread.len().saturating_sub(comments.len());
    ShownThread { comments, hidden }
}

fn thread_description_body(thread: &[ThreadComment], unknown_author: &str) -> String {
    let limit = MAX_DESCRIPTION_CHARS + 1;
    let mut out = String::new();
    let mut chars = 0;
    for (index, comment) in thread.iter().enumerate() {
        if chars >= limit {
            break;
        }
        let pieces = [
            if index > 0 { "; " } else { "" },
            comment_author(comment, unknown_author),
            ": ",
            comment.text.as_ref(),
        ];
        for piece in pieces {
            if chars >= limit {
                break;
            }
            let take = prefix_chars(piece, limit - chars);
            out.push_str(take);
            chars += take.chars().count();
        }
    }
    out
}

pub fn note_description(note: &CellNote) -> String {
    let description = match note.kind {
        NoteKind::Threaded => {
            if note.thread.is_empty() {
                return t!("note.threaded").to_string();
            }
            let body = thread_description_body(&note.thread, t!("note.thread_unknown_author"));
            t!("note.comment_description", text = body)
        }
        NoteKind::Note => {
            let text = prefix_chars(&note.text, MAX_DESCRIPTION_CHARS + 1);
            match note.author.as_deref() {
                Some(author) if !author.is_empty() => {
                    t!("note.cell_description_by", author = author, text = text)
                }
                _ => t!("note.cell_description", text = text),
            }
        }
    };
    cut_with_ellipsis(description, MAX_DESCRIPTION_CHARS)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Right,
    Left,
    Below,
    Above,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardPlacement {
    pub side: Side,
    pub x: f32,
    pub y: f32,
    pub max_width: f32,
    pub max_height: f32,
}

// Right of the cell, else left, else below, else above; kept 8 px inside the grid and
// never over its cell. When no side fits the full card, picks the roomiest capped box.
pub fn place(
    cell: Rect,
    grid_width: f32,
    grid_height: f32,
    wanted_width: f32,
    wanted_height: f32,
) -> Option<CardPlacement> {
    let inner_left = EDGE;
    let inner_top = EDGE;
    let inner_right = grid_width - EDGE;
    let inner_bottom = grid_height - EDGE;
    let inner_width = inner_right - inner_left;
    let inner_height = inner_bottom - inner_top;
    if inner_width <= 0.0 || inner_height <= 0.0 {
        return None;
    }
    let cell = Rect {
        left: cell.left.clamp(0.0, grid_width),
        top: cell.top.clamp(0.0, grid_height),
        right: cell.right.clamp(0.0, grid_width),
        bottom: cell.bottom.clamp(0.0, grid_height),
    };
    let wanted_w = wanted_width.clamp(1.0, MAX_WIDTH);
    let wanted_h = wanted_height.max(1.0);

    let right_start = (cell.right + GAP).max(inner_left);
    let left_end = (cell.left - GAP).min(inner_right);
    let below_start = (cell.bottom + GAP).max(inner_top);
    let above_end = (cell.top - GAP).min(inner_bottom);

    let room_right = (inner_right - right_start).max(0.0);
    let room_left = (left_end - inner_left).max(0.0);
    let room_below = (inner_bottom - below_start).max(0.0);
    let room_above = (above_end - inner_top).max(0.0);

    let align_y = |height: f32| {
        cell.top
            .clamp(inner_top, (inner_bottom - height).max(inner_top))
    };
    let align_x = |width: f32| {
        cell.left
            .clamp(inner_left, (inner_right - width).max(inner_left))
    };

    let make = |side: Side, width: f32, height: f32| -> Option<CardPlacement> {
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let (x, y) = match side {
            Side::Right => (right_start, align_y(height)),
            Side::Left => (left_end - width, align_y(height)),
            Side::Below => (align_x(width), below_start),
            Side::Above => (align_x(width), above_end - height),
        };
        Some(CardPlacement {
            side,
            x,
            y,
            max_width: width,
            max_height: height,
        })
    };

    if room_right >= wanted_w && inner_height >= wanted_h {
        return make(Side::Right, wanted_w, wanted_h);
    }
    if room_left >= wanted_w && inner_height >= wanted_h {
        return make(Side::Left, wanted_w, wanted_h);
    }
    if room_below >= wanted_h && inner_width >= wanted_w {
        return make(Side::Below, wanted_w, wanted_h);
    }
    if room_above >= wanted_h && inner_width >= wanted_w {
        return make(Side::Above, wanted_w, wanted_h);
    }

    let candidates = [
        make(
            Side::Right,
            wanted_w.min(room_right),
            wanted_h.min(inner_height),
        ),
        make(
            Side::Left,
            wanted_w.min(room_left),
            wanted_h.min(inner_height),
        ),
        make(
            Side::Below,
            wanted_w.min(inner_width),
            wanted_h.min(room_below),
        ),
        make(
            Side::Above,
            wanted_w.min(inner_width),
            wanted_h.min(room_above),
        ),
    ];
    let mut best: Option<CardPlacement> = None;
    let mut best_area = 0.0_f32;
    for candidate in candidates.into_iter().flatten() {
        let area = candidate.max_width * candidate.max_height;
        if area > best_area {
            best_area = area;
            best = Some(candidate);
        }
    }
    best
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Waiting {
        cell: CellPos,
        since: Instant,
    },
    Shown {
        cell: CellPos,
        shown_at: Instant,
    },
    Leaving {
        cell: CellPos,
        shown_at: Instant,
        since: Instant,
    },
    Pinned {
        cell: CellPos,
    },
}

#[derive(Clone, Debug, Default)]
pub struct NoteHover {
    phase: Phase,
    on_cell: Option<CellPos>,
    cell_since: Option<Instant>,
    on_card: bool,
    dismissed: Option<CellPos>,
}

impl NoteHover {
    pub fn open_from_keyboard(&mut self, cell: CellPos) {
        self.phase = Phase::Pinned { cell };
        self.on_card = false;
        self.dismissed = None;
    }

    pub fn is_pinned(&self) -> bool {
        matches!(self.phase, Phase::Pinned { .. })
    }

    pub fn pointer_cell(&mut self, cell: Option<CellPos>, now: Instant) {
        if cell != self.dismissed {
            self.dismissed = None;
        }
        if cell != self.on_cell {
            self.on_cell = cell;
            self.cell_since = cell.map(|_| now);
        }
        match (self.phase, cell, self.on_card) {
            (Phase::Pinned { .. }, _, _) => {}
            (Phase::Shown { cell: shown, .. }, Some(current), _) if current == shown => {}
            (
                Phase::Leaving {
                    cell: shown,
                    shown_at,
                    ..
                },
                Some(current),
                _,
            ) if current == shown => {
                self.phase = Phase::Shown {
                    cell: shown,
                    shown_at,
                };
            }
            (
                Phase::Shown {
                    cell: shown,
                    shown_at,
                },
                _,
                false,
            ) => {
                self.phase = Phase::Leaving {
                    cell: shown,
                    shown_at,
                    since: now,
                };
            }
            (Phase::Shown { .. }, _, true) => {}
            (
                Phase::Leaving {
                    cell: shown,
                    shown_at,
                    ..
                },
                _,
                true,
            ) => {
                self.phase = Phase::Shown {
                    cell: shown,
                    shown_at,
                };
            }
            (Phase::Leaving { .. }, _, false) => {}
            (Phase::Idle | Phase::Waiting { .. }, Some(current), _) => {
                let waiting = matches!(
                    self.phase,
                    Phase::Waiting { cell, .. } if cell == current
                );
                if self.dismissed == Some(current) {
                    self.phase = Phase::Idle;
                } else if !waiting {
                    self.phase = Phase::Waiting {
                        cell: current,
                        since: now,
                    };
                }
            }
            (Phase::Idle | Phase::Waiting { .. }, None, _) => {
                self.phase = Phase::Idle;
            }
        }
    }

    pub fn pointer_card(&mut self, on_card: bool, now: Instant) {
        self.on_card = on_card;
        match (self.phase, on_card) {
            (Phase::Leaving { cell, shown_at, .. }, true) => {
                self.phase = Phase::Shown { cell, shown_at };
            }
            (Phase::Shown { cell, shown_at }, false) if self.on_cell != Some(cell) => {
                self.phase = Phase::Leaving {
                    cell,
                    shown_at,
                    since: now,
                };
            }
            _ => {}
        }
    }

    pub fn advance(&mut self, now: Instant) {
        for _ in 0..2 {
            match self.phase {
                Phase::Waiting { cell, since }
                    if now.saturating_duration_since(since) >= HOVER_DELAY =>
                {
                    self.phase = Phase::Shown {
                        cell,
                        shown_at: now,
                    };
                    break;
                }
                Phase::Leaving { since, .. }
                    if now.saturating_duration_since(since) >= LEAVE_DELAY =>
                {
                    if let Some(next) = self.on_cell
                        && self.dismissed != Some(next)
                    {
                        self.phase = Phase::Waiting {
                            cell: next,
                            since: self.cell_since.unwrap_or(now),
                        };
                    } else {
                        self.phase = Phase::Idle;
                        break;
                    }
                }
                _ => break,
            }
        }
    }

    // Returns true when a shown card was hidden so Esc stops there; false leaves Esc to its
    // usual command and leaves any pending hover wait untouched.
    pub fn escape(&mut self) -> bool {
        let Some(cell) = self.shown_cell() else {
            return false;
        };
        self.dismissed = Some(cell);
        self.phase = Phase::Idle;
        self.on_card = false;
        true
    }

    pub fn hide_for_interaction(&mut self) {
        self.dismissed = self.on_cell.or_else(|| self.shown_cell());
        self.phase = Phase::Idle;
        self.on_card = false;
    }

    pub fn reset(&mut self) {
        self.phase = Phase::Idle;
        self.on_cell = None;
        self.cell_since = None;
        self.on_card = false;
        self.dismissed = None;
    }

    pub fn retain_notes(&mut self, has_note: impl Fn(CellPos) -> bool) {
        if self.on_cell.is_some_and(|cell| !has_note(cell)) {
            self.on_cell = None;
            self.cell_since = None;
        }
        if self.dismissed.is_some_and(|cell| !has_note(cell)) {
            self.dismissed = None;
        }
        let missing = match self.phase {
            Phase::Waiting { cell, .. }
            | Phase::Shown { cell, .. }
            | Phase::Leaving { cell, .. }
            | Phase::Pinned { cell } => !has_note(cell),
            Phase::Idle => false,
        };
        if missing {
            self.phase = Phase::Idle;
            self.on_card = false;
        }
    }

    pub fn shown_cell(&self) -> Option<CellPos> {
        match self.phase {
            Phase::Shown { cell, .. } | Phase::Leaving { cell, .. } | Phase::Pinned { cell } => {
                Some(cell)
            }
            Phase::Idle | Phase::Waiting { .. } => None,
        }
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        match self.phase {
            Phase::Waiting { since, .. } => Some(since + HOVER_DELAY),
            Phase::Leaving { since, .. } => Some(since + LEAVE_DELAY),
            Phase::Idle | Phase::Shown { .. } | Phase::Pinned { .. } => None,
        }
    }

    pub fn opacity(&self, now: Instant, reduce_motion: bool) -> f32 {
        let shown_at = match self.phase {
            Phase::Pinned { .. } => return 1.0,
            Phase::Shown { shown_at, .. } | Phase::Leaving { shown_at, .. } => shown_at,
            Phase::Idle | Phase::Waiting { .. } => return 0.0,
        };
        if reduce_motion {
            return 1.0;
        }
        let progress = (now.saturating_duration_since(shown_at).as_secs_f32()
            / FADE_IN.as_secs_f32())
        .clamp(0.0, 1.0);
        1.0 - (1.0 - progress) * (1.0 - progress)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use zenkai_engine::Unfollowed;
    use zenkai_i18n::{Arguments, Translator, embedded_catalog};
    use zenkai_types::{CellNote, CellPos, Language, NoteKind, Range, ThreadComment};

    use super::{
        CardPlacement, EDGE, FADE_IN, GAP, HOVER_DELAY, LEAVE_DELAY, MAX_DESCRIPTION_CHARS,
        MAX_THREAD_CHARS, MAX_THREAD_COMMENTS, MAX_THREAD_LINES, NoteFollow, NoteHover, Rect,
        ShownThreadComment, Side, cut_to_utf16_limit, find_note, find_note_in_range,
        note_description, place, relocate_new_note, relocate_note, shown_thread,
        thread_description_body,
    };

    fn pos(a1: &str) -> CellPos {
        CellPos::parse_a1(a1).unwrap()
    }

    fn after(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    fn overlaps(placed: CardPlacement, cell: Rect) -> bool {
        let right = placed.x + placed.max_width;
        let bottom = placed.y + placed.max_height;
        placed.x < cell.right && right > cell.left && placed.y < cell.bottom && bottom > cell.top
    }

    fn inside_grid(placed: CardPlacement, width: f32, height: f32) -> bool {
        placed.x >= EDGE - 0.01
            && placed.y >= EDGE - 0.01
            && placed.x + placed.max_width <= width - EDGE + 0.01
            && placed.y + placed.max_height <= height - EDGE + 0.01
    }

    #[test]
    fn card_places_on_the_right_when_it_fits() {
        let cell = Rect {
            left: 100.0,
            top: 80.0,
            right: 180.0,
            bottom: 100.0,
        };
        let placed = place(cell, 800.0, 600.0, 240.0, 100.0).unwrap();
        assert_eq!(placed.side, Side::Right);
        assert_eq!(placed.x, cell.right + GAP);
        assert_eq!(placed.y, cell.top);
        assert!(!overlaps(placed, cell));
        assert!(inside_grid(placed, 800.0, 600.0));
    }

    #[test]
    fn card_flips_left_when_right_has_no_room() {
        let cell = Rect {
            left: 650.0,
            top: 80.0,
            right: 760.0,
            bottom: 100.0,
        };
        let placed = place(cell, 800.0, 600.0, 240.0, 100.0).unwrap();
        assert_eq!(placed.side, Side::Left);
        assert_eq!(placed.x + placed.max_width, cell.left - GAP);
        assert!(!overlaps(placed, cell));
        assert!(inside_grid(placed, 800.0, 600.0));
    }

    #[test]
    fn card_drops_below_when_neither_side_has_room() {
        let cell = Rect {
            left: 120.0,
            top: 80.0,
            right: 680.0,
            bottom: 100.0,
        };
        let placed = place(cell, 800.0, 600.0, 240.0, 100.0).unwrap();
        assert_eq!(placed.side, Side::Below);
        assert_eq!(placed.y, cell.bottom + GAP);
        assert!(!overlaps(placed, cell));
        assert!(inside_grid(placed, 800.0, 600.0));
    }

    #[test]
    fn card_moves_above_when_right_left_and_below_have_no_room() {
        let cell = Rect {
            left: 120.0,
            top: 520.0,
            right: 680.0,
            bottom: 540.0,
        };
        let placed = place(cell, 800.0, 600.0, 240.0, 100.0).unwrap();
        assert_eq!(placed.side, Side::Above);
        assert_eq!(placed.y + placed.max_height, cell.top - GAP);
        assert!(!overlaps(placed, cell));
        assert!(inside_grid(placed, 800.0, 600.0));
    }

    #[test]
    fn card_caps_its_size_in_a_small_window_and_never_covers_its_cell() {
        let cell = Rect {
            left: 100.0,
            top: 80.0,
            right: 200.0,
            bottom: 100.0,
        };
        let placed = place(cell, 280.0, 180.0, 280.0, 200.0).unwrap();
        assert!(inside_grid(placed, 280.0, 180.0));
        assert!(!overlaps(placed, cell));
        assert!(placed.max_width <= 280.0 - 2.0 * EDGE);
        assert!(placed.max_height <= 180.0 - 2.0 * EDGE);

        let full_cell = Rect {
            left: 0.0,
            top: 0.0,
            right: 200.0,
            bottom: 100.0,
        };
        assert_eq!(place(full_cell, 200.0, 100.0, 240.0, 100.0), None);
    }

    #[test]
    fn hover_shows_after_300_ms_and_hides_150_ms_after_leaving() {
        let t0 = Instant::now();
        let mut hover = NoteHover::default();
        hover.pointer_cell(Some(pos("B4")), t0);
        hover.advance(after(t0, 299));
        assert_eq!(hover.shown_cell(), None);
        hover.advance(t0 + HOVER_DELAY);
        assert_eq!(hover.shown_cell(), Some(pos("B4")));

        let t_leave = after(t0, 400);
        hover.pointer_cell(None, t_leave);
        hover.advance(after(t_leave, 149));
        assert_eq!(hover.shown_cell(), Some(pos("B4")));
        hover.advance(t_leave + LEAVE_DELAY);
        assert_eq!(hover.shown_cell(), None);
    }

    #[test]
    fn entering_the_card_keeps_it_open_until_the_pointer_leaves_both() {
        let t0 = Instant::now();
        let mut hover = NoteHover::default();
        hover.pointer_cell(Some(pos("B4")), t0);
        hover.advance(t0 + HOVER_DELAY);

        let t1 = after(t0, 400);
        hover.pointer_cell(None, t1);
        hover.pointer_card(true, after(t1, 50));
        hover.advance(after(t1, 500));
        assert_eq!(hover.shown_cell(), Some(pos("B4")));

        let t2 = after(t1, 600);
        hover.pointer_card(false, t2);
        hover.advance(after(t2, 100));
        assert_eq!(hover.shown_cell(), Some(pos("B4")));
        hover.advance(t2 + LEAVE_DELAY);
        assert_eq!(hover.shown_cell(), None);
    }

    #[test]
    fn escape_hides_a_shown_card_and_leaves_a_pending_wait_alone() {
        let t0 = Instant::now();
        let mut hover = NoteHover::default();
        assert!(!hover.escape());

        hover.pointer_cell(Some(pos("B4")), t0);
        assert!(!hover.escape());
        hover.advance(t0 + HOVER_DELAY);
        assert_eq!(hover.shown_cell(), Some(pos("B4")));

        assert!(hover.escape());
        assert_eq!(hover.shown_cell(), None);
        // Resting on the dismissed cell does not re-open it until the pointer leaves.
        hover.pointer_cell(Some(pos("B4")), after(t0, 350));
        hover.advance(after(t0, 700));
        assert_eq!(hover.shown_cell(), None);
        assert!(!hover.escape());
    }

    #[test]
    fn moving_to_another_noted_cell_hides_the_first_and_then_shows_the_second() {
        let t0 = Instant::now();
        let mut hover = NoteHover::default();
        hover.pointer_cell(Some(pos("A1")), t0);
        hover.advance(t0 + HOVER_DELAY);
        assert_eq!(hover.shown_cell(), Some(pos("A1")));

        let t_move = after(t0, 500);
        hover.pointer_cell(Some(pos("C3")), t_move);
        hover.advance(after(t_move, 149));
        assert_eq!(hover.shown_cell(), Some(pos("A1")));
        hover.advance(t_move + LEAVE_DELAY);
        assert_eq!(hover.shown_cell(), None);
        hover.advance(t_move + HOVER_DELAY);
        assert_eq!(hover.shown_cell(), Some(pos("C3")));
    }

    #[test]
    fn removing_the_note_or_interacting_hides_the_card_at_once() {
        let t0 = Instant::now();
        let mut hover = NoteHover::default();
        hover.pointer_cell(Some(pos("F9")), t0);
        hover.advance(t0 + HOVER_DELAY);
        assert_eq!(hover.shown_cell(), Some(pos("F9")));
        hover.retain_notes(|cell| cell != pos("F9"));
        assert_eq!(hover.shown_cell(), None);

        hover.pointer_cell(Some(pos("B4")), after(t0, 400));
        hover.advance(after(t0, 700));
        assert_eq!(hover.shown_cell(), Some(pos("B4")));
        hover.hide_for_interaction();
        assert_eq!(hover.shown_cell(), None);
    }

    #[test]
    fn fade_in_ramps_over_90_ms_and_skips_with_reduced_motion() {
        let t0 = Instant::now();
        let mut hover = NoteHover::default();
        hover.pointer_cell(Some(pos("B4")), t0);
        let shown_at = t0 + HOVER_DELAY;
        hover.advance(shown_at);
        assert_eq!(hover.opacity(shown_at, false), 0.0);
        assert!(hover.opacity(after(shown_at, 45), false) > 0.5);
        assert_eq!(hover.opacity(shown_at + FADE_IN, false), 1.0);
        assert_eq!(hover.opacity(shown_at, true), 1.0);
    }

    #[test]
    fn accessible_description_formats_plain_authored_threaded_and_long_notes() {
        let plain = CellNote {
            at: pos("F9"),
            author: None,
            text: Arc::from("Missing PO"),
            kind: NoteKind::Note,
            styled: false,
            thread: Arc::default(),
        };
        let authored = CellNote {
            at: pos("B4"),
            author: Some(Arc::from("Marta")),
            text: Arc::from("Confirm by phone"),
            kind: NoteKind::Note,
            styled: false,
            thread: Arc::default(),
        };
        let empty_thread = CellNote {
            at: pos("C15"),
            author: None,
            text: Arc::from(""),
            kind: NoteKind::Threaded,
            styled: false,
            thread: Arc::default(),
        };
        let threaded = CellNote {
            at: pos("C16"),
            author: None,
            text: Arc::from(""),
            kind: NoteKind::Threaded,
            styled: false,
            thread: Arc::from([
                ThreadComment {
                    author: Some(Arc::from("Ann")),
                    text: Arc::from("Check total"),
                },
                ThreadComment {
                    author: None,
                    text: Arc::from("Done"),
                },
            ]),
        };
        let long = CellNote {
            at: pos("D2"),
            author: None,
            text: Arc::from("ñ".repeat(2_000)),
            kind: NoteKind::Note,
            styled: false,
            thread: Arc::default(),
        };
        let long_thread = CellNote {
            at: pos("E2"),
            author: None,
            text: Arc::from(""),
            kind: NoteKind::Threaded,
            styled: false,
            thread: (0..200)
                .map(|i| ThreadComment {
                    author: Some(Arc::from("Ann")),
                    text: Arc::from(format!("reply number {i}")),
                })
                .collect(),
        };
        assert_eq!(note_description(&plain), "Note: Missing PO");
        assert_eq!(
            note_description(&authored),
            "Note by Marta: Confirm by phone"
        );
        assert_eq!(
            note_description(&empty_thread),
            "Excel 365 comment, read-only"
        );
        assert_eq!(
            note_description(&threaded),
            "Comment: Ann: Check total; Unknown person: Done"
        );
        let cut = note_description(&long);
        assert_eq!(cut.chars().count(), MAX_DESCRIPTION_CHARS);
        assert!(cut.ends_with('…'));
        let cut_thread = note_description(&long_thread);
        assert_eq!(cut_thread.chars().count(), MAX_DESCRIPTION_CHARS);
        assert!(cut_thread.starts_with("Comment: Ann: reply number 0; "));
        assert!(cut_thread.ends_with('…'));

        let spanish = Translator::new(
            Language::Spanish,
            embedded_catalog(Language::Spanish).unwrap(),
            embedded_catalog(Language::English).unwrap(),
        );
        let body =
            thread_description_body(&threaded.thread, spanish.text("note.thread_unknown_author"));
        assert_eq!(
            spanish.format(
                "note.comment_description",
                &Arguments {
                    count: None,
                    named: &[("text", body)],
                },
            ),
            "Comentario: Ann: Check total; Persona desconocida: Done"
        );
        assert_eq!(
            spanish.text("note.threaded"),
            "Comentario de Excel 365, solo lectura"
        );
        assert_eq!(
            spanish.format(
                "note.thread_more",
                &Arguments {
                    count: Some(1),
                    named: &[],
                },
            ),
            "1 comentario más sin mostrar"
        );
        assert_eq!(
            spanish.format(
                "note.thread_more",
                &Arguments {
                    count: Some(5),
                    named: &[],
                },
            ),
            "5 comentarios más sin mostrar"
        );

        let sorted = [long, authored, plain, threaded];
        assert_eq!(find_note(&sorted, pos("F9")).map(|n| n.at), Some(pos("F9")));
        assert_eq!(find_note(&sorted, pos("A1")), None);
        assert_eq!(
            find_note_in_range(&sorted, Range::parse_a1("A1:D4").unwrap()).map(|n| n.at),
            Some(pos("D2"))
        );
        assert_eq!(
            find_note_in_range(&sorted, Range::parse_a1("B4:F9").unwrap()).map(|n| n.at),
            Some(pos("B4"))
        );
    }

    #[test]
    fn utf16_limit_cuts_without_splitting_surrogate_pairs() {
        assert_eq!(cut_to_utf16_limit("abc", 3), None);
        assert_eq!(cut_to_utf16_limit("abcd", 3), Some("abc".to_string()));
        // A 4-byte emoji takes 2 UTF-16 code units.
        assert_eq!(cut_to_utf16_limit("a😀b", 3), Some("a😀".to_string()));
        assert_eq!(cut_to_utf16_limit("a😀b", 2), Some("a".to_string()));
    }

    #[test]
    fn relocate_note_follows_its_cell_and_never_takes_a_twin() {
        let make = |a1: &str, text: &str| CellNote {
            at: pos(a1),
            author: Some(Arc::from("Alice")),
            text: Arc::from(text),
            kind: NoteKind::Note,
            styled: false,
            thread: Arc::default(),
        };
        let follow = |notes: &[CellNote], place| relocate_note(notes, place, Some("Alice"), "old");
        let twins = [make("B2", "old"), make("B4", "old")];
        assert_eq!(follow(&twins, Ok(pos("B4"))), NoteFollow::At(pos("B4")));
        assert_eq!(follow(&twins, Err(Unfollowed::Gone)), NoteFollow::Gone);
        assert_eq!(follow(&twins, Err(Unfollowed::Lost)), NoteFollow::Gone);
        assert_eq!(
            follow(&twins[1..], Err(Unfollowed::Lost)),
            NoteFollow::At(pos("B4"))
        );
        assert_eq!(follow(&[], Ok(pos("B2"))), NoteFollow::Gone);
        assert_eq!(
            follow(&[make("B2", "theirs")], Ok(pos("B2"))),
            NoteFollow::ChangedMeanwhile {
                at: pos("B2"),
                text: Arc::from("theirs"),
                author: Some(Arc::from("Alice")),
                styled: false,
            }
        );
    }

    #[test]
    fn relocate_new_note_follows_moves_and_reports_gone_lost_or_appearing_note() {
        let note = CellNote {
            at: pos("B2"),
            author: Some(Arc::from("Alice")),
            text: Arc::from("theirs"),
            kind: NoteKind::Note,
            styled: false,
            thread: Arc::default(),
        };
        let thread = CellNote {
            at: pos("C3"),
            author: None,
            text: Arc::from(""),
            kind: NoteKind::Threaded,
            styled: false,
            thread: Arc::default(),
        };
        let notes = [note, thread];
        assert_eq!(
            relocate_new_note(&notes, Ok(pos("B4"))),
            NoteFollow::At(pos("B4"))
        );
        assert_eq!(
            relocate_new_note(&notes, Err(Unfollowed::Gone)),
            NoteFollow::Gone
        );
        assert_eq!(
            relocate_new_note(&notes, Err(Unfollowed::Lost)),
            NoteFollow::Gone
        );
        assert_eq!(
            relocate_new_note(&notes, Ok(pos("B2"))),
            NoteFollow::ChangedMeanwhile {
                at: pos("B2"),
                text: Arc::from("theirs"),
                author: Some(Arc::from("Alice")),
                styled: false,
            }
        );
        assert_eq!(relocate_new_note(&notes, Ok(pos("C3"))), NoteFollow::Gone);
    }

    fn comment(author: Option<&str>, text: impl Into<Arc<str>>) -> ThreadComment {
        ThreadComment {
            author: author.map(Arc::from),
            text: text.into(),
        }
    }

    fn line_count(text: &str) -> usize {
        1 + text.bytes().filter(|&b| b == b'\n').count()
    }

    #[test]
    fn shown_thread_resolves_authors_and_caps_comment_count() {
        let empty = shown_thread(&[], "Unknown person");
        assert!(empty.comments.is_empty());
        assert_eq!(empty.hidden, 0);

        let short = [
            comment(Some("Ann"), "First"),
            comment(None, "Second"),
            comment(Some(""), "Third"),
        ];
        let shown = shown_thread(&short, "Unknown person");
        assert_eq!(shown.hidden, 0);
        assert_eq!(
            shown.comments,
            [
                ShownThreadComment {
                    author: "Ann".into(),
                    text: "First".into(),
                },
                ShownThreadComment {
                    author: "Unknown person".into(),
                    text: "Second".into(),
                },
                ShownThreadComment {
                    author: "Unknown person".into(),
                    text: "Third".into(),
                },
            ]
        );

        let many: Vec<ThreadComment> = (0..MAX_THREAD_COMMENTS + 5)
            .map(|i| comment(Some("Ann"), format!("Reply {i}")))
            .collect();
        let shown = shown_thread(&many, "Unknown person");
        assert_eq!(shown.comments.len(), MAX_THREAD_COMMENTS);
        assert_eq!(shown.hidden, 5);
        assert_eq!(shown.comments[0].text, "Reply 0");
        assert_eq!(shown.comments[99].text, "Reply 99");
    }

    #[test]
    fn shown_thread_caps_total_characters_cuts_with_ellipsis_and_counts_hidden() {
        // First comment alone over the character cap is still shown, cut with an ellipsis.
        let single_over = [comment(Some("Ann"), "ñ".repeat(MAX_THREAD_CHARS + 50))];
        let shown = shown_thread(&single_over, "Unknown person");
        assert_eq!(shown.comments.len(), 1);
        assert_eq!(shown.hidden, 0);
        assert_eq!(shown.comments[0].text.chars().count(), MAX_THREAD_CHARS);
        assert!(shown.comments[0].text.ends_with('…'));

        // Comment crossing the character cap is cut; later comments (including past 100) are hidden.
        let mut mixed = vec![
            comment(Some("Ann"), "a".repeat(MAX_THREAD_CHARS - 10)),
            comment(Some("Bob"), "0123456789abcdef"),
        ];
        mixed.extend(
            (0..MAX_THREAD_COMMENTS + 3).map(|i| comment(Some("Cam"), format!("after {i}"))),
        );
        let shown = shown_thread(&mixed, "Unknown person");
        assert_eq!(shown.comments.len(), 2);
        assert_eq!(shown.hidden, mixed.len() - 2);
        assert_eq!(
            shown.comments[0].text.chars().count(),
            MAX_THREAD_CHARS - 10
        );
        assert!(!shown.comments[0].text.ends_with('…'));
        assert_eq!(shown.comments[1].text, "012345678…");
        let total_chars: usize = shown
            .comments
            .iter()
            .map(|entry| entry.text.chars().count())
            .sum();
        assert_eq!(total_chars, MAX_THREAD_CHARS);

        // First comment at exact cap is kept intact; a non-empty second comment is hidden.
        let exact = [
            comment(Some("Ann"), "a".repeat(MAX_THREAD_CHARS)),
            comment(Some("Bob"), "overflow"),
        ];
        let shown = shown_thread(&exact, "Unknown person");
        assert_eq!(shown.comments.len(), 1);
        assert_eq!(shown.hidden, 1);
        assert_eq!(shown.comments[0].text.chars().count(), MAX_THREAD_CHARS);
        assert!(!shown.comments[0].text.ends_with('…'));
    }

    #[test]
    fn shown_thread_caps_total_lines_and_handles_crlf_and_simultaneous_caps() {
        // First comment alone over 2,000 lines is cut to 2,000 lines with an ellipsis.
        let many_lines = [comment(Some("Ann"), "x\n".repeat(MAX_THREAD_LINES + 50))];
        let shown = shown_thread(&many_lines, "Unknown person");
        assert_eq!(shown.comments.len(), 1);
        assert_eq!(shown.hidden, 0);
        assert_eq!(line_count(&shown.comments[0].text), MAX_THREAD_LINES);
        assert!(shown.comments[0].text.ends_with('…'));

        // Across comments: first uses 1,998 lines, second has 5 lines -> cut to 2 lines, third hidden.
        let first_text = format!("{}end", "a\n".repeat(MAX_THREAD_LINES - 3));
        assert_eq!(line_count(&first_text), MAX_THREAD_LINES - 2);
        let thread = [
            comment(Some("Ann"), first_text),
            comment(Some("Bob"), "l1\nl2\nl3\nl4\nl5"),
            comment(Some("Cam"), "later"),
        ];
        let shown = shown_thread(&thread, "Unknown person");
        assert_eq!(shown.comments.len(), 2);
        assert_eq!(shown.hidden, 1);
        assert_eq!(shown.comments[1].text, "l1\nl2…");
        let total_lines: usize = shown
            .comments
            .iter()
            .map(|entry| line_count(&entry.text))
            .sum();
        assert_eq!(total_lines, MAX_THREAD_LINES);

        // Exact 2,000 lines on first comment: second comment cannot fit even one line, so hidden.
        let exact_lines = [
            comment(
                Some("Ann"),
                format!("{}last", "a\n".repeat(MAX_THREAD_LINES - 1)),
            ),
            comment(Some("Bob"), "one more"),
        ];
        let shown = shown_thread(&exact_lines, "Unknown person");
        assert_eq!(shown.comments.len(), 1);
        assert_eq!(shown.hidden, 1);
        assert!(!shown.comments[0].text.ends_with('…'));

        // CRLF line break cut does not leave a trailing CR before the ellipsis.
        let crlf = [
            comment(
                Some("Ann"),
                format!("{}end", "a\n".repeat(MAX_THREAD_LINES - 2)),
            ),
            comment(Some("Bob"), "first\r\nsecond"),
        ];
        let shown = shown_thread(&crlf, "Unknown person");
        assert_eq!(shown.comments.len(), 2);
        assert_eq!(shown.comments[1].text, "first…");

        // Hitting line cap and char cap at the exact same character still stays within both caps.
        let pad_newlines = MAX_THREAD_LINES - 3;
        let pad_chars = MAX_THREAD_CHARS - 5 - pad_newlines;
        let at_both = [
            comment(
                Some("Ann"),
                format!("{}{}", "\n".repeat(pad_newlines), "a".repeat(pad_chars)),
            ),
            comment(Some("Bob"), "aa\nbb\ncc"),
        ];
        assert_eq!(line_count(&at_both[0].text), MAX_THREAD_LINES - 2);
        assert_eq!(at_both[0].text.chars().count(), MAX_THREAD_CHARS - 5);
        let shown = shown_thread(&at_both, "Unknown person");
        assert_eq!(shown.comments.len(), 2);
        assert_eq!(shown.comments[1].text, "aa\nb…");
        let total_chars: usize = shown
            .comments
            .iter()
            .map(|entry| entry.text.chars().count())
            .sum();
        let total_lines: usize = shown
            .comments
            .iter()
            .map(|entry| line_count(&entry.text))
            .sum();
        assert_eq!(total_chars, MAX_THREAD_CHARS);
        assert_eq!(total_lines, MAX_THREAD_LINES);
    }

    #[test]
    fn keyboard_pinned_card_ignores_pointer_moves_and_closes_on_escape_or_interaction() {
        let t0 = Instant::now();
        let mut hover = NoteHover::default();
        hover.open_from_keyboard(pos("B2"));
        assert_eq!(hover.shown_cell(), Some(pos("B2")));
        assert!(hover.is_pinned());
        assert_eq!(hover.opacity(t0, false), 1.0);
        assert_eq!(hover.next_deadline(), None);

        // Pointer moving to another noted cell, leaving the grid, or leaving the card does nothing.
        hover.pointer_cell(Some(pos("C2")), after(t0, 100));
        hover.advance(after(t0, 1_000));
        assert_eq!(hover.shown_cell(), Some(pos("B2")));
        assert!(hover.is_pinned());

        hover.pointer_cell(None, after(t0, 1_100));
        hover.pointer_card(false, after(t0, 1_150));
        hover.advance(after(t0, 2_000));
        assert_eq!(hover.shown_cell(), Some(pos("B2")));
        assert!(hover.is_pinned());

        // Escape closes it.
        assert!(hover.escape());
        assert_eq!(hover.shown_cell(), None);
        assert!(!hover.is_pinned());

        // Deleting its note closes it.
        hover.open_from_keyboard(pos("B2"));
        hover.retain_notes(|cell| cell != pos("B2"));
        assert_eq!(hover.shown_cell(), None);
        assert!(!hover.is_pinned());

        // Interaction closes it.
        hover.open_from_keyboard(pos("B2"));
        hover.hide_for_interaction();
        assert_eq!(hover.shown_cell(), None);
        assert!(!hover.is_pinned());
    }
}

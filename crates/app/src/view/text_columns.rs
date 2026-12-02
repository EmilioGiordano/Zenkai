use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use zenkai_engine::{
    Breaks, ColumnFormat, Consecutive, Delimiter, Engine, EngineError, ImportDateOrder,
    NumberMarks, PreviewRow, Qualifier, Split, SplitDone, SplitPlan, SplitRefusal, TextToColumns,
    TrailingMinus,
};
use zenkai_i18n::t;
use zenkai_types::{CellPos, MAX_COLS, MAX_ROWS, Range, WorkbookId};

use super::remove_duplicates::Origin;
use super::{Severity, Workspace};
use crate::document::{self, SharedWorkbook};
use crate::job_pill::SHOW_AFTER;

pub(super) const PREVIEW_ROWS: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    One,
    Two,
    Three,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Editing,
    Scanning,
    Confirming,
}

pub(super) struct Wizard {
    pub(super) origin: Origin,
    pub(super) source: Range,
    pub(super) whole_column: bool,
    pub(super) step: Step,
    pub(super) phase: Phase,
    pub(super) delimited: bool,
    pub(super) tab: bool,
    pub(super) semicolon: bool,
    pub(super) comma: bool,
    pub(super) space: bool,
    pub(super) other_on: bool,
    pub(super) other: Entity<InputState>,
    pub(super) other_char: Option<char>,
    pub(super) delimiters_touched: bool,
    pub(super) consecutive: bool,
    pub(super) qualifier: Qualifier,
    pub(super) breaks: Vec<u32>,
    pub(super) breaks_touched: bool,
    pub(super) caret: usize,
    pub(super) selected_break: Option<u32>,
    pub(super) formats: Vec<ColumnFormat>,
    pub(super) orders: Vec<ImportDateOrder>,
    pub(super) selected_column: usize,
    pub(super) destination_text: Entity<InputState>,
    pub(super) destination: CellPos,
    pub(super) destination_error: Option<String>,
    pub(super) marks: NumberMarks,
    pub(super) decimal_text: Entity<InputState>,
    pub(super) thousands_text: Entity<InputState>,
    pub(super) trailing_minus: bool,
    pub(super) advanced_open: bool,
    pub(super) advanced_error: Option<String>,
    pub(super) preview: Vec<PreviewRow>,
    pub(super) plan: Option<SplitPlan>,
    pub(super) job: Option<TextToColumns>,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) all_skipped: bool,
    pub(super) focus: FocusHandle,
    pub(super) cancel_focus: FocusHandle,
    pub(super) back_focus: FocusHandle,
    pub(super) next_focus: FocusHandle,
    pub(super) finish_focus: FocusHandle,
    pub(super) choice_focus: FocusHandle,
    pub(super) tab_focus: FocusHandle,
    pub(super) semicolon_focus: FocusHandle,
    pub(super) comma_focus: FocusHandle,
    pub(super) space_focus: FocusHandle,
    pub(super) other_check_focus: FocusHandle,
    pub(super) consecutive_focus: FocusHandle,
    pub(super) qualifier_focus: FocusHandle,
    pub(super) ruler_focus: FocusHandle,
    pub(super) columns_focus: FocusHandle,
    pub(super) format_focus: FocusHandle,
    pub(super) date_order_focus: FocusHandle,
    pub(super) advanced_focus: FocusHandle,
    pub(super) decimal_focus: FocusHandle,
    pub(super) thousands_focus: FocusHandle,
    pub(super) trailing_focus: FocusHandle,
    pub(super) advanced_ok_focus: FocusHandle,
    pub(super) advanced_cancel_focus: FocusHandle,
    pub(super) confirm_cancel_focus: FocusHandle,
    pub(super) confirm_ok_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

#[derive(Default)]
pub(super) enum Session {
    #[default]
    Idle,
    Open(Box<Wizard>),
}

pub(super) struct Splitting {
    pub(super) document: WorkbookId,
    pub(super) slot: SplitSlot,
    pub(super) mark: crate::document::EditMark,
    pub(super) origin: Origin,
    pub(super) block: Range,
    pub(super) cancel: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SplitOutcome {
    Waiting,
    Done(SplitDone),
    Cancelled,
    Failed,
}

#[derive(Clone)]
pub(super) struct SplitSlot(Arc<std::sync::Mutex<SplitOutcome>>);

impl SplitSlot {
    pub(super) fn new() -> SplitSlot {
        SplitSlot(Arc::new(std::sync::Mutex::new(SplitOutcome::Waiting)))
    }

    pub(super) fn fill(&self, outcome: SplitOutcome) {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = outcome;
    }

    pub(super) fn read(&self) -> SplitOutcome {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn input_state(initial: &str, window: &mut Window, cx: &mut Context<Workspace>) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).default_value(initial.to_string()))
}

fn default_order() -> ImportDateOrder {
    match zenkai_i18n::active().language() {
        zenkai_types::Language::English => ImportDateOrder::Mdy,
        zenkai_types::Language::Spanish => ImportDateOrder::Dmy,
    }
}

pub(super) fn order_label(order: ImportDateOrder) -> &'static str {
    match order {
        ImportDateOrder::Mdy => t!("ttc.format.order.mdy"),
        ImportDateOrder::Dmy => t!("ttc.format.order.dmy"),
        ImportDateOrder::Ymd => t!("ttc.format.order.ymd"),
        ImportDateOrder::Myd => t!("ttc.format.order.myd"),
        ImportDateOrder::Dym => t!("ttc.format.order.dym"),
        ImportDateOrder::Ydm => t!("ttc.format.order.ydm"),
    }
}

const DATE_ORDERS: [ImportDateOrder; 6] = [
    ImportDateOrder::Mdy,
    ImportDateOrder::Dmy,
    ImportDateOrder::Ymd,
    ImportDateOrder::Myd,
    ImportDateOrder::Dym,
    ImportDateOrder::Ydm,
];

pub(super) fn date_orders() -> &'static [ImportDateOrder; 6] {
    &DATE_ORDERS
}

pub(super) fn absolute(pos: CellPos) -> String {
    format!("${}${}", pos.col, pos.row)
}

impl Wizard {
    pub(super) fn title(&self) -> String {
        let step = match self.step {
            Step::One => 1,
            Step::Two => 2,
            Step::Three => 3,
        };
        if self.whole_column {
            t!("ttc.title.step_range", step = step, range = self.source.to_string()).to_string()
        } else {
            t!("ttc.title.step", step = step).to_string()
        }
    }

    pub(super) fn split(&self) -> Split {
        if self.delimited {
            let mut delimiters = Vec::new();
            if self.tab {
                delimiters.push(Delimiter::Tab);
            }
            if self.semicolon {
                delimiters.push(Delimiter::Semicolon);
            }
            if self.comma {
                delimiters.push(Delimiter::Comma);
            }
            if self.space {
                delimiters.push(Delimiter::Space);
            }
            if self.other_on {
                if let Some(first) = self.other_char {
                    delimiters.push(Delimiter::Other(first));
                }
            }
            Split::Delimited {
                delimiters,
                consecutive: if self.consecutive {
                    Consecutive::TreatedAsOne
                } else {
                    Consecutive::EachSplits
                },
                qualifier: self.qualifier,
            }
        } else {
            Split::FixedWidth(Breaks::new(self.breaks.iter().copied()))
        }
    }

    pub(super) fn format(&self, piece: usize) -> ColumnFormat {
        self.formats.get(piece).copied().unwrap_or_default()
    }

    pub(super) fn order(&self, piece: usize) -> ImportDateOrder {
        self.orders.get(piece).copied().unwrap_or_else(default_order)
    }

    pub(super) fn job(&self) -> TextToColumns {
        let mut job = TextToColumns::new(self.source);
        job.destination = self.destination;
        job.split = self.split();
        job.formats = self.formats.clone();
        job.marks = self.marks;
        job
    }

    pub(super) fn widest(&self) -> usize {
        self.preview
            .iter()
            .map(|row| row.pieces.len())
            .max()
            .unwrap_or(0)
    }

    pub(super) fn selected_format(&self) -> ColumnFormat {
        self.format(self.selected_column)
    }

    pub(super) fn general_examples(&self) -> Vec<String> {
        let mut examples = Vec::new();
        for row in &self.preview {
            if !row.is_text {
                continue;
            }
            for (piece, text) in row.pieces.iter().enumerate() {
                if text.is_empty() || self.format(piece) != ColumnFormat::General {
                    continue;
                }
                if zenkai_engine::general_changes(text, self.marks)
                    && !examples.iter().any(|shown| shown == text)
                {
                    examples.push(text.clone());
                }
                if examples.len() == 3 {
                    return examples;
                }
            }
        }
        examples
    }

    pub(super) fn extra_columns(&self) -> bool {
        self.source.rows() > PREVIEW_ROWS as u32 && self.widest() > 0
    }

    pub(super) fn stops(&self) -> usize {
        if self.advanced_open {
            return 5;
        }
        if self.phase == Phase::Confirming {
            return 2;
        }
        match self.step {
            Step::One => 5,
            Step::Two if self.delimited => 12,
            Step::Two => 5,
            Step::Three => {
                if self.selected_format() == ColumnFormat::Date(self.order(self.selected_column)) {
                    8
                } else {
                    7
                }
            }
        }
    }
}

pub(super) fn field_text(entity: &Entity<InputState>, cx: &App) -> String {
    entity.read(cx).value().to_string()
}

fn sniff_delimiters(rows: &[PreviewRow]) -> Vec<Delimiter> {
    let mut counts = [(Delimiter::Semicolon, 0usize), (Delimiter::Comma, 0), (Delimiter::Tab, 0)];
    let mut spaces = 0usize;
    for row in rows.iter().filter(|row| row.is_text) {
        for c in row.text.chars() {
            match c {
                ';' => counts[0].1 += 1,
                ',' => counts[1].1 += 1,
                '\t' => counts[2].1 += 1,
                ' ' => spaces += 1,
                _ => {}
            }
        }
    }
    let best = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
    if best == 0 {
        return Vec::new();
    }
    let mut found: Vec<Delimiter> = counts
        .into_iter()
        .filter(|(_, n)| *n == best)
        .map(|(delimiter, _)| delimiter)
        .collect();
    if spaces > best {
        found.push(Delimiter::Space);
    }
    found
}

fn propose_breaks(rows: &[PreviewRow]) -> Vec<u32> {
    let longest = rows
        .iter()
        .filter(|row| row.is_text)
        .map(|row| row.text.len())
        .max()
        .unwrap_or(0);
    let line = rows
        .iter()
        .filter(|row| row.is_text)
        .find(|row| row.text.len() == longest)
        .map(|row| row.text.as_str())
        .unwrap_or("");
    let chars: Vec<char> = line.chars().collect();
    let mut breaks = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == ' ' {
            let mut end = index;
            while end < chars.len() && chars[end] == ' ' {
                end += 1;
            }
            if end - index >= 2 && end < chars.len() {
                breaks.push(index as u32);
            }
            index = end;
        } else {
            index += 1;
        }
    }
    breaks
}

pub(super) fn confirm_lines(plan: &SplitPlan) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(if plan.overwritten > 0 {
        t!("ttc.replace.head").to_string()
    } else {
        t!("ttc.replace.head_change").to_string()
    });
    if plan.overwritten > 0 {
        let range = overwrite_range_text(plan);
        lines.push(
            t!(
                "ttc.replace.cells",
                count = plan.overwritten,
                range = range
            )
            .to_string(),
        );
    }
    if plan.formulas > 0 {
        lines.push(t!("ttc.replace.formulas", count = plan.formulas).to_string());
    }
    if plan.general_zeros > 0 {
        lines.push(t!("ttc.replace.zeros", count = plan.general_zeros).to_string());
    }
    if plan.general_digits > 0 {
        lines.push(t!("ttc.replace.digits", count = plan.general_digits).to_string());
    }
    if plan.general_changed > 0 {
        lines.push(t!("ttc.replace.reworded", count = plan.general_changed).to_string());
    }
    if plan.general_dates > 0 {
        lines.push(
            t!(
                "ttc.replace.dates_general",
                count = plan.general_dates
            )
            .to_string(),
        );
    }
    if plan.date_unparsed > 0 {
        lines.push(t!("ttc.replace.dates", count = plan.date_unparsed).to_string());
    }
    if plan.wide_rows {
        lines.push(t!("ttc.replace.body.wide_rows").to_string());
    }
    lines.push(t!("ttc.replace.ask").to_string());
    lines
}

fn overwrite_range_text(plan: &SplitPlan) -> String {
    let Some(bound) = plan.overwrite_bound else {
        return String::new();
    };
    if plan.overwrite_areas <= 3 {
        return bound.to_string();
    }
    let first = plan.overwrite_first.map(|range| range.to_string()).unwrap_or_default();
    t!(
        "ttc.replace.range.more",
        first = first,
        count = plan.overwrite_areas - 1
    )
    .to_string()
}

pub(super) fn result_text(plan: &SplitPlan) -> String {
    let columns = t!("ttc.result.columns", count = u64::from(plan.widest)).to_string();
    let done = t!(
        "ttc.result.done",
        count = u64::from(plan.rows),
        rows = plan.rows,
        columns = columns
    )
    .to_string();
    let undo = t!("ttc.result.undo").to_string();
    if plan.not_text > 0 {
        let kept = t!("ttc.result.not_text", count = plan.not_text).to_string();
        format!("{done}. {kept}. {undo}")
    } else {
        format!("{done}. {undo}")
    }
}

impl Workspace {
    pub(super) fn text_columns_is_running(&self) -> bool {
        match &self.text_columns {
            Session::Open(wizard) => {
                (wizard.phase == Phase::Scanning || wizard.phase == Phase::Confirming)
                    && self.documents.active_id() == Some(wizard.origin.document)
            }
            Session::Idle => false,
        }
    }

    // Clicking the grid while the destination field is focused picks the destination.
    pub(super) fn pick_text_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.step != Step::Three {
            return;
        }
        if !wizard.destination_text.focus_handle(cx).is_focused(window) {
            return;
        }
        let start = self.grid.read(cx).selection().range().start;
        let text = absolute(start);
        wizard.destination_text.update(cx, |state, cx| {
            state.set_value(text, window, cx);
        });
        wizard.destination = start;
        wizard.destination_error = None;
        cx.notify();
    }

    pub(super) fn open_text_to_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.text_columns, Session::Idle) {
            self.focus_text_wizard(window, cx);
            return;
        }
        if self.format_dialog.is_some()
            || self.size_dialog.is_some()
            || self.paste_special.is_some()
            || self.unhide.is_some()
            || self.tab_color.is_some()
            || self.generate.is_some()
            || !matches!(self.duplicates, super::remove_duplicates::Duplicates::Idle)
            || !matches!(self.goal_seek, super::goal_seek::Session::Idle)
            || self.user_is_editing(cx)
        {
            return;
        }
        let Some(document) = self.documents.sheet_on_screen() else {
            return;
        };
        if document.read_only {
            self.notify(Severity::Warning, t!("notice.read_only_refused"), cx);
            return;
        }
        let Some(workbook) = document
            .workbook()
            .filter(|_| !document.has_pending())
        else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let selection = self.grid.read(cx).selection().range();
        if selection.cols() != 1 {
            if selection.cols() == MAX_COLS {
                self.notify(Severity::Warning, t!("ttc.refuse.whole_row"), cx);
            } else {
                self.notify(Severity::Warning, t!("ttc.refuse.multi_column"), cx);
            }
            return;
        }
        let sheet = document.sheet;
        let used_end = workbook.used_end(sheet);
        let Some(source) = selection.clip_to(used_end) else {
            self.notify(Severity::Info, t!("ttc.refuse.empty"), cx);
            return;
        };
        let whole_column = selection.rows() == MAX_ROWS;
        if workbook
            .filled_cells_within(sheet, source, 1)
            .is_empty()
        {
            self.notify(Severity::Info, t!("ttc.refuse.empty"), cx);
            return;
        }
        if let Some(merged) = workbook
            .merged(sheet)
            .into_iter()
            .find(|merged| merged.intersects(&source))
        {
            self.notify(
                Severity::Warning,
                t!("ttc.refuse.merged", range = merged.to_string()),
                cx,
            );
            return;
        }
        match workbook.text_to_columns_filtered(sheet, source) {
            Ok(false) => {}
            Ok(true) if whole_column => {
                self.notify(
                    Severity::Warning,
                    t!(
                        "ttc.refuse.hidden_in_column",
                        col = source.start.col.letters(),
                        range = source.to_string()
                    ),
                    cx,
                );
                return;
            }
            _ => {
                self.notify(Severity::Warning, t!("ttc.refuse.filtered"), cx);
                return;
            }
        }
        let origin = Origin::of(document, self.grid.read(cx).selection());
        let destination = absolute(source.start);
        let mut wizard = Wizard {
            origin,
            source,
            whole_column,
            step: Step::One,
            phase: Phase::Editing,
            delimited: true,
            tab: true,
            semicolon: false,
            comma: false,
            space: false,
            other_on: false,
            other: input_state("", window, cx),
            other_char: None,
            delimiters_touched: false,
            consecutive: false,
            qualifier: Qualifier::DoubleQuote,
            breaks: Vec::new(),
            breaks_touched: false,
            caret: 0,
            selected_break: None,
            formats: Vec::new(),
            orders: Vec::new(),
            selected_column: 0,
            destination_text: input_state(&destination, window, cx),
            destination: source.start,
            destination_error: None,
            marks: NumberMarks::default(),
            decimal_text: input_state(".", window, cx),
            thousands_text: input_state(",", window, cx),
            trailing_minus: true,
            advanced_open: false,
            advanced_error: None,
            preview: Vec::new(),
            plan: None,
            job: None,
            cancel: Arc::new(AtomicBool::new(false)),
            all_skipped: false,
            focus: cx.focus_handle(),
            cancel_focus: cx.focus_handle().tab_stop(true),
            back_focus: cx.focus_handle().tab_stop(true),
            next_focus: cx.focus_handle().tab_stop(true),
            finish_focus: cx.focus_handle().tab_stop(true),
            choice_focus: cx.focus_handle().tab_stop(true),
            tab_focus: cx.focus_handle().tab_stop(true),
            semicolon_focus: cx.focus_handle().tab_stop(true),
            comma_focus: cx.focus_handle().tab_stop(true),
            space_focus: cx.focus_handle().tab_stop(true),
            other_check_focus: cx.focus_handle().tab_stop(true),
            consecutive_focus: cx.focus_handle().tab_stop(true),
            qualifier_focus: cx.focus_handle().tab_stop(true),
            ruler_focus: cx.focus_handle().tab_stop(true),
            columns_focus: cx.focus_handle().tab_stop(true),
            format_focus: cx.focus_handle().tab_stop(true),
            date_order_focus: cx.focus_handle().tab_stop(true),
            advanced_focus: cx.focus_handle().tab_stop(true),
            decimal_focus: cx.focus_handle().tab_stop(true),
            thousands_focus: cx.focus_handle().tab_stop(true),
            trailing_focus: cx.focus_handle().tab_stop(true),
            advanced_ok_focus: cx.focus_handle().tab_stop(true),
            advanced_cancel_focus: cx.focus_handle().tab_stop(true),
            confirm_cancel_focus: cx.focus_handle().tab_stop(true),
            confirm_ok_focus: cx.focus_handle().tab_stop(true),
            _subscriptions: Vec::new(),
        };
        let other_entity = wizard.other.clone();
        let destination_entity = wizard.destination_text.clone();
        let decimal_entity = wizard.decimal_text.clone();
        let thousands_entity = wizard.thousands_text.clone();
        wizard._subscriptions.push(cx.subscribe_in(
            &other_entity,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if !matches!(this.text_columns, Session::Open(_)) {
                    return;
                }
                match event {
                    InputEvent::Change => this.text_other_changed(window, cx),
                    InputEvent::PressEnter { .. } => {}
                    _ => {}
                }
            },
        ));
        wizard._subscriptions.push(cx.subscribe_in(
            &destination_entity,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if !matches!(this.text_columns, Session::Open(_)) {
                    return;
                }
                match event {
                    InputEvent::Change => this.text_destination_changed(cx),
                    InputEvent::PressEnter { .. } => this.text_finish(window, cx),
                    _ => {}
                }
            },
        ));
        for entity in [decimal_entity, thousands_entity] {
            wizard._subscriptions.push(cx.subscribe_in(
                &entity,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if !matches!(this.text_columns, Session::Open(_)) {
                        return;
                    }
                    match event {
                        InputEvent::Change => this.text_advanced_changed(cx),
                        InputEvent::PressEnter { .. } => this.apply_text_advanced(window, cx),
                        _ => {}
                    }
                },
            ));
        }
        self.text_columns = Session::Open(Box::new(wizard));
        self.refresh_text_preview(cx);
        self.focus_text_wizard(window, cx);
        cx.notify();
    }

    fn focus_text_wizard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        window.focus(&wizard.next_focus, cx);
    }

    pub(super) fn close_text_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        if wizard.advanced_open {
            self.set_text_advanced(false, window, cx);
            return;
        }
        if wizard.phase == Phase::Confirming {
            self.dismiss_text_confirm(window, cx);
            return;
        }
        if wizard.phase == Phase::Scanning {
            self.cancel_text_scan(cx);
            return;
        }
        self.text_columns = Session::Idle;
        self.focus_grid(window, cx);
    }

    pub(super) fn cancel_text_to_columns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        if self.text_splitting.is_some() {
            self.cancel_text_split(cx);
            return;
        }
        match wizard.phase {
            Phase::Scanning => self.cancel_text_scan(cx),
            Phase::Confirming => self.dismiss_text_confirm(window, cx),
            Phase::Editing => self.close_text_columns(window, cx),
        }
    }

    fn cancel_text_scan(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Scanning {
            return;
        }
        wizard.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        cx.notify();
    }

    fn cancel_text_split(&mut self, cx: &mut Context<Self>) {
        if let Some(splitting) = &self.text_splitting {
            splitting.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        cx.notify();
    }

    fn text_other_changed(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        let text = field_text(&wizard.other, cx);
        wizard.other_char = text.chars().next();
        wizard.other_on = wizard.other_char.is_some();
        if wizard.other_on {
            wizard.delimiters_touched = true;
        }
        cx.notify();
        self.refresh_text_preview(cx);
    }

    fn text_destination_changed(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.destination_error = None;
        wizard.all_skipped = false;
        cx.notify();
    }

    fn text_advanced_changed(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.advanced_error = None;
        cx.notify();
    }

    pub(super) fn text_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.advanced_open {
            return;
        }
        match wizard.step {
            Step::One => {
                if wizard.delimited && !wizard.delimiters_touched {
                    let found = sniff_delimiters(&wizard.preview);
                    if !found.is_empty() {
                        wizard.tab = false;
                        wizard.semicolon = false;
                        wizard.comma = false;
                        wizard.space = false;
                        for delimiter in found {
                            match delimiter {
                                Delimiter::Tab => wizard.tab = true,
                                Delimiter::Semicolon => wizard.semicolon = true,
                                Delimiter::Comma => wizard.comma = true,
                                Delimiter::Space => wizard.space = true,
                                Delimiter::Other(_) => {}
                            }
                        }
                        wizard.delimiters_touched = true;
                    }
                }
                if !wizard.delimited && !wizard.breaks_touched {
                    wizard.breaks = propose_breaks(&wizard.preview);
                    wizard.selected_break = wizard.breaks.first().copied();
                }
                wizard.step = Step::Two;
                wizard.destination_error = None;
                let focus = if wizard.delimited {
                    wizard.tab_focus.clone()
                } else {
                    wizard.ruler_focus.clone()
                };
                window.focus(&focus, cx);
            }
            Step::Two => {
                wizard.step = Step::Three;
                wizard.destination_error = None;
                let focus = wizard.columns_focus.clone();
                window.focus(&focus, cx);
            }
            Step::Three => {}
        }
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.advanced_open {
            return;
        }
        match wizard.step {
            Step::One => {}
            Step::Two => {
                wizard.step = Step::One;
                let focus = wizard.choice_focus.clone();
                window.focus(&focus, cx);
            }
            Step::Three => {
                wizard.step = Step::Two;
                let focus = wizard.columns_focus.clone();
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn text_toggle_delimited(
        &mut self,
        delimited: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.delimited == delimited {
            return;
        }
        wizard.delimited = delimited;
        wizard.destination_error = None;
        cx.notify();
        self.refresh_text_preview(cx);
        let _ = window;
    }

    pub(super) fn text_toggle_delimiter(
        &mut self,
        delimiter: Delimiter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        match delimiter {
            Delimiter::Tab => wizard.tab = !wizard.tab,
            Delimiter::Semicolon => wizard.semicolon = !wizard.semicolon,
            Delimiter::Comma => wizard.comma = !wizard.comma,
            Delimiter::Space => wizard.space = !wizard.space,
            Delimiter::Other(_) => wizard.other_on = !wizard.other_on,
        }
        wizard.delimiters_touched = true;
        wizard.destination_error = None;
        cx.notify();
        self.refresh_text_preview(cx);
        let _ = window;
    }

    pub(super) fn text_toggle_consecutive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.consecutive = !wizard.consecutive;
        cx.notify();
        self.refresh_text_preview(cx);
        let _ = window;
    }

    pub(super) fn text_set_qualifier(&mut self, qualifier: Qualifier, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.qualifier = qualifier;
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_ruler_click(&mut self, at: usize, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.delimited {
            return;
        }
        let at = at as u32;
        if wizard.breaks.contains(&at) {
            wizard.selected_break = Some(at);
        } else {
            wizard.breaks.push(at);
            wizard.breaks.sort_unstable();
            wizard.selected_break = Some(at);
            wizard.breaks_touched = true;
        }
        wizard.caret = at as usize;
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_ruler_remove(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.delimited {
            return;
        }
        let Some(selected) = wizard.selected_break else {
            return;
        };
        wizard.breaks.retain(|kept| *kept != selected);
        wizard.selected_break = wizard.breaks.first().copied();
        wizard.breaks_touched = true;
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_ruler_move(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.delimited {
            return;
        }
        let longest = wizard
            .preview
            .iter()
            .filter(|row| row.is_text)
            .map(|row| row.text.chars().count())
            .max()
            .unwrap_or(0);
        wizard.caret = (wizard.caret as i32 + delta).clamp(0, longest as i32) as usize;
        cx.notify();
    }

    pub(super) fn text_ruler_insert(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing || wizard.delimited || wizard.caret == 0 {
            return;
        }
        let at = wizard.caret as u32;
        if !wizard.breaks.contains(&at) {
            wizard.breaks.push(at);
            wizard.breaks.sort_unstable();
            wizard.breaks_touched = true;
        }
        wizard.selected_break = Some(at);
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_select_column(&mut self, column: usize, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.selected_column = column.min(wizard.widest().saturating_sub(1));
        wizard.all_skipped = false;
        cx.notify();
    }

    pub(super) fn text_step_column(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        let widest = wizard.widest().max(1);
        let next = (wizard.selected_column as i32 + delta).clamp(0, widest as i32 - 1);
        wizard.selected_column = next as usize;
        cx.notify();
    }

    pub(super) fn text_set_format(&mut self, format: ColumnFormat, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        let selected = wizard.selected_column;
        while wizard.formats.len() <= selected {
            wizard.formats.push(ColumnFormat::General);
        }
        while wizard.orders.len() <= selected {
            wizard.orders.push(default_order());
        }
        wizard.formats[selected] = format;
        wizard.all_skipped = false;
        cx.notify();
    }

    pub(super) fn text_step_order(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        let orders = date_orders();
        let current = orders
            .iter()
            .position(|order| *order == wizard.order(wizard.selected_column))
            .unwrap_or(0);
        let next = (current as i32 + delta).clamp(0, orders.len() as i32 - 1) as usize;
        let selected = wizard.selected_column;
        while wizard.orders.len() <= selected {
            wizard.orders.push(default_order());
        }
        wizard.orders[selected] = orders[next];
        while wizard.formats.len() <= selected {
            wizard.formats.push(ColumnFormat::General);
        }
        if matches!(wizard.formats[selected], ColumnFormat::Date(_)) {
            wizard.formats[selected] = ColumnFormat::Date(orders[next]);
        }
        cx.notify();
    }

    pub(super) fn text_set_order(&mut self, order: ImportDateOrder, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        let selected = wizard.selected_column;
        while wizard.orders.len() <= selected {
            wizard.orders.push(default_order());
        }
        wizard.orders[selected] = order;
        while wizard.formats.len() <= selected {
            wizard.formats.push(ColumnFormat::General);
        }
        if matches!(wizard.formats[selected], ColumnFormat::Date(_)) {
            wizard.formats[selected] = ColumnFormat::Date(order);
        }
        cx.notify();
    }

    pub(super) fn set_text_advanced(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.advanced_open == open || wizard.phase != Phase::Editing {
            return;
        }
        wizard.advanced_open = open;
        wizard.advanced_error = None;
        if open {
            let focus = wizard.decimal_focus.clone();
            window.focus(&focus, cx);
        } else {
            let focus = wizard.advanced_focus.clone();
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    pub(super) fn apply_text_advanced(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if !wizard.advanced_open {
            return;
        }
        let decimal = field_text(&wizard.decimal_text, cx);
        let thousands = field_text(&wizard.thousands_text, cx);
        let decimal = decimal.trim().chars().next();
        let thousands = thousands.trim().chars().next();
        let (Some(decimal), Some(thousands)) = (decimal, thousands) else {
            wizard.advanced_error = Some(t!("ttc.adv.separators_equal").to_string());
            let focus = wizard.decimal_focus.clone();
            window.focus(&focus, cx);
            cx.notify();
            return;
        };
        match NumberMarks::new(
            decimal,
            thousands,
            if wizard.trailing_minus {
                TrailingMinus::Negative
            } else {
                TrailingMinus::KeptAsText
            },
        ) {
            Ok(marks) => {
                wizard.marks = marks;
                wizard.advanced_open = false;
                wizard.advanced_error = None;
                let focus = wizard.advanced_focus.clone();
                window.focus(&focus, cx);
                cx.notify();
                self.refresh_text_preview(cx);
            }
            Err(_) => {
                wizard.advanced_error = Some(t!("ttc.adv.separators_equal").to_string());
                let focus = wizard.decimal_focus.clone();
                window.focus(&focus, cx);
                cx.notify();
            }
        }
    }

    pub(super) fn text_toggle_other(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Editing {
            return;
        }
        wizard.other_on = !wizard.other_on;
        wizard.delimiters_touched = true;
        if wizard.other_on && wizard.other_char.is_none() {
            let focus = wizard.other.focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
        self.refresh_text_preview(cx);
    }

    pub(super) fn text_date_order(&self, cx: &mut Context<Self>) -> ImportDateOrder {
        let _ = cx;
        match &self.text_columns {
            Session::Open(wizard) => wizard.order(wizard.selected_column),
            Session::Idle => default_order(),
        }
    }

    pub(super) fn text_toggle_trailing(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.trailing_minus = !wizard.trailing_minus;
        wizard.advanced_error = None;
        cx.notify();
    }

    fn refresh_text_preview(&mut self, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        if !wizard.origin.is_current(document) {
            return;
        }
        let Some(workbook) = document.workbook() else {
            return;
        };
        let job = wizard.job();
        match workbook.text_to_columns_preview(document.sheet, &job, PREVIEW_ROWS) {
            Ok(preview) => wizard.preview = preview,
            Err(_) => wizard.preview = Vec::new(),
        }
        let widest = wizard.widest();
        if widest > 0 {
            wizard.selected_column = wizard.selected_column.min(widest - 1);
        }
        cx.notify();
    }

    pub(super) fn text_finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(_) = &self.text_columns else {
            return;
        };
        if self.text_wizard_busy_or_advanced() {
            return;
        }
        let origin = match &self.text_columns {
            Session::Open(wizard) => wizard.origin,
            Session::Idle => return,
        };
        let Some(document) = self.documents.active() else {
            return;
        };
        if !origin.is_current(document) {
            self.text_columns = Session::Idle;
            self.notify(Severity::Warning, t!("ttc.refuse.stale"), cx);
            self.focus_grid(window, cx);
            return;
        }
        let sheet = document.sheet;
        let sheet_name = document
            .sheets
            .iter()
            .find(|info| info.id == sheet)
            .map(|info| info.name.clone())
            .unwrap_or_default();
        let Some(shared) = document.begin_read() else {
            self.notify(Severity::Warning, t!("notice.still_calculating"), cx);
            return;
        };
        let typed = match &self.text_columns {
            Session::Open(wizard) => field_text(&wizard.destination_text, cx),
            Session::Idle => return,
        };
        let destination = {
            let workbook = document::read_shared(&shared);
            match workbook.text_to_columns_destination(sheet, typed.trim()) {
                Ok(destination) => destination,
                Err(SplitRefusal::OtherSheet) => {
                    self.fail_text_destination(
                        t!("ttc.dest.other_sheet", sheet = sheet_name).to_string(),
                        window,
                        cx,
                    );
                    return;
                }
                Err(_) => {
                    self.fail_text_destination(t!("ttc.dest.invalid").to_string(), window, cx);
                    return;
                }
            }
        };
        if let Session::Open(wizard) = &mut self.text_columns {
            wizard.destination = destination;
            wizard.destination_error = None;
        }
        let (job, all_skipped) = match &self.text_columns {
            Session::Open(wizard) => {
                let mut job = wizard.job();
                job.destination = destination;
                let widest = wizard.widest();
                let kept = (0..widest)
                    .filter(|piece| wizard.format(*piece) != ColumnFormat::Skip)
                    .count();
                (job, widest > 0 && kept == 0)
            }
            Session::Idle => return,
        };
        if all_skipped {
            self.fail_text_all_skipped(window, cx);
            return;
        }
        self.start_text_scan(job, origin, shared, window, cx);
    }

    fn text_wizard_busy_or_advanced(&self) -> bool {
        match &self.text_columns {
            Session::Open(wizard) => {
                wizard.phase != Phase::Editing || wizard.advanced_open
            }
            Session::Idle => true,
        }
    }

    fn fail_text_destination(
        &mut self,
        error: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.step = Step::Three;
        wizard.destination_error = Some(error);
        wizard.all_skipped = false;
        let focus = wizard.destination_text.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn fail_text_all_skipped(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        wizard.step = Step::Three;
        wizard.all_skipped = true;
        wizard.destination_error = None;
        let focus = wizard.columns_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn start_text_scan(
        &mut self,
        job: TextToColumns,
        origin: Origin,
        shared: SharedWorkbook,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text_columns_requests += 1;
        let request = self.text_columns_requests;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        if let Session::Open(wizard) = &mut self.text_columns {
            wizard.phase = Phase::Scanning;
            wizard.cancel = Arc::clone(&cancel);
            wizard.plan = None;
            wizard.job = Some(job.clone());
        }
        let sheet = origin.sheet;
        let label = t!("busy.checking_selection");
        let label_text = label.to_string();
        let show_label = label_text.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            let update = this.update(cx, |this, cx| {
                if matches!(&this.text_columns, Session::Open(wizard) if wizard.phase == Phase::Scanning)
                {
                    this.busy = Some(show_label.into());
                    cx.notify();
                }
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed before the Text to Columns scan pill");
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let planned = cx
                .background_executor()
                .spawn(async move {
                    let workbook = document::read_shared(&shared);
                    workbook.plan_text_to_columns(
                        sheet,
                        &job,
                        &stop,
                        &AtomicU32::new(0),
                    )
                })
                .await;
            let update = this.update_in(cx, |this, window, cx| {
                this.finish_text_scan(request, label, planned, window, cx);
            });
            if let Err(error) = update {
                tracing::debug!(%error, "workspace closed while Text to Columns scanned");
            }
        })
        .detach();
        cx.notify();
    }

    fn finish_text_scan(
        &mut self,
        request: u64,
        label: &str,
        planned: Result<SplitPlan, EngineError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_busy(label, cx);
        if request != self.text_columns_requests {
            return;
        }
        let Session::Open(_) = &self.text_columns else {
            return;
        };
        let Some(document) = self.documents.active() else {
            self.text_columns = Session::Idle;
            return;
        };
        let origin = match &self.text_columns {
            Session::Open(wizard) => wizard.origin,
            Session::Idle => return,
        };
        if !origin.is_current(document) {
            self.text_columns = Session::Idle;
            self.notify(Severity::Warning, t!("ttc.refuse.stale"), cx);
            self.focus_grid(window, cx);
            return;
        }
        match planned {
            Err(EngineError::Cancelled) => {
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                    wizard.plan = None;
                }
                self.notify(Severity::Info, t!("ttc.cancelled"), cx);
            }
            Err(EngineError::TextToColumns(refusal)) => self.fail_text_scan(refusal, window, cx),
            Err(error) => {
                tracing::warn!(%error, "Text to Columns scan failed");
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                }
                self.notify(Severity::Warning, error.to_string(), cx);
            }
            Ok(plan) => {
                if plan_is_clean(&plan) {
                    let job = match &self.text_columns {
                        Session::Open(wizard) => wizard.job.clone(),
                        Session::Idle => None,
                    };
                    if let Some(job) = job {
                        self.start_text_split(job, plan, origin, window, cx);
                    }
                } else if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Confirming;
                    wizard.plan = Some(plan);
                    let focus = wizard.confirm_cancel_focus.clone();
                    window.focus(&focus, cx);
                    cx.notify();
                }
            }
        }
    }

    fn fail_text_scan(
        &mut self,
        refusal: SplitRefusal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = |range: Range| range.to_string();
        match refusal {
            SplitRefusal::EverySkipped => self.fail_text_all_skipped(window, cx),
            SplitRefusal::Merged(range) => {
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                    wizard.step = Step::Three;
                }
                self.notify(
                    Severity::Warning,
                    t!("ttc.dest.merged", range = name(range)),
                    cx,
                );
                self.focus_text_destination(window, cx);
            }
            SplitRefusal::Array(range) => {
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                    wizard.step = Step::Three;
                }
                self.notify(
                    Severity::Warning,
                    t!("ttc.dest.array", range = name(range)),
                    cx,
                );
                self.focus_text_destination(window, cx);
            }
            SplitRefusal::Overlap => {
                let error = self.text_overlap_text();
                self.fail_text_destination(error, window, cx);
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                }
                cx.notify();
            }
            SplitRefusal::PastLastColumn => {
                let error = self.text_past_end_text();
                self.fail_text_destination(error, window, cx);
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                }
                cx.notify();
            }
            SplitRefusal::PastLastRow => {
                let error = self.text_past_rows_text();
                self.fail_text_destination(error, window, cx);
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                }
                cx.notify();
            }
            SplitRefusal::TooLarge => {
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                    let focus = wizard.finish_focus.clone();
                    window.focus(&focus, cx);
                }
                self.notify(Severity::Warning, t!("ttc.refuse.too_large"), cx);
            }
            SplitRefusal::OtherSheet | SplitRefusal::InvalidDestination => {
                self.fail_text_destination(t!("ttc.dest.invalid").to_string(), window, cx);
                if let Session::Open(wizard) = &mut self.text_columns {
                    wizard.phase = Phase::Editing;
                }
                cx.notify();
            }
            SplitRefusal::SeveralColumns | SplitRefusal::Nothing | SplitRefusal::Filtered => {
                self.text_columns = Session::Idle;
                self.notify(Severity::Warning, t!("ttc.refuse.stale"), cx);
                self.focus_grid(window, cx);
            }
        }
    }

    fn focus_text_destination(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &self.text_columns else {
            return;
        };
        let focus = wizard.destination_text.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn text_overlap_text(&self) -> String {
        let (destination, source, widest) = match &self.text_columns {
            Session::Open(wizard) => (wizard.destination, wizard.source, wizard.widest().max(1)),
            Session::Idle => return t!("ttc.dest.invalid").to_string(),
        };
        let written = Range::new(
            destination,
            CellPos::new(
                destination.row.offset(i64::from(source.rows()) - 1),
                destination.col.offset(widest as i64 - 1),
            ),
        );
        let meeting = Range::new(
            CellPos::new(
                written.start.row.max(source.start.row),
                written.start.col.max(source.start.col),
            ),
            CellPos::new(
                written.end.row.min(source.end.row),
                written.end.col.min(source.end.col),
            ),
        );
        t!(
            "ttc.dest.overlap",
            dest = absolute(destination),
            written = meeting.to_string(),
            src = source.to_string(),
            def = absolute(source.start)
        )
        .to_string()
    }

    fn text_past_end_text(&self) -> String {
        let (destination, widest) = match &self.text_columns {
            Session::Open(wizard) => (wizard.destination, wizard.widest().max(1)),
            Session::Idle => return t!("ttc.dest.invalid").to_string(),
        };
        let fit = u32::from(MAX_COLS).saturating_sub(u32::from(destination.col.get()));
        t!(
            "ttc.dest.past_end",
            n = widest as u64,
            m = u64::from(fit),
            dest = absolute(destination)
        )
        .to_string()
    }

    fn text_past_rows_text(&self) -> String {
        let (destination, rows) = match &self.text_columns {
            Session::Open(wizard) => (wizard.destination, wizard.source.rows()),
            Session::Idle => return t!("ttc.dest.invalid").to_string(),
        };
        let fit = MAX_ROWS.saturating_sub(destination.row.get());
        t!(
            "ttc.dest.past_rows",
            n = u64::from(rows),
            m = u64::from(fit),
            dest = absolute(destination)
        )
        .to_string()
    }

    pub(super) fn dismiss_text_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Confirming {
            return;
        }
        wizard.phase = Phase::Editing;
        wizard.plan = None;
        let focus = wizard.finish_focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn confirm_text_to_columns(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Session::Open(wizard) = &mut self.text_columns else {
            return;
        };
        if wizard.phase != Phase::Confirming {
            return;
        }
        let (job, plan, origin) = match (wizard.job.clone(), wizard.plan) {
            (Some(job), Some(plan)) => (job, plan, wizard.origin),
            _ => return,
        };
        self.start_text_split(job, plan, origin, window, cx);
    }

    fn start_text_split(
        &mut self,
        job: TextToColumns,
        plan: SplitPlan,
        origin: Origin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.active() else {
            return;
        };
        if !origin.is_current(document) {
            self.text_columns = Session::Idle;
            self.notify(Severity::Warning, t!("ttc.refuse.stale"), cx);
            self.focus_grid(window, cx);
            return;
        }
        let sheet = origin.sheet;
        let id = origin.document;
        let mark = document.edit_mark();
        let block = plan.block;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        let slot = SplitSlot::new();
        let filled = slot.clone();
        let queued = self.edit(window, cx, move |workbook| {
            match workbook.text_to_columns(sheet, &job, &stop, &AtomicU32::new(0)) {
                Ok(done) => {
                    filled.fill(SplitOutcome::Done(done));
                    Ok(())
                }
                Err(EngineError::Cancelled) => {
                    filled.fill(SplitOutcome::Cancelled);
                    Ok(())
                }
                Err(error) => {
                    filled.fill(SplitOutcome::Failed);
                    Err(error)
                }
            }
        });
        if !queued {
            if let Session::Open(wizard) = &mut self.text_columns {
                wizard.phase = Phase::Editing;
            }
            return;
        }
        self.text_columns = Session::Idle;
        self.text_splitting = Some(Splitting {
            document: id,
            slot,
            mark,
            origin,
            block,
            cancel,
        });
        self.start_long_job(LongJob::SplittingColumns, cx);
        self.focus_grid(window, cx);
    }

    pub(super) fn finish_text_split(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        let Some(splitting) = self
            .text_splitting
            .as_ref()
            .filter(|splitting| splitting.document == id)
        else {
            return;
        };
        let queued = self
            .documents
            .get(id)
            .is_some_and(|document| document.has_pending());
        if splitting.slot.read() == SplitOutcome::Waiting && queued {
            return;
        }
        let Some(splitting) = self.text_splitting.take() else {
            return;
        };
        self.end_long_job(LongJob::SplittingColumns, cx);
        match splitting.slot.read() {
            SplitOutcome::Waiting | SplitOutcome::Failed => {
                if let Some(document) = self.documents.get_mut(id) {
                    document.forget_unchanged_edit(splitting.mark);
                }
                self.retitle = true;
            }
            SplitOutcome::Cancelled => {
                if let Some(document) = self.documents.get_mut(id) {
                    document.forget_unchanged_edit(splitting.mark);
                }
                self.retitle = true;
                self.notify(Severity::Info, t!("ttc.cancelled"), cx);
            }
            SplitOutcome::Done(done) => {
                self.notify(Severity::Info, result_text(&done.plan), cx);
                let current = self.documents.active().is_some_and(|document| {
                    document.id == splitting.origin.document
                        && document.sheet == splitting.origin.sheet
                });
                if current {
                    self.grid.update(cx, |grid, cx| {
                        grid.select(done.plan.block.start, done.plan.block.end, cx);
                    });
                    self.refocus_grid = true;
                }
            }
        }
    }

    pub(super) fn abandon_text_split(&mut self, id: WorkbookId, cx: &mut Context<Self>) {
        if self
            .text_splitting
            .as_ref()
            .is_some_and(|splitting| splitting.document == id)
        {
            self.text_splitting = None;
            self.end_long_job(LongJob::SplittingColumns, cx);
        }
    }
}

fn plan_is_clean(plan: &SplitPlan) -> bool {
    plan.overwritten == 0
        && plan.formulas == 0
        && plan.general_zeros == 0
        && plan.general_digits == 0
        && plan.general_changed == 0
        && plan.general_dates == 0
        && plan.date_unparsed == 0
}

#[cfg(test)]
mod tests {
    use zenkai_types::{CellPos, Range};

    use super::{confirm_lines, plan_is_clean, result_text};
    use zenkai_engine::SplitPlan;

    fn plan() -> SplitPlan {
        SplitPlan {
            source: Range::parse_a1("A1:A5").unwrap(),
            rows: 3,
            widest: 3,
            block: Range::parse_a1("A1:C5").unwrap(),
            overwritten: 0,
            overwrite_areas: 0,
            overwrite_bound: None,
            overwrite_first: None,
            formulas: 0,
            not_text: 0,
            general_zeros: 0,
            general_digits: 0,
            general_changed: 0,
            general_dates: 0,
            date_unparsed: 0,
            wide_rows: false,
        }
    }

    #[test]
    fn a_clean_scan_reports_only_the_split_and_how_to_undo() {
        assert!(plan_is_clean(&plan()));
        assert_eq!(
            result_text(&plan()),
            "3 rows split into 3 columns. Ctrl+Z to undo"
        );
    }

    #[test]
    fn the_result_counts_the_cells_that_were_not_text() {
        let mut plan = plan();
        plan.not_text = 2;
        assert_eq!(
            result_text(&plan),
            "3 rows split into 3 columns. 2 cells were not text and were left as they are. Ctrl+Z to undo"
        );
        plan.rows = 1;
        plan.widest = 1;
        plan.not_text = 1;
        assert_eq!(
            result_text(&plan),
            "1 row split into 1 column. 1 cell was not text and was left as it is. Ctrl+Z to undo"
        );
    }

    #[test]
    fn the_confirm_dialog_lists_every_loss_on_its_own_line() {
        let mut plan = plan();
        plan.overwritten = 3;
        plan.overwrite_areas = 1;
        plan.overwrite_bound = Some(Range::parse_a1("B2:B4").unwrap());
        plan.overwrite_first = Some(Range::parse_a1("B2:B4").unwrap());
        plan.formulas = 1;
        plan.general_zeros = 1;
        plan.general_digits = 2;
        plan.general_changed = 1;
        plan.general_dates = 1;
        plan.date_unparsed = 1;
        assert!(!plan_is_clean(&plan));
        assert_eq!(
            confirm_lines(&plan),
            [
                "There's already data here.",
                "3 cells with data (B2:B4) will be replaced.",
                "1 formula in the source will become a value.",
                "1 value in a General column will lose its leading zeros.",
                "2 values in General columns have more than 15 digits and will be rounded.",
                "1 value in a General column will be rewritten as a number.",
                "1 value in a General column will become a date.",
                "1 value in a Date column does not fit its date order and will stay text.",
                "Do you want to continue?",
            ]
        );
    }

    #[test]
    fn scattered_overwrites_name_the_first_area_and_how_many_more() {
        let mut plan = plan();
        plan.overwritten = 5;
        plan.overwrite_areas = 5;
        plan.overwrite_bound = Some(Range::parse_a1("B1:C5").unwrap());
        plan.overwrite_first = Some(Range::parse_a1("B1:B2").unwrap());
        plan.wide_rows = true;
        let lines = confirm_lines(&plan);
        assert_eq!(lines[0], "There's already data here.");
        assert_eq!(
            lines[1],
            "5 cells with data (B1:B2 and 4 more) will be replaced."
        );
        assert_eq!(
            lines[2],
            "The counts include the rows past row 100, which hold more fields."
        );
        assert_eq!(CellPos::parse_a1("A1").unwrap().to_string(), "A1");
    }
}

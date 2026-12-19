use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use zenkai_engine::{
    ColumnFormat, ImportDateOrder, NumberMarks, Qualifier, Split, SplitDone, SplitPlan,
    TextToColumns, YearlessDates,
};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, WorkbookId};

use super::Workspace;
use super::remove_duplicates::Origin;
use super::text_columns_combo::OpenList;
use super::text_columns_model::{Control, Kind, Preview, Separators, split_of};
use super::text_columns_widgets::MAX_SHOWN_COLUMNS;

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
    pub(super) kind: Kind,
    pub(super) separators: Separators,
    pub(super) other: Entity<InputState>,
    pub(super) delimiters_touched: bool,
    pub(super) consecutive: bool,
    pub(super) qualifier: Qualifier,
    pub(super) breaks: Vec<u32>,
    pub(super) breaks_touched: bool,
    pub(super) caret: usize,
    pub(super) selected_break: Option<u32>,
    pub(super) dragging: bool,
    pub(super) formats: Vec<ColumnFormat>,
    pub(super) orders: Vec<ImportDateOrder>,
    pub(super) selected_column: usize,
    pub(super) destination_text: Entity<InputState>,
    pub(super) destination: CellPos,
    pub(super) destination_error: Option<String>,
    pub(super) destination_valid: Option<String>,
    pub(super) marks: NumberMarks,
    // Read when the wizard opens, so the preview, the scan and Finish agree.
    pub(super) dates: YearlessDates,
    pub(super) decimal_text: Entity<InputState>,
    pub(super) thousands_text: Entity<InputState>,
    pub(super) trailing_minus: bool,
    pub(super) advanced_open: bool,
    pub(super) advanced_error: Option<String>,
    pub(super) preview: Preview,
    pub(super) preview_request: u64,
    pub(super) scan_request: u64,
    pub(super) examples: Vec<String>,
    pub(super) delimiter_cursor: usize,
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
    pub(super) fixed_focus: FocusHandle,
    pub(super) preview_focus: FocusHandle,
    pub(super) preview_scroll: ScrollHandle,
    pub(super) ruler_scroll: ScrollHandle,
    pub(super) columns_scroll: ScrollHandle,
    pub(super) open_list: Option<OpenList>,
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
    pub(super) trailing_focus: FocusHandle,
    pub(super) advanced_ok_focus: FocusHandle,
    pub(super) advanced_cancel_focus: FocusHandle,
    pub(super) confirm_cancel_focus: FocusHandle,
    pub(super) confirm_ok_focus: FocusHandle,
    pub(super) _subscriptions: Vec<Subscription>,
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
    pub(super) cancel: Arc<AtomicBool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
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
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = outcome;
    }

    pub(super) fn read(&self) -> SplitOutcome {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

pub(super) fn input_state(
    initial: &str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).default_value(initial.to_string()))
}

pub(super) fn default_order() -> ImportDateOrder {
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
    pub(super) fn step_number(&self) -> usize {
        match self.step {
            Step::One => 1,
            Step::Two => 2,
            Step::Three => 3,
        }
    }

    // The full Excel string, kept as the accessible name of the dialog.
    pub(super) fn title(&self) -> String {
        let step = self.step_number();
        if self.whole_column {
            t!(
                "ttc.title.step_range",
                step = step,
                range = self.source.to_string()
            )
            .to_string()
        } else {
            t!("ttc.title.step", step = step).to_string()
        }
    }

    pub(super) fn step_text(&self) -> String {
        let n = self.step_number();
        if self.whole_column {
            t!("ttc.step_of_range", n = n, range = self.source.to_string()).to_string()
        } else {
            t!("ttc.step_of", n = n).to_string()
        }
    }

    pub(super) fn split(&self) -> Split {
        split_of(
            self.kind,
            &self.separators,
            self.consecutive,
            self.qualifier,
            &self.breaks,
        )
    }

    pub(super) fn format(&self, piece: usize) -> ColumnFormat {
        self.formats.get(piece).copied().unwrap_or_default()
    }

    pub(super) fn order(&self, piece: usize) -> ImportDateOrder {
        self.orders
            .get(piece)
            .copied()
            .unwrap_or_else(default_order)
    }

    pub(super) fn job(&self) -> TextToColumns {
        let mut job = TextToColumns::new(self.source, self.dates);
        job.destination = self.destination;
        job.split = self.split();
        job.formats = self.formats.clone();
        job.marks = self.marks;
        job
    }

    pub(super) fn widest(&self) -> usize {
        self.preview.widest
    }

    pub(super) fn shown_columns(&self) -> usize {
        self.widest().min(MAX_SHOWN_COLUMNS)
    }

    pub(super) fn selected_format(&self) -> ColumnFormat {
        self.format(self.selected_column)
    }

    fn reach_column(&mut self, column: usize) {
        if self.formats.len() <= column {
            self.formats.resize(column + 1, ColumnFormat::General);
        }
        if self.orders.len() <= column {
            self.orders.resize_with(column + 1, default_order);
        }
    }

    pub(super) fn set_selected_format(&mut self, format: ColumnFormat) {
        let column = self.selected_column;
        self.reach_column(column);
        self.formats[column] = format;
    }

    pub(super) fn set_selected_order(&mut self, order: ImportDateOrder) {
        let column = self.selected_column;
        self.reach_column(column);
        self.orders[column] = order;
        if matches!(self.formats[column], ColumnFormat::Date(_)) {
            self.formats[column] = ColumnFormat::Date(order);
        }
    }

    pub(super) fn refresh_examples(&mut self) {
        let mut examples: Vec<String> = Vec::new();
        'rows: for row in &self.preview.rows {
            if !row.is_text {
                continue;
            }
            for (piece, text) in row.pieces.iter().enumerate() {
                if text.is_empty() || self.format(piece) != ColumnFormat::General {
                    continue;
                }
                if zenkai_engine::general_changes(text, self.marks, self.dates)
                    && !examples.iter().any(|shown| shown == text)
                {
                    examples.push(text.clone());
                }
                if examples.len() == 3 {
                    break 'rows;
                }
            }
        }
        self.examples = examples;
    }

    pub(super) fn extra_columns(&self) -> bool {
        self.source.rows() > PREVIEW_ROWS as u32 && self.widest() > 0
    }

    pub(super) fn focus_for(&self, control: Control) -> FocusHandle {
        match control {
            Control::Choice => match self.kind {
                Kind::Delimited => self.choice_focus.clone(),
                Kind::FixedWidth => self.fixed_focus.clone(),
            },
            Control::Delimiters => [
                &self.tab_focus,
                &self.semicolon_focus,
                &self.comma_focus,
                &self.space_focus,
            ][self.delimiter_cursor.min(3)]
            .clone(),
            Control::Ruler => self.ruler_focus.clone(),
            Control::Format => self.format_focus.clone(),
        }
    }

    pub(super) fn stops(&self) -> usize {
        if self.advanced_open {
            return 5;
        }
        if self.phase == Phase::Confirming {
            return 2;
        }
        match (self.step, self.kind) {
            (Step::One, _) => 5,
            (Step::Two, Kind::Delimited) => 10,
            (Step::Two, Kind::FixedWidth) => 6,
            (Step::Three, _) => {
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

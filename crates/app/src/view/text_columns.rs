use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use zenkai_engine::{
    Breaks, ColumnFormat, Consecutive, Delimiter, ImportDateOrder, NumberMarks, PreviewRow,
    Qualifier, Split, SplitDone, SplitPlan, TextToColumns,
};
use zenkai_i18n::t;
use zenkai_types::{CellPos, Range, WorkbookId};

use super::Workspace;
use super::remove_duplicates::Origin;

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
    pub(super) destination_valid: Option<String>,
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
    pub(super) fn title(&self) -> String {
        let step = match self.step {
            Step::One => 1,
            Step::Two => 2,
            Step::Three => 3,
        };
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
        self.orders
            .get(piece)
            .copied()
            .unwrap_or_else(default_order)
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

    pub(super) fn longest_line(&self) -> usize {
        self.preview
            .iter()
            .filter(|row| row.is_text)
            .map(|row| row.text.chars().count())
            .max()
            .unwrap_or(0)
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

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use zenkai_grid::Selection;
use zenkai_types::{SheetId, WorkbookId};

use crate::document::EditMark;

pub(super) use super::error_convert_render::{error_tag_at, with_error_actions};

pub(super) struct Conversion {
    pub(super) document: WorkbookId,
    pub(super) sheet: SheetId,
    pub(super) slot: ConversionSlot,
    pub(super) mark: EditMark,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) request: u64,
    pub(super) phase: ConversionPhase,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ConversionPhase {
    Applying,
    Scanning,
}

impl Conversion {
    pub(super) fn cancellable(&self) -> bool {
        self.phase == ConversionPhase::Scanning
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ActiveError {
    Flagged,
    Ignored,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct ErrorState {
    pub(super) selection: Selection,
    pub(super) sheet: SheetId,
    pub(super) state: ActiveError,
}

#[derive(Clone)]
pub(super) struct ConversionSlot(Arc<Mutex<ConversionOutcome>>);

impl ConversionSlot {
    pub(super) fn new() -> ConversionSlot {
        ConversionSlot(Arc::new(Mutex::new(ConversionOutcome::Waiting)))
    }

    pub(super) fn fill(&self, outcome: ConversionOutcome) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = outcome;
    }

    pub(super) fn read(&self) -> ConversionOutcome {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ConversionOutcome {
    Waiting,
    Converted(zenkai_engine::NumberTextOutcome),
    Ignored(usize),
    Failed,
}

#[derive(Clone)]
pub(super) struct UndoSlot(Arc<Mutex<Option<bool>>>);

impl UndoSlot {
    pub(super) fn new() -> UndoSlot {
        UndoSlot(Arc::new(Mutex::new(None)))
    }

    pub(super) fn fill(&self, transient: bool) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(transient);
    }

    pub(super) fn take(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .unwrap_or(false)
    }
}

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use gpui_kit::Action;
use zenkai_grid::Selection;
use zenkai_types::{SheetId, WorkbookId};

use crate::actions::{ConvertToNumber, IgnoreError};
use crate::document::EditMark;

pub(super) use super::error_convert_render::error_tag_at;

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

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum ErrorMenuItem {
    #[default]
    Convert = 0,
    Ignore = 1,
}

impl ErrorMenuItem {
    const ALL: [ErrorMenuItem; 2] = [ErrorMenuItem::Convert, ErrorMenuItem::Ignore];
    pub(super) const COUNT: usize = Self::ALL.len();

    pub(super) fn below(self) -> ErrorMenuItem {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    pub(super) fn above(self) -> ErrorMenuItem {
        Self::ALL[(self as usize + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    pub(super) fn last() -> ErrorMenuItem {
        ErrorMenuItem::Ignore
    }

    pub(super) fn command(self) -> Box<dyn Action> {
        match self {
            ErrorMenuItem::Convert => Box::new(ConvertToNumber),
            ErrorMenuItem::Ignore => Box::new(IgnoreError),
        }
    }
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

#[cfg(test)]
mod tests {
    use gpui_kit::Action;

    use super::ErrorMenuItem;
    use crate::actions::{ConvertToNumber, IgnoreError};

    #[test]
    fn the_menu_opens_on_convert_to_number() {
        assert_eq!(ErrorMenuItem::default(), ErrorMenuItem::Convert);
    }

    #[test]
    fn arrows_move_between_the_two_items_and_wrap() {
        let first = ErrorMenuItem::default();
        assert_eq!(first.below(), ErrorMenuItem::Ignore);
        assert_eq!(first.below().below(), ErrorMenuItem::Convert);
        assert_eq!(first.above(), ErrorMenuItem::Ignore);
        assert_eq!(first.above().above(), ErrorMenuItem::Convert);
    }

    #[test]
    fn the_menu_counts_its_two_items_for_screen_readers() {
        assert_eq!(ErrorMenuItem::COUNT, 2);
    }

    #[test]
    fn end_goes_to_ignore_error() {
        assert_eq!(ErrorMenuItem::last(), ErrorMenuItem::Ignore);
    }

    #[test]
    fn enter_applies_the_focused_item() {
        assert_eq!(
            ErrorMenuItem::Convert.command().name(),
            ConvertToNumber.name()
        );
        assert_eq!(ErrorMenuItem::Ignore.command().name(), IgnoreError.name());
    }
}

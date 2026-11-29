use ironcalc::base::types::DateSystem as BookDateSystem;

use crate::workbook::Workbook;

// The day a workbook's date serials count from, as the file's `workbookPr date1904` says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateSystem {
    #[default]
    Date1900,
    Date1904,
}

impl DateSystem {
    // The serial of 31 December 9999, Excel's last date.
    pub(crate) fn last_serial(self) -> f64 {
        match self {
            DateSystem::Date1900 => 2_958_465.0,
            DateSystem::Date1904 => 2_957_003.0,
        }
    }
}

impl From<BookDateSystem> for DateSystem {
    fn from(date_system: BookDateSystem) -> DateSystem {
        match date_system {
            BookDateSystem::Date1900 => DateSystem::Date1900,
            BookDateSystem::Date1904 => DateSystem::Date1904,
        }
    }
}

impl From<DateSystem> for BookDateSystem {
    fn from(date_system: DateSystem) -> BookDateSystem {
        match date_system {
            DateSystem::Date1900 => BookDateSystem::Date1900,
            DateSystem::Date1904 => BookDateSystem::Date1904,
        }
    }
}

impl Workbook {
    // Fixed when the workbook is read: a new workbook and every csv count from 1900.
    pub fn date_system(&self) -> DateSystem {
        self.model.get_model().workbook.settings.date_system.into()
    }
}

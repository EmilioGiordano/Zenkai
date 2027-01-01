use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::error::EngineError;
use crate::workbook::Workbook;

impl Workbook {
    // Runs an edit that the user or an agent makes.
    pub fn run_edit<T>(
        &mut self,
        edit: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        self.start_edit();
        catch_unwind(AssertUnwindSafe(|| edit(self)))
            .unwrap_or_else(|_| Err(EngineError::stopped_on_file()))
    }
}

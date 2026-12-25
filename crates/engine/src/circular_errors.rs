// The cells that show the circular error, which a save writes without a value, and what the file
// asks of Excel because of them.

use ironcalc::base::types::{Cell, FormulaValue, Workbook};
use ironcalc::export::LoadCalculation;

use crate::saved::Contents;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CircularErrors {
    #[default]
    Absent,
    Present,
}

impl CircularErrors {
    pub(crate) fn add(&mut self, cell: &Cell) {
        if cell.shows_circular_error() {
            *self = CircularErrors::Present;
        }
    }

    pub(crate) fn join(&mut self, other: CircularErrors) {
        if other == CircularErrors::Present {
            *self = CircularErrors::Present;
        }
    }
}

pub(crate) fn load_calculation(
    sheets: impl IntoIterator<Item = CircularErrors>,
) -> LoadCalculation {
    match sheets
        .into_iter()
        .any(|errors| errors == CircularErrors::Present)
    {
        true => LoadCalculation::Full,
        false => LoadCalculation::AsSet,
    }
}

// The formulas without a value, by sheet, row and column, of a file that asks for the
// calculation; none are looked for in one that does not.
pub(crate) struct AskingFile {
    without_value: Vec<(usize, i32, i32)>,
}

impl AskingFile {
    // `book` as it was read, before the first evaluation gives them a value.
    pub(crate) fn read(book: &Workbook) -> AskingFile {
        let sheets = match book.settings.calculation.full_calculation_on_load {
            true => book.worksheets.as_slice(),
            false => &[],
        };
        let without_value = sheets
            .iter()
            .enumerate()
            .flat_map(|(index, sheet)| {
                let cells = sheet.sheet_data.iter();
                cells
                    .filter(|(_, _, cell)| {
                        matches!(cell.formula_value(), Some(FormulaValue::Unevaluated))
                    })
                    .map(move |(row, column, _)| (index, row, column))
            })
            .collect();
        AskingFile { without_value }
    }

    // Whether they all show the circular error in the evaluated `book`, as in a file a save
    // made ask because of them. Any other asks for itself.
    pub(crate) fn asks_for_a_circle(&self, book: &Workbook) -> bool {
        let shows_it = |&(sheet, row, column): &(usize, i32, i32)| {
            book.worksheets
                .get(sheet)
                .and_then(|sheet| sheet.sheet_data.get(row, column))
                .is_some_and(Cell::shows_circular_error)
        };
        !self.without_value.is_empty() && self.without_value.iter().all(shows_it)
    }
}

// What a save that copies the workbook part of the file changes in it. A file that came asking
// for the calculation always does.
pub(crate) fn changed_load(
    saved: &Contents,
    book: &Workbook,
    now: LoadCalculation,
) -> Option<LoadCalculation> {
    let always = book.settings.calculation.full_calculation_on_load;
    (saved.load != now && !always).then_some(now)
}

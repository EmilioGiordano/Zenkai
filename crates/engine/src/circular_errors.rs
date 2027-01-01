// The cells that show the circular error, which a save writes as 0, and what the file asks of
// Excel because of them.

use ironcalc::base::types::{Cell, Workbook};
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

// `asked` is what the file asks for whatever its sheets show.
pub(crate) fn load_calculation(
    asked: LoadCalculation,
    sheets: impl IntoIterator<Item = CircularErrors>,
) -> LoadCalculation {
    match sheets
        .into_iter()
        .any(|errors| errors == CircularErrors::Present)
    {
        true => LoadCalculation::Full,
        false => asked,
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

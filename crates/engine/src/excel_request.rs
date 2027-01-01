// What a save asks Excel to calculate, by what the file it writes still holds.

use ironcalc::base::LeftToExcel;
use ironcalc::export::LoadCalculation;

use crate::file::Unsupported;
use crate::held::Held;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PivotTables {
    // Each sheet has those it had in the file that was opened.
    Kept,
    // Some sheet went without, or there were none. A formula that reads one would give #REF!.
    Missing,
}

impl PivotTables {
    pub(crate) fn of(held: &Held) -> PivotTables {
        match held.any_sheet_links_to(Unsupported::PivotTables) {
            true => PivotTables::Kept,
            false => PivotTables::Missing,
        }
    }
}

// Deliberate: Excel trusts the values of a file, and calculates a cell marked by itself
// without those that read it, so the whole workbook is asked for.
pub(crate) fn asked_load(left: LeftToExcel, pivot_tables: PivotTables) -> LoadCalculation {
    match (left, pivot_tables) {
        (LeftToExcel::Formulas, _) | (LeftToExcel::FormulasOverPivotTables, PivotTables::Kept) => {
            LoadCalculation::Full
        }
        (LeftToExcel::Nothing, _)
        | (LeftToExcel::FormulasOverPivotTables, PivotTables::Missing) => LoadCalculation::AsSet,
    }
}

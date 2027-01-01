// The formulas of the random sheets. Each reads only columns to its left, or the other sheet,
// so a sort never makes a circle of them: those are in `tests/incremental_recalc.rs`.

use proptest::prelude::*;
use zenkai_types::{ColIdx, MAX_ROWS};

#[derive(Clone, Copy, Debug)]
enum OfSheet {
    Unnamed,
    Own,
    Other,
}

impl OfSheet {
    // Only the first two columns of the other sheet hold no formula.
    fn column(self, column: u16) -> u16 {
        match self {
            OfSheet::Unnamed | OfSheet::Own => column,
            OfSheet::Other => column % 2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Reference {
    sheet: OfSheet,
    column: u16,
    // Rows below the formula, or above it.
    distance: i64,
    fixed_row: bool,
    fixed_column: bool,
}

#[derive(Clone, Debug)]
pub(super) struct FormulaCase {
    shape: usize,
    one: Reference,
    two: Reference,
}

fn reference(before: u16) -> impl Strategy<Value = Reference> {
    (
        prop::sample::select(vec![
            OfSheet::Unnamed,
            OfSheet::Unnamed,
            OfSheet::Own,
            OfSheet::Other,
        ]),
        0..before,
        prop_oneof![2 => Just(0i64), 4 => -4..=4i64, 1 => -40..=40i64],
        prop::bool::weighted(0.3),
        any::<bool>(),
    )
        .prop_map(
            |(sheet, column, distance, fixed_row, fixed_column)| Reference {
                // Only the first two columns of the other sheet hold no formula.
                column: if matches!(sheet, OfSheet::Other) {
                    column % 2
                } else {
                    column
                },
                sheet,
                distance,
                fixed_row,
                fixed_column,
            },
        )
}

pub(super) fn formula(column: u16) -> impl Strategy<Value = FormulaCase> {
    (0..7usize, reference(column), reference(column)).prop_map(|(shape, one, two)| FormulaCase {
        shape,
        one,
        two,
    })
}

impl Reference {
    fn cell(&self, row: u32) -> String {
        let last = i64::from(MAX_ROWS);
        let read = (i64::from(row) + 1 + self.distance).clamp(1, last);
        let dollar = |fixed| if fixed { "$" } else { "" };
        format!(
            "{}{}{}{read}",
            dollar(self.fixed_column),
            ColIdx::clamped(i64::from(self.column)).letters(),
            dollar(self.fixed_row),
        )
    }

    fn text(&self, row: u32) -> String {
        let sheet = match self.sheet {
            OfSheet::Unnamed => "",
            OfSheet::Own => "Data!",
            OfSheet::Other => "Other!",
        };
        format!("{sheet}{}", self.cell(row))
    }
}

impl FormulaCase {
    // For a table at the end of the sheet: a sort there can take a formula to where it reads
    // past the last row, and today it is left naming a row no sheet has, not #REF!.
    pub(super) fn reading_upwards(mut self) -> FormulaCase {
        for reference in [&mut self.one, &mut self.two] {
            reference.distance = -reference.distance.abs();
        }
        self
    }

    pub(super) fn text(&self, row: u32) -> String {
        let (one, two) = (self.one.text(row), self.two.text(row));
        let corner = Reference {
            column: self.one.sheet.column(self.two.column),
            ..self.two
        }
        .cell(row);
        match self.shape {
            0 => format!("={one}"),
            1 => format!("={one}*2+{two}"),
            2 => format!("={one}&\"x\""),
            3 => format!("=SUM({one}:{corner})"),
            4 => format!("=COUNTA({one}:{corner})"),
            5 => format!("=IF({one}>1,{two},\"no\")"),
            _ => "=2^5".to_string(),
        }
    }
}

// Of another sheet, reading one cell of the table.
pub(super) fn formula_outside(row: u32, column: u16) -> String {
    let column = ColIdx::clamped(i64::from(column)).letters();
    format!("=Data!{column}{}&\"!\"", row + 1)
}

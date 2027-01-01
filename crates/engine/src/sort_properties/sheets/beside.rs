// What a real sheet has around the cells of a sort: on the same rows to their right, over them,
// or reading them from elsewhere. None of it stops the sort, and all of it stays in place.

use proptest::prelude::*;
use rust_xlsxwriter::{
    ConditionalFormatCell, ConditionalFormatCellRule, DataValidation, DataValidationRule, Format,
    Table, Workbook as Source, Worksheet,
};
use zenkai_types::Range;

use crate::sort_properties::pos;
use crate::workbook::{Engine, Workbook};

use super::building::OTHER;

// In the second row of the range or from there on, which the sort can move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OnTheRows {
    // The first save of a changed sheet that holds one writes every part from the model, without
    // the notes and the links, so a sheet with one has none of them.
    Spill,
    // Typed with Ctrl+Shift+Enter.
    Array,
    Merge,
    Table,
    // Many more cells than the range, on one row of every three.
    MoreCells,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OverTheCells {
    Rule,
    Validation,
    Name,
    WholeColumns,
    PartOfTheRows,
}

// On few sheets, as a row that holds any of them is not whole in the range.
pub(super) fn on_the_rows() -> impl Strategy<Value = Vec<OnTheRows>> {
    let all = vec![
        OnTheRows::Spill,
        OnTheRows::Array,
        OnTheRows::Merge,
        OnTheRows::Table,
        OnTheRows::MoreCells,
    ];
    prop_oneof![
        7 => Just(Vec::new()),
        3 => prop::sample::subsequence(all, 1..=5),
    ]
}

pub(super) fn over_the_cells() -> impl Strategy<Value = Vec<OverTheCells>> {
    let all = vec![
        OverTheCells::Rule,
        OverTheCells::Validation,
        OverTheCells::Name,
        OverTheCells::WholeColumns,
        OverTheCells::PartOfTheRows,
    ];
    prop::sample::subsequence(all, 0..=5)
}

impl OnTheRows {
    pub(super) fn write(self, sheet: &mut Worksheet, range: Range) {
        let (first, last) = (range.start.row.get() + 1, range.end.row.get());
        match self {
            OnTheRows::Spill => {
                sheet.write_dynamic_array_formula(first, 13, first + 1, 14, "=SEQUENCE(2,2)")
            }
            OnTheRows::Array => sheet.write_array_formula(first, 16, first + 1, 16, "=ROW(L1:L2)"),
            OnTheRows::Merge => {
                sheet.merge_range(first, 18, first + 1, 19, "merged", &Format::new())
            }
            OnTheRows::Table => {
                let table = Table::new().set_autofilter(false);
                sheet.add_table(first, 21, first + 2, 22, &table)
            }
            OnTheRows::MoreCells => {
                for row in (first..=last).step_by(3) {
                    for column in 30..70u16 {
                        sheet.write_number(row, column, column).unwrap();
                    }
                }
                return;
            }
        }
        .unwrap();
    }
}

impl OverTheCells {
    // `asked` is `range` down to where the sort is asked for. The name is not over it: it is read
    // by a formula, which takes seconds over whole columns.
    pub(super) fn write(self, source: &mut Source, range: Range, asked: Range) {
        let (first, last) = (range.start, asked.end);
        let (first_row, last_row) = (first.row.get(), last.row.get());
        let (first_column, last_column) = (first.col.get(), last.col.get());
        match self {
            OverTheCells::Rule => {
                let rule = ConditionalFormatCell::new()
                    .set_rule(ConditionalFormatCellRule::GreaterThan(1))
                    .set_format(Format::new().set_bold());
                let sheet = source.worksheet_from_name("Data").unwrap();
                sheet
                    .add_conditional_format(first_row, first_column, last_row, last_column, &rule)
                    .unwrap();
            }
            OverTheCells::Validation => {
                let validation = DataValidation::new()
                    .allow_whole_number(DataValidationRule::GreaterThan(0))
                    .ignore_blank(true);
                let sheet = source.worksheet_from_name("Data").unwrap();
                sheet
                    .add_data_validation(
                        first_row + 1,
                        first_column,
                        last_row,
                        first_column,
                        &validation,
                    )
                    .unwrap();
            }
            OverTheCells::Name => {
                let column = |column: u16| pos(0, column).col.letters();
                let refers_to = format!(
                    "=Data!${}${}:${}${}",
                    column(first_column),
                    first_row + 1,
                    column(last_column),
                    range.end.row.get() + 1
                );
                source.define_name("Sorted", &refers_to).unwrap();
            }
            OverTheCells::WholeColumns | OverTheCells::PartOfTheRows => {}
        }
    }

    pub(super) fn type_in(self, book: &mut Workbook, range: Range) {
        let (column, read) = match self {
            OverTheCells::Rule | OverTheCells::Validation => return,
            OverTheCells::Name => (4, "Sorted".to_string()),
            OverTheCells::WholeColumns => (5, "Data!A:H".to_string()),
            OverTheCells::PartOfTheRows => {
                let row = range.start.row.get() + 1;
                (
                    6,
                    format!("Data!{}", Range::new(pos(row, 0), pos(row + 1, 7))),
                )
            }
        };
        let text = format!("=COUNTIF({read},\">1\")+COUNTA({read})");
        book.set_input(OTHER, pos(0, column), &text).unwrap();
    }
}

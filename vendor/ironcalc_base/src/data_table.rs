//! The what-if data tables of a file: cells that hold the results of a formula for other values
//! of one or two input cells. They are kept with the values of the file and never calculated.

use bitcode::{Decode, Encode};

use crate::expressions::{
    parser::Node,
    types::Area,
    utils::{is_valid_row, number_to_column, parse_reference_a1},
};
use crate::model::{formula_value_to_spill_value, Model};
use crate::types::{ArrayKind, Cell};

/// Why an edit that deletes or moves away an input cell of a data table is refused: the table
/// could not be written without it.
pub(crate) const INPUT_LOST: &str = "Cannot leave a data table without its input cells";

/// The attributes a file gives to the formula element of a data table, in its order. The range
/// and the inputs have no text here: they are those of the cell and of its formula.
#[derive(Encode, Decode, Debug, Clone, PartialEq, Eq, Hash)]
pub struct DataTable {
    pub(crate) attributes: Vec<DataTableAttribute>,
}

#[derive(Encode, Decode, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataTableAttribute {
    Type,
    Range,
    TwoInputs(WrittenBoolean),
    InputOfRow(WrittenBoolean),
    AlwaysCalculated(WrittenBoolean),
    FirstInput,
    SecondInput,
}

/// A boolean as the file spells it.
#[derive(Encode, Decode, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WrittenBoolean {
    Zero,
    One,
    False,
    True,
}

impl WrittenBoolean {
    fn read(text: &str) -> Option<WrittenBoolean> {
        Some(match text {
            "0" => WrittenBoolean::Zero,
            "1" => WrittenBoolean::One,
            "false" => WrittenBoolean::False,
            "true" => WrittenBoolean::True,
            _ => return None,
        })
    }

    fn is_true(self) -> bool {
        matches!(self, WrittenBoolean::One | WrittenBoolean::True)
    }

    fn text(self) -> &'static str {
        match self {
            WrittenBoolean::Zero => "0",
            WrittenBoolean::One => "1",
            WrittenBoolean::False => "false",
            WrittenBoolean::True => "true",
        }
    }
}

/// A data table read from a file.
#[derive(Debug, PartialEq)]
pub struct ReadDataTable {
    pub table: DataTable,
    /// Its width and height.
    pub size: (i32, i32),
    /// The formula Excel shows in its cells, as `TABLE(B1,B2)`. The input whose values are in
    /// the row above the table goes first and the one of the column before it second.
    pub formula: String,
}

/// The cells whose place the values beside a data table take, in the order of the file.
struct Inputs {
    first: String,
    second: Option<String>,
}

impl DataTable {
    /// Reads the formula element of the cell (`row`, `column`) from the names and values of its
    /// attributes. None for one that [`DataTable::attributes_at`] would not write back as it is.
    pub fn read<'x>(
        attributes: impl IntoIterator<Item = (&'x str, &'x str)>,
        row: i32,
        column: i32,
    ) -> Option<ReadDataTable> {
        let mut kept = Vec::new();
        let (mut size, mut first, mut second) = (None, None, None);
        let (mut two_inputs, mut input_of_row) = (false, false);
        for (name, value) in attributes {
            kept.push(match name {
                "t" if value == "dataTable" => DataTableAttribute::Type,
                "ref" => {
                    size = Some(size_of_range(value, row, column)?);
                    DataTableAttribute::Range
                }
                "dt2D" => {
                    let written = WrittenBoolean::read(value)?;
                    two_inputs = written.is_true();
                    DataTableAttribute::TwoInputs(written)
                }
                "dtr" => {
                    let written = WrittenBoolean::read(value)?;
                    input_of_row = written.is_true();
                    DataTableAttribute::InputOfRow(written)
                }
                "ca" => DataTableAttribute::AlwaysCalculated(WrittenBoolean::read(value)?),
                "r1" if is_cell_name(value) => {
                    first = Some(value);
                    DataTableAttribute::FirstInput
                }
                "r2" if is_cell_name(value) => {
                    second = Some(value);
                    DataTableAttribute::SecondInput
                }
                _ => return None,
            });
        }
        let formula = match (two_inputs, input_of_row, first?, second) {
            (true, true, by_row, Some(by_column)) => format!("TABLE({by_row},{by_column})"),
            (false, true, by_row, None) => format!("TABLE({by_row},)"),
            (false, false, by_column, None) => format!("TABLE(,{by_column})"),
            _ => return None,
        };
        Some(ReadDataTable {
            table: DataTable { attributes: kept },
            size: size?,
            formula,
        })
    }

    /// The names and values to write for the table of `size` whose first cell, at (`row`,
    /// `column`), has `formula`. None when the formula does not read its inputs there.
    pub fn attributes_at(
        &self,
        row: i32,
        column: i32,
        size: (i32, i32),
        formula: &Node,
    ) -> Option<Vec<(&'static str, String)>> {
        let range = range_of_size(row, column, size)?;
        let inputs = self.inputs(row, column, formula)?;
        self.attributes
            .iter()
            .map(|attribute| {
                Some(match attribute {
                    DataTableAttribute::Type => ("t", "dataTable".to_string()),
                    DataTableAttribute::Range => ("ref", range.clone()),
                    DataTableAttribute::TwoInputs(value) => ("dt2D", value.text().to_string()),
                    DataTableAttribute::InputOfRow(value) => ("dtr", value.text().to_string()),
                    DataTableAttribute::AlwaysCalculated(value) => ("ca", value.text().to_string()),
                    DataTableAttribute::FirstInput => ("r1", inputs.first.clone()),
                    DataTableAttribute::SecondInput => ("r2", inputs.second.clone()?),
                })
            })
            .collect()
    }

    fn inputs(&self, row: i32, column: i32, formula: &Node) -> Option<Inputs> {
        let Node::NamedFunctionKind { args, .. } = formula else {
            return None;
        };
        let [by_row, by_column] = args.as_slice() else {
            return None;
        };
        // The file has no place for the sheet of an input, which is always that of the table.
        let input = |node: &Node| match node {
            Node::ReferenceKind {
                sheet_name: None,
                absolute_row: false,
                absolute_column: false,
                row: rows,
                column: columns,
                ..
            } => cell_name(row + rows, column + columns),
            _ => None,
        };
        let (first, second) = match (by_row, by_column) {
            (Node::EmptyArgKind, only) | (only, Node::EmptyArgKind) => (only, None),
            (by_row, by_column) => (by_row, Some(by_column)),
        };
        if second.is_some() != self.attributes.contains(&DataTableAttribute::SecondInput) {
            return None;
        }
        Some(Inputs {
            first: input(first)?,
            second: match second {
                Some(second) => Some(input(second)?),
                None => None,
            },
        })
    }
}

impl Cell {
    /// The data table whose first cell this is.
    pub fn data_table(&self) -> Option<&DataTable> {
        match self {
            Cell::ArrayFormula(array) => match &array.kind {
                ArrayKind::DataTable(table) => Some(table),
                ArrayKind::Cse | ArrayKind::Dynamic => None,
            },
            _ => None,
        }
    }

    /// Whether this is the first cell of a data table whose inputs `formula`, at (`row`,
    /// `column`), does not read.
    pub(crate) fn loses_data_table_input(&self, row: i32, column: i32, formula: &Node) -> bool {
        self.data_table()
            .is_some_and(|table| table.inputs(row, column, formula).is_none())
    }
}

impl Model<'_> {
    /// The cell (`row`, `column`) of a data table as one that only holds its value, which is what
    /// a copy of it takes. None for a cell that is in no data table.
    pub(crate) fn data_table_value(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<Option<Cell>, String> {
        let worksheet = self.workbook.worksheet(sheet)?;
        Ok(match worksheet.cell(row, column) {
            Some(Cell::ArrayFormula(array)) if matches!(array.kind, ArrayKind::DataTable(_)) => {
                let value = formula_value_to_spill_value(&array.v);
                Some(Cell::new_spill_cell(array.s, (row, column), value))
            }
            Some(cell @ Cell::SpillCell(spill)) => worksheet
                .cell(spill.a.0, spill.a.1)
                .filter(|first| first.data_table().is_some())
                .map(|_| cell.clone()),
            _ => None,
        })
    }

    /// The content a copy of the cell takes: as [Model::get_localized_cell_content], with the
    /// value of a cell of a data table in place of its formula.
    pub fn get_copied_cell_content(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Result<String, String> {
        match self.data_table_value(sheet, row, column)? {
            Some(cell) => self.localized_value_content(&cell),
            None => self.get_localized_cell_content(sheet, row, column),
        }
    }

    pub(crate) fn has_data_table_in(&self, area: &Area) -> Result<bool, String> {
        let cells = &self.workbook.worksheet(area.sheet)?.sheet_data;
        let last = (area.row + area.height - 1, area.column + area.width - 1);
        Ok(cells
            .iter_between((area.row, area.column), last)
            .any(|(_, _, cell)| cell.data_table().is_some()))
    }
}

fn cell_name(row: i32, column: i32) -> Option<String> {
    let letters = number_to_column(column)?;
    is_valid_row(row).then(|| format!("{letters}{row}"))
}

fn is_cell_name(text: &str) -> bool {
    parse_reference_a1(text)
        .and_then(|cell| cell_name(cell.row, cell.column))
        .is_some_and(|name| name == text)
}

fn range_of_size(row: i32, column: i32, (width, height): (i32, i32)) -> Option<String> {
    let first = cell_name(row, column)?;
    if (width, height) == (1, 1) {
        return Some(first);
    }
    let last = cell_name(row + height - 1, column + width - 1)?;
    Some(format!("{first}:{last}"))
}

fn size_of_range(range: &str, row: i32, column: i32) -> Option<(i32, i32)> {
    let last = range.split_once(':').map_or(range, |(_, last)| last);
    let last = parse_reference_a1(last)?;
    let size = (last.column - column + 1, last.row - row + 1);
    let is_forward = size.0 > 0 && size.1 > 0;
    (is_forward && range_of_size(row, column, size)? == range).then_some(size)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::expressions::{parser::new_parser_english, types::CellReferenceRC};
    use std::collections::HashMap;

    // The table of S2:T4 in a workbook of Excel 2021.
    const TWO_INPUTS: [(&str, &str); 6] = [
        ("t", "dataTable"),
        ("ref", "S2:T4"),
        ("dt2D", "1"),
        ("dtr", "1"),
        ("r1", "Q1"),
        ("r2", "Q2"),
    ];
    const ONE_INPUT: [(&str, &str); 3] = [("t", "dataTable"), ("ref", "S2:S4"), ("r1", "Q1")];

    fn parsed(formula: &str, row: i32, column: i32) -> Node {
        let sheets = vec!["Sheet1".to_string(), "Other".to_string()];
        let mut parser = new_parser_english(sheets, Vec::new(), HashMap::new());
        let cell = CellReferenceRC {
            sheet: "Sheet1".to_string(),
            row,
            column,
        };
        parser.parse(formula, &cell)
    }

    fn texts<'x>(written: &'x [(&'static str, String)]) -> Vec<(&'x str, &'x str)> {
        written.iter().map(|(n, v)| (*n, v.as_str())).collect()
    }

    #[test]
    fn the_attributes_are_written_as_they_were_read() {
        let by_row = [("ca", "true"), ("r1", "AB7"), ("dtr", "1")];
        let by_row = [by_row.as_slice(), &[("ref", "S2"), ("t", "dataTable")]].concat();
        for (attributes, size, formula) in [
            (TWO_INPUTS.to_vec(), (2, 3), "TABLE(Q1,Q2)"),
            (ONE_INPUT.to_vec(), (1, 3), "TABLE(,Q1)"),
            (by_row, (1, 1), "TABLE(AB7,)"),
        ] {
            let read = DataTable::read(attributes.iter().copied(), 2, 19).unwrap();
            assert_eq!((read.size, read.formula.as_str()), (size, formula));
            let node = parsed(&read.formula, 2, 19);
            let written = read.table.attributes_at(2, 19, size, &node).unwrap();
            assert_eq!(texts(&written), attributes);
        }
    }

    #[test]
    fn a_table_written_in_another_form_is_not_read() {
        let read = |attributes: &[(&str, &str)]| {
            DataTable::read(attributes.iter().copied(), 2, 19).is_some()
        };
        assert!(read(&TWO_INPUTS));
        for (name, value) in [
            ("t", "array"),
            ("ref", "S2:$T$4"),
            ("ref", "S2:S2"),
            ("ref", "S3:T4"),
            ("ref", "S2:R4"),
            ("ref", "S2:T4:U5"),
            ("ref", "S2:T1048577"),
            ("ref", ""),
            ("dt2D", "0"),
            ("dt2D", "TRUE"),
            ("dtr", "0"),
            ("dtr", ""),
            ("r1", "$Q$1"),
            ("r1", "q1"),
            ("r1", "Q01"),
            ("r1", "XFE1"),
            ("r2", "#REF!"),
        ] {
            let mut attributes = TWO_INPUTS;
            let changed = attributes.iter_mut().find(|held| held.0 == name).unwrap();
            changed.1 = value;
            assert!(!read(&attributes), "{name}={value}");
        }
        for name in ["ref", "dt2D", "dtr", "r1", "r2"] {
            let without: Vec<_> = TWO_INPUTS.into_iter().filter(|a| a.0 != name).collect();
            assert!(!read(&without), "{name}");
        }
        for name in ["del1", "del2", "aca", "bx", "si", "space", "other"] {
            let with = [ONE_INPUT.as_slice(), &[(name, "0")]].concat();
            assert!(!read(&with), "{name}");
        }
    }

    #[test]
    fn a_formula_that_does_not_read_the_inputs_is_not_written() {
        let two = DataTable::read(TWO_INPUTS, 2, 19).unwrap().table;
        let one = DataTable::read(ONE_INPUT, 2, 19).unwrap().table;
        let writes = |table: &DataTable, formula: &str| {
            let node = parsed(formula, 2, 19);
            table.attributes_at(2, 19, (2, 3), &node).is_some()
        };
        assert!(writes(&two, "TABLE(A1,B5)") && writes(&one, "TABLE(,B5)"));
        for formula in [
            "TABLE(#REF!,Q2)",
            "TABLE(Q1,#REF!)",
            "TABLE(Other!Q1,Q2)",
            "TABLE($Q$1,Q2)",
            "TABLE(Q1:Q2,Q2)",
            "TABLE(Q1,)",
            "TABLE(Q1)",
            "Q1",
        ] {
            assert!(!writes(&two, formula), "{formula}");
        }
        for formula in ["TABLE(,#REF!)", "TABLE(Q1,Q2)", "TABLE(,)"] {
            assert!(!writes(&one, formula), "{formula}");
        }
        let node = parsed("TABLE(Q1,Q2)", 2, 19);
        assert!(two.attributes_at(1, 19, (2, 3), &node).is_none());
        assert!(two.attributes_at(1_048_575, 19, (2, 3), &node).is_none());
    }
}

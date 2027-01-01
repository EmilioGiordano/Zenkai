// Rows inserted into a table's data body take the formula of each calculated column, and columns
// inserted inside a table take a header, as in Excel, in the same undo step as the insert.

use ironcalc::base::RowInsert;
use ironcalc::base::expressions::parser::Node;
use ironcalc::base::expressions::parser::stringify::to_english_string;
use ironcalc::base::expressions::types::CellReferenceRC;
use zenkai_types::{CellPos, ColIdx, LineAxis, LineChange, LineOp, Range, RowIdx, SheetId};

use crate::data_table_formula::calls_table;
use crate::error::EngineError;
use crate::paste_special::formula_parser;
use crate::table_columns::inserted_inside;
use crate::table_shift::{CarriedTable, SheetTables, tables_taking_columns};
use crate::table_xml::calculated_column_formulas;
use crate::workbook::{
    Engine, MAX_FILL_CELLS, Workbook, check_formula_size, check_input, col_i32, rejected, row_i32,
};

// The text written by one insert: a fill of MAX_FILL_CELLS cells at 64 bytes, a long table
// formula such as `SUM(Table1[[#This Row],[January]:[December]])*Rates[Tax]`.
const MAX_CALCULATED_FILL_BYTES: u64 = MAX_FILL_CELLS * 64;

const TEXT_FORMAT: &str = "@";

struct ColumnFill {
    col: ColIdx,
    first_data_row: RowIdx,
    formula: String,
}

impl Workbook {
    // Refuses the inserts of `runs`, the first line and the count of each, that together would
    // make too many formatted cells. A command that does them one by one asks before the first,
    // so that being refused leaves the undo and redo history as it was.
    pub fn check_inserts(
        &self,
        sheet: SheetId,
        axis: LineAxis,
        runs: &[(u32, u32)],
    ) -> Result<(), EngineError> {
        match axis {
            LineAxis::Row => {
                let runs = runs
                    .iter()
                    .map(|(first, count)| self.row_insert(sheet, *first, *count))
                    .collect::<Result<Vec<_>, _>>()?;
                self.model.check_row_inserts(sheet.0, &runs)
            }
            LineAxis::Column => {
                let runs = runs
                    .iter()
                    .map(|(first, count)| Ok((line_i32(*first)?, count_i32(*count)?)))
                    .collect::<Result<Vec<_>, EngineError>>()?;
                self.model.check_column_inserts(sheet.0, &runs)
            }
        }
        .map_err(rejected)
    }

    // Excel gives a row inserted right under the header of a table the format of its first
    // data row, in the columns of the table, not the one of the header.
    pub(crate) fn row_insert(
        &self,
        sheet: SheetId,
        first: u32,
        count: u32,
    ) -> Result<RowInsert, EngineError> {
        let tables = match self
            .sheet_key(sheet)
            .and_then(|id| self.carried.sheet_tables(id))
        {
            Some(SheetTables::Tracked(tables)) => tables.as_slice(),
            _ => &[],
        };
        let from_below = tables
            .iter()
            .filter(|table| is_first_data_row(table, first))
            .map(|table| (col_i32(table.range.start.col), col_i32(table.range.end.col)))
            .collect();
        Ok(RowInsert {
            first: line_i32(first)?,
            count: count_i32(count)?,
            from_below,
        })
    }

    pub(crate) fn insert_rows_filling_tables(
        &mut self,
        sheet: SheetId,
        op: LineOp,
        insert: impl FnOnce(&mut Self) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        let growing = self.tables_growing_with(sheet, op)?;
        if growing.is_empty() {
            return self.edit_lines(sheet, op, insert);
        }
        self.in_a_step_or_taken_back(|book| {
            book.edit_lines(sheet, op, insert)?;
            book.fill_calculated_columns(sheet, op, &growing)
        })
    }

    pub(crate) fn insert_columns_into_tables(
        &mut self,
        sheet: SheetId,
        op: LineOp,
        insert: impl FnOnce(&mut Self) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        if self.headers_of_new_columns(sheet, op).is_empty() {
            return self.edit_lines(sheet, op, insert);
        }
        self.in_a_step_or_taken_back(|book| book.edit_lines(sheet, op, insert))
    }

    fn in_a_step_or_taken_back(
        &mut self,
        edit: impl FnOnce(&mut Self) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        // Inside a caller's step the caller owns the step, so only an insert that opens its
        // own takes it back.
        let owns_step = !self.model.is_edit_group_open();
        let depth = self.undo_depth();
        let edited = self.as_one_undo_step(edit);
        if edited.is_err() && owns_step {
            self.take_back_past(depth)?;
        }
        edited
    }

    // The header cells of the columns `op` inserts inside tables, one run for each table, known
    // before it runs. A table the insert drops takes none: its cells are a plain range by then.
    pub(crate) fn headers_of_new_columns(
        &self,
        sheet: SheetId,
        op: LineOp,
    ) -> Vec<(CellPos, Vec<String>)> {
        let book = &self.model.get_model().workbook;
        let Some(worksheet) = book.worksheets.get(sheet.0 as usize) else {
            return Vec::new();
        };
        let Some(tables) = self.carried.sheet_tables(worksheet.sheet_id) else {
            return Vec::new();
        };
        tables_taking_columns(tables, op, self.display_language, worksheet, book)
            .into_iter()
            .filter(|table| table.header_rows > 0)
            .filter_map(|mut table| {
                let at = inserted_inside(table.range, op)?;
                let new = table.columns.drain(at..);
                let new = new.take(usize::try_from(op.count).ok()?).collect();
                let first = ColIdx::new(u16::try_from(op.at).ok()?)?;
                Some((CellPos::new(table.range.start.row, first), new))
            })
            .collect()
    }

    pub(crate) fn write_headers(
        &mut self,
        sheet: SheetId,
        headers: &[(CellPos, Vec<String>)],
    ) -> Result<(), EngineError> {
        for (first, names) in headers {
            let last = first.col.offset(names.len() as i64 - 1);
            let area = Range::new(*first, CellPos::new(first.row, last));
            self.log_bookkeeping(sheet, area);
            let written = self.model.write_within(sheet, area, |model| {
                let was_paused = model.is_evaluation_paused();
                model.pause_evaluation();
                let written = (col_i32(first.col)..)
                    .zip(names)
                    .try_for_each(|(column, name)| {
                        model.set_user_input(sheet.0, row_i32(first.row), column, name)
                    });
                if !was_paused {
                    model.resume_evaluation();
                    model.evaluate();
                }
                written
            });
            written.map_err(rejected)?;
        }
        Ok(())
    }

    // The tables with a calculated column that `op` adds data rows to, known before it
    // runs. A fill past the budgets refuses the insert before anything is written.
    fn tables_growing_with(&self, sheet: SheetId, op: LineOp) -> Result<Vec<String>, EngineError> {
        let Some(SheetTables::Tracked(tables)) = self
            .sheet_key(sheet)
            .and_then(|id| self.carried.sheet_tables(id))
        else {
            return Ok(Vec::new());
        };
        let mut names = Vec::new();
        let mut lengths = Vec::new();
        for table in tables.iter().filter(|table| adds_data_rows(table, op)) {
            let formulas = calculated_column_formulas(&table.xml);
            if formulas.is_empty() {
                continue;
            }
            lengths.extend(formulas.iter().map(|(_, formula)| formula.len()));
            names.push(table.name.clone());
        }
        if !fill_fits(op.count, &lengths) {
            return Err(EngineError::FillTooManyCells);
        }
        Ok(names)
    }

    // Reads each table as it stands after the insert, so the formula is the one the table
    // keeps for its first data row, references already shifted by the insert. Every cell is
    // built and checked before the first is written, so a refusal writes none.
    fn fill_calculated_columns(
        &mut self,
        sheet: SheetId,
        op: LineOp,
        growing: &[String],
    ) -> Result<(), EngineError> {
        let Some(SheetTables::Tracked(tables)) = self
            .sheet_key(sheet)
            .and_then(|id| self.carried.sheet_tables(id))
        else {
            return Ok(());
        };
        let fills: Vec<ColumnFill> = tables
            .iter()
            .filter(|table| growing.contains(&table.name))
            .flat_map(column_fills)
            .collect();
        if fills.is_empty() {
            return Ok(());
        }
        let sheet_name = self
            .model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(rejected)?
            .get_name();
        let mut parser = formula_parser(self);
        let first_new = RowIdx::clamped(i64::from(op.at));
        let mut writes = Vec::with_capacity(fills.len());
        for fill in fills {
            let context = |row: RowIdx| CellReferenceRC {
                sheet: sheet_name.clone(),
                row: row_i32(row),
                column: col_i32(fill.col),
            };
            // Checked before parsing: the parser recurses once per level of nesting.
            let text = format!("={}", fill.formula);
            check_formula_size(&text)?;
            let node = parser.parse(&fill.formula, &context(fill.first_data_row));
            if matches!(node, Node::ParseErrorKind { .. }) || calls_table(&text) {
                tracing::warn!(
                    formula = %fill.formula,
                    "a calculated column formula cannot be entered; its new rows stay empty"
                );
                continue;
            }
            let inputs: Vec<Vec<String>> = (0..op.count)
                .map(|offset| {
                    let row = first_new.offset(i64::from(offset));
                    vec![format!("={}", to_english_string(&node, &context(row)))]
                })
                .collect();
            inputs
                .iter()
                .flatten()
                .try_for_each(|text| check_input(text))?;
            writes.push((CellPos::new(first_new, fill.col), inputs));
        }
        writes
            .iter()
            .try_for_each(|(origin, inputs)| self.fill_new_cells(sheet, *origin, inputs))
    }

    // A formula entered in a cell formatted as Text stays text, but the column of a table is
    // calculated whatever its format, which the new cells take from the row above.
    fn fill_new_cells(
        &mut self,
        sheet: SheetId,
        origin: CellPos,
        inputs: &[Vec<String>],
    ) -> Result<(), EngineError> {
        if self.cell(sheet, origin).style.num_fmt != TEXT_FORMAT {
            return self.set_inputs(sheet, origin, inputs);
        }
        let column = col_i32(origin.col);
        let cells: Vec<(i32, i32)> = (row_i32(origin.row)..)
            .zip(inputs)
            .map(|(row, _)| (row, column))
            .collect();
        self.format_new_cells(sheet, &cells, "general")?;
        self.set_inputs(sheet, origin, inputs)?;
        self.format_new_cells(sheet, &cells, TEXT_FORMAT)
    }

    fn format_new_cells(
        &mut self,
        sheet: SheetId,
        cells: &[(i32, i32)],
        code: &str,
    ) -> Result<(), EngineError> {
        self.model
            .set_cells_number_format(sheet.0, cells, code)
            .map_err(rejected)
    }
}

// Whether `rows` new rows in columns whose formulas are `lengths` bytes long stay within the
// fill budgets.
fn fill_fits(rows: u32, lengths: &[usize]) -> bool {
    let rows = u64::from(rows);
    let cells = rows.saturating_mul(lengths.len() as u64);
    let bytes = lengths.iter().fold(0u64, |sum, length| {
        sum.saturating_add(rows.saturating_mul(*length as u64 + 1))
    });
    cells <= MAX_FILL_CELLS && bytes <= MAX_CALCULATED_FILL_BYTES
}

// Rows inserted below the header row and up to the totals row join the data body; at the
// header row they move the table, below the totals row they leave it alone.
fn is_first_data_row(table: &CarriedTable, row: u32) -> bool {
    let first = u64::from(table.range.start.row.get()) + u64::from(table.header_rows);
    let has_data = first + u64::from(table.totals_rows) <= u64::from(table.range.end.row.get());
    table.header_rows > 0 && has_data && u64::from(row) == first
}

fn count_i32(count: u32) -> Result<i32, EngineError> {
    i32::try_from(count).map_err(|error| rejected(error.to_string()))
}

// The number of the line at an index.
fn line_i32(index: u32) -> Result<i32, EngineError> {
    Ok(count_i32(index)?.saturating_add(1))
}

fn adds_data_rows(table: &CarriedTable, op: LineOp) -> bool {
    op.axis == LineAxis::Row
        && op.change == LineChange::Insert
        && op.count > 0
        && table.range.start.row.get() < op.at
        && op.at <= table.range.end.row.get()
}

fn column_fills(table: &CarriedTable) -> Vec<ColumnFill> {
    let Some(first_data_row) = RowIdx::new(table.range.start.row.get() + table.header_rows) else {
        return Vec::new();
    };
    calculated_column_formulas(&table.xml)
        .into_iter()
        .filter_map(|(offset, formula)| {
            let col = ColIdx::new(table.range.start.col.get().checked_add(offset)?)?;
            Some(ColumnFill {
                col,
                first_data_row,
                formula,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use rust_xlsxwriter::{Table, TableColumn};
    use zenkai_types::{CellPos, LineAxis, LineChange, LineOp, SheetId};

    use super::fill_fits;
    use crate::error::EngineError;
    use crate::undo_limit::tests::{assert_history_whole, fill_history};
    use crate::workbook::Engine;

    #[test]
    fn an_insert_that_fails_after_it_wrote_keeps_every_older_step() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("table.xlsx");
        let mut source = rust_xlsxwriter::Workbook::new();
        let columns = [
            TableColumn::new().set_header("Jan"),
            TableColumn::new()
                .set_header("Twice")
                .set_formula("Table1[@Jan]*2"),
        ];
        let table = Table::new().set_name("Table1").set_columns(&columns);
        let sheet = source.add_worksheet();
        sheet.add_table(0, 0, 4, 1, &table).unwrap();
        source.save(&path).unwrap();
        let mut book = crate::open_xlsx_with(&path, crate::XlsxReader::Fast)
            .unwrap()
            .workbook;
        let sheet = SheetId(0);
        let op = LineOp {
            axis: LineAxis::Row,
            change: LineChange::Insert,
            at: 2,
            count: 1,
        };
        assert!(!book.tables_growing_with(sheet, op).unwrap().is_empty());

        fill_history(&mut book);
        let depth = book.undo_depth();
        let written = CellPos::parse_a1("H1").unwrap();
        let failed = book.insert_rows_filling_tables(sheet, op, |book| {
            book.set_input(sheet, written, "part")?;
            assert!(book.undo_depth() == depth, "the step is still open");
            Err(EngineError::FillTooManyCells)
        });
        assert!(failed.is_err());
        assert_eq!(book.input(sheet, written), "");
        assert_history_whole(&mut book);
    }

    #[test]
    fn fill_budget_holds_a_million_cells_and_64_bytes_per_cell() {
        assert!(fill_fits(1_000_000, &[10]));
        assert!(!fill_fits(1_000_001, &[10]));
        assert!(fill_fits(500_000, &[10, 10]));
        assert!(!fill_fits(500_001, &[10, 10]));
        assert!(fill_fits(1_000_000, &[63]));
        assert!(!fill_fits(1_000_000, &[64]));
        assert!(fill_fits(0, &[]));
    }
}

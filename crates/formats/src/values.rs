use std::panic::catch_unwind;
use std::path::Path;

use calamine::{CellErrorType, Data, DataRef, Reader, Sheets, open_workbook_auto};

pub const MAX_CELLS: usize = 20_000_000;
// Rows are cut into runs wherever more than MAX_GAP empty cells separate two values,
// so the cells allocated stay within (MAX_GAP + 1) times the populated ones, and a
// global cap bounds the total; scattered cells can never inflate into dense blocks.
const MAX_GAP: u32 = 8;
pub const MAX_ALLOCATED_CELLS: usize = 40_000_000;
// Excel holds 32,767 characters in a cell; this leaves room for any encoding of them.
pub const MAX_CELL_BYTES: usize = 128 * 1024;
pub const MAX_TEXT_BYTES: usize = 512 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ValuesError {
    #[error("the file could not be read: {0}")]
    Unreadable(String),
    #[error("the workbook has more cells or text than the reader allows")]
    TooLarge,
    #[error("the reader stopped on this file; the file may be damaged")]
    Panicked,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub first_row: u32,
    pub first_col: u32,
    pub rows: Vec<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetValues {
    pub name: String,
    pub blocks: Vec<Block>,
}

// Every text keeps a quote prefix, so it stays text ("007", "TRUE", "2024-01-01")
// and nothing from the file is ever evaluated.
fn text(s: &str) -> String {
    format!("'{s}")
}

// An error code the reader does not know comes back as the file's own text, which could be
// a formula; it stays text like any other text from the file.
fn error_input(error: &CellErrorType) -> String {
    match error {
        CellErrorType::Other(raw) => text(raw),
        known => known.to_string(),
    }
}

fn data_input(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::Int(n) => n.to_string(),
        Data::Float(f) => f.to_string(),
        Data::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
        Data::DateTime(dt) => dt.as_f64().to_string(),
        Data::Error(e) => error_input(e),
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => text(s),
    }
}

fn data_ref_input(cell: &DataRef<'_>) -> String {
    match cell {
        DataRef::Empty => String::new(),
        DataRef::Int(n) => n.to_string(),
        DataRef::Float(f) => f.to_string(),
        DataRef::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
        DataRef::DateTime(dt) => dt.as_f64().to_string(),
        DataRef::Error(e) => error_input(e),
        DataRef::SharedString(s) => text(s),
        DataRef::String(s) | DataRef::DateTimeIso(s) | DataRef::DurationIso(s) => text(s),
    }
}

struct Cells {
    cells: Vec<(u32, u32, String)>,
    total: usize,
    bytes: usize,
}

impl Cells {
    fn push(&mut self, row: u32, col: u32, input: String) -> Result<(), ValuesError> {
        if input.is_empty() {
            return Ok(());
        }
        self.total += 1;
        self.bytes += input.len();
        if self.total > MAX_CELLS || input.len() > MAX_CELL_BYTES || self.bytes > MAX_TEXT_BYTES {
            return Err(ValuesError::TooLarge);
        }
        self.cells.push((row, col, input));
        Ok(())
    }
}

fn unreadable(e: impl std::fmt::Display) -> ValuesError {
    ValuesError::Unreadable(e.to_string())
}

fn sheet_cells<RS: std::io::Read + std::io::Seek>(
    workbook: &mut Sheets<RS>,
    name: &str,
    sink: &mut Cells,
) -> Result<(), ValuesError> {
    match workbook {
        Sheets::Xlsx(xlsx) => {
            let mut reader = xlsx.worksheet_cells_reader(name).map_err(unreadable)?;
            while let Some(cell) = reader.next_cell().map_err(unreadable)? {
                let (row, col) = cell.get_position();
                sink.push(row, col, data_ref_input(cell.get_value()))?;
            }
        }
        Sheets::Xlsb(xlsb) => {
            let mut reader = xlsb.worksheet_cells_reader(name).map_err(unreadable)?;
            while let Some(cell) = reader.next_cell().map_err(unreadable)? {
                let (row, col) = cell.get_position();
                sink.push(row, col, data_ref_input(cell.get_value()))?;
            }
        }
        // .xls sheets are capped at 65,536 x 256 by the format, and calamine caps .ods.
        Sheets::Xls(_) | Sheets::Ods(_) => {
            let range = workbook.worksheet_range(name).map_err(unreadable)?;
            let (first_row, first_col) = range.start().unwrap_or((0, 0));
            for (r, row) in (0u32..).zip(range.rows()) {
                for (c, cell) in (0u32..).zip(row) {
                    sink.push(first_row + r, first_col + c, data_input(cell))?;
                }
            }
        }
    }
    Ok(())
}

fn into_blocks(
    mut cells: Vec<(u32, u32, String)>,
    allocated: &mut usize,
    max_allocated: usize,
) -> Result<Vec<Block>, ValuesError> {
    cells.sort_by_key(|(row, col, _)| (*row, *col));
    let mut blocks: Vec<Block> = Vec::new();
    let mut index = 0;
    while index < cells.len() {
        let (row, first_col) = (cells[index].0, cells[index].1);
        let mut end = index + 1;
        while end < cells.len()
            && cells[end].0 == row
            && cells[end].1 - cells[end - 1].1 <= MAX_GAP + 1
        {
            end += 1;
        }
        let width = (cells[end - 1].1 - first_col + 1) as usize;
        *allocated += width;
        if *allocated > max_allocated {
            return Err(ValuesError::TooLarge);
        }
        let mut run = vec![String::new(); width];
        for (_, col, input) in cells[index..end].iter_mut() {
            run[(*col - first_col) as usize] = std::mem::take(input);
        }
        let continues = blocks.last().is_some_and(|block| {
            block.first_col == first_col
                && block.rows.first().map(Vec::len) == Some(width)
                && block.first_row + block.rows.len() as u32 == row
        });
        match blocks.last_mut() {
            Some(block) if continues => block.rows.push(run),
            _ => blocks.push(Block {
                first_row: row,
                first_col,
                rows: vec![run],
            }),
        }
        index = end;
    }
    Ok(blocks)
}

// A panic inside calamine becomes an error. The closure only borrows a path, which is unwind
// safe, and everything calamine builds is dropped with the unwind. Cancel and the time limit
// belong to the process that runs this, which can stop what no check in here could reach.
pub fn read_values(path: &Path) -> Result<Vec<SheetValues>, ValuesError> {
    catch_unwind(|| read_sheets(path)).unwrap_or(Err(ValuesError::Panicked))
}

fn read_sheets(path: &Path) -> Result<Vec<SheetValues>, ValuesError> {
    let mut workbook = open_workbook_auto(path).map_err(unreadable)?;
    let mut sheets = Vec::new();
    let mut allocated = 0usize;
    let mut sink = Cells {
        cells: Vec::new(),
        total: 0,
        bytes: 0,
    };
    for name in workbook.sheet_names() {
        sheet_cells(&mut workbook, &name, &mut sink)?;
        let blocks = into_blocks(
            std::mem::take(&mut sink.cells),
            &mut allocated,
            MAX_ALLOCATED_CELLS,
        )?;
        sheets.push(SheetValues { name, blocks });
    }
    Ok(sheets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_over_the_byte_cap_is_refused() {
        let mut cells = Cells {
            cells: Vec::new(),
            total: 0,
            bytes: 0,
        };
        cells.push(0, 0, "x".repeat(MAX_CELL_BYTES)).unwrap();
        assert!(matches!(
            cells.push(0, 1, "x".repeat(MAX_CELL_BYTES + 1)),
            Err(ValuesError::TooLarge)
        ));
    }

    #[test]
    fn text_past_the_total_byte_cap_is_refused() {
        let mut cells = Cells {
            cells: Vec::new(),
            total: 0,
            bytes: MAX_TEXT_BYTES,
        };
        assert!(matches!(
            cells.push(0, 0, "x".to_string()),
            Err(ValuesError::TooLarge)
        ));
    }

    #[test]
    fn an_unknown_error_code_stays_text() {
        let planted = CellErrorType::Other("=SUM(A1:A9)".to_string());
        assert_eq!(data_input(&Data::Error(planted.clone())), "'=SUM(A1:A9)");
        assert_eq!(data_ref_input(&DataRef::Error(planted)), "'=SUM(A1:A9)");
        assert_eq!(data_input(&Data::Error(CellErrorType::Div0)), "#DIV/0!");
    }

    #[test]
    fn every_text_stays_text() {
        assert_eq!(data_input(&Data::String("=1+1".to_string())), "'=1+1");
        assert_eq!(data_input(&Data::String("007".to_string())), "'007");
        assert_eq!(data_input(&Data::Float(1.5)), "1.5");
        assert_eq!(data_input(&Data::Bool(true)), "TRUE");
        assert_eq!(data_input(&Data::Empty), "");
    }

    #[test]
    fn far_apart_cells_become_separate_small_blocks() {
        let cells = vec![
            (0, 0, "a".to_string()),
            (1_048_575, 16_383, "z".to_string()),
            (0, 1, "b".to_string()),
        ];
        let blocks = into_blocks(cells, &mut 0, MAX_ALLOCATED_CELLS).unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].rows, vec![vec!["a".to_string(), "b".to_string()]]);
        assert_eq!(
            (blocks[1].first_row, blocks[1].first_col),
            (1_048_575, 16_383)
        );
    }

    #[test]
    fn scattered_cells_allocate_only_small_runs() {
        let cells: Vec<_> = (0..50_000u32)
            .map(|i| (i * 2, (i * 997) % 16_384, "x".to_string()))
            .collect();
        let blocks = into_blocks(cells, &mut 0, MAX_ALLOCATED_CELLS).unwrap();
        let allocated: usize = blocks.iter().flat_map(|b| &b.rows).map(Vec::len).sum();
        assert_eq!(allocated, 50_000);
    }

    #[test]
    fn dense_rows_merge_into_one_block() {
        let cells: Vec<_> = (0..100u32)
            .flat_map(|r| (0..5u32).map(move |c| (r, c, format!("{r}-{c}"))))
            .collect();
        let blocks = into_blocks(cells, &mut 0, MAX_ALLOCATED_CELLS).unwrap();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].rows.len(), 100);
    }

    #[test]
    fn allocation_cap_spans_all_sheets() {
        let sheet = || vec![(0, 0, "a".to_string()), (0, 1, "b".to_string())];
        let mut allocated = 0;
        into_blocks(sheet(), &mut allocated, 3).unwrap();
        assert!(matches!(
            into_blocks(sheet(), &mut allocated, 3),
            Err(ValuesError::TooLarge)
        ));
    }
}

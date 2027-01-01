// How far blank cells of one alignment go along a row, for the runs of Center Across Selection
// that start or end off screen.

use ironcalc::base::types::Cell;
use zenkai_types::{CellPos, ColIdx, HAlign, SheetId};

use crate::workbook::{Workbook, col_i32, contents_of, row_i32};

impl Workbook {
    // The last column, from the one of `from` towards `to` on either side of it, up to which
    // every cell of the row is blank and has the alignment `align`, as `contents` and `h_align`
    // tell; `None` when the cell at `from` does not. The row is found once, not for each cell.
    pub fn last_blank_aligned(
        &self,
        sheet: SheetId,
        from: CellPos,
        to: ColIdx,
        align: HAlign,
    ) -> Option<ColIdx> {
        let model = self.model.get_model();
        let worksheet = model.workbook.worksheet(sheet.0).ok()?;
        let (row, start, end) = (row_i32(from.row), col_i32(from.col), col_i32(to));
        let (first, last) = (start.min(end), start.max(end));
        // As the engine does: the style of the row before that of the first entry of the column.
        let own_row = worksheet
            .row_entry(row)
            .filter(|entry| entry.custom_format)
            .map(|entry| self.style_align(entry.s) == align);
        let columns: Vec<(i32, i32, bool)> = match own_row {
            Some(_) => Vec::new(),
            None => worksheet
                .cols
                .iter()
                .filter(|entry| entry.min <= last && entry.max >= first)
                .map(|entry| {
                    let style = entry.style.unwrap_or(0);
                    (entry.min, entry.max, self.style_align(style) == align)
                })
                .collect(),
        };
        let unstyled = self.style_align(0) == align;
        let joins = |column: i32, cell: Option<&Cell>| match (cell, own_row) {
            (Some(cell), _) => {
                !contents_of(cell).is_filled() && self.style_align(cell.get_style()) == align
            }
            (None, Some(is_aligned)) => is_aligned,
            (None, None) => columns
                .iter()
                .find(|(min, max, _)| (*min..=*max).contains(&column))
                .map_or(unstyled, |(_, _, is_aligned)| *is_aligned),
        };
        let cells = worksheet.sheet_data.row_cells_between(row, first, last);
        let reached = match start <= end {
            true => last_joined(cells, first..=last, joins),
            false => last_joined(cells.rev(), (first..=last).rev(), joins),
        };
        reached.map(|column| ColIdx::clamped(i64::from(column) - 1))
    }
}

// `cells` and `columns` go the same way.
fn last_joined<'c>(
    cells: impl Iterator<Item = (i32, &'c Cell)>,
    columns: impl Iterator<Item = i32>,
    joins: impl Fn(i32, Option<&Cell>) -> bool,
) -> Option<i32> {
    let mut cells = cells.peekable();
    columns
        .take_while(|&column| {
            let cell = cells.next_if(|(at, _)| *at == column);
            joins(column, cell.map(|(_, cell)| cell))
        })
        .last()
}

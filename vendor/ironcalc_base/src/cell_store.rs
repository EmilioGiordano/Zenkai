use std::num::NonZeroUsize;
use std::ops::RangeInclusive;
use std::sync::{Mutex, PoisonError};

use bitcode::{Decode, Encode};

use crate::cf_results::list_bytes;
use crate::constants::LAST_ROW;
use crate::types::Cell;

/// Cells of one row: `columns` is strictly increasing and `cells[i]` sits at `columns[i]`.
#[derive(Encode, Decode, Debug, PartialEq, Clone, Default)]
struct Row {
    columns: Vec<i32>,
    cells: Vec<Cell>,
}

impl Row {
    fn from_unsorted(cells: impl IntoIterator<Item = (i32, Cell)>) -> Self {
        let mut pairs: Vec<(i32, Cell)> = cells.into_iter().collect();
        // A stable sort keeps the last duplicate last, which wins as in a map.
        pairs.sort_by_key(|(column, _)| *column);
        let mut row = Row::default();
        for (column, cell) in pairs {
            if row.columns.last() == Some(&column) {
                if let Some(slot) = row.cells.last_mut() {
                    *slot = cell;
                }
            } else {
                row.columns.push(column);
                row.cells.push(cell);
            }
        }
        row.columns.shrink_to_fit();
        row.cells.shrink_to_fit();
        row
    }

    fn position(&self, column: i32) -> Result<usize, usize> {
        // Imports append in column order, so the last column is the common case.
        match self.columns.last() {
            Some(last) if *last < column => Err(self.columns.len()),
            _ => self.columns.binary_search(&column),
        }
    }

    // Whether any cell is left.
    fn move_columns(&mut self, landing: &impl Fn(i32) -> Option<i32>) -> bool {
        if self.columns.iter().all(|c| landing(*c) == Some(*c)) {
            return true;
        }
        if self.columns.iter().any(|c| landing(*c).is_none()) {
            let mut columns = self.columns.iter();
            self.cells
                .retain(|_| columns.next().is_some_and(|c| landing(*c).is_some()));
            self.columns.retain(|c| landing(*c).is_some());
        }
        for column in &mut self.columns {
            if let Some(landed) = landing(*column) {
                *column = landed;
            }
        }
        if !self.columns.is_sorted() {
            let Row { columns, cells } = std::mem::take(self);
            *self = Row::from_unsorted(columns.into_iter().zip(cells));
        }
        !self.columns.is_empty()
    }

    fn insert_empty_run(&mut self, columns: &RangeInclusive<i32>, s: i32) {
        let at = self.columns.partition_point(|c| c < columns.start());
        let cells = columns.clone().map(|_| Cell::EmptyCell { s });
        let count = cells.clone().count();
        self.columns.reserve_exact(count);
        self.cells.reserve_exact(count);
        self.cells.splice(at..at, cells);
        self.columns.splice(at..at, columns.clone());
    }

    fn spare(&self) -> usize {
        self.cells.capacity() - self.cells.len()
    }

    fn give_room_back(&mut self) {
        self.columns.shrink_to_fit();
        self.cells.shrink_to_fit();
    }
}

// A row inserted between others moves the rest of its block, at most 52 KB (4 bytes of number
// and 48 of vectors each), and a full sheet has 1,024 blocks to move past the edit.
// Small in the crate's own tests, so that a few rows cross blocks.
const BLOCK_ROWS: usize = if cfg!(test) { 8 } else { 1024 };

/// Consecutive rows that hold something: `numbers` is strictly increasing, is never empty in
/// a store, and `rows[i]` is row `numbers[i]`.
#[derive(Encode, Decode, Debug, Clone, Default)]
struct Block {
    numbers: Vec<i32>,
    rows: Vec<Row>,
}

impl Block {
    fn position(&self, row: i32) -> Result<usize, usize> {
        let (Some(first), Some(last)) = (self.numbers.first(), self.numbers.last()) else {
            return Err(0);
        };
        if row < *first {
            return Err(0);
        }
        if row > *last {
            return Err(self.numbers.len());
        }
        // The numbers strictly increase, so a row is at most as far from either end as its
        // number is: with no row missing the two bounds meet.
        let end = self.numbers.len() - 1;
        let high = end.min((i64::from(row) - i64::from(*first)) as usize);
        let low = end.saturating_sub((i64::from(*last) - i64::from(row)) as usize);
        self.numbers[low..=high]
            .binary_search(&row)
            .map(|index| low + index)
            .map_err(|index| low + index)
    }

    // Drops the rows left without cells; one that never had any stays.
    fn move_columns(&mut self, landing: &impl Fn(i32) -> Option<i32>) {
        let kept: Vec<bool> = self
            .rows
            .iter_mut()
            .map(|row| row.columns.is_empty() || row.move_columns(landing))
            .collect();
        if kept.contains(&false) {
            let mut keeps = kept.iter();
            self.numbers.retain(|_| keeps.next() == Some(&true));
            let mut keeps = kept.iter();
            self.rows.retain(|_| keeps.next() == Some(&true));
        }
    }
}

const MAX_THREADS: usize = 8;
// 4,096 rows take some 300 us, against tens of microseconds to start a thread.
const BLOCKS_PER_TURN: usize = 4;

// Runs `work` on every block, in no defined order. The threads take turns of a few blocks, so
// one that cannot be started leaves its part to the others and to the calling thread.
fn over_blocks(blocks: &mut [Block], work: impl Fn(&mut Block) + Sync) {
    let threads = std::thread::available_parallelism()
        .map_or(1, NonZeroUsize::get)
        .min(MAX_THREADS)
        .min(blocks.len().div_ceil(BLOCKS_PER_TURN));
    let turns = Mutex::new(blocks.chunks_mut(BLOCKS_PER_TURN));
    let take_turns = || loop {
        let turn = turns.lock().unwrap_or_else(PoisonError::into_inner).next();
        let Some(blocks) = turn else {
            return;
        };
        blocks.iter_mut().for_each(&work);
    };
    std::thread::scope(|scope| {
        for _ in 1..threads {
            if std::thread::Builder::new()
                .spawn_scoped(scope, take_turns)
                .is_err()
            {
                break;
            }
        }
        take_turns();
    });
}

// How many cells of room the rows may keep after an undo takes cells out, at 36 bytes each:
// 38 MB. It is one for each row, so undo and redo of one column in turns, even of a full sheet,
// move no row. Cells removed one by one are counted up to it before the room is looked at, so
// they can leave just under twice that, 76 MB, on top of the slack of rows that grew.
const SPARE_CELLS: usize = LAST_ROW as usize;

/// Cells of a worksheet, addressed by (row, column). It is row first, like the xlsx format.
/// A row can exist with no cells: the importer keeps the rows of the file, and the exporter
/// writes them back.
/// Each row keeps its cells sorted by column in two parallel vectors, so a stored cell costs
/// the size of a `Cell` plus four bytes. The rows are sorted by number in blocks, so inserting
/// or deleting rows renumbers the ones below without moving them.
// The encoding differs from the maps of earlier builds; nothing persists those bytes yet.
#[derive(Encode, Decode, Debug, Clone, Default)]
pub struct CellStore {
    // The first row of each block.
    firsts: Vec<i32>,
    blocks: Vec<Block>,
    row_count: usize,
    // Cells `remove_undone` removed since the room they leave was last looked at.
    #[bitcode(skip)]
    removed: usize,
}

// How the rows are split into blocks depends on the edits they went through.
impl PartialEq for CellStore {
    fn eq(&self, other: &Self) -> bool {
        self.row_count == other.row_count && self.numbered_rows().eq(other.numbered_rows())
    }
}

impl CellStore {
    pub fn new() -> Self {
        Self::default()
    }

    // The block that holds `row` if any does: the last one starting at it or before.
    fn block_of(&self, row: i32) -> Option<usize> {
        self.firsts
            .partition_point(|first| *first <= row)
            .checked_sub(1)
    }

    fn row(&self, row: i32) -> Option<&Row> {
        let block = &self.blocks[self.block_of(row)?];
        block.position(row).ok().map(|index| &block.rows[index])
    }

    fn row_mut(&mut self, row: i32) -> Option<&mut Row> {
        let at = self.block_of(row)?;
        let block = &mut self.blocks[at];
        let index = block.position(row).ok()?;
        Some(&mut block.rows[index])
    }

    fn numbered_rows(&self) -> impl Iterator<Item = (i32, &Row)> + '_ {
        self.blocks
            .iter()
            .flat_map(|block| block.numbers.iter().copied().zip(&block.rows))
    }

    fn row_or_insert(&mut self, row: i32) -> &mut Row {
        let mut at = self.block_of(row).unwrap_or(0);
        if self.blocks.is_empty() {
            self.insert_block(0, row, Block::default());
        }
        let mut index = match self.blocks[at].position(row) {
            Ok(index) => return &mut self.blocks[at].rows[index],
            Err(index) => index,
        };
        if index == BLOCK_ROWS {
            // Rows written in order fill their block and go on in the next one, instead of
            // splitting it and leaving two half full.
            at += 1;
            index = 0;
            let next = self.blocks.get(at);
            if next.is_none_or(|next| next.numbers.len() >= BLOCK_ROWS) {
                self.insert_block(at, row, Block::default());
            }
        } else if index == 0 && self.blocks[at].numbers.len() >= BLOCK_ROWS {
            // The same for rows written from the last one up. Only the first block takes a row
            // before its own.
            self.insert_block(at, row, Block::default());
        } else if self.blocks[at].numbers.len() >= BLOCK_ROWS {
            let middle = self.blocks[at].numbers.len() / 2;
            let tail = Block {
                numbers: self.blocks[at].numbers.split_off(middle),
                rows: self.blocks[at].rows.split_off(middle),
            };
            self.insert_block(at + 1, tail.numbers[0], tail);
            if index > middle {
                at += 1;
                index -= middle;
            }
        }
        self.row_count += 1;
        if index == 0 {
            self.firsts[at] = row;
        }
        let block = &mut self.blocks[at];
        block.numbers.insert(index, row);
        block.rows.insert(index, Row::default());
        &mut block.rows[index]
    }

    fn insert_block(&mut self, at: usize, first: i32, block: Block) {
        self.firsts.insert(at, first);
        self.blocks.insert(at, block);
    }

    // `rows` come in order, each number once.
    fn from_sorted(rows: impl Iterator<Item = (i32, Row)>) -> Self {
        let mut store = CellStore::new();
        for (number, row) in rows {
            *store.row_or_insert(number) = row;
        }
        store
    }

    // Sets `firsts` again and drops the blocks left without rows.
    fn settle_blocks(&mut self) {
        self.blocks.retain(|block| !block.numbers.is_empty());
        self.firsts.clear();
        self.firsts
            .extend(self.blocks.iter().map(|block| block.numbers[0]));
        self.row_count = self.blocks.iter().map(|block| block.numbers.len()).sum();
    }

    pub fn get(&self, row: i32, column: i32) -> Option<&Cell> {
        let row = self.row(row)?;
        row.position(column).ok().map(|index| &row.cells[index])
    }

    pub fn get_mut(&mut self, row: i32, column: i32) -> Option<&mut Cell> {
        let row = self.row_mut(row)?;
        let index = row.position(column).ok()?;
        Some(&mut row.cells[index])
    }

    pub fn insert(&mut self, row: i32, column: i32, cell: Cell) -> Option<Cell> {
        let row = self.row_or_insert(row);
        match row.position(column) {
            Ok(index) => Some(std::mem::replace(&mut row.cells[index], cell)),
            Err(index) => {
                row.columns.insert(index, column);
                row.cells.insert(index, cell);
                None
            }
        }
    }

    /// `insert` for a caller writing `room` cells of the row from this one on. When the row is
    /// full it grows by those or by an eighth, which a caller filling one column after another
    /// needs not to move the row for each: a million rows with the usual slack, up to as much
    /// again, would keep hundreds of megabytes empty.
    pub(crate) fn insert_with_room(
        &mut self,
        row: i32,
        column: i32,
        cell: Cell,
        room: usize,
    ) -> Option<Cell> {
        let row = self.row_or_insert(row);
        match row.position(column) {
            Ok(index) => Some(std::mem::replace(&mut row.cells[index], cell)),
            Err(index) => {
                if row.cells.len() == row.cells.capacity() {
                    let room = room.max(row.cells.len() / 8);
                    row.columns.reserve_exact(room);
                    row.cells.reserve_exact(room);
                }
                row.columns.insert(index, column);
                row.cells.insert(index, cell);
                None
            }
        }
    }

    /// Writes empty cells in `columns` of each row of `runs`, given in order with the style of
    /// its cells. The rows are there already and have no cell in those columns.
    pub(crate) fn insert_empty_runs(&mut self, columns: &RangeInclusive<i32>, runs: &[(i32, i32)]) {
        if runs.is_empty() {
            return;
        }
        over_blocks(&mut self.blocks, |block| {
            let (Some(first), Some(last)) = (block.numbers.first(), block.numbers.last()) else {
                return;
            };
            let from = runs.partition_point(|(row, _)| row < first);
            let to = runs.partition_point(|(row, _)| row <= last);
            for (row, s) in &runs[from..to] {
                if let Ok(index) = block.position(*row) {
                    block.rows[index].insert_empty_run(columns, *s);
                }
            }
        });
    }

    /// Removes the cell. A row left without cells is removed too.
    pub fn remove(&mut self, row: i32, column: i32) -> Option<Cell> {
        let cells = self.row_mut(row)?;
        let index = cells.position(column).ok()?;
        cells.columns.remove(index);
        let removed = cells.cells.remove(index);
        if cells.columns.is_empty() {
            self.remove_row(row);
        }
        Some(removed)
    }

    /// `remove` for the undo of an edit that made the cell. The room of so many of them goes
    /// back; `remove` keeps it, as its undo puts the cells there again.
    pub(crate) fn remove_undone(&mut self, row: i32, column: i32) {
        if self.remove(row, column).is_none() {
            return;
        }
        self.removed += 1;
        if self.removed >= SPARE_CELLS {
            self.removed = 0;
            self.give_room_back();
        }
    }

    /// Gives the room of the rows back once they hold too much. Not for an edit that deletes
    /// cells: its undo would grow each row again, one cell at a time.
    pub(crate) fn give_room_back(&mut self) {
        let mut spare = 0;
        let mut rows = self.blocks.iter().flat_map(|block| &block.rows);
        let is_too_much = rows.any(|row| {
            spare += row.spare();
            spare > SPARE_CELLS
        });
        if is_too_much {
            over_blocks(&mut self.blocks, |block| {
                block.rows.iter_mut().for_each(Row::give_room_back);
            });
        }
    }

    /// Makes room for `count` rows at `at`: that row and the ones below move down, and those
    /// landing past `last_row` are dropped.
    pub(crate) fn open_rows(&mut self, at: i32, count: i32, last_row: i32) {
        self.delete_past(last_row.saturating_sub(count).max(at.saturating_sub(1)));
        self.renumber_from(at, count);
        self.settle_blocks();
    }

    /// Drops the `count` rows from `at` and moves the ones below up.
    pub(crate) fn close_rows(&mut self, at: i32, count: i32) {
        let below = at.saturating_add(count);
        for block in &mut self.blocks {
            let from = block.numbers.partition_point(|row| *row < at);
            let to = block.numbers.partition_point(|row| *row < below);
            block.numbers.drain(from..to);
            block.rows.drain(from..to);
        }
        self.renumber_from(below, -count);
        self.settle_blocks();
    }

    fn delete_past(&mut self, last_row: i32) {
        for block in &mut self.blocks {
            let kept = block.numbers.partition_point(|row| *row <= last_row);
            block.numbers.truncate(kept);
            block.rows.truncate(kept);
        }
    }

    fn renumber_from(&mut self, at: i32, by: i32) {
        for block in &mut self.blocks {
            if block.numbers.last().is_none_or(|last| *last < at) {
                continue;
            }
            let from = block.numbers.partition_point(|row| *row < at);
            for row in &mut block.numbers[from..] {
                *row += by;
            }
        }
    }

    /// Moves each row to where `landing` puts it, or drops it for `None`. No two rows can
    /// land on the same one.
    pub(crate) fn move_rows(&mut self, landing: impl Fn(i32) -> Option<i32>) {
        let mut rows: Vec<(i32, Row)> = std::mem::take(self)
            .blocks
            .into_iter()
            .flat_map(|block| block.numbers.into_iter().zip(block.rows))
            .filter_map(|(number, row)| Some((landing(number)?, row)))
            .collect();
        rows.sort_by_key(|(number, _)| *number);
        *self = CellStore::from_sorted(rows.into_iter());
    }

    /// Moves the cells of each column to where `landing` puts it, or drops them for `None`.
    /// No two columns can land on the same one. A row left without cells is removed.
    pub(crate) fn move_columns(&mut self, landing: impl Fn(i32) -> Option<i32> + Sync) {
        over_blocks(&mut self.blocks, |block| block.move_columns(&landing));
        self.settle_blocks();
    }

    /// Replaces the whole row, keeping it even when `cells` is empty.
    pub fn insert_row(&mut self, row: i32, cells: impl IntoIterator<Item = (i32, Cell)>) {
        *self.row_or_insert(row) = Row::from_unsorted(cells);
    }

    /// Moves every row of `other` in. A row of `other` replaces the row with the same number.
    pub fn append(&mut self, other: CellStore) {
        for (number, row) in other
            .blocks
            .into_iter()
            .flat_map(|block| block.numbers.into_iter().zip(block.rows))
        {
            *self.row_or_insert(number) = row;
        }
    }

    pub fn remove_row(&mut self, row: i32) {
        let Some(at) = self.block_of(row) else {
            return;
        };
        let block = &mut self.blocks[at];
        let Ok(index) = block.position(row) else {
            return;
        };
        block.numbers.remove(index);
        block.rows.remove(index);
        self.row_count -= 1;
        match block.numbers.first() {
            Some(first) => self.firsts[at] = *first,
            None => {
                self.firsts.remove(at);
                self.blocks.remove(at);
            }
        }
    }

    pub fn has_row(&self, row: i32) -> bool {
        self.row(row).is_some()
    }

    /// Number of rows, including rows with no cells.
    pub fn row_count(&self) -> usize {
        self.row_count
    }

    /// What the rows and their cells take, with the room they have to spare. It reads every row.
    pub(crate) fn bytes(&self) -> usize {
        let row_bytes = |row: &Row| {
            list_bytes::<i32>(row.columns.capacity()) + list_bytes::<Cell>(row.cells.capacity())
        };
        let block_bytes = |block: &Block| {
            list_bytes::<i32>(block.numbers.capacity())
                + list_bytes::<Row>(block.rows.capacity())
                + block.rows.iter().map(row_bytes).sum::<usize>()
        };
        list_bytes::<i32>(self.firsts.capacity())
            + list_bytes::<Block>(self.blocks.capacity())
            + self.blocks.iter().map(block_bytes).sum::<usize>()
    }

    /// How many more cells the rows could take without growing. It reads every row.
    pub fn spare_cells(&self) -> usize {
        self.blocks
            .iter()
            .flat_map(|block| &block.rows)
            .map(Row::spare)
            .sum()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Row numbers in order.
    pub fn rows(&self) -> impl Iterator<Item = i32> + '_ {
        self.blocks
            .iter()
            .flat_map(|block| block.numbers.iter().copied())
    }

    pub fn rows_sorted(&self) -> Vec<i32> {
        let mut rows = Vec::with_capacity(self.row_count);
        rows.extend(self.rows());
        rows
    }

    /// Cells of one row by column; empty when the row does not exist.
    pub fn row_cells(&self, row: i32) -> impl Iterator<Item = (i32, &Cell)> + '_ {
        self.row(row)
            .into_iter()
            .flat_map(|cells| cells.columns.iter().copied().zip(cells.cells.iter()))
    }

    /// The cells of one row from column `first` to `last`, by column and from either end. It
    /// reads none of the others.
    pub fn row_cells_between(
        &self,
        row: i32,
        first: i32,
        last: i32,
    ) -> impl DoubleEndedIterator<Item = (i32, &Cell)> + '_ {
        self.row(row).into_iter().flat_map(move |cells| {
            let start = cells.columns.partition_point(|column| *column < first);
            let end = cells.columns.partition_point(|column| *column <= last);
            let between = start..end.max(start);
            cells.columns[between.clone()]
                .iter()
                .copied()
                .zip(&cells.cells[between])
        })
    }

    pub fn row_cells_sorted(&self, row: i32) -> Vec<(i32, &Cell)> {
        self.row_cells(row).collect()
    }

    pub fn row_columns(&self, row: i32) -> impl Iterator<Item = i32> + '_ {
        self.row(row)
            .into_iter()
            .flat_map(|cells| cells.columns.iter().copied())
    }

    pub fn row_columns_sorted(&self, row: i32) -> Vec<i32> {
        self.row_columns(row).collect()
    }

    pub fn row_len(&self, row: i32) -> usize {
        self.row(row).map_or(0, |cells| cells.columns.len())
    }

    /// The first column with a cell from `column` to `last` in the row, and the last one of those
    /// that follow it with no gap, up to `last`.
    pub(crate) fn next_run(&self, row: i32, column: i32, last: i32) -> Option<(i32, i32)> {
        let cells = self.row(row)?;
        let at = cells.columns.partition_point(|existing| *existing < column);
        let first = *cells.columns.get(at).filter(|first| **first <= last)?;
        let run = (first..=last).zip(cells.columns.get(at..)?);
        let end = run.take_while(|(next, existing)| next == *existing).last();
        end.map(|(end, _)| (first, end))
    }

    /// The lowest row, a row with no cells included.
    pub fn first_row(&self) -> Option<i32> {
        self.firsts.first().copied()
    }

    /// The highest row, a row with no cells included.
    pub fn last_row(&self) -> Option<i32> {
        self.blocks.last()?.numbers.last().copied()
    }

    /// The first and last columns with a cell, `None` without cells. It reads every row.
    pub fn column_bounds(&self) -> Option<(i32, i32)> {
        self.blocks
            .iter()
            .flat_map(|block| &block.rows)
            .filter_map(|row| Some((*row.columns.first()?, *row.columns.last()?)))
            .reduce(|(first, last), (low, high)| (first.min(low), last.max(high)))
    }

    /// Every cell as (row, column, cell), by row and column.
    pub fn iter(&self) -> impl Iterator<Item = (i32, i32, &Cell)> + '_ {
        self.numbered_rows().flat_map(|(row, cells)| {
            cells
                .columns
                .iter()
                .zip(cells.cells.iter())
                .map(move |(column, cell)| (row, *column, cell))
        })
    }

    /// The cells between two corners as (row, column, cell), by row and column. It reads no row
    /// outside them but those of the block the first one is in.
    pub(crate) fn iter_between(
        &self,
        first: (i32, i32),
        last: (i32, i32),
    ) -> impl Iterator<Item = (i32, i32, &Cell)> + '_ {
        self.blocks[self.block_of(first.0).unwrap_or(0)..]
            .iter()
            .flat_map(|block| block.numbers.iter().copied().zip(&block.rows))
            .skip_while(move |(row, _)| *row < first.0)
            .take_while(move |(row, _)| *row <= last.0)
            .flat_map(move |(row, cells)| {
                let start = cells.columns.partition_point(|column| *column < first.1);
                cells.columns[start..]
                    .iter()
                    .zip(&cells.cells[start..])
                    .take_while(move |(column, _)| **column <= last.1)
                    .map(move |(column, cell)| (row, *column, cell))
            })
    }

    /// Mutable reference to every cell as (row, column, cell), by row and column.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (i32, i32, &mut Cell)> + '_ {
        self.blocks.iter_mut().flat_map(|block| {
            block
                .numbers
                .iter()
                .zip(&mut block.rows)
                .flat_map(|(row, cells)| {
                    let row = *row;
                    cells
                        .columns
                        .iter()
                        .zip(cells.cells.iter_mut())
                        .map(move |(column, cell)| (row, *column, cell))
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::expressions::types::Area;
    use crate::UserModel;

    #[test]
    fn the_cells_between_two_columns_of_a_row_are_read_from_either_end() {
        let cell = |s| Cell::EmptyCell { s };
        let mut store = CellStore::new();
        for (row, columns) in [(2, vec![1, 4, 5, 9]), (3, vec![5])] {
            store.insert_row(
                row,
                columns.into_iter().map(|column| (column, cell(column))),
            );
        }
        for first in 0..11 {
            for last in 0..11 {
                let between: Vec<_> = store.row_cells_between(2, first, last).collect();
                let in_range = |(column, _): &(i32, &Cell)| (first..=last).contains(column);
                let expected: Vec<_> = store.row_cells(2).filter(in_range).collect();
                assert_eq!(between, expected, "{first}..={last}");
                let mut backward: Vec<_> = store.row_cells_between(2, first, last).rev().collect();
                backward.reverse();
                assert_eq!(backward, expected, "{first}..={last}");
            }
        }
        assert_eq!(store.row_cells_between(4, 1, 9).next(), None);
    }

    #[test]
    fn a_cell_written_with_room_grows_its_row_by_that_room_once() {
        let cell = |s| Cell::EmptyCell { s };
        let mut store = CellStore::new();
        store.insert_row(1, (1..=6).map(|column| (column, cell(column))));
        let room_of = |store: &CellStore, row| {
            let row = store.row(row).unwrap();
            (row.cells.len(), row.cells.capacity())
        };
        assert_eq!(room_of(&store, 1), (6, 6));
        assert_eq!(store.insert_with_room(1, 7, cell(7), 1), None);
        assert_eq!(room_of(&store, 1), (7, 7));
        assert_eq!(store.insert_with_room(1, 7, cell(8), 1), Some(cell(7)));
        assert_eq!(room_of(&store, 1), (7, 7));
        for column in 8..=11 {
            store.insert_with_room(1, column, cell(column), 12 - column as usize);
            assert_eq!(room_of(&store, 1), (column as usize, 11));
        }
        assert_eq!(store.insert_with_room(2, 3, cell(1), 1), None);
        assert_eq!(room_of(&store, 2), (1, 1));
        assert_eq!(store.get(1, 7), Some(&cell(8)));
        assert_eq!(store.get(2, 3), Some(&cell(1)));
    }

    #[test]
    fn a_store_takes_what_its_cells_do_with_the_room_to_spare() {
        let mut store = CellStore::new();
        assert_eq!(store.bytes(), 0);
        store.insert_row(1, (1..=6).map(|column| (column, cell(column))));
        let full = store.bytes();
        // Two blocks for the cells of a row, 36 bytes for each, and the row in its block.
        assert!(full >= 6 * 36 + 32 + 52, "{full}");
        store.insert_with_room(1, 7, cell(7), 10);
        assert_eq!(store.bytes(), full + 10 * 36);
        store.insert_with_room(1, 8, cell(8), 10);
        assert_eq!(store.bytes(), full + 10 * 36);
    }

    // As a fill of many columns does, one column after another.
    #[test]
    fn a_row_written_a_column_at_a_time_grows_a_few_times() {
        let mut store = CellStore::new();
        let (mut growths, mut capacity) = (0, 0);
        for column in 1..=100 {
            store.insert_with_room(1, column, cell(column), 1);
            let cells = &store.row(1).unwrap().cells;
            growths += u32::from(cells.capacity() != capacity);
            capacity = cells.capacity();
            assert!(capacity - cells.len() <= cells.len() / 8, "{capacity}");
        }
        assert!(growths < 40, "{growths}");
    }

    fn cell(s: i32) -> Cell {
        Cell::EmptyCell { s }
    }

    // One cell in the first column of each row and `columns` after it.
    fn store_with_run(rows: i32, columns: i32) -> CellStore {
        let mut store = CellStore::new();
        for row in 1..=rows {
            store.insert_row(row, [(1, cell(row))]);
        }
        let runs: Vec<_> = (1..=rows).map(|row| (row, 7)).collect();
        store.insert_empty_runs(&(2..=columns + 1), &runs);
        assert_eq!(store.spare_cells(), 0);
        store
    }

    const FULL_COLUMN: usize = crate::constants::LAST_ROW as usize;

    #[test]
    fn taking_columns_out_keeps_the_room_of_one_full_column_at_most() {
        let first_only = |column| (column == 1).then_some(1);
        let mut kept = store_with_run(1024, 1024);
        kept.move_columns(first_only);
        kept.give_room_back();
        assert_eq!(kept.spare_cells(), FULL_COLUMN);

        let mut given_back = store_with_run(1024, 1025);
        given_back.move_columns(first_only);
        assert_eq!(given_back.spare_cells(), 1024 * 1025);
        given_back.give_room_back();
        assert_eq!(given_back.spare_cells(), 0);
        assert_eq!(given_back, kept);
        assert!((1..=1024).all(|row| given_back.get(row, 1) == Some(&cell(row))));
    }

    #[test]
    fn a_wide_row_that_lost_few_cells_gives_their_room_back() {
        let mut store = store_with_run(1024, 1104);
        store.insert_row(1, (1..=80).map(|column| (column, cell(column))));
        store.insert_empty_runs(&(81..=90), &[(1, 7)]);
        store.move_columns(|column| (column <= 80).then_some(column));
        store.give_room_back();
        assert_eq!(store.row_len(1), 80);
        assert_eq!(store.spare_cells(), 0);
    }

    #[test]
    fn removing_cells_one_by_one_gives_their_room_back_too() {
        let mut store = store_with_run(1024, 2048);
        let mut gone = 0;
        for row in 1..=1024 {
            for column in (2..=2049).rev() {
                store.remove_undone(row, column);
                gone += 1;
            }
            // It counts again from 0 each time it reaches a full column.
            assert_eq!(store.removed, gone % FULL_COLUMN);
            assert!(store.spare_cells() < 2 * FULL_COLUMN);
        }
        assert_eq!((store.removed, store.spare_cells()), (0, 0));
        assert_eq!(store.iter().count(), 1024);
        assert!((1..=1024).all(|row| store.get(row, 1) == Some(&cell(row))));
    }

    #[test]
    fn a_cell_taken_out_and_put_back_uses_the_same_room() {
        let mut store = store_with_run(3, 9);
        let room = |store: &CellStore| store.row(2).unwrap().cells.as_ptr();
        let before = room(&store);
        for _ in 0..3 {
            store.remove_undone(2, 5);
            assert_eq!(store.spare_cells(), 1);
            store.insert(2, 5, cell(7));
            store.move_columns(|column| (column < 6).then_some(column));
            store.give_room_back();
            store.insert_empty_runs(&(6..=10), &[(1, 7), (2, 7), (3, 7)]);
            assert_eq!(room(&store), before);
        }
    }

    // The cells the undo of the first sheet took out since the last look at the room.
    fn undone(model: &UserModel) -> usize {
        model.get_model().workbook.worksheets[0].sheet_data.removed
    }

    fn area(row: i32, column: i32, height: i32, width: i32) -> Area {
        Area {
            sheet: 0,
            row,
            column,
            width,
            height,
        }
    }

    #[test]
    fn undoing_a_format_over_empty_cells_counts_the_ones_it_takes_out() {
        let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        model.set_user_input(0, 1, 1, "1").unwrap();
        model
            .update_range_style(&area(1, 1, 4, 4), "font.b", "true")
            .unwrap();
        model.undo().unwrap();
        // A1 holds a number and stays.
        assert_eq!(undone(&model), 15);

        model
            .update_range_style(&area(1, 2, LAST_ROW, 1), "font.b", "true")
            .unwrap();
        model.range_clear_formatting(&area(1, 2, 4, 1)).unwrap();
        model.undo().unwrap();
        assert_eq!(undone(&model), 19);
        let cells = &model.get_model().workbook.worksheets[0].sheet_data;
        assert_eq!(cells.iter().count(), 1);
    }

    #[test]
    fn painting_no_format_over_empty_cells_is_not_an_undo() {
        let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        let target = area(1, 2, 1, 1);
        model.update_range_style(&target, "font.b", "true").unwrap();
        model.paint_format(&area(9, 9, 1, 1), &target).unwrap();
        model.undo().unwrap();
        model.redo().unwrap();
        let cells = &model.get_model().workbook.worksheets[0].sheet_data;
        assert_eq!(cells.get(1, 2), None);
        assert_eq!(undone(&model), 0);
    }

    #[test]
    fn insert_get_replace_and_remove() {
        let mut store = CellStore::new();
        assert!(store.is_empty());
        assert_eq!(store.insert(2, 3, cell(1)), None);
        assert_eq!(store.insert(2, 3, cell(2)), Some(cell(1)));
        assert_eq!(store.get(2, 3), Some(&cell(2)));
        assert_eq!(store.get(2, 4), None);
        assert_eq!(store.get(3, 3), None);
        if let Some(found) = store.get_mut(2, 3) {
            *found = cell(5);
        }
        assert_eq!(store.get(2, 3), Some(&cell(5)));
        assert_eq!(store.remove(2, 4), None);
        assert_eq!(store.remove(2, 3), Some(cell(5)));
        assert!(store.is_empty());
    }

    #[test]
    fn iterating_between_two_corners_gives_the_cells_of_a_whole_pass_in_them() {
        let mut store = CellStore::new();
        for row in (3..90).filter(|row| row % 7 != 0) {
            store.insert_row(row, (1..=6).map(|column| (column * 2, cell(row + column))));
        }
        for (first, last) in [
            ((1, 1), (100, 20)),
            ((3, 2), (3, 2)),
            ((14, 3), (41, 9)),
            ((40, 1), (56, 1)),
            ((60, 12), (200, 12)),
            ((95, 1), (99, 9)),
        ] {
            let expected: Vec<_> = store
                .iter()
                .filter(|(row, column, _)| {
                    (first.0..=last.0).contains(row) && (first.1..=last.1).contains(column)
                })
                .collect();
            let between: Vec<_> = store.iter_between(first, last).collect();
            assert_eq!(between, expected, "{first:?} to {last:?}");
        }
        assert_eq!(CellStore::new().iter_between((1, 1), (9, 9)).count(), 0);
    }

    #[test]
    fn removing_the_last_cell_removes_the_row() {
        let mut store = CellStore::new();
        store.insert(1, 1, cell(0));
        store.insert(1, 2, cell(0));
        store.remove(1, 1);
        assert!(store.has_row(1));
        store.remove(1, 2);
        assert!(!store.has_row(1));
        assert_eq!(store.row_count(), 0);
    }

    #[test]
    fn an_inserted_empty_row_is_kept() {
        let mut store = CellStore::new();
        store.insert_row(7, []);
        assert!(store.has_row(7));
        assert_eq!(store.row_count(), 1);
        assert_eq!(store.row_len(7), 0);
        assert_eq!(store.iter().count(), 0);
        store.remove_row(7);
        assert!(!store.has_row(7));
    }

    #[test]
    fn stores_split_into_other_blocks_are_equal() {
        let rows = 1..3 * BLOCK_ROWS as i32;
        let mut down = CellStore::new();
        let mut up = CellStore::new();
        for row in rows.clone() {
            down.insert(row, 1, cell(row));
        }
        for row in rows.rev() {
            up.insert(row, 1, cell(row));
        }
        assert_ne!(down.firsts, up.firsts);
        assert_eq!(down, up);
        up.insert(2, 1, cell(0));
        assert_ne!(down, up);
    }

    #[test]
    fn rows_written_in_order_fill_their_blocks_even_in_a_gap() {
        let size = BLOCK_ROWS as i32;
        let gap = size + 1..9 * size;
        for rows in [gap.clone().collect::<Vec<_>>(), gap.rev().collect()] {
            let mut store = CellStore::new();
            for row in (1..=size).chain(9 * size..10 * size).chain(rows) {
                store.insert(row, 1, cell(row));
            }
            assert_eq!(store.blocks.len(), 10);
            assert!((1..10 * size).all(|row| store.get(row, 1) == Some(&cell(row))));
        }
    }

    #[test]
    fn rows_written_from_the_last_one_up_fill_their_blocks() {
        let last = 10 * BLOCK_ROWS as i32;
        let mut store = CellStore::new();
        for row in (1..=last).rev() {
            store.insert(row, 1, cell(row));
        }
        assert_eq!(store.blocks.len(), 10);
        assert_eq!(store.rows_sorted(), (1..=last).collect::<Vec<_>>());
        assert!((1..=last).all(|row| store.get(row, 1) == Some(&cell(row))));
    }

    #[test]
    fn move_rows_lands_each_row_whole_and_drops_the_deleted_ones() {
        let mut store = CellStore::new();
        for row in 1..=4 {
            store.insert(row, 1, cell(row));
        }
        store.insert_row(5, []);
        store.move_rows(|row| (row != 2).then_some(if row > 2 { row - 1 } else { row }));
        assert_eq!(store.rows_sorted(), vec![1, 2, 3, 4]);
        assert_eq!(store.get(2, 1), Some(&cell(3)));
        assert_eq!(store.get(3, 1), Some(&cell(4)));
        assert_eq!(store.row_len(4), 0);
    }

    #[test]
    fn move_columns_keeps_each_row_sorted_and_drops_the_emptied_ones() {
        let mut store = CellStore::new();
        for column in [1, 3, 5] {
            store.insert(1, column, cell(column));
        }
        store.insert(2, 3, cell(23));
        store.insert_row(3, []);
        store.move_columns(|column| match column {
            1 => Some(7),
            3 => None,
            other => Some(other),
        });
        assert_eq!(store.row_columns_sorted(1), vec![5, 7]);
        assert_eq!(store.get(1, 7), Some(&cell(1)));
        assert_eq!(store.get(1, 5), Some(&cell(5)));
        assert!(!store.has_row(2));
        assert!(store.has_row(3));
    }

    #[test]
    fn moving_the_columns_of_many_blocks_reaches_every_row() {
        let rows = 1..=100 * BLOCK_ROWS as i32;
        let mut store = CellStore::new();
        for row in rows.clone() {
            store.insert(row, 1 + row % 2, cell(row));
            store.insert(row, 4, cell(-row));
        }
        store.move_columns(|column| (column != 4).then_some(column * 3));
        assert_eq!(store.row_count(), rows.clone().count());
        assert!(rows
            .clone()
            .all(|row| store.row_cells_sorted(row) == [(3 * (1 + row % 2), &cell(row))]));
        store.move_columns(|column| (column == 3).then_some(1));
        assert_eq!(
            store.rows_sorted(),
            rows.filter(|row| row % 2 == 0).collect::<Vec<_>>()
        );
    }

    #[test]
    fn empty_runs_reach_the_rows_they_name_in_every_block() {
        let rows = 1..=100 * BLOCK_ROWS as i32;
        let mut store = CellStore::new();
        for row in rows.clone() {
            store.insert(row, 1, cell(row));
            store.insert(row, 9, cell(-row));
        }
        let runs: Vec<_> = rows.clone().step_by(3).map(|row| (row, row + 5)).collect();
        store.insert_empty_runs(&(4..=6), &runs);
        for row in rows {
            let mut expected = vec![(1, cell(row)), (9, cell(-row))];
            if row % 3 == 1 {
                expected.splice(1..1, (4..=6).map(|column| (column, cell(row + 5))));
            }
            let expected: Vec<_> = expected.iter().map(|(at, cell)| (*at, cell)).collect();
            assert_eq!(store.row_cells_sorted(row), expected);
        }
    }

    #[test]
    fn a_row_without_cells_is_the_last_one() {
        let mut store = CellStore::new();
        assert_eq!(store.last_row(), None);
        for column in [2, 5, 9] {
            store.insert(3, column, cell(column));
        }
        store.insert_row(7, []);
        assert_eq!(store.last_row(), Some(7));
    }

    #[test]
    fn next_run_ends_at_a_gap_or_at_the_last_column() {
        let mut store = CellStore::new();
        for column in [2, 3, 4, 7, 9] {
            store.insert(3, column, cell(column));
        }
        assert_eq!(store.next_run(3, 1, 9), Some((2, 4)));
        assert_eq!(store.next_run(3, 3, 9), Some((3, 4)));
        assert_eq!(store.next_run(3, 1, 3), Some((2, 3)));
        assert_eq!(store.next_run(3, 5, 9), Some((7, 7)));
        assert_eq!(store.next_run(3, 5, 6), None);
        assert_eq!(store.next_run(3, 10, 12), None);
        assert_eq!(store.next_run(4, 1, 9), None);
    }

    #[test]
    fn append_moves_the_rows_of_the_other_store() {
        let mut store = CellStore::new();
        store.insert(1, 1, cell(1));
        store.insert(2, 1, cell(2));
        let mut other = CellStore::new();
        other.insert(2, 5, cell(25));
        other.insert(3, 1, cell(3));
        other.insert_row(4, []);
        store.append(other);
        assert_eq!(store.rows_sorted(), vec![1, 2, 3, 4]);
        assert_eq!(store.get(1, 1), Some(&cell(1)));
        assert_eq!(store.get(2, 1), None);
        assert_eq!(store.get(2, 5), Some(&cell(25)));
        assert_eq!(store.get(3, 1), Some(&cell(3)));
        assert_eq!(store.row_len(4), 0);
    }

    #[test]
    fn insert_row_replaces_the_previous_row() {
        let mut store = CellStore::new();
        store.insert(4, 1, cell(1));
        store.insert_row(4, [(2, cell(2)), (3, cell(3))]);
        assert_eq!(store.get(4, 1), None);
        assert_eq!(store.row_columns_sorted(4), vec![2, 3]);
    }

    #[test]
    fn rows_and_cells_come_back_sorted_on_request() {
        let mut store = CellStore::new();
        for (row, column) in [(9, 2), (1, 5), (9, 1), (4, 4), (1, 1)] {
            store.insert(row, column, cell(row * 10 + column));
        }
        assert_eq!(store.rows_sorted(), vec![1, 4, 9]);
        assert_eq!(store.row_columns_sorted(9), vec![1, 2]);
        assert_eq!(
            store.row_cells_sorted(1),
            vec![(1, &cell(11)), (5, &cell(15))]
        );
        assert_eq!(store.row_cells(8).count(), 0);
        assert_eq!(store.row_columns(8).count(), 0);
        assert_eq!(store.row_len(9), 2);
    }

    #[test]
    fn iter_visits_every_cell_once() {
        let mut store = CellStore::new();
        store.insert(1, 1, cell(0));
        store.insert(1, 2, cell(0));
        store.insert(3, 1, cell(0));
        let mut seen: Vec<(i32, i32)> =
            store.iter().map(|(row, column, _)| (row, column)).collect();
        seen.sort_unstable();
        assert_eq!(seen, vec![(1, 1), (1, 2), (3, 1)]);
        assert_eq!(store.rows().count(), 2);
    }

    #[test]
    fn the_encoding_round_trips() {
        let mut store = CellStore::new();
        store.insert(1, 1, cell(3));
        store.insert(1, 9, cell(4));
        store.insert_row(5, []);
        let decoded: CellStore = bitcode::decode(&bitcode::encode(&store)).unwrap();
        assert_eq!(decoded, store);
    }

    #[test]
    fn a_cell_is_32_bytes() {
        assert_eq!(std::mem::size_of::<Cell>(), 32);
    }

    #[test]
    fn boxed_cell_payloads_encode_like_inline_fields() {
        use crate::expressions::token::Error;
        use crate::types::{ArrayKind, FormulaValue, SpillValue};

        // Only encoded, never read: the fields exist to be serialized.
        #[derive(bitcode::Encode)]
        #[allow(dead_code)]
        enum InlineCell {
            EmptyCell {
                s: i32,
            },
            BooleanCell {
                v: bool,
                s: i32,
            },
            NumberCell {
                v: f64,
                s: i32,
            },
            ErrorCell {
                ei: Error,
                s: i32,
            },
            SharedString {
                si: i32,
                s: i32,
            },
            CellFormula {
                f: i32,
                s: i32,
                v: FormulaValue,
            },
            ArrayFormula {
                f: i32,
                s: i32,
                r: (i32, i32),
                kind: ArrayKind,
                v: FormulaValue,
            },
            SpillCell {
                s: i32,
                a: (i32, i32),
                v: SpillValue,
            },
        }

        let array =
            Cell::new_array_formula(3, 4, (2, 5), ArrayKind::Dynamic, FormulaValue::Number(1.5));
        let inline = InlineCell::ArrayFormula {
            f: 3,
            s: 4,
            r: (2, 5),
            kind: ArrayKind::Dynamic,
            v: FormulaValue::Number(1.5),
        };
        assert_eq!(bitcode::encode(&array), bitcode::encode(&inline));
        let spill = Cell::new_spill_cell(7, (1, 2), SpillValue::Number(2.5));
        let inline = InlineCell::SpillCell {
            s: 7,
            a: (1, 2),
            v: SpillValue::Number(2.5),
        };
        assert_eq!(bitcode::encode(&spill), bitcode::encode(&inline));
    }

    type Oracle = HashMap<i32, HashMap<i32, Cell>>;

    const LAST: i32 = 90;

    fn move_oracle(oracle: &mut Oracle, landing: impl Fn(i32) -> Option<i32>) {
        *oracle = std::mem::take(oracle)
            .into_iter()
            .filter_map(|(row, cells)| Some((landing(row)?, cells)))
            .collect();
    }

    fn assert_same(store: &CellStore, oracle: &Oracle) {
        assert_eq!(store.row_count(), oracle.len());
        assert_eq!(store.is_empty(), oracle.is_empty());
        assert_eq!(store.first_row(), oracle.keys().min().copied());
        assert_eq!(store.last_row(), oracle.keys().max().copied());
        let columns = || oracle.values().flat_map(HashMap::keys).copied();
        assert_eq!(store.column_bounds(), columns().min().zip(columns().max()));
        let rows = store.rows_sorted();
        assert!(rows.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(rows.iter().all(|row| oracle.contains_key(row)));
        assert_eq!(store.firsts.len(), store.blocks.len());
        for (first, block) in store.firsts.iter().zip(&store.blocks) {
            assert_eq!(Some(first), block.numbers.first());
            assert_eq!(block.numbers.len(), block.rows.len());
            assert!(block.numbers.len() <= BLOCK_ROWS);
        }
        for (row, cells) in oracle {
            assert!(store.has_row(*row));
            assert_eq!(store.row_len(*row), cells.len());
            for (column, expected) in cells {
                assert_eq!(store.get(*row, *column), Some(expected));
            }
            let columns = store.row_columns_sorted(*row);
            assert!(columns.windows(2).all(|pair| pair[0] < pair[1]));
        }
        assert_eq!(
            store.iter().count(),
            oracle.values().map(HashMap::len).sum::<usize>()
        );
    }

    #[test]
    fn random_operations_agree_with_nested_maps() {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move |bound: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % bound) as i32
        };
        for _ in 0..20 {
            let mut store = CellStore::new();
            let mut oracle = Oracle::new();
            for step in 0..2000 {
                let row = next(60);
                let column = next(12);
                let value = cell(next(1000));
                match next(10) {
                    0..=2 => {
                        let got = store.insert(row, column, value.clone());
                        let expected = oracle.entry(row).or_default().insert(column, value);
                        assert_eq!(got, expected);
                    }
                    3 => {
                        let got = store.remove(row, column);
                        let expected = oracle.get_mut(&row).and_then(|cells| cells.remove(&column));
                        if expected.is_some() && oracle.get(&row).is_some_and(HashMap::is_empty) {
                            oracle.remove(&row);
                        }
                        assert_eq!(got, expected);
                    }
                    4 => {
                        let cells: Vec<(i32, Cell)> =
                            (0..next(5)).map(|_| (next(12), cell(next(1000)))).collect();
                        store.insert_row(row, cells.clone());
                        oracle.insert(row, cells.into_iter().collect());
                    }
                    5 => {
                        store.remove_row(row);
                        oracle.remove(&row);
                    }
                    6 => {
                        let count = next(20) + 1;
                        store.open_rows(row, count, LAST);
                        move_oracle(&mut oracle, |r| {
                            let landed = if r >= row { r + count } else { r };
                            (landed <= LAST).then_some(landed)
                        });
                    }
                    7 => {
                        let count = next(20) + 1;
                        store.close_rows(row, count);
                        move_oracle(&mut oracle, |r| match r {
                            r if r < row => Some(r),
                            r if r >= row + count => Some(r - count),
                            _ => None,
                        });
                    }
                    8 => {
                        // The rows of two spans of the same length trade places.
                        let count = next(10) + 1;
                        let other = row + count + next(20);
                        let landing = |r: i32| {
                            Some(match r {
                                r if (row..row + count).contains(&r) => r - row + other,
                                r if (other..other + count).contains(&r) => r - other + row,
                                r => r,
                            })
                        };
                        store.move_rows(landing);
                        move_oracle(&mut oracle, landing);
                    }
                    _ => {
                        let expected = oracle.get(&row).and_then(|cells| cells.get(&column));
                        assert_eq!(store.get(row, column), expected);
                        if let Some(found) = store.get_mut(row, column) {
                            *found = cell(-1);
                            oracle.entry(row).or_default().insert(column, cell(-1));
                        }
                    }
                }
                if step % 50 == 0 {
                    assert_same(&store, &oracle);
                    let decoded: CellStore = bitcode::decode(&bitcode::encode(&store)).unwrap();
                    assert_eq!(decoded, store);
                }
            }
            assert_same(&store, &oracle);
        }
    }
}

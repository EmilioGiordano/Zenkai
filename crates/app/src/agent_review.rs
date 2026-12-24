use std::collections::{BTreeMap, HashSet};

use zenkai_agent::tools::MAX_GENERATE_BYTES;
use zenkai_engine::{CellEntry, Engine, EngineError, Workbook};
use zenkai_types::{CellPos, CellRef, Range, SheetId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellChange {
    pub cell: CellRef,
    pub old: String,
    pub new: String,
    // What rejecting the change writes back.
    pub before: CellEntry,
    // What the write left, to tell it from what the user changed since.
    pub after: CellEntry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    pub agent: String,
    pub sheet_name: String,
    pub description: String,
    cells: Vec<CellChange>,
}

impl Batch {
    pub fn cells(&self) -> &[CellChange] {
        &self.cells
    }

    fn bytes(&self) -> usize {
        self.cells
            .iter()
            .map(|change| {
                // The entries repeat the old and new inputs, which count once.
                change.old.len()
                    + change.new.len()
                    + change.before.format_bytes()
                    + change.after.format_bytes()
            })
            .sum()
    }
}

// Holds the old and new inputs of several typical writes while bounding long texts; past it
// the oldest writes are kept automatically. A generated table may use at most half of it.
pub const MAX_REVIEW_BYTES: usize = 64 * 1024 * 1024;
const _: () = assert!(MAX_GENERATE_BYTES * 2 <= MAX_REVIEW_BYTES as u64);

fn row_major(change: &CellChange) -> (SheetId, u32, u16) {
    (
        change.cell.sheet,
        change.cell.pos.row.get(),
        change.cell.pos.col.get(),
    )
}

// What the agents changed and the user has not decided on yet, oldest write first. The bar
// works on the oldest batch; a cell written again moves to the newer batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    batches: Vec<Batch>,
    cursor: usize,
    budget: usize,
}

impl Default for Review {
    fn default() -> Review {
        Review::with_budget(MAX_REVIEW_BYTES)
    }
}

impl Review {
    pub fn with_budget(budget: usize) -> Review {
        Review {
            batches: Vec::new(),
            cursor: 0,
            budget,
        }
    }

    pub fn batch_count(&self) -> usize {
        self.batches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.batches.is_empty()
    }

    pub fn current(&self) -> Option<&Batch> {
        self.batches.first()
    }

    pub fn position(&self) -> Option<usize> {
        let batch = self.current()?;
        Some(self.cursor.min(batch.cells.len().saturating_sub(1)) + 1)
    }

    pub fn record(
        &mut self,
        agent: String,
        sheet_name: String,
        description: String,
        mut cells: Vec<CellChange>,
    ) {
        if cells.is_empty() {
            return;
        }
        cells.sort_by_key(row_major);
        let written: HashSet<CellRef> = cells.iter().map(|change| change.cell).collect();
        for batch in &mut self.batches {
            batch.cells.retain(|change| !written.contains(&change.cell));
        }
        self.tidy();
        self.batches.push(Batch {
            agent,
            sheet_name,
            description,
            cells,
        });
        while self.batches.iter().map(Batch::bytes).sum::<usize>() > self.budget {
            self.batches.remove(0);
            self.cursor = 0;
        }
    }

    pub fn find(&self, cell: CellRef) -> Option<(&Batch, &CellChange)> {
        self.batches.iter().find_map(|batch| {
            batch
                .cells
                .iter()
                .find(|change| change.cell == cell)
                .map(|change| (batch, change))
        })
    }

    pub fn marks(&self, sheet: SheetId) -> HashSet<CellPos> {
        self.batches
            .iter()
            .flat_map(|batch| &batch.cells)
            .filter(|change| change.cell.sheet == sheet)
            .map(|change| change.cell.pos)
            .collect()
    }

    // Takes the change of `cell` out, with those of the other cells of the array formula that
    // was there: they can only come back together.
    pub fn forget(&mut self, cell: CellRef) -> Vec<CellChange> {
        let mut removed = Vec::new();
        for batch in &mut self.batches {
            let Some(index) = batch.cells.iter().position(|change| change.cell == cell) else {
                continue;
            };
            match shared_array(&batch.cells[index]) {
                None => removed.push(batch.cells.remove(index)),
                array => {
                    removed = batch
                        .cells
                        .extract_if(.., |change| shared_array(change) == array)
                        .collect();
                }
            }
            break;
        }
        self.tidy();
        removed
    }

    pub fn take_all(&mut self) -> Vec<CellChange> {
        if self.batches.is_empty() {
            return Vec::new();
        }
        self.cursor = 0;
        self.batches.remove(0).cells
    }

    pub fn cursor_cell(&self) -> Option<CellRef> {
        let batch = self.current()?;
        Some(batch.cells[self.cursor.min(batch.cells.len() - 1)].cell)
    }

    pub fn forget_in(&mut self, sheet: SheetId, range: Range) {
        for batch in &mut self.batches {
            batch
                .cells
                .retain(|change| change.cell.sheet != sheet || !range.contains(change.cell.pos));
        }
        self.tidy();
    }

    pub fn follow(&mut self, cell: CellRef) {
        if let Some(index) = self
            .current()
            .and_then(|batch| batch.cells.iter().position(|change| change.cell == cell))
        {
            self.cursor = index;
        }
    }

    pub fn step(&mut self, forward: bool) -> Option<CellRef> {
        let count = self.current()?.cells.len();
        let at = self.cursor.min(count - 1);
        self.cursor = if forward {
            (at + 1) % count
        } else {
            (at + count - 1) % count
        };
        self.cursor_cell()
    }

    // Anything that no longer holds what the agent wrote (a hand edit, an undo, a reject)
    // is out of the review.
    pub fn retain_unchanged(&mut self, workbook: &Workbook) {
        for batch in &mut self.batches {
            batch.cells.retain(|change| still_written(workbook, change));
        }
        self.tidy();
    }

    fn tidy(&mut self) {
        self.batches.retain(|batch| !batch.cells.is_empty());
        let count = self.batches.first().map_or(0, |batch| batch.cells.len());
        self.cursor = self.cursor.min(count.saturating_sub(1));
    }
}

pub struct CellBefore {
    pos: CellPos,
    input: String,
    entry: CellEntry,
}

pub fn cells_in(workbook: &Workbook, sheet: SheetId, block: Range) -> Vec<CellBefore> {
    let entries = workbook.cell_entries(sheet, block.positions());
    block
        .positions()
        .zip(entries)
        .map(|(pos, entry)| CellBefore {
            pos,
            input: workbook.input(sheet, pos),
            entry,
        })
        .collect()
}

pub fn changes_since(
    workbook: &Workbook,
    sheet: SheetId,
    before: Vec<CellBefore>,
) -> Vec<CellChange> {
    let entries = workbook.cell_entries(sheet, before.iter().map(|cell| cell.pos));
    before
        .into_iter()
        .zip(entries)
        .filter_map(|(CellBefore { pos, input, entry }, after)| {
            // A time and its text have the same input.
            (!after.is_unchanged_from(&entry)).then(|| CellChange {
                cell: CellRef { sheet, pos },
                old: input,
                new: workbook.input(sheet, pos),
                before: entry,
                after,
            })
        })
        .collect()
}

pub struct RestoreBlock {
    pub sheet: SheetId,
    pub origin: CellPos,
    pub rows: Vec<Vec<CellEntry>>,
}

impl RestoreBlock {
    fn last_row(&self) -> u32 {
        self.origin.row.get() + self.rows.len() as u32 - 1
    }
}

fn still_written(workbook: &Workbook, change: &CellChange) -> bool {
    let CellRef { sheet, pos } = change.cell;
    workbook.still_holds(sheet, pos, &change.after, &change.before)
}

fn shared_array(change: &CellChange) -> Option<(SheetId, CellPos)> {
    let start = change.before.shared_array(change.cell.pos)?;
    Some((change.cell.sheet, start))
}

// A cell that no longer holds what the agent wrote (changed since by anything the review
// did not see) is left alone, and one the user formatted since keeps that format. The first
// error is given once every block that can be written back is.
pub fn reject_unchanged(
    workbook: &mut Workbook,
    changes: &[CellChange],
) -> Result<(), EngineError> {
    let still_written: Vec<CellChange> = changes
        .iter()
        .filter(|change| still_written(workbook, change))
        .cloned()
        .map(|mut change| {
            let now = workbook.cell_entry(change.cell.sheet, change.cell.pos);
            if !now.has_format_of(&change.after) {
                change.before = change.before.with_format_of(&now);
            }
            change
        })
        .collect();
    let mut outcome = Ok(());
    for block in restore_blocks(&still_written) {
        let restored = workbook.restore_entries(block.sheet, block.origin, &block.rows);
        outcome = outcome.and(restored);
    }
    outcome
}

// The old contents back as few rectangles as possible, so each is one engine paste and one
// undo step. An array formula is a block of its own, written once the cells around it are back.
pub fn restore_blocks(changes: &[CellChange]) -> Vec<RestoreBlock> {
    let mut alone: Vec<&CellChange> = Vec::new();
    let mut arrays: BTreeMap<_, Vec<&CellChange>> = BTreeMap::new();
    for change in changes {
        match shared_array(change) {
            Some((sheet, start)) => arrays
                .entry((sheet, start.row, start.col))
                .or_default()
                .push(change),
            None => alone.push(change),
        }
    }
    let mut blocks = rectangles(alone);
    blocks.extend(arrays.into_values().flat_map(rectangles));
    blocks
}

fn rectangles(mut sorted: Vec<&CellChange>) -> Vec<RestoreBlock> {
    sorted.sort_by_key(|change| row_major(change));
    let mut runs: Vec<RestoreBlock> = Vec::new();
    for change in sorted {
        let pos = change.cell.pos;
        let extends = runs.last_mut().filter(|run| {
            run.sheet == change.cell.sheet
                && run.origin.row == pos.row
                && u32::from(run.origin.col.get()) + run.rows[0].len() as u32
                    == u32::from(pos.col.get())
        });
        match extends {
            Some(run) => run.rows[0].push(change.before.clone()),
            None => runs.push(RestoreBlock {
                sheet: change.cell.sheet,
                origin: pos,
                rows: vec![vec![change.before.clone()]],
            }),
        }
    }
    let mut blocks: Vec<RestoreBlock> = Vec::new();
    for run in runs {
        let below = blocks.iter_mut().rev().find(|block| {
            block.sheet == run.sheet
                && block.origin.col == run.origin.col
                && block.rows[0].len() == run.rows[0].len()
                && block.last_row() + 1 == run.origin.row.get()
        });
        match below {
            Some(block) => block.rows.extend(run.rows),
            None => blocks.push(run),
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use zenkai_agent::tools::{WriteCells, WriteRequest, plan_write};
    use zenkai_engine::YearlessDates;
    use zenkai_types::{ColIdx, Language, RowIdx, WorkbookId};

    use super::*;

    const SHEET: SheetId = SheetId(0);

    fn cell(a1: &str) -> CellRef {
        CellRef {
            sheet: SHEET,
            pos: CellPos::parse_a1(a1).unwrap(),
        }
    }

    fn change(a1: &str, old: &str, new: &str) -> CellChange {
        CellChange {
            cell: cell(a1),
            old: old.into(),
            new: new.into(),
            before: old.into(),
            after: new.into(),
        }
    }

    fn review_of(changes: Vec<CellChange>) -> Review {
        let mut review = Review::default();
        review.record(
            "Claude Code".into(),
            "Sales".into(),
            "Write".into(),
            changes,
        );
        review
    }

    fn three() -> Review {
        review_of(vec![
            change("B3", "a", "1"),
            change("A1", "b", "2"),
            change("B1", "c", "3"),
        ])
    }

    #[test]
    fn a_write_is_recorded_in_row_major_order() {
        let mut review = three();
        review.record("Codex".into(), "Sales".into(), "Write".into(), Vec::new());
        let batch = review.current().unwrap();
        assert_eq!(batch.agent, "Claude Code");
        let order: Vec<_> = batch.cells().iter().map(|c| c.cell).collect();
        assert_eq!(order, vec![cell("A1"), cell("B1"), cell("B3")]);
        assert_eq!(review.position(), Some(1));
    }

    #[test]
    fn keeping_a_cell_clears_its_mark_and_the_last_one_ends_the_review() {
        let mut review = three();
        assert_eq!(review.forget(cell("B1")).len(), 1);
        assert!(review.find(cell("B1")).is_none());
        assert!(!review.marks(SHEET).contains(&cell("B1").pos));
        review.forget(cell("A1"));
        review.forget(cell("B3"));
        assert!(review.is_empty());
    }

    #[test]
    fn rejecting_a_cell_hands_back_its_old_input() {
        let mut review = three();
        let removed = review.forget(cell("A1"));
        assert_eq!(removed, [change("A1", "b", "2")]);
        assert_eq!(review.current().unwrap().cells().len(), 2);
    }

    #[test]
    fn reject_all_returns_every_remaining_cell_and_empties_the_review() {
        let mut review = three();
        review.forget(cell("A1"));
        let rejected = review.take_all();
        assert_eq!(rejected.len(), 2);
        assert!(review.is_empty());
        assert!(review.take_all().is_empty());
    }

    #[test]
    fn keeping_all_empties_the_review() {
        let mut review = three();
        review.take_all();
        assert!(review.is_empty());
        assert!(review.marks(SHEET).is_empty());
    }

    #[test]
    fn a_hand_edit_or_an_undo_takes_the_cell_out() {
        let mut review = three();
        let mut workbook = Workbook::new_empty().unwrap();
        for (a1, input) in [("A1", "2"), ("B1", "typed by hand"), ("B3", "a")] {
            workbook.set_input(SHEET, cell(a1).pos, input).unwrap();
        }
        review.retain_unchanged(&workbook);
        let left: Vec<_> = review
            .current()
            .unwrap()
            .cells()
            .iter()
            .map(|c| c.cell)
            .collect();
        assert_eq!(left, vec![cell("A1")]);
    }

    #[test]
    fn next_and_previous_follow_the_order_and_wrap() {
        let mut review = three();
        assert_eq!(review.step(true), Some(cell("B1")));
        assert_eq!(review.position(), Some(2));
        assert_eq!(review.step(true), Some(cell("B3")));
        assert_eq!(review.step(true), Some(cell("A1")));
        assert_eq!(review.step(false), Some(cell("B3")));
        review.follow(cell("B1"));
        assert_eq!(review.position(), Some(2));
    }

    #[test]
    fn a_cell_written_again_moves_to_the_newer_batch() {
        let mut review = three();
        review.record(
            "Codex".into(),
            "Sales".into(),
            "Write".into(),
            vec![change("A1", "2", "9"), change("C1", "", "x")],
        );
        assert_eq!(review.current().unwrap().cells().len(), 2);
        assert_eq!(review.find(cell("A1")).unwrap().1.new, "9");
        review.take_all();
        assert_eq!(review.current().unwrap().agent, "Codex");
    }

    #[test]
    fn restore_blocks_join_contiguous_cells_into_rectangles() {
        let changes = [
            change("A1", "1", "x"),
            change("B1", "2", "x"),
            change("A2", "3", "x"),
            change("B2", "4", "x"),
            change("D2", "5", "x"),
        ];
        let blocks = restore_blocks(&changes);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].origin, cell("A1").pos);
        let rows = [["1", "2"], ["3", "4"]].map(|row| row.map(CellEntry::from).to_vec());
        assert_eq!(blocks[0].rows, rows);
        assert_eq!(blocks[1].origin, cell("D2").pos);
    }

    #[test]
    fn one_undo_restores_every_cell_of_an_agent_write() {
        let mut workbook = Workbook::new_empty().unwrap();
        let sheet = workbook.sheets().remove(0);
        workbook
            .set_input(sheet.id, cell("A2").pos, "kept by the user")
            .unwrap();
        let rows: Vec<Vec<String>> = (1..=4)
            .map(|row| (1..=3).map(|col| format!("{}", row * 10 + col)).collect())
            .collect();
        let request = WriteRequest::WriteCells(WriteCells {
            workbook: WorkbookId(0),
            sheet: sheet.name.clone(),
            start: "A1".into(),
            rows,
        });
        let plan = plan_write(&request, &workbook.sheets()).unwrap();
        let block = plan.input_block().unwrap();
        let before = cells_in(&workbook, sheet.id, block);
        plan.apply(&mut workbook).unwrap();
        let changes = changes_since(&workbook, sheet.id, before);
        assert_eq!(changes.len(), 12);
        assert_eq!(
            changes.iter().find(|c| c.cell == cell("A2")).unwrap().old,
            "kept by the user"
        );
        workbook.undo().unwrap();
        for change in &changes {
            assert_eq!(workbook.input(sheet.id, change.cell.pos), change.old);
        }
    }

    #[test]
    fn rejecting_all_restores_the_old_inputs_in_one_undo_step() {
        let mut workbook = Workbook::new_empty().unwrap();
        let sheet = workbook.sheets().remove(0);
        let rows = vec![vec!["a".to_string(), "b".to_string()]; 3];
        workbook
            .set_inputs(sheet.id, cell("A1").pos, &rows)
            .unwrap();
        let rows = vec![vec!["x".to_string(), "y".to_string()]; 3];
        let request = WriteRequest::WriteCells(WriteCells {
            workbook: WorkbookId(0),
            sheet: sheet.name.clone(),
            start: "A1".into(),
            rows,
        });
        let plan = plan_write(&request, &workbook.sheets()).unwrap();
        let before = cells_in(&workbook, sheet.id, plan.input_block().unwrap());
        plan.apply(&mut workbook).unwrap();
        let changes = changes_since(&workbook, sheet.id, before);
        let blocks = restore_blocks(&changes);
        assert_eq!(blocks.len(), 1);
        for block in &blocks {
            workbook
                .restore_entries(block.sheet, block.origin, &block.rows)
                .unwrap();
        }
        assert_eq!(workbook.input(sheet.id, cell("B3").pos), "b");
        workbook.undo().unwrap();
        assert_eq!(workbook.input(sheet.id, cell("B3").pos), "y");
    }

    #[test]
    fn rejecting_a_write_gives_back_times_dates_percents_and_currencies() {
        let cells = ["A1", "B1", "C1", "D1", "E1"];
        let typed = ["10:30", "5/3/2026 10:30", "12%", "$7", "10:30"];
        for over in ["10:30", "-10:30", "5/3/2026", "12%", "x", ""] {
            let mut workbook = Workbook::new_empty().unwrap();
            let sheet = workbook.sheets().remove(0);
            let dates = YearlessDates {
                language: Language::Spanish,
                this_year: 2026,
            };
            for (a1, text) in cells.iter().zip(typed) {
                workbook
                    .enter_typed(sheet.id, cell(a1).pos, text, dates)
                    .unwrap();
            }
            let read = |book: &Workbook| cells.map(|a1| book.cell(sheet.id, cell(a1).pos));
            let before = read(&workbook);
            assert_eq!(before[0].number, Some(0.4375));
            let request = WriteRequest::WriteCells(WriteCells {
                workbook: WorkbookId(0),
                sheet: sheet.name.clone(),
                start: "A1".into(),
                rows: vec![vec![over.to_string(); cells.len()]],
            });
            let plan = plan_write(&request, &workbook.sheets()).unwrap();
            let kept = cells_in(&workbook, sheet.id, plan.input_block().unwrap());
            plan.apply(&mut workbook).unwrap();
            let changes = changes_since(&workbook, sheet.id, kept);
            assert!(changes.iter().any(|change| change.cell == cell("A1")));
            reject_unchanged(&mut workbook, &changes).unwrap();
            assert_eq!(read(&workbook), before, "{over}");
            for _reject in restore_blocks(&changes) {
                workbook.undo().unwrap();
            }
            assert_ne!(read(&workbook), before, "{over} written again");
            workbook.undo().unwrap();
            assert_eq!(read(&workbook), before, "{over} undone");
        }
    }

    fn write_over(workbook: &mut Workbook, start: &str, rows: &[&[&str]]) -> Vec<CellChange> {
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(|text| (*text).to_string()).collect())
            .collect();
        let request = WriteRequest::WriteCells(WriteCells {
            workbook: WorkbookId(0),
            sheet: workbook.sheets()[0].name.clone(),
            start: start.into(),
            rows,
        });
        let plan = plan_write(&request, &workbook.sheets()).unwrap();
        let kept = cells_in(workbook, SHEET, plan.input_block().unwrap());
        plan.apply(workbook).unwrap();
        changes_since(workbook, SHEET, kept)
    }

    fn shown(workbook: &Workbook, cells: [&str; 3]) -> [String; 3] {
        cells.map(|a1| workbook.cell(SHEET, cell(a1).pos).text)
    }

    #[test]
    fn rejecting_a_write_over_a_spill_leaves_the_formula_spilling() {
        let writes: [(&str, &[&[&str]]); 3] = [
            ("A2", &[&["x"]]),
            ("A1", &[&["x"], &["y"], &["z"]]),
            ("A1", &[&["x"], &["2"], &["3"]]),
        ];
        for (start, rows) in writes {
            let mut workbook = Workbook::new_empty().unwrap();
            let spill = cell("A1").pos;
            workbook.set_input(SHEET, spill, "=SEQUENCE(3)").unwrap();
            let changes = write_over(&mut workbook, start, rows);
            assert_eq!(changes.len(), rows.len());
            reject_unchanged(&mut workbook, &changes).unwrap();
            assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["1", "2", "3"]);
            workbook
                .set_input(SHEET, spill, "=SEQUENCE(3,1,5)")
                .unwrap();
            assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["5", "6", "7"]);
        }
    }

    // The agent's own formula spilled over the cells: rejecting it first must not forget them.
    #[test]
    fn a_cell_under_a_spill_the_agent_wrote_comes_back_after_its_formula() {
        let mut workbook = Workbook::new_empty().unwrap();
        let rows = ["7", "8", "9"].map(|text| vec![text.to_string()]);
        workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
        let changes = write_over(&mut workbook, "A1", &[&["=SEQUENCE(3)"], &[""], &[""]]);
        assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["1", "2", "3"]);
        for change in changes {
            reject_unchanged(&mut workbook, &[change]).unwrap();
        }
        assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["7", "8", "9"]);
    }

    #[test]
    fn rejecting_leaves_the_cells_where_the_formula_of_the_user_spills_now() {
        let mut workbook = Workbook::new_empty().unwrap();
        let rows = ["7", "8", "9"].map(|text| vec![text.to_string()]);
        workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
        let changes = write_over(&mut workbook, "A1", &[&["=SEQUENCE(3)"], &[""], &[""]]);
        let typed = "=SEQUENCE(3,1,100)";
        workbook.set_input(SHEET, cell("A1").pos, typed).unwrap();
        reject_unchanged(&mut workbook, &changes).unwrap();
        assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["100", "101", "102"]);
    }

    #[test]
    fn a_cell_where_another_formula_of_the_agent_spills_is_no_change() {
        let mut workbook = Workbook::new_empty().unwrap();
        workbook
            .set_input(SHEET, cell("A1").pos, "=SEQUENCE(3)")
            .unwrap();
        let changes = write_over(&mut workbook, "A1", &[&["=SEQUENCE(3,1,5)"], &[""], &[""]]);
        let changed: Vec<CellRef> = changes.iter().map(|change| change.cell).collect();
        assert_eq!(changed, [cell("A1")]);
        reject_unchanged(&mut workbook, &changes).unwrap();
        assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["1", "2", "3"]);
    }

    // An agent wrote over A1:B3, where A2:A3 held `=D2:D3*2` entered with Ctrl+Shift+Enter.
    fn array_written_over() -> (Workbook, Review) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("array.xlsx");
        let mut file = rust_xlsxwriter::Workbook::new();
        let sheet = file.add_worksheet();
        sheet.write_string(0, 0, "title").unwrap();
        sheet.write_array_formula(1, 0, 2, 0, "{=D2:D3*2}").unwrap();
        file.save(&path).unwrap();
        let mut workbook = zenkai_engine::open_xlsx(&path).unwrap().workbook;
        let rows = ["1", "2"].map(|text| vec![text.to_string()]);
        workbook.set_inputs(SHEET, cell("D2").pos, &rows).unwrap();
        assert_eq!(shown(&workbook, ["A1", "A2", "A3"]), ["title", "2", "4"]);
        let changes = write_over(&mut workbook, "A1", &[&["x", "x"][..]; 3]);
        assert_eq!(changes.len(), 6);
        (workbook, review_of(changes))
    }

    fn assert_array_is_back(workbook: &mut Workbook) {
        assert_eq!(shown(workbook, ["A2", "A3", "D2"]), ["2", "4", "1"]);
        assert!(workbook.set_input(SHEET, cell("A3").pos, "9").is_err());
    }

    #[test]
    fn rejecting_all_gives_back_an_array_formula_among_other_cells() {
        let (mut workbook, mut review) = array_written_over();
        reject_unchanged(&mut workbook, &review.take_all()).unwrap();
        assert_array_is_back(&mut workbook);
        assert_eq!(shown(&workbook, ["A1", "B1", "B3"]), ["title", "", ""]);
    }

    #[test]
    fn rejecting_a_cell_of_an_array_formula_gives_back_all_of_it() {
        for a1 in ["A2", "A3"] {
            let (mut workbook, mut review) = array_written_over();
            let changes = review.forget(cell(a1));
            assert_eq!(changes.len(), 2);
            reject_unchanged(&mut workbook, &changes).unwrap();
            assert_array_is_back(&mut workbook);
            assert_eq!(shown(&workbook, ["A1", "B1", "B2"]), ["x", "x", "x"]);
            assert_eq!(review.marks(SHEET).len(), 4);
        }
    }

    #[test]
    fn an_array_formula_with_a_cell_the_user_changed_is_refused_and_the_rest_comes_back() {
        let (mut workbook, mut review) = array_written_over();
        workbook
            .set_input(SHEET, cell("A3").pos, "by hand")
            .unwrap();
        assert!(reject_unchanged(&mut workbook, &review.take_all()).is_err());
        assert_eq!(
            shown(&workbook, ["A1", "A2", "A3"]),
            ["title", "x", "by hand"]
        );
        assert_eq!(shown(&workbook, ["B1", "B2", "B3"]), ["", "", ""]);
    }

    #[test]
    fn undoing_a_write_that_spilled_takes_its_cells_out() {
        for held in ["", "7"] {
            let mut workbook = Workbook::new_empty().unwrap();
            let rows = vec![vec![held.to_string()]; 3];
            workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
            let changes = write_over(&mut workbook, "A1", &[&["=SEQUENCE(3)"], &[""], &[""]]);
            let mut review = review_of(changes);
            review.retain_unchanged(&workbook);
            assert_eq!(review.marks(SHEET).len(), 3);
            workbook.undo().unwrap();
            review.retain_unchanged(&workbook);
            assert!(review.is_empty(), "{held}");
        }
    }

    #[test]
    fn rejecting_a_write_keeps_the_format_the_user_gave_after_it() {
        for (held, over) in [("3", "5"), ("10:30", "11:30"), ("5/3/2026", "x")] {
            for (code, kept) in [("$#,##0.00", true), ("0%", true), ("", false)] {
                let mut workbook = Workbook::new_empty().unwrap();
                let pos = cell("A1").pos;
                let dates = YearlessDates {
                    language: Language::Spanish,
                    this_year: 2026,
                };
                workbook.enter_typed(SHEET, pos, held, dates).unwrap();
                let before = workbook.cell(SHEET, pos);
                let mut review = review_of(write_over(&mut workbook, "A1", &[&[over]]));
                if kept {
                    workbook
                        .set_number_format(SHEET, Range::single(pos), code)
                        .unwrap();
                }
                review.retain_unchanged(&workbook);
                let changes = review.take_all();
                assert_eq!(changes.len(), 1, "{held} {code}");
                reject_unchanged(&mut workbook, &changes).unwrap();
                let restored = workbook.cell(SHEET, pos);
                assert_eq!(restored.number, before.number, "{held} {code}");
                let expected = if kept {
                    code
                } else {
                    before.style.num_fmt.as_str()
                };
                assert_eq!(restored.style.num_fmt, expected, "{held}");
            }
        }
    }

    #[test]
    fn a_cell_written_with_what_it_held_is_no_change() {
        let mut workbook = Workbook::new_empty().unwrap();
        let rows = vec![vec!["a".to_string(), "5".to_string()]];
        workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
        let block = Range::new(cell("A1").pos, cell("B1").pos);
        let before = cells_in(&workbook, SHEET, block);
        workbook.set_inputs(SHEET, cell("A1").pos, &rows).unwrap();
        assert!(changes_since(&workbook, SHEET, before).is_empty());
    }

    #[test]
    fn a_cell_names_the_batch_that_owns_it() {
        let mut review = three();
        review.record(
            "Codex".into(),
            "Sales".into(),
            "Write".into(),
            vec![change("A1", "2", "9")],
        );
        assert_eq!(review.find(cell("A1")).unwrap().0.agent, "Codex");
        assert_eq!(review.find(cell("B1")).unwrap().0.agent, "Claude Code");
    }

    #[test]
    fn reject_leaves_a_cell_that_is_no_longer_what_the_agent_wrote() {
        let mut workbook = Workbook::new_empty().unwrap();
        let sheet = workbook.sheets().remove(0).id;
        let rows = vec![vec!["a".to_string(), "b".to_string()]];
        workbook.set_inputs(sheet, cell("A1").pos, &rows).unwrap();
        let changes = vec![change("A1", "a", "x"), change("B1", "b", "y")];
        let rows = vec![vec!["x".to_string(), "y".to_string()]];
        workbook.set_inputs(sheet, cell("A1").pos, &rows).unwrap();
        workbook
            .set_input(sheet, cell("B1").pos, "by hand")
            .unwrap();
        reject_unchanged(&mut workbook, &changes).unwrap();
        assert_eq!(workbook.input(sheet, cell("A1").pos), "a");
        assert_eq!(workbook.input(sheet, cell("B1").pos), "by hand");
    }

    #[test]
    fn rewriting_a_large_block_moves_it_to_the_newer_batch_in_one_pass() {
        let block = |new: &str| -> Vec<CellChange> {
            (0..200_000u32)
                .map(|n| CellChange {
                    cell: CellRef {
                        sheet: SheetId(0),
                        pos: CellPos::new(
                            RowIdx::new(n / 2).unwrap(),
                            ColIdx::new((n % 2) as u16).unwrap(),
                        ),
                    },
                    old: String::new(),
                    new: new.to_string(),
                    before: CellEntry::default(),
                    after: new.into(),
                })
                .collect()
        };
        let mut review = Review::default();
        review.record("A".into(), "S".into(), "w".into(), block("1"));
        review.record("B".into(), "S".into(), "w".into(), block("2"));
        assert_eq!(review.batch_count(), 1);
        assert_eq!(review.current().unwrap().agent, "B");
        assert_eq!(review.current().unwrap().cells().len(), 200_000);
    }

    #[test]
    fn the_oldest_writes_are_kept_when_the_budget_is_exceeded() {
        let mut review = Review::with_budget(8);
        review.record(
            "A".into(),
            "S".into(),
            "w".into(),
            vec![change("A1", "ab", "cd")],
        );
        review.record(
            "B".into(),
            "S".into(),
            "w".into(),
            vec![change("A2", "ef", "gh")],
        );
        assert_eq!(review.batch_count(), 2);
        review.record(
            "C".into(),
            "S".into(),
            "w".into(),
            vec![change("A3", "i", "j")],
        );
        assert_eq!(review.batch_count(), 2);
        assert_eq!(review.current().unwrap().agent, "B");
        review.record(
            "D".into(),
            "S".into(),
            "w".into(),
            vec![change("A4", "klmno", "pqrst")],
        );
        assert_eq!(review.batch_count(), 0);
    }
}

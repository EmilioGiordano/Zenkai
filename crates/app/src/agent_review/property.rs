// Spec: rejecting what is still in the review leaves its cells as they would be had the agents
// written nothing, whatever moved them since, and writes no other cell. A change leaves the review
// only for one of the reasons in `Model::excuse`.
use std::collections::BTreeSet;

use proptest::prelude::*;
use zenkai_engine::HeaderRow;
use zenkai_types::{ColIdx, RowIdx};

use super::*;

const ROWS: u32 = 14;
const COLS: u16 = 8;
// Past every cell that the edits of a run can push away.
const LAST_ROW: u32 = 63;
const LAST_COL: u16 = 31;

#[derive(Clone, Copy, Debug)]
enum Edit {
    InsertRows(u32, u32),
    DeleteRows(u32, u32),
    InsertColumns(u16),
    DeleteColumns(u16),
    // In two areas, as one step.
    InsertInAreas(u32, u32),
    DeleteInAreas(u32, u32),
    Sort(u32),
    RemoveDuplicates(u32),
    Paste {
        from: (u32, u16),
        to: (u32, u16),
        cut: bool,
    },
    AddSheet,
    DuplicateSheet,
    RenameSheet,
    MoveSheet(u32),
    DeleteSheet,
}

#[derive(Clone, Debug)]
enum Op {
    // By an agent, in one of the two workbooks.
    Write {
        sheet: usize,
        row: u32,
        col: u16,
        rows: Vec<Vec<String>>,
    },
    // By the user, in both.
    Edit(usize, Edit),
    Undo,
    Redo,
    Reject,
    // Several edits may run before the review follows them.
    CatchUp,
    // The user or an agent may do something between the start and the end of a batch.
    BatchStarts,
    BatchEnds,
}

fn corner() -> impl Strategy<Value = (u32, u16)> {
    (0u32..8, 0u16..6)
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        4 => (0u32..9, 1u32..3).prop_map(|(at, count)| Edit::InsertRows(at, count)),
        4 => (0u32..9, 1u32..3).prop_map(|(at, count)| Edit::DeleteRows(at, count)),
        2 => (0u16..5).prop_map(Edit::InsertColumns),
        2 => (0u16..5).prop_map(Edit::DeleteColumns),
        1 => (0u32..5, 1u32..4).prop_map(|(at, gap)| Edit::InsertInAreas(at, at + gap)),
        1 => (0u32..5, 1u32..4).prop_map(|(at, gap)| Edit::DeleteInAreas(at, at + gap)),
        1 => (0u32..6).prop_map(Edit::Sort),
        2 => (0u32..6).prop_map(Edit::RemoveDuplicates),
        3 => (corner(), corner(), any::<bool>())
            .prop_map(|(from, to, cut)| Edit::Paste { from, to, cut }),
        1 => Just(Edit::AddSheet),
        1 => Just(Edit::DuplicateSheet),
        1 => Just(Edit::RenameSheet),
        1 => (0u32..3).prop_map(Edit::MoveSheet),
        1 => Just(Edit::DeleteSheet),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let text = prop_oneof![
        1 => Just("9"),
        2 => Just("x#"),
        1 => Just(""),
        2 => Just("=A1+$B$2&\"x#\""),
        1 => Just("=SUM(A2:B5)"),
    ];
    let cells = prop::collection::vec(text.prop_map(str::to_string), 2);
    let write = (
        any::<usize>(),
        0u32..7,
        0u16..4,
        prop::collection::vec(cells, 1..3),
    );
    prop_oneof![
        4 => write.prop_map(|(sheet, row, col, rows)| Op::Write { sheet, row, col, rows }),
        5 => (any::<usize>(), edit()).prop_map(|(sheet, edit)| Op::Edit(sheet, edit)),
        3 => Just(Op::Undo),
        2 => Just(Op::Redo),
        1 => Just(Op::Reject),
        5 => Just(Op::CatchUp),
        2 => Just(Op::BatchStarts),
        2 => Just(Op::BatchEnds),
    ]
}

fn at(row: u32, col: u16) -> CellPos {
    CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(col).unwrap())
}

fn book() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    let rows: Vec<Vec<String>> = (1..=6)
        .map(|row| {
            vec![
                format!("{row}"),
                format!("=A{row}*2"),
                format!("=SUM(A1:A{row})+$A$3"),
                format!("=Sheet2!A{row}"),
                "=SUM(A:A)".to_string(),
            ]
        })
        .collect();
    book.set_inputs(SheetId(0), at(0, 0), &rows).unwrap();
    let rows: Vec<Vec<String>> = (1..=6)
        .map(|row| vec![format!("{}", row * 10), format!("=Sheet1!A{row}")])
        .collect();
    book.set_inputs(SheetId(1), at(0, 0), &rows).unwrap();
    book
}

type Entries = BTreeMap<(u32, u32, u16), CellEntry>;

fn entries(book: &Workbook) -> Entries {
    let sheets = book.sheets().into_iter();
    sheets
        .flat_map(|sheet| {
            let cells = (0..ROWS).flat_map(|row| (0..COLS).map(move |col| (row, col)));
            cells.map(move |(row, col)| (sheet.id, row, col))
        })
        .map(|(sheet, row, col)| ((sheet.0, row, col), book.cell_entry(sheet, at(row, col))))
        .collect()
}

// The undo steps an operation added to each workbook, and the numbered texts an agent wrote in it.
struct Steps {
    written: usize,
    untouched: usize,
    ids: Vec<u32>,
}

// Each `#` an agent writes is another number, which tells its change wherever the cell goes.
fn id_of(input: &str) -> Option<u32> {
    let digits = &input[input.rfind('x')? + 1..];
    let end = digits.find(|c: char| !c.is_ascii_digit());
    digits[..end.unwrap_or(digits.len())].parse().ok()
}

fn is_formula(text: &str) -> bool {
    text.starts_with('=')
}

// What the formulas of a change, the one written and the one it replaced, read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reads {
    Nothing,
    Cells,
    AnotherSheet,
}

struct Model {
    written: Workbook,
    // The same edits without what the agents wrote.
    untouched: Workbook,
    review: Review,
    done: Vec<Steps>,
    undone: Vec<Steps>,
    names: u32,
    // The changes that must be in the review.
    traced: BTreeMap<u32, Reads>,
    ids: u32,
    batch: Option<FollowUp>,
}

impl Model {
    fn new() -> Model {
        Model {
            written: book(),
            untouched: book(),
            review: Review::default(),
            done: Vec::new(),
            undone: Vec::new(),
            names: 0,
            traced: BTreeMap::new(),
            ids: 0,
            batch: None,
        }
    }

    fn sheet(&self, index: usize) -> SheetId {
        let sheets = self.written.sheets();
        sheets[index % sheets.len()].id
    }

    fn excuse(&mut self, sheet: SheetId, cells: Range) {
        for pos in cells.positions() {
            if let Some(id) = id_of(&self.written.input(sheet, pos)) {
                self.traced.remove(&id);
            }
        }
    }

    // Before an edit: what it deletes, mixes with others or writes over leaves the review, and so
    // may a change with a formula that would not read the same cells, or not for certain.
    fn excuse_for(&mut self, sheet: SheetId, edit: Edit) {
        let rows =
            |first: u32, count: u32| Range::new(at(first, 0), at(first + count - 1, LAST_COL));
        let mut keeps_formulas = true;
        match edit {
            Edit::InsertRows(..) | Edit::InsertColumns(_) | Edit::InsertInAreas(..) => {}
            Edit::AddSheet | Edit::DuplicateSheet | Edit::MoveSheet(_) => {}
            Edit::DeleteRows(first, count) => {
                self.excuse(sheet, rows(first, count));
                keeps_formulas = false;
            }
            Edit::DeleteInAreas(first, second) => {
                self.excuse(sheet, rows(first, 1));
                self.excuse(sheet, rows(second, 1));
                keeps_formulas = false;
            }
            Edit::DeleteColumns(col) => {
                self.excuse(sheet, Range::new(at(0, col), at(LAST_ROW, col)));
                keeps_formulas = false;
            }
            Edit::Sort(first) | Edit::RemoveDuplicates(first) => self.excuse(sheet, sorted(first)),
            Edit::Paste { from, to, cut } => {
                self.excuse(sheet, pasted(to));
                if cut {
                    self.excuse(sheet, pasted(from));
                    keeps_formulas = false;
                }
            }
            Edit::RenameSheet => self.traced.retain(|_, reads| *reads != Reads::AnotherSheet),
            Edit::DeleteSheet => {
                self.excuse(sheet, Range::new(at(0, 0), at(LAST_ROW, LAST_COL)));
                self.traced.retain(|_, reads| *reads != Reads::AnotherSheet);
            }
        }
        if !keeps_formulas {
            self.excuse_formulas();
        }
    }

    fn excuse_formulas(&mut self) {
        self.traced.retain(|_, reads| *reads == Reads::Nothing);
    }

    fn step(&mut self, ids: Vec<u32>, run: impl FnOnce(&mut Model)) {
        let before = (self.written.undo_depth(), self.untouched.undo_depth());
        run(self);
        let steps = Steps {
            written: self.written.undo_depth() - before.0,
            untouched: self.untouched.undo_depth() - before.1,
            ids,
        };
        if steps.written + steps.untouched > 0 {
            self.done.push(steps);
            self.undone.clear();
        }
    }

    fn apply(&mut self, op: &Op) {
        match op {
            Op::Write {
                sheet,
                row,
                col,
                rows,
            } => {
                let sheet = self.sheet(*sheet);
                let first = self.ids + 1;
                let rows = self.numbered(rows);
                let ids = (first..=self.ids).collect();
                self.step(ids, |model| model.write(sheet, at(*row, *col), &rows));
            }
            Op::Edit(sheet, edit) => {
                let sheet = self.sheet(*sheet);
                // Rows an agent wrote in, or that read what one wrote, are put in another order than
                // those of the untouched workbook.
                if let Edit::Sort(first) | Edit::RemoveDuplicates(first) = edit
                    && !self.shows_the_same(sheet, sorted(*first))
                {
                    return;
                }
                self.excuse_for(sheet, *edit);
                self.names += 1;
                let name = format!("Named{}", self.names);
                self.step(Vec::new(), |model| {
                    for book in [&mut model.written, &mut model.untouched] {
                        run(book, sheet, *edit, &name);
                    }
                });
            }
            Op::Undo => {
                if let Some(steps) = self.done.pop() {
                    self.traced.retain(|id, _| !steps.ids.contains(id));
                    self.excuse_formulas();
                    self.replay(&steps, |book| book.undo());
                    self.undone.push(steps);
                }
            }
            Op::Redo => {
                if let Some(steps) = self.undone.pop() {
                    self.excuse_formulas();
                    self.replay(&steps, |book| book.redo());
                    self.done.push(steps);
                }
            }
            Op::Reject => self.reject_and_check(),
            Op::CatchUp => self.catch_up(),
            Op::BatchStarts => self.batch = self.review.follow_up(),
            Op::BatchEnds => self.end_batch(),
        }
    }

    fn numbered(&mut self, rows: &[Vec<String>]) -> Vec<Vec<String>> {
        let mut numbered = rows.to_vec();
        for text in numbered.iter_mut().flatten() {
            if text.contains('#') {
                self.ids += 1;
                *text = text.replace('#', &self.ids.to_string());
            }
        }
        numbered
    }

    fn replay(&mut self, steps: &Steps, step: fn(&mut Workbook) -> Result<(), EngineError>) {
        for _ in 0..steps.written {
            step(&mut self.written).unwrap();
        }
        for _ in 0..steps.untouched {
            step(&mut self.untouched).unwrap();
        }
    }

    fn write(&mut self, sheet: SheetId, origin: CellPos, rows: &[Vec<String>]) {
        let end = CellPos::new(
            origin.row.offset(rows.len() as i64 - 1),
            origin.col.offset(rows[0].len() as i64 - 1),
        );
        let block = Range::new(origin, end);
        // Over what an agent left before, a reject gives that back and not the user's cell.
        if !self.is_untouched(sheet, block) {
            return;
        }
        let before = cells_in(&self.written, sheet, block);
        self.written.set_inputs(sheet, origin, rows).unwrap();
        let changes = changes_since(&self.written, sheet, before);
        for change in &changes {
            let texts = [&change.old, &change.new];
            // A formula that lost its cells before the write may not be followed either.
            if texts.iter().any(|text| text.contains("#REF!")) {
                continue;
            }
            let reads = if texts.iter().any(|text| text.contains('!')) {
                Reads::AnotherSheet
            } else if texts.iter().any(|text| is_formula(text)) {
                Reads::Cells
            } else {
                Reads::Nothing
            };
            if let Some(id) = id_of(&change.new) {
                self.traced.insert(id, reads);
            }
        }
        let written = Written::now(&self.written, sheet, changes);
        self.review
            .record("agent".into(), "sheet".into(), "write".into(), written);
    }

    fn is_untouched(&self, sheet: SheetId, range: Range) -> bool {
        let entry = |book: &Workbook, pos| book.cell_entry(sheet, pos);
        range
            .positions()
            .all(|pos| entry(&self.written, pos) == entry(&self.untouched, pos))
    }

    fn shows_the_same(&self, sheet: SheetId, range: Range) -> bool {
        let shown = |book: &Workbook, pos| book.cell(sheet, pos).text;
        self.is_untouched(sheet, range)
            && range
                .positions()
                .all(|pos| shown(&self.written, pos) == shown(&self.untouched, pos))
    }

    fn end_batch(&mut self) {
        if let Some(started) = self.batch.take() {
            self.review.take_followed(started.catch_up(&self.written));
        }
    }

    fn catch_up(&mut self) {
        self.end_batch();
        self.batch = self.review.follow_up();
        self.end_batch();
        // Reading only the cells written since the last time finds what reading all does.
        let mut read_whole = self.review.clone();
        read_whole.read_every_cell_next();
        if let Some(started) = read_whole.follow_up() {
            read_whole.take_followed(started.catch_up(&self.written));
        }
        for sheet in self.written.sheets() {
            assert_eq!(self.review.marks(sheet.id), read_whole.marks(sheet.id));
        }
    }

    fn assert_none_left_without_a_reason(&self) {
        let mut followed = BTreeSet::new();
        for sheet in self.written.sheets() {
            let marks = self.review.marks(sheet.id).into_iter();
            followed.extend(marks.filter_map(|pos| id_of(&self.written.input(sheet.id, pos))));
        }
        let traced: BTreeSet<u32> = self.traced.keys().copied().collect();
        let missing: Vec<&u32> = traced.difference(&followed).collect();
        assert!(missing.is_empty(), "left the review: {missing:?}");
    }

    fn reject_and_check(&mut self) {
        self.catch_up();
        self.assert_none_left_without_a_reason();
        self.traced.clear();
        let sheets = self.written.sheets();
        let pending: HashSet<(u32, u32, u16)> = sheets
            .iter()
            .flat_map(|sheet| {
                let marks = self.review.marks(sheet.id).into_iter();
                marks.map(move |pos| (sheet.id.0, pos.row.get(), pos.col.get()))
            })
            .collect();
        let mut expected = entries(&self.written);
        for (cell, entry) in entries(&self.untouched) {
            if pending.contains(&cell) {
                expected.insert(cell, entry);
            }
        }
        self.step(Vec::new(), |model| {
            while let Some(batch) = model.review.current().cloned() {
                batch.reject(&mut model.written).unwrap();
                model.catch_up();
            }
        });
        assert_eq!(entries(&self.written), expected, "pending: {pending:?}");
    }
}

fn sorted(first: u32) -> Range {
    Range::new(at(first, 0), at(first + 3, 2))
}

fn pasted((row, col): (u32, u16)) -> Range {
    Range::new(at(row, col), at(row + 1, col + 1))
}

fn paste(
    book: &mut Workbook,
    sheet: SheetId,
    from: Range,
    to: Range,
    cut: bool,
) -> Result<(), EngineError> {
    let copied = book.copy(sheet, from)?;
    book.paste(sheet, to.start, &copied, cut)?;
    book.log_overwritten(sheet, [to]);
    Ok(())
}

fn run(book: &mut Workbook, sheet: SheetId, edit: Edit, name: &str) {
    let row = |at: u32| RowIdx::new(at).unwrap();
    let col = |at: u16| ColIdx::new(at).unwrap();
    let count = book.sheets().len() as u32;
    let done = match edit {
        Edit::InsertRows(first, count) => book.insert_rows(sheet, row(first), count),
        Edit::DeleteRows(first, count) => book.delete_rows(sheet, row(first), count),
        Edit::InsertColumns(first) => book.insert_columns(sheet, col(first), 1),
        Edit::DeleteColumns(first) => book.delete_columns(sheet, col(first), 1),
        Edit::InsertInAreas(first, second) => book.as_one_undo_step(|book| {
            book.insert_rows(sheet, row(second), 1)?;
            book.insert_rows(sheet, row(first), 1)
        }),
        Edit::DeleteInAreas(first, second) => book.as_one_undo_step(|book| {
            book.delete_rows(sheet, row(second), 1)?;
            book.delete_rows(sheet, row(first), 1)
        }),
        Edit::RemoveDuplicates(first) => book
            .remove_duplicate_rows(sheet, sorted(first), HeaderRow::Absent, &[col(0)])
            .map(|_| ()),
        Edit::Paste { from, to, cut } => paste(book, sheet, pasted(from), pasted(to), cut),
        Edit::Sort(first) => book.sort(sheet, sorted(first), col(0), true),
        Edit::AddSheet => book.add_sheet().map(|_| ()),
        Edit::DuplicateSheet => book.duplicate_sheet(sheet),
        Edit::RenameSheet => book.rename_sheet(sheet, name),
        Edit::MoveSheet(to) => book.move_sheet(sheet, to.min(count - 1)),
        Edit::DeleteSheet if count > 1 => book.delete_sheet(sheet),
        Edit::DeleteSheet => Ok(()),
    };
    done.unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

    #[test]
    fn rejecting_moved_changes_equals_never_writing_them(
        ops in prop::collection::vec(op(), 1..25),
    ) {
        let mut model = Model::new();
        for op in &ops {
            model.apply(op);
        }
        model.reject_and_check();
    }
}

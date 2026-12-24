// Spec: rejecting what is still in the review leaves its cells as they would be had the agents
// written nothing, whatever moved them since, and writes no other cell.
use proptest::prelude::*;
use zenkai_types::{ColIdx, RowIdx};

use super::*;

const ROWS: u32 = 14;
const COLS: u16 = 8;

#[derive(Clone, Copy, Debug)]
enum Edit {
    InsertRows(u32, u32),
    DeleteRows(u32, u32),
    InsertColumns(u16),
    DeleteColumns(u16),
    Sort(u32),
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
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        4 => (0u32..9, 1u32..3).prop_map(|(at, count)| Edit::InsertRows(at, count)),
        4 => (0u32..9, 1u32..3).prop_map(|(at, count)| Edit::DeleteRows(at, count)),
        2 => (0u16..5).prop_map(Edit::InsertColumns),
        2 => (0u16..5).prop_map(Edit::DeleteColumns),
        1 => (0u32..6).prop_map(Edit::Sort),
        1 => Just(Edit::AddSheet),
        1 => Just(Edit::DuplicateSheet),
        1 => Just(Edit::RenameSheet),
        1 => (0u32..3).prop_map(Edit::MoveSheet),
        1 => Just(Edit::DeleteSheet),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let text = prop_oneof![
        Just("9"),
        Just("x"),
        Just(""),
        Just("=A1+$B$2"),
        Just("=SUM(A2:B5)"),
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

// The undo steps an operation added to each workbook.
#[derive(Clone, Copy)]
struct Steps {
    written: usize,
    untouched: usize,
}

struct Model {
    written: Workbook,
    // The same edits without what the agents wrote.
    untouched: Workbook,
    review: Review,
    done: Vec<Steps>,
    undone: Vec<Steps>,
    names: u32,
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
        }
    }

    fn sheet(&self, index: usize) -> SheetId {
        let sheets = self.written.sheets();
        sheets[index % sheets.len()].id
    }

    fn step(&mut self, run: impl FnOnce(&mut Model)) {
        let before = (self.written.undo_depth(), self.untouched.undo_depth());
        run(self);
        let steps = Steps {
            written: self.written.undo_depth() - before.0,
            untouched: self.untouched.undo_depth() - before.1,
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
                self.step(|model| model.write(sheet, at(*row, *col), rows));
            }
            Op::Edit(sheet, edit) => {
                let sheet = self.sheet(*sheet);
                // Rows an agent wrote in sort another way than those of the untouched workbook.
                if let Edit::Sort(first) = edit
                    && !self.is_untouched(sheet, sorted(*first))
                {
                    return;
                }
                self.names += 1;
                let name = format!("Named{}", self.names);
                self.step(|model| {
                    for book in [&mut model.written, &mut model.untouched] {
                        run(book, sheet, *edit, &name);
                    }
                });
            }
            Op::Undo => {
                if let Some(steps) = self.done.pop() {
                    self.replay(steps, |book| book.undo());
                    self.undone.push(steps);
                }
            }
            Op::Redo => {
                if let Some(steps) = self.undone.pop() {
                    self.replay(steps, |book| book.redo());
                    self.done.push(steps);
                }
            }
            Op::Reject => self.reject_and_check(),
            Op::CatchUp => self.catch_up(),
        }
    }

    fn replay(&mut self, steps: Steps, step: fn(&mut Workbook) -> Result<(), EngineError>) {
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

    fn catch_up(&mut self) {
        if let Some(started) = self.review.follow_up() {
            self.review.take_followed(started.catch_up(&self.written));
        }
    }

    fn reject_and_check(&mut self) {
        self.catch_up();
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
        self.step(|model| {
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

fn run(book: &mut Workbook, sheet: SheetId, edit: Edit, name: &str) {
    let row = |at: u32| RowIdx::new(at).unwrap();
    let col = |at: u16| ColIdx::new(at).unwrap();
    let count = book.sheets().len() as u32;
    let done = match edit {
        Edit::InsertRows(first, count) => book.insert_rows(sheet, row(first), count),
        Edit::DeleteRows(first, count) => book.delete_rows(sheet, row(first), count),
        Edit::InsertColumns(first) => book.insert_columns(sheet, col(first), 1),
        Edit::DeleteColumns(first) => book.delete_columns(sheet, col(first), 1),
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

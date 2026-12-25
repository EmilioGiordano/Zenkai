// Spec: inserting, deleting or moving rows and columns moves every cell as it is stored: its
// type, number bits, text, style, formula and value. Inserted lines take the format of the line
// before them. Undo brings back the exact sheet and
// redo the exact edited one, and an edit that is refused changes nothing.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};

use ironcalc::base::cf_types::{CfRuleInput, ValueOperator};
use ironcalc::base::types::{Cell, Col, Dxf, FormulaValue, Style, Worksheet};
use ironcalc::base::{Model, UserModel};
use proptest::prelude::*;
use proptest::sample::Index;

const LAST_ROW: i32 = 1_048_576;
const LAST_COLUMN: i32 = 16_384;
const ROWS: i32 = 9;
// Formulas read these columns and sit to their right, so no edit makes a cycle.
const READ_COLUMNS: i32 = 5;
const FORMULA_COLUMNS: std::ops::RangeInclusive<i32> = 6..=7;
const ARRAY_COLUMN: i32 = 8;
const SPILL_COLUMN: i32 = 10;

#[derive(Clone, Copy, Debug)]
struct End {
    line: i32,
    absolute: bool,
}

#[derive(Clone, Copy, Debug)]
struct CellAt {
    row: End,
    column: End,
}

#[derive(Clone, Copy, Debug)]
struct Block {
    rows: (End, End),
    columns: (End, End),
}

#[derive(Clone, Copy, Debug)]
enum Formula {
    Plus(CellAt),
    Text(CellAt),
    Sum(Block),
    Mixed(CellAt, Block),
    SumColumns(End, End),
    Rows(Block),
}

#[derive(Clone, Debug)]
enum Content {
    Number(f64),
    Text(&'static str),
    Boolean(bool),
    Error(&'static str),
    Empty,
    Formula(Formula),
}

#[derive(Clone, Debug)]
struct Placed {
    row: i32,
    column: i32,
    content: Content,
    text_format: bool,
}

#[derive(Clone, Copy, Debug)]
enum Edit {
    InsertRows(i32, i32),
    DeleteRows(i32, i32),
    MoveRows(i32, i32, i32),
    InsertColumns(i32, i32),
    DeleteColumns(i32, i32),
    MoveColumns(i32, i32, i32),
}

// One step of a history. A sheet is picked among those the workbook has by then.
#[derive(Clone, Debug)]
enum Step {
    Lines(Edit, Index),
    AddSheet,
    CopySheet(Index),
    // The formula reads its own sheet, or the first one.
    Type {
        sheet: Index,
        row: i32,
        column: i32,
        formula: Formula,
        own: bool,
    },
    Undo,
}

#[derive(Clone, Debug)]
struct Sheet {
    cells: Vec<Placed>,
    outside: Vec<Formula>,
    text_column: i32,
    text_row: i32,
    array_row: Option<i32>,
    spill_row: Option<i32>,
    // The first row, the last one and the last column.
    rules: Vec<(i32, i32, i32)>,
    merges: Vec<((i32, i32), (i32, i32))>,
    // What the defined names point at. The second one is local to the other sheet.
    names: Vec<Block>,
}

fn end(last: i32) -> impl Strategy<Value = End> {
    (1..=last, any::<bool>()).prop_map(|(line, absolute)| End { line, absolute })
}

fn ends(last: i32) -> impl Strategy<Value = (End, End)> {
    (end(last), end(last)).prop_map(|(a, b)| if a.line <= b.line { (a, b) } else { (b, a) })
}

fn cell_at() -> impl Strategy<Value = CellAt> {
    (end(ROWS), end(READ_COLUMNS)).prop_map(|(row, column)| CellAt { row, column })
}

fn block() -> impl Strategy<Value = Block> {
    (ends(ROWS), ends(READ_COLUMNS)).prop_map(|(rows, columns)| Block { rows, columns })
}

// Lines up to the last one of the sheet, which inserting among them leaves where it was.
fn to_the_last(
    first: std::ops::RangeInclusive<i32>,
    last: i32,
) -> impl Strategy<Value = (End, End)> {
    (first, any::<bool>(), any::<bool>()).prop_map(move |(line, first, end)| {
        (
            End {
                line,
                absolute: first,
            },
            End {
                line: last,
                absolute: end,
            },
        )
    })
}

fn named() -> impl Strategy<Value = Block> {
    prop_oneof![
        3 => block(),
        2 => (to_the_last(2..=ROWS, LAST_ROW), ends(READ_COLUMNS)).prop_map(|(rows, columns)| Block {
            rows,
            columns,
        }),
        2 => (ends(ROWS), to_the_last(2..=READ_COLUMNS, LAST_COLUMN)).prop_map(|(rows, columns)| Block {
            rows,
            columns,
        }),
    ]
    .prop_map(Block::absolute)
}

fn formula() -> impl Strategy<Value = Formula> {
    prop_oneof![
        3 => cell_at().prop_map(Formula::Plus),
        1 => cell_at().prop_map(Formula::Text),
        3 => block().prop_map(Formula::Sum),
        2 => (cell_at(), block()).prop_map(|(cell, block)| Formula::Mixed(cell, block)),
        1 => ends(READ_COLUMNS).prop_map(|(a, b)| Formula::SumColumns(a, b)),
        // No move takes these rows to the first one, where the range would read as `$A:$B`.
        1 => (to_the_last(6..=ROWS, LAST_ROW), ends(READ_COLUMNS))
            .prop_map(|(rows, columns)| Formula::Rows(Block { rows, columns })),
    ]
}

fn literal() -> impl Strategy<Value = Content> {
    prop_oneof![
        // Numbers of 17 significant digits, which 15 digits of text do not hold.
        3 => prop::sample::select(vec![
            0.1 + 0.2,
            1.0 / 3.0,
            123_456_789.123_456_79,
            1e-300 / 3.0,
            f64::MAX,
            -0.0,
        ])
        .prop_map(Content::Number),
        2 => (-50i32..50).prop_map(|n| Content::Number(f64::from(n))),
        4 => prop::sample::select(vec![
            "00123", "'x", "", " 7 ", "=1+1", "+A1", "1/2/2026", "12", "TRUE", "#N/A", "5%", "$5",
            "abc", "a\nb",
        ])
        .prop_map(Content::Text),
        1 => any::<bool>().prop_map(Content::Boolean),
        1 => prop::sample::select(vec!["#N/A", "#DIV/0!", "#REF!"]).prop_map(Content::Error),
        1 => Just(Content::Empty),
    ]
}

fn placed() -> impl Strategy<Value = Placed> {
    prop_oneof![
        2 => (1..=ROWS, 1..=READ_COLUMNS, literal(), any::<bool>()),
        1 => (1..=ROWS, FORMULA_COLUMNS, formula().prop_map(Content::Formula), any::<bool>()),
    ]
    .prop_map(|(row, column, content, text_format)| Placed {
        row,
        column,
        content,
        text_format,
    })
}

fn one_per_place(cells: Vec<Placed>) -> Vec<Placed> {
    let places: BTreeMap<(i32, i32), Placed> = cells
        .into_iter()
        .map(|placed| ((placed.row, placed.column), placed))
        .collect();
    places.into_values().collect()
}

// The rows and the columns of a merged range of two cells or more.
fn merge() -> impl Strategy<Value = ((i32, i32), (i32, i32))> {
    prop_oneof![
        3 => small_merge(),
        1 => (1..=ROWS, 1..=READ_COLUMNS).prop_map(|(row, column)| ((row, LAST_ROW), (column, column))),
        1 => (1..=ROWS, 1..=READ_COLUMNS).prop_map(|(row, column)| ((row, row), (column, LAST_COLUMN))),
    ]
}

fn small_merge() -> impl Strategy<Value = ((i32, i32), (i32, i32))> {
    (1..=ROWS, 0..3i32, 1..=READ_COLUMNS, 0..3i32)
        .prop_filter("a merge has two cells", |(_, rows, _, columns)| {
            rows + columns > 0
        })
        .prop_map(|(row, rows, column, columns)| ((row, row + rows), (column, column + columns)))
}

fn rule() -> impl Strategy<Value = (i32, i32, i32)> {
    prop_oneof![
        3 => (1..=ROWS, 0..4i32).prop_map(|(row, height)| (row, row + height, 2)),
        1 => (1..=ROWS).prop_map(|row| (row, LAST_ROW, 2)),
        1 => (1..=ROWS, 0..4i32).prop_map(|(row, height)| (row, row + height, LAST_COLUMN)),
    ]
}

fn sheet() -> impl Strategy<Value = Sheet> {
    (
        prop::collection::vec(placed(), 4..30).prop_map(one_per_place),
        prop::collection::vec(formula(), 0..3),
        1..=12i32,
        1..=ROWS,
        prop::option::of(1..ROWS),
        prop::option::weighted(0.3, 1..ROWS),
        prop::collection::vec(rule(), 0..3),
        prop::collection::vec(merge(), 0..3),
        prop::collection::vec(named(), 0..3),
    )
        .prop_map(
            |(
                cells,
                outside,
                text_column,
                text_row,
                array_row,
                spill_row,
                rules,
                merges,
                names,
            )| Sheet {
                cells,
                outside,
                text_column,
                text_row,
                array_row,
                spill_row,
                rules,
                merges,
                names,
            },
        )
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        (1..=ROWS, 1..=3i32).prop_map(|(at, count)| Edit::InsertRows(at, count)),
        (1..=ROWS, 1..=3i32).prop_map(|(at, count)| Edit::DeleteRows(at, count)),
        (1..=ROWS, 1..=2i32, -4..=4i32).prop_map(|(at, count, by)| Edit::MoveRows(at, count, by)),
        (1..=11i32, 1..=3i32).prop_map(|(at, count)| Edit::InsertColumns(at, count)),
        (1..=11i32, 1..=3i32).prop_map(|(at, count)| Edit::DeleteColumns(at, count)),
        (1..=10i32, 1..=2i32, -4..=4i32)
            .prop_map(|(at, count, by)| Edit::MoveColumns(at, count, by)),
    ]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (edit(), any::<Index>()).prop_map(|(edit, sheet)| Step::Lines(edit, sheet)),
        1 => Just(Step::AddSheet),
        1 => any::<Index>().prop_map(Step::CopySheet),
        4 => (any::<Index>(), 1..=ROWS, FORMULA_COLUMNS, formula(), any::<bool>()).prop_map(
            |(sheet, row, column, formula, own)| Step::Type {
                sheet,
                row,
                column,
                formula,
                own,
            }
        ),
        2 => Just(Step::Undo),
    ]
}

impl Step {
    fn apply(&self, model: &mut UserModel) -> Result<(), String> {
        let sheets = model.get_model().workbook.worksheets.len();
        let pick = |sheet: &Index| u32::try_from(sheet.index(sheets)).unwrap();
        match self {
            Step::Lines(edit, sheet) => edit.apply_on(model, pick(sheet)),
            Step::AddSheet => model.new_sheet(),
            Step::CopySheet(sheet) => model.duplicate_sheet(pick(sheet)),
            Step::Type {
                sheet,
                row,
                column,
                formula,
                own,
            } => {
                let read = if *own { "" } else { "Sheet1!" };
                model.set_user_input(pick(sheet), *row, *column, &formula.text(read, None))
            }
            Step::Undo => model.undo(),
        }
    }
}

fn moved(line: i32, first: i32, count: i32, by: i32) -> i32 {
    if (first..first + count).contains(&line) {
        line + by
    } else if by > 0 && (first + count..first + count + by).contains(&line) {
        line - count
    } else if by < 0 && (first + by..first).contains(&line) {
        line + count
    } else {
        line
    }
}

impl Edit {
    fn on_rows(self) -> bool {
        matches!(
            self,
            Edit::InsertRows(..) | Edit::DeleteRows(..) | Edit::MoveRows(..)
        )
    }

    fn apply(self, model: &mut UserModel) -> Result<(), String> {
        self.apply_on(model, 0)
    }

    fn apply_on(self, model: &mut UserModel, sheet: u32) -> Result<(), String> {
        match self {
            Edit::InsertRows(at, count) => model.insert_rows(sheet, at, count),
            Edit::DeleteRows(at, count) => model.delete_rows(sheet, at, count),
            Edit::MoveRows(at, count, by) => model.move_rows_action(sheet, at, count, by),
            Edit::InsertColumns(at, count) => model.insert_columns(sheet, at, count),
            Edit::DeleteColumns(at, count) => model.delete_columns(sheet, at, count),
            Edit::MoveColumns(at, count, by) => model.move_columns_action(sheet, at, count, by),
        }
    }

    // The cell an inserted one takes its format from.
    fn origin_of_format(self, row: i32, column: i32) -> Option<(i32, i32)> {
        let inserted = |line: i32, at: i32, count: i32| at > 1 && (at..at + count).contains(&line);
        match self {
            Edit::InsertRows(at, count) => inserted(row, at, count).then_some((at - 1, column)),
            Edit::InsertColumns(at, count) => inserted(column, at, count).then_some((row, at - 1)),
            _ => None,
        }
    }

    // Where a line of the edited axis lands.
    fn line(self, line: i32) -> Option<i32> {
        match self {
            Edit::InsertRows(at, count) | Edit::InsertColumns(at, count) => {
                Some(if line >= at { line + count } else { line })
            }
            Edit::DeleteRows(at, count) | Edit::DeleteColumns(at, count) => {
                if line < at {
                    Some(line)
                } else {
                    (line >= at + count).then_some(line - count)
                }
            }
            Edit::MoveRows(at, count, by) | Edit::MoveColumns(at, count, by) => {
                Some(moved(line, at, count, by))
            }
        }
    }

    fn position(self, row: i32, column: i32) -> Option<(i32, i32)> {
        if self.on_rows() {
            Some((self.line(row)?, column))
        } else {
            Some((row, self.line(column)?))
        }
    }

    // Where the first and the last line of a range land. One that loses an edge shrinks, as
    // in Excel, and it is lost with its last line. Nothing goes past the end of the sheet.
    fn lines(self, (first, last): (i32, i32)) -> Option<(i32, i32)> {
        let limit = if self.on_rows() {
            LAST_ROW
        } else {
            LAST_COLUMN
        };
        if (first, last) == (1, limit) {
            return Some((first, last));
        }
        match self {
            Edit::DeleteRows(..) | Edit::DeleteColumns(..) => {
                let mut left = (first..=last).filter_map(|line| self.line(line));
                let low = left.next()?;
                Some((low, left.next_back().unwrap_or(low)))
            }
            _ => {
                let low = self.line(first)?;
                (low <= limit).then_some((low, self.line(last)?.min(limit)))
            }
        }
    }

    fn span(self, (first, last): (End, End)) -> Option<(End, End)> {
        let (low, high) = self.lines((first.line, last.line))?;
        let first = End { line: low, ..first };
        let last = End { line: high, ..last };
        Some(if low <= high {
            (first, last)
        } else {
            (last, first)
        })
    }
}

fn column_text(end: End) -> String {
    let mut letters = String::new();
    let mut left = end.line;
    while left > 0 {
        let letter = u8::try_from((left - 1) % 26).unwrap();
        letters.insert(0, char::from(b'A' + letter));
        left = (left - 1) / 26;
    }
    format!("{}{letters}", if end.absolute { "$" } else { "" })
}

fn row_text(end: End) -> String {
    format!("{}{}", if end.absolute { "$" } else { "" }, end.line)
}

const LOST: &str = "#REF!";

impl CellAt {
    fn text(self, sheet: &str, edit: Option<Edit>) -> String {
        let (mut row, mut column) = (self.row, self.column);
        if let Some(edit) = edit {
            let end = if edit.on_rows() {
                &mut row
            } else {
                &mut column
            };
            match edit.line(end.line) {
                Some(line) => end.line = line,
                None => return LOST.to_string(),
            }
        }
        format!("{sheet}{}{}", column_text(column), row_text(row))
    }
}

impl Block {
    fn absolute(self) -> Block {
        let absolute = |(first, last): (End, End)| {
            let end = |end: End| End {
                absolute: true,
                ..end
            };
            (end(first), end(last))
        };
        Block {
            rows: absolute(self.rows),
            columns: absolute(self.columns),
        }
    }

    fn text(self, sheet: &str, edit: Option<Edit>) -> String {
        let (mut rows, mut columns) = (self.rows, self.columns);
        if let Some(edit) = edit {
            let ends = if edit.on_rows() {
                &mut rows
            } else {
                &mut columns
            };
            match edit.span(*ends) {
                Some(span) => *ends = span,
                None => return LOST.to_string(),
            }
        }
        format!(
            "{sheet}{}{}:{}{}",
            column_text(columns.0),
            row_text(rows.0),
            column_text(columns.1),
            row_text(rows.1)
        )
    }
}

impl Formula {
    fn text(self, sheet: &str, edit: Option<Edit>) -> String {
        match self {
            Formula::Plus(cell) => format!("={}+1", cell.text(sheet, edit)),
            Formula::Text(cell) => format!("={}&\"=A1\"", cell.text(sheet, edit)),
            Formula::Sum(block) => format!("=SUM({})", block.text(sheet, edit)),
            Formula::Mixed(cell, block) => format!(
                "=IF({}>3,SUM({}),0.1)",
                cell.text(sheet, edit),
                block.text(sheet, edit)
            ),
            Formula::SumColumns(first, last) => {
                let columns = match edit {
                    Some(edit) if !edit.on_rows() => edit.span((first, last)),
                    _ => Some((first, last)),
                };
                match columns {
                    Some((first, last)) => {
                        format!("=SUM({sheet}{}:{})", column_text(first), column_text(last))
                    }
                    None => format!("=SUM({LOST})"),
                }
            }
            Formula::Rows(block) => format!("=ROWS({})", block.text(sheet, edit)),
        }
    }
}

fn merge_text(rows: (i32, i32), columns: (i32, i32)) -> String {
    let cell = |row: i32, column: i32| {
        let line = |line| End {
            line,
            absolute: false,
        };
        format!("{}{}", column_text(line(column)), row_text(line(row)))
    };
    format!("{}:{}", cell(rows.0, columns.0), cell(rows.1, columns.1))
}

fn merge_after(
    edit: Edit,
    (rows, columns): ((i32, i32), (i32, i32)),
) -> Option<((i32, i32), (i32, i32))> {
    let (rows, columns) = if edit.on_rows() {
        (edit.lines(rows)?, columns)
    } else {
        (rows, edit.lines(columns)?)
    };
    (rows.0 < rows.1 || columns.0 < columns.1).then_some((rows, columns))
}

fn text_style() -> Style {
    Style {
        num_fmt: "@".to_string(),
        ..Style::default()
    }
}

fn built(sheet: &Sheet) -> UserModel<'static> {
    let mut model = Model::new_empty("lines", "en", "UTC", "en").unwrap();
    model.add_sheet("Other").unwrap();
    for placed in &sheet.cells {
        let (row, column) = (placed.row, placed.column);
        match &placed.content {
            Content::Number(number) => model
                .update_cell_with_number(0, row, column, *number)
                .unwrap(),
            Content::Text(text) => model.update_cell_with_text(0, row, column, text).unwrap(),
            Content::Boolean(value) => model.update_cell_with_bool(0, row, column, *value).unwrap(),
            Content::Error(error) => model
                .set_user_input(0, row, column, (*error).to_string())
                .unwrap(),
            Content::Formula(formula) => model
                .set_user_input(0, row, column, formula.text("", None))
                .unwrap(),
            Content::Empty => {
                let data = &mut model.workbook.worksheets[0].sheet_data;
                data.insert(row, column, Cell::EmptyCell { s: 0 });
            }
        }
        if placed.text_format {
            model.set_cell_style(0, row, column, &text_style()).unwrap();
        }
    }
    if let Some(row) = sheet.array_row {
        model
            .set_user_array_formula(0, row, ARRAY_COLUMN, 1, 2, "=A1:A2&\"x\"")
            .unwrap();
    }
    if let Some(row) = sheet.spill_row {
        model
            .set_user_input(0, row, SPILL_COLUMN, "=SEQUENCE(2)".to_string())
            .unwrap();
    }
    for (index, formula) in sheet.outside.iter().enumerate() {
        let row = i32::try_from(index).unwrap() + 1;
        model
            .set_user_input(1, row, 1, formula.text("Sheet1!", None))
            .unwrap();
    }
    for (index, block) in (1..).zip(&sheet.names) {
        let name = format!("name{index}");
        let scope = (index == 2).then_some(1);
        let target = block.text("Sheet1!", None);
        model.new_defined_name(&name, scope, &target).unwrap();
        let reaches_the_end = block.rows.1.line == LAST_ROW || block.columns.1.line == LAST_COLUMN;
        let formula = if reaches_the_end {
            format!("=ROWS({name})+COLUMNS({name})")
        } else {
            format!("=SUM({name})")
        };
        model.set_user_input(1, index, 2, formula).unwrap();
    }
    // Typing under a Text column or row stores text, so moved cells must not be typed again.
    model.workbook.worksheets[0].cols = vec![Col {
        min: 4,
        max: LAST_COLUMN,
        width: 20.0,
        custom_width: true,
        hidden: false,
        style: None,
    }];
    model
        .set_column_style(0, sheet.text_column, &text_style())
        .unwrap();
    model
        .set_row_style(0, sheet.text_row, &text_style())
        .unwrap();
    model.set_column_width(0, 3, 131.7).unwrap();
    model.set_row_height(0, 4, 33.3).unwrap();
    model.workbook.worksheets[0].merge_cells = sheet
        .merges
        .iter()
        .map(|(rows, columns)| merge_text(*rows, *columns))
        .collect();
    let mut user = UserModel::from_model(model);
    for (row, last, last_column) in &sheet.rules {
        let last_column = column_text(End {
            line: *last_column,
            absolute: false,
        });
        user.add_conditional_formatting(
            0,
            &format!("A{row}:{last_column}{last}"),
            CfRuleInput::CellIs {
                operator: ValueOperator::GreaterThan,
                formula: format!("=$C{row}"),
                formula2: None,
                format: Dxf::default(),
                stop_if_true: false,
            },
        )
        .unwrap();
    }
    user.evaluate();
    user
}

fn value(value: &FormulaValue) -> String {
    match value {
        FormulaValue::Number(number) => format!("number {:x}", number.to_bits()),
        // The message of an error names the cell it came from.
        FormulaValue::Error(error) => format!("error {}", error.ei),
        other => format!("{other:?}"),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Stored {
    kind: String,
    formula: Option<String>,
    value: String,
    style: i32,
}

fn stored(model: &Model, sheet: u32, row: i32, column: i32, cell: &Cell) -> Stored {
    let (kind, shown) = match cell {
        Cell::NumberCell { v, .. } => ("number".to_string(), format!("{:x}", v.to_bits())),
        Cell::SharedString { si, .. } => (
            "text".to_string(),
            model.workbook.shared_strings[usize::try_from(*si).unwrap()].clone(),
        ),
        Cell::BooleanCell { v, .. } => ("boolean".to_string(), v.to_string()),
        Cell::ErrorCell { ei, .. } => ("error".to_string(), ei.to_string()),
        Cell::EmptyCell { .. } => ("empty".to_string(), String::new()),
        Cell::CellFormula { v, .. } => ("formula".to_string(), value(v)),
        Cell::ArrayFormula(array) => (
            format!("array {:?} {:?}", array.kind, array.r),
            value(&array.v),
        ),
        Cell::SpillCell(spill) => (
            format!("spill of {}, {}", row - spill.a.0, column - spill.a.1),
            format!("{:?}", spill.v),
        ),
    };
    Stored {
        kind,
        formula: model.get_cell_formula(sheet, row, column).unwrap(),
        value: shown,
        style: cell.get_style(),
    }
}

type Cells = BTreeMap<(u32, i32, i32), Stored>;

fn cells(model: &UserModel) -> Cells {
    let model = model.get_model();
    let mut cells = Cells::new();
    for (sheet, worksheet) in (0u32..).zip(&model.workbook.worksheets) {
        for (row, column, cell) in worksheet.sheet_data.iter() {
            cells.insert(
                (sheet, row, column),
                stored(model, sheet, row, column, cell),
            );
        }
    }
    cells
}

// Everything an edit can touch, with the columns as what each one has in force.
#[derive(Clone, Debug, PartialEq)]
struct Whole {
    cells: Cells,
    sheets: Vec<Lines>,
    names: String,
}

#[derive(Clone, Debug, PartialEq)]
struct Lines {
    name: String,
    rows: Vec<i32>,
    row_entries: String,
    columns: Vec<String>,
    rules: String,
    merges: Vec<String>,
}

fn whole(model: &UserModel) -> Whole {
    let worksheets = &model.get_model().workbook.worksheets;
    Whole {
        cells: cells(model),
        sheets: worksheets.iter().map(lines).collect(),
        names: format!("{:?}", model.get_model().workbook.defined_names),
    }
}

fn lines(worksheet: &Worksheet) -> Lines {
    let columns = (1..=20)
        .chain(LAST_COLUMN - 3..=LAST_COLUMN)
        .map(|column| {
            let entry = worksheet
                .cols
                .iter()
                .find(|col| (col.min..=col.max).contains(&column));
            format!(
                "{:?}",
                entry.map(|col| (col.width.to_bits(), col.custom_width, col.style, col.hidden))
            )
        })
        .collect();
    Lines {
        name: worksheet.get_name(),
        rows: worksheet.sheet_data.rows_sorted(),
        row_entries: format!("{:?}", worksheet.rows),
        columns,
        rules: format!("{:?}", worksheet.conditional_formatting),
        merges: worksheet.merge_cells.clone(),
    }
}

// A dynamic array is evaluated where it lands, so its cells are not compared one by one.
fn is_spilled(cell: &Stored) -> bool {
    cell.kind.starts_with("spill")
}

fn check_moved(sheet: &Sheet, edit: Edit, before: &Cells, after: &Cells) -> usize {
    let formulas: BTreeMap<(i32, i32), Formula> = sheet
        .cells
        .iter()
        .filter_map(|placed| match placed.content {
            Content::Formula(formula) => Some(((placed.row, placed.column), formula)),
            _ => None,
        })
        .collect();
    let keeps_reads = matches!(edit, Edit::InsertRows(..) | Edit::InsertColumns(..));
    let mut moved = 0;
    for ((on, row, column), old) in before {
        if *on != 0 || is_spilled(old) || *column >= ARRAY_COLUMN {
            continue;
        }
        let Some((new_row, new_column)) = edit.position(*row, *column) else {
            continue;
        };
        let new = after
            .get(&(0, new_row, new_column))
            .unwrap_or_else(|| panic!("{edit:?} lost {row},{column}: {old:?}"));
        moved += usize::from((new_row, new_column) != (*row, *column));
        let mut expected = old.clone();
        if let Some(formula) = formulas.get(&(*row, *column)) {
            assert_eq!(old.formula, Some(formula.text("", None)));
            expected.formula = Some(formula.text("", Some(edit)));
            if !keeps_reads || matches!(formula, Formula::Rows(_)) {
                expected.value.clone_from(&new.value);
            }
        }
        assert_eq!(new, &expected, "{edit:?} moved {row},{column}");
    }
    for (index, formula) in (1..).zip(&sheet.outside) {
        assert_eq!(
            after[&(1, index, 1)].formula,
            Some(formula.text("Sheet1!", Some(edit))),
            "{edit:?} on the other sheet"
        );
    }
    let landed = before
        .keys()
        .filter(|(on, _, _)| *on == 0)
        .filter_map(|(_, row, column)| edit.position(*row, *column))
        .collect::<std::collections::BTreeSet<_>>();
    for ((on, row, column), cell) in after {
        let is_new = edit.origin_of_format(*row, *column).is_some() && cell.kind == "empty";
        assert!(
            *on != 0 || is_spilled(cell) || is_new || landed.contains(&(*row, *column)),
            "{edit:?} made {row},{column}: {cell:?}"
        );
    }
    moved
}

// The cells the generators reach, some lines past them included.
const LOOKED_AT: (i32, i32) = (ROWS + 6, SPILL_COLUMN + 5);

// The format of each cell, without the apostrophe, which belongs to its text.
fn formats(model: &UserModel) -> BTreeMap<(i32, i32), Style> {
    (1..=LOOKED_AT.0)
        .flat_map(|row| (1..=LOOKED_AT.1).map(move |column| (row, column)))
        .map(|(row, column)| {
            let mut style = model
                .get_model()
                .get_style_for_cell(0, row, column)
                .unwrap();
            style.quote_prefix = false;
            ((row, column), style)
        })
        .collect()
}

fn line_style(worksheet: &Worksheet, row: i32, column: i32) -> i32 {
    let of_row = worksheet.rows.iter().find(|entry| entry.r == row);
    if let Some(entry) = of_row.filter(|entry| entry.custom_format) {
        return entry.s;
    }
    worksheet
        .cols
        .iter()
        .find(|col| (col.min..=col.max).contains(&column))
        .and_then(|col| col.style)
        .unwrap_or(0)
}

// Each inserted cell shows the format of the one before it, and is stored only when its row
// and column do not give it.
fn check_inherited(
    edit: Edit,
    before: &BTreeMap<(i32, i32), Style>,
    model: &UserModel,
    after: &Cells,
) {
    let worksheet = &model.get_model().workbook.worksheets[0];
    for ((row, column), style) in formats(model) {
        let Some(origin) = edit.origin_of_format(row, column) else {
            continue;
        };
        assert_eq!(style, before[&origin], "{edit:?} at {row},{column}");
        if let Some(cell) = after
            .get(&(0, row, column))
            .filter(|cell| !is_spilled(cell))
        {
            let line = line_style(worksheet, row, column);
            assert_ne!(cell.style, line, "{edit:?} at {row},{column}");
        }
    }
}

// The width or the height, set by hand, of a line.
fn custom_size(worksheet: &Worksheet, edit: Edit, line: i32) -> Option<f64> {
    if edit.on_rows() {
        let entry = worksheet.rows.iter().find(|entry| entry.r == line)?;
        entry.custom_height.then_some(entry.height)
    } else {
        let mut entries = worksheet.cols.iter();
        let entry = entries.find(|col| (col.min..=col.max).contains(&line))?;
        entry.custom_width.then_some(entry.width)
    }
}

fn check_inherited_size(edit: Edit, model: &UserModel) {
    let (Edit::InsertRows(at, count) | Edit::InsertColumns(at, count)) = edit else {
        return;
    };
    let worksheet = &model.get_model().workbook.worksheets[0];
    for line in at..at + count {
        let expected = custom_size(worksheet, edit, at - 1);
        assert_eq!(custom_size(worksheet, edit, line), expected, "{edit:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 512,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn a_moved_cell_keeps_all_it_holds(sheet in sheet(), edit in edit()) {
        static MOVED: AtomicU32 = AtomicU32::new(0);
        let mut model = built(&sheet);
        let start = whole(&model);
        let formatted = formats(&model);
        if edit.apply(&mut model).is_err() {
            prop_assert_eq!(&whole(&model), &start);
            return Ok(());
        }
        let merges: Vec<String> = sheet
            .merges
            .iter()
            .filter_map(|merge| merge_after(edit, *merge))
            .map(|(rows, columns)| merge_text(rows, columns))
            .collect();
        prop_assert_eq!(&model.get_model().workbook.worksheets[0].merge_cells, &merges);
        let targets: Vec<String> = sheet
            .names
            .iter()
            .map(|block| match block.text("Sheet1!", Some(edit)) {
                text if text == LOST => format!("Sheet1!{LOST}"),
                text => text,
            })
            .collect();
        let names = &model.get_model().workbook.defined_names;
        let formulas: Vec<String> = names.iter().map(|name| name.formula.clone()).collect();
        prop_assert_eq!(formulas, targets);
        let edited = cells(&model);
        let moved = check_moved(&sheet, edit, &start.cells, &edited);
        check_inherited(edit, &formatted, &model, &edited);
        check_inherited_size(edit, &model);
        let total = MOVED.fetch_add(u32::try_from(moved).unwrap(), Ordering::Relaxed);
        if total / 1000 != (total + u32::try_from(moved).unwrap()) / 1000 {
            writeln!(std::io::stderr(), "{total} cells moved").unwrap();
        }
    }

    // What the edit leaves is what a workbook evaluated from nothing holds.
    #[test]
    fn an_edited_sheet_holds_the_values_a_full_evaluation_gives(
        sheet in sheet(),
        edit in edit(),
    ) {
        let mut model = built(&sheet);
        if edit.apply(&mut model).is_err() {
            return Ok(());
        }
        let bytes = model.to_bytes();
        let mut fresh = Model::from_bytes(&bytes, "en").unwrap();
        fresh.evaluate();
        let fresh = UserModel::from_model(fresh);
        prop_assert_eq!(cells(&model), cells(&fresh));
    }
}

fn check_undo_and_redo(
    sheet: &Sheet,
    steps: Vec<Step>,
    stops: &[Index],
) -> Result<(), TestCaseError> {
    let mut model = built(sheet);
    // The history does not hold what built the workbook.
    let start = model.undo_depth();
    let mut states = vec![whole(&model)];
    for step in steps {
        if matches!(step, Step::Undo) && states.len() == 1 {
            continue;
        }
        // A refused step, or a move by nothing, is no step of the history.
        let done = step.apply(&mut model);
        let depth = model.undo_depth() - start;
        prop_assert!(
            done.is_ok() || depth + 1 == states.len(),
            "{:?}: {:?}",
            step,
            done
        );
        if depth == states.len() {
            states.push(whole(&model));
        } else {
            states.truncate(depth + 1);
            prop_assert_eq!(&whole(&model), &states[depth], "{:?}", step);
        }
    }
    let last = states.len() - 1;
    let mut at = last;
    let walk = stops.iter().map(|stop| stop.index(states.len()));
    for stop in walk.chain([0, last, 0]) {
        while at != stop {
            if at > stop {
                model.undo().unwrap();
                at -= 1;
            } else {
                model.redo().unwrap();
                at += 1;
            }
            prop_assert_eq!(&whole(&model), &states[at], "at {} of {}", at, last);
        }
    }
    Ok(())
}

// The 512 cases in four tests, so that they run at the same time.
proptest! {
    #![proptest_config(ProptestConfig {
        cases: 128,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn undo_and_redo_restore_each_sheet_exactly_1(
        sheet in sheet(),
        steps in prop::collection::vec(step(), 1..10),
        stops in prop::collection::vec(any::<Index>(), 1..4),
    ) {
        check_undo_and_redo(&sheet, steps, &stops)?;
    }

    #[test]
    fn undo_and_redo_restore_each_sheet_exactly_2(
        sheet in sheet(),
        steps in prop::collection::vec(step(), 1..10),
        stops in prop::collection::vec(any::<Index>(), 1..4),
    ) {
        check_undo_and_redo(&sheet, steps, &stops)?;
    }

    #[test]
    fn undo_and_redo_restore_each_sheet_exactly_3(
        sheet in sheet(),
        steps in prop::collection::vec(step(), 1..10),
        stops in prop::collection::vec(any::<Index>(), 1..4),
    ) {
        check_undo_and_redo(&sheet, steps, &stops)?;
    }

    #[test]
    fn undo_and_redo_restore_each_sheet_exactly_4(
        sheet in sheet(),
        steps in prop::collection::vec(step(), 1..10),
        stops in prop::collection::vec(any::<Index>(), 1..4),
    ) {
        check_undo_and_redo(&sheet, steps, &stops)?;
    }
}

#[test]
fn an_insert_that_would_push_a_cell_off_the_sheet_changes_nothing() {
    let mut model = UserModel::new_empty("edge", "en", "UTC", "en").unwrap();
    model.set_user_input(0, LAST_ROW, 1, "1").unwrap();
    model.set_user_input(0, 1, LAST_COLUMN, "2").unwrap();
    model.set_user_input(0, 1, 1, "=A5").unwrap();
    let before = cells(&model);
    assert!(model.insert_rows(0, 3, 1).is_err());
    assert!(model.insert_columns(0, 3, 1).is_err());
    assert_eq!(cells(&model), before);
}

#[test]
fn undoing_an_insert_gives_back_the_sizes_and_reads_it_pushed_off_the_sheet() {
    let mut model = UserModel::new_empty("edge", "en", "UTC", "en").unwrap();
    model.set_rows_height(0, LAST_ROW, LAST_ROW, 40.0).unwrap();
    model
        .set_columns_width(0, LAST_COLUMN, LAST_COLUMN, 150.0)
        .unwrap();
    model
        .set_user_input(0, 1, 1, "=COUNT(B3:B1048576)+COUNT(C3:XFD3)")
        .unwrap();
    let sizes = |model: &UserModel| {
        let worksheet = &model.get_model().workbook.worksheets[0];
        (worksheet.rows.clone(), worksheet.cols.clone())
    };
    let (start, before) = (sizes(&model), cells(&model));
    for insert in [Edit::InsertRows(3, 2), Edit::InsertColumns(3, 2)] {
        insert.apply(&mut model).unwrap();
        let (rows, cols) = sizes(&model);
        assert!(rows.iter().all(|row| row.r <= LAST_ROW));
        assert!(cols.iter().all(|col| col.max <= LAST_COLUMN));
        model.undo().unwrap();
        assert_eq!(sizes(&model), start);
        assert_eq!(cells(&model), before);
    }
}

fn fully_evaluated(model: &UserModel) -> UserModel<'static> {
    let mut fresh = Model::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    UserModel::from_model(fresh)
}

// The rows are kept in blocks of 1,024, which edits at, before and after their ends split,
// fill and empty.
#[test]
fn edits_where_the_blocks_of_rows_meet_move_every_row() {
    const BLOCK: i32 = 1024;
    const FILLED: i32 = 3 * BLOCK + 5;
    let mut model = Model::new_empty("blocks", "en", "UTC", "en").unwrap();
    for row in 1..=FILLED {
        model
            .update_cell_with_number(0, row, 1, f64::from(row))
            .unwrap();
        model
            .set_user_input(0, row, 2, format!("=A{row}*2"))
            .unwrap();
    }
    model
        .set_user_input(0, 1, 4, format!("=SUM(A1:A{FILLED})"))
        .unwrap();
    let mut model = UserModel::from_model(model);
    model.evaluate();

    let mut numbers: Vec<Option<i32>> = (1..=FILLED).map(Some).collect();
    let mut states = vec![(numbers.clone(), cells(&model))];
    let check = |model: &UserModel, numbers: &[Option<i32>], context: &str| {
        let model = model.get_model();
        for (row, number) in (1..).zip(numbers) {
            let shown = |column| model.get_formatted_cell_value(0, row, column).unwrap();
            let text = |number: Option<i32>| number.map(|n| n.to_string()).unwrap_or_default();
            assert_eq!(shown(1), text(*number), "{context}: row {row}");
            assert_eq!(
                shown(2),
                text(number.map(|n| n * 2)),
                "{context}: row {row}"
            );
            assert_eq!(
                model.get_cell_formula(0, row, 2).unwrap(),
                number.map(|_| format!("=A{row}*2")),
                "{context}: row {row}"
            );
        }
        let used = model.workbook.worksheets[0].dimension();
        assert_eq!(
            used.max_row,
            i32::try_from(numbers.len()).unwrap(),
            "{context}"
        );
    };
    let edits = [
        Edit::InsertRows(BLOCK, 1),
        Edit::InsertRows(BLOCK + 1, 1),
        Edit::InsertRows(BLOCK + 2, BLOCK),
        Edit::DeleteRows(BLOCK, 1),
        Edit::DeleteRows(2 * BLOCK, 2),
        Edit::InsertRows(2, BLOCK - 1),
        Edit::DeleteRows(BLOCK + 1, BLOCK),
        Edit::InsertRows(2 * BLOCK + 1, 2 * BLOCK + 1),
        Edit::DeleteRows(BLOCK - 1, 2 * BLOCK + 3),
    ];
    for edit in edits {
        let context = format!("{edit:?}");
        edit.apply(&mut model).unwrap();
        match edit {
            Edit::InsertRows(at, count) => {
                let at = usize::try_from(at - 1).unwrap();
                numbers.splice(at..at, (0..count).map(|_| None));
            }
            Edit::DeleteRows(at, count) => {
                let at = usize::try_from(at - 1).unwrap();
                numbers.drain(at..at + usize::try_from(count).unwrap());
            }
            _ => unreachable!("only rows are edited"),
        }
        check(&model, &numbers, &context);
        let held = cells(&model);
        assert!(held == cells(&fully_evaluated(&model)), "{context}");
        states.push((numbers.clone(), held));
    }
    for (numbers, held) in states.iter().rev().skip(1) {
        model.undo().unwrap();
        check(&model, numbers, "undo");
        assert!(cells(&model) == *held, "undo");
    }
    for (numbers, held) in states.iter().skip(1) {
        model.redo().unwrap();
        check(&model, numbers, "redo");
        assert!(cells(&model) == *held, "redo");
    }
}

#[test]
fn edits_by_the_last_row_and_column_leave_what_a_full_evaluation_gives() {
    let mut model = UserModel::new_empty("edge", "en", "UTC", "en").unwrap();
    model.pause_evaluation();
    let inputs = [
        (1, 1, "=SUM(A1048570:A1048576)"),
        (2, 1, "=A1048573*2"),
        (3, 1, "=SUM(XFA1:XFD1)"),
        (4, 1, "=XFC1+1"),
        (5, 1, "=COUNTA(B:B)+COUNTA(6:6)"),
        (6, 1, "=$A$1048575"),
        (LAST_ROW - 6, 1, "1"),
        (LAST_ROW - 5, 1, "=A1048570*3"),
        (LAST_ROW - 4, 1, "4"),
        (LAST_ROW - 3, 1, "8"),
        (1, LAST_COLUMN - 3, "16"),
        (1, LAST_COLUMN - 2, "=XFA1*3"),
        (6, LAST_COLUMN - 2, "32"),
    ];
    for (row, column, input) in inputs {
        model.set_user_input(0, row, column, input).unwrap();
    }
    model.resume_evaluation();
    model.evaluate();
    let mut done = 0;
    for edit in [
        Edit::InsertRows(LAST_ROW - 4, 1),
        Edit::InsertRows(LAST_ROW - 5, 4),
        Edit::InsertRows(LAST_ROW, 1),
        Edit::DeleteRows(LAST_ROW, 1),
        Edit::DeleteRows(LAST_ROW - 5, 2),
        Edit::DeleteRows(LAST_ROW - 1, 2),
        Edit::InsertRows(1, 2),
        Edit::InsertColumns(LAST_COLUMN - 2, 1),
        Edit::InsertColumns(LAST_COLUMN - 2, 3),
        Edit::InsertColumns(LAST_COLUMN, 1),
        Edit::DeleteColumns(LAST_COLUMN, 1),
        Edit::DeleteColumns(LAST_COLUMN - 3, 2),
    ] {
        let before = cells(&model);
        if edit.apply(&mut model).is_err() {
            assert_eq!(cells(&model), before, "{edit:?}");
            continue;
        }
        done += 1;
        let after = cells(&model);
        assert_eq!(after, cells(&fully_evaluated(&model)), "{edit:?}");
        model.undo().unwrap();
        assert_eq!(cells(&model), before, "undo {edit:?}");
        model.redo().unwrap();
        assert_eq!(cells(&model), after, "redo {edit:?}");
    }
    // The two inserts that would push a filled cell off are refused.
    assert_eq!(done, 10);
}

// No cell of these formulas moves nor is read by a reference the edit changes: only the name
// tells that they have to be evaluated. A name outside a function that gives one value would
// make the formula an array, and with one every edit evaluates the workbook.
#[test]
fn a_formula_reads_a_moved_or_cut_name_from_far_away() {
    let mut model = Model::new_empty("names", "en", "UTC", "en").unwrap();
    model.add_sheet("Far").unwrap();
    for row in 1..=9 {
        let value = f64::from(1 << row);
        model.update_cell_with_number(0, row, 2, value).unwrap();
    }
    for (name, cells) in [
        ("one", "$B$3"),
        ("few", "$B$4:$B$7"),
        ("rest", "$B$6:$B$1048576"),
    ] {
        let formula = format!("Sheet1!{cells}");
        model.new_defined_name(name, None, &formula).unwrap();
    }
    let formulas = ["=SUM(one)*2", "=SUM(few)", "=SUM(rest)&ROWS(few)", "=A1+1"];
    for (row, formula) in (1..).zip(formulas) {
        model
            .set_user_input(1, row, 1, formula.to_string())
            .unwrap();
    }
    let mut model = UserModel::from_model(model);
    model.evaluate();
    let far = |model: &UserModel| -> Vec<String> {
        let shown = |row| model.get_formatted_cell_value(1, row, 1).unwrap();
        (1..=4).map(shown).collect()
    };
    assert_eq!(far(&model), ["16", "240", "9604", "17"]);
    let mut states = vec![far(&model)];
    let full = model.get_model().full_evaluations();
    for (edit, expected) in [
        (Edit::InsertRows(1, 2), ["16", "240", "9604", "17"]),
        (Edit::InsertRows(7, 1), ["16", "240", "9605", "17"]),
        (Edit::DeleteRows(8, 1), ["16", "208", "9604", "17"]),
        (Edit::InsertColumns(1, 1), ["16", "208", "9604", "17"]),
        (Edit::DeleteRows(5, 1), ["#REF!", "208", "9604", "#REF!"]),
    ] {
        edit.apply(&mut model).unwrap();
        assert_eq!(far(&model), expected, "{edit:?}");
        assert_eq!(cells(&model), cells(&fully_evaluated(&model)), "{edit:?}");
        states.push(far(&model));
    }
    for _ in 0..2 {
        for state in states.iter().rev().skip(1) {
            model.undo().unwrap();
            assert_eq!(far(&model), *state);
            assert_eq!(cells(&model), cells(&fully_evaluated(&model)));
        }
        for state in states.iter().skip(1) {
            model.redo().unwrap();
            assert_eq!(far(&model), *state);
            assert_eq!(cells(&model), cells(&fully_evaluated(&model)));
        }
    }
    assert_eq!(model.get_model().full_evaluations(), full);
}

// An insert leaves a range that reaches the last line as it was, so undoing it must not take
// lines off its end.
#[test]
fn undoing_an_insert_keeps_what_reaches_the_last_line() {
    let mut model = Model::new_empty("last", "en", "UTC", "en").unwrap();
    model
        .new_defined_name("rows", None, "Sheet1!$A$2:$A$1048576")
        .unwrap();
    model
        .new_defined_name("columns", None, "Sheet1!$B$1:$XFD$1")
        .unwrap();
    let col = |min: i32, width: f64| Col {
        min,
        max: LAST_COLUMN,
        width,
        custom_width: true,
        hidden: false,
        style: None,
    };
    for (range, formula) in [
        ("A2:A1048576", "=5"),
        ("B1:XFD1", "=5"),
        ("C3", "=ROWS($D$2:$D$1048576)"),
    ] {
        let mut user = UserModel::from_model(model);
        user.add_conditional_formatting(
            0,
            range,
            CfRuleInput::CellIs {
                operator: ValueOperator::GreaterThan,
                formula: formula.to_string(),
                formula2: None,
                format: Dxf::default(),
                stop_if_true: false,
            },
        )
        .unwrap();
        model = Model::from_bytes(&user.to_bytes(), "en").unwrap();
    }
    for cols in [vec![col(1, 9.0)], vec![col(2, 9.0)]] {
        model.workbook.worksheets[0].cols = cols;
        let bytes = model.to_bytes();
        let mut user = UserModel::from_model(Model::from_bytes(&bytes, "en").unwrap());
        let start = whole(&user);
        user.insert_rows(0, 5, 2).unwrap();
        let rows = whole(&user);
        assert!(rows.names.contains("Sheet1!$A$2:$A$1048576"), "{rows:?}");
        user.insert_columns(0, 5, 2).unwrap();
        let columns = whole(&user);
        assert!(columns.names.contains("Sheet1!$B$1:$XFD$1"), "{columns:?}");
        for _ in 0..2 {
            user.undo().unwrap();
            assert_eq!(whole(&user), rows);
            user.undo().unwrap();
            assert_eq!(whole(&user), start);
            user.redo().unwrap();
            assert_eq!(whole(&user), rows);
            user.redo().unwrap();
            assert_eq!(whole(&user), columns);
        }
    }
}

#[test]
fn moving_lines_never_tears_a_merged_range() {
    let merges = |model: &UserModel| model.get_model().workbook.worksheets[0].merge_cells.clone();
    let mut model = Model::new_empty("merges", "en", "UTC", "en").unwrap();
    model.workbook.worksheets[0].merge_cells = vec!["B3:C4".to_string(), "E8:F8".to_string()];
    let mut model = UserModel::from_model(model);
    model.set_user_input(0, 3, 2, "7").unwrap();
    let before = (merges(&model), cells(&model));
    assert!(model.move_rows_action(0, 4, 1, 2).is_err());
    assert!(model.move_rows_action(0, 1, 1, 2).is_err());
    assert!(model.move_columns_action(0, 3, 1, 2).is_err());
    assert_eq!((merges(&model), cells(&model)), before);

    model.move_rows_action(0, 3, 2, 3).unwrap();
    assert_eq!(merges(&model), ["B6:C7", "E8:F8"]);
    model.undo().unwrap();
    assert_eq!((merges(&model), cells(&model)), before);
}

#[test]
fn undoing_an_insert_gives_back_a_merge_pushed_off_the_sheet() {
    let merges = |model: &UserModel| model.get_model().workbook.worksheets[0].merge_cells.clone();
    let mut model = Model::new_empty("merges", "en", "UTC", "en").unwrap();
    let start = vec!["A1048575:B1048576".to_string(), "XFC2:XFD3".to_string()];
    model.workbook.worksheets[0].merge_cells.clone_from(&start);
    let mut model = UserModel::from_model(model);
    model.insert_rows(0, 1, 1).unwrap();
    assert_eq!(merges(&model), ["A1048576:B1048576", "XFC3:XFD4"]);
    model.insert_columns(0, 1, 1).unwrap();
    assert_eq!(merges(&model), ["B1048576:C1048576", "XFD3:XFD4"]);
    model.undo().unwrap();
    model.undo().unwrap();
    assert_eq!(merges(&model), start);
}

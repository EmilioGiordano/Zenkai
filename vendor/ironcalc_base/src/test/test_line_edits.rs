#![allow(clippy::unwrap_used)]

// Row and column edits used to write each cell as text and type it again where it landed.
// For cells that survive being typed again and ranges that keep their edges that was right,
// so there the edits must leave what typing leaves.

use crate::auto_filter::LineMove;
use crate::expressions::parser::stringify::{
    to_localized_string, to_string_displaced, DisplaceData,
};
use crate::expressions::parser::Node;
use crate::expressions::types::CellReferenceRC;
use crate::expressions::utils::number_to_column;
use crate::line_edit::{Axis, LineEdit};
use crate::test::util::new_empty_model;
use crate::types::{ArrayKind, Cell};
use crate::Model;

const ROWS: i32 = 9;
const READ_COLUMNS: i32 = 4;

#[derive(Clone, Copy, Debug)]
enum Edit {
    Insert(i32, i32),
    Delete(i32, i32),
    Move(i32, i32),
}

struct Lifted {
    row: i32,
    column: i32,
    text: String,
    style: i32,
    array: Option<(i32, i32)>,
}

fn landing(edit: Edit, line: i32) -> Option<i32> {
    match edit {
        Edit::Insert(at, count) => LineMove::Insert { at, count }.index(line),
        Edit::Delete(at, count) => LineMove::Delete { at, count }.index(line),
        Edit::Move(from, delta) if line == from => Some(line + delta),
        Edit::Move(from, delta) if delta > 0 && line > from && line <= from + delta => {
            Some(line - 1)
        }
        Edit::Move(from, delta) if delta < 0 && line < from && line >= from + delta => {
            Some(line + 1)
        }
        Edit::Move(..) => Some(line),
    }
}

fn displacement(axis: Axis, edit: Edit) -> DisplaceData {
    let (at, delta) = match edit {
        Edit::Insert(at, count) => (at, count),
        Edit::Delete(at, count) => (at, -count),
        Edit::Move(from, delta) => (from, delta),
    };
    let moves = matches!(edit, Edit::Move(..));
    match (axis, moves) {
        (Axis::Row, false) => DisplaceData::Row {
            sheet: 0,
            row: at,
            delta,
        },
        (Axis::Row, true) => DisplaceData::RowMove {
            sheet: 0,
            row: at,
            delta,
        },
        (Axis::Column, false) => DisplaceData::Column {
            sheet: 0,
            column: at,
            delta,
        },
        (Axis::Column, true) => DisplaceData::ColumnMove {
            sheet: 0,
            column: at,
            delta,
        },
    }
}

fn type_again(model: &mut Model, axis: Axis, edit: Edit) {
    model.reset_dynamic_array_spills(0).unwrap();
    let mut lifted = Vec::new();
    for (row, column, cell) in model.workbook.worksheets[0].sheet_data.iter() {
        let array = match cell {
            Cell::SpillCell(_) => continue,
            Cell::ArrayFormula(array) if array.kind == ArrayKind::Cse => Some(array.r),
            _ => None,
        };
        let formula = model.get_cell_formula(0, row, column).unwrap();
        lifted.push(Lifted {
            row,
            column,
            text: formula.unwrap_or_else(|| {
                let strings = &model.workbook.shared_strings;
                cell.get_localized_text(strings, model.locale, model.language)
            }),
            style: cell.get_style(),
            array,
        });
    }
    model.workbook.worksheets[0].sheet_data = Default::default();
    for cell in lifted {
        let landed = match axis {
            Axis::Row => landing(edit, cell.row).map(|row| (row, cell.column)),
            Axis::Column => landing(edit, cell.column).map(|column| (cell.row, column)),
        };
        let Some((row, column)) = landed else {
            continue;
        };
        match cell.array {
            Some((width, height)) => model
                .set_user_array_formula(0, row, column, width, height, &cell.text)
                .unwrap(),
            None => model.set_user_input(0, row, column, cell.text).unwrap(),
        }
        let worksheet = model.workbook.worksheet_mut(0).unwrap();
        worksheet.set_cell_style(row, column, cell.style).unwrap();
    }
    let data = displacement(axis, edit);
    for cell in model.get_all_cells() {
        let worksheet = &model.workbook.worksheets[cell.index as usize];
        let formula = worksheet
            .cell(cell.row, cell.column)
            .and_then(Cell::get_formula);
        let Some(formula) = formula else { continue };
        let node: Node = model.parsed_formulas[cell.index as usize][formula as usize]
            .0
            .clone();
        let context = CellReferenceRC {
            sheet: worksheet.get_name(),
            row: cell.row,
            column: cell.column,
        };
        let before = to_localized_string(&node, &context, model.locale, model.language);
        let after = to_string_displaced(&node, &context, &data, model.locale, model.language);
        if before != after {
            let (index, _) = model
                .store_formula(cell.index, cell.row, cell.column, &after)
                .unwrap();
            let worksheet = model.workbook.worksheet_mut(cell.index).unwrap();
            let cell = worksheet.cell_mut(cell.row, cell.column).unwrap();
            cell.set_formula(index);
        }
    }
}

struct Random(u64);

impl Random {
    fn up_to(&mut self, last: i32) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % last as u64) as i32 + 1
    }

    fn cell(&mut self) -> String {
        let dollar = |yes: bool| if yes { "$" } else { "" };
        let (row, column) = (self.up_to(ROWS), self.up_to(READ_COLUMNS));
        let column = number_to_column(column).unwrap();
        let (a, b) = (self.up_to(2) == 1, self.up_to(2) == 1);
        format!("{}{column}{}{row}", dollar(a), dollar(b))
    }

    fn content(&mut self) -> String {
        match self.up_to(6) {
            1 => "abc".to_string(),
            2 => "TRUE".to_string(),
            _ => self.up_to(1000).to_string(),
        }
    }

    fn formula(&mut self, prefix: &str) -> String {
        let (a, b, c) = (self.cell(), self.cell(), self.cell());
        match self.up_to(6) {
            1 => format!("={prefix}{a}*2-{prefix}{b}"),
            2 => format!("=SUM({prefix}{a}:{b})"),
            3 => format!("=IF({prefix}{a}>3,SUM({prefix}{b}:{c}),\"=A1\")"),
            4 => format!("=SUM({prefix}A:C)+COUNT(({prefix}{a}):{prefix}{b})"),
            5 => format!("=LET(x,{prefix}{a},x+Gone!{b})"),
            _ => format!("={prefix}{a}&\"x\""),
        }
    }

    fn model(&mut self) -> Model<'static> {
        let mut model = new_empty_model();
        model.add_sheet("Other").unwrap();
        for _ in 0..25 {
            let (row, column) = (self.up_to(ROWS), self.up_to(READ_COLUMNS));
            let content = self.content();
            model.set_user_input(0, row, column, content).unwrap();
        }
        for _ in 0..10 {
            let (row, column) = (self.up_to(ROWS), READ_COLUMNS + self.up_to(2));
            let formula = self.formula("");
            model.set_user_input(0, row, column, formula).unwrap();
        }
        for row in 1..=4 {
            let formula = self.formula("Sheet1!");
            model.set_user_input(1, row, 1, formula).unwrap();
        }
        let row = self.up_to(ROWS);
        model
            .set_user_array_formula(0, row, 8, 1, 2, "=A1:A2&\"x\"")
            .unwrap();
        let row = self.up_to(ROWS);
        model
            .set_user_input(0, row, 10, "=SEQUENCE(2)".to_string())
            .unwrap();
        model.evaluate();
        model
    }

    fn edit(&mut self) -> Edit {
        let (line, count) = (self.up_to(ROWS), self.up_to(3));
        match self.up_to(4) {
            1 => Edit::Insert(line, count),
            2 => Edit::Delete(line, count),
            3 => Edit::Move(line, count),
            _ => Edit::Move(line + 3, -count),
        }
    }
}

// Every cell as its formula, what it shows, its type and its style.
fn contents(model: &Model) -> Vec<(u32, i32, i32, Option<String>, String, String, i32)> {
    let mut cells: Vec<_> = model
        .get_all_cells()
        .into_iter()
        .map(|at| {
            let cell = model.workbook.worksheets[at.index as usize]
                .cell(at.row, at.column)
                .unwrap();
            (
                at.index,
                at.row,
                at.column,
                model.get_cell_formula(at.index, at.row, at.column).unwrap(),
                model
                    .get_formatted_cell_value(at.index, at.row, at.column)
                    .unwrap(),
                format!("{:?}", cell.get_type()),
                cell.get_style(),
            )
        })
        .collect();
    cells.sort_by_key(|cell| (cell.0, cell.1, cell.2));
    cells
}

// Whether the typed formula holds #REF! where the moved one still reads a range.
fn lost_an_edge(typed: &Option<String>, moved: &Option<String>) -> bool {
    let (Some(typed), Some(moved)) = (typed, moved) else {
        return false;
    };
    let mut pieces = typed.split("#REF!");
    let Some(mut rest) = pieces.next().and_then(|first| moved.strip_prefix(first)) else {
        return false;
    };
    for piece in pieces {
        let end = if piece.is_empty() {
            Some(rest.len())
        } else {
            rest.find(piece)
        };
        let Some(end) = end else {
            return false;
        };
        if rest[..end].contains(':') {
            return true;
        }
        rest = &rest[end + piece.len()..];
    }
    false
}

#[test]
fn an_edit_leaves_what_typing_every_cell_again_leaves() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let mut compared = 0;
    for round in 0..400 {
        let mut moved = random.model();
        let bytes = moved.to_bytes();
        let mut typed = Model::from_bytes(&bytes, "en").unwrap();
        typed.evaluate();
        let axis = if round % 2 == 0 {
            Axis::Row
        } else {
            Axis::Column
        };
        let edit = random.edit();
        let lines = match edit {
            Edit::Insert(at, count) => LineEdit::insert(0, axis, at, count),
            Edit::Delete(at, count) => LineEdit::delete(0, axis, at, count),
            Edit::Move(from, delta) => LineEdit::block(0, axis, from, 1, delta),
        };
        if moved.edit_lines(&lines).is_err() {
            continue;
        }
        moved.evaluate();
        type_again(&mut typed, axis, edit);
        typed.evaluate();
        let (moved, typed) = (contents(&moved), contents(&typed));
        // A range that loses an edge is typed again as #REF!; Excel shrinks it.
        let mut formulas = typed.iter().zip(&moved);
        if formulas.any(|(typed, moved)| lost_an_edge(&typed.3, &moved.3)) {
            continue;
        }
        assert_eq!(moved, typed, "round {round}: {edit:?}");
        compared += 1;
    }
    assert!(compared > 200, "{compared} rounds compared");
}

#[test]
fn a_changed_formula_is_stored_as_its_text_reads() {
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    for round in 0..200 {
        let mut model = random.model();
        let axis = if round % 2 == 0 {
            Axis::Row
        } else {
            Axis::Column
        };
        let lines = match random.edit() {
            Edit::Insert(at, count) => LineEdit::insert(0, axis, at, count),
            Edit::Delete(at, count) => LineEdit::delete(0, axis, at, count),
            Edit::Move(from, delta) => LineEdit::block(0, axis, from, 1, delta),
        };
        if model.edit_lines(&lines).is_err() {
            continue;
        }
        let read = Model::from_bytes(&model.to_bytes(), "en").unwrap();
        for (sheet, formulas) in model.parsed_formulas.iter().enumerate() {
            for (index, (node, _)) in formulas.iter().enumerate() {
                assert_eq!(
                    node, &read.parsed_formulas[sheet][index].0,
                    "round {round}: {}",
                    model.workbook.worksheets[sheet].shared_formulas[index]
                );
            }
        }
    }
}

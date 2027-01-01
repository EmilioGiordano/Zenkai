// Everything of a sheet that a sort can change, for comparing two workbooks: what each cell
// stores, its formula as the sheet keeps it, the style it shows, and what follows the rows or
// has to stay where it is.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Debug;
use std::rc::Rc;

use ironcalc::base::Model;
use ironcalc::base::cell_store::CellStore;
use ironcalc::base::types::{Cell, FormulaValue, Style, Worksheet};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

use crate::sheet_elements::Elements;
use crate::sheet_settings::SheetSettings;
use crate::workbook::{Engine, Workbook};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value {
    Nothing,
    Number(f64),
    Text(String),
    Bool(bool),
    Error(String),
    // Of an array that spills, or one a file gave and the engine does not calculate.
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct StoredCell {
    pub(super) value: Value,
    // In the R1C1 form the sheet keeps, where a relative reference is a distance.
    pub(super) formula: Option<String>,
    // The number of a text with fonts inside it, which are kept by that number.
    pub(super) fonts: Option<usize>,
    pub(super) style: Rc<Style>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct RowLine {
    // None while it has the one of the sheet.
    pub(super) height: Option<f64>,
    pub(super) custom_height: bool,
    pub(super) hidden: bool,
    pub(super) style: Option<Rc<Style>>,
}

#[derive(Clone, Debug)]
pub(super) struct SheetState {
    // By 1-based row and column, as the model numbers them.
    pub(super) cells: BTreeMap<(i32, i32), StoredCell>,
    pub(super) rows_without_cells: BTreeSet<i32>,
    // Kept apart from the cells, and brought up to date by each edit.
    used_end: CellPos,
    pub(super) rows: BTreeMap<i32, RowLine>,
    column_styles: Vec<(i32, i32, Rc<Style>)>,
    plain: Rc<Style>,
    // Merges, filter, conditional formats, sizes of columns and the rest.
    pub(super) around: Worksheet,
    // Notes, links, validations and drawings.
    pub(super) settings: Option<SheetSettings>,
}

struct Styles<'a> {
    model: &'a Model<'a>,
    sheet: u32,
    read: HashMap<i32, Rc<Style>>,
}

impl Styles<'_> {
    fn of_cell(&mut self, row: i32, column: i32) -> Rc<Style> {
        let (model, sheet) = (self.model, self.sheet);
        let index = model.get_cell_style_index(sheet, row, column).unwrap();
        let style = self
            .read
            .entry(index)
            .or_insert_with(|| Rc::new(model.get_style_for_cell(sheet, row, column).unwrap()));
        Rc::clone(style)
    }
}

fn of_formula(value: &FormulaValue) -> Value {
    match value {
        FormulaValue::Number(number) => Value::Number(*number),
        FormulaValue::Text(text) => Value::Text(text.clone()),
        FormulaValue::Boolean(on) => Value::Bool(*on),
        FormulaValue::Error(error) => Value::Error(error.ei.to_string()),
        kept => Value::Other(format!("{kept:?}")),
    }
}

// A store with rows or columns out of order, or twice, can still give every cell when walked, but
// not when asked for one.
fn assert_in_order(store: &CellStore) {
    let places: Vec<_> = store.iter().map(|(row, column, _)| (row, column)).collect();
    assert!(
        places.is_sorted_by(|one, two| one < two),
        "cells out of order: {places:?}"
    );
    for (row, column, cell) in store.iter() {
        let found = store.get(row, column);
        assert!(
            found.is_some_and(|found| std::ptr::eq(found, cell)),
            "row {row}, column {column}: {cell:?} is walked and {found:?} is found"
        );
    }
    let rows: Vec<_> = store.rows().collect();
    assert!(
        rows.is_sorted_by(|one, two| one < two),
        "rows out of order: {rows:?}"
    );
    assert_eq!(store.row_count(), rows.len());
    let in_rows: usize = rows.iter().map(|row| store.row_len(*row)).sum();
    assert_eq!(in_rows, places.len());
}

// Around the first place where they are not the same.
fn apart(what: &str, one: &impl Debug, two: &impl Debug) -> String {
    const BEFORE: usize = 80;
    const SHOWN: usize = 240;
    let (one, two) = (format!("{one:?}"), format!("{two:?}"));
    let same = one
        .chars()
        .zip(two.chars())
        .take_while(|(one, two)| one == two);
    let from = same.count().saturating_sub(BEFORE);
    let shown = |text: &str| text.chars().skip(from).take(SHOWN).collect::<String>();
    format!("{what}:\n{}\nand\n{}", shown(&one), shown(&two))
}

impl SheetState {
    pub(super) fn of(book: &Workbook, sheet: SheetId) -> SheetState {
        let model = book.model.get_model();
        let worksheet = model.workbook.worksheet(sheet.0).unwrap();
        let with_fonts = book.carried.text_runs().numbers();
        let mut styles = Styles {
            model,
            sheet: sheet.0,
            read: HashMap::new(),
        };
        assert_in_order(&worksheet.sheet_data);
        let mut cells = BTreeMap::new();
        for (row, column, cell) in worksheet.sheet_data.iter() {
            let mut fonts = None;
            let value = match cell {
                Cell::EmptyCell { .. } => Value::Nothing,
                Cell::NumberCell { v, .. } => Value::Number(*v),
                Cell::BooleanCell { v, .. } => Value::Bool(*v),
                Cell::ErrorCell { ei, .. } => Value::Error(ei.to_string()),
                Cell::SharedString { si, .. } => {
                    let number = usize::try_from(*si).unwrap();
                    fonts = Some(number).filter(|number| with_fonts.contains(number));
                    Value::Text(model.workbook.shared_strings[number].clone())
                }
                Cell::CellFormula { v, .. } => of_formula(v),
                Cell::ArrayFormula(array) => {
                    Value::Other(format!("{:?} {:?} {:?}", array.kind, array.r, array.v))
                }
                Cell::SpillCell(spill) => Value::Other(format!("{:?} {:?}", spill.a, spill.v)),
            };
            let formula = cell
                .get_formula()
                .map(|index| worksheet.shared_formulas[usize::try_from(index).unwrap()].clone());
            let style = styles.of_cell(row, column);
            let stored = StoredCell {
                value,
                formula,
                fonts,
                style,
            };
            cells.insert((row, column), stored);
        }
        let mut rows = BTreeMap::new();
        for line in &worksheet.rows {
            let style = model.get_row_style(sheet.0, line.r).unwrap().map(Rc::new);
            rows.entry(line.r).or_insert(RowLine {
                height: line.has_height.then_some(line.height),
                custom_height: line.custom_height,
                hidden: line.hidden,
                style,
            });
        }
        let column_styles = worksheet
            .cols
            .iter()
            .filter(|column| column.style.is_some())
            .map(|column| {
                let style = model.get_column_style(sheet.0, column.min).unwrap();
                (column.min, column.max, Rc::new(style.unwrap()))
            })
            .collect();
        let mut around = worksheet.clone();
        around.sheet_data = CellStore::new();
        around.shared_formulas.clear();
        around.rows.clear();
        around.views.clear();
        SheetState {
            cells,
            used_end: book.used_end(sheet),
            rows_without_cells: worksheet
                .sheet_data
                .rows()
                .filter(|row| worksheet.sheet_data.row_len(*row) == 0)
                .collect(),
            rows,
            column_styles,
            // No row or column has the number 0, so this is the style of neither.
            plain: styles.of_cell(0, 0),
            around,
            settings: book.carried.get(worksheet.sheet_id).cloned(),
        }
    }

    pub(super) fn of_all(book: &Workbook) -> Vec<SheetState> {
        let sheets = book.model.get_model().workbook.worksheets.len();
        (0..u32::try_from(sheets).unwrap())
            .map(|sheet| SheetState::of(book, SheetId(sheet)))
            .collect()
    }

    // What a slot shows without a cell of its own.
    pub(super) fn slot_style(&self, row: i32, column: i32) -> &Rc<Style> {
        let of_row = self.rows.get(&row).and_then(|line| line.style.as_ref());
        of_row.unwrap_or_else(|| {
            self.column_styles
                .iter()
                .find(|(first, last, _)| (*first..=*last).contains(&column))
                .map_or(&self.plain, |(_, _, style)| style)
        })
    }

    pub(super) fn hidden(&self, row: i32) -> bool {
        self.rows.get(&row).is_some_and(|line| line.hidden)
    }

    // The sheet with these cells. A row that loses all of its own is not kept, and one that had
    // none stays until it has one.
    pub(super) fn with_cells(&self, cells: BTreeMap<(i32, i32), StoredCell>) -> SheetState {
        let filled: BTreeSet<i32> = cells.keys().map(|(row, _)| *row).collect();
        let rows_without_cells: BTreeSet<i32> = self
            .rows_without_cells
            .difference(&filled)
            .copied()
            .collect();
        let last_row = filled.last().max(rows_without_cells.last());
        let last_column = cells.keys().map(|(_, column)| column).max();
        let used_end = last_row
            .zip(last_column)
            .map(|(row, column)| {
                CellPos::new(
                    RowIdx::clamped(i64::from(*row) - 1),
                    ColIdx::clamped(i64::from(*column) - 1),
                )
            })
            .unwrap_or_default();
        SheetState {
            cells,
            rows_without_cells,
            used_end,
            ..self.clone()
        }
    }

    // Without what a sort is known to change beside the cells: the results of the formulas, the
    // last sort a filter remembers, and the elements with the notes and the links, which are
    // looked at in the file.
    pub(super) fn without_what_follows(mut self) -> SheetState {
        self.cells = without_results(self.cells);
        if let Some(filter) = &mut self.around.auto_filter {
            filter.sort_state = None;
        }
        if let Some(settings) = &mut self.settings {
            settings.elements = Elements::default();
        }
        self
    }

    // The first thing that is not the same, or nothing.
    pub(super) fn difference(&self, other: &SheetState) -> Option<String> {
        self.cell_difference(other)
            .or_else(|| {
                let (one, two) = (&self.rows_without_cells, &other.rows_without_cells);
                (one != two).then(|| format!("rows without cells: {one:?} and {two:?}"))
            })
            .or_else(|| self.difference_beside_cells(other))
    }

    pub(super) fn cell_difference(&self, other: &SheetState) -> Option<String> {
        let at: BTreeSet<_> = self.cells.keys().chain(other.cells.keys()).collect();
        at.into_iter()
            .find(|at| self.cells.get(at) != other.cells.get(at))
            .map(|at| {
                let (one, two) = (self.cells.get(at), other.cells.get(at));
                format!("row and column {at:?}: {one:?} and {two:?}")
            })
    }

    pub(super) fn difference_beside_cells(&self, other: &SheetState) -> Option<String> {
        if self.used_end != other.used_end {
            return Some(format!("end: {} and {}", self.used_end, other.used_end));
        }
        if self.rows != other.rows {
            return Some(apart("rows", &self.rows, &other.rows));
        }
        if self.around != other.around {
            return Some(apart("sheet", &self.around, &other.around));
        }
        (self.settings != other.settings)
            .then(|| apart("settings", &self.settings, &other.settings))
    }
}

// Without the results of the formulas, which follow from the rest.
pub(super) fn without_results(
    mut cells: BTreeMap<(i32, i32), StoredCell>,
) -> BTreeMap<(i32, i32), StoredCell> {
    for cell in cells.values_mut().filter(|cell| cell.formula.is_some()) {
        cell.value = Value::Nothing;
    }
    cells
}

pub(super) fn first_difference(one: &[SheetState], two: &[SheetState]) -> Option<String> {
    if one.len() != two.len() {
        return Some(format!("{} sheets and {}", one.len(), two.len()));
    }
    (0..)
        .zip(one.iter().zip(two))
        .find_map(|(sheet, (one, two))| Some(format!("sheet {sheet}, {}", one.difference(two)?)))
}

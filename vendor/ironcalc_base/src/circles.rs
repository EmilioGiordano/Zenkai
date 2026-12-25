//! The values an opened file holds for the cells of a circular reference. No evaluation gives
//! them back, so they are kept until an edit changes something the circle reads. What only reads
//! a circle is evaluated from them.

use std::collections::HashSet;

use crate::{
    calc_result::CalcResult,
    cell_areas::{CellArea, CellSet},
    cell_hash::CellHashMap,
    constants::{LAST_COLUMN, LAST_ROW},
    dependency_index::{
        areas_read, ranges_to_index, CellKey, DependencyIndex, RangeToIndex, Reader,
        MAX_DEPENDENT_VISITS,
    },
    expressions::{
        parser::{structured_reference::any_node, Node},
        token::Error,
        types::CellReferenceIndex,
    },
    line_edit::{may_read_a_name, LineEdit},
    model::Model,
    name_dependencies::NAMES_SHEET,
    name_formulas::depends_on_the_sheets,
    open_budget::cell_text_bytes,
    types::{CachedValue, Cell, FormulaValue},
    user_model::recalculation::Edits,
};

// An entry of the map with the room a hash map leaves free.
const OPENED_VALUE_BYTES: usize = 2 * (size_of::<CellKey>() + size_of::<FormulaValue>() + 1);

// About 900,000 values. They are only held while a file with a circle is opened.
const MAX_OPENED_BYTES: usize = 64 << 20;

// The most cells followed to find the circles, at about 100 bytes each while they are.
const MAX_WALKED_CELLS: usize = 1_000_000;

// The most cells evaluated again apart from the rest, about 40 bytes each while they are, so less
// than finding the circles takes.
pub(crate) const MAX_EVALUATED_AGAIN: usize = MAX_WALKED_CELLS;

// The most cells the positions of the ranges to INDEX of the circles may read, at tens of ns each,
// together with the areas kept for it, of 20 bytes: about 140 MB with the map that holds them. A
// position may read three whole columns. The ranges past it count as the widest they can be.
const MAX_POSITION_CELLS: usize = MAX_DEPENDENT_VISITS;

// A circle can come to light once the values of another are back, and each round may evaluate the
// whole workbook.
const MAX_ROUNDS: usize = 4;

/// What the file held in the cells evaluated since a circular reference was first met. A cell
/// evaluated before that reads none, and an evaluation that gives the same value keeps nothing.
pub(crate) struct OpenedValues {
    values: CellHashMap<CellKey, FormulaValue>,
    room: usize,
    is_full: bool,
}

impl Default for OpenedValues {
    fn default() -> OpenedValues {
        OpenedValues::within(MAX_OPENED_BYTES)
    }
}

impl OpenedValues {
    fn within(room: usize) -> OpenedValues {
        OpenedValues {
            values: CellHashMap::default(),
            room,
            is_full: false,
        }
    }

    fn keep(&mut self, key: CellKey, before: &Cell, after: Option<&Cell>) {
        let value = match before.formula_value() {
            // Its other cells were cleared, so its value alone would not bring it back.
            Some(_) if fills_other_cells(before) => FormulaValue::Unevaluated,
            Some(value) if after.and_then(Cell::formula_value) != Some(value) => value.clone(),
            _ => return,
        };
        if self.values.contains_key(&key) {
            return;
        }
        let text = usize::try_from(cell_text_bytes(before)).unwrap_or(usize::MAX);
        match self
            .room
            .checked_sub(OPENED_VALUE_BYTES.saturating_add(text))
        {
            Some(room) => {
                self.room = room;
                self.values.insert(key, value);
            }
            None => self.is_full = true,
        }
    }

    // `cell` is what the evaluation left there.
    fn value_of(&self, key: CellKey, cell: &Cell) -> Option<FormulaValue> {
        let value = match self.values.get(&key) {
            Some(value) => value,
            None if self.is_full || fills_other_cells(cell) => return None,
            None => cell.formula_value()?,
        };
        // Other builds saved a circle without a value as #VALUE!, which then stands for none.
        let is_kept = match value {
            FormulaValue::Error(error) => matches!(
                error.ei,
                Error::REF | Error::NAME | Error::DIV | Error::NA | Error::NUM | Error::NULL
            ),
            _ => true,
        };
        is_kept.then(|| value.clone())
    }

    // `cell` is what the evaluation left there. What an array that fills other cells held is not
    // known.
    fn is_zero_or_missing(&self, key: CellKey, cell: &Cell) -> bool {
        let value = match self.values.get(&key) {
            Some(FormulaValue::Unevaluated) if matches!(cell, Cell::ArrayFormula(_)) => {
                return false
            }
            Some(value) => Some(value),
            None if self.is_full => return false,
            None => cell.formula_value(),
        };
        match value {
            Some(FormulaValue::Unevaluated) => true,
            Some(FormulaValue::Number(number)) => *number == 0.0,
            _ => false,
        }
    }
}

// A 0 the file holds for a formula that cannot be calculated here.
fn keeps_a_zero(cell: &Cell) -> bool {
    match cell.formula_value() {
        Some(FormulaValue::Cached(cached)) => {
            matches!(&**cached, CachedValue::Number(number) if *number == 0.0)
        }
        _ => false,
    }
}

fn fills_other_cells(cell: &Cell) -> bool {
    matches!(cell, Cell::ArrayFormula(array) if array.r != (1, 1))
}

#[derive(Clone, Copy)]
struct Place {
    number: u32,
    // The lowest number reached from the cell among those still open.
    lowest: u32,
    is_open: bool,
}

// What the formulas of some cells read, for those the index follows by more than that.
type CellsRead = CellHashMap<CellKey, Vec<CellArea>>;

// Whether there was as much left. What does not fit leaves nothing for the rest.
fn spend(room: &mut usize, cost: usize) -> bool {
    let left = room.checked_sub(cost);
    *room = left.unwrap_or(0);
    left.is_some()
}

// Tarjan's search for the cells that reach each other, without recursion. It follows the
// references as written, so the circles found do not depend on the order of the evaluation.
struct Walk<'i> {
    index: &'i DependencyIndex,
    read: &'i CellsRead,
    places: CellHashMap<CellKey, Place>,
    // The cells being followed, each with where its readers begin in `readers`.
    path: Vec<(CellKey, usize)>,
    readers: Vec<CellKey>,
    open: Vec<CellKey>,
    reading_themselves: HashSet<CellKey>,
    visits: usize,
}

impl Walk<'_> {
    fn enter(&mut self, cell: CellKey) {
        let number = self.places.len() as u32;
        self.places.insert(
            cell,
            Place {
                number,
                lowest: number,
                is_open: true,
            },
        );
        self.open.push(cell);
        let first = self.readers.len();
        self.path.push((cell, first));
        let index = self.index;
        let readers = &mut self.readers;
        self.visits +=
            index.for_each_reader(&CellArea::of_cell(cell), &mut |reader| match reader {
                Reader::Cell(cell) => readers.push(cell),
                Reader::Area(area) => readers.extend(area.cells()),
            });
        self.visits += self.readers.len() - first;
        if !self.read.is_empty() {
            let mut kept = first;
            for at in first..self.readers.len() {
                let reader = self.readers[at];
                let areas = self.read.get(&reader);
                self.visits += areas.map_or(0, Vec::len);
                if areas.is_none_or(|areas| areas.iter().any(|area| area.contains(cell))) {
                    self.readers[kept] = reader;
                    kept += 1;
                }
            }
            self.readers.truncate(kept);
        }
    }

    fn next_reader(&mut self, first: usize) -> Option<CellKey> {
        (self.readers.len() > first)
            .then(|| self.readers.pop())
            .flatten()
    }

    fn lower(&mut self, cell: CellKey, number: u32) {
        if let Some(place) = self.places.get_mut(&cell) {
            place.lowest = place.lowest.min(number);
        }
    }

    // The circle that `cell`, whose readers were all followed, was the first of.
    fn leave(&mut self, cell: CellKey) -> Option<Vec<CellKey>> {
        self.path.pop();
        let place = *self.places.get(&cell)?;
        if let Some(&(read, _)) = self.path.last() {
            self.lower(read, place.lowest);
        }
        if place.lowest != place.number {
            return None;
        }
        let first = self.open.iter().rposition(|open| *open == cell)?;
        let circle = self.open.split_off(first);
        for member in &circle {
            if let Some(place) = self.places.get_mut(member) {
                place.is_open = false;
            }
        }
        (circle.len() > 1 || self.reading_themselves.contains(&cell)).then_some(circle)
    }
}

// The circles that hold any of `starts`, which are in order. `None` when following them takes too
// long. One closed only by an OFFSET cannot be told from cells whose value is out of date.
fn circles_with(
    index: &DependencyIndex,
    starts: &[CellKey],
    read: &CellsRead,
) -> Option<Vec<Vec<CellKey>>> {
    let mut walk = Walk {
        index,
        read,
        places: CellHashMap::default(),
        path: Vec::new(),
        readers: Vec::new(),
        open: Vec::new(),
        reading_themselves: HashSet::new(),
        visits: 0,
    };
    let mut circles = Vec::new();
    for start in starts {
        if walk.places.contains_key(start) {
            continue;
        }
        walk.enter(*start);
        while let Some(&(cell, first)) = walk.path.last() {
            if walk.visits > MAX_DEPENDENT_VISITS || walk.places.len() > MAX_WALKED_CELLS {
                return None;
            }
            let Some(reader) = walk.next_reader(first) else {
                let circle = walk.leave(cell);
                circles.extend(
                    circle.filter(|circle| {
                        circle.iter().any(|cell| starts.binary_search(cell).is_ok())
                    }),
                );
                continue;
            };
            match walk.places.get(&reader).copied() {
                None => walk.enter(reader),
                Some(place) if place.is_open => {
                    if reader == cell {
                        walk.reading_themselves.insert(cell);
                    }
                    walk.lower(cell, place.number);
                }
                Some(_) => {}
            }
        }
    }
    Some(circles)
}

impl Model<'_> {
    // Not inlined: the cells of a long chain are evaluated one inside another, and what this
    // needs would take stack in each.
    #[inline(never)]
    pub(crate) fn keep_opened_value(&mut self, key: CellKey, before: &Cell) {
        let (sheet, row, column) = key;
        if let Some(opened) = &mut self.opened_values {
            let worksheet = self.workbook.worksheets.get(sheet as usize);
            let after = worksheet.and_then(|worksheet| worksheet.sheet_data.get(row, column));
            opened.keep(key, before, after);
        }
    }

    /// The formulas a file that asks for a full calculation holds without a value. `None` for one
    /// that does not ask, whose cells are not looked at.
    pub(crate) fn without_value_if_asked(&self) -> Option<Vec<CellKey>> {
        let asks = self.workbook.settings.calculation.full_calculation_on_load;
        asks.then(|| self.cells_that(Cell::is_unevaluated))
    }

    /// After the first evaluation of an opened file: gives the cells of each circle the values
    /// the file held and evaluates again, now that no circle is left to evaluate: only what reads
    /// them when that is `max_again` cells or fewer. In a file that asks for a calculation the
    /// zeros of a circle are what a save writes for `#CIRC!`, so they are left out.
    /// `without_value` comes from [Model::without_value_if_asked].
    pub(crate) fn restore_circles(
        &mut self,
        without_value: Option<Vec<CellKey>>,
        max_again: usize,
    ) {
        let mut are_left_out = false;
        for _ in 0..MAX_ROUNDS {
            if self.circular_hits == 0 || self.result_text.is_spent() {
                break;
            }
            let mut circles = self.circles_met();
            if without_value.is_some() {
                circles.retain(|circle| {
                    let is_kept = !self.holds_no_number(circle);
                    are_left_out |= !is_kept;
                    is_kept
                });
            }
            let cells = self.cells_as_opened(circles);
            if cells.is_empty() {
                break;
            }
            let restored: Vec<CellKey> = cells.iter().map(|(key, _)| *key).collect();
            for ((sheet, row, column), cell) in cells {
                let worksheet = self.workbook.worksheets.get_mut(sheet as usize);
                let place =
                    worksheet.and_then(|worksheet| worksheet.sheet_data.get_mut(row, column));
                if let Some(place) = place {
                    self.result_text.replace(|| Some(&*place), &cell);
                    *place = cell;
                    self.keeps_circles = true;
                    self.history_keeps_circles = true;
                }
            }
            self.with_room_for_lambdas(|model| model.evaluate_over_circles(&restored, max_again));
        }
        self.opened_values = None;
        // What the file holds for a circle that reads one without its values goes with values that
        // are gone.
        if self.keeps_circles && self.circular_hits != 0 && !self.result_text.is_spent() {
            let over_others = self.circular_values_over_circles();
            if !over_others.is_empty() {
                self.release_circular_values(over_others);
                self.evaluate_indexed();
            }
        }
        // Any other formula without a value is a reason of its own to ask, and so is one with a 0
        // that only the program that opens the file next can calculate.
        let shows_error =
            |cell: &CellKey| self.cell_at(*cell).is_some_and(Cell::shows_circular_error);
        if are_left_out
            && without_value.is_some_and(|cells| cells.iter().all(shows_error))
            && self.cells_that(keeps_a_zero).is_empty()
        {
            let settings = &mut self.workbook.settings;
            settings.calculation.full_calculation_on_load = false;
        }
    }

    // The cells that keep their value and read, through any others, a circle that has none.
    fn circular_values_over_circles(&self) -> Vec<CellKey> {
        let Some(dependencies) = self.dependencies.as_deref() else {
            return self.circular_values();
        };
        let mut circular = self.cells_that(|cell| {
            matches!(cell.formula_value(), Some(FormulaValue::Error(error)) if error.ei == Error::CIRC)
        });
        circular.extend(&dependencies.circular);
        let Some(reached) = dependencies.index.dependents_of(&circular, usize::MAX) else {
            return self.circular_values();
        };
        let mut cells = self.formulas_among(&reached);
        // What reads the other cells of an array is not among them.
        if cells
            .iter()
            .any(|cell| self.cell_at(*cell).is_some_and(fills_other_cells))
        {
            return self.circular_values();
        }
        cells.retain(|cell| self.holds_circular_value(*cell));
        cells
    }

    fn formulas_among(&self, reached: &CellSet) -> Vec<CellKey> {
        let areas = reached.areas().iter();
        let in_areas = areas.flat_map(|area| self.formulas_in(area));
        reached
            .single_cells()
            .iter()
            .copied()
            .chain(in_areas)
            .collect()
    }

    // The cells of each circle the last evaluation met.
    fn circles_met(&mut self) -> Vec<Vec<CellKey>> {
        let Some(mut circles) = self.circles_following(&CellsRead::default()) else {
            return Vec::new();
        };
        let read = self.read_through_index(&circles, MAX_POSITION_CELLS);
        if !read.is_empty() {
            circles = self.circles_following(&read).unwrap_or(circles);
        }
        for circle in &mut circles {
            circle.retain(|(sheet, _, _)| *sheet != NAMES_SHEET);
        }
        circles
    }

    fn circles_following(&self, read: &CellsRead) -> Option<Vec<Vec<CellKey>>> {
        let dependencies = self.dependencies.as_ref()?;
        circles_with(&dependencies.index, &dependencies.circular, read)
    }

    // What the last evaluation read in the cells of `circles` whose formula has a range to INDEX:
    // the index follows them by the widest range, which may hold cells no formula reads. One that
    // ends where a cell that may read a circle says is left out, as its value is not the last yet.
    fn read_through_index(&mut self, circles: &[Vec<CellKey>], mut room: usize) -> CellsRead {
        let mut read = CellsRead::default();
        if circles.is_empty() {
            return read;
        }
        let formulas = self.formulas_with_ranges_between();
        let mut cells: Vec<CellKey> = circles.iter().flatten().copied().collect();
        cells.retain(|cell| {
            let formula = self.cell_at(*cell).and_then(Cell::get_formula);
            formula.is_some_and(|formula| formulas.contains(&(cell.0, formula)))
        });
        if cells.is_empty() {
            return read;
        }
        // Volatile formulas included, as those may read a circle the index cannot tell.
        let unsettled = self.dependencies.as_deref().and_then(|dependencies| {
            let index = &dependencies.index;
            index.affected_within(&dependencies.circular, MAX_WALKED_CELLS)
        });
        let Some(unsettled) = unsettled else {
            return read;
        };
        // The index does not tell who reads the other cells an array fills.
        if self.computes_array(&self.formulas_among(&unsettled), unsettled.areas()) {
            return read;
        }
        for cell in cells {
            let ranges = self
                .formula_node(cell)
                .and_then(|node| ranges_to_index(node, cell, self.names_read()));
            let given: Option<Vec<CellArea>> = ranges.and_then(|ranges| {
                ranges
                    .iter()
                    .map(|range| self.area_given(range, cell, &unsettled, &mut room))
                    .collect()
            });
            let node = self.formula_node(cell);
            if let (Some(given), Some(node)) = (given, node) {
                let areas = areas_read(node, cell, self.names_read(), &given);
                if spend(&mut room, areas.len()) {
                    read.insert(cell, areas);
                }
            }
            if room == 0 {
                break;
            }
        }
        read
    }

    fn formulas_with_ranges_between(&self) -> HashSet<(u32, i32)> {
        let is_one: &dyn Fn(&Node) -> bool = &|node| matches!(node, Node::OpRangeKind { .. });
        (0u32..)
            .zip(&self.parsed_formulas)
            .flat_map(move |(sheet, parsed)| {
                (0i32..)
                    .zip(parsed.iter())
                    .filter(move |(_, (node, _))| any_node(node, is_one))
                    .map(move |(formula, _)| (sheet, formula))
            })
            .collect()
    }

    // `None` when a position reads a cell of `unsettled`.
    fn area_given(
        &mut self,
        range: &RangeToIndex,
        (sheet, row, column): CellKey,
        unsettled: &CellSet,
        room: &mut usize,
    ) -> Option<CellArea> {
        if !spend(room, 1) {
            return None;
        }
        for area in &range.read_by_positions {
            if !spend(room, area.count()) {
                return None;
            }
            let is_unsettled = if area.count() < unsettled.len() {
                area.cells().any(|cell| unsettled.contains(cell))
            } else {
                unsettled.has_any_in(area)
            };
            if is_unsettled {
                return None;
            }
        }
        let [left, right] = &range.ends;
        let at = CellReferenceIndex { sheet, row, column };
        match self.range_between(left, right, at) {
            CalcResult::Range { left, right } => Some(CellArea {
                sheet: left.sheet,
                first: (left.row, left.column),
                last: (right.row, right.column),
            }),
            _ => None,
        }
    }

    fn holds_no_number(&self, circle: &[CellKey]) -> bool {
        let Some(opened) = &self.opened_values else {
            return false;
        };
        let is_none = |key: &CellKey| {
            self.cell_at(*key)
                .is_some_and(|cell| opened.is_zero_or_missing(*key, cell))
        };
        !circle.is_empty() && circle.iter().all(is_none)
    }

    // Each cell of the circles as it was in the file. A circle that lacks the value of a cell is
    // left out whole: the others would not go with what it gives.
    fn cells_as_opened(&self, circles: Vec<Vec<CellKey>>) -> Vec<(CellKey, Cell)> {
        let Some(opened) = &self.opened_values else {
            return Vec::new();
        };
        circles
            .into_iter()
            .filter_map(|circle| {
                circle
                    .into_iter()
                    .map(|key| Some((key, self.cell_as_opened(opened, key)?)))
                    .collect::<Option<Vec<_>>>()
            })
            .flatten()
            .collect()
    }

    fn cell_as_opened(&self, opened: &OpenedValues, key: CellKey) -> Option<Cell> {
        let (sheet, row, column) = key;
        let mut cell = self
            .workbook
            .worksheets
            .get(sheet as usize)?
            .cell(row, column)?
            .clone();
        let value = opened.value_of(key, &cell)?.into_circular()?;
        *cell.formula_value_mut()? = value;
        Some(cell)
    }

    fn cell_at(&self, (sheet, row, column): CellKey) -> Option<&Cell> {
        let worksheet = self.workbook.worksheets.get(sheet as usize)?;
        worksheet.sheet_data.get(row, column)
    }

    pub(crate) fn holds_circular_value(&self, cell: CellKey) -> bool {
        self.cell_at(cell).is_some_and(Cell::is_circular_value)
    }

    /// Every cell that keeps its value as part of a circle.
    pub(crate) fn circular_values(&self) -> Vec<CellKey> {
        self.cells_that(Cell::is_circular_value)
    }

    fn cells_that(&self, is_one: impl Fn(&Cell) -> bool) -> Vec<CellKey> {
        let is_one = &is_one;
        (0u32..)
            .zip(&self.workbook.worksheets)
            .flat_map(move |(sheet, worksheet)| {
                let cells = worksheet.sheet_data.iter();
                cells
                    .filter(move |(_, _, cell)| is_one(cell))
                    .map(move |(row, column, _)| (sheet, row, column))
            })
            .collect()
    }

    /// The cells that keep their value as part of a circle and are among `edits` or read any of
    /// them, or a volatile formula, through any others.
    pub(crate) fn circular_values_reached(&self, edits: &Edits) -> Vec<CellKey> {
        if !self.keeps_circles {
            return Vec::new();
        }
        let built;
        let dependencies = match self.dependencies.as_deref() {
            Some(dependencies) => dependencies,
            None => {
                built = self.build_dependencies();
                &built
            }
        };
        let Some(reached) = dependencies.index.affected_by(
            &edits.cells,
            &edits.areas,
            &edits.sheets_with_rows_shown_or_hidden,
        ) else {
            return self.circular_values();
        };
        let mut cells = self.formulas_among(&reached);
        // Only the evaluation tells the cells an array will spill into, and what reads them.
        if self.may_change_spills(dependencies, edits, &cells, reached.areas()) {
            return self.circular_values();
        }
        cells.retain(|cell| self.holds_circular_value(*cell));
        cells.sort_unstable();
        cells
    }

    /// The cells that keep their value as part of a circle and may give another once a sheet is
    /// added, renamed, moved or, when it is `deleted`, gone.
    pub(crate) fn circular_values_sheets_reach(&self, deleted: Option<u32>) -> Vec<CellKey> {
        if !self.keeps_circles {
            return Vec::new();
        }
        let areas = deleted.map(|sheet| CellArea {
            sheet,
            first: (1, 1),
            last: (LAST_ROW, LAST_COLUMN),
        });
        self.circular_values_reached(&Edits {
            cells: self.cells_whose_formula(&|node| {
                depends_on_the_sheets(node, &self.parsed_defined_names)
            }),
            areas: areas.into_iter().collect(),
            ..Edits::default()
        })
    }

    /// The cells that keep their value as part of a circle and may give another once the rows or
    /// columns are edited. None for an edit that is refused.
    pub(crate) fn circular_values_lines_reach(&self, edit: &LineEdit) -> Vec<CellKey> {
        if !self.keeps_circles {
            return Vec::new();
        }
        match self.plan_line_edit(edit, self.table_moves.as_ref()) {
            // An array the edit moves can spill otherwise.
            Ok(_) if self.has_spills_on(edit.sheet) => self.circular_values(),
            Ok(plan) => self.circular_values_reached(&Edits {
                cells: plan.other_values,
                ..Edits::default()
            }),
            Err(_) => Vec::new(),
        }
    }

    /// The cells whose formula reads any of the names, given in lower case, or a name that may
    /// read others.
    pub(crate) fn cells_reading_names(&self, names: &[String]) -> Vec<CellKey> {
        let is_named = |name: &str| names.contains(&name.to_lowercase());
        self.cells_whose_formula(&|node| {
            any_node(node, &|node| match node {
                Node::DefinedNameKind((name, _, formula)) => {
                    is_named(name) || may_read_a_name(formula)
                }
                Node::NamedVariableKind { name, .. } => is_named(name),
                Node::NamedFunctionKind { .. } => true,
                _ => false,
            })
        })
    }

    // Without those that keep the value of a file for another reason, which nothing changes.
    fn cells_whose_formula(&self, is_one: &dyn Fn(&Node) -> bool) -> Vec<CellKey> {
        let formulas: Vec<(u32, Vec<i32>)> = (0u32..)
            .zip(&self.parsed_formulas)
            .map(|(sheet, parsed)| {
                let found = (0..)
                    .zip(parsed.iter())
                    .filter(|(_, (node, _))| is_one(node))
                    .map(|(index, _)| index)
                    .collect();
                (sheet, found)
            })
            .collect();
        let mut cells = self.cells_with_formulas(&formulas);
        cells.retain(|cell| self.formula_node(*cell).is_some());
        cells
    }

    /// Leaves the cells that keep their value as part of a circle to the evaluation, giving each
    /// as it was and as it is.
    pub(crate) fn release_circular_values(
        &mut self,
        cells: Vec<CellKey>,
    ) -> Vec<(CellKey, Cell, Cell)> {
        let mut released = Vec::with_capacity(cells.len());
        for (sheet, row, column) in cells {
            let worksheet = self.workbook.worksheets.get_mut(sheet as usize);
            let cell = worksheet.and_then(|worksheet| worksheet.sheet_data.get_mut(row, column));
            if let Some(cell) = cell {
                let old = cell.clone();
                if let Some(value) = cell.formula_value_mut() {
                    value.thaw();
                }
                released.push(((sheet, row, column), old, cell.clone()));
            }
        }
        released
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::test::util::new_empty_model;

    // Followed without recursion, and each cell once: a longer ring takes as much more time.
    #[test]
    fn a_ring_of_very_many_cells_is_one_circle() {
        const ROWS: i32 = 300_000;
        let mut model = new_empty_model();
        model._set("A1", &format!("=A{ROWS}"));
        model._set("A2", "=A1+1");
        model._set("B1", "=A7");
        let data = &mut model.workbook.worksheets[0].sheet_data;
        let below = data.get(2, 1).unwrap().clone();
        for row in 3..=ROWS {
            data.insert(row, 1, below.clone());
        }
        let index = model.build_dependencies().index;
        let circles = circles_with(&index, &[(0, 1, 1)], &CellsRead::default()).unwrap();
        assert_eq!(circles.len(), 1);
        assert_eq!(circles[0].len(), ROWS as usize);
        assert!(!circles[0].contains(&(0, 1, 2)));
        // One a circle leads to is not one of the circles asked for.
        let others = circles_with(&index, &[(0, 1, 2)], &CellsRead::default());
        assert!(others.unwrap().is_empty());
    }

    // Each range, each cell its position could read, stored or not, and each area kept.
    #[test]
    fn the_ranges_to_index_are_told_up_to_their_room() {
        let whole_column = LAST_ROW as usize;
        for (total, cost) in [
            ("=SUM(A1:INDEX(C1:C3,F1))", 1 + 1 + 2),
            ("=SUM(A1:INDEX(C1:C3,1+SUM(Z:Z)*0))", 1 + whole_column + 2),
            ("=SUM(A1:INDEX(C1:C3,1),E1,E2,E3)", 1 + 4),
        ] {
            let mut model = new_empty_model();
            model._set("A1", "=D1+D9");
            model._set("D1", total);
            model._set("D9", &total.replace("C1:C3", "$C$1:$C$3"));
            model._set("F1", "1");
            model.evaluate_indexed();
            let circle = [vec![(0, 1, 1), (0, 1, 4), (0, 9, 4)]];
            assert!(model.read_through_index(&circle, cost - 1).is_empty());
            let read = model.read_through_index(&circle, 2 * cost - 1);
            assert_eq!(read.len(), 1, "{total}");
            let areas = &read[&(0, 1, 4)];
            assert!(areas.iter().any(|area| area.contains((0, 1, 3))));
            assert!(!areas.iter().any(|area| area.contains((0, 2, 3))));
            assert_eq!(model.read_through_index(&circle, 2 * cost).len(), 2);
        }
    }

    fn text_cell(length: usize) -> Cell {
        Cell::CellFormula {
            f: 0,
            s: 0,
            v: FormulaValue::Text("x".repeat(length)),
        }
    }

    #[test]
    fn the_values_of_the_file_are_kept_up_to_their_room() {
        let (cell, evaluated) = (text_cell(10), text_cell(0));
        let mut opened = OpenedValues::within(2 * OPENED_VALUE_BYTES + 20);
        for row in 1..=2 {
            opened.keep((0, row, 1), &cell, Some(&evaluated));
            assert!(!opened.is_full);
            assert_eq!(
                opened.value_of((0, row, 1), &evaluated).as_ref(),
                cell.formula_value()
            );
        }
        // Same value, nothing to keep.
        opened.keep((0, 3, 1), &cell, Some(&cell));
        assert!(!opened.is_full);
        assert_eq!(
            opened.value_of((0, 3, 1), &cell).as_ref(),
            cell.formula_value()
        );

        opened.keep((0, 4, 1), &cell, Some(&evaluated));
        assert!(opened.is_full);
        assert_eq!(opened.value_of((0, 4, 1), &evaluated), None);
        // What is not known to have changed may have been turned away.
        assert_eq!(opened.value_of((0, 3, 1), &cell), None);
        assert!(opened.value_of((0, 1, 1), &evaluated).is_some());
    }
}

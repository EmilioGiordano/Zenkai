use crate::{
    cell::CellValue,
    cell_areas::{CellArea, CellSet},
    cell_hash::CellHashMap,
    criteria_ranges::CriteriaRanges,
    dependency_index::{CellKey, DependencyIndex},
    expressions::{parser::Node, token::Error, types::CellReferenceIndex},
    line_edit::LineEdit,
    model::{CellState, Model},
    types::{ArrayKind, Cell, FormulaValue},
    user_model::recalculation::Edits,
};

/// How the last recalculation of a [`Model`] was done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recalculation {
    /// Every formula of the workbook was evaluated.
    Full,
    /// Only the formulas the edits could change, and the volatile ones, were evaluated.
    Incremental,
}

// The (width, height) a dynamic formula's result had when the index was built.
pub(crate) struct Spill {
    anchor: CellKey,
    size: (i32, i32),
}

impl Spill {
    fn covers(&self, (sheet, row, column): CellKey) -> bool {
        let (anchor_sheet, anchor_row, anchor_column) = self.anchor;
        let (width, height) = self.size;
        sheet == anchor_sheet
            && (anchor_row..anchor_row.saturating_add(height)).contains(&row)
            && (anchor_column..anchor_column.saturating_add(width)).contains(&column)
    }

    fn meets(&self, area: &CellArea) -> bool {
        let (sheet, row, column) = self.anchor;
        let (width, height) = self.size;
        let spilled = CellArea {
            sheet,
            first: (row, column),
            last: (
                row.saturating_add(height - 1),
                column.saturating_add(width - 1),
            ),
        };
        spilled.common(area).is_some()
    }
}

// The most cells kept as reached again while being evaluated. A cell takes about 12 bytes
// in the set and the set at most doubles that, so this is about 3 MB; past it the
// workbook is evaluated in full after every edit, as when there was no index with cycles.
pub(crate) const MAX_CIRCULAR_CELLS: usize = 100_000;

pub(crate) fn circular_cells_fit(count: usize) -> bool {
    count <= MAX_CIRCULAR_CELLS
}

// The most cells kept as tainted by a cycle (12 bytes each, about 6 MB with the set's
// headroom). Past it, or past the walk limit, the edit is evaluated in full and the rebuild
// starts the set again, so a workbook whose cycle readers shrink gets incremental edits back.
pub(crate) const MAX_TAINTED_CELLS: usize = 250_000;

// The most checks made to find what the cells an edit changed, or those evaluated again over the
// circles of an opened file, change in the conditional formats. A check takes about 2 ns, so this
// is 0.1 s, a quarter of applying rules over 900,000 cells whole. Past it they are applied whole,
// as looking at each rule could take minutes.
pub(crate) const MAX_FORMATS_CHECKS: usize = 50_000_000;

enum Taint {
    Unknown,
    TooMany,
    Cells(CellSet),
}

pub(crate) struct Dependencies {
    pub(crate) index: DependencyIndex,
    spills: Vec<Spill>,
    // The cells a circular reference was found at when the index was built.
    pub(crate) circular: Vec<CellKey>,
    // Whether a cell keeps the value a file held for it as part of a circle.
    holds_circular_values: bool,
    // The cells and everything that reads them, worked out the first time an edit needs it.
    // An edit that gives a cell a formula may add readers, so it drops a known set; one that
    // only writes a value or clears a cell cannot, and the stale entries left by cleared
    // formulas only make the check more cautious. `TooMany` lasts until the index is rebuilt,
    // which the full evaluation it forces does at once.
    tainted: Taint,
}

// The index holds the cells that keep the value of a circle, for an edit to find those it changes.
fn is_left_out(cell: &Cell) -> bool {
    cell.is_cached_value() && !cell.is_circular_value()
}

fn reference((sheet, row, column): CellKey) -> CellReferenceIndex {
    CellReferenceIndex { sheet, row, column }
}

impl Model<'_> {
    pub(crate) fn evaluate_indexed(&mut self) {
        self.evaluate();
        // A model past the open budget is refused; indexing it would only cost more.
        if self.result_text.is_spent() {
            return;
        }
        if self.circular_hits != 0 {
            // Totals kept while a cell could read as #CIRC! are not worth trusting.
            self.criteria_ranges = CriteriaRanges::new();
        }
        if circular_cells_fit(self.circular_cells.len()) {
            let dependencies = self.build_dependencies();
            // The copy of a workbook, as goal seek takes, brings kept values with it.
            self.keeps_circles = dependencies.holds_circular_values;
            self.history_keeps_circles |= self.keeps_circles;
            self.dependencies = Some(Box::new(dependencies));
        }
    }

    // The result of a circular reference depends on the order formulas are visited in, so
    // an edit may only leave it alone if no cell it changes is, or reads, a cell the
    // cycle was found at, and if it cannot read one through a reference found at run time.
    fn edits_reach_cycles(
        dependencies: &mut Dependencies,
        edited: &Edits,
        dirty: &[CellKey],
        max_tainted: usize,
    ) -> bool {
        if dependencies.circular.is_empty() {
            return false;
        }
        if dependencies.index.has_reads_at_run_time() {
            return true;
        }
        if matches!(dependencies.tainted, Taint::Unknown) {
            dependencies.tainted = match dependencies
                .index
                .dependents_of(&dependencies.circular, max_tainted)
            {
                Some(cells) => Taint::Cells(cells),
                None => Taint::TooMany,
            };
        }
        let Taint::Cells(tainted) = &dependencies.tainted else {
            return true;
        };
        edited
            .cells
            .iter()
            .chain(dirty)
            .any(|cell| tainted.contains(*cell))
            || edited.areas.iter().any(|area| tainted.has_any_in(area))
    }

    /// Whether the values of the workbook are the last evaluation's and an edit that shifts
    /// rows or columns can carry what is known of them along. Spills are placed again, and the
    /// result of a cycle depends on the order its cells are in.
    pub(crate) fn can_shift_dependencies(&self, edit: &LineEdit) -> bool {
        edit.is_shift()
            && self.dependencies.as_ref().is_some_and(|dependencies| {
                dependencies.spills.is_empty() && dependencies.circular.is_empty()
            })
    }

    pub(crate) fn shift_dependencies(&mut self, edit: &LineEdit) {
        if let Some(dependencies) = &mut self.dependencies {
            dependencies.index.shift(edit);
        }
    }

    // Only valid when nothing but the content of the `edited` cells, and which rows of its
    // sheets are hidden, changed since the last evaluation; `UserModel` tracks that.
    pub(crate) fn evaluate_incremental(&mut self, edited: &Edits) {
        if let Some(changed) = self.evaluate_changed(edited) {
            self.update_formats(&changed, &edited.sheets_with_rows_shown_or_hidden);
        }
    }

    fn update_formats(&mut self, changed: &CellSet, sheets_with_rows_shown_or_hidden: &[u32]) {
        if self.formats_checks(changed) <= MAX_FORMATS_CHECKS {
            self.reevaluate_conditional_formatting(changed, sheets_with_rows_shown_or_hidden);
        } else {
            self.evaluate_conditional_formatting();
        }
    }

    // As `evaluate_incremental`, when the conditional formatting rules changed too.
    pub(crate) fn evaluate_incremental_with_every_rule(&mut self, edited: &Edits) {
        if self.evaluate_changed(edited).is_some() {
            self.evaluate_conditional_formatting();
        }
    }

    // Returns the cells that may have another value, and leaves the conditional formatting
    // rules to the caller. Falls back to `evaluate_indexed`, which applies every rule, and
    // returns None when there is no index, or an array, a spill or a circular reference is
    // involved.
    fn evaluate_changed(&mut self, edited: &Edits) -> Option<CellSet> {
        self.evaluation_milliseconds = crate::model::get_milliseconds_since_epoch();
        let Some(mut dependencies) = self.dependencies.take() else {
            self.evaluate_indexed();
            return None;
        };
        if self.edits_touch_spills(&dependencies.spills, edited) {
            self.evaluate_indexed();
            return None;
        }
        if dependencies.index.read_changed_names(self.names_read())
            && matches!(dependencies.tainted, Taint::Cells(_))
        {
            dependencies.tainted = Taint::Unknown;
        }
        for &cell in &edited.cells {
            dependencies.index.forget_flags(cell);
            if let Some(node) = self.formula_node(cell) {
                dependencies.index.add(cell, node, self.names_read());
                if matches!(dependencies.tainted, Taint::Cells(_)) {
                    dependencies.tainted = Taint::Unknown;
                }
            }
        }
        if !edited.areas.is_empty() {
            dependencies
                .index
                .make_room_for_runs(|area| self.formulas_in(area).next().is_some());
        }
        for area in &edited.areas {
            dependencies.index.forget_area(area);
            if matches!(dependencies.tainted, Taint::Cells(_)) {
                dependencies.tainted = Taint::Unknown;
            }
            let shared = self.formula_shared_over(area);
            let names = self.names_read();
            if shared.is_some_and(|node| dependencies.index.add_run(*area, node, names)) {
                continue;
            }
            for cell in self.formulas_in(area) {
                if let Some(node) = self.formula_node(cell) {
                    dependencies.index.add(cell, node, names);
                }
            }
        }
        dependencies.index.sort();

        // After the formulas edited were indexed again, so those calling SUBTOTAL now are in.
        let Some(affected) = dependencies.index.affected_by(
            &edited.cells,
            &edited.areas,
            &edited.sheets_with_rows_shown_or_hidden,
        ) else {
            self.evaluate_indexed();
            return None;
        };
        let dirty = self.formulas_to_evaluate(&affected);
        if self.computes_array(&dirty, affected.areas())
            || Self::edits_reach_cycles(&mut dependencies, edited, &dirty, MAX_TAINTED_CELLS)
        {
            self.evaluate_indexed();
            return None;
        }

        if !self.evaluate_only(&affected, &dirty) {
            self.evaluate_indexed();
            return None;
        }
        self.dependencies = Some(dependencies);
        self.last_recalculation = Recalculation::Incremental;
        Some(affected)
    }

    /// Evaluates again once the cells of the circles the last evaluation met hold the values of
    /// `restored`, as `evaluate_indexed` does. What cannot have read a circle is left as it is.
    pub(crate) fn evaluate_over_circles(&mut self, restored: &[CellKey], max_cells: usize) {
        match self.evaluate_readers_of_circles(restored, max_cells) {
            Some(changed) => self.update_formats(&changed, &[]),
            None => self.evaluate_indexed(),
        }
    }

    // None when only a full evaluation gives the values: with a spill, which the index does not
    // tell the readers of, a circle that was not restored, whose values depend on the order of the
    // evaluation, or more than `max_cells` to evaluate.
    fn evaluate_readers_of_circles(
        &mut self,
        restored: &[CellKey],
        max_cells: usize,
    ) -> Option<CellSet> {
        let mut dependencies = self.dependencies.take()?;
        let is_left = |cell: &CellKey| !self.holds_circular_value(*cell);
        if !dependencies.spills.is_empty() || dependencies.circular.iter().any(is_left) {
            return None;
        }
        // Volatile formulas included, as those are the ones that read what the index cannot tell.
        let affected = dependencies.index.affected_within(restored, max_cells)?;
        let dirty = self.formulas_to_evaluate(&affected);
        if self.computes_array(&dirty, affected.areas()) {
            return None;
        }
        self.circular_hits = 0;
        self.circular_cells.clear();
        if !self.evaluate_only(&affected, &dirty) || self.result_text.is_spent() {
            return None;
        }
        dependencies.circular.clear();
        dependencies.holds_circular_values = true;
        self.dependencies = Some(dependencies);
        Some(affected)
    }

    // In the order of a full evaluation, so recursion stays as shallow as there.
    fn formulas_to_evaluate(&self, affected: &CellSet) -> Vec<CellKey> {
        let mut dirty: Vec<CellKey> = affected.single_cells().iter().copied().collect();
        // Looking a million cells up in the order of the set misses the processor's cache.
        dirty.sort_unstable();
        dirty.retain(|cell| self.formula_node(*cell).is_some());
        if !affected.areas().is_empty() {
            for area in affected.areas() {
                dirty.extend(self.formulas_in(area));
            }
            dirty.sort_unstable();
        }
        dirty
    }

    // Evaluates `dirty`, the formulas of `affected`. False when a circle or an array turned up,
    // and then only a full evaluation gives the values.
    fn evaluate_only(&mut self, affected: &CellSet, dirty: &[CellKey]) -> bool {
        self.cells.reserve(dirty.len());
        self.cells
            .extend(dirty.iter().map(|cell| (*cell, CellState::Pending)));
        self.forget_name_cuts();
        self.clear_variable_stack();
        self.clear_lambdas();
        let circular_hits = self.circular_hits;
        self.criteria_ranges.start_incremental(
            affected,
            self.locale,
            self.workbook.settings.date_system,
        );
        self.lookup_indexes.start();
        self.range_totals.start();
        for cell in dirty {
            self.evaluate_cell(reference(*cell));
        }
        self.criteria_ranges.finish();
        self.lookup_indexes.finish();
        self.range_totals.finish();
        // A formula that now spills writes into cells nothing was watching.
        if self.circular_hits != circular_hits || self.computes_array(dirty, affected.areas()) {
            return false;
        }
        self.cells = CellHashMap::default();
        true
    }

    // What an index built now would hold and the one kept lacks: a formula missing there would
    // keep an old value. None when no index is kept.
    #[cfg(test)]
    pub(crate) fn missing_dependencies(&self) -> Option<Vec<String>> {
        let kept = &self.dependencies.as_ref()?.index;
        Some(kept.missing_from(&self.build_dependencies().index))
    }

    /// How the last evaluation was done.
    pub fn last_recalculation(&self) -> Recalculation {
        self.last_recalculation
    }

    /// How many times every formula was evaluated, since the model was created. An edit that
    /// leaves it alone did not evaluate in full, so it did not add or remove a spilled cell.
    pub fn full_evaluations(&self) -> u64 {
        self.full_evaluations
    }

    /// Whether the last full evaluation may have added or removed spilled cells on `sheet`,
    /// those of a formula it did not expect to spill included.
    pub fn may_have_spilled(&self, sheet: u32) -> bool {
        self.spill_cells.iter().any(|cell| cell.sheet == sheet)
    }

    /// How many times every conditional formatting rule was evaluated, since the model was
    /// created. An incremental evaluation that reaches only some rules leaves it alone.
    pub fn conditional_formatting_evaluations(&self) -> u64 {
        self.conditional_formatting_evaluations
    }

    /// How many SUMIF, SUMIFS, COUNTIF and COUNTIFS results were updated by what changed
    /// instead of reading their whole ranges again, since the model was created.
    pub fn criteria_deltas(&self) -> u64 {
        self.criteria_deltas
    }

    pub(crate) fn build_dependencies(&self) -> Dependencies {
        let mut index = DependencyIndex::new();
        let mut spills = Vec::new();
        let mut holds_circular_values = false;
        for (sheet, worksheet) in (0u32..).zip(&self.workbook.worksheets) {
            if worksheet.shared_formulas.is_empty() {
                continue;
            }
            for (row, column, cell) in worksheet.sheet_data.iter() {
                let key = (sheet, row, column);
                if let Some(node) = self.formula_node(key) {
                    index.add(key, node, self.names_read());
                }
                if cell.is_cached_value() {
                    holds_circular_values |= cell.is_circular_value();
                } else if self.may_spill(sheet, cell) {
                    if let Some(size) = cell.dynamic_range() {
                        spills.push(Spill { anchor: key, size });
                    }
                }
            }
        }
        index.sort();
        index.shrink_to_fit();
        let mut circular: Vec<CellKey> = self.circular_cells.iter().copied().collect();
        circular.sort_unstable();
        Dependencies {
            index,
            spills,
            circular,
            holds_circular_values,
            tainted: Taint::Unknown,
        }
    }

    pub(crate) fn formula_node(&self, (sheet, row, column): CellKey) -> Option<&Node> {
        let cell = self
            .workbook
            .worksheets
            .get(sheet as usize)?
            .cell(row, column)?;
        if is_left_out(cell) {
            return None;
        }
        let formula = cell.get_formula()?;
        self.parsed_formulas
            .get(sheet as usize)?
            .get(usize::try_from(formula).ok()?)
            .map(|(node, _)| node)
    }

    fn is_formula(&self, sheet: u32, cell: &Cell) -> bool {
        !is_left_out(cell)
            && cell.get_formula().is_some_and(|formula| {
                let formulas = self.parsed_formulas.get(sheet as usize);
                formulas.is_some_and(|formulas| (formula as usize) < formulas.len())
            })
    }

    pub(crate) fn formulas_in(&self, area: &CellArea) -> impl Iterator<Item = CellKey> + '_ {
        let sheet = area.sheet;
        self.cells_between(area)
            .filter(move |(_, _, cell)| self.is_formula(sheet, cell))
            .map(move |(row, column, _)| (sheet, row, column))
    }

    fn cells_between(&self, area: &CellArea) -> impl Iterator<Item = (i32, i32, &Cell)> + '_ {
        let (first, last) = (area.first, area.last);
        self.workbook
            .worksheets
            .get(area.sheet as usize)
            .into_iter()
            .flat_map(move |worksheet| worksheet.sheet_data.iter_between(first, last))
    }

    // Whether any of `formulas`, which holds those of `areas` too, is an array. The cells of an
    // area are walked, which is faster than looking each one up.
    fn computes_array(&self, formulas: &[CellKey], areas: &[CellArea]) -> bool {
        formulas.iter().any(|cell| {
            !areas.iter().any(|area| area.contains(*cell)) && self.is_array_formula(*cell)
        }) || areas.iter().any(|area| {
            self.cells_between(area).any(|(_, _, cell)| {
                self.is_formula(area.sheet, cell) && self.is_array(area.sheet, cell)
            })
        })
    }

    // The formula when every cell of `area` holds the same one, and gives one value.
    fn formula_shared_over(&self, area: &CellArea) -> Option<&Node> {
        let mut shared = None;
        let mut gives_one_value = false;
        let mut count = 0;
        for (_, _, cell) in self.cells_between(area) {
            let formula = match cell {
                Cell::CellFormula { f, .. } => *f,
                Cell::ArrayFormula(array) => {
                    let is_blocked =
                        matches!(&array.v, FormulaValue::Error(error) if error.ei == Error::SPILL);
                    if array.kind != ArrayKind::Dynamic || array.r != (1, 1) || is_blocked {
                        return None;
                    }
                    // The rest depends on the formula alone, so it is asked for one cell.
                    if !gives_one_value && self.may_spill(area.sheet, cell) {
                        return None;
                    }
                    gives_one_value = true;
                    array.f
                }
                _ => return None,
            };
            if cell.is_cached_value() || *shared.get_or_insert(formula) != formula {
                return None;
            }
            count += 1;
        }
        if count != area.count() {
            return None;
        }
        let formulas = self.parsed_formulas.get(area.sheet as usize)?;
        formulas
            .get(usize::try_from(shared?).ok()?)
            .map(|(node, _)| node)
    }

    fn is_array_formula(&self, (sheet, row, column): CellKey) -> bool {
        self.workbook
            .worksheets
            .get(sheet as usize)
            .and_then(|worksheet| worksheet.cell(row, column))
            .is_some_and(|cell| self.is_array(sheet, cell))
    }

    // Includes a dynamic formula whose result fits in its own cell: a full evaluation
    // visits dynamic formulas first, so cells reading one that just became blocked get
    // `#SPILL!` there and its first value here. One known to give a single value is left out.
    fn is_array(&self, sheet: u32, cell: &Cell) -> bool {
        match cell {
            Cell::ArrayFormula(array) => {
                array.kind == ArrayKind::Cse || self.may_spill(sheet, cell)
            }
            Cell::SpillCell(_) => true,
            _ => false,
        }
    }

    fn spill_size(&self, (sheet, row, column): CellKey) -> Option<(i32, i32)> {
        match self
            .workbook
            .worksheets
            .get(sheet as usize)
            .and_then(|worksheet| worksheet.cell(row, column))
        {
            Some(cell) => cell.dynamic_range(),
            _ => None,
        }
    }

    /// Whether `edited`, that reach `formulas` and those of `areas`, may change what a spill
    /// covers or holds.
    pub(crate) fn may_change_spills(
        &self,
        dependencies: &Dependencies,
        edited: &Edits,
        formulas: &[CellKey],
        areas: &[CellArea],
    ) -> bool {
        self.edits_touch_spills(&dependencies.spills, edited)
            || self.computes_array(formulas, areas)
    }

    pub(crate) fn has_spills_on(&self, sheet: u32) -> bool {
        self.workbook
            .worksheets
            .get(sheet as usize)
            .is_some_and(|worksheet| {
                let mut cells = worksheet.sheet_data.iter();
                cells.any(|(_, _, cell)| !cell.is_cached_value() && self.may_spill(sheet, cell))
            })
    }

    // Whether the edits may grow, shrink, block or unblock a spill.
    fn edits_touch_spills(&self, spills: &[Spill], edited: &Edits) -> bool {
        let blocked = |anchor: CellKey| {
            matches!(
                self.get_cell_value_by_index(anchor.0, anchor.1, anchor.2),
                Ok(CellValue::String(value)) if value == "#SPILL!"
            )
        };
        spills.iter().any(|spill| {
            blocked(spill.anchor)
                || self.spill_size(spill.anchor) != Some(spill.size)
                || edited.cells.iter().any(|cell| spill.covers(*cell))
                || edited.areas.iter().any(|area| spill.meets(area))
        }) || edited.cells.iter().any(|cell| self.is_array_formula(*cell))
            || edited.areas.iter().any(|area| {
                self.cells_between(area)
                    .any(|(_, _, cell)| self.is_array(area.sheet, cell))
            })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{CellArea, CellValue, Edits, Model, Recalculation, Taint};
    use crate::cell_areas::MAX_AREAS;
    use crate::expressions::types::Area;
    use crate::UserModel;

    #[test]
    fn too_many_tainted_cells_stay_remembered_until_the_index_is_rebuilt() {
        let mut user_model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        user_model.set_user_input(0, 1, 1, "1").unwrap();
        user_model.set_user_input(0, 1, 4, "=C1*2").unwrap();
        user_model.set_user_input(0, 1, 3, "=C2+1").unwrap();
        user_model.set_user_input(0, 2, 3, "=C1+1").unwrap();
        let model = user_model.get_model();
        let mut dependencies = model.build_dependencies();
        assert!(!dependencies.circular.is_empty());
        let away_from_the_cycle = Edits {
            cells: vec![(0, 1, 1)],
            ..Edits::default()
        };

        // The cycle and D1 are 3 cells or more, so a cap of 1 overflows.
        assert!(Model::edits_reach_cycles(
            &mut dependencies,
            &away_from_the_cycle,
            &[],
            1
        ));
        assert!(matches!(dependencies.tainted, Taint::TooMany));

        // Remembered: an edit away from the cycle is still evaluated in full, even with room.
        assert!(Model::edits_reach_cycles(
            &mut dependencies,
            &away_from_the_cycle,
            &[],
            usize::MAX
        ));
        assert!(matches!(dependencies.tainted, Taint::TooMany));

        let mut rebuilt = model.build_dependencies();
        assert!(!Model::edits_reach_cycles(
            &mut rebuilt,
            &away_from_the_cycle,
            &[],
            usize::MAX
        ));
        assert!(matches!(rebuilt.tainted, Taint::Cells(_)));
    }

    #[test]
    fn fills_that_were_cleared_leave_their_place_to_others() {
        let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        let area = |column, width, row, height| Area {
            sheet: 0,
            row,
            column,
            width,
            height,
        };
        let most = MAX_AREAS as i32;
        let run_areas = |model: &UserModel| {
            let dependencies = model.get_model().dependencies.as_ref();
            dependencies.unwrap().index.run_areas()
        };
        let fill = |model: &mut UserModel, column| {
            model.set_user_input(0, 1, column, "=$A1").unwrap();
            let filled = area(column, 1, 2, 5);
            assert!(model.fill_formula((1, column), &filled).unwrap());
            CellArea::of(&filled).unwrap()
        };
        for column in 2..most + 2 {
            fill(&mut model, column);
        }
        assert_eq!(run_areas(&model).len(), MAX_AREAS);
        // All but the first, which has to stay.
        model
            .range_clear_contents(&area(3, most - 1, 1, 6))
            .unwrap();
        let next = fill(&mut model, most + 2);
        let first = CellArea::of(&area(2, 1, 2, 5)).unwrap();
        assert_eq!(run_areas(&model), [first, next]);
        model.set_user_input(0, 4, 1, "7").unwrap();
        for column in [2, most + 2] {
            assert_eq!(
                model.get_formatted_cell_value(0, 4, column),
                Ok("7".to_string())
            );
        }
    }

    // Showing or hiding rows only starts the walk at the formulas calling SUBTOTAL: indexing
    // them again, as an edit does, would also work out again what a cycle reaches.
    #[test]
    fn showing_or_hiding_rows_indexes_no_formula_again() {
        let mut user_model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        user_model.set_user_input(0, 1, 3, "=C2+1").unwrap();
        user_model.set_user_input(0, 2, 3, "=C1+1").unwrap();
        for row in 1..=8 {
            user_model
                .set_user_input(0, row, 1, &row.to_string())
                .unwrap();
            user_model
                .set_user_input(0, row, 2, &format!("=SUBTOTAL(109,A1:A{row})"))
                .unwrap();
        }
        // No evaluation puts it there, so it stays only while the set is not worked out again.
        let marker = (0, 1_000, 1_000);
        match &mut user_model.model.dependencies.as_mut().unwrap().tainted {
            Taint::Cells(cells) => cells.insert(marker),
            _ => panic!("the last edit worked out what the cycle reaches"),
        };

        user_model.set_rows_hidden(0, 2, 2, true).unwrap();

        let model = user_model.get_model();
        assert_eq!(model.last_recalculation(), Recalculation::Incremental);
        assert_eq!(
            model.get_cell_value_by_index(0, 8, 2),
            Ok(CellValue::Number(34.0))
        );
        match &model.dependencies.as_ref().unwrap().tainted {
            Taint::Cells(cells) => assert!(cells.contains(marker)),
            _ => panic!("what the cycle reaches was forgotten"),
        }
    }
}

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;

use crate::{
    dependency_index::{precedents_by_offset, CellKey, PrecedentRect},
    expressions::{
        parser::Node,
        utils::{is_valid_column_number, is_valid_row},
    },
    model::{Model, ParsedDefinedName},
    name_dependencies::Names,
    types::Cell,
    user_model::{recalculation::PendingRecalculation, UserModel},
};

#[derive(Clone, Copy)]
struct Bounds {
    scanned_cells: usize,
    dependents: usize,
}

const BOUNDS: Bounds = Bounds {
    scanned_cells: 2_000_000,
    dependents: 100_000,
};

// What a defined name points at, resolved once per call: scope, then name.
type NameRects = HashMap<Option<u32>, HashMap<String, Option<PrecedentRect>>>;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Dependents {
    pub cells: Vec<(i32, i32)>,
    // The result was cut at a bound, so some dependents are missing.
    pub truncated: bool,
}

enum FormulaFilter {
    Unanalyzed,
    Never,
    Boxes(Vec<(i32, i32, i32, i32)>),
    AlwaysCheck,
}

fn resolve_coord(absolute: bool, value: i32, origin: i32) -> i32 {
    if absolute {
        value
    } else {
        value.saturating_add(origin)
    }
}

fn analyze_formula(node: &Node, target: CellKey) -> FormulaFilter {
    let Some(precedents) = precedents_by_offset(node, (target.0, 1, 1), Names::untold()) else {
        return FormulaFilter::AlwaysCheck;
    };
    let mut boxes = Vec::new();
    for precedent in &precedents {
        if let Some(area) = precedent.readers_of(target, (1, 1)) {
            boxes.push(area);
        }
    }
    if boxes.is_empty() {
        FormulaFilter::Never
    } else {
        FormulaFilter::Boxes(boxes)
    }
}

impl Model<'_> {
    pub fn direct_precedents(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Vec<(u32, i32, i32, i32, i32)> {
        let Some(node) = self.parsed_formula_node(sheet, row, column) else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        let mut precedents = Vec::new();
        let mut names = NameRects::new();
        self.for_each_precedent_rect(node, row, column, &mut names, |rect| {
            if seen.insert(rect) {
                precedents.push(rect);
            }
            ControlFlow::Continue(())
        });
        precedents
    }

    fn direct_dependents_within(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
        bounds: Bounds,
    ) -> Dependents {
        if !self.valid_cell(sheet, row, column) {
            return Dependents::default();
        }
        // Unknown-function formulas are excluded from the dependency index so their cached
        // values are not overwritten; fall back to scanning formulas when any are present.
        if self.unknown_functions.is_empty() {
            if let Some(dependencies) = self.dependencies.as_deref() {
                let target = (sheet, row, column);
                let mut candidates = Vec::new();
                dependencies
                    .index
                    .direct_dependents_on_sheet(target, sheet, &mut |pos| {
                        candidates.push(pos);
                    });
                candidates.sort_unstable();
                candidates.dedup();
                let mut names = NameRects::new();
                let mut found = Dependents::default();
                for (cell_row, cell_col) in candidates {
                    if self.cell_references_target(sheet, cell_row, cell_col, target, &mut names) {
                        if found.cells.len() >= bounds.dependents {
                            found.truncated = true;
                            break;
                        }
                        found.cells.push((cell_row, cell_col));
                    }
                }
                return found;
            }
        }
        self.scan_direct_dependents_within(sheet, row, column, bounds)
    }

    fn scan_direct_dependents_within(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
        bounds: Bounds,
    ) -> Dependents {
        if !self.valid_cell(sheet, row, column) {
            return Dependents::default();
        }
        let Ok(worksheet) = self.workbook.worksheet(sheet) else {
            return Dependents::default();
        };
        let Some(parsed_sheet) = self.parsed_formulas.get(sheet as usize) else {
            return Dependents::default();
        };
        if worksheet.shared_formulas.is_empty() || parsed_sheet.is_empty() {
            return Dependents::default();
        }
        let target = (sheet, row, column);
        let mut filters: Vec<FormulaFilter> = (0..parsed_sheet.len())
            .map(|_| FormulaFilter::Unanalyzed)
            .collect();
        let mut names = NameRects::new();
        let mut found = Dependents::default();
        let mut scanned = 0usize;
        'scan: for cell_row in worksheet.sheet_data.rows_sorted() {
            for (cell_col, cell) in worksheet.sheet_data.row_cells(cell_row) {
                scanned += 1;
                if scanned > bounds.scanned_cells {
                    found.truncated = true;
                    break 'scan;
                }
                let Some(formula_index) = cell.get_formula() else {
                    continue;
                };
                let Ok(index) = usize::try_from(formula_index) else {
                    continue;
                };
                let Some((node, _)) = parsed_sheet.get(index) else {
                    continue;
                };
                if matches!(filters[index], FormulaFilter::Unanalyzed) {
                    filters[index] = analyze_formula(node, target);
                }
                let should_check = match &filters[index] {
                    FormulaFilter::Unanalyzed | FormulaFilter::Never => false,
                    FormulaFilter::AlwaysCheck => true,
                    FormulaFilter::Boxes(boxes) => boxes.iter().any(|&(r1, c1, r2, c2)| {
                        (r1..=r2).contains(&cell_row) && (c1..=c2).contains(&cell_col)
                    }),
                };
                if should_check
                    && self.node_references_cell(node, cell_row, cell_col, target, &mut names)
                {
                    if found.cells.len() >= bounds.dependents {
                        found.truncated = true;
                        break 'scan;
                    }
                    found.cells.push((cell_row, cell_col));
                }
            }
        }
        found
    }

    fn valid_cell(&self, sheet: u32, row: i32, column: i32) -> bool {
        (sheet as usize) < self.workbook.worksheets.len()
            && is_valid_row(row)
            && is_valid_column_number(column)
    }

    fn valid_rect(
        &self,
        sheet: u32,
        first_row: i32,
        first_column: i32,
        last_row: i32,
        last_column: i32,
    ) -> bool {
        (sheet as usize) < self.workbook.worksheets.len()
            && is_valid_row(first_row)
            && is_valid_row(last_row)
            && is_valid_column_number(first_column)
            && is_valid_column_number(last_column)
    }

    pub(crate) fn parsed_formula_node(&self, sheet: u32, row: i32, column: i32) -> Option<&Node> {
        let cell = self
            .workbook
            .worksheets
            .get(sheet as usize)?
            .cell(row, column)?;
        let formula = cell.get_formula()?;
        self.parsed_formulas
            .get(sheet as usize)?
            .get(usize::try_from(formula).ok()?)
            .map(|(node, _)| node)
    }

    fn cell_references_target(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
        target: CellKey,
        names: &mut NameRects,
    ) -> bool {
        let Some(node) = self.parsed_formula_node(sheet, row, column) else {
            return false;
        };
        self.node_references_cell(node, row, column, target, names)
    }

    fn node_references_cell(
        &self,
        node: &Node,
        origin_row: i32,
        origin_column: i32,
        target: CellKey,
        names: &mut NameRects,
    ) -> bool {
        let (target_sheet, target_row, target_column) = target;
        let mut found = false;
        self.for_each_precedent_rect(
            node,
            origin_row,
            origin_column,
            names,
            |(s, r1, c1, r2, c2)| {
                if s == target_sheet
                    && (r1..=r2).contains(&target_row)
                    && (c1..=c2).contains(&target_column)
                {
                    found = true;
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        );
        found
    }

    fn defined_name_rect(&self, name: &str, scope: Option<u32>) -> Option<PrecedentRect> {
        match self.get_parsed_defined_name(name, scope) {
            Ok(Some(ParsedDefinedName::CellReference(cell_ref))) => {
                let (sheet, row, column) = (cell_ref.sheet, cell_ref.row, cell_ref.column);
                self.valid_rect(sheet, row, column, row, column)
                    .then_some((sheet, row, column, row, column))
            }
            Ok(Some(ParsedDefinedName::RangeReference(range)))
                if range.left.sheet == range.right.sheet =>
            {
                let first_row = range.left.row.min(range.right.row);
                let last_row = range.left.row.max(range.right.row);
                let first_col = range.left.column.min(range.right.column);
                let last_col = range.left.column.max(range.right.column);
                self.valid_rect(range.left.sheet, first_row, first_col, last_row, last_col)
                    .then_some((range.left.sheet, first_row, first_col, last_row, last_col))
            }
            _ => None,
        }
    }

    // The whole spill of `A1#` as it is now, the same extent the evaluation uses.
    fn spilled_rect(
        &self,
        anchor: &Node,
        origin_row: i32,
        origin_column: i32,
    ) -> Option<PrecedentRect> {
        let Node::ReferenceKind {
            sheet_index,
            absolute_row,
            absolute_column,
            row,
            column,
            ..
        } = anchor.without_parentheses()
        else {
            return None;
        };
        let r = resolve_coord(*absolute_row, *row, origin_row);
        let c = resolve_coord(*absolute_column, *column, origin_column);
        if !self.valid_rect(*sheet_index, r, c, r, c) {
            return None;
        }
        let (width, height) = self
            .workbook
            .worksheet(*sheet_index)
            .ok()?
            .cell(r, c)
            .and_then(Cell::dynamic_range)?;
        let (last_row, last_col) = (r.checked_add(height - 1)?, c.checked_add(width - 1)?);
        self.valid_rect(*sheet_index, r, c, last_row, last_col)
            .then_some((*sheet_index, r, c, last_row, last_col))
    }

    fn for_each_precedent_rect(
        &self,
        root: &Node,
        origin_row: i32,
        origin_column: i32,
        names: &mut NameRects,
        mut visit: impl FnMut(PrecedentRect) -> ControlFlow<()>,
    ) {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            match node {
                Node::ReferenceKind {
                    sheet_index,
                    absolute_row,
                    absolute_column,
                    row,
                    column,
                    ..
                } => {
                    let r = resolve_coord(*absolute_row, *row, origin_row);
                    let c = resolve_coord(*absolute_column, *column, origin_column);
                    if self.valid_rect(*sheet_index, r, c, r, c)
                        && visit((*sheet_index, r, c, r, c)).is_break()
                    {
                        return;
                    }
                }
                Node::RangeKind {
                    sheet_index,
                    absolute_row1,
                    absolute_column1,
                    row1,
                    column1,
                    absolute_row2,
                    absolute_column2,
                    row2,
                    column2,
                    ..
                } => {
                    let r1 = resolve_coord(*absolute_row1, *row1, origin_row);
                    let c1 = resolve_coord(*absolute_column1, *column1, origin_column);
                    let r2 = resolve_coord(*absolute_row2, *row2, origin_row);
                    let c2 = resolve_coord(*absolute_column2, *column2, origin_column);
                    let first_row = r1.min(r2);
                    let last_row = r1.max(r2);
                    let first_col = c1.min(c2);
                    let last_col = c1.max(c2);
                    if self.valid_rect(*sheet_index, first_row, first_col, last_row, last_col)
                        && visit((*sheet_index, first_row, first_col, last_row, last_col))
                            .is_break()
                    {
                        return;
                    }
                }
                Node::DefinedNameKind((name, scope, _)) => {
                    let known = names
                        .get(scope)
                        .and_then(|by_name| by_name.get(name.as_str()))
                        .copied();
                    let rect = match known {
                        Some(rect) => rect,
                        None => {
                            let rect = self.defined_name_rect(name, *scope);
                            names.entry(*scope).or_default().insert(name.clone(), rect);
                            rect
                        }
                    };
                    if rect.is_some_and(|rect| visit(rect).is_break()) {
                        return;
                    }
                }
                Node::SpillRangeOperator { child } => {
                    match self.spilled_rect(child, origin_row, origin_column) {
                        Some(rect) => {
                            if visit(rect).is_break() {
                                return;
                            }
                        }
                        None => stack.push(child),
                    }
                }
                Node::OpRangeKind { left, right }
                | Node::OpConcatenateKind { left, right }
                | Node::OpSumKind { left, right, .. }
                | Node::OpProductKind { left, right, .. }
                | Node::OpPowerKind { left, right }
                | Node::CompareKind { left, right, .. } => {
                    stack.push(right);
                    stack.push(left);
                }
                Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
                    for arg in args.iter().rev() {
                        stack.push(arg);
                    }
                }
                Node::LambdaDefKind { body, .. } => {
                    stack.push(body);
                }
                Node::LambdaCallKind { lambda, args } => {
                    for arg in args.iter().rev() {
                        stack.push(arg);
                    }
                    stack.push(lambda);
                }
                Node::ImplicitIntersection { child, .. }
                | Node::ParenthesesKind { child }
                | Node::UnaryKind { right: child, .. } => {
                    stack.push(child);
                }
                Node::BooleanKind(_)
                | Node::NumberKind(_)
                | Node::StringKind(_)
                | Node::WrongReferenceKind { .. }
                | Node::WrongRangeKind { .. }
                | Node::ArrayKind(_)
                | Node::TableNameKind(_)
                | Node::NamedVariableKind { .. }
                | Node::ErrorKind(_)
                | Node::ParseErrorKind { .. }
                | Node::EmptyArgKind => {}
            }
        }
    }
}

impl UserModel<'_> {
    pub fn direct_precedents(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Vec<(u32, i32, i32, i32, i32)> {
        self.model.direct_precedents(sheet, row, column)
    }

    pub fn direct_dependents_on_sheet(&self, sheet: u32, row: i32, column: i32) -> Dependents {
        let index_current = matches!(
            &self.pending_recalculation,
            PendingRecalculation::Cells(edits) | PendingRecalculation::CellsAndRules(edits)
                if edits.has_no_cell()
        );
        if index_current {
            self.model
                .direct_dependents_within(sheet, row, column, BOUNDS)
        } else {
            self.model
                .scan_direct_dependents_within(sheet, row, column, BOUNDS)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{Bounds, BOUNDS};
    use crate::{types::FormulaValue, Model, UserModel};

    fn three_level_model() -> UserModel<'static> {
        let mut user_model = UserModel::new_empty("trace", "en", "UTC", "en").unwrap();
        user_model.new_sheet().unwrap();
        user_model.set_user_input(0, 1, 1, "10").unwrap();
        user_model.set_user_input(1, 1, 1, "5").unwrap();
        user_model.set_user_input(0, 1, 2, "=A1*2").unwrap();
        user_model.set_user_input(0, 1, 3, "=B1+Sheet2!A1").unwrap();
        user_model.set_user_input(0, 1, 4, "=SUM(B1:C1)").unwrap();
        user_model
    }

    fn column_of_dependents(count: i32) -> UserModel<'static> {
        let mut user_model = UserModel::new_empty("trace", "en", "UTC", "en").unwrap();
        user_model.set_user_input(0, 1, 1, "1").unwrap();
        for row in 1..=count {
            user_model.set_user_input(0, row, 2, "=$A$1+1").unwrap();
        }
        user_model
    }

    #[test]
    fn indexed_and_scan_dependents_match() {
        let mut user_model = three_level_model();
        assert!(user_model.model.dependencies.is_some());
        let found = user_model.direct_dependents_on_sheet(0, 1, 2);
        assert_eq!(found.cells, vec![(1, 3), (1, 4)]);
        assert!(!found.truncated);
        user_model.model.dependencies = None;
        let found = user_model.direct_dependents_on_sheet(0, 1, 2);
        assert_eq!(found.cells, vec![(1, 3), (1, 4)]);
        assert!(!found.truncated);
    }

    #[test]
    fn stale_dependency_index_entries_are_filtered_out() {
        let mut user_model = three_level_model();
        assert!(user_model.model.dependencies.is_some());
        user_model.set_user_input(0, 1, 3, "42").unwrap();
        assert!(user_model.model.dependencies.is_some());
        assert_eq!(
            user_model.direct_dependents_on_sheet(0, 1, 2).cells,
            vec![(1, 4)]
        );
    }

    #[test]
    fn indexed_dependents_report_when_the_bound_cut_them() {
        let user_model = column_of_dependents(5);
        assert!(user_model.model.dependencies.is_some());
        let bounds = Bounds {
            dependents: 3,
            ..BOUNDS
        };
        let cut = user_model.model.direct_dependents_within(0, 1, 1, bounds);
        assert_eq!(cut.cells, vec![(1, 2), (2, 2), (3, 2)]);
        assert!(cut.truncated);
        let exact = Bounds {
            dependents: 5,
            ..BOUNDS
        };
        let whole = user_model.model.direct_dependents_within(0, 1, 1, exact);
        assert_eq!(whole.cells.len(), 5);
        assert!(!whole.truncated);
    }

    #[test]
    fn scanned_dependents_report_both_bounds() {
        let mut user_model = column_of_dependents(5);
        user_model.model.dependencies = None;
        let few = Bounds {
            dependents: 3,
            ..BOUNDS
        };
        let cut = user_model.model.scan_direct_dependents_within(0, 1, 1, few);
        assert_eq!(cut.cells.len(), 3);
        assert!(cut.truncated);
        // Cells in the sheet: A1 and B1:B5.
        let short = Bounds {
            scanned_cells: 4,
            ..BOUNDS
        };
        let cut = user_model
            .model
            .scan_direct_dependents_within(0, 1, 1, short);
        assert_eq!(cut.cells.len(), 3);
        assert!(cut.truncated);
        let whole = user_model
            .model
            .scan_direct_dependents_within(0, 1, 1, BOUNDS);
        assert_eq!(whole.cells.len(), 5);
        assert!(!whole.truncated);
    }

    #[test]
    fn precedents_of_a_spill_reference_cover_the_whole_spill() {
        let mut user_model = UserModel::new_empty("trace", "en", "UTC", "en").unwrap();
        user_model.set_user_input(0, 1, 1, "=SEQUENCE(3)").unwrap();
        user_model.set_user_input(0, 1, 3, "=SUM(A1#)").unwrap();
        assert_eq!(user_model.direct_precedents(0, 1, 3), vec![(0, 1, 1, 3, 1)]);
    }

    #[test]
    fn a_formula_that_keeps_the_value_of_a_link_depends_on_the_cells_it_reads() {
        let mut seed = Model::new_empty("trace", "en", "UTC", "en").unwrap();
        for (row, column, text) in [
            (1, 3, "4"),
            (2, 3, "=C1*10"),
            (3, 1, "='[1]My Sheet'!A1*2+C1"),
        ] {
            seed.set_user_input(0, row, column, text.to_string())
                .unwrap();
        }
        let mut book = seed.workbook;
        let link = book.worksheets[0].sheet_data.get_mut(3, 1).unwrap();
        *link.formula_value_mut().unwrap() = FormulaValue::Number(7.0);
        let mut opened = Model::from_workbook(book, "en").unwrap();
        opened.evaluate_opened().unwrap();
        let mut user_model = UserModel::from_model(opened);
        user_model.set_user_input(0, 1, 5, "1").unwrap();
        assert!(user_model.model.dependencies.is_some());
        let dependents = |model: &UserModel| model.direct_dependents_on_sheet(0, 1, 3).cells;
        assert_eq!(dependents(&user_model), vec![(2, 3), (3, 1)]);

        // The link comes back by undoing in a model restored without it.
        user_model.set_user_input(0, 3, 1, "5").unwrap();
        let bytes = user_model.to_bytes_with_history().unwrap();
        let mut restored = UserModel::from_bytes_with_history(&bytes, "en").unwrap();
        assert_eq!(dependents(&restored), vec![(2, 3)]);
        restored.undo().unwrap();
        assert_eq!(restored.get_formatted_cell_value(0, 3, 1).unwrap(), "7");
        assert_eq!(dependents(&restored), vec![(2, 3), (3, 1)]);
    }

    #[test]
    fn a_defined_name_used_by_many_formulas_still_resolves() {
        let mut user_model = UserModel::new_empty("trace", "en", "UTC", "en").unwrap();
        user_model.set_user_input(0, 1, 1, "2").unwrap();
        user_model
            .new_defined_name("Rate", None, "Sheet1!$A$1")
            .unwrap();
        for row in 1..=4 {
            user_model.set_user_input(0, row, 2, "=Rate*2").unwrap();
        }
        assert_eq!(
            user_model.direct_dependents_on_sheet(0, 1, 1).cells,
            vec![(1, 2), (2, 2), (3, 2), (4, 2)]
        );
    }
}

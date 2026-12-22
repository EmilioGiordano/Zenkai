use std::collections::HashMap;

use bitcode::{Decode, Encode};

use crate::{
    cf_types::CfRule,
    expressions::{
        parser::{
            move_formula::{move_formula, moved_node, ref_is_in_area, MoveContext},
            static_analysis::run_static_analysis_on_node,
            stringify::to_rc_format,
            Node,
        },
        types::{Area, CellReferenceRC},
        utils,
    },
    language::get_default_language,
    locale::get_default_locale,
    model::Model,
    utils as common,
};

// ---------------------------------------------------------------------------
// sqref helpers
// ---------------------------------------------------------------------------

/// Updates a single sqref range part if both corners are fully inside the cut area.
fn cf_range_part_update_for_cut(part: &str, area: &Area, row_delta: i32, col_delta: i32) -> String {
    let upper = part.to_uppercase();
    let segs: Vec<&str> = upper.splitn(2, ':').collect();
    match segs.len() {
        1 => {
            if let Some(r) = utils::parse_reference_a1(segs[0]) {
                if ref_is_in_area(area.sheet, r.row, r.column, area) {
                    if let Some(c) = utils::number_to_column(r.column + col_delta) {
                        return format!("{}{}", c, r.row + row_delta);
                    }
                }
            }
            part.to_string()
        }
        2 => {
            if let (Some(r1), Some(r2)) = (
                utils::parse_reference_a1(segs[0]),
                utils::parse_reference_a1(segs[1]),
            ) {
                if ref_is_in_area(area.sheet, r1.row, r1.column, area)
                    && ref_is_in_area(area.sheet, r2.row, r2.column, area)
                {
                    if let (Some(c1), Some(c2)) = (
                        utils::number_to_column(r1.column + col_delta),
                        utils::number_to_column(r2.column + col_delta),
                    ) {
                        return format!(
                            "{}{}:{}{}",
                            c1,
                            r1.row + row_delta,
                            c2,
                            r2.row + row_delta
                        );
                    }
                }
            }
            part.to_string()
        }
        _ => part.to_string(),
    }
}

/// Maps a single CF sqref range part to the target location, intersecting with the copied area.
/// Returns `None` if the CF range part does not overlap the copy source.
fn map_cf_range_part_to_target(
    part: &str,
    src_r1: i32,
    src_c1: i32,
    src_r2: i32,
    src_c2: i32,
    tgt_row: i32,
    tgt_col: i32,
) -> Option<String> {
    let upper = part.to_uppercase();
    let segs: Vec<&str> = upper.splitn(2, ':').collect();
    let (rule_r1, rule_c1, rule_r2, rule_c2) = match segs.len() {
        1 => {
            let r = utils::parse_reference_a1(segs[0])?;
            (r.row, r.column, r.row, r.column)
        }
        2 => {
            let r1 = utils::parse_reference_a1(segs[0])?;
            let r2 = utils::parse_reference_a1(segs[1])?;
            (r1.row, r1.column, r2.row, r2.column)
        }
        _ => return None,
    };

    // Intersection with copy source
    let int_r1 = rule_r1.max(src_r1);
    let int_c1 = rule_c1.max(src_c1);
    let int_r2 = rule_r2.min(src_r2);
    let int_c2 = rule_c2.min(src_c2);
    if int_r1 > int_r2 || int_c1 > int_c2 {
        return None;
    }

    // Map intersection to target coordinates
    let new_r1 = tgt_row + (int_r1 - src_r1);
    let new_c1 = tgt_col + (int_c1 - src_c1);
    let new_r2 = tgt_row + (int_r2 - src_r1);
    let new_c2 = tgt_col + (int_c2 - src_c1);

    let c1 = utils::number_to_column(new_c1)?;
    let c2 = utils::number_to_column(new_c2)?;
    if new_r1 == new_r2 && new_c1 == new_c2 {
        Some(format!("{c1}{new_r1}"))
    } else {
        Some(format!("{c1}{new_r1}:{c2}{new_r2}"))
    }
}

/// Maps every part of a space-separated sqref string to the target location,
/// dropping parts that fall entirely outside the copy source.
pub(crate) fn map_cf_sqref_to_target(
    sqref: &str,
    src_r1: i32,
    src_c1: i32,
    src_r2: i32,
    src_c2: i32,
    tgt_row: i32,
    tgt_col: i32,
) -> String {
    sqref
        .split_whitespace()
        .filter_map(|p| {
            map_cf_range_part_to_target(p, src_r1, src_c1, src_r2, src_c2, tgt_row, tgt_col)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Updates every part of a space-separated sqref string for a cut operation.
fn cf_sqref_update_for_cut(sqref: &str, area: &Area, row_delta: i32, col_delta: i32) -> String {
    sqref
        .split_whitespace()
        .map(|p| cf_range_part_update_for_cut(p, area, row_delta, col_delta))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Returns the (row, column) of the top-left cell in a sqref string.
pub(crate) fn cf_sqref_anchor(sqref: &str) -> Option<(i32, i32)> {
    let part = sqref.split_whitespace().next()?;
    let upper = part.to_uppercase();
    let first = upper.split(':').next()?;
    let r = utils::parse_reference_a1(first)?;
    Some((r.row, r.column))
}

/// A formula cell a cut points at another shared formula of its sheet. They are only ever
/// added to, so the numbers stay good for undo and redo.
#[derive(Clone, Encode, Decode)]
pub(crate) struct FormulaChange {
    pub(crate) row: i32,
    pub(crate) column: i32,
    old: i32,
    new: i32,
}

impl FormulaChange {
    pub(crate) fn undone(&self) -> (i32, i32, i32) {
        (self.row, self.column, self.old)
    }

    pub(crate) fn redone(&self) -> (i32, i32, i32) {
        (self.row, self.column, self.new)
    }
}

// The formulas a cut changes in one sheet, worked out before anything is written.
#[derive(Default)]
struct CutPlan {
    added: Vec<(String, Node)>,
    changes: Vec<FormulaChange>,
}

// ---------------------------------------------------------------------------
// Model methods
// ---------------------------------------------------------------------------

impl<'a> Model<'a> {
    /// Points the formulas outside `area` that read cells inside it at where a cut moves them,
    /// and returns the cells it changed by sheet. A formula that reads none is left alone, and
    /// one that does keeps its cell's value, style and kind.
    pub(crate) fn move_formulas_reading_cut(
        &mut self,
        area: &Area,
        target_row: i32,
        target_column: i32,
    ) -> Result<Vec<(u32, Vec<FormulaChange>)>, String> {
        let row_delta = target_row - area.row;
        let column_delta = target_column - area.column;
        if row_delta == 0 && column_delta == 0 {
            return Ok(vec![]);
        }
        let mut moved = Vec::new();
        for (sheet, index) in (0u32..).zip(0..self.workbook.worksheets.len()) {
            let plan =
                self.plan_formulas_reading_cut(sheet, index, area, row_delta, column_delta)?;
            for (text, node) in plan.added {
                let static_result = run_static_analysis_on_node(&node);
                self.push_shared_formula(sheet, text, node, static_result)?;
            }
            if !plan.changes.is_empty() {
                self.set_formulas(sheet, plan.changes.iter().map(FormulaChange::redone))?;
                moved.push((sheet, plan.changes));
            }
        }
        Ok(moved)
    }

    fn plan_formulas_reading_cut(
        &self,
        sheet: u32,
        index: usize,
        area: &Area,
        row_delta: i32,
        column_delta: i32,
    ) -> Result<CutPlan, String> {
        let worksheet = &self.workbook.worksheets[index];
        let parsed = &self.parsed_formulas[index];
        let stored = &worksheet.shared_formulas;
        let mut plan = CutPlan::default();
        if stored.is_empty() {
            return Ok(plan);
        }
        let sheet_name = worksheet.get_name();
        let mut known: Option<HashMap<&str, i32>> = None;
        let mut added: HashMap<String, i32> = HashMap::new();
        for (row, column, cell) in worksheet.sheet_data.iter() {
            let Some(old) = cell.get_formula() else {
                continue;
            };
            if ref_is_in_area(sheet, row, column, area) {
                continue;
            }
            let node = usize::try_from(old).ok().and_then(|old| parsed.get(old));
            let Some((node, _)) = node else {
                continue;
            };
            let context = MoveContext {
                source_sheet_name: &sheet_name,
                row,
                column,
                area,
                target_sheet_name: &sheet_name,
                row_delta,
                column_delta,
            };
            let Some(node) = moved_node(node, &context) else {
                continue;
            };
            let text = to_rc_format(&node);
            let known = known.get_or_insert_with(|| {
                let mut known = HashMap::with_capacity(stored.len());
                for (index, text) in (0..).zip(stored) {
                    known.entry(text.as_str()).or_insert(index);
                }
                known
            });
            let new = match known.get(text.as_str()).or_else(|| added.get(&text)) {
                Some(new) => *new,
                None => {
                    let new = i32::try_from(stored.len() + plan.added.len())
                        .map_err(|_| "Too many formulas in the sheet".to_string())?;
                    added.insert(text.clone(), new);
                    plan.added.push((text, node));
                    new
                }
            };
            plan.changes.push(FormulaChange {
                row,
                column,
                old,
                new,
            });
        }
        Ok(plan)
    }

    /// Points each formula cell (row, column) of `sheet` at the shared formula given with it.
    pub(crate) fn set_formulas(
        &mut self,
        sheet: u32,
        formulas: impl Iterator<Item = (i32, i32, i32)>,
    ) -> Result<(), String> {
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        let stored = worksheet.shared_formulas.len();
        for (row, column, formula) in formulas {
            // A step can come from another client, whose formulas may be numbered otherwise.
            if !usize::try_from(formula).is_ok_and(|formula| formula < stored) {
                return Err("Unknown formula in a cut".to_string());
            }
            if let Some(cell) = worksheet.cell_mut(row, column) {
                cell.set_formula(formula);
            }
        }
        Ok(())
    }

    /// Returns updated formula strings for all defined names whose cell or range
    /// reference falls entirely inside `area`, after a cut-paste that moves `area`
    /// to (`target_row`, `target_column`).
    ///
    /// Returns `(name, scope_sheet_index, old_formula, new_formula)` for each
    /// defined name whose formula changed.
    pub(crate) fn get_defined_name_updates_for_cut(
        &self,
        area: &Area,
        target_row: i32,
        target_column: i32,
    ) -> Vec<(String, Option<u32>, String, String)> {
        let row_delta = target_row - area.row;
        let column_delta = target_column - area.column;
        if row_delta == 0 && column_delta == 0 {
            return vec![];
        }

        let names_with_scope = self.workbook.get_defined_names_with_scope();
        let mut updates = Vec::new();

        for (name, scope, formula) in names_with_scope {
            let parsed = common::ParsedReference::parse_reference_formula(
                None,
                &formula,
                self.locale,
                |n| self.get_sheet_index_by_name(n),
            );
            let Ok(parsed) = parsed else {
                continue; // LAMBDA or invalid — skip
            };

            let new_formula = match parsed {
                common::ParsedReference::CellReference(cell_ref) => {
                    if !ref_is_in_area(cell_ref.sheet, cell_ref.row, cell_ref.column, area) {
                        continue;
                    }
                    let new_row = cell_ref.row + row_delta;
                    let new_col = cell_ref.column + column_delta;
                    let sheet_name = utils::quote_name(
                        &self.workbook.worksheets[cell_ref.sheet as usize].get_name(),
                    );
                    let Some(col_str) = utils::number_to_column(new_col) else {
                        continue;
                    };
                    format!("{sheet_name}!${col_str}${new_row}")
                }
                common::ParsedReference::Range(left, right) => {
                    if !ref_is_in_area(left.sheet, left.row, left.column, area)
                        || !ref_is_in_area(right.sheet, right.row, right.column, area)
                    {
                        continue;
                    }
                    let new_row1 = left.row + row_delta;
                    let new_col1 = left.column + column_delta;
                    let new_row2 = right.row + row_delta;
                    let new_col2 = right.column + column_delta;
                    let sheet_name = utils::quote_name(
                        &self.workbook.worksheets[left.sheet as usize].get_name(),
                    );
                    let (Some(col1_str), Some(col2_str)) = (
                        utils::number_to_column(new_col1),
                        utils::number_to_column(new_col2),
                    ) else {
                        continue;
                    };
                    format!("{sheet_name}!${col1_str}${new_row1}:${col2_str}${new_row2}")
                }
            };

            if new_formula != formula {
                updates.push((name, scope, formula, new_formula));
            }
        }

        updates
    }

    /// Returns updated range strings and CF rules for all conditional formatting entries
    /// on `area.sheet` whose applied range or formula references land inside `area`,
    /// after a cut-paste that moves `area` to (`target_row`, `target_column`).
    ///
    /// Returns `(sheet, cf_idx, new_range, new_rule)` for each entry that changed.
    pub(crate) fn get_conditional_formatting_updates_for_cut(
        &mut self,
        area: &Area,
        target_row: i32,
        target_column: i32,
    ) -> Result<Vec<(u32, usize, String, CfRule)>, String> {
        let row_delta = target_row - area.row;
        let column_delta = target_column - area.column;
        if row_delta == 0 && column_delta == 0 {
            return Ok(vec![]);
        }

        let sheet = area.sheet;
        let sheet_name = self
            .workbook
            .worksheets
            .get(sheet as usize)
            .ok_or_else(|| format!("Sheet {sheet} not found"))?
            .get_name();

        // Phase 1 – collect CF data (immutable reads)
        let cf_entries: Vec<(String, CfRule)> = self.workbook.worksheets[sheet as usize]
            .conditional_formatting
            .iter()
            .map(|cf| (cf.range.clone(), cf.cf_rule.clone()))
            .collect();

        // Phase 2 – compute updates (may need &mut self.parser)
        let mut updates = Vec::new();
        for (cf_idx, (old_range, old_rule)) in cf_entries.into_iter().enumerate() {
            let new_range = cf_sqref_update_for_cut(&old_range, area, row_delta, column_delta);

            // Use the top-left cell of the CF range as the formula parse anchor.
            let anchor = cf_sqref_anchor(&old_range);
            let new_rule = if let Some((anchor_row, anchor_col)) = anchor {
                self.cf_rule_move_formulas(
                    old_rule.clone(),
                    &sheet_name,
                    anchor_row,
                    anchor_col,
                    area,
                    row_delta,
                    column_delta,
                )
            } else {
                old_rule.clone()
            };

            if new_range != old_range || new_rule != old_rule {
                updates.push((sheet, cf_idx, new_range, new_rule));
            }
        }

        Ok(updates)
    }

    /// Updates formula fields inside a `CfRule` using `move_formula`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cf_rule_move_formulas(
        &mut self,
        rule: CfRule,
        sheet_name: &str,
        anchor_row: i32,
        anchor_col: i32,
        area: &Area,
        row_delta: i32,
        col_delta: i32,
    ) -> CfRule {
        let mut move_f = |formula: &str| -> String {
            let trimmed = formula.trim();
            let has_eq = trimmed.starts_with('=');
            let body = if has_eq { &trimmed[1..] } else { trimmed };
            let cell_ref = CellReferenceRC {
                sheet: sheet_name.to_string(),
                row: anchor_row,
                column: anchor_col,
            };
            // CF formulas are stored internally in English.
            let node = self.parse_internal_formula(body, &cell_ref);
            let new_body = move_formula(
                &node,
                &MoveContext {
                    source_sheet_name: sheet_name,
                    row: anchor_row,
                    column: anchor_col,
                    area,
                    target_sheet_name: sheet_name,
                    row_delta,
                    column_delta: col_delta,
                },
                get_default_locale(),
                get_default_language(),
            );
            if has_eq {
                format!("={new_body}")
            } else {
                new_body
            }
        };

        match rule {
            CfRule::Formula {
                formula,
                dxf_id,
                stop_if_true,
            } => CfRule::Formula {
                formula: move_f(&formula),
                dxf_id,
                stop_if_true,
            },
            CfRule::CellIs {
                operator,
                formula,
                formula2,
                dxf_id,
                stop_if_true,
            } => CfRule::CellIs {
                operator,
                formula: move_f(&formula),
                formula2: formula2.as_deref().map(move_f),
                dxf_id,
                stop_if_true,
            },
            other => other,
        }
    }

    /// Returns CF rules to add when copy-pasting cells from `source_sheet`.
    ///
    /// For each CF rule on `source_sheet` that overlaps the copied rectangle
    /// (`src_row1..src_row2`, `src_col1..src_col2`), computes the intersection
    /// and maps it to the target location starting at (`tgt_row`, `tgt_col`).
    ///
    /// Returns `(new_range_sqref, cf_rule)` for each overlapping CF entry.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn get_cf_rules_to_copy(
        &self,
        source_sheet: u32,
        src_row1: i32,
        src_col1: i32,
        src_row2: i32,
        src_col2: i32,
        tgt_row: i32,
        tgt_col: i32,
    ) -> Vec<(String, CfRule)> {
        let ws = match self.workbook.worksheets.get(source_sheet as usize) {
            Some(ws) => ws,
            None => return vec![],
        };

        let mut results = Vec::new();
        for cf in &ws.conditional_formatting {
            let new_range = map_cf_sqref_to_target(
                &cf.range, src_row1, src_col1, src_row2, src_col2, tgt_row, tgt_col,
            );
            if !new_range.is_empty() {
                results.push((new_range, cf.cf_rule.clone()));
            }
        }
        results
    }
}

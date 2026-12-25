use std::collections::HashMap;

use bitcode::{Decode, Encode};

use crate::{
    cf_types::CfRule,
    expressions::{
        parser::{
            cut_range::{after_cut, AfterCut},
            move_formula::{moved_node, moved_whole_node, ref_is_in_area, MoveContext},
            static_analysis::run_static_analysis_on_node,
            stringify::{to_english_string, to_localized_string, to_rc_format},
            structured_reference::change_leaves,
            Node,
        },
        token::Error,
        types::{Area, CellReferenceRC},
        utils,
    },
    model::{Model, ParsedDefinedName},
    name_formulas::{is_relative, with_text_of},
    utils as common,
};

// The longest formula Excel takes, with its `=`.
const MAX_FORMULA_CHARS: usize = 8_192;

pub(crate) fn check_formula_length(text: &str) -> Result<(), String> {
    let chars = text.chars().count();
    if text.starts_with('=') && chars > MAX_FORMULA_CHARS {
        return Err(format!(
            "a formula has {chars} characters, more than the {MAX_FORMULA_CHARS} Excel allows"
        ));
    }
    Ok(())
}

// Names and rules keep their formulas with or without the `=`.
pub(crate) fn check_stored_length(formula: &str) -> Result<(), String> {
    let body = formula.strip_prefix('=').unwrap_or(formula);
    check_formula_length(&format!("={body}"))
}

pub(crate) fn check_rule_length(rule: &CfRule) -> Result<(), String> {
    match rule {
        CfRule::Formula { formula, .. } => check_stored_length(formula),
        CfRule::CellIs {
            formula, formula2, ..
        } => {
            check_stored_length(formula)?;
            formula2.as_deref().map_or(Ok(()), check_stored_length)
        }
        _ => Ok(()),
    }
}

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
    /// Points the formulas that read cells of `area` at `target`, where a cut moved them, and
    /// returns the cells it changed by sheet. What read cells of `target` that are overwritten
    /// loses them. A formula that reads neither is left alone, and one that does keeps its cell's
    /// value, style and kind. The cells already pasted in `target` are left alone too: pasting
    /// them moved their references.
    pub(crate) fn move_formulas_reading_cut(
        &mut self,
        area: &Area,
        target: &Area,
    ) -> Result<Vec<(u32, Vec<FormulaChange>)>, String> {
        if *target == *area {
            return Ok(vec![]);
        }
        // Every sheet is planned before the first is written, as a formula too long refuses the cut.
        let plans = (0u32..)
            .zip(0..self.workbook.worksheets.len())
            .map(|(sheet, index)| {
                let plan = self.plan_formulas_reading_cut(sheet, index, area, target)?;
                Ok((sheet, plan))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut moved = Vec::new();
        for (sheet, plan) in plans {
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
        target: &Area,
    ) -> Result<CutPlan, String> {
        let worksheet = &self.workbook.worksheets[index];
        let parsed = &self.parsed_formulas[index];
        let stored = &worksheet.shared_formulas;
        let mut plan = CutPlan::default();
        if stored.is_empty() {
            return Ok(plan);
        }
        let sheet_name = worksheet.get_name();
        let target_sheet_name = self.workbook.worksheet(target.sheet)?.get_name();
        let mut known: Option<HashMap<&str, i32>> = None;
        let mut added: HashMap<String, i32> = HashMap::new();
        for (row, column, cell) in worksheet.sheet_data.iter() {
            let Some(old) = cell.get_formula() else {
                continue;
            };
            if ref_is_in_area(sheet, row, column, area)
                || ref_is_in_area(sheet, row, column, target)
            {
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
                formula_moves: false,
                area,
                target_sheet: target.sheet,
                target_sheet_name: &target_sheet_name,
                row_delta: target.row - area.row,
                column_delta: target.column - area.column,
            };
            let Some(node) = moved_node(node, &context) else {
                continue;
            };
            let text = to_rc_format(&node);
            // The text shown is never four times as long as this one, so most need no second one.
            if text.len() > MAX_FORMULA_CHARS / 4 {
                let cell = CellReferenceRC {
                    sheet: sheet_name.clone(),
                    row,
                    column,
                };
                let shown = to_localized_string(&node, &cell, self.locale, self.language);
                check_formula_length(&format!("={shown}"))?;
            }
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

    /// Returns updated formula strings for all defined names of cells, or of a formula, that
    /// `after_cut` changes, after a cut-paste that moves `area` to `target`.
    ///
    /// Returns `(name, scope_sheet_index, old_formula, new_formula)` for each
    /// defined name whose formula changed.
    pub(crate) fn get_defined_name_updates_for_cut(
        &self,
        area: &Area,
        target: &Area,
    ) -> Result<Vec<(String, Option<u32>, String, String)>, String> {
        if *target == *area {
            return Ok(vec![]);
        }
        let row_delta = target.row - area.row;
        let column_delta = target.column - area.column;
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
                if let Some(moved) = self.name_formula_after_cut(&name, scope, area, target)? {
                    let moved = with_text_of(&formula, &moved, &self.defined_name_context());
                    updates.push((name, scope, formula, moved));
                }
                continue;
            };

            let (first, last, is_cell) = match parsed {
                common::ParsedReference::CellReference(cell) => (cell, cell, true),
                common::ParsedReference::Range(left, right) => (left, right, false),
            };
            let read = Area {
                sheet: first.sheet,
                row: first.row.min(last.row),
                column: first.column.min(last.column),
                width: (first.column - last.column).abs() + 1,
                height: (first.row - last.row).abs() + 1,
            };
            let reads = match after_cut(&read, area, target) {
                AfterCut::Stays => continue,
                AfterCut::Moves => Some(Area {
                    sheet: target.sheet,
                    row: read.row + row_delta,
                    column: read.column + column_delta,
                    ..read
                }),
                AfterCut::Becomes(reads) => Some(reads),
                AfterCut::Lost => None,
            };
            let new_formula = match reads {
                Some(reads) => {
                    let sheet = self.workbook.worksheet(reads.sheet)?.get_name();
                    let sheet = utils::quote_name(&sheet);
                    let (Some(first_column), Some(last_column)) = (
                        utils::number_to_column(reads.column),
                        utils::number_to_column(reads.column + reads.width - 1),
                    ) else {
                        continue;
                    };
                    let cell = format!("{sheet}!${first_column}${}", reads.row);
                    if is_cell {
                        cell
                    } else {
                        format!("{cell}:${last_column}${}", reads.row + reads.height - 1)
                    }
                }
                // Excel writes the sheet before it, a form the lexer does not read.
                None => Error::REF.to_string(),
            };

            if new_formula != formula {
                updates.push((name, scope, formula, new_formula));
            }
        }

        Ok(updates)
    }

    // None for a formula that stays as it is. Its relative references stay, as they read other
    // cells from each cell that uses the name.
    fn name_formula_after_cut(
        &self,
        name: &str,
        scope: Option<u32>,
        area: &Area,
        target: &Area,
    ) -> Result<Option<Node>, String> {
        let Ok(Some(ParsedDefinedName::Formula(formula))) =
            self.get_parsed_defined_name(name, scope)
        else {
            return Ok(None);
        };
        let context = self.defined_name_context();
        let cut = MoveContext {
            source_sheet_name: &context.sheet,
            row: context.row,
            column: context.column,
            formula_moves: false,
            area,
            target_sheet: target.sheet,
            target_sheet_name: &self.workbook.worksheet(target.sheet)?.get_name(),
            row_delta: target.row - area.row,
            column_delta: target.column - area.column,
        };
        let mut node = formula.node().clone();
        let mut has_moved = false;
        change_leaves(&mut node, &mut |leaf| {
            if is_relative(leaf) {
                return;
            }
            if let Some(moved) = moved_node(leaf, &cut) {
                *leaf = moved;
                has_moved = true;
            }
        });
        Ok(has_moved.then_some(node))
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
            let mut new_rule = old_rule.clone();
            if let Some((anchor_row, anchor_col)) = anchor {
                self.cf_rule_move_formulas(
                    &mut new_rule,
                    &sheet_name,
                    anchor_row,
                    anchor_col,
                    area,
                    row_delta,
                    column_delta,
                );
            }

            if new_range != old_range || new_rule != old_rule {
                updates.push((sheet, cf_idx, new_range, new_rule));
            }
        }

        Ok(updates)
    }

    /// Points the formulas of a rule at where a cut moves the cells they read. One that reads
    /// none of them keeps its text.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cf_rule_move_formulas(
        &mut self,
        rule: &mut CfRule,
        sheet_name: &str,
        anchor_row: i32,
        anchor_col: i32,
        area: &Area,
        row_delta: i32,
        col_delta: i32,
    ) {
        let mut move_f = |formula: &mut String| {
            let trimmed = formula.trim();
            let (sign, body) = match trimmed.strip_prefix('=') {
                Some(body) => ("=", body),
                None => ("", trimmed),
            };
            let cell_ref = CellReferenceRC {
                sheet: sheet_name.to_string(),
                row: anchor_row,
                column: anchor_col,
            };
            // CF formulas are stored internally in English.
            let node = self.parse_internal_formula(body, &cell_ref);
            let context = MoveContext {
                source_sheet_name: sheet_name,
                row: anchor_row,
                column: anchor_col,
                formula_moves: ref_is_in_area(area.sheet, anchor_row, anchor_col, area),
                area,
                target_sheet: area.sheet,
                target_sheet_name: sheet_name,
                row_delta,
                column_delta: col_delta,
            };
            if let Some(moved) = moved_whole_node(&node, &context) {
                *formula = format!("{sign}{}", to_english_string(&moved, &cell_ref));
            }
        };

        match rule {
            CfRule::Formula { formula, .. } => move_f(formula),
            CfRule::CellIs {
                formula, formula2, ..
            } => {
                move_f(formula);
                if let Some(formula2) = formula2 {
                    move_f(formula2);
                }
            }
            _ => {}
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

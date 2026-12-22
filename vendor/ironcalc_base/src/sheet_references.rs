//! What deleting a sheet does to the references to it.
//!
//! A cell whose formula changes is pointed at another one, and the formula it had stays in the
//! list as it was, since the history holds cells by the number of their formula. Undo needs
//! those numbers and not the texts: `=Sales!A1` and `=Sales!B1` both end up as `=#REF!`.

use std::collections::HashMap;

use bitcode::{Decode, Encode};

use crate::constants::LAST_ROW;
use crate::expressions::parser::stringify::to_rc_format;
use crate::expressions::parser::structured_reference::{any_node, change_leaves};
use crate::expressions::parser::Node;
use crate::expressions::token::Error;
use crate::line_edit::{rule_formulas, with_sheet_lost, LostName};
use crate::model::Model;
use crate::types::Worksheet;

/// Cells below each other that held the same formula, by its number in their sheet.
#[derive(Clone, Encode, Decode)]
pub(crate) struct FormulaRun {
    pub(crate) sheet: u32,
    pub(crate) row: i32,
    pub(crate) column: i32,
    pub(crate) count: i32,
    pub(crate) formula: i32,
}

/// One of the formulas of a conditional format, by its place among them.
#[derive(Clone, Encode, Decode)]
pub(crate) struct LostRuleFormula {
    pub(crate) sheet: u32,
    pub(crate) rule: u32,
    pub(crate) place: u32,
    pub(crate) formula: String,
}

/// The references a deletion wrote over. The sheets are numbered without the deleted one.
#[derive(Clone, Default, Encode, Decode)]
pub(crate) struct SheetLosses {
    pub(crate) formulas: Vec<FormulaRun>,
    pub(crate) names: Vec<LostName>,
    pub(crate) rules: Vec<LostRuleFormula>,
}

// A structured reference names its table and not the sheet, and follows the table.
fn reads_sheet(node: &Node, sheet: u32) -> bool {
    matches!(
        node,
        Node::ReferenceKind {
            sheet_name: Some(_),
            sheet_index,
            structured: None,
            ..
        }
        | Node::RangeKind {
            sheet_name: Some(_),
            sheet_index,
            structured: None,
            ..
        } if *sheet_index == sheet
    )
}

// `name` is in upper case.
fn names_missing_sheet(node: &Node, name: &str) -> bool {
    matches!(
        node,
        Node::WrongReferenceKind {
            sheet_name: Some(missing),
            ..
        }
        | Node::WrongRangeKind {
            sheet_name: Some(missing),
            structured: None,
            ..
        } if missing.to_uppercase() == name
    )
}

impl Model<'_> {
    /// Takes the sheet out with the names local to it. The parsed structures still have to be
    /// reset.
    pub(crate) fn take_sheet(&mut self, sheet: u32) -> Result<Worksheet, String> {
        let worksheets = &mut self.workbook.worksheets;
        if worksheets.len() == 1 {
            return Err("Cannot delete only sheet".to_string());
        }
        let index = sheet as usize;
        if index >= worksheets.len() {
            return Err("Sheet index too large".to_string());
        }
        let taken = worksheets.remove(index);
        if index < self.parsed_formulas.len() {
            self.parsed_formulas.remove(index);
        }
        self.workbook
            .defined_names
            .retain(|name| name.sheet_id != Some(taken.sheet_id));
        Ok(taken)
    }

    /// Removes a sheet that undo never had, so whatever names it goes back to naming a sheet
    /// that is not there.
    pub(crate) fn remove_added_sheet(&mut self, sheet: u32) -> Result<(), String> {
        self.take_sheet(sheet)?;
        self.reset_parsed_structures();
        Ok(())
    }

    /// Deletes the sheet and turns the references to it into `#REF!`, as Excel does, so that no
    /// sheet called like it later is read in its place.
    pub(crate) fn delete_sheet_and_references(
        &mut self,
        sheet: u32,
    ) -> Result<(Worksheet, SheetLosses), String> {
        let deleted = self.take_sheet(sheet)?;
        // The formulas were parsed with the sheet there, so they still name it by its number.
        let missing = deleted.name.to_uppercase();
        let is_lost = |node: &Node| reads_sheet(node, sheet) || names_missing_sheet(node, &missing);
        let formulas = self.rewrite_formulas(&|node| {
            if !any_node(node, &is_lost) {
                return None;
            }
            let mut node = node.clone();
            change_leaves(&mut node, &mut |leaf| {
                if is_lost(leaf) {
                    *leaf = Node::ErrorKind(Error::REF);
                }
            });
            Some(to_rc_format(&node))
        });
        let losses = SheetLosses {
            formulas,
            names: self.lose_sheet_in_names(&deleted.name),
            rules: self.lose_sheet_in_rules(&deleted.name),
        };
        self.reset_parsed_structures();
        Ok((deleted, losses))
    }

    // Points the cells at the formula `rewritten` gives for theirs, `None` for one that stays,
    // and returns the ones they had. The new formulas are not parsed.
    fn rewrite_formulas(&mut self, rewritten: &dyn Fn(&Node) -> Option<String>) -> Vec<FormulaRun> {
        let mut runs: Vec<FormulaRun> = Vec::new();
        let sheets = self
            .workbook
            .worksheets
            .iter_mut()
            .zip(&self.parsed_formulas);
        for (sheet, (worksheet, parsed)) in (0u32..).zip(sheets) {
            let texts: Vec<Option<String>> =
                parsed.iter().map(|(node, _)| rewritten(node)).collect();
            if texts.iter().all(Option::is_none) {
                continue;
            }
            let text_of = |formula: i32| {
                let index = usize::try_from(formula).ok()?;
                texts.get(index)?.as_deref()
            };
            let mut cells: Vec<(i32, i32, i32)> = worksheet
                .sheet_data
                .iter()
                .filter_map(|(row, column, cell)| Some((column, row, cell.get_formula()?)))
                .filter(|(_, _, formula)| text_of(*formula).is_some())
                .collect();
            cells.sort_unstable();

            let mut numbers: HashMap<&str, i32> =
                HashMap::with_capacity(worksheet.shared_formulas.len());
            for (number, text) in (0..).zip(&worksheet.shared_formulas) {
                numbers.entry(text).or_insert(number);
            }
            let mut next = worksheet.shared_formulas.len() as i32;
            let mut added = Vec::new();
            for (column, row, formula) in cells {
                let Some(text) = text_of(formula) else {
                    continue;
                };
                let number = *numbers.entry(text).or_insert_with(|| {
                    added.push(text.to_string());
                    next += 1;
                    next - 1
                });
                if let Some(cell) = worksheet.sheet_data.get_mut(row, column) {
                    cell.set_formula(number);
                }
                match runs.last_mut() {
                    Some(run)
                        if (run.sheet, run.column, run.formula) == (sheet, column, formula)
                            && run.row + run.count == row =>
                    {
                        run.count += 1;
                    }
                    _ => runs.push(FormulaRun {
                        sheet,
                        row,
                        column,
                        count: 1,
                        formula,
                    }),
                }
            }
            worksheet.shared_formulas.extend(added);
        }
        runs
    }

    fn lose_sheet_in_names(&mut self, sheet: &str) -> Vec<LostName> {
        let mut lost = Vec::new();
        for (place, name) in (0u32..).zip(&mut self.workbook.defined_names) {
            if let Some(formula) = with_sheet_lost(&name.formula, sheet) {
                lost.push(LostName::new(place, name));
                name.formula = formula;
            }
        }
        lost
    }

    fn lose_sheet_in_rules(&mut self, deleted: &str) -> Vec<LostRuleFormula> {
        let mut lost = Vec::new();
        for (sheet, worksheet) in (0u32..).zip(&mut self.workbook.worksheets) {
            for (rule, format) in (0u32..).zip(&mut worksheet.conditional_formatting) {
                for (place, formula) in (0u32..).zip(rule_formulas(&mut format.cf_rule)) {
                    if let Some(changed) = with_sheet_lost(formula, deleted) {
                        lost.push(LostRuleFormula {
                            sheet,
                            rule,
                            place,
                            formula: std::mem::replace(formula, changed),
                        });
                    }
                }
            }
        }
        lost
    }

    /// Puts back what a deletion wrote over. The parsed structures still have to
    /// be reset.
    pub(crate) fn put_references_back(&mut self, losses: &SheetLosses) -> Result<(), String> {
        for run in &losses.formulas {
            let worksheet = self.workbook.worksheet_mut(run.sheet)?;
            // A step can come from another client, whose formulas may be numbered otherwise.
            let stored = usize::try_from(run.formula)
                .is_ok_and(|formula| formula < worksheet.shared_formulas.len());
            let end = run.row.checked_add(run.count);
            let on_sheet =
                run.row >= 1 && run.count >= 0 && end.is_some_and(|end| end <= LAST_ROW + 1);
            if !stored || !on_sheet {
                return Err("Unknown formula in an undo step".to_string());
            }
            for row in run.row..run.row + run.count {
                if let Some(cell) = worksheet.cell_mut(row, run.column) {
                    cell.set_formula(run.formula);
                }
            }
        }
        for lost in &losses.rules {
            let worksheet = self.workbook.worksheet_mut(lost.sheet)?;
            let formula = worksheet
                .conditional_formatting
                .get_mut(lost.rule as usize)
                .and_then(|rule| {
                    rule_formulas(&mut rule.cf_rule)
                        .into_iter()
                        .nth(lost.place as usize)
                })
                .ok_or_else(|| "Unknown conditional format in an undo step".to_string())?;
            formula.clone_from(&lost.formula);
        }
        self.put_names_back(&losses.names)
    }
}

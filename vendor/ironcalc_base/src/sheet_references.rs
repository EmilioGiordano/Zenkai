//! What deleting, renaming or moving a sheet does to the references to it.
//!
//! A cell whose formula changes is pointed at another one, and the formula it had stays in the
//! list as it was, since the history holds cells by the number of their formula. Undo needs
//! those numbers and not the texts: `=Sales!A1` and `=Sales!B1` both end up as `=#REF!`.

use std::collections::HashMap;

use bitcode::{Decode, Encode};

use crate::constants::LAST_ROW;
use crate::expressions::parser::stringify::{rename_sheet_in_node, to_rc_format};
use crate::expressions::parser::structured_reference::{
    any_node, change_leaves, push_children_mut,
};
use crate::expressions::parser::Node;
use crate::expressions::token::Error;
use crate::line_edit::{
    rule_formulas, with_sheet_renamed, with_sheet_renamed_among, EndsLeft, LostColumns, LostName,
    SheetTaken,
};
use crate::model::Model;
use crate::types::Worksheet;
use crate::unknown_functions::{first_of_several_sheets, is_several_sheets};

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

/// The references that a deletion, a rename or a move wrote over, with the sheets numbered as they
/// are after it.
#[derive(Clone, Default, Encode, Decode)]
pub(crate) struct SheetLosses {
    pub(crate) formulas: Vec<FormulaRun>,
    pub(crate) names: Vec<LostName>,
    pub(crate) rules: Vec<LostRuleFormula>,
    /// The tables of the deleted sheet, by their key in the workbook.
    pub(crate) tables: Vec<String>,
}

impl SheetLosses {
    pub(crate) fn is_empty(&self) -> bool {
        self.formulas.is_empty()
            && self.names.is_empty()
            && self.rules.is_empty()
            && self.tables.is_empty()
    }

    /// The formula the cell had, by its number in the sheet, when it was written over.
    pub(crate) fn formula_before(&self, sheet: u32, row: i32, column: i32) -> Option<i32> {
        // `rewrite_formulas` lists them in this order.
        let after = self
            .formulas
            .partition_point(|run| (run.sheet, run.column, run.row) <= (sheet, column, row));
        after
            .checked_sub(1)
            .and_then(|last| self.formulas.get(last))
            .filter(|run| (run.sheet, run.column) == (sheet, column) && row - run.row < run.count)
            .map(|run| run.formula)
    }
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

// The sheet of a reference that reads no cells here, as those over several sheets.
fn unread_sheet(reference: &Node) -> Option<&str> {
    match reference {
        Node::WrongReferenceKind { sheet_name, .. }
        | Node::WrongRangeKind {
            sheet_name,
            structured: None,
            ..
        } => sheet_name.as_deref(),
        _ => None,
    }
}

// The first and the last sheet of a reference over several, and its cells on the last.
fn ends_of(node: &Node) -> Option<(&str, &str, &Node)> {
    if let Node::OpRangeKind { left, right } = node {
        let first = first_of_several_sheets(left, right)?;
        return Some((first, unread_sheet(right)?, right.as_ref()));
    }
    let sheets = unread_sheet(node).filter(|sheets| is_several_sheets(sheets))?;
    let (first, last) = sheets.split_once(':')?;
    Some((first, last, node))
}

fn on_sheets(cells: &Node, sheets: String) -> Node {
    let mut reference = cells.clone();
    if let Node::WrongReferenceKind { sheet_name, .. } | Node::WrongRangeKind { sheet_name, .. } =
        &mut reference
    {
        *sheet_name = Some(sheets);
    }
    reference
}

// A reference over several sheets that starts or ends at the sheet `old`, once it is called `new`:
// as one of a sheet called `First:Last`, which is how it is read with quotes. The parser holds the
// cells of `First:Last!A1` as unread, unlike those of a range as `total:Last!A1`.
fn with_end_renamed(node: &Node, old: &str, new: &str) -> Option<Node> {
    let (first, last, cells) = ends_of(node)?;
    let old = old.to_uppercase();
    let renamed = |sheet| match str::to_uppercase(sheet) == old {
        true => new,
        false => sheet,
    };
    let sheets = (renamed(first), renamed(last));
    if sheets == (first, last) {
        return None;
    }
    Some(on_sheets(cells, format!("{}:{}", sheets.0, sheets.1)))
}

// A reference over several sheets once one of them is taken, `None` when it stays.
fn with_end_taken(node: &Node, taken: &SheetTaken) -> Option<Node> {
    let (first, last, cells) = ends_of(node)?;
    Some(match taken.ends_left(first, last)? {
        EndsLeft::Several(first, last) => on_sheets(cells, format!("{first}:{last}")),
        EndsLeft::One(sheet) => on_sheets(cells, sheet.to_string()),
        EndsLeft::Nothing => Node::ErrorKind(Error::REF),
    })
}

// Whether a reference over several sheets starts or ends at the one that is taken.
fn ends_at(node: &Node, taken: &SheetTaken) -> bool {
    ends_of(node).is_some_and(|(first, last, _)| taken.is_named(first) || taken.is_named(last))
}

// Returns whether one changed.
fn change_references(formula: &mut Node, changed: &dyn Fn(&Node) -> Option<Node>) -> bool {
    let mut any = false;
    let mut pending = vec![formula];
    while let Some(node) = pending.pop() {
        if let Some(reference) = changed(node) {
            *node = reference;
            any = true;
        } else {
            push_children_mut(node, &mut |child| pending.push(child));
        }
    }
    any
}

/// Gives the sheet `old` the name `new` where a reference over several sheets starts or ends at it.
pub(crate) fn rename_sheet_at_ends(formula: &mut Node, old: &str, new: &str) {
    change_references(formula, &|node| with_end_renamed(node, old, new));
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

    /// Undoes the addition of a sheet. What names it stays as it is, as before the sheet was
    /// there.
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
        let sheets = self.workbook.get_worksheet_names();
        let taken = SheetTaken::deleted(&sheets, sheet as usize);
        let deleted = self.take_sheet(sheet)?;
        // The formulas were parsed with the sheet there, so they still name it by its number.
        let missing = deleted.name.to_uppercase();
        let is_lost = |node: &Node| reads_sheet(node, sheet) || names_missing_sheet(node, &missing);
        let formulas = self.rewrite_formulas(&|node| {
            if let Node::ParseErrorKind { formula, .. } = node {
                return taken.in_formula(formula);
            }
            if !any_node(node, &|node| is_lost(node) || ends_at(node, &taken)) {
                return None;
            }
            let mut node = node.clone();
            let mut changed = change_references(&mut node, &|node| with_end_taken(node, &taken));
            change_leaves(&mut node, &mut |leaf| {
                if is_lost(leaf) {
                    *leaf = Node::ErrorKind(Error::REF);
                    changed = true;
                }
            });
            changed.then(|| to_rc_format(&node))
        });
        let losses = SheetLosses {
            formulas,
            // Before the tables lose their sheet, which tells whose they are.
            names: self.lose_sheet_in_names(&deleted.name, &taken),
            rules: self.rewrite_rules(&|formula| taken.in_formula(formula)),
            tables: self.lose_tables_of(&deleted.name),
        };
        self.reset_parsed_structures();
        Ok((deleted, losses))
    }

    /// Moves the sheet from the place `from` to `to`. As in Excel, a reference over several
    /// sheets leaves out an end that goes past the other one.
    pub(crate) fn move_sheet_and_references(
        &mut self,
        from: u32,
        to: u32,
    ) -> Result<SheetLosses, String> {
        let sheets = self.workbook.get_worksheet_names();
        self.put_sheet_at(from, to)?;
        if from == to {
            return Ok(SheetLosses::default());
        }
        let taken = SheetTaken::moved(&sheets, from as usize, to as usize);
        let formulas = self.rewrite_formulas(&|node| {
            if let Node::ParseErrorKind { formula, .. } = node {
                return taken.in_formula(formula);
            }
            if !any_node(node, &|node| ends_at(node, &taken)) {
                return None;
            }
            let mut node = node.clone();
            change_references(&mut node, &|node| with_end_taken(node, &taken))
                .then(|| to_rc_format(&node))
        });
        let mut names = Vec::new();
        for (place, name) in (0u32..).zip(&mut self.workbook.defined_names) {
            if let Some(formula) = taken.in_formula(&name.formula) {
                names.push(LostName::new(place, name));
                name.formula = formula;
            }
        }
        let losses = SheetLosses {
            formulas,
            names,
            rules: self.rewrite_rules(&|formula| taken.in_formula(formula)),
            tables: Vec::new(),
        };
        self.reset_parsed_structures();
        Ok(losses)
    }

    /// Undoes a move of the sheet from the place `from` to `to`.
    pub(crate) fn restore_moved_sheet(
        &mut self,
        from: u32,
        to: u32,
        losses: &SheetLosses,
    ) -> Result<(), String> {
        self.put_references_back(losses)?;
        self.put_sheet_at(to, from)?;
        self.reset_parsed_structures();
        Ok(())
    }

    // The parsed structures still have to be reset.
    fn put_sheet_at(&mut self, from: u32, to: u32) -> Result<(), String> {
        let (from, to) = (from as usize, to as usize);
        let worksheets = &mut self.workbook.worksheets;
        if from >= worksheets.len() {
            return Err("Sheet index too large".to_string());
        }
        if to >= worksheets.len() {
            return Err("Target sheet index too large".to_string());
        }
        let worksheet = worksheets.remove(from);
        worksheets.insert(to, worksheet);
        if from.max(to) < self.parsed_formulas.len() {
            let parsed = self.parsed_formulas.remove(from);
            self.parsed_formulas.insert(to, parsed);
        }
        Ok(())
    }

    // They stay in the workbook without a sheet, so none that takes the name later takes them.
    fn lose_tables_of(&mut self, sheet: &str) -> Vec<String> {
        let mut lost = Vec::new();
        for (key, table) in &mut self.workbook.tables {
            if table.sheet_name == sheet {
                table.sheet_name = String::new();
                lost.push(key.clone());
            }
        }
        lost
    }

    /// Undoes what a deletion did to the tables of the sheet, called `sheet`. The parsed
    /// structures still have to be reset.
    pub(crate) fn give_tables_back(&mut self, tables: &[String], sheet: &str) {
        let mut parser_tables = self.parser.tables().clone();
        for key in tables {
            let held = self.workbook.tables.get_mut(key);
            for table in held.into_iter().chain(parser_tables.get_mut(key)) {
                table.sheet_name = sheet.to_string();
            }
        }
        self.parser.set_tables(parser_tables);
    }

    pub(crate) fn rename_sheet_in_formulas(
        &mut self,
        sheet: u32,
        new_name: &str,
    ) -> Vec<FormulaRun> {
        let names = self.workbook.get_worksheet_names();
        let old_name = names.get(sheet as usize).map_or("", String::as_str);
        let names_it = |node: &Node| {
            reads_sheet(node, sheet) || with_end_renamed(node, old_name, new_name).is_some()
        };
        self.rewrite_formulas(&|node| {
            if let Node::ParseErrorKind { formula, .. } = node {
                return with_sheet_renamed_among(formula, old_name, new_name, &names);
            }
            if !any_node(node, &names_it) {
                return None;
            }
            let mut node = node.clone();
            rename_sheet_at_ends(&mut node, old_name, new_name);
            rename_sheet_in_node(&mut node, sheet, new_name);
            Some(to_rc_format(&node))
        })
    }

    // Points the cells at the formula `rewritten` gives for theirs, `None` for one that stays,
    // and returns the ones they had. The new formulas are not parsed.
    pub(crate) fn rewrite_formulas(
        &mut self,
        rewritten: &dyn Fn(&Node) -> Option<String>,
    ) -> Vec<FormulaRun> {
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

    fn lose_sheet_in_names(&mut self, sheet: &str, taken: &SheetTaken) -> Vec<LostName> {
        let mut tables = LostColumns::default();
        for table in self.workbook.tables.values() {
            if table.sheet_name == sheet {
                tables.insert_table(&table.name);
            }
        }
        let mut lost = Vec::new();
        for (place, name) in (0u32..).zip(&mut self.workbook.defined_names) {
            let left = taken.in_formula(&name.formula);
            let read = left.as_deref().unwrap_or(&name.formula);
            if let Some(formula) = tables.taken_out(read, None).or(left) {
                lost.push(LostName::new(place, name));
                name.formula = formula;
            }
        }
        lost
    }

    pub(crate) fn rename_sheet_in_rules(&mut self, old: &str, new: &str) -> Vec<LostRuleFormula> {
        self.rewrite_rules(&|formula| with_sheet_renamed(formula, old, new))
    }

    // Gives the conditional formats the formulas `rewritten` gives for theirs, `None` for one
    // that stays, and returns the ones they had.
    fn rewrite_rules(
        &mut self,
        rewritten: &dyn Fn(&str) -> Option<String>,
    ) -> Vec<LostRuleFormula> {
        let mut lost = Vec::new();
        for (sheet, worksheet) in (0u32..).zip(&mut self.workbook.worksheets) {
            for (rule, format) in (0u32..).zip(&mut worksheet.conditional_formatting) {
                for (place, formula) in (0u32..).zip(rule_formulas(&mut format.cf_rule)) {
                    if let Some(changed) = rewritten(formula) {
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

    /// Puts back what a deletion, a rename or a move wrote over. The parsed structures still have to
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

    /// Undoes a rename. `name` may be one a new sheet could not take, such as one over 31
    /// characters read from a file.
    pub(crate) fn restore_sheet_name(
        &mut self,
        sheet: u32,
        name: &str,
        losses: &SheetLosses,
    ) -> Result<(), String> {
        let taken = self.get_sheet_index_by_name(name);
        if taken.is_some_and(|other| other != sheet) {
            return Err(format!("Sheet already exists: '{name}'."));
        }
        self.set_sheet_name(sheet, name)?;
        self.put_references_back(losses)?;
        self.reset_parsed_structures();
        Ok(())
    }

    // Formulas reach a table by its name, and the table names its sheet. The parser may hold
    // other tables than the workbook (`set_parser_tables`), so each is renamed in place.
    pub(crate) fn set_sheet_name(&mut self, sheet: u32, name: &str) -> Result<(), String> {
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        let old_name = worksheet.get_name();
        worksheet.set_name(name);
        let mut parser_tables = self.parser.tables().clone();
        let tables = self.workbook.tables.values_mut();
        for table in tables.chain(parser_tables.values_mut()) {
            if table.sheet_name == old_name {
                table.sheet_name = name.to_string();
            }
        }
        self.parser.set_tables(parser_tables);
        Ok(())
    }
}

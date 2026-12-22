//! Inserting, deleting and moving rows and columns.
//!
//! A cell moves as it is stored: it is never written as text and typed again, which would
//! round its number and read it under the style of the place it lands on. Everything that can
//! fail is worked out before the first cell is written.

use std::collections::HashMap;
use std::sync::Arc;

use bitcode::{Decode, Encode};

use crate::auto_filter::LineMove;
use crate::cf_types::{CfRule, Cfvo, ConditionalFormatting};
use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::cut_paste::cf_sqref_anchor;
use crate::expressions::parser::displace::{displace, CellMove, Displaced};
use crate::expressions::parser::static_analysis::{run_static_analysis_on_node, StaticResult};
use crate::expressions::parser::stringify::{to_english_string, to_rc_format};
use crate::expressions::parser::structured_reference::TableMoves;
use crate::expressions::parser::{Node, Parser};
use crate::expressions::types::CellReferenceRC;
use crate::expressions::utils;
use crate::language::get_default_language;
use crate::locale::get_default_locale;
use crate::model::Model;
use crate::types::{ArrayKind, Cell, Col, Row, Worksheet};

mod merges;
mod name_text;
mod names;

pub(crate) use name_text::reads_lost_cells;
pub use name_text::{with_sheet_lost, with_sheet_renamed};
pub(crate) use names::LostName;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Axis {
    Row,
    Column,
}

#[derive(Clone, Copy)]
enum LineChange {
    Shift(LineMove),
    /// The `count` lines from `first` move by `delta`, past the lines they cross.
    Block {
        first: i32,
        count: i32,
        delta: i32,
    },
}

/// An edit of the rows or the columns of a sheet.
#[derive(Clone, Copy)]
pub(crate) struct LineEdit {
    pub(crate) sheet: u32,
    pub(crate) axis: Axis,
    change: LineChange,
}

impl LineEdit {
    pub(crate) fn insert(sheet: u32, axis: Axis, at: i32, count: i32) -> LineEdit {
        LineEdit {
            sheet,
            axis,
            change: LineChange::Shift(LineMove::Insert { at, count }),
        }
    }

    pub(crate) fn delete(sheet: u32, axis: Axis, at: i32, count: i32) -> LineEdit {
        LineEdit {
            sheet,
            axis,
            change: LineChange::Shift(LineMove::Delete { at, count }),
        }
    }

    pub(crate) fn block(sheet: u32, axis: Axis, first: i32, count: i32, delta: i32) -> LineEdit {
        LineEdit {
            sheet,
            axis,
            change: LineChange::Block {
                first,
                count,
                delta,
            },
        }
    }

    // The edit that puts every line left back where it was.
    fn opposite(&self) -> LineEdit {
        let change = match self.change {
            LineChange::Shift(LineMove::Insert { at, count }) => {
                LineChange::Shift(LineMove::Delete { at, count })
            }
            LineChange::Shift(LineMove::Delete { at, count }) => {
                LineChange::Shift(LineMove::Insert { at, count })
            }
            LineChange::Block {
                first,
                count,
                delta,
            } => LineChange::Block {
                first: first + delta,
                count,
                delta: -delta,
            },
        };
        LineEdit { change, ..*self }
    }

    fn limit(&self) -> i32 {
        match self.axis {
            Axis::Row => LAST_ROW,
            Axis::Column => LAST_COLUMN,
        }
    }

    /// Where a line lands, `None` if it is deleted or pushed off the sheet.
    pub(crate) fn line(&self, line: i32) -> Option<i32> {
        match self.change {
            LineChange::Shift(shift) => shift.index(line).filter(|landed| *landed <= self.limit()),
            LineChange::Block {
                first,
                count,
                delta,
            } => Some(moved_line(line, first, count, delta)),
        }
    }

    /// The line that lands on `line`, `None` if it is a new one.
    pub(crate) fn origin(&self, line: i32) -> Option<i32> {
        match self.change {
            LineChange::Shift(LineMove::Insert { at, count }) => {
                if line < at {
                    Some(line)
                } else {
                    (line >= at + count).then_some(line - count)
                }
            }
            LineChange::Shift(LineMove::Delete { at, count }) => {
                Some(if line < at { line } else { line + count })
            }
            LineChange::Block {
                first,
                count,
                delta,
            } => Some(moved_line(line, first + delta, count, -delta)),
        }
    }

    // The first line at `line` or after that was there before the edit, as it was and as it is.
    fn first_kept(&self, line: i32) -> (i32, i32) {
        match (self.origin(line), self.change) {
            (Some(origin), _) => (origin, line),
            (None, LineChange::Shift(LineMove::Insert { at, count })) => (at, at + count),
            (None, _) => (line, line),
        }
    }

    pub(crate) fn cell(&self, row: i32, column: i32) -> Option<(i32, i32)> {
        match self.axis {
            Axis::Row => Some((self.line(row)?, column)),
            Axis::Column => Some((row, self.line(column)?)),
        }
    }

    /// Whether a range covers the sheet from end to end, as `A:A` and `1:1` do. No edit
    /// changes it.
    pub(crate) fn is_whole(&self, first: i32, last: i32) -> bool {
        first == 1 && last == self.limit()
    }

    /// Where the edges of a range from `first` to `last` land, `None` once nothing of it is
    /// left. An edge that is deleted goes to the nearest line left, as in Excel. Moving a
    /// line moves the edge it is, so the edges can come back in the other order.
    pub(crate) fn span(&self, first: i32, last: i32) -> Option<(i32, i32)> {
        if self.is_whole(first, last) {
            return Some((first, last));
        }
        match self.change {
            LineChange::Shift(shift) => shift.span(first, last, self.limit()),
            LineChange::Block { .. } => Some((self.line(first)?, self.line(last)?)),
        }
    }

    // Whether the edit would tear an array covering the lines `first` to `last`.
    fn splits(&self, first: i32, last: i32) -> bool {
        match self.change {
            LineChange::Shift(LineMove::Insert { at, .. }) => first < at && at <= last,
            LineChange::Shift(LineMove::Delete { at, count }) => {
                first < at + count && last >= at && (first < at || last >= at + count)
            }
            LineChange::Block {
                first: group,
                count,
                delta,
            } => {
                let group_end = group + count - 1;
                let crossed = if delta > 0 {
                    (group_end + 1, group_end + delta)
                } else {
                    (group + delta, group - 1)
                };
                [(group, group_end), crossed].iter().any(|(start, end)| {
                    *start <= last && first <= *end && (first < *start || last > *end)
                })
            }
        }
    }

    fn check_lines(&self) -> Result<(), String> {
        let last = self.limit();
        let on_sheet = |line: i32| (1..=last).contains(&line);
        let rows = self.axis == Axis::Row;
        match self.change {
            LineChange::Shift(LineMove::Insert { count, .. }) if count <= 0 => {
                Err("Cannot add a negative number of cells :)".to_string())
            }
            LineChange::Shift(LineMove::Insert { .. }) => Ok(()),
            LineChange::Shift(LineMove::Delete { at, count }) => {
                if count <= 0 {
                    let other = if rows { "rows" } else { "columns" };
                    return Err(format!("Please use insert {other} instead"));
                }
                if !on_sheet(at) {
                    let line = if rows { "Row" } else { "Column" };
                    return Err(format!("{line} number '{at}' is not valid."));
                }
                if at + count - 1 > last {
                    return Err(if rows {
                        "Cannot delete rows beyond the last row of the sheet".to_string()
                    } else {
                        "Cannot delete columns beyond the last column of the sheet".to_string()
                    });
                }
                Ok(())
            }
            LineChange::Block {
                first,
                count,
                delta,
            } => {
                let line = if rows { "row" } else { "column" };
                let group_end = first + count - 1;
                if !on_sheet(first + delta) || !on_sheet(group_end + delta) {
                    return Err(format!("Target {line} out of boundaries"));
                }
                if !on_sheet(first) || !on_sheet(group_end) {
                    return Err(format!("Initial {line} out of boundaries"));
                }
                Ok(())
            }
        }
    }

    fn array_error(&self) -> String {
        let lines = match self.axis {
            Axis::Row => "rows",
            Axis::Column => "columns",
        };
        match self.change {
            LineChange::Shift(LineMove::Insert { .. }) => {
                format!("Cannot insert {lines} because that would break an array formula")
            }
            LineChange::Shift(LineMove::Delete { .. }) => {
                format!("Cannot delete {lines} because that would break an array formula")
            }
            LineChange::Block { .. } => {
                format!("Cannot move {lines} because that would split an array formula")
            }
        }
    }
}

// Where `line` lands when the `count` lines from `first` move by `delta`.
fn moved_line(line: i32, first: i32, count: i32, delta: i32) -> i32 {
    let last = first + count - 1;
    if (first..=last).contains(&line) {
        line + delta
    } else if delta > 0 && line > last && line <= last + delta {
        line - count
    } else if delta < 0 && line < first && line >= first + delta {
        line + count
    } else {
        line
    }
}

/// The formula a cell held, by its index in the shared formulas of its sheet. Those are only
/// ever added to, and a sheet that redo makes again gets them back as they were numbered, see
/// `number_formulas_as`.
#[derive(Clone, Encode, Decode)]
pub(crate) struct LostFormula {
    pub(crate) sheet: u32,
    pub(crate) row: i32,
    pub(crate) column: i32,
    pub(crate) formula: i32,
}

/// What the opposite edit does not give back: formulas that lost a cell they read or an edge
/// or a name of a range, and the sheet's rules, merged ranges, columns and rows past the end as
/// they were.
#[derive(Clone, Default, Encode, Decode)]
pub(crate) struct LineLosses {
    pub(crate) formulas: Vec<LostFormula>,
    pub(crate) rules: Option<Vec<ConditionalFormatting>>,
    pub(crate) merges: Option<Vec<String>>,
    pub(crate) names: Vec<LostName>,
    pub(crate) columns: Option<Vec<Col>>,
    pub(crate) rows: Vec<Row>,
}

impl LineLosses {
    pub(crate) fn is_empty(&self) -> bool {
        self.formulas.is_empty()
            && self.rules.is_none()
            && self.merges.is_none()
            && self.names.is_empty()
            && self.columns.is_none()
            && self.rows.is_empty()
    }
}

// The formulas an edit changes in one sheet, worked out before anything is written.
#[derive(Default)]
struct FormulaPlan {
    added: Vec<(String, Node, StaticResult)>,
    // By the cell's place before the edit.
    changed: Vec<(i32, i32, i32)>,
}

// `anchor` and `landed` are the first cell of the rule's range before and after the edit.
fn displace_rule_formula(
    parser: &mut Parser,
    formula: &mut String,
    anchor: &CellReferenceRC,
    landed: &CellReferenceRC,
    cell: &CellMove,
) {
    let trimmed = formula.trim();
    let (sign, body) = match trimmed.strip_prefix('=') {
        Some(body) => ("=", body),
        None => ("", trimmed),
    };
    let node = parser.parse(body, anchor);
    let node = match displace(&node, cell) {
        Displaced::Same if (anchor.row, anchor.column) == (landed.row, landed.column) => return,
        Displaced::Same => node,
        Displaced::Changed { node, .. } => node,
    };
    *formula = format!("{sign}{}", to_english_string(&node, landed));
}

/// The formulas of a rule, written in English.
pub(crate) fn rule_formulas(rule: &mut CfRule) -> Vec<&mut String> {
    fn of(cfvo: &mut Cfvo) -> Option<&mut String> {
        match cfvo {
            Cfvo::Formula(formula) => Some(formula),
            _ => None,
        }
    }
    match rule {
        CfRule::Formula { formula, .. } => vec![formula],
        CfRule::CellIs {
            formula, formula2, ..
        } => std::iter::once(formula).chain(formula2).collect(),
        CfRule::ColorScale { thresholds } => thresholds
            .iter_mut()
            .filter_map(|threshold| of(&mut threshold.cfvo))
            .collect(),
        CfRule::DataBar { min, max, .. } => min.iter_mut().chain(max).filter_map(of).collect(),
        CfRule::IconSet { thresholds, .. } => thresholds
            .iter_mut()
            .filter_map(|threshold| of(&mut threshold.cfvo))
            .collect(),
        CfRule::IconRating { thresholds, .. } => thresholds
            .iter_mut()
            .filter_map(|(cfvo, _)| of(cfvo))
            .collect(),
        _ => Vec::new(),
    }
}

// One area of a rule's range after the edit, `None` once nothing of it is left. An area that
// does not read as one is kept as it is.
fn displace_area(area: &str, edit: &LineEdit) -> Option<String> {
    let upper = area.to_uppercase();
    let (start, end) = upper.split_once(':').unwrap_or((&upper, &upper));
    let (Some(start), Some(end)) = (
        utils::parse_reference_a1(start),
        utils::parse_reference_a1(end),
    ) else {
        return Some(area.to_string());
    };
    let (first, last) = match edit.axis {
        Axis::Row => (start.row, end.row),
        Axis::Column => (start.column, end.column),
    };
    let (a, b) = edit.span(first.min(last), first.max(last))?;
    let (a, b) = (a.min(b), a.max(b));
    let ((row1, row2), (column1, column2)) = match edit.axis {
        Axis::Row => ((a, b), (start.column, end.column)),
        Axis::Column => ((start.row, end.row), (a, b)),
    };
    let first = format!("{}{row1}", utils::number_to_column(column1)?);
    if !area.contains(':') {
        return Some(first);
    }
    Some(format!(
        "{first}:{}{row2}",
        utils::number_to_column(column2)?
    ))
}

impl Worksheet {
    // The first array the edit would tear. A dynamic array computes its spill again where its
    // anchor lands, unless its value is kept from the file.
    fn has_array_split_by(&self, edit: &LineEdit) -> bool {
        self.sheet_data.iter().any(|(row, column, cell)| {
            let Cell::ArrayFormula(array) = cell else {
                return false;
            };
            if array.kind == ArrayKind::Dynamic && !array.v.is_cached() {
                return false;
            }
            let (width, height) = array.r;
            let (first, length) = match edit.axis {
                Axis::Row => (row, height),
                Axis::Column => (column, width),
            };
            edit.splits(first, first + length - 1)
        })
    }

    fn move_cells(&mut self, edit: &LineEdit) {
        match edit.axis {
            Axis::Row => self.sheet_data.move_rows(|row| edit.line(row)),
            Axis::Column => self.sheet_data.move_columns(|column| edit.line(column)),
        }
        for (_, _, cell) in self.sheet_data.iter_mut() {
            if let Cell::SpillCell(spill) = cell {
                match edit.cell(spill.a.0, spill.a.1) {
                    Some(anchor) => spill.a = anchor,
                    None => *cell = Cell::EmptyCell { s: spill.s },
                }
            }
        }
    }

    // Moves the entries that size, style and hide rows, and returns those pushed off.
    fn move_row_entries(&mut self, edit: &LineEdit) -> Vec<Row> {
        let mut pushed = Vec::new();
        let inserts = matches!(edit.change, LineChange::Shift(LineMove::Insert { .. }));
        self.rows.retain_mut(|entry| match edit.line(entry.r) {
            Some(row) => {
                entry.r = row;
                true
            }
            None => {
                if inserts {
                    pushed.push(entry.clone());
                }
                false
            }
        });
        // Stable, so several entries of one row keep their order.
        self.rows.sort_by_key(|entry| entry.r);
        pushed
    }

    fn moved_column_entries(&self, edit: &LineEdit) -> Vec<Col> {
        match edit.change {
            LineChange::Shift(shift) => self
                .cols
                .iter()
                .filter_map(|col| {
                    // Unlike a reference, a run of columns from end to end loses the ones
                    // deleted and gains no style for the ones pushed off.
                    let (min, max) = shift.span(col.min, col.max, LAST_COLUMN)?;
                    Some(Col {
                        min,
                        max,
                        ..col.clone()
                    })
                })
                .collect(),
            LineChange::Block {
                first,
                count,
                delta,
            } => self.cols_with_block_moved(first, count, delta),
        }
    }

    fn displace_rules(&mut self, edit: &LineEdit, parser: &mut Parser) {
        let sheet = self.get_name();
        self.conditional_formatting.retain_mut(|rule| {
            let Some(anchor) = cf_sqref_anchor(&rule.range) else {
                return true;
            };
            let areas: Vec<String> = rule
                .range
                .split_whitespace()
                .filter_map(|area| displace_area(area, edit))
                .collect();
            if areas.is_empty() {
                return false;
            }
            let range = areas.join(" ");
            let landed = cf_sqref_anchor(&range).unwrap_or(anchor);
            // The rule's formulas are written as read from the first cell of its range. That
            // cell may have been deleted, so they are read from the one that takes its place.
            let (from, to) = match edit.axis {
                Axis::Row => {
                    let (from, to) = edit.first_kept(landed.0);
                    ((from, landed.1), (to, landed.1))
                }
                Axis::Column => {
                    let (from, to) = edit.first_kept(landed.1);
                    ((landed.0, from), (landed.0, to))
                }
            };
            let cell = CellMove {
                edit,
                tables: None,
                from,
                to,
            };
            let read_from = |(row, column): (i32, i32)| CellReferenceRC {
                sheet: sheet.clone(),
                row,
                column,
            };
            for formula in rule_formulas(&mut rule.cf_rule) {
                displace_rule_formula(
                    parser,
                    formula,
                    &read_from(anchor),
                    &read_from(landed),
                    &cell,
                );
            }
            rule.range = range;
            true
        });
    }
}

impl<'a> Model<'a> {
    /// Moves the cells of the sheet, what sizes and styles its lines, its merged ranges, its
    /// conditional formats, and every reference to it, those of the defined names included.
    /// An edit that is refused changes nothing.
    pub(crate) fn edit_lines(&mut self, edit: &LineEdit) -> Result<LineLosses, String> {
        let table_moves = self.table_moves.take();
        edit.check_lines()?;
        let worksheet = self.workbook.worksheet(edit.sheet)?;
        if worksheet.has_array_split_by(edit) {
            return Err(edit.array_error());
        }
        worksheet.check_merges_kept_whole(edit)?;
        if let LineChange::Shift(LineMove::Insert { count, .. }) = edit.change {
            let used = worksheet.dimension();
            let (last, message) = match edit.axis {
                Axis::Row => (
                    used.max_row,
                    "Cannot shift cells because that would delete cells at the end of a column",
                ),
                Axis::Column => (
                    used.max_column,
                    "Cannot shift cells because that would delete cells at the end of a row",
                ),
            };
            if last.saturating_add(count) > edit.limit() {
                return Err(message.to_string());
            }
        }
        let (plans, formulas) = self.plan_formulas(edit, table_moves.as_ref())?;

        self.reset_dynamic_array_spills(edit.sheet)?;
        for ((worksheet, parsed), plan) in self
            .workbook
            .worksheets
            .iter_mut()
            .zip(&mut self.parsed_formulas)
            .zip(plans)
        {
            for (row, column, formula) in plan.changed {
                if let Some(cell) = worksheet.sheet_data.get_mut(row, column) {
                    cell.set_formula(formula);
                }
            }
            if plan.added.is_empty() {
                continue;
            }
            let parsed = Arc::make_mut(parsed);
            for (text, node, static_result) in plan.added {
                worksheet.shared_formulas.push(text);
                parsed.push((node, static_result));
            }
        }

        let mut losses = LineLosses {
            formulas,
            ..LineLosses::default()
        };
        let worksheet = self.workbook.worksheet_mut(edit.sheet)?;
        worksheet.move_cells(edit);
        losses.merges = worksheet.move_merges(edit);
        match edit.axis {
            Axis::Row => losses.rows = worksheet.move_row_entries(edit),
            Axis::Column => {
                let cols = worksheet.moved_column_entries(edit);
                let before = std::mem::replace(&mut worksheet.cols, cols);
                // Columns up to the last one stay as they are when some are inserted among
                // them, and the opposite edit would take as many off their end.
                if before != worksheet.cols
                    || worksheet.moved_column_entries(&edit.opposite()) != before
                {
                    losses.columns = Some(before);
                }
            }
        }

        // Rules are stored in English whatever the active language.
        let rules = worksheet.conditional_formatting.clone();
        self.parser.set_locale(get_default_locale());
        self.parser.set_language(get_default_language());
        worksheet.displace_rules(edit, &mut self.parser);
        let mut given_back = rules == worksheet.conditional_formatting;
        if given_back && !rules.is_empty() {
            // The opposite edit shrinks a range to the last line, which this one left alone.
            worksheet.displace_rules(&edit.opposite(), &mut self.parser);
            let back = std::mem::replace(&mut worksheet.conditional_formatting, rules.clone());
            given_back = back == rules;
        }
        self.parser.set_locale(self.locale);
        self.parser.set_language(self.language);
        if !given_back {
            losses.rules = Some(rules);
        }

        losses.names = self.displace_names(edit)?;
        if let Some(table_moves) = &table_moves {
            self.move_parser_tables(table_moves);
        }
        Ok(losses)
    }

    // The formulas to add to each sheet and the cells to point at them, and the formulas the
    // opposite edit would not give back.
    fn plan_formulas(
        &self,
        edit: &LineEdit,
        tables: Option<&TableMoves>,
    ) -> Result<(Vec<FormulaPlan>, Vec<LostFormula>), String> {
        let mut plans = Vec::with_capacity(self.workbook.worksheets.len());
        let mut lost = Vec::new();
        for (sheet, (worksheet, parsed)) in
            (0u32..).zip(self.workbook.worksheets.iter().zip(&self.parsed_formulas))
        {
            let mut plan = FormulaPlan::default();
            let mut known: Option<HashMap<String, i32>> = None;
            let cells = worksheet
                .sheet_data
                .iter()
                .filter(|_| !worksheet.shared_formulas.is_empty());
            for (row, column, cell) in cells {
                let Some(formula) = cell.get_formula() else {
                    continue;
                };
                let Some((node, _)) = usize::try_from(formula).ok().and_then(|f| parsed.get(f))
                else {
                    continue;
                };
                let from = (row, column);
                let to = if sheet == edit.sheet {
                    match edit.cell(row, column) {
                        Some(to) => to,
                        None => continue,
                    }
                } else {
                    from
                };
                let cell = CellMove {
                    edit,
                    tables,
                    from,
                    to,
                };
                let Displaced::Changed { node, lossy } = displace(node, &cell) else {
                    continue;
                };
                let text = to_rc_format(&node);
                let known = known.get_or_insert_with(|| {
                    let mut known = HashMap::with_capacity(worksheet.shared_formulas.len());
                    for (index, text) in (0..).zip(&worksheet.shared_formulas) {
                        known.entry(text.clone()).or_insert(index);
                    }
                    known
                });
                let index = match known.get(&text) {
                    Some(index) => *index,
                    None => {
                        let index = worksheet.shared_formulas.len() + plan.added.len();
                        let index = i32::try_from(index)
                            .map_err(|_| "Too many formulas in the sheet".to_string())?;
                        known.insert(text.clone(), index);
                        let static_result = run_static_analysis_on_node(&node);
                        plan.added.push((text, node, static_result));
                        index
                    }
                };
                plan.changed.push((row, column, index));
                if lossy {
                    lost.push(LostFormula {
                        sheet,
                        row,
                        column,
                        formula,
                    });
                }
            }
            plans.push(plan);
        }
        Ok((plans, lost))
    }

    // Points the parser at the ranges the edit carried the tables to, parsing again the
    // formulas that name them. The edit evaluates the workbook afterwards.
    fn move_parser_tables(&mut self, table_moves: &TableMoves) {
        let mut tables = self.parser.tables().clone();
        for table in tables.values_mut() {
            if let Some(reference) = table_moves.reference(&table.name) {
                table.reference = reference.clone();
            }
        }
        self.set_parser_tables(tables);
    }

    /// Puts back what the opposite of `edit_lines` did not, once it is done.
    pub(crate) fn restore_line_losses(
        &mut self,
        sheet: u32,
        losses: &LineLosses,
    ) -> Result<(), String> {
        for lost in &losses.formulas {
            let worksheet = self.workbook.worksheet_mut(lost.sheet)?;
            // A step can come from another client, whose formulas may be numbered otherwise.
            let stored = usize::try_from(lost.formula)
                .is_ok_and(|formula| formula < worksheet.shared_formulas.len());
            if !stored {
                return Err("Unknown formula in an undo step".to_string());
            }
            if let Some(cell) = worksheet.cell_mut(lost.row, lost.column) {
                cell.set_formula(lost.formula);
            }
        }
        let worksheet = self.workbook.worksheet_mut(sheet)?;
        if let Some(rules) = &losses.rules {
            worksheet.conditional_formatting.clone_from(rules);
        }
        if let Some(merges) = &losses.merges {
            worksheet.merge_cells.clone_from(merges);
        }
        if let Some(columns) = &losses.columns {
            worksheet.cols.clone_from(columns);
        }
        worksheet.insert_row_entries(losses.rows.clone());
        self.restore_names(&losses.names)
    }
}

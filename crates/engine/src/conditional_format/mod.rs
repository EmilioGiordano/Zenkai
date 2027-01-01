mod areas;
mod kinds;
mod rules;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod write_tests;

use ironcalc::base::UserModel;
use ironcalc::base::types::{Border, BorderItem, Dxf, Worksheet};
use zenkai_types::{CellPos, CellStyle, Range, SheetId};

use crate::error::EngineError;
use crate::model::position;
use crate::workbook::{Workbook, col_i32, rejected, row_i32};

pub use kinds::OtherRule;
use kinds::other_kind;
pub use rules::{
    HighlightRule, MAX_VALUE_CHARS, Preset, Repeats, ValueField, ValueProblem, ValueRefused,
};
use rules::{RuleShape, shaped_format};

// A preview reads the shown cells one by one; this is a screen of 512 by 512 cells, far
// more than any window shows.
pub const MAX_PREVIEW_CELLS: u64 = 512 * 512;
// Duplicate Values reads every cell of its selection inside the sheet's used range, twice,
// whatever is shown; the design skips its preview past this many.
pub const MAX_DUPLICATE_PREVIEW_CELLS: u64 = 100_000;

#[derive(Clone, Debug, PartialEq)]
pub enum RulePreview {
    Cells(Vec<(CellPos, CellStyle)>),
    // Duplicate Values over more than `MAX_DUPLICATE_PREVIEW_CELLS` cells: the dialog says
    // so and the grid changes at OK.
    TooManyCells,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleAdded {
    Added,
    // A rule of the same kind, values, preset and range is already on the sheet; adding it
    // again would only pile up rules.
    AlreadyThere,
}

// The rules of a sheet that reach the selected cells: `removed` lie wholly inside the
// selection, `trimmed` keep the cells outside it. `others` counts, by kind, the rules among
// them a Highlight Cells Rule with a preset cannot make again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClearedRules {
    pub removed: usize,
    pub trimmed: usize,
    pub others: Vec<(OtherRule, usize)>,
}

enum RuleChange {
    Remove(u32),
    Trim(u32, String),
}

type Side = fn(&mut Border) -> &mut Option<BorderItem>;

fn left(border: &mut Border) -> &mut Option<BorderItem> {
    &mut border.left
}

fn right(border: &mut Border) -> &mut Option<BorderItem> {
    &mut border.right
}

fn top(border: &mut Border) -> &mut Option<BorderItem> {
    &mut border.top
}

fn bottom(border: &mut Border) -> &mut Option<BorderItem> {
    &mut border.bottom
}

// The rows down and columns right to the next cell, the side shared with it and the one it has
// there.
const EDGES: [(i32, i32, Side, Side); 4] = [
    (0, -1, left, right),
    (0, 1, right, left),
    (-1, 0, top, bottom),
    (1, 0, bottom, top),
];

// The borders of a cell without its rules and with them.
struct RuleBorders {
    own: Border,
    ruled: Border,
}

impl RuleBorders {
    // What the rules leave on a side, `None` when they do not change it.
    fn changed(&self, side: Side) -> Option<Option<BorderItem>> {
        let of = |border: &Border| side(&mut border.clone()).take();
        let ruled = of(&self.ruled);
        (ruled != of(&self.own)).then_some(ruled)
    }
}

struct ClearPlan {
    // In the order of the rules on the sheet.
    changes: Vec<RuleChange>,
    outlook: ClearedRules,
}

fn same_range(first: &str, second: &str) -> Result<bool, EngineError> {
    match (areas::parse_sqref(first), areas::parse_sqref(second)) {
        (Some(a), Some(b)) => {
            Ok(areas::subtract(&a, &b)?.is_empty() && areas::subtract(&b, &a)?.is_empty())
        }
        (None, None) => Ok(first == second),
        _ => Ok(false),
    }
}

fn refusal_error(refusal: ValueRefused) -> EngineError {
    rejected(match refusal.problem {
        ValueProblem::Empty => "type a value for the rule".to_string(),
        ValueProblem::TooLong => {
            format!("a rule's value is limited to {MAX_VALUE_CHARS} characters")
        }
        ValueProblem::NotAFormula => {
            "the rule's value is not a formula Zenkai can read".to_string()
        }
    })
}

impl Workbook {
    pub fn highlight_rule_refusal(
        &mut self,
        sheet: SheetId,
        selection: &[Range],
        rule: &HighlightRule,
    ) -> Result<Option<ValueRefused>, EngineError> {
        self.rules_sheet(sheet)?;
        let areas = areas::disjoint(selection)?;
        Ok(self.stored_shape(sheet, rule, areas::anchor(&areas)).err())
    }

    pub fn add_highlight_rule(
        &mut self,
        sheet: SheetId,
        selection: &[Range],
        rule: &HighlightRule,
        preset: Preset,
        cancelled: impl Fn() -> bool,
    ) -> Result<RuleAdded, EngineError> {
        self.rules_sheet(sheet)?;
        let areas = areas::disjoint(selection)?;
        let range = areas::sqref(&areas);
        let shape = self
            .stored_shape(sheet, rule, areas::anchor(&areas))
            .map_err(refusal_error)?;
        let format = preset.format();
        if self.holds_rule(sheet, &range, &shape, &format, &cancelled)? {
            return Ok(RuleAdded::AlreadyThere);
        }
        self.write_rules(&cancelled, |model| {
            model
                .add_conditional_formatting(sheet.0, &range, shape.input(format))
                .map_err(rejected)
        })?;
        Ok(RuleAdded::Added)
    }

    // Lowers the memory for what the rules give to the cells, which a workbook starts with. A
    // hibernated workbook wakes with the limit it started with.
    pub fn limit_rule_results(&mut self, bytes: u64) {
        self.model.limit_conditional_formatting(bytes);
    }

    pub fn preview_highlight_rule(
        &mut self,
        sheet: SheetId,
        selection: &[Range],
        rule: &HighlightRule,
        preset: Preset,
        shown: Range,
    ) -> Result<RulePreview, EngineError> {
        if shown.cell_count() > MAX_PREVIEW_CELLS {
            return Err(rejected(format!(
                "a preview shows at most {MAX_PREVIEW_CELLS} cells"
            )));
        }
        self.rules_sheet(sheet)?;
        let areas = areas::disjoint(selection)?;
        let anchor = areas::anchor(&areas);
        let read = match rule {
            // A cell past the used range holds no value, which is neither duplicate nor
            // unique, so leaving it out changes no result.
            HighlightRule::Duplicates(_) => {
                let used = Range::new(CellPos::default(), self.model.used_end(sheet));
                let read: Vec<Range> = areas
                    .iter()
                    .filter_map(|area| area.intersection(&used))
                    .collect();
                let cells: u64 = read.iter().map(Range::cell_count).sum();
                if cells > MAX_DUPLICATE_PREVIEW_CELLS {
                    return Ok(RulePreview::TooManyCells);
                }
                if read.is_empty() {
                    return Ok(RulePreview::Cells(Vec::new()));
                }
                read
            }
            _ => areas,
        };
        let range = areas::sqref(&read);
        let stored = self
            .stored_shape(sheet, rule, anchor)
            .map_err(refusal_error)?
            .with_format(0);
        let rectangle = (
            row_i32(shown.start.row),
            col_i32(shown.start.col),
            row_i32(shown.end.row),
            col_i32(shown.end.col),
        );
        let matches = self
            .model
            .edit_keeping_cells(|model| {
                model.conditional_formatting_matches(sheet.0, &range, &stored, rectangle)
            })
            .map_err(rejected)?;
        let format = preset.format();
        let cells: Vec<(CellPos, CellStyle)> = matches
            .into_iter()
            .map(|(row, col)| {
                let style = self.style_with(sheet, row, col, &format)?;
                Ok((position(row, col), style))
            })
            .collect::<Result<_, EngineError>>()?;
        Ok(RulePreview::Cells(cells))
    }

    pub fn shown_style(&self, sheet: SheetId, pos: CellPos) -> Result<CellStyle, EngineError> {
        if let Some(shown) = self.rule_style(sheet, pos)? {
            return Ok(shown);
        }
        let own = self
            .model
            .get_cell_style(sheet.0, row_i32(pos.row), col_i32(pos.col))
            .map_err(|reason| EngineError::UnreadableStyle { pos, reason })?;
        Ok(self.style_view(&own))
    }

    // `None` for a cell that shows its own style: no rule formats it or changes a side it shares
    // with another cell.
    pub fn rule_style(
        &self,
        sheet: SheetId,
        pos: CellPos,
    ) -> Result<Option<CellStyle>, EngineError> {
        if self.rules_sheet(sheet)?.conditional_formatting.is_empty() {
            return Ok(None);
        }
        let (row, col) = (row_i32(pos.row), col_i32(pos.col));
        let formatted = |down, right| {
            let model = self.model.get_model();
            model.is_conditionally_formatted(sheet.0, row + down, col + right)
        };
        if !formatted(0, 0) && !EDGES.iter().any(|edge| formatted(edge.0, edge.1)) {
            return Ok(None);
        }
        let unreadable = |reason| EngineError::UnreadableStyle { pos, reason };
        let own = self.rule_borders(sheet, row, col).map_err(unreadable)?;
        let mut edges = Vec::with_capacity(EDGES.len());
        for (down, right, side, facing) in EDGES {
            let next = self
                .rule_borders(sheet, row + down, col + right)
                .map_err(unreadable)?;
            let ruled = own.as_ref().and_then(|own| own.changed(side));
            let next_ruled = next.as_ref().and_then(|next| next.changed(facing));
            edges.push((side, ruled, next_ruled));
        }
        if own.is_none() && edges.iter().all(|(_, _, next)| next.is_none()) {
            return Ok(None);
        }
        let mut shown = self
            .model
            .get_extended_cell_style(sheet.0, row, col)
            .map_err(unreadable)?
            .style;
        // IronCalc lets a darker own side replace the other on the shared edge, which would turn
        // a rule's Red Border into the neighbour's black: a line only one rule sets stays.
        for (side, ruled, next_ruled) in edges {
            if let (Some(line), None) | (None, Some(line)) = (ruled.flatten(), next_ruled.flatten())
            {
                *side(&mut shown.border) = Some(line);
            }
        }
        Ok(Some(self.style_view(&shown)))
    }

    // `None` for a cell no rule formats, for which no style is read.
    fn rule_borders(
        &self,
        sheet: SheetId,
        row: i32,
        col: i32,
    ) -> Result<Option<RuleBorders>, String> {
        let model = self.model.get_model();
        if !model.is_conditionally_formatted(sheet.0, row, col) {
            return Ok(None);
        }
        let shown = model.get_extended_style_for_cell(sheet.0, row, col)?;
        Ok(Some(RuleBorders {
            own: model.get_style_for_cell(sheet.0, row, col)?.border,
            ruled: shown.style.border,
        }))
    }

    pub fn clear_rules_outlook(
        &self,
        sheet: SheetId,
        selection: &[Range],
        cancelled: impl Fn() -> bool,
    ) -> Result<ClearedRules, EngineError> {
        Ok(self.clear_plan(sheet, selection, &cancelled)?.outlook)
    }

    pub fn clear_rules(
        &mut self,
        sheet: SheetId,
        selection: &[Range],
        cancelled: impl Fn() -> bool,
    ) -> Result<ClearedRules, EngineError> {
        let plan = self.clear_plan(sheet, selection, &cancelled)?;
        if plan.changes.is_empty() {
            return Ok(plan.outlook);
        }
        self.write_rules(&cancelled, |model| {
            // From the last rule back, so a removal never moves a rule still to change.
            plan.changes.iter().rev().try_for_each(|change| {
                if cancelled() {
                    return Err(EngineError::Cancelled);
                }
                match change {
                    RuleChange::Remove(index) => {
                        model.delete_conditional_formatting(sheet.0, *index)
                    }
                    RuleChange::Trim(index, range) => {
                        model.set_conditional_formatting_range(sheet.0, *index, range)
                    }
                }
                .map_err(rejected)
            })
        })?;
        Ok(plan.outlook)
    }

    // One undo step, recorded only once the rules are evaluated and no cancel came: a write
    // that fails or is cancelled, even during that evaluation, is taken back without
    // recording anything, so the redo list is kept. Rule commands run alone, never inside
    // another edit group, and forget no ignored error, so nothing needs settling after.
    fn write_rules(
        &mut self,
        cancelled: &impl Fn() -> bool,
        write: impl FnOnce(&mut UserModel<'static>) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        self.model.edit_keeping_cells(|model| {
            model.begin_edit_group().map_err(rejected)?;
            let written = write(model).and_then(|()| {
                model.evaluate();
                if cancelled() {
                    return Err(EngineError::Cancelled);
                }
                Ok(())
            });
            let ended = match written {
                Ok(()) => model.end_edit_group(),
                Err(_) => model.abandon_edit_group(),
            };
            ended.map_err(rejected).and(written)
        })?;
        self.model.count_style_edit();
        Ok(())
    }

    fn rules_sheet(&self, sheet: SheetId) -> Result<&Worksheet, EngineError> {
        self.model
            .get_model()
            .workbook
            .worksheet(sheet.0)
            .map_err(|_| EngineError::UnknownSheet(sheet))
    }

    fn clear_plan(
        &self,
        sheet: SheetId,
        selection: &[Range],
        cancelled: &impl Fn() -> bool,
    ) -> Result<ClearPlan, EngineError> {
        if selection.is_empty() {
            return Ok(ClearPlan {
                changes: Vec::new(),
                outlook: ClearedRules::default(),
            });
        }
        let disjointed = areas::disjoint_for_clear(selection)?;
        let worksheet = self.rules_sheet(sheet)?;
        let dxfs = &self.model.get_model().workbook.styles.dxfs;
        let mut changes = Vec::new();
        let mut outlook = ClearedRules::default();
        for (index, rule) in (0u32..).zip(&worksheet.conditional_formatting) {
            if cancelled() {
                return Err(EngineError::Cancelled);
            }
            // A rule whose range Zenkai cannot read is left as it is.
            let Some(areas) = areas::parse_sqref(&rule.range) else {
                continue;
            };
            if !areas::touches(&areas, &disjointed) {
                continue;
            }
            let left = areas::subtract(&areas, &disjointed)?;
            if left.is_empty() {
                outlook.removed += 1;
                changes.push(RuleChange::Remove(index));
            } else {
                outlook.trimmed += 1;
                changes.push(RuleChange::Trim(index, areas::sqref(&left)));
            }
            if let Some(kind) = other_kind(&rule.cf_rule, dxfs) {
                match outlook.others.iter_mut().find(|(other, _)| *other == kind) {
                    Some((_, count)) => *count += 1,
                    None => outlook.others.push((kind, 1)),
                }
            }
        }
        outlook.others.sort_unstable();
        Ok(ClearPlan { changes, outlook })
    }

    fn stored_shape(
        &mut self,
        sheet: SheetId,
        rule: &HighlightRule,
        anchor: CellPos,
    ) -> Result<RuleShape, ValueRefused> {
        let mut shape = rule.shape(anchor)?;
        let fields = [ValueField::First, ValueField::Second];
        for (formula, field) in shape.formulas_mut().into_iter().zip(fields) {
            let typed: &str = formula;
            let stored = self
                .model
                .edit_keeping_cells(|model| {
                    model.conditional_formatting_formula_to_internal(sheet.0, typed)
                })
                .map_err(|_| ValueRefused {
                    field,
                    problem: ValueProblem::NotAFormula,
                })?;
            *formula = stored;
        }
        Ok(shape)
    }

    fn holds_rule(
        &self,
        sheet: SheetId,
        range: &str,
        shape: &RuleShape,
        format: &Dxf,
        cancelled: &impl Fn() -> bool,
    ) -> Result<bool, EngineError> {
        let worksheet = self.rules_sheet(sheet)?;
        let dxfs = &self.model.get_model().workbook.styles.dxfs;
        for stored in &worksheet.conditional_formatting {
            if cancelled() {
                return Err(EngineError::Cancelled);
            }
            let same_rule = shaped_format(&stored.cf_rule).is_some_and(|dxf_id| {
                stored.cf_rule == shape.with_format(dxf_id)
                    && usize::try_from(dxf_id)
                        .ok()
                        .and_then(|id| dxfs.get(id))
                        .is_some_and(|dxf| dxf == format)
            });
            // Comparing the ranges costs the areas of both, so it comes last.
            if same_rule && same_range(&stored.range, range)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn style_with(
        &self,
        sheet: SheetId,
        row: i32,
        col: i32,
        format: &Dxf,
    ) -> Result<CellStyle, EngineError> {
        let extended = self
            .model
            .get_extended_cell_style(sheet.0, row, col)
            .map_err(|reason| EngineError::UnreadableStyle {
                pos: position(row, col),
                reason,
            })?;
        Ok(self.style_view(&format.apply_to(&extended.style)))
    }
}

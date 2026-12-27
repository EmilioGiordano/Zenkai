//! What a cut makes of the conditional formats of the cells it moves, and of those that read
//! them.

use crate::cf_types::CfRule;
use crate::conditional_formatting::{parse_sqref, top_left};
use crate::cut_paste::check_rule_length;
use crate::expressions::parser::move_formula::{moved_whole_node, MoveContext};
use crate::expressions::parser::stringify::to_english_string;
use crate::expressions::parser::structured_reference::change_leaves;
use crate::expressions::parser::Node;
use crate::expressions::types::{Area, CellReferenceRC};
use crate::expressions::utils::number_to_column;
use crate::line_edit::rule_formulas;
use crate::model::Model;

// The first row and column, and the last ones.
type Block = (i32, i32, i32, i32);
type RuleOver = (String, CfRule);

// Past these many areas that land, the rules of the target keep their cells, as taking them out
// would cost too much: a file can hold millions of areas.
const MAX_HOLES: usize = 256;

/// A rule a cut changes.
pub(crate) struct RuleAfterCut {
    pub(crate) sheet: u32,
    pub(crate) index: usize,
    pub(crate) priority: u32,
    /// The rule in its place, `None` when it leaves the sheet.
    pub(crate) stays: Option<RuleOver>,
    /// The rule the moved cells take to the sheet they land on.
    pub(crate) lands: Option<RuleOver>,
}

fn block_of(area: &Area) -> Block {
    (
        area.row,
        area.column,
        area.row + area.height - 1,
        area.column + area.width - 1,
    )
}

fn common_part(a: Block, b: Block) -> Option<Block> {
    let common = (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
    (common.0 <= common.2 && common.1 <= common.3).then_some(common)
}

// What is left of `block`, from the top down and from left to right.
fn without(block: Block, hole: Block) -> Vec<Block> {
    let Some(hole) = common_part(block, hole) else {
        return vec![block];
    };
    [
        (block.0, block.1, hole.0 - 1, block.3),
        (hole.0, block.1, hole.2, hole.1 - 1),
        (hole.0, hole.3 + 1, hole.2, block.3),
        (hole.2 + 1, block.1, block.2, block.3),
    ]
    .into_iter()
    .filter(|part| part.0 <= part.2 && part.1 <= part.3)
    .collect()
}

fn without_all(block: Block, holes: &[Block]) -> Vec<Block> {
    holes.iter().fold(vec![block], |parts, hole| {
        parts
            .into_iter()
            .flat_map(|part| without(part, *hole))
            .collect()
    })
}

// The same cells in fewer blocks: those one under the other become one, and then those side by
// side. A file often has a rule for each cell of a column.
fn joined(mut blocks: Vec<Block>) -> Vec<Block> {
    blocks.sort_unstable_by_key(|block| (block.1, block.3, block.0));
    blocks.dedup_by(|next, last| {
        let joins = (next.1, next.3) == (last.1, last.3) && next.0 <= last.2 + 1;
        if joins {
            last.2 = last.2.max(next.2);
        }
        joins
    });
    blocks.sort_unstable_by_key(|block| (block.0, block.2, block.1));
    blocks.dedup_by(|next, last| {
        let joins = (next.0, next.2) == (last.0, last.2) && next.1 <= last.3 + 1;
        if joins {
            last.3 = last.3.max(next.3);
        }
        joins
    });
    blocks
}

fn first_cell(blocks: &[Block]) -> Option<(i32, i32)> {
    blocks.first().map(|block| (block.0, block.1))
}

// A relative reference of a formula that moves with the cell it reads is as far from it as before.
fn formula_moved_too(leaf: &mut Node, (down, right): (i32, i32)) {
    let keep_offset = |line: &mut i32, is_absolute: bool, delta: i32| {
        if !is_absolute {
            *line -= delta;
        }
    };
    match leaf {
        Node::ReferenceKind {
            absolute_row,
            absolute_column,
            row,
            column,
            ..
        } => {
            keep_offset(row, *absolute_row, down);
            keep_offset(column, *absolute_column, right);
        }
        Node::RangeKind {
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
            keep_offset(row1, *absolute_row1, down);
            keep_offset(column1, *absolute_column1, right);
            keep_offset(row2, *absolute_row2, down);
            keep_offset(column2, *absolute_column2, right);
        }
        _ => {}
    }
}

fn range_text(blocks: &[Block]) -> String {
    let parts: Vec<String> = blocks
        .iter()
        .filter_map(|block| {
            let first = format!("{}{}", number_to_column(block.1)?, block.0);
            let last = format!("{}{}", number_to_column(block.3)?, block.2);
            Some(if first == last {
                first
            } else {
                format!("{first}:{last}")
            })
        })
        .collect();
    parts.join(" ")
}

/// A cut, and the cells whose rules it brings to the target.
struct Cut<'a> {
    area: &'a Area,
    target: &'a Area,
    target_sheet_name: String,
    landed: Vec<Block>,
}

impl Cut<'_> {
    fn delta(&self) -> (i32, i32) {
        (
            self.target.row - self.area.row,
            self.target.column - self.area.column,
        )
    }

    // Where the cells of a rule that are cut land. A range with a part that does not read as
    // cells would lose it if it were written again, so its rule keeps its cells.
    fn landing_of(&self, sheet: u32, range: &str, blocks: &[Block]) -> Vec<Block> {
        if sheet != self.area.sheet || !reads_whole(range, blocks) {
            return Vec::new();
        }
        let cut = block_of(self.area);
        let (down, right) = self.delta();
        blocks
            .iter()
            .filter_map(|block| common_part(*block, cut))
            .map(|(row1, column1, row2, column2)| {
                (row1 + down, column1 + right, row2 + down, column2 + right)
            })
            .collect()
    }

    // The cells of a rule that neither move nor get the rule of the cells that land on them.
    fn left_of(&self, sheet: u32, range: &str, blocks: &[Block]) -> Vec<Block> {
        if !reads_whole(range, blocks) {
            return blocks.to_vec();
        }
        let mut left = blocks.to_vec();
        if sheet == self.area.sheet {
            let cut = block_of(self.area);
            left = left
                .into_iter()
                .flat_map(|block| without(block, cut))
                .collect();
        }
        if sheet == self.target.sheet {
            let landing = block_of(self.target);
            left = left
                .into_iter()
                .flat_map(|block| match common_part(block, landing) {
                    Some(_) => without_all(block, &self.landed),
                    None => vec![block],
                })
                .collect();
        }
        left
    }
}

fn reads_whole(range: &str, blocks: &[Block]) -> bool {
    blocks.len() == range.split_whitespace().count()
}

impl Model<'_> {
    /// The rules that a cut of `area` to `target` changes, by sheet and index.
    pub(crate) fn rules_after_cut(
        &mut self,
        area: &Area,
        target: &Area,
    ) -> Result<Vec<RuleAfterCut>, String> {
        if area == target {
            return Ok(Vec::new());
        }
        let mut cut = Cut {
            area,
            target,
            target_sheet_name: self.workbook.worksheet(target.sheet)?.get_name(),
            landed: Vec::new(),
        };
        for rule in &self.workbook.worksheet(area.sheet)?.conditional_formatting {
            let landed = cut.landing_of(area.sheet, &rule.range, &parse_sqref(&rule.range));
            cut.landed.extend(landed);
        }
        cut.landed = joined(cut.landed);
        if cut.landed.len() > MAX_HOLES {
            cut.landed.clear();
        }

        let mut changed = Vec::new();
        for (sheet, name) in (0u32..).zip(self.workbook.get_worksheet_names()) {
            let rules = self
                .workbook
                .worksheet(sheet)?
                .conditional_formatting
                .clone();
            for (index, old) in rules.into_iter().enumerate() {
                let rule = (old.range, old.cf_rule);
                let (stays, lands) = self.rule_after_cut(&rule, (sheet, &name), &cut);
                if lands.is_none() && stays.as_ref() == Some(&rule) {
                    continue;
                }
                for (_, written) in stays.iter().chain(&lands) {
                    check_rule_length(written)?;
                }
                changed.push(RuleAfterCut {
                    sheet,
                    index,
                    priority: old.priority,
                    stays,
                    lands,
                });
            }
        }
        Ok(changed)
    }

    fn rule_after_cut(
        &mut self,
        (range, rule): &RuleOver,
        (sheet, sheet_name): (u32, &str),
        cut: &Cut,
    ) -> (Option<RuleOver>, Option<RuleOver>) {
        let blocks = parse_sqref(range);
        let Some(anchor) = top_left(&blocks) else {
            return (Some((range.clone(), rule.clone())), None);
        };
        let landed = cut.landing_of(sheet, range, &blocks);
        let left = cut.left_of(sheet, range, &blocks);
        let changes_sheet = cut.area.sheet != cut.target.sheet;

        let lands = top_left(&landed).filter(|_| changes_sheet).map(|first| {
            // Read from its new sheet, even what it named by its place alone in the old one.
            let rule = self.with_formulas(rule, sheet_name, (anchor, first), |_| false);
            (range_text(&landed), rule)
        });

        let moves_whole = left.is_empty() && !changes_sheet;
        let mut kept = left;
        if !changes_sheet {
            kept.extend(landed);
        }
        let (Some(first), Some(written_from)) = (first_cell(&kept), top_left(&kept)) else {
            return (None, lands);
        };
        // Excel follows the cells that the first cell of the rule reads, and takes the others along.
        let read_from = first_cell(&blocks).filter(|_| moves_whole).unwrap_or(first);
        let context = MoveContext {
            source_sheet_name: sheet_name,
            row: read_from.0,
            column: read_from.1,
            formula_moves: false,
            area: cut.area,
            target_sheet: cut.target.sheet,
            target_sheet_name: &cut.target_sheet_name,
            row_delta: cut.delta().0,
            column_delta: cut.delta().1,
        };
        let written = self.with_formulas(rule, sheet_name, (anchor, written_from), |node| {
            let mut follows = false;
            change_leaves(node, &mut |leaf| {
                if let Some(moved) = moved_whole_node(leaf, &context) {
                    *leaf = moved;
                    if moves_whole {
                        formula_moved_too(leaf, cut.delta());
                    }
                    follows = true;
                }
            });
            follows
        });
        let range = if kept == blocks {
            range.clone()
        } else {
            range_text(&kept)
        };
        (Some((range, written)), lands)
    }

    // The rule with its formulas read from a cell, changed, and written for another one. Those
    // that end up the same keep their text.
    fn with_formulas(
        &mut self,
        rule: &CfRule,
        sheet_name: &str,
        (from, to): ((i32, i32), (i32, i32)),
        mut change: impl FnMut(&mut Node) -> bool,
    ) -> CfRule {
        let cell = |(row, column): (i32, i32)| CellReferenceRC {
            sheet: sheet_name.to_string(),
            row,
            column,
        };
        let mut rule = rule.clone();
        for formula in rule_formulas(&mut rule) {
            let trimmed = formula.trim();
            let (sign, body) = match trimmed.strip_prefix('=') {
                Some(body) => ("=", body),
                None => ("", trimmed),
            };
            // The formulas of the rules are kept in English.
            let mut node = self.parse_internal_formula(body, &cell(from));
            if change(&mut node) || from != to {
                *formula = format!("{sign}{}", to_english_string(&node, &cell(to)));
            }
        }
        rule
    }
}

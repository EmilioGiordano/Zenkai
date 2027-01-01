use std::collections::HashSet;
use std::mem::size_of;

use crate::{
    cell_areas::{CellArea, CellSet},
    cell_hash::CellHashMap,
    cell_store::CellStore,
    cf_index::{CfIndex, AREA_BYTES},
    cf_parts::{parts_of, parts_of_rule, Parts, STOPS},
    cf_results::{CfResults, Given},
    cf_room::CfSink,
    cf_types::{CfCellResult, CfRule, Cfvo},
    conditional_formatting::parse_sqref,
    dependency_index::{
        hidden_rows_read, precedent_rects, precedents_by_offset, OffsetPrecedent, PrecedentRect,
        SheetsRead,
    },
    expressions::{parser::Node, types::CellReferenceRC},
    kept_bytes::kept_by,
    name_dependencies::Names,
    types::{Cell, Dxf, Worksheet},
    Model,
};

// (first row, first column, last row, last column)
pub(crate) type Rect = (i32, i32, i32, i32);

// A rule updated for a list of cells costs one evaluation of the rule per cell, as a whole
// pass does; past this many cells the rule is evaluated over its whole range instead.
const MAX_PARTIAL_CELLS: usize = 4096;
// A cell is visited once per range of the rule holding it, and each visit is a rectangle of
// 16 bytes, so this bounds the list to 256 KiB however many ranges a hostile file gives
// the rule. Past it the rule is evaluated over its whole range.
const MAX_PARTIAL_VISITS: usize = 16_384;
// A reference that moves with the cell lists the same reader once for each changed cell it reads.
// The room for `MAX_PARTIAL_CELLS` holds one such reference to about a quarter of this, so only a
// rule with several long ones passes it, and is then evaluated over its whole range.
const MAX_LISTED_READERS: usize = MAX_PARTIAL_CELLS * MAX_PARTIAL_CELLS;
// Checking a cell against every range of a rule is skipped past this many ranges, for the
// box around them: a cell outside it is outside every range, one inside it only makes the
// rule be evaluated over its whole range, which is always right.
const MAX_CHECKED_RANGES: usize = 64;
// The most checks made to find what changed cells change in the conditional formats without
// comparing them with applying the formats whole. In a release build a check took 0.4 to 0.9 ns,
// so this is under 0.05 s, which is not worth a comparison of estimates.
pub(crate) const MAX_FORMATS_CHECKS: usize = 50_000_000;
// The checks taken to be worth half of applying a rule to a cell of its range: the low end of the
// 170 to 800 measured, for opening a file with 200 long rules to apply them whole, which is faster.
// It costs up to some 5 times the checks when no changed cell reaches the rules.
pub(crate) const CHECKS_PER_CELL: usize = 175;
// As above for a formula rule, whose cells took up to 0.8 us with cheaper checks. One that reads
// long ranges takes longer, which is not counted.
pub(crate) const CHECKS_PER_FORMULA_CELL: usize = 325;
// As above for a rule that formats only the first or last values, at 0.1 us a cell. Most of the
// time of the others goes into keeping what they give to each cell.
pub(crate) const CHECKS_PER_RANKED_CELL: usize = 50;

// How many cells of a rule that is left out are evaluated again for each of them that changed, to
// see whether it fits now: 3 to 13 ms at the time a cell takes above. The cells changed by several
// edits add up, so a long rule is tried again only once many of its cells changed.
pub(crate) const TRIED_PER_CHANGED_CELL: usize = 16_384;

// What decides the result of a rule at a cell.
enum Scope {
    // The cell alone, and the formulas the rule is given.
    Cell,
    // Every cell of the range, as a minimum, a mean, a rank or a count of duplicates does.
    Range,
    // The cells the formula reads, wherever they are.
    Formula,
}

fn scope(rule: &CfRule) -> Scope {
    match rule {
        CfRule::CellIs { .. }
        | CfRule::Text { .. }
        | CfRule::TimePeriod { .. }
        | CfRule::Blanks { .. }
        | CfRule::NotBlanks { .. }
        | CfRule::Errors { .. }
        | CfRule::NoErrors { .. } => Scope::Cell,
        CfRule::Formula { .. } => Scope::Formula,
        CfRule::ColorScale { .. }
        | CfRule::DataBar { .. }
        | CfRule::IconSet { .. }
        | CfRule::IconRating { .. }
        | CfRule::AboveAverage { .. }
        | CfRule::BelowAverage { .. }
        | CfRule::Top10 { .. }
        | CfRule::Bottom10 { .. }
        | CfRule::DuplicateValues { .. }
        | CfRule::UniqueValues { .. } => Scope::Range,
    }
}

// The cells outside its range a rule reads.
enum Reads {
    Nothing,
    // A volatile formula reads what it cannot tell beforehand.
    Always,
    Cells(Vec<PrecedentRect>),
}

// How the references of a formula rule shift from one cell to the next, to tell which cells
// read an edited one.
struct Readers {
    anchor: (i32, i32),
    precedents: Vec<OffsetPrecedent>,
}

enum Refresh {
    Nothing,
    Cells(Vec<(i32, i32)>),
    Whole,
}

// What one rule of a sheet gave to its cells, kept apart so a rule can be evaluated again
// without the others. A cell holds its results in the order the rule produced them, each
// with whether the rule stops the lower priority ones.
pub(crate) struct CfRun {
    rule: CfRule,
    ranges: Vec<Rect>,
    bounds: Rect,
    reads: Reads,
    readers: Option<Readers>,
    // Where the rule calls SUBTOTAL: hiding or showing rows there changes no cell, so its
    // reads miss it.
    hidden_rows_read: Option<SheetsRead>,
    // The day of the last evaluation, for the rules that depend on today.
    day: Option<i64>,
    results: CfResults,
    // What the rule gives to every position of its range that holds no cell.
    blanks: Vec<Given>,
}

// The rules of a sheet in priority order, the one that wins last, with the index `cf_results`
// finds the ones of a cell through. A rule is in the index at a cell exactly when its results hold
// the cell, and with its areas exactly when it formats blanks.
#[derive(Default)]
pub(crate) struct CfSheet {
    runs: Vec<CfRun>,
    // How many of them, the first ones, give nothing because what they give did not fit in
    // memory. Every rule that wins over one that is shown is shown too, so a cell never looks
    // as if a rule that wins had not matched.
    left_out: usize,
    // What was left for the last one of those, and was not enough.
    not_enough: u64,
    // How many cells that one could give something else to changed since.
    changed: usize,
    index: CfIndex,
    // All that the rules may change: once the last ones have, no other tells how a cell looks.
    parts: Parts,
}

impl CfSheet {
    fn index_blanks(&mut self, dxfs: &[Dxf]) {
        let parts = self.runs.iter().map(|run| run.blank_parts(dxfs)).collect();
        let areas = (0u32..)
            .zip(&self.runs)
            .filter(|(_, run)| run.formats_blanks())
            .flat_map(|(at, run)| run.ranges.iter().map(move |&area| (area, at)))
            .collect();
        self.index.set_blank_areas(areas, parts);
    }

    // What the rule holds, and the index it shares with the others of the sheet.
    fn bytes_with(&self, at: usize) -> u64 {
        self.runs[at].held_bytes() + self.index.bytes() as u64
    }

    fn held_bytes(&self) -> u64 {
        let runs = self.runs.iter().map(CfRun::held_bytes);
        self.index.bytes() as u64 + runs.sum::<u64>()
    }

    fn remove_results(&mut self, at: usize) {
        for cell in std::mem::take(&mut self.runs[at].results).cells() {
            self.index.remove(cell, at as u32);
        }
    }

    // Whether to evaluate the first rule left out again, after an edit that changes `refresh` of it
    // and with `left` bytes for what it gives. Evaluating it for nothing may take as long as a
    // whole pass, so a long rule may come back some edits late, or at the next whole pass.
    fn may_fit_now(&mut self, refresh: &Refresh, cells: usize, left: u64) -> bool {
        let changed = match refresh {
            Refresh::Nothing => 0,
            Refresh::Cells(cells) => cells.len(),
            Refresh::Whole => return true,
        };
        self.changed = self.changed.saturating_add(changed);
        left > enough_to_try(self.not_enough)
            || (changed != 0 && self.changed.saturating_mul(TRIED_PER_CHANGED_CELL) >= cells)
    }
}

// A cell kept only for its style holds nothing a rule reads, so it counts as a position
// without a cell and takes the rule's blank result: a style change, which an incremental
// update does not see, then changes no result.
pub(crate) fn cell_with_value(sheet_data: &CellStore, row: i32, column: i32) -> Option<&Cell> {
    sheet_data
        .get(row, column)
        .filter(|cell| !matches!(cell, Cell::EmptyCell { .. }))
}

pub(crate) fn inside((row1, column1, row2, column2): Rect, row: i32, column: i32) -> bool {
    (row1..=row2).contains(&row) && (column1..=column2).contains(&column)
}

fn cells_in((row1, column1, row2, column2): Rect) -> usize {
    let lines = |first: i32, last: i32| i64::from(last) - i64::from(first) + 1;
    let lines = |first, last| usize::try_from(lines(first, last)).unwrap_or(0);
    lines(row1, row2).saturating_mul(lines(column1, column2))
}

pub(crate) fn bounding_box(rects: impl Iterator<Item = Rect>) -> Option<Rect> {
    rects.reduce(|one, other| {
        (
            one.0.min(other.0),
            one.1.min(other.1),
            one.2.max(other.2),
            one.3.max(other.3),
        )
    })
}

fn intersection(
    (row1, column1, row2, column2): Rect,
    (other_row1, other_column1, other_row2, other_column2): Rect,
) -> Option<Rect> {
    let rect = (
        row1.max(other_row1),
        column1.max(other_column1),
        row2.min(other_row2),
        column2.min(other_column2),
    );
    (rect.0 <= rect.2 && rect.1 <= rect.3).then_some(rect)
}

// What the sheets after each one hold of the memory for the results.
fn held_after_each(sheets: &[CfSheet]) -> Vec<u64> {
    let mut later = 0;
    let after = sheets.iter().rev().map(|sheet| {
        let after = later;
        later += sheet.held_bytes();
        after
    });
    let mut after: Vec<u64> = after.collect();
    after.reverse();
    after
}

// A rule that did not fit in `not_enough` bytes is tried again once an eighth more is left, so
// that the work done in vain is at most some nine times the results that were given back.
fn enough_to_try(not_enough: u64) -> u64 {
    not_enough.saturating_add(not_enough / 8)
}

fn formula_body(formula: &str) -> Option<&str> {
    let body = formula.trim().strip_prefix('=').unwrap_or(formula.trim());
    (!body.is_empty()).then_some(body)
}

fn formula_of(cfvo: &Cfvo) -> Option<&str> {
    match cfvo {
        Cfvo::Formula(formula) => Some(formula.as_str()),
        _ => None,
    }
}

// The formulas a rule evaluates once, apart from the one of a formula rule.
fn threshold_formulas(rule: &CfRule) -> Vec<&str> {
    match rule {
        CfRule::CellIs {
            formula, formula2, ..
        } => std::iter::once(formula.as_str())
            .chain(formula2.as_deref())
            .collect(),
        CfRule::ColorScale { thresholds } => thresholds
            .iter()
            .filter_map(|threshold| formula_of(&threshold.cfvo))
            .collect(),
        CfRule::DataBar { min, max, .. } => min.iter().chain(max).filter_map(formula_of).collect(),
        CfRule::IconSet { thresholds, .. } => thresholds
            .iter()
            .filter_map(|threshold| formula_of(&threshold.cfvo))
            .collect(),
        CfRule::IconRating { thresholds, .. } => thresholds
            .iter()
            .filter_map(|(cfvo, _)| formula_of(cfvo))
            .collect(),
        _ => Vec::new(),
    }
}

fn reads_of(rects: Vec<PrecedentRect>) -> Reads {
    if rects.is_empty() {
        Reads::Nothing
    } else {
        Reads::Cells(rects)
    }
}

struct ChangedOnSheet {
    sheet: u32,
    cells: Vec<(i32, i32)>,
    bounds: Rect,
}

// Changed cells by sheet, so that a rule looks only at those of the sheets it covers or reads,
// and at none when it is away from the box around them.
struct Changed<'c> {
    set: &'c CellSet,
    sheets: CellHashMap<u32, ChangedOnSheet>,
}

impl<'c> Changed<'c> {
    fn of(set: &'c CellSet) -> Changed<'c> {
        let mut sheets: CellHashMap<u32, ChangedOnSheet> = CellHashMap::default();
        for (sheet, row, column) in set.iter() {
            let on_sheet = sheets.entry(sheet).or_insert_with(|| ChangedOnSheet {
                sheet,
                cells: Vec::new(),
                bounds: (row, column, row, column),
            });
            let (row1, column1, row2, column2) = on_sheet.bounds;
            on_sheet.bounds = (
                row1.min(row),
                column1.min(column),
                row2.max(row),
                column2.max(column),
            );
            on_sheet.cells.push((row, column));
        }
        Changed { set, sheets }
    }

    // The changed cells of the sheet, when the box around them meets `rect`.
    fn near(&self, sheet: u32, rect: Rect) -> Option<&ChangedOnSheet> {
        let on_sheet = self.sheets.get(&sheet)?;
        intersection(on_sheet.bounds, rect).map(|_| on_sheet)
    }

    fn near_precedent(
        &self,
        &(sheet, row1, column1, row2, column2): &PrecedentRect,
    ) -> Option<&ChangedOnSheet> {
        self.near(sheet, (row1, column1, row2, column2))
    }

    fn has_any_in(&self, precedent: &PrecedentRect) -> bool {
        let &(sheet, row1, column1, row2, column2) = precedent;
        self.near_precedent(precedent).is_some()
            && self.set.has_any_in(&CellArea {
                sheet,
                first: (row1, column1),
                last: (row2, column2),
            })
    }
}

impl CfRun {
    // What is known of the rule, which stays when it is left out: the file bounds it.
    fn own_bytes(&self) -> u64 {
        let ranges = self.ranges.len().saturating_mul(size_of::<Rect>());
        ranges.saturating_add(size_of::<CfRun>() + size_of::<Parts>()) as u64
    }

    // What its areas take in the index, where only the rules that format blanks have them.
    fn indexed_bytes(&self) -> u64 {
        if self.formats_blanks() {
            self.ranges.len().saturating_mul(AREA_BYTES) as u64
        } else {
            0
        }
    }

    fn held_bytes(&self) -> u64 {
        self.results.bytes() as u64 + self.indexed_bytes()
    }

    // Where the rule may give something else once the `changed` cells changed.
    fn refresh(
        &self,
        sheet: u32,
        changed: &Changed,
        sheets_with_rows_shown_or_hidden: &[u32],
        today: Option<i64>,
    ) -> Refresh {
        let shows_or_hides = |read: SheetsRead| read.any_of(sheets_with_rows_shown_or_hidden);
        let stale_day = matches!(self.rule, CfRule::TimePeriod { .. }) && self.day != today;
        if self.hidden_rows_read.is_some_and(shows_or_hides)
            || stale_day
            || matches!(self.reads, Reads::Always)
        {
            return Refresh::Whole;
        }
        let own = changed.near(sheet, self.bounds);
        let own = own.map_or(&[][..], |on_sheet| on_sheet.cells.as_slice());
        let refresh = match scope(&self.rule) {
            Scope::Range => {
                if self.reads_changed(changed)
                    || own.iter().any(|&(row, column)| self.holds(row, column))
                {
                    Refresh::Whole
                } else {
                    Refresh::Nothing
                }
            }
            Scope::Cell => {
                if self.reads_changed(changed) {
                    Refresh::Whole
                } else {
                    let own = self.cells_changed_inside(own);
                    if own.is_empty() {
                        Refresh::Nothing
                    } else {
                        Refresh::Cells(own)
                    }
                }
            }
            Scope::Formula => match &self.readers {
                Some(readers) if !self.many_ranges() => {
                    self.cells_reading(readers, changed, MAX_LISTED_READERS)
                }
                _ if self.reads_changed(changed) => Refresh::Whole,
                _ => Refresh::Nothing,
            },
        };
        match refresh {
            Refresh::Cells(cells)
                if cells.len() > MAX_PARTIAL_CELLS
                    || cells.len().saturating_mul(self.ranges.len()) > MAX_PARTIAL_VISITS =>
            {
                Refresh::Whole
            }
            refresh => refresh,
        }
    }

    fn reads_changed(&self, changed: &Changed) -> bool {
        match &self.reads {
            Reads::Nothing => false,
            Reads::Always => true,
            Reads::Cells(rects) => rects.iter().any(|rect| changed.has_any_in(rect)),
        }
    }

    // The precedents of a formula rule that may read a changed cell, each with those of its
    // sheet. `reads` holds the box each one reaches, in the same order.
    fn precedents_near<'r>(
        &'r self,
        readers: &'r Readers,
        changed: &'r Changed<'r>,
    ) -> impl Iterator<Item = (&'r OffsetPrecedent, &'r ChangedOnSheet)> {
        let rects = match &self.reads {
            Reads::Cells(rects) => rects.as_slice(),
            Reads::Nothing | Reads::Always => &[],
        };
        let precedents = readers.precedents.iter().zip(rects);
        precedents
            .filter_map(move |(precedent, rect)| Some((precedent, changed.near_precedent(rect)?)))
    }

    // How many times `refresh` may look at a changed cell to find what it changes.
    fn checks(&self, sheet: u32, changed: &Changed) -> usize {
        let ranges = if self.many_ranges() {
            1
        } else {
            self.ranges.len()
        };
        let reads = || match &self.reads {
            Reads::Cells(rects) => {
                let near = rects.iter().filter_map(|rect| changed.near_precedent(rect));
                let looked_at = changed.set.areas().len() + changed.set.single_cells().len();
                near.count().saturating_mul(looked_at)
            }
            Reads::Nothing | Reads::Always => 0,
        };
        match (scope(&self.rule), &self.readers) {
            _ if matches!(self.reads, Reads::Always) => 0,
            (Scope::Formula, Some(readers)) if !self.many_ranges() => self
                .precedents_near(readers, changed)
                .map(|(_, on_sheet)| on_sheet.cells.len().saturating_mul(ranges))
                .fold(0, usize::saturating_add),
            (Scope::Formula, _) => reads(),
            (Scope::Cell | Scope::Range, _) => {
                let own = changed.near(sheet, self.bounds);
                let own = own.map_or(0, |on_sheet| on_sheet.cells.len().saturating_mul(ranges));
                own.saturating_add(reads())
            }
        }
    }

    // What evaluating the rule over its whole range costs, as the checks taken for half of it.
    fn checks_worth_evaluating(&self) -> usize {
        let checks_per_cell = match &self.rule {
            CfRule::Formula { .. } => CHECKS_PER_FORMULA_CELL,
            CfRule::Top10 { .. } | CfRule::Bottom10 { .. } => CHECKS_PER_RANKED_CELL,
            _ => CHECKS_PER_CELL,
        };
        self.cells().saturating_mul(checks_per_cell)
    }

    fn cells(&self) -> usize {
        let cells = self.ranges.iter().copied().map(cells_in);
        cells.fold(0, usize::saturating_add)
    }

    fn many_ranges(&self) -> bool {
        self.ranges.len() > MAX_CHECKED_RANGES
    }

    // Past `MAX_CHECKED_RANGES` areas a blank position is not looked for in each of them,
    // so such a rule formats no blank.
    fn formats_blanks(&self) -> bool {
        !self.blanks.is_empty() && !self.many_ranges()
    }

    fn blank_parts(&self, dxfs: &[Dxf]) -> Parts {
        self.blanks.iter().fold(0, |parts, (result, stop_if_true)| {
            let stops = if *stop_if_true { STOPS } else { 0 };
            parts | parts_of(result, dxfs) | stops
        })
    }

    fn holds(&self, row: i32, column: i32) -> bool {
        if self.many_ranges() {
            inside(self.bounds, row, column)
        } else {
            self.ranges.iter().any(|&rect| inside(rect, row, column))
        }
    }

    fn cells_changed_inside(&self, changed: &[(i32, i32)]) -> Vec<(i32, i32)> {
        changed
            .iter()
            .copied()
            .filter(|&(row, column)| self.holds(row, column))
            .collect()
    }

    // The cells of the range whose formula reads one of the `changed` cells, or the whole range
    // once more than `most_listed` readers were listed.
    fn cells_reading(&self, readers: &Readers, changed: &Changed, most_listed: usize) -> Refresh {
        let mut cells: HashSet<(i32, i32)> = HashSet::new();
        // Changed cells read through an absolute reference all have the same readers.
        let mut areas_listed: HashSet<Rect> = HashSet::new();
        let may_repeat = changed.set.len() > 1;
        let mut listed = 0;
        for (precedent, on_sheet) in self.precedents_near(readers, changed) {
            for &(row, column) in &on_sheet.cells {
                let cell = (on_sheet.sheet, row, column);
                let Some(area) = precedent.readers_of(cell, readers.anchor) else {
                    continue;
                };
                for &rect in &self.ranges {
                    let Some(area) = intersection(area, rect) else {
                        continue;
                    };
                    if may_repeat && !areas_listed.insert(area) {
                        continue;
                    }
                    let (row1, column1, row2, column2) = area;
                    let size = cells_in(area);
                    if size > MAX_PARTIAL_CELLS.saturating_sub(cells.len()) {
                        return Refresh::Whole;
                    }
                    listed += size;
                    if listed > most_listed {
                        return Refresh::Whole;
                    }
                    #[cfg(test)]
                    crate::cf_index::checks::count(size);
                    for row in row1..=row2 {
                        for column in column1..=column2 {
                            cells.insert((row, column));
                        }
                    }
                }
            }
        }
        if cells.is_empty() {
            Refresh::Nothing
        } else {
            Refresh::Cells(cells.into_iter().collect())
        }
    }
}

impl Model<'_> {
    /// Evaluates all conditional formatting rules for the workbook.
    ///
    /// Starts at each sheet with the rule of the highest priority number, which wins over the
    /// others. What each rule gives to its cells is kept apart, in `cf_runs`, and merged by
    /// `get_extended_style_for_cell`. The first rule of a sheet whose results do not fit in the
    /// memory for them is left out, and so are the ones it wins over: see
    /// [Model::conditional_formatting_rules_left_out()].
    pub fn evaluate_conditional_formatting(&mut self) {
        self.with_room_for_lambdas(Self::evaluate_every_rule);
    }

    fn evaluate_every_rule(&mut self) {
        self.conditional_formatting_evaluations += 1;
        // No rule reads what another gave, and keeping it would hold every result twice.
        self.cf_runs = Vec::new();
        self.start_cf_room();
        // Working out a rule changes no cell, so the ranges its formulas read are shared too.
        self.range_totals.start();
        self.ordered_ranges.start();
        let today = self.cf_today();
        let sheet_count = self.workbook.worksheets.len();
        let mut sheets = Vec::with_capacity(sheet_count);
        for sheet_idx in 0..sheet_count {
            let mut cfs = self.workbook.worksheets[sheet_idx]
                .conditional_formatting
                .clone();
            cfs.sort_by_key(|cf| cf.priority);
            let sheet = sheet_idx as u32;
            let mut cf_sheet = CfSheet::default();
            for cf in cfs {
                let mut ranges = parse_sqref(&cf.range);
                // A repeated area would only repeat its results.
                let mut seen = HashSet::new();
                ranges.retain(|rect| seen.insert(*rect));
                let Some(bounds) = bounding_box(ranges.iter().copied()) else {
                    continue;
                };
                let (reads, readers, hidden_rows_read) = self.cf_reads(sheet, &cf.cf_rule, &ranges);
                let run = CfRun {
                    rule: cf.cf_rule,
                    ranges,
                    bounds,
                    reads,
                    readers,
                    hidden_rows_read,
                    day: None,
                    results: CfResults::default(),
                    blanks: Vec::new(),
                };
                self.cf_room.take(run.own_bytes());
                cf_sheet.runs.push(run);
            }
            cf_sheet.left_out = cf_sheet.runs.len();
            let dxfs = &self.workbook.styles.dxfs;
            let parts = cf_sheet
                .runs
                .iter()
                .map(|run| parts_of_rule(&run.rule, dxfs));
            cf_sheet.parts = parts.fold(0, |all, parts| all | parts);
            sheets.push(cf_sheet);
        }
        // Once what is known of every rule is counted, as it is when an edit updates them.
        for (sheet, cf_sheet) in (0u32..).zip(&mut sheets) {
            self.evaluate_cf_left_out(sheet, cf_sheet, today, 0);
            cf_sheet.index_blanks(&self.workbook.styles.dxfs);
        }
        self.cf_runs = sheets;
        self.range_totals.finish();
        self.ordered_ranges.finish();
    }

    fn start_cf_room(&mut self) {
        self.cf_room.start();
        let has_rules = |sheet: &Worksheet| !sheet.conditional_formatting.is_empty();
        if self.workbook.worksheets.iter().any(has_rules) {
            self.count_what_rules_share_memory_with();
        }
    }

    // Reads every cell when it is to be counted, and nothing otherwise. Returns whether it was.
    fn count_what_rules_share_memory_with(&mut self) -> bool {
        let is_due = !self.cf_room.is_counted();
        if is_due {
            self.cf_room.count(kept_by(&self.workbook));
        }
        is_due
    }

    // Evaluates the rules of the sheet that are left out, from the one that wins on, until one
    // does not fit. False when one fits only in the `later` bytes that the sheets after this one
    // hold, which a whole pass gives out after this sheet.
    fn evaluate_cf_left_out(
        &mut self,
        sheet: u32,
        cf_sheet: &mut CfSheet,
        today: Option<i64>,
        later: u64,
    ) -> bool {
        self.cf_room.give_back(later);
        let mut takes_from_later = false;
        while let Some(at) = cf_sheet.left_out.checked_sub(1) {
            let left = self.cf_room.left();
            if !self.evaluate_cf_run(sheet, cf_sheet, at, today) {
                cf_sheet.not_enough = left;
                cf_sheet.changed = 0;
                break;
            }
            cf_sheet.left_out = at;
            takes_from_later = self.cf_room.left() < later;
            if takes_from_later {
                break;
            }
        }
        self.cf_room.take(later);
        !takes_from_later
    }

    /// How many conditional formatting rules the last evaluation left out because what they give
    /// to the cells did not fit in the memory for it. The rules stay in the workbook.
    pub fn conditional_formatting_rules_left_out(&self) -> usize {
        self.cf_runs.iter().map(|sheet| sheet.left_out).sum()
    }

    #[cfg(test)]
    pub(crate) fn cf_rules_left_out_of(&self, sheet: u32) -> usize {
        self.cf_runs[sheet as usize].left_out
    }

    /// What the results of every rule and their indexes are counted as, and what they take.
    #[cfg(test)]
    pub(crate) fn cf_counted_and_allocated_bytes(&self) -> (usize, usize) {
        let counted = self.cf_runs.iter().map(|sheet| {
            let results = sheet.runs.iter().map(|run| run.results.bytes());
            sheet.index.bytes() + results.sum::<usize>()
        });
        let allocated = self.cf_runs.iter().map(|sheet| {
            let results = sheet.runs.iter().map(|run| run.results.allocated_bytes());
            sheet.index.allocated_bytes() + results.sum::<usize>()
        });
        (counted.sum(), allocated.sum())
    }

    /// Lowers the memory for what the conditional formatting rules give, from the next time they
    /// are all evaluated on. It is otherwise what the workbook leaves of its open budget, which is
    /// counted again once many cells were written.
    pub fn limit_conditional_formatting(&mut self, bytes: u64) {
        self.cf_room.lower_limit(bytes);
    }

    // Whether finding what the `changed` cells change costs clearly more than applying every rule.
    fn is_whole_pass_cheaper(&self, changed: &Changed) -> bool {
        let runs = || {
            let sheets = (0u32..).zip(&self.cf_runs);
            sheets.flat_map(|(sheet, cf_sheet)| {
                let runs = &cf_sheet.runs[cf_sheet.left_out..];
                runs.iter().map(move |run| (sheet, run))
            })
        };
        let checks = runs().fold(0usize, |checks, (sheet, run)| {
            checks.saturating_add(run.checks(sheet, changed))
        });
        checks > MAX_FORMATS_CHECKS
            && checks
                > runs().fold(0usize, |worth, (_, run)| {
                    worth.saturating_add(run.checks_worth_evaluating())
                })
    }

    /// Updates the conditional formats after the `changed` cells were evaluated: only where they
    /// can change something, or whole when finding that costs clearly more. Both give the same.
    pub(crate) fn update_formats(
        &mut self,
        changed: &CellSet,
        sheets_with_rows_shown_or_hidden: &[u32],
    ) {
        if self.cf_runs.iter().all(|cf_sheet| cf_sheet.runs.is_empty()) {
            return;
        }
        if self.count_what_rules_share_memory_with() && self.cf_room.is_over() {
            self.evaluate_conditional_formatting();
            return;
        }
        let changed = Changed::of(changed);
        let is_whole = self.is_whole_pass_cheaper(&changed);
        #[cfg(test)]
        let is_whole = forced::is_whole().unwrap_or(is_whole);
        if is_whole
            || !self.reevaluate_conditional_formatting(&changed, sheets_with_rows_shown_or_hidden)
        {
            self.evaluate_conditional_formatting();
        }
    }

    // Evaluates again only the rules the `changed` cells, or the rows shown or hidden on
    // `sheets_with_rows_shown_or_hidden`, can change, and in them only the cells they can
    // change when the rule looks at one cell at a time. The result is the one
    // `evaluate_conditional_formatting` gives, provided nothing but the `changed` cells and
    // which rows of those sheets are hidden changed since it ran. A rule that was left out is
    // only tried again when it has a chance to fit, so it may come back later than there. False
    // when what the other rules give fits no more, or when a rule takes the place of some on a
    // later sheet: then only a whole pass tells which to leave out.
    fn reevaluate_conditional_formatting(
        &mut self,
        changed: &Changed,
        sheets_with_rows_shown_or_hidden: &[u32],
    ) -> bool {
        let today = self.cf_today();
        let mut sheets = std::mem::take(&mut self.cf_runs);
        self.range_totals.start();
        self.ordered_ranges.start();
        let rows = sheets_with_rows_shown_or_hidden;
        let mut blanks_changed = vec![false; sheets.len()];
        for ((sheet, cf_sheet), blanks_changed) in
            (0u32..).zip(&mut sheets).zip(&mut blanks_changed)
        {
            for at in cf_sheet.left_out..cf_sheet.runs.len() {
                let run = &cf_sheet.runs[at];
                let formatted_blanks = run.formats_blanks();
                let fits = match run.refresh(sheet, changed, rows, today) {
                    Refresh::Nothing => true,
                    Refresh::Cells(cells) => self.evaluate_cf_cells(sheet, cf_sheet, at, &cells),
                    Refresh::Whole => self.evaluate_cf_run(sheet, cf_sheet, at, today),
                };
                if !fits {
                    self.range_totals.finish();
                    self.ordered_ranges.finish();
                    return false;
                }
                *blanks_changed |= cf_sheet.runs[at].formats_blanks() != formatted_blanks;
            }
        }
        // Once every sheet gave back what it holds no more.
        let later = held_after_each(&sheets);
        let sheets_with_later = (0u32..).zip(&mut sheets).zip(later);
        for (((sheet, cf_sheet), later), blanks_changed) in sheets_with_later.zip(blanks_changed) {
            let first_left_out = cf_sheet.runs[..cf_sheet.left_out].last();
            let refresh =
                first_left_out.map(|run| (run.refresh(sheet, changed, rows, today), run.cells()));
            let left = self.cf_room.left().saturating_add(later);
            let tries_again =
                refresh.is_some_and(|(refresh, cells)| cf_sheet.may_fit_now(&refresh, cells, left));
            if tries_again && !self.evaluate_cf_left_out(sheet, cf_sheet, today, later) {
                self.range_totals.finish();
                self.ordered_ranges.finish();
                return false;
            }
            if blanks_changed || tries_again {
                cf_sheet.index_blanks(&self.workbook.styles.dxfs);
            }
        }
        self.cf_runs = sheets;
        self.range_totals.finish();
        self.ordered_ranges.finish();
        true
    }

    // False when what the rule gives does not fit in the memory for it, and then it gives nothing.
    fn evaluate_cf_run(
        &mut self,
        sheet: u32,
        cf_sheet: &mut CfSheet,
        at: usize,
        today: Option<i64>,
    ) -> bool {
        self.cf_room.give_back(cf_sheet.bytes_with(at));
        cf_sheet.remove_results(at);
        let run = &mut cf_sheet.runs[at];
        run.day = today;
        run.blanks = self.cf_blank_results(sheet, &run.rule);
        self.evaluate_cf_visits(sheet, cf_sheet, at, None)
    }

    // A cell covered by several areas of the range is visited once per area, as a whole
    // pass does, so that it gets the same results.
    fn evaluate_cf_cells(
        &mut self,
        sheet: u32,
        cf_sheet: &mut CfSheet,
        at: usize,
        cells: &[(i32, i32)],
    ) -> bool {
        self.cf_room.give_back(cf_sheet.bytes_with(at));
        let run = &mut cf_sheet.runs[at];
        let mut visits = Vec::with_capacity(cells.len());
        for &(row, column) in cells {
            if run.results.remove((row, column)) {
                cf_sheet.index.remove((row, column), at as u32);
            }
            for &rect in &run.ranges {
                if inside(rect, row, column) {
                    visits.push((row, column, row, column));
                }
            }
        }
        self.evaluate_cf_visits(sheet, cf_sheet, at, Some(&visits))
    }

    // Adds what the rule gives at `visits`, or in its whole range, to what it holds. Nothing that
    // the rule and the index take is to be in the count, where this puts it back.
    fn evaluate_cf_visits(
        &mut self,
        sheet: u32,
        cf_sheet: &mut CfSheet,
        at: usize,
        visits: Option<&[Rect]>,
    ) -> bool {
        let left = self.cf_room.left();
        let run = &mut cf_sheet.runs[at];
        self.cf_sink = CfSink::within(
            left.saturating_sub(run.indexed_bytes()),
            at as u32,
            std::mem::take(&mut run.results),
            std::mem::take(&mut cf_sheet.index),
        );
        let visits = visits.unwrap_or(&run.ranges);
        self.apply_cf_rule(sheet, &run.rule, visits, &run.ranges);
        let sink = std::mem::take(&mut self.cf_sink);
        let is_over = sink.is_over();
        run.results = sink.results;
        cf_sheet.index = sink.index;
        let fits = !is_over && cf_sheet.bytes_with(at) <= left;
        if !fits {
            cf_sheet.remove_results(at);
            cf_sheet.runs[at].blanks = Vec::new();
        }
        cf_sheet.runs[at].results.give_places_back();
        cf_sheet.index.give_places_back();
        self.cf_room.take(cf_sheet.bytes_with(at));
        fits
    }

    /// Returns the cells inside `shown` (first row, first column, last row, last column)
    /// that `rule` would format if it applied to `range` on `sheet`, sorted by row, without
    /// storing the rule or touching what the stored rules gave. A rule that compares each
    /// cell with the whole range, such as duplicate values, still reads all of `range`;
    /// any other reads only what is shown, so the cost follows `shown`. The formulas of
    /// `rule` must be in the internal form the stored rules hold, and its `dxf_id` is not
    /// read.
    pub fn conditional_formatting_matches(
        &mut self,
        sheet: u32,
        range: &str,
        rule: &CfRule,
        shown: (i32, i32, i32, i32),
    ) -> Result<Vec<(i32, i32)>, String> {
        self.workbook.worksheet(sheet)?;
        let mut ranges = parse_sqref(range);
        let mut seen = HashSet::new();
        ranges.retain(|rect| seen.insert(*rect));
        if ranges.is_empty() {
            return Err(format!("Invalid conditional formatting range: '{range}'"));
        }
        let shown_parts: Vec<Rect> = ranges
            .iter()
            .filter_map(|&rect| intersection(rect, shown))
            .collect();
        let visits = match scope(rule) {
            Scope::Range => ranges.clone(),
            Scope::Cell | Scope::Formula => shown_parts.clone(),
        };
        // Dropped below, so it takes nothing from what the stored rules may give.
        self.cf_sink = CfSink::unlimited();
        self.range_totals.start();
        self.ordered_ranges.start();
        self.apply_cf_rule(sheet, rule, &visits, &ranges);
        self.range_totals.finish();
        self.ordered_ranges.finish();
        let found = std::mem::take(&mut self.cf_sink).results;
        let mut cells: HashSet<(i32, i32)> = found
            .cells()
            .filter(|&(row, column)| inside(shown, row, column))
            .collect();
        // As `CfRun::formats_blanks` decides for a stored rule.
        if ranges.len() <= MAX_CHECKED_RANGES && !self.cf_blank_results(sheet, rule).is_empty() {
            let sheet_data = &self.workbook.worksheets[sheet as usize].sheet_data;
            for &(row1, column1, row2, column2) in &shown_parts {
                for row in row1..=row2 {
                    for column in column1..=column2 {
                        if cell_with_value(sheet_data, row, column).is_none() {
                            cells.insert((row, column));
                        }
                    }
                }
            }
        }
        let mut cells: Vec<(i32, i32)> = cells.into_iter().collect();
        cells.sort_unstable();
        Ok(cells)
    }

    pub(crate) fn cf_today(&self) -> Option<i64> {
        crate::tz::excel_serial_for_now(&self.tz, self.evaluation_milliseconds)
            .map(|serial| serial.floor() as i64)
    }

    // The results that tell how a cell looks, in priority order. A rule that stops the others
    // leaves only its own and the ones after it, and of those, the results whose every part a
    // later one changes again are left out. Empty only when no rule formats the cell.
    pub(crate) fn cf_results(&self, sheet: u32, row: i32, column: i32) -> Vec<&CfCellResult> {
        let mut shown = Vec::new();
        let (Some(cf_sheet), Some(worksheet)) = (
            self.cf_runs.get(sheet as usize),
            self.workbook.worksheets.get(sheet as usize),
        ) else {
            return shown;
        };
        let dxfs = &self.workbook.styles.dxfs;
        let blank = cell_with_value(&worksheet.sheet_data, row, column).is_none();
        let mut decided = 0;
        let runs = cf_sheet.index.runs_at(row, column, blank);
        'runs: for &at in runs.iter() {
            #[cfg(test)]
            crate::cf_index::checks::count(1);
            let Some(run) = cf_sheet.runs.get(at as usize) else {
                continue;
            };
            // Without a result of its own, the rule is here for the blanks it formats.
            let results = run.results.get((row, column)).unwrap_or(&run.blanks);
            for (result, stop_if_true) in results.iter().rev() {
                let parts = parts_of(result, dxfs);
                if parts & !decided != 0 {
                    decided |= parts;
                    shown.push(result);
                }
                if *stop_if_true || decided == cf_sheet.parts {
                    break 'runs;
                }
            }
        }
        shown.reverse();
        shown
    }

    // What every rule of the sheet gives to the cell, each with the place of the rule and whether
    // it stops the others: what shows leaves most of it out.
    #[cfg(test)]
    pub(crate) fn every_cf_result(
        &self,
        sheet: u32,
        row: i32,
        column: i32,
    ) -> Vec<(usize, &CfCellResult, bool)> {
        let sheet = sheet as usize;
        let sheet_data = &self.workbook.worksheets[sheet].sheet_data;
        let blank = cell_with_value(sheet_data, row, column).is_none();
        let runs = self
            .cf_runs
            .get(sheet)
            .map_or(&[][..], |sheet| sheet.runs.as_slice());
        let mut every = Vec::new();
        for (at, run) in runs.iter().enumerate() {
            let results = match run.results.get((row, column)) {
                Some(results) => results,
                None if blank && run.formats_blanks() && run.holds(row, column) => &run.blanks,
                None => continue,
            };
            every.extend(results.iter().map(|(result, stops)| (at, result, *stops)));
        }
        every
    }

    fn parse_cf_formula(
        &mut self,
        sheet: u32,
        body: &str,
        (row, column): (i32, i32),
    ) -> Option<Node> {
        let sheet_name = self.workbook.worksheets.get(sheet as usize)?.get_name();
        let context = CellReferenceRC {
            sheet: sheet_name,
            row,
            column,
        };
        // CF formulas are stored internally in English.
        Some(self.parse_internal_formula(body, &context))
    }

    // The node of a formula rule and the cell it is parsed at, which both evaluating the rule
    // and working out what it reads use. The anchor is the top-left of the bounding box of
    // *all* areas: for a rule like "D4:D8 B10:D10" it is B4, not the first area's D4.
    pub(crate) fn parse_cf_rule_formula(
        &mut self,
        sheet: u32,
        formula: &str,
        all_ranges: &[Rect],
    ) -> Option<(Node, (i32, i32))> {
        let anchor = all_ranges
            .iter()
            .map(|&(row, column, _, _)| (row, column))
            .reduce(|(top, left), (row, column)| (top.min(row), left.min(column)))?;
        let body = formula_body(formula)?;
        let node = self.parse_cf_formula(sheet, body, anchor)?;
        Some((node, anchor))
    }

    fn cf_reads(
        &mut self,
        sheet: u32,
        rule: &CfRule,
        ranges: &[Rect],
    ) -> (Reads, Option<Readers>, Option<SheetsRead>) {
        let CfRule::Formula { formula, .. } = rule else {
            let (reads, hidden_rows_read) = self.threshold_reads(sheet, rule);
            return (reads, None, hidden_rows_read);
        };
        let Some((node, anchor)) = self.parse_cf_rule_formula(sheet, formula, ranges) else {
            // Evaluating the rule does nothing when there is no formula to parse.
            return (Reads::Nothing, None, None);
        };
        let hidden_rows = hidden_rows_read(&node);
        let far = ranges
            .iter()
            .map(|&(_, _, row, column)| (row, column))
            .fold(anchor, |(bottom, right), (row, column)| {
                (bottom.max(row), right.max(column))
            });
        let key = (sheet, anchor.0, anchor.1);
        if let Some(precedents) = precedents_by_offset(&node, key, Names::untold()) {
            let shift = (far.0 - anchor.0, far.1 - anchor.1);
            let rects = precedents
                .iter()
                .map(|precedent| precedent.reach(shift))
                .collect();
            return (
                reads_of(rects),
                Some(Readers { anchor, precedents }),
                hidden_rows,
            );
        }
        match precedent_rects(&node, key, (sheet, far.0, far.1), Names::untold()) {
            Some(rects) => (reads_of(rects), None, hidden_rows),
            None => (Reads::Always, None, hidden_rows),
        }
    }

    // `evaluate_formula` reads these as if they were at A1.
    fn threshold_reads(&mut self, sheet: u32, rule: &CfRule) -> (Reads, Option<SheetsRead>) {
        let mut rects = Vec::new();
        let mut hidden_rows = None;
        for formula in threshold_formulas(rule) {
            let Some(body) = formula_body(formula) else {
                continue;
            };
            let Some(node) = self.parse_cf_formula(sheet, body, (1, 1)) else {
                return (Reads::Always, None);
            };
            hidden_rows = match (hidden_rows, hidden_rows_read(&node)) {
                (None, found) | (found, None) => found,
                (Some(one), Some(other)) if one == other => Some(one),
                _ => Some(SheetsRead::Any),
            };
            match precedent_rects(&node, (sheet, 1, 1), (sheet, 1, 1), Names::untold()) {
                Some(found) => rects.extend(found),
                None => return (Reads::Always, None),
            }
        }
        (reads_of(rects), hidden_rows)
    }
}

// Lets a test choose how the formats are updated on its thread, to compare both ways.
#[cfg(test)]
pub(crate) mod forced {
    use std::cell::Cell;

    thread_local! {
        static WHOLE: Cell<Option<bool>> = const { Cell::new(None) };
    }

    pub(crate) fn is_whole() -> Option<bool> {
        WHOLE.get()
    }

    /// Runs `edit` applying the formats whole, only where they change, or as it costs less.
    pub(crate) fn with<T>(is_whole: Option<bool>, edit: impl FnOnce() -> T) -> T {
        WHOLE.set(is_whole);
        let given = edit();
        WHOLE.set(None);
        given
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{
        CellSet, CfRun, CfSheet, Changed, Rect, Refresh, MAX_CHECKED_RANGES, MAX_LISTED_READERS,
        MAX_PARTIAL_CELLS,
    };
    use crate::cf_index::checks;
    use crate::cf_parts::parts_of;
    use crate::cf_results::CfResults;
    use crate::cf_types::{
        CfCellResult, CfRule, CfRuleInput, ConditionalFormatting, Icon, PeriodType, TextOperator,
        ValueOperator,
    };
    use crate::expressions::utils::number_to_column;
    use crate::test::util::{edits_of, new_empty_model};
    use crate::types::{
        Alignment, BorderItem, BorderStyle, Color, Dxf, DxfBorder, DxfBorderSide, DxfFont, Fill,
        HorizontalAlignment, NumFmt,
    };
    use crate::user_model::recalculation::Edits;
    use crate::{Model, Recalculation};

    fn text_contains_a() -> CfRuleInput {
        CfRuleInput::Text {
            operator: TextOperator::Contains,
            value: "a".to_string(),
            format: Dxf::default(),
            stop_if_true: false,
        }
    }

    fn formula(formula: &str) -> CfRuleInput {
        CfRuleInput::Formula {
            formula: formula.to_string(),
            format: Dxf::default(),
            stop_if_true: false,
        }
    }

    fn plant(model: &mut Model, row: i32) {
        let results = &mut model.cf_runs[0].runs[0].results;
        results.remove((row, 1));
        results.add((row, 1), (CfCellResult::Dxf(99), false));
    }

    // A model with the rule evaluated in full and a result planted at `row` of column A:
    // whether the plant survives an update tells whether the rule was evaluated there.
    fn planted(range: &str, rule: CfRuleInput, row: i32) -> Model<'static> {
        let mut model = new_empty_model();
        model.add_conditional_formatting(0, range, rule).unwrap();
        model.evaluate_indexed();
        plant(&mut model, row);
        model
    }

    fn survives(model: &Model, row: i32) -> bool {
        model.cf_runs[0].runs[0]
            .results
            .get((row, 1))
            .is_some_and(|results| matches!(results[0].0, CfCellResult::Dxf(99)))
    }

    fn is_matched(model: &Model, row: i32) -> bool {
        model.cf_runs[0].runs[0]
            .results
            .get((row, 1))
            .is_some_and(|results| matches!(results[0].0, CfCellResult::Dxf(id) if id != 99))
    }

    fn rows_hidden_on(sheet: u32) -> Edits {
        Edits {
            sheets_with_rows_shown_or_hidden: vec![sheet],
            ..Edits::default()
        }
    }

    fn edit(model: &mut Model, cell: &str, value: &str) {
        model._set(cell, value);
        let reference = model._parse_reference(cell);
        model.evaluate_incremental(&edits_of(&[(
            reference.sheet,
            reference.row,
            reference.column,
        )]));
        assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    }

    #[test]
    fn a_rule_that_looks_at_one_cell_is_evaluated_for_the_edited_cell_only() {
        let mut model = planted("A1:A10", text_contains_a(), 9);
        edit(&mut model, "A2", "a");
        assert!(survives(&model, 9));
        assert!(is_matched(&model, 2));
        edit(&mut model, "A9", "b");
        assert!(!survives(&model, 9));
        edit(&mut model, "A2", "b");
        assert!(!is_matched(&model, 2));
    }

    #[test]
    fn a_rule_over_the_whole_range_is_evaluated_when_a_cell_of_it_changes() {
        let rule = CfRuleInput::AboveAverage {
            format: Dxf::default(),
            stop_if_true: false,
        };
        let mut model = planted("A1:A10", rule, 9);
        edit(&mut model, "B1", "5");
        assert!(survives(&model, 9));
        edit(&mut model, "A1", "5");
        assert!(!survives(&model, 9));
    }

    #[test]
    fn a_formula_rule_is_evaluated_for_the_cells_that_read_the_edited_one() {
        let mut model = planted("A1:A10", formula("=$B1>3"), 9);
        edit(&mut model, "C1", "1");
        edit(&mut model, "A9", "1");
        assert!(survives(&model, 9));
        edit(&mut model, "B2", "5");
        assert!(survives(&model, 9));
        assert!(is_matched(&model, 2));
        edit(&mut model, "B9", "1");
        assert!(!survives(&model, 9));
    }

    #[test]
    fn a_volatile_formula_rule_is_evaluated_after_every_edit() {
        let mut model = planted("A1:A10", formula("=INDIRECT(\"C1\")>0"), 9);
        edit(&mut model, "D5", "1");
        assert!(!survives(&model, 9));
    }

    // Hiding or showing rows changes no cell, so only the sheet they are on tells a rule
    // calling SUBTOTAL to update, and an edit it does not read leaves it alone.
    #[test]
    fn a_rule_calling_subtotal_is_evaluated_again_only_for_rows_shown_or_hidden_on_its_sheet() {
        let threshold = CfRuleInput::CellIs {
            operator: ValueOperator::GreaterThan,
            formula: "=SUBTOTAL(109,$C$1:$C$5)".to_string(),
            formula2: None,
            format: Dxf::default(),
            stop_if_true: false,
        };
        for rule in [formula("=SUBTOTAL(109,$C$1:$C$5)>3"), threshold] {
            let mut model = new_empty_model();
            model.new_sheet();
            model.add_conditional_formatting(0, "A1:A10", rule).unwrap();
            model.evaluate_indexed();
            plant(&mut model, 9);
            edit(&mut model, "D5", "1");
            assert!(survives(&model, 9));
            model.set_row_hidden(1, 2, true).unwrap();
            model.evaluate_incremental(&rows_hidden_on(1));
            assert!(survives(&model, 9));
            model.set_row_hidden(0, 2, true).unwrap();
            model.evaluate_incremental(&rows_hidden_on(0));
            assert_eq!(model.last_recalculation(), Recalculation::Incremental);
            assert!(!survives(&model, 9));
        }
    }

    #[test]
    fn a_threshold_read_from_a_cell_is_evaluated_again_when_that_cell_changes() {
        let rule = CfRuleInput::CellIs {
            operator: ValueOperator::GreaterThan,
            formula: "=$C$1".to_string(),
            formula2: None,
            format: Dxf::default(),
            stop_if_true: false,
        };
        let mut model = planted("A1:A10", rule, 9);
        edit(&mut model, "A2", "5");
        assert!(survives(&model, 9));
        edit(&mut model, "C1", "3");
        assert!(!survives(&model, 9));
        assert!(is_matched(&model, 2));
    }

    #[test]
    fn a_rule_that_depends_on_today_is_evaluated_again_when_the_day_changes() {
        let rule = CfRuleInput::TimePeriod {
            time_period: PeriodType::Between,
            date1: Some("2020-01-01".to_string()),
            date2: Some("2020-12-31".to_string()),
            format: Dxf::default(),
            stop_if_true: false,
        };
        let mut model = planted("A1:A10", rule, 9);
        model.update_formats(&CellSet::default(), &[]);
        assert!(survives(&model, 9));
        model.cf_runs[0].runs[0].day = Some(0);
        model.update_formats(&CellSet::default(), &[]);
        assert!(!survives(&model, 9));
    }

    #[test]
    fn a_rule_with_many_areas_evaluates_the_whole_rule_past_the_visit_limit() {
        let areas = |count: usize| {
            ["A1:A5000", "B1:B5000", "C1:C5000", "D1:D5000", "E1:E5000"][..count].join(" ")
        };
        let changed: CellSet = (1..=4096).map(|row| (0, row, 1)).collect();
        for (count, kept) in [(4, true), (5, false)] {
            let mut model = planted(&areas(count), text_contains_a(), 5000);
            model.update_formats(&changed, &[]);
            assert_eq!(survives(&model, 5000), kept, "{count} areas");
        }
    }

    #[test]
    fn repeated_areas_of_a_rule_are_kept_once() {
        let model = planted("A1:A10 A1:A10 B1:B2", text_contains_a(), 9);
        assert_eq!(model.cf_runs[0].runs[0].ranges.len(), 2);
    }

    #[test]
    fn a_list_of_cells_longer_than_the_limit_evaluates_the_whole_rule() {
        let last_row = i32::try_from(MAX_PARTIAL_CELLS).unwrap() + 904;
        for (edited, kept) in [(MAX_PARTIAL_CELLS, true), (MAX_PARTIAL_CELLS + 1, false)] {
            let mut model = planted(&format!("A1:A{last_row}"), text_contains_a(), last_row);
            let changed: CellSet = (1..=i32::try_from(edited).unwrap())
                .map(|row| (0, row, 1))
                .collect();
            model.update_formats(&changed, &[]);
            assert_eq!(survives(&model, last_row), kept, "{edited} cells");
        }
    }

    // The run of a formula rule over `range`, before it is evaluated.
    fn formula_run(formula: &str, range: Rect) -> CfRun {
        let rule = CfRule::Formula {
            formula: formula.to_string(),
            dxf_id: 0,
            stop_if_true: false,
        };
        run_of(&mut new_empty_model(), 0, rule, range)
    }

    // The run of a rule of `sheet`, before it is evaluated.
    fn run_of(model: &mut Model, sheet: u32, rule: CfRule, range: Rect) -> CfRun {
        let ranges = vec![range];
        let (reads, readers, hidden_rows_read) = model.cf_reads(sheet, &rule, &ranges);
        CfRun {
            rule,
            ranges,
            bounds: range,
            reads,
            readers,
            hidden_rows_read,
            day: None,
            results: CfResults::default(),
            blanks: Vec::new(),
        }
    }

    // The readers listed when `edited` cells of column A change from row 5000 on, and the cells
    // to evaluate, or None for the whole range.
    fn listed(run: &CfRun, edited: i32, most_listed: usize) -> (usize, Option<usize>) {
        let changed: CellSet = (5000..5000 + edited).map(|row| (0, row, 1)).collect();
        checks::take();
        let refresh = run.cells_reading(
            run.readers.as_ref().unwrap(),
            &Changed::of(&changed),
            most_listed,
        );
        let cells = match refresh {
            Refresh::Nothing => Some(0),
            Refresh::Cells(cells) => Some(cells.len()),
            Refresh::Whole => None,
        };
        (checks::take(), cells)
    }

    #[test]
    fn the_readers_of_an_absolute_range_are_listed_once() {
        let run = formula_run("COUNTIF($A$1:$A$1000000,C1)>1", (1, 3, 2048, 3));
        for edited in [1, 2, 900_000] {
            assert_eq!(
                listed(&run, edited, MAX_LISTED_READERS),
                (2048, Some(2048)),
                "{edited} cells"
            );
        }
    }

    #[test]
    fn a_long_window_over_a_long_range_is_evaluated_at_its_readers_only() {
        let run = formula_run("SUM(A1:A1000)>0", (1, 3, 900_000, 3));
        assert_eq!(
            listed(&run, 2000, MAX_LISTED_READERS),
            (2_000_000, Some(2999))
        );
    }

    #[test]
    fn a_rule_that_lists_too_many_readers_is_evaluated_whole() {
        let run = formula_run("SUM(A1:A10,A1:A20)>0", (1, 3, 900_000, 3));
        assert_eq!(listed(&run, 50, 1500), (1500, Some(69)));
        assert_eq!(listed(&run, 50, 1499).1, None);
    }

    // A rule that looks at the cell, one with `formula` or one over its range.
    fn rule_of_kind(kind: i32, formula: String) -> CfRule {
        let (dxf_id, stop_if_true) = (0, false);
        match kind % 3 {
            0 => CfRule::CellIs {
                operator: ValueOperator::GreaterThan,
                formula: "50".to_string(),
                formula2: None,
                dxf_id,
                stop_if_true,
            },
            1 => CfRule::Formula {
                formula,
                dxf_id,
                stop_if_true,
            },
            _ => CfRule::Top10 {
                rank: 10,
                percent: false,
                dxf_id,
                stop_if_true,
            },
        }
    }

    fn is_whole_after(model: &Model, changed: &[Rect]) -> bool {
        let cells = changed.iter().flat_map(|&(row1, column1, row2, column2)| {
            (row1..=row2)
                .flat_map(move |row| (column1..=column2).map(move |column| (0, row, column)))
        });
        model.is_whole_pass_cheaper(&Changed::of(&cells.collect()))
    }

    // The workbooks of the issue: H1, which 900,000 formulas of column B read, is edited.
    #[test]
    fn many_rules_over_or_beside_very_many_changed_cells_are_applied_whole() {
        const ROWS: i32 = 900_000;
        let changed = [(1, 2, ROWS, 2), (1, 8, 1, 8)];
        // Opening evaluates only column B again: 180 million checks for 200 rules over it, and none
        // for those beside it.
        let opened = [(1, 2, ROWS, 2)];
        let mut model = new_empty_model();
        for rules in [200, 2000, 20_000] {
            for over in [true, false] {
                let (column, block) = if over { (2, ROWS / rules) } else { (4, 20) };
                let runs = (0..rules).map(|at| {
                    let first = at * block + 1;
                    let formula = if over {
                        format!("$B{first}>$D{first}")
                    } else {
                        format!("$D{first}>9")
                    };
                    let range = (first, column, first + block - 1, column);
                    run_of(&mut model, 0, rule_of_kind(at, formula), range)
                });
                let runs = runs.collect();
                model.cf_runs = vec![CfSheet {
                    runs,
                    ..CfSheet::default()
                }];
                assert!(is_whole_after(&model, &changed), "{rules}, over {over}");
                assert_eq!(is_whole_after(&model, &opened), over, "{rules} on opening");
                assert!(!is_whole_after(&model, &[(1, 8, 1, 8)]));
            }
        }
    }

    // 60,000 cells pasted where no rule looks, with 1,000 rules over 100,000 rows each.
    #[test]
    fn long_rules_the_changed_cells_do_not_reach_are_never_applied_whole() {
        let pasted = [(1, 1, 60_000, 1)];
        for sheet in [0, 1] {
            let mut model = new_empty_model();
            model.new_sheet();
            let runs = (0..1000).map(|at| {
                let rule = rule_of_kind(at, "$D1>9".to_string());
                run_of(&mut model, sheet, rule, (1, 4, 100_000, 4))
            });
            let runs = runs.collect();
            model.cf_runs = vec![CfSheet::default(), CfSheet::default()];
            model.cf_runs[sheet as usize].runs = runs;
            assert!(!is_whole_after(&model, &pasted), "sheet {sheet}");
            // Nor when the box around the changed cells holds the rules.
            assert!(!is_whole_after(&model, &[pasted[0], (1, 6, 1, 6)]));
            let changed: CellSet = (1..=60_000).map(|row| (0, row, 1)).collect();
            let changed = Changed::of(&changed);
            let checks = model.cf_runs[sheet as usize].runs.iter();
            let checks: usize = checks.map(|run| run.checks(sheet, &changed)).sum();
            assert_eq!(checks, 0, "sheet {sheet}");
        }
    }

    #[test]
    fn many_changed_cells_give_the_results_of_the_whole_rule() {
        let results = |model: &Model| -> Vec<usize> {
            (1..=60)
                .map(|row| model.cf_results(0, row, 3).len())
                .collect()
        };
        for rule in [
            "=SUM(A1:A10)>30",
            "=COUNTIF($A$1:$A$70,C1)>1",
            "=SUM(A1:A10)>SUM($A$1:$A$70)/10",
        ] {
            let mut model = new_empty_model();
            for row in 1..=70 {
                model._set(&format!("A{row}"), &(row % 7).to_string());
                model._set(&format!("C{row}"), &(row % 13).to_string());
            }
            model
                .add_conditional_formatting(0, "C1:C60", formula(rule))
                .unwrap();
            model.evaluate_indexed();
            let before = results(&model);
            let edited: Vec<_> = (20..45).map(|row| (0, row, 1)).collect();
            for (_, row, _) in &edited {
                model._set(&format!("A{row}"), &(row % 13).to_string());
            }
            model.evaluate_incremental(&edits_of(&edited));
            assert_eq!(model.last_recalculation(), Recalculation::Incremental);
            let updated = results(&model);
            assert_ne!(updated, before, "{rule}");
            model.evaluate_conditional_formatting();
            assert_eq!(updated, results(&model), "{rule}");
        }
    }

    const ROWS: i32 = 14;
    const COLUMNS: i32 = 8;

    struct Random(u64);

    impl Random {
        fn below(&mut self, bound: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) % bound
        }

        fn row(&mut self) -> i32 {
            1 + i32::try_from(self.below(14)).unwrap()
        }

        fn column(&mut self) -> i32 {
            1 + i32::try_from(self.below(8)).unwrap()
        }

        fn area(&mut self) -> String {
            let (row1, row2) = (self.row(), self.row());
            let (column1, column2) = (self.column(), self.column());
            format!("{}:{}", name(row1, column1), name(row2, column2))
        }

        fn range(&mut self) -> String {
            let areas = match self.below(8) {
                // One more than the areas a rule may have to format blanks.
                0 => MAX_CHECKED_RANGES + 1,
                1 | 2 => 3,
                _ => 1,
            };
            let areas: Vec<String> = (0..areas).map(|_| self.area()).collect();
            areas.join(" ")
        }

        fn rule(&mut self, dxf_id: u32) -> CfRule {
            let stop_if_true = self.below(4) == 0;
            let cell_is = |operator, formula: &str| CfRule::CellIs {
                operator,
                formula: formula.to_string(),
                formula2: None,
                dxf_id,
                stop_if_true,
            };
            match self.below(8) {
                0 => cell_is(ValueOperator::LessThan, "5"),
                1 => cell_is(ValueOperator::GreaterThan, "5"),
                // Formats blanks or not, depending on H1.
                2 | 3 => cell_is(ValueOperator::LessThan, "$H$1"),
                4 => CfRule::Text {
                    operator: TextOperator::DoesNotContain,
                    value: "a".to_string(),
                    dxf_id,
                    stop_if_true,
                },
                5 => CfRule::Formula {
                    formula: "$A1<3".to_string(),
                    dxf_id,
                    stop_if_true,
                },
                6 => CfRule::Blanks {
                    dxf_id,
                    stop_if_true,
                },
                _ => CfRule::DuplicateValues {
                    dxf_id,
                    stop_if_true,
                },
            }
        }

        fn color(&mut self) -> Color {
            Color::Rgb(format!("#{:06X}", self.below(1 << 24)))
        }

        fn switch(&mut self) -> Option<bool> {
            [None, None, Some(true), Some(false)][self.below(4) as usize]
        }

        fn side(&mut self) -> Option<DxfBorderSide> {
            match self.below(4) {
                0 => Some(DxfBorderSide::Empty),
                1 => Some(DxfBorderSide::Line(BorderItem {
                    style: BorderStyle::Thin,
                    color: self.color(),
                })),
                _ => None,
            }
        }

        // Each part is there or not by itself, and some formats have none.
        fn format(&mut self) -> Dxf {
            if self.below(8) == 0 {
                return Dxf::default();
            }
            let font = (self.below(2) == 0).then(|| DxfFont {
                strike: self.switch(),
                u: self.switch(),
                b: self.switch(),
                i: self.switch(),
                sz: None,
                color: match self.below(2) {
                    0 => Color::None,
                    _ => self.color(),
                },
            });
            let fill = (self.below(3) == 0).then(|| Fill {
                color: self.color(),
            });
            let border = (self.below(3) == 0).then(|| DxfBorder {
                left: self.side(),
                right: self.side(),
                top: self.side(),
                bottom: self.side(),
            });
            let num_fmt = (self.below(4) == 0).then(|| NumFmt {
                num_fmt_id: 200,
                format_code: "0".repeat(1 + self.below(9) as usize),
            });
            let alignment = (self.below(4) == 0).then(|| Alignment {
                horizontal: match self.below(2) {
                    0 => HorizontalAlignment::Left,
                    _ => HorizontalAlignment::Right,
                },
                ..Alignment::default()
            });
            Dxf {
                font,
                fill,
                border,
                num_fmt,
                alignment,
            }
        }

        fn result(&mut self, formats: u64) -> CfCellResult {
            match self.below(8) {
                0 => CfCellResult::ColorScale(self.color()),
                1 => CfCellResult::DataBar {
                    positive_color: self.color(),
                    negative_color: self.color(),
                    is_gradient: true,
                    value: 0.5,
                    axis_position: 0.0,
                    show_value: false,
                },
                2 => CfCellResult::Icon {
                    icon: Icon::ArrowUp,
                    color: self.color(),
                    show_value: true,
                },
                3 => CfCellResult::Rating {
                    icon: Icon::Circle,
                    count: self.below(5) as u32,
                    max: 5,
                    color: self.color(),
                    show_value: true,
                },
                // One past the last format, which a file may ask for.
                _ => CfCellResult::Dxf(self.below(formats + 1) as u32),
            }
        }

        fn input(&mut self) -> String {
            match self.below(6) {
                0 | 1 => String::new(),
                2 => "a".to_string(),
                _ => self.below(10).to_string(),
            }
        }
    }

    fn name(row: i32, column: i32) -> String {
        format!("{}{row}", number_to_column(column).unwrap())
    }

    fn random_rules(random: &mut Random) -> Model<'static> {
        let mut model = new_empty_model();
        for _ in 0..40 {
            let cell = name(random.row(), random.column());
            let input = random.input();
            model._set(&cell, &input);
        }
        let rules = (0..30)
            .map(|dxf_id| ConditionalFormatting {
                range: random.range(),
                cf_rule: random.rule(dxf_id),
                priority: u32::try_from(random.below(12)).unwrap(),
            })
            .collect();
        model.workbook.worksheets[0].conditional_formatting = rules;
        // The last rules have no format.
        model.workbook.styles.dxfs = (0..28).map(|_| random.format()).collect();
        model.evaluate_indexed();
        model
    }

    // How a cell looks, found by looking at every rule of the sheet and applying all they give.
    fn walked(model: &Model, row: i32, column: i32) -> String {
        let mut merged = Vec::new();
        for (_, result, stop_if_true) in model.every_cf_result(0, row, column) {
            if stop_if_true {
                merged.clear();
            }
            merged.push(result);
        }
        let base = model.get_style_for_cell(0, row, column).unwrap();
        let style = model.extended_style(base, &merged);
        format!("{} {style:?}", !merged.is_empty())
    }

    // Every cell of the grid, and one row and one column past it.
    fn cells() -> impl Iterator<Item = (i32, i32)> {
        (1..=ROWS + 1).flat_map(|row| (1..=COLUMNS + 1).map(move |column| (row, column)))
    }

    fn looked_up_at(model: &Model, row: i32, column: i32) -> String {
        let style = model.get_extended_style_for_cell(0, row, column).unwrap();
        let is_formatted = model.is_conditionally_formatted(0, row, column);
        format!("{is_formatted} {style:?}")
    }

    fn looked_up(model: &Model) -> Vec<String> {
        cells()
            .map(|(row, column)| looked_up_at(model, row, column))
            .collect()
    }

    fn all_walked(model: &Model) -> Vec<String> {
        cells()
            .map(|(row, column)| walked(model, row, column))
            .collect()
    }

    #[test]
    fn the_indexed_lookup_gives_what_looking_at_every_rule_gives() {
        for seed in 0..200 {
            let model = random_rules(&mut Random(seed));
            let found = looked_up(&model);
            assert_eq!(found, all_walked(&model), "seed {seed}");
            assert!(
                found.iter().any(|cell| cell.starts_with("true")),
                "seed {seed}"
            );
        }
    }

    #[test]
    fn many_rules_over_the_same_cells_look_as_applying_every_one() {
        for seed in 0..20 {
            let mut random = Random(seed);
            let mut model = new_empty_model();
            let rules = (0..400)
                .map(|dxf_id| ConditionalFormatting {
                    range: random.area(),
                    cf_rule: CfRule::CellIs {
                        operator: ValueOperator::LessThan,
                        formula: "5".to_string(),
                        formula2: None,
                        dxf_id,
                        stop_if_true: random.below(200) == 0,
                    },
                    priority: dxf_id,
                })
                .collect();
            model.workbook.worksheets[0].conditional_formatting = rules;
            // Few formats say much, so what decides a part is often far from the last rule.
            let formats = (0..400).map(|_| match random.below(20) {
                0 => random.format(),
                _ => Dxf::default(),
            });
            model.workbook.styles.dxfs = formats.collect();
            model._set("C3", "1");
            model.evaluate_indexed();
            assert_eq!(looked_up(&model), all_walked(&model), "seed {seed}");
        }
    }

    #[test]
    fn results_of_every_kind_at_one_cell_look_as_applying_every_one() {
        for seed in 0..200 {
            let mut random = Random(seed);
            let mut model = new_empty_model();
            model._set("A1", "1");
            for _ in 0..12 {
                let rule = text_contains_a();
                model.add_conditional_formatting(0, "A1", rule).unwrap();
            }
            model.workbook.styles.dxfs = (0..12).map(|_| random.format()).collect();
            model.evaluate();
            let dxfs = &model.workbook.styles.dxfs;
            let CfSheet {
                runs, index, parts, ..
            } = &mut model.cf_runs[0];
            *parts = 0;
            for (at, run) in (0u32..).zip(runs) {
                let given: Vec<_> = (0..1 + random.below(2))
                    .map(|_| (random.result(12), random.below(10) == 0))
                    .collect();
                for (result, _) in &given {
                    *parts |= parts_of(result, dxfs);
                }
                run.results.remove((1, 1));
                for given in given {
                    run.results.add((1, 1), given);
                }
                index.add((1, 1), at);
            }
            assert_eq!(looked_up(&model), all_walked(&model), "seed {seed}");
        }
    }

    // One format for each part a format can have.
    fn formats_of_one_part() -> Vec<Dxf> {
        let on = Some(true);
        let font = |font: DxfFont| Dxf {
            font: Some(font),
            ..Dxf::default()
        };
        let border = |border: DxfBorder| Dxf {
            border: Some(border),
            ..Dxf::default()
        };
        let none = Some(DxfBorderSide::Empty);
        vec![
            font(DxfFont {
                b: on,
                ..DxfFont::default()
            }),
            font(DxfFont {
                i: on,
                ..DxfFont::default()
            }),
            font(DxfFont {
                u: on,
                ..DxfFont::default()
            }),
            font(DxfFont {
                strike: on,
                ..DxfFont::default()
            }),
            font(DxfFont {
                color: Color::Rgb("#FF0000".to_string()),
                ..DxfFont::default()
            }),
            border(DxfBorder {
                left: none.clone(),
                ..DxfBorder::default()
            }),
            border(DxfBorder {
                right: none.clone(),
                ..DxfBorder::default()
            }),
            border(DxfBorder {
                top: none.clone(),
                ..DxfBorder::default()
            }),
            border(DxfBorder {
                bottom: none,
                ..DxfBorder::default()
            }),
            Dxf {
                fill: Some(Fill::default()),
                ..Dxf::default()
            },
            Dxf {
                num_fmt: Some(NumFmt::default()),
                ..Dxf::default()
            },
            Dxf {
                alignment: Some(Alignment::default()),
                ..Dxf::default()
            },
        ]
    }

    #[test]
    fn a_value_reads_no_rule_after_the_ones_that_decide_all_that_the_sheet_may_change() {
        let mut model = new_empty_model();
        let bold = |b: bool| DxfFont {
            b: Some(b),
            ..DxfFont::default()
        };
        for at in 0..100 {
            let format = Dxf {
                font: Some(bold(at % 2 == 0)),
                fill: (at % 10 == 5).then(Fill::default),
                ..Dxf::default()
            };
            let rule = CfRuleInput::CellIs {
                operator: ValueOperator::LessThan,
                formula: "5".to_string(),
                formula2: None,
                format,
                stop_if_true: false,
            };
            model.add_conditional_formatting(0, "A1:B9", rule).unwrap();
        }
        model._set("A1", "1");
        model.evaluate();
        checks::take();
        let found = model.cf_results(0, 1, 1).len();
        // The rules 99, which makes it not bold, to 95, which has a fill.
        assert_eq!((found, checks::take()), (2, 5));
        assert_eq!(looked_up(&model), all_walked(&model));
    }

    #[test]
    fn a_blank_that_many_rules_format_looks_at_few_of_them() {
        const RULES: i32 = 20_000;
        let formats = formats_of_one_part();
        let parts = i32::try_from(formats.len()).unwrap();
        // All of them hold C8, or the first half does.
        let same = |_: i32| "A1:E12".to_string();
        let ends = |at: i32| format!("A1:{}", name(8 + at % 11, 3 + at % 7));
        let starts = |at: i32| format!("{}:F14", name(1 + at % 5, 1 + at % 3));
        let beside = |at: i32| match at % 4 {
            _ if at < RULES / 2 => "A1:E14".to_string(),
            0 => "A1:E7".to_string(),
            1 => "A9:E14".to_string(),
            2 => "A1:B14".to_string(),
            _ => "D1:E14".to_string(),
        };
        let areas: [&dyn Fn(i32) -> String; 4] = [&same, &ends, &starts, &beside];
        for (shape, area) in areas.into_iter().enumerate() {
            // The rules of a part are together, or in turns with those of the others.
            for together in [true, false] {
                let rules = (0..RULES)
                    .map(|at| ConditionalFormatting {
                        range: area(at),
                        cf_rule: CfRule::CellIs {
                            operator: ValueOperator::LessThan,
                            formula: "5".to_string(),
                            formula2: None,
                            dxf_id: u32::try_from(if together {
                                at * parts / RULES
                            } else {
                                at % parts
                            })
                            .unwrap(),
                            stop_if_true: false,
                        },
                        priority: u32::try_from(at).unwrap(),
                    })
                    .collect();
                let mut model = new_empty_model();
                model.workbook.worksheets[0].conditional_formatting = rules;
                model.workbook.styles.dxfs = formats.clone();
                model.evaluate();
                checks::take();
                let found = model.cf_results(0, 8, 3).len();
                assert!(
                    (1..=formats.len()).contains(&found),
                    "{found} results, {shape}, together {together}"
                );
                let checked = checks::take();
                assert!(
                    checked <= 2000,
                    "{checked} checks for {RULES} rules, {shape}, together {together}"
                );
                assert_eq!(
                    looked_up_at(&model, 8, 3),
                    walked(&model, 8, 3),
                    "{shape}, together {together}"
                );
            }
        }
    }

    #[test]
    fn the_index_after_an_edit_is_the_one_of_a_full_evaluation() {
        let (mut steps, mut incremental) = (0, 0);
        for seed in 0..20 {
            let mut random = Random(seed);
            let mut model = random_rules(&mut random);
            for _ in 0..25 {
                // H1 decides whether some rules format blanks.
                let (row, column) = match random.below(4) {
                    0 => (1, 8),
                    _ => (random.row(), random.column()),
                };
                let input = random.input();
                model._set(&name(row, column), &input);
                model.evaluate_incremental(&edits_of(&[(0, row, column)]));
                steps += 1;
                if model.last_recalculation() == Recalculation::Incremental {
                    incremental += 1;
                }
                let found = looked_up(&model);
                assert_eq!(found, all_walked(&model), "seed {seed}");
                let mut full = Model::from_bytes(&model.to_bytes(), "en").unwrap();
                full.evaluate();
                assert_eq!(found, looked_up(&full), "seed {seed}");
            }
        }
        assert!(
            incremental * 2 > steps,
            "only {incremental} of {steps} steps were incremental"
        );
    }

    #[test]
    fn a_rule_that_starts_or_stops_formatting_blanks_is_looked_up_so() {
        let rule = CfRuleInput::CellIs {
            operator: ValueOperator::LessThan,
            formula: "=$C$1".to_string(),
            formula2: None,
            format: Dxf::default(),
            stop_if_true: false,
        };
        let mut model = new_empty_model();
        model.add_conditional_formatting(0, "A1:A9", rule).unwrap();
        model.evaluate_indexed();
        assert!(model.cf_results(0, 5, 1).is_empty());
        edit(&mut model, "C1", "3");
        assert_eq!(model.cf_results(0, 5, 1).len(), 1);
        edit(&mut model, "C1", "-3");
        assert!(model.cf_results(0, 5, 1).is_empty());
    }

    #[test]
    fn a_lookup_does_not_grow_with_the_rules_that_do_not_reach_the_cell() {
        // Each rule formats the blanks of a block of two cells, in a square of 64 by 64
        // blocks, and the whole sheet holds one value.
        let mut model = new_empty_model();
        let rules = (0..4096)
            .map(|block| {
                let (row, column) = (1 + block / 64, 1 + 2 * (block % 64));
                ConditionalFormatting {
                    range: format!("{}:{}", name(row, column), name(row, column + 1)),
                    cf_rule: CfRule::CellIs {
                        operator: ValueOperator::LessThan,
                        formula: "5".to_string(),
                        formula2: None,
                        dxf_id: u32::try_from(block).unwrap(),
                        stop_if_true: false,
                    },
                    priority: 1,
                }
            })
            .collect();
        model.workbook.worksheets[0].conditional_formatting = rules;
        model._set("A1", "1");
        model.evaluate();
        for (row, column) in [(1, 2), (2, 1), (33, 64), (64, 128), (40, 77)] {
            checks::take();
            assert_eq!(model.cf_results(0, row, column).len(), 1);
            let checked = checks::take();
            assert!(
                checked <= 128,
                "{checked} checks at a blank, for 4096 rules"
            );
        }
        assert_eq!(model.cf_results(0, 1, 1).len(), 1);
        assert_eq!(
            checks::take(),
            1,
            "a value reads only the rules formatting it"
        );
        assert!(model.cf_results(0, 65, 1).is_empty());
        assert_eq!(
            checks::take(),
            1,
            "a blank outside every area checks one box"
        );
    }

    #[test]
    fn a_cell_is_conditionally_formatted_where_a_rule_gave_something() {
        let mut model = new_empty_model();
        model._set("A2", "a");
        model
            .add_conditional_formatting(0, "A1:A3", text_contains_a())
            .unwrap();
        model.evaluate();
        assert!(model.is_conditionally_formatted(0, 2, 1));
        assert!(!model.is_conditionally_formatted(0, 1, 1));
        assert!(!model.is_conditionally_formatted(1, 2, 1));
    }

    #[test]
    fn a_rule_that_formats_a_cell_no_more_leaves_no_entry_in_the_index() {
        let mut model = planted("A1:A10", text_contains_a(), 9);
        edit(&mut model, "A2", "a");
        assert_eq!(*model.cf_runs[0].index.runs_at(2, 1, false), [0]);
        edit(&mut model, "A2", "b");
        assert!(model.cf_runs[0].index.runs_at(2, 1, false).is_empty());
    }
}

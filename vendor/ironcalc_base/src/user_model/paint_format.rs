use std::collections::HashMap;

use crate::{
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::{
        types::Area,
        utils::{is_valid_column_number, is_valid_row},
    },
    types::{Cell, Col, Style, Worksheet},
    user_model::history::{CellStyleChange, Diff, RowChange},
    UserModel,
};

/// Why a paint was refused; every refusal leaves the model untouched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaintFormatError {
    /// The tiled target would reach past the last row or column.
    PastSheetEdge,
    /// The source cannot be repeated onto whole columns or the whole sheet.
    PatternNotSupported,
    /// The paint would change, or have to look at, more cells or rows than one step allows.
    TooManyCells,
    /// The model rejected the sheet or area.
    Model(String),
}

impl From<String> for PaintFormatError {
    fn from(message: String) -> Self {
        PaintFormatError::Model(message)
    }
}

impl std::fmt::Display for PaintFormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PaintFormatError::PastSheetEdge => {
                write!(
                    f,
                    "The painted format would extend past the edge of the sheet"
                )
            }
            PaintFormatError::PatternNotSupported => {
                write!(
                    f,
                    "Painting this pattern onto whole columns or the whole sheet is not supported"
                )
            }
            PaintFormatError::TooManyCells => {
                write!(f, "Painting this many cells at once is not supported")
            }
            PaintFormatError::Model(message) => write!(f, "{message}"),
        }
    }
}

// One change is one undo record, a cell's style or a row's entry of 24 to 56 bytes, so the
// cap keeps the undo step of a paint under about 60 MB.
const MAX_PAINT_CHANGES: usize = 1_000_000;

// Each position a plan looks at costs a lookup or two; this keeps planning a paint that is
// refused, or that changes little, to about a second.
const MAX_PAINT_VISITS: i64 = 1 << 24;

fn valid_area(area: &Area) -> bool {
    area.width > 0
        && area.height > 0
        && area.row >= 1
        && area.column >= 1
        && i64::from(area.row) + i64::from(area.height) - 1 <= i64::from(LAST_ROW)
        && i64::from(area.column) + i64::from(area.width) - 1 <= i64::from(LAST_COLUMN)
}

fn extent(target_len: i32, source_len: i32) -> i32 {
    if target_len >= source_len && target_len % source_len == 0 {
        target_len
    } else {
        source_len
    }
}

fn painted_area(source: &Area, target: &Area) -> Result<Area, PaintFormatError> {
    if !valid_area(source) || !valid_area(target) {
        return Err(PaintFormatError::Model("Invalid area".to_string()));
    }
    let height = extent(target.height, source.height);
    let width = extent(target.width, source.width);
    if i64::from(target.row) + i64::from(height) - 1 > i64::from(LAST_ROW)
        || i64::from(target.column) + i64::from(width) - 1 > i64::from(LAST_COLUMN)
    {
        return Err(PaintFormatError::PastSheetEdge);
    }
    Ok(Area {
        sheet: target.sheet,
        row: target.row,
        column: target.column,
        width,
        height,
    })
}

#[derive(Default)]
struct PaintPlan {
    new_cols: Option<Vec<Col>>,
    row_changes: Vec<RowChange>,
    cell_changes: Vec<CellStyleChange>,
    visits: i64,
}

impl PaintPlan {
    fn is_empty(&self) -> bool {
        self.new_cols.is_none() && self.row_changes.is_empty() && self.cell_changes.is_empty()
    }

    fn changes(&self) -> usize {
        self.row_changes.len() + self.cell_changes.len()
    }

    fn visit(&mut self, positions: i64) -> Result<(), PaintFormatError> {
        self.visits += positions;
        if self.visits > MAX_PAINT_VISITS {
            return Err(PaintFormatError::TooManyCells);
        }
        Ok(())
    }

    fn rows(
        &mut self,
        ws: &Worksheet,
        styles: impl IntoIterator<Item = (i32, Option<i32>)>,
    ) -> Result<(), PaintFormatError> {
        let limit = MAX_PAINT_CHANGES.saturating_sub(self.changes());
        self.row_changes = ws
            .plan_row_styles(styles, limit)
            .ok_or(PaintFormatError::TooManyCells)?;
        Ok(())
    }

    fn cell(
        &mut self,
        ws: &Worksheet,
        row: i32,
        column: i32,
        desired: i32,
        inherited: i32,
    ) -> Result<(), PaintFormatError> {
        let change = match ws.sheet_data.get(row, column) {
            Some(cell) => {
                let old_style = cell.get_style();
                let new = if matches!(cell, Cell::EmptyCell { .. }) && desired == inherited {
                    None
                } else {
                    Some(desired)
                };
                (old_style != desired).then_some(CellStyleChange {
                    row,
                    column,
                    old: Some(old_style),
                    new,
                })
            }
            None => (desired != inherited).then_some(CellStyleChange {
                row,
                column,
                old: None,
                new: Some(desired),
            }),
        };
        if let Some(change) = change {
            if self.changes() >= MAX_PAINT_CHANGES {
                return Err(PaintFormatError::TooManyCells);
            }
            self.cell_changes.push(change);
        }
        Ok(())
    }
}

fn uniform_columns(src_ws: &Worksheet, source: &Area) -> Option<Vec<i32>> {
    if i64::from(source.height) * i64::from(source.width) > MAX_PAINT_VISITS {
        return None;
    }
    let rows = src_ws.row_styles();
    let cols = src_ws
        .column_styles(source.column, source.column + source.width - 1)
        .ok()?;
    let mut first_row = Vec::with_capacity(source.width as usize);
    for dc in 0..source.width {
        let style = src_ws
            .sheet_data
            .get(source.row, source.column + dc)
            .map(Cell::get_style)
            .or_else(|| rows.get(&source.row).copied())
            .unwrap_or(cols[dc as usize]);
        first_row.push(style);
    }
    for dr in 1..source.height {
        let r = source.row + dr;
        let row_style = rows.get(&r).copied();
        for dc in 0..source.width {
            let style = src_ws
                .sheet_data
                .get(r, source.column + dc)
                .map(Cell::get_style)
                .or(row_style)
                .unwrap_or(cols[dc as usize]);
            if style != first_row[dc as usize] {
                return None;
            }
        }
    }
    Some(first_row)
}

fn uniform_rows(src_ws: &Worksheet, source: &Area) -> Option<Vec<i32>> {
    if i64::from(source.height) * i64::from(source.width) > MAX_PAINT_VISITS {
        return None;
    }
    let rows = src_ws.row_styles();
    let cols = src_ws
        .column_styles(source.column, source.column + source.width - 1)
        .ok()?;
    let mut first_col = Vec::with_capacity(source.height as usize);
    for dr in 0..source.height {
        let r = source.row + dr;
        let row_style = rows.get(&r).copied();
        let expected = src_ws
            .sheet_data
            .get(r, source.column)
            .map(Cell::get_style)
            .or(row_style)
            .unwrap_or(cols[0]);
        for dc in 1..source.width {
            let style = src_ws
                .sheet_data
                .get(r, source.column + dc)
                .map(Cell::get_style)
                .or(row_style)
                .unwrap_or(cols[dc as usize]);
            if style != expected {
                return None;
            }
        }
        first_col.push(expected);
    }
    Some(first_col)
}

// A file read by IronCalc's own reader can hold rows outside the sheet; a paint never reads
// or writes them.
fn cells_in_sheet(ws: &Worksheet) -> impl Iterator<Item = (i32, i32, &Cell)> {
    ws.sheet_data.iter().filter(|(row, ..)| is_valid_row(*row))
}

fn visit_columns_cells<'a>(
    ws: &'a Worksheet,
    first_col: i32,
    width: i32,
    mut visit: impl FnMut(i32, i32, &'a Cell) -> Result<(), PaintFormatError>,
) -> Result<(), PaintFormatError> {
    let last_col = first_col + width - 1;
    for r in ws.sheet_data.rows().filter(|&r| is_valid_row(r)) {
        if (width as usize) <= ws.sheet_data.row_len(r) {
            for c in first_col..=last_col {
                if let Some(cell) = ws.sheet_data.get(r, c) {
                    visit(r, c, cell)?;
                }
            }
        } else {
            for (c, cell) in ws.sheet_data.row_cells(r) {
                if (first_col..=last_col).contains(&c) {
                    visit(r, c, cell)?;
                }
            }
        }
    }
    Ok(())
}

fn rows_with_own_styles(
    src_ws: &Worksheet,
    source: &Area,
    col_styles: &[i32],
    row_styles: &HashMap<i32, i32>,
) -> Result<Vec<i32>, PaintFormatError> {
    let mut rows = Vec::new();
    visit_columns_cells(src_ws, source.column, source.width, |r, c, cell| {
        let inherited = row_styles
            .get(&r)
            .copied()
            .unwrap_or(col_styles[(c - source.column) as usize]);
        if cell.get_style() != inherited && rows.last() != Some(&r) {
            rows.push(r);
        }
        Ok(())
    })?;
    rows.sort_unstable();
    Ok(rows)
}

fn styled_rows(first: &HashMap<i32, i32>, second: &HashMap<i32, i32>) -> Vec<i32> {
    let mut rows: Vec<i32> = first.keys().chain(second.keys()).copied().collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

fn plan_whole_sheet(
    src_ws: &Worksheet,
    source: &Area,
    tgt_ws: &Worksheet,
) -> Result<PaintPlan, PaintFormatError> {
    let tgt_row_styles = tgt_ws.row_styles();
    let mut plan = PaintPlan::default();
    if source.row == 1
        && source.height == LAST_ROW
        && source.column == 1
        && source.width == LAST_COLUMN
    {
        let src_col_styles = src_ws.column_styles(1, LAST_COLUMN)?;
        let src_row_styles = src_ws.row_styles();
        let desired_cols: Vec<Option<i32>> = src_col_styles
            .iter()
            .map(|&s| (s != 0).then_some(s))
            .collect();
        plan.new_cols = tgt_ws.plan_column_styles(1, LAST_COLUMN, &desired_cols);
        plan.rows(
            tgt_ws,
            styled_rows(&src_row_styles, &tgt_row_styles)
                .into_iter()
                .map(|r| (r, src_row_styles.get(&r).copied())),
        )?;
        let inherited_at = |r: i32, c: i32| {
            src_row_styles
                .get(&r)
                .copied()
                .unwrap_or(src_col_styles[(c - 1) as usize])
        };
        for (r, c, cell) in cells_in_sheet(src_ws) {
            let inherited = inherited_at(r, c);
            if cell.get_style() != inherited {
                plan.cell(tgt_ws, r, c, cell.get_style(), inherited)?;
            }
        }
        for (r, c, _) in cells_in_sheet(tgt_ws) {
            let inherited = inherited_at(r, c);
            let painted_by_source = src_ws
                .sheet_data
                .get(r, c)
                .is_some_and(|cell| cell.get_style() != inherited);
            if !painted_by_source {
                plan.cell(tgt_ws, r, c, inherited, inherited)?;
            }
        }
        return Ok(plan);
    }
    if source.row == 1 && source.height == LAST_ROW {
        let sw = source.width;
        let src_col_styles = src_ws.column_styles(source.column, source.column + sw - 1)?;
        let src_row_styles = src_ws.row_styles();
        let inherited_at = |r: i32, c: i32| {
            src_row_styles
                .get(&r)
                .copied()
                .unwrap_or(src_col_styles[((c - 1) % sw) as usize])
        };
        let desired_at = |r: i32, c: i32| {
            src_ws
                .sheet_data
                .get(r, source.column + (c - 1) % sw)
                .map(Cell::get_style)
                .unwrap_or_else(|| inherited_at(r, c))
        };
        let desired_cols: Vec<Option<i32>> = (0..LAST_COLUMN as usize)
            .map(|idx| {
                let s = src_col_styles[idx % (sw as usize)];
                (s != 0).then_some(s)
            })
            .collect();
        plan.new_cols = tgt_ws.plan_column_styles(1, LAST_COLUMN, &desired_cols);
        plan.rows(
            tgt_ws,
            styled_rows(&src_row_styles, &tgt_row_styles)
                .into_iter()
                .map(|r| (r, src_row_styles.get(&r).copied())),
        )?;
        let filled_rows = rows_with_own_styles(src_ws, source, &src_col_styles, &src_row_styles)?;
        for &r in &filled_rows {
            plan.visit(i64::from(LAST_COLUMN))?;
            for c in 1..=LAST_COLUMN {
                plan.cell(tgt_ws, r, c, desired_at(r, c), inherited_at(r, c))?;
            }
        }
        for (r, c, _) in cells_in_sheet(tgt_ws) {
            if filled_rows.binary_search(&r).is_err() {
                plan.cell(tgt_ws, r, c, desired_at(r, c), inherited_at(r, c))?;
            }
        }
        return Ok(plan);
    }
    if let Some(pattern) = uniform_columns(src_ws, source) {
        let sw = pattern.len();
        let desired_cols: Vec<Option<i32>> = (0..LAST_COLUMN as usize)
            .map(|idx| {
                let s = pattern[idx % sw];
                (s != 0).then_some(s)
            })
            .collect();
        plan.new_cols = tgt_ws.plan_column_styles(1, LAST_COLUMN, &desired_cols);
        plan.rows(tgt_ws, tgt_row_styles.keys().map(|&r| (r, None)))?;
        for (r, c, _) in cells_in_sheet(tgt_ws) {
            let desired = pattern[((c - 1) as usize) % sw];
            plan.cell(tgt_ws, r, c, desired, desired)?;
        }
        return Ok(plan);
    }
    Err(PaintFormatError::PatternNotSupported)
}

fn plan_whole_columns(
    src_ws: &Worksheet,
    source: &Area,
    tgt_ws: &Worksheet,
    painted: &Area,
) -> Result<PaintPlan, PaintFormatError> {
    let sw = source.width;
    let tw = painted.width;
    let tc0 = painted.column;
    let whole_source = source.row == 1 && source.height == LAST_ROW;
    let (src_col_styles, src_row_styles) = if whole_source {
        (
            src_ws.column_styles(source.column, source.column + sw - 1)?,
            src_ws.row_styles(),
        )
    } else if let Some(col_styles) = uniform_columns(src_ws, source) {
        (col_styles, HashMap::new())
    } else {
        return Err(PaintFormatError::PatternNotSupported);
    };
    let desired_at = |r: i32, dtc: i32| {
        let dc = dtc % sw;
        let own = if whole_source {
            src_ws
                .sheet_data
                .get(r, source.column + dc)
                .map(Cell::get_style)
        } else {
            None
        };
        own.or_else(|| src_row_styles.get(&r).copied())
            .unwrap_or(src_col_styles[dc as usize])
    };

    let desired_col_styles: Vec<i32> = (0..tw)
        .map(|dtc| src_col_styles[(dtc % sw) as usize])
        .collect();
    let desired_col_opts: Vec<Option<i32>> = desired_col_styles
        .iter()
        .map(|&s| (s != 0).then_some(s))
        .collect();
    let mut plan = PaintPlan {
        new_cols: tgt_ws.plan_column_styles(tc0, tc0 + tw - 1, &desired_col_opts),
        ..PaintPlan::default()
    };
    let tgt_row_styles = tgt_ws.row_styles();
    let inherited_at = |r: i32, dtc: i32| {
        tgt_row_styles
            .get(&r)
            .copied()
            .unwrap_or(desired_col_styles[dtc as usize])
    };

    let mut filled_rows = if whole_source {
        rows_with_own_styles(src_ws, source, &src_col_styles, &src_row_styles)?
    } else {
        Vec::new()
    };
    filled_rows.extend(styled_rows(&src_row_styles, &tgt_row_styles));
    filled_rows.sort_unstable();
    filled_rows.dedup();
    for &r in &filled_rows {
        plan.visit(i64::from(tw))?;
        for dtc in 0..tw {
            let c = tc0 + dtc;
            if tgt_ws.sheet_data.get(r, c).is_none() {
                plan.cell(tgt_ws, r, c, desired_at(r, dtc), inherited_at(r, dtc))?;
            }
        }
    }
    visit_columns_cells(tgt_ws, tc0, tw, |r, c, _| {
        let dtc = c - tc0;
        plan.cell(tgt_ws, r, c, desired_at(r, dtc), inherited_at(r, dtc))
    })?;
    Ok(plan)
}

fn plan_whole_rows(
    src_ws: &Worksheet,
    source: &Area,
    tgt_ws: &Worksheet,
    painted: &Area,
) -> Result<PaintPlan, PaintFormatError> {
    let sh = source.height;
    let th = painted.height;
    let tr0 = painted.row;
    let whole_source = source.column == 1 && source.width == LAST_COLUMN;
    let (src_row_styles, src_col_styles): (Vec<Option<i32>>, Vec<i32>) = if whole_source {
        let row_map = src_ws.row_styles();
        (
            (0..sh)
                .map(|dr| row_map.get(&(source.row + dr)).copied())
                .collect(),
            src_ws.column_styles(1, LAST_COLUMN)?,
        )
    } else if let Some(uniform) = uniform_rows(src_ws, source) {
        (
            uniform.into_iter().map(|s| (s != 0).then_some(s)).collect(),
            vec![0; LAST_COLUMN as usize],
        )
    } else {
        return plan_finite(src_ws, source, tgt_ws, painted);
    };
    let tgt_col_styles = tgt_ws.column_styles(1, LAST_COLUMN)?;
    // A painted row without a row style needs cells of its own where the column styles differ.
    let differing_cols: Vec<i32> = (1..=LAST_COLUMN)
        .filter(|&c| src_col_styles[(c - 1) as usize] != tgt_col_styles[(c - 1) as usize])
        .collect();

    let mut plan = PaintPlan::default();
    plan.rows(
        tgt_ws,
        (0..th).map(|dtr| (tr0 + dtr, src_row_styles[(dtr % sh) as usize])),
    )?;
    for dtr in 0..th {
        let r = tr0 + dtr;
        let src_row = source.row + dtr % sh;
        let row_style = src_row_styles[(dtr % sh) as usize];
        let own_at = |c: i32| {
            if whole_source {
                src_ws.sheet_data.get(src_row, c).map(Cell::get_style)
            } else {
                None
            }
        };
        let desired_at = |c: i32| {
            own_at(c)
                .or(row_style)
                .unwrap_or(src_col_styles[(c - 1) as usize])
        };
        let inherited_at = |c: i32| row_style.unwrap_or(tgt_col_styles[(c - 1) as usize]);
        for (c, _) in tgt_ws.sheet_data.row_cells(r) {
            plan.cell(tgt_ws, r, c, desired_at(c), inherited_at(c))?;
        }
        if whole_source {
            plan.visit(src_ws.sheet_data.row_len(src_row) as i64)?;
            for (c, _) in src_ws.sheet_data.row_cells(src_row) {
                if tgt_ws.sheet_data.get(r, c).is_none() {
                    plan.cell(tgt_ws, r, c, desired_at(c), inherited_at(c))?;
                }
            }
        }
        if row_style.is_none() {
            plan.visit(differing_cols.len() as i64)?;
            for &c in &differing_cols {
                if own_at(c).is_none() && tgt_ws.sheet_data.get(r, c).is_none() {
                    plan.cell(tgt_ws, r, c, desired_at(c), inherited_at(c))?;
                }
            }
        }
    }
    Ok(plan)
}

fn plan_finite(
    src_ws: &Worksheet,
    source: &Area,
    tgt_ws: &Worksheet,
    painted: &Area,
) -> Result<PaintPlan, PaintFormatError> {
    let mut plan = PaintPlan::default();
    plan.visit(i64::from(painted.height) * i64::from(painted.width))?;
    let sh = source.height;
    let sw = source.width;
    let src_row_styles = src_ws.row_styles();
    let src_col_styles = src_ws.column_styles(source.column, source.column + sw - 1)?;
    let tgt_row_styles = tgt_ws.row_styles();
    let tgt_col_styles =
        tgt_ws.column_styles(painted.column, painted.column + painted.width - 1)?;
    for dr in 0..painted.height {
        let r = painted.row + dr;
        let src_row = source.row + dr % sh;
        let src_row_style = src_row_styles.get(&src_row).copied();
        let tgt_row_style = tgt_row_styles.get(&r).copied();
        for dc in 0..painted.width {
            let src_dc = dc % sw;
            let desired = src_ws
                .sheet_data
                .get(src_row, source.column + src_dc)
                .map(Cell::get_style)
                .or(src_row_style)
                .unwrap_or(src_col_styles[src_dc as usize]);
            let inherited = tgt_row_style.unwrap_or(tgt_col_styles[dc as usize]);
            plan.cell(tgt_ws, r, painted.column + dc, desired, inherited)?;
        }
    }
    Ok(plan)
}

impl UserModel<'_> {
    /// Copies cell styles from `source` onto `target` in one undo step; `None` when nothing changed.
    pub fn paint_format(
        &mut self,
        source: &Area,
        target: &Area,
    ) -> Result<Option<Area>, PaintFormatError> {
        let (painted, plan) = self.plan_paint(source, target)?;
        self.apply_plan(painted, plan)
    }

    /// As `paint_format`, but each cell stays a quoted text, or not one, as it was.
    pub fn paint_format_keeping_quotes(
        &mut self,
        source: &Area,
        target: &Area,
    ) -> Result<Option<Area>, PaintFormatError> {
        let (painted, mut plan) = self.plan_paint(source, target)?;
        self.keep_quotes(&mut plan.cell_changes)?;
        self.apply_plan(painted, plan)
    }

    fn plan_paint(
        &self,
        source: &Area,
        target: &Area,
    ) -> Result<(Area, PaintPlan), PaintFormatError> {
        let painted = painted_area(source, target)?;
        let src_ws = self.model.workbook.worksheet(source.sheet)?;
        let tgt_ws = self.model.workbook.worksheet(painted.sheet)?;
        let whole_cols = painted.row == 1 && painted.height == LAST_ROW;
        let whole_rows = painted.column == 1 && painted.width == LAST_COLUMN;
        let plan = match (whole_cols, whole_rows) {
            (true, true) => plan_whole_sheet(src_ws, source, tgt_ws)?,
            (true, false) => plan_whole_columns(src_ws, source, tgt_ws, &painted)?,
            (false, true) => plan_whole_rows(src_ws, source, tgt_ws, &painted)?,
            (false, false) => plan_finite(src_ws, source, tgt_ws, &painted)?,
        };
        Ok((painted, plan))
    }

    fn keep_quotes(&mut self, changes: &mut Vec<CellStyleChange>) -> Result<(), String> {
        let styles = &mut self.model.workbook.styles;
        let mut turned: HashMap<i32, i32> = HashMap::new();
        for change in changes.iter_mut() {
            let Some(new) = change.new else {
                continue;
            };
            let was_quoted = match change.old {
                Some(old) => styles.get_style(old)?.quote_prefix,
                None => false,
            };
            if styles.get_style(new)?.quote_prefix == was_quoted {
                continue;
            }
            let kept = match turned.get(&new) {
                Some(kept) => *kept,
                None if was_quoted => styles.get_style_with_quote_prefix(new)?,
                None => styles.get_style_without_quote_prefix(new)?,
            };
            turned.insert(new, kept);
            change.new = Some(kept);
        }
        changes.retain(|change| change.old != change.new);
        Ok(())
    }

    /// Gives the cells of `target` a format each, in one undo step: that of `styles` at the
    /// position `format_at` says for its row and column counted from the corner of `target`, or
    /// the one it has if it says none. With `keep_quotes` a cell that holds a quoted text keeps its
    /// quote. `None` when nothing changed.
    pub fn paint_styles(
        &mut self,
        target: &Area,
        styles: &[Style],
        keep_quotes: bool,
        format_at: impl Fn(i32, i32) -> Option<usize>,
    ) -> Result<Option<Area>, PaintFormatError> {
        if !valid_area(target) {
            return Err(PaintFormatError::Model("Invalid area".to_string()));
        }
        self.model.workbook.worksheet(target.sheet)?;
        let mut plan = PaintPlan::default();
        plan.visit(i64::from(target.height) * i64::from(target.width))?;
        let table = &mut self.model.workbook.styles;
        let indexes: Vec<(i32, i32)> = styles
            .iter()
            .map(|style| {
                let plain = table.get_style_index_or_create(style);
                if !keep_quotes {
                    return (plain, plain);
                }
                let quoted = Style {
                    quote_prefix: true,
                    ..style.clone()
                };
                (plain, table.get_style_index_or_create(&quoted))
            })
            .collect();
        let formats = &self.model.workbook.styles.cell_xfs;
        let ws = self.model.workbook.worksheet(target.sheet)?;
        let row_styles = ws.row_styles();
        let col_styles = ws.column_styles(target.column, target.column + target.width - 1)?;
        for down in 0..target.height {
            let row = target.row + down;
            let row_style = row_styles.get(&row).copied();
            for across in 0..target.width {
                let column = target.column + across;
                let Some(position) = format_at(down, across) else {
                    continue;
                };
                let Some(&(plain, quoted)) = indexes.get(position) else {
                    return Err(PaintFormatError::Model("Unknown format".to_string()));
                };
                let is_quoted = keep_quotes
                    && ws.sheet_data.get(row, column).is_some_and(|cell| {
                        usize::try_from(cell.get_style())
                            .ok()
                            .and_then(|index| formats.get(index))
                            .is_some_and(|format| format.quote_prefix)
                    });
                let desired = if is_quoted { quoted } else { plain };
                let inherited = row_style.unwrap_or(col_styles[across as usize]);
                plan.cell(ws, row, column, desired, inherited)?;
            }
        }
        let painted = Area {
            sheet: target.sheet,
            row: target.row,
            column: target.column,
            width: target.width,
            height: target.height,
        };
        self.apply_plan(painted, plan)
    }

    fn apply_plan(
        &mut self,
        painted: Area,
        plan: PaintPlan,
    ) -> Result<Option<Area>, PaintFormatError> {
        if plan.is_empty() {
            return Ok(None);
        }
        let old_cols = plan
            .new_cols
            .as_ref()
            .map(|_| {
                self.model
                    .workbook
                    .worksheet(painted.sheet)
                    .map(|ws| ws.cols.clone())
            })
            .transpose()?;
        self.apply_paint_format(
            painted.sheet,
            plan.new_cols.as_deref(),
            &plan.row_changes,
            &plan.cell_changes,
            false,
        )?;
        self.push_diff_list(vec![Diff::PaintFormat {
            sheet: painted.sheet,
            row: painted.row,
            column: painted.column,
            width: painted.width,
            height: painted.height,
            old_cols,
            new_cols: plan.new_cols,
            row_changes: plan.row_changes,
            cell_changes: plan.cell_changes,
        }]);
        Ok(Some(painted))
    }

    pub(super) fn apply_paint_format(
        &mut self,
        sheet: u32,
        cols: Option<&[Col]>,
        row_changes: &[RowChange],
        cell_changes: &[CellStyleChange],
        undo: bool,
    ) -> Result<(), String> {
        // Checked before anything is written, so no change below can fail and a paint, its
        // undo or its redo applies whole or not at all.
        if let Some(change) = cell_changes
            .iter()
            .find(|change| !is_valid_row(change.row) || !is_valid_column_number(change.column))
        {
            return Err(format!(
                "Cell at row {} and column {} is outside the sheet",
                change.row, change.column
            ));
        }
        let ws = self.model.workbook.worksheet_mut(sheet)?;
        if let Some(cols) = cols {
            ws.cols = cols.to_vec();
        }
        if !row_changes.is_empty() {
            ws.apply_row_changes(row_changes, undo);
        }
        for change in cell_changes {
            let target = if undo { change.old } else { change.new };
            match target {
                Some(style_index) => ws.set_cell_style(change.row, change.column, style_index)?,
                None => match ws.cell(change.row, change.column) {
                    Some(Cell::EmptyCell { .. }) if undo => {
                        ws.remove_cell(change.row, change.column)?;
                    }
                    Some(Cell::EmptyCell { .. }) => {
                        ws.sheet_data.remove(change.row, change.column);
                    }
                    Some(_) => ws.set_cell_style(change.row, change.column, 0)?,
                    None => {}
                },
            }
        }
        Ok(())
    }
}

use std::collections::{BTreeSet, HashMap};

use crate::{
    constants::{LAST_COLUMN, LAST_ROW},
    expressions::types::Area,
    types::{Cell, Col, Worksheet},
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
    /// The paint would change more cells than one step allows.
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

const MAX_PAINT_CELLS: i64 = 1_000_000;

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

// IronCalc reads the first row entry that names a row; keep the first entry's custom format.
fn row_styles_map(ws: &Worksheet) -> HashMap<i32, Option<i32>> {
    let mut map = HashMap::new();
    for row in &ws.rows {
        map.entry(row.r)
            .or_insert_with(|| row.custom_format.then_some(row.s));
    }
    map
}

// First-entry-wins column styles for columns `first..=last`, defaulting to 0.
fn col_styles_in(ws: &Worksheet, first: i32, last: i32) -> Vec<i32> {
    let len = (last - first + 1) as usize;
    let mut styles = vec![0; len];
    let mut next: Vec<usize> = (0..=len).collect();
    fn find(next: &mut [usize], mut at: usize) -> usize {
        while next[at] != at {
            next[at] = next[next[at]];
            at = next[at];
        }
        at
    }
    for col in &ws.cols {
        let from = col.min.max(first);
        let to = col.max.min(last);
        if from > to {
            continue;
        }
        let mut at = find(&mut next, (from - first) as usize);
        while at < len && first + at as i32 <= to {
            styles[at] = col.style.unwrap_or(0);
            next[at] = at + 1;
            at = find(&mut next, at + 1);
        }
    }
    styles
}

fn plan_cell_change(
    ws: &Worksheet,
    row: i32,
    column: i32,
    desired: i32,
    inherited: i32,
    changes: &mut Vec<CellStyleChange>,
) {
    match ws.sheet_data.get(row, column) {
        Some(cell) => {
            let old_style = cell.get_style();
            if old_style != desired {
                let new = if matches!(cell, Cell::EmptyCell { .. }) && desired == inherited {
                    None
                } else {
                    Some(desired)
                };
                changes.push(CellStyleChange {
                    row,
                    column,
                    old: Some(old_style),
                    new,
                });
            }
        }
        None => {
            if desired != inherited {
                changes.push(CellStyleChange {
                    row,
                    column,
                    old: None,
                    new: Some(desired),
                });
            }
        }
    }
}

struct PaintPlan {
    new_cols: Option<Vec<Col>>,
    row_changes: Vec<RowChange>,
    cell_changes: Vec<CellStyleChange>,
}

impl PaintPlan {
    fn is_empty(&self) -> bool {
        self.new_cols.is_none() && self.row_changes.is_empty() && self.cell_changes.is_empty()
    }
}

fn uniform_columns(src_ws: &Worksheet, source: &Area) -> Option<Vec<i32>> {
    if i64::from(source.height) * i64::from(source.width) > MAX_PAINT_CELLS {
        return None;
    }
    let rows = row_styles_map(src_ws);
    let cols = col_styles_in(src_ws, source.column, source.column + source.width - 1);
    let mut first_row = Vec::with_capacity(source.width as usize);
    for dc in 0..source.width {
        let style = src_ws
            .sheet_data
            .get(source.row, source.column + dc)
            .map(Cell::get_style)
            .or_else(|| rows.get(&source.row).copied().flatten())
            .unwrap_or(cols[dc as usize]);
        first_row.push(style);
    }
    for dr in 1..source.height {
        let r = source.row + dr;
        let row_style = rows.get(&r).copied().flatten();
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
    if i64::from(source.height) * i64::from(source.width) > MAX_PAINT_CELLS {
        return None;
    }
    let rows = row_styles_map(src_ws);
    let cols = col_styles_in(src_ws, source.column, source.column + source.width - 1);
    let mut first_col = Vec::with_capacity(source.height as usize);
    for dr in 0..source.height {
        let r = source.row + dr;
        let row_style = rows.get(&r).copied().flatten();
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

fn visit_columns_cells<'a>(
    ws: &'a Worksheet,
    first_col: i32,
    width: i32,
    mut visit: impl FnMut(i32, i32, &'a Cell),
) {
    let last_col = first_col + width - 1;
    for r in ws.sheet_data.rows() {
        if (width as usize) <= ws.sheet_data.row_len(r) {
            for c in first_col..=last_col {
                if let Some(cell) = ws.sheet_data.get(r, c) {
                    visit(r, c, cell);
                }
            }
        } else {
            for (c, cell) in ws.sheet_data.row_cells(r) {
                if (first_col..=last_col).contains(&c) {
                    visit(r, c, cell);
                }
            }
        }
    }
}

fn plan_whole_sheet(
    src_ws: &Worksheet,
    source: &Area,
    tgt_ws: &Worksheet,
) -> Result<PaintPlan, PaintFormatError> {
    let tgt_row_styles = row_styles_map(tgt_ws);
    if source.row == 1
        && source.height == LAST_ROW
        && source.column == 1
        && source.width == LAST_COLUMN
    {
        let src_col_styles = col_styles_in(src_ws, 1, LAST_COLUMN);
        let src_row_styles = row_styles_map(src_ws);
        let desired_cols: Vec<Option<i32>> = src_col_styles
            .iter()
            .map(|&s| (s != 0).then_some(s))
            .collect();
        let new_cols = tgt_ws.plan_column_styles(1, LAST_COLUMN, &desired_cols);
        let mut all_rows: BTreeSet<i32> = BTreeSet::new();
        for (&r, s) in &src_row_styles {
            if s.is_some() {
                all_rows.insert(r);
            }
        }
        for (&r, s) in &tgt_row_styles {
            if s.is_some() {
                all_rows.insert(r);
            }
        }
        let row_updates: Vec<(i32, Option<i32>)> = all_rows
            .iter()
            .map(|&r| (r, src_row_styles.get(&r).copied().flatten()))
            .collect();
        let row_changes = tgt_ws.plan_row_styles(&row_updates);
        let mut src_cells: HashMap<(i32, i32), i32> = HashMap::new();
        let mut coords: BTreeSet<(i32, i32)> = BTreeSet::new();
        let inherited_at = |r: i32, c: i32| {
            let row_style = src_row_styles.get(&r).copied().flatten();
            let col_style = src_col_styles[(c - 1) as usize];
            row_style.unwrap_or(col_style)
        };
        for (r, c, cell) in src_ws.sheet_data.iter() {
            let inherited = inherited_at(r, c);
            let style = cell.get_style();
            if style != inherited {
                src_cells.insert((r, c), style);
                coords.insert((r, c));
            }
        }
        for (r, c, cell) in tgt_ws.sheet_data.iter() {
            let inherited = inherited_at(r, c);
            let desired = src_cells.get(&(r, c)).copied().unwrap_or(inherited);
            if cell.get_style() != desired {
                coords.insert((r, c));
            }
        }
        if (coords.len() as i64) > MAX_PAINT_CELLS {
            return Err(PaintFormatError::TooManyCells);
        }
        let mut cell_changes = Vec::new();
        for (r, c) in coords {
            let inherited = inherited_at(r, c);
            let desired = src_cells.get(&(r, c)).copied().unwrap_or(inherited);
            plan_cell_change(tgt_ws, r, c, desired, inherited, &mut cell_changes);
        }
        return Ok(PaintPlan {
            new_cols,
            row_changes,
            cell_changes,
        });
    }
    if let Some(pattern) = uniform_columns(src_ws, source) {
        let sw = pattern.len();
        let desired_cols: Vec<Option<i32>> = (0..LAST_COLUMN as usize)
            .map(|idx| {
                let s = pattern[idx % sw];
                (s != 0).then_some(s)
            })
            .collect();
        let new_cols = tgt_ws.plan_column_styles(1, LAST_COLUMN, &desired_cols);
        let row_updates: Vec<(i32, Option<i32>)> = tgt_row_styles
            .iter()
            .filter_map(|(&r, s)| s.map(|_| (r, None)))
            .collect();
        let row_changes = tgt_ws.plan_row_styles(&row_updates);
        let mut cell_changes = Vec::new();
        for (r, c, _) in tgt_ws.sheet_data.iter() {
            let desired = pattern[((c - 1) as usize) % sw];
            plan_cell_change(tgt_ws, r, c, desired, desired, &mut cell_changes);
        }
        if (cell_changes.len() as i64) > MAX_PAINT_CELLS {
            return Err(PaintFormatError::TooManyCells);
        }
        return Ok(PaintPlan {
            new_cols,
            row_changes,
            cell_changes,
        });
    }
    if source.row == 1 && source.height == LAST_ROW {
        let sw = source.width;
        let src_col_styles = col_styles_in(src_ws, source.column, source.column + sw - 1);
        let src_row_styles = row_styles_map(src_ws);
        let mut src_cells: HashMap<(i32, i32), i32> = HashMap::new();
        let mut src_cell_rows: BTreeSet<i32> = BTreeSet::new();
        visit_columns_cells(src_ws, source.column, sw, |r, c, cell| {
            let dc = c - source.column;
            let inherited = src_row_styles
                .get(&r)
                .copied()
                .flatten()
                .unwrap_or(src_col_styles[dc as usize]);
            let style = cell.get_style();
            if style != inherited {
                src_cells.insert((r, dc), style);
                src_cell_rows.insert(r);
            }
        });
        if (src_cell_rows.len() as i64) * i64::from(LAST_COLUMN) > MAX_PAINT_CELLS {
            return Err(PaintFormatError::PatternNotSupported);
        }
        let desired_cols: Vec<Option<i32>> = (0..LAST_COLUMN as usize)
            .map(|idx| {
                let s = src_col_styles[idx % (sw as usize)];
                (s != 0).then_some(s)
            })
            .collect();
        let new_cols = tgt_ws.plan_column_styles(1, LAST_COLUMN, &desired_cols);
        let mut all_rows: BTreeSet<i32> = BTreeSet::new();
        for (&r, s) in &src_row_styles {
            if s.is_some() {
                all_rows.insert(r);
            }
        }
        for (&r, s) in &tgt_row_styles {
            if s.is_some() {
                all_rows.insert(r);
            }
        }
        let row_updates: Vec<(i32, Option<i32>)> = all_rows
            .iter()
            .map(|&r| (r, src_row_styles.get(&r).copied().flatten()))
            .collect();
        let row_changes = tgt_ws.plan_row_styles(&row_updates);
        let mut cell_changes = Vec::new();
        let mut visited: BTreeSet<(i32, i32)> = BTreeSet::new();
        for &r in &src_cell_rows {
            let row_style = src_row_styles.get(&r).copied().flatten();
            for c in 1..=LAST_COLUMN {
                let dc = (c - 1) % sw;
                let col_style = src_col_styles[dc as usize];
                let inherited = row_style.unwrap_or(col_style);
                let desired = src_cells.get(&(r, dc)).copied().unwrap_or(inherited);
                visited.insert((r, c));
                plan_cell_change(tgt_ws, r, c, desired, inherited, &mut cell_changes);
            }
        }
        for (r, c, _) in tgt_ws.sheet_data.iter() {
            if visited.contains(&(r, c)) {
                continue;
            }
            let dc = (c - 1) % sw;
            let row_style = src_row_styles.get(&r).copied().flatten();
            let col_style = src_col_styles[dc as usize];
            let inherited = row_style.unwrap_or(col_style);
            plan_cell_change(tgt_ws, r, c, inherited, inherited, &mut cell_changes);
        }
        if (cell_changes.len() as i64) > MAX_PAINT_CELLS {
            return Err(PaintFormatError::TooManyCells);
        }
        return Ok(PaintPlan {
            new_cols,
            row_changes,
            cell_changes,
        });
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
    let (src_col_styles, src_row_styles, src_cells) =
        if source.row == 1 && source.height == LAST_ROW {
            let col_styles = col_styles_in(src_ws, source.column, source.column + sw - 1);
            let row_styles = row_styles_map(src_ws);
            let mut cells: HashMap<(i32, i32), i32> = HashMap::new();
            visit_columns_cells(src_ws, source.column, sw, |r, c, cell| {
                let dc = c - source.column;
                let inherited = row_styles
                    .get(&r)
                    .copied()
                    .flatten()
                    .unwrap_or(col_styles[dc as usize]);
                let style = cell.get_style();
                if style != inherited {
                    cells.insert((r, dc), style);
                }
            });
            (col_styles, row_styles, cells)
        } else if let Some(col_styles) = uniform_columns(src_ws, source) {
            (col_styles, HashMap::new(), HashMap::new())
        } else {
            return Err(PaintFormatError::PatternNotSupported);
        };

    let desired_col_styles: Vec<i32> = (0..tw as usize)
        .map(|dtc| src_col_styles[dtc % (sw as usize)])
        .collect();
    let desired_col_opts: Vec<Option<i32>> = desired_col_styles
        .iter()
        .map(|&s| (s != 0).then_some(s))
        .collect();
    let new_cols = tgt_ws.plan_column_styles(tc0, tc0 + tw - 1, &desired_col_opts);
    let tgt_row_styles = row_styles_map(tgt_ws);

    let mut touched_rows: BTreeSet<i32> = BTreeSet::new();
    for &(r, _) in src_cells.keys() {
        touched_rows.insert(r);
    }
    for (&r, s) in &src_row_styles {
        if s.is_some() {
            touched_rows.insert(r);
        }
    }
    for (&r, s) in &tgt_row_styles {
        if s.is_some() {
            touched_rows.insert(r);
        }
    }
    visit_columns_cells(tgt_ws, tc0, tw, |r, c, cell| {
        let dc = (c - tc0) % sw;
        let src_row_style = src_row_styles.get(&r).copied().flatten();
        let desired = src_cells
            .get(&(r, dc))
            .copied()
            .or(src_row_style)
            .unwrap_or(src_col_styles[dc as usize]);
        if cell.get_style() != desired {
            touched_rows.insert(r);
        }
    });
    if (touched_rows.len() as i64) * i64::from(tw) > MAX_PAINT_CELLS {
        return Err(PaintFormatError::TooManyCells);
    }

    let mut cell_changes = Vec::new();
    for r in touched_rows {
        let src_row_style = src_row_styles.get(&r).copied().flatten();
        let tgt_row_style = tgt_row_styles.get(&r).copied().flatten();
        for dtc in 0..tw {
            let c = tc0 + dtc;
            let dc = dtc % sw;
            let desired = src_cells
                .get(&(r, dc))
                .copied()
                .or(src_row_style)
                .unwrap_or(src_col_styles[dc as usize]);
            let inherited = tgt_row_style.unwrap_or(desired_col_styles[dtc as usize]);
            plan_cell_change(tgt_ws, r, c, desired, inherited, &mut cell_changes);
        }
    }
    Ok(PaintPlan {
        new_cols,
        row_changes: Vec::new(),
        cell_changes,
    })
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
    let (src_row_styles, src_col_styles, src_cells) =
        if source.column == 1 && source.width == LAST_COLUMN {
            let row_map = row_styles_map(src_ws);
            let row_styles: Vec<Option<i32>> = (0..sh)
                .map(|dr| row_map.get(&(source.row + dr)).copied().flatten())
                .collect();
            let col_styles = col_styles_in(src_ws, 1, LAST_COLUMN);
            let mut cells: HashMap<(i32, i32), i32> = HashMap::new();
            for dr in 0..sh {
                let row_style = row_styles[dr as usize];
                for (c, cell) in src_ws.sheet_data.row_cells(source.row + dr) {
                    let inherited = row_style.unwrap_or(col_styles[(c - 1) as usize]);
                    let style = cell.get_style();
                    if style != inherited {
                        cells.insert((dr, c), style);
                    }
                }
            }
            (row_styles, col_styles, cells)
        } else if let Some(uniform) = uniform_rows(src_ws, source) {
            let row_styles = uniform.into_iter().map(|s| (s != 0).then_some(s)).collect();
            (row_styles, vec![0; LAST_COLUMN as usize], HashMap::new())
        } else {
            return plan_finite(src_ws, source, tgt_ws, painted);
        };

    let row_updates: Vec<(i32, Option<i32>)> = (0..th)
        .map(|dtr| (tr0 + dtr, src_row_styles[(dtr % sh) as usize]))
        .collect();
    let row_changes = tgt_ws.plan_row_styles(&row_updates);
    let tgt_col_styles = col_styles_in(tgt_ws, 1, LAST_COLUMN);

    let mut touched_cols: BTreeSet<i32> = BTreeSet::new();
    for &(_, c) in src_cells.keys() {
        touched_cols.insert(c);
    }
    for (idx, (&sc, &tc)) in src_col_styles.iter().zip(&tgt_col_styles).enumerate() {
        if sc != 0 || tc != 0 {
            touched_cols.insert(idx as i32 + 1);
        }
    }
    for dtr in 0..th {
        let r = tr0 + dtr;
        let dr = dtr % sh;
        let row_style = src_row_styles[dr as usize];
        for (c, cell) in tgt_ws.sheet_data.row_cells(r) {
            let desired = src_cells
                .get(&(dr, c))
                .copied()
                .or(row_style)
                .unwrap_or(src_col_styles[(c - 1) as usize]);
            if cell.get_style() != desired {
                touched_cols.insert(c);
            }
        }
    }
    if i64::from(th) * (touched_cols.len() as i64) > MAX_PAINT_CELLS {
        return Err(PaintFormatError::TooManyCells);
    }

    let mut cell_changes = Vec::new();
    for dtr in 0..th {
        let r = tr0 + dtr;
        let dr = dtr % sh;
        let row_style = src_row_styles[dr as usize];
        for &c in &touched_cols {
            let desired = src_cells
                .get(&(dr, c))
                .copied()
                .or(row_style)
                .unwrap_or(src_col_styles[(c - 1) as usize]);
            let inherited = row_style.unwrap_or(tgt_col_styles[(c - 1) as usize]);
            plan_cell_change(tgt_ws, r, c, desired, inherited, &mut cell_changes);
        }
    }
    Ok(PaintPlan {
        new_cols: None,
        row_changes,
        cell_changes,
    })
}

fn plan_finite(
    src_ws: &Worksheet,
    source: &Area,
    tgt_ws: &Worksheet,
    painted: &Area,
) -> Result<PaintPlan, PaintFormatError> {
    if i64::from(painted.height) * i64::from(painted.width) > MAX_PAINT_CELLS {
        return Err(PaintFormatError::TooManyCells);
    }
    let sh = source.height;
    let sw = source.width;
    let src_row_styles = row_styles_map(src_ws);
    let src_col_styles = col_styles_in(src_ws, source.column, source.column + sw - 1);
    let mut source_styles = Vec::with_capacity((sh as usize) * (sw as usize));
    for dr in 0..sh {
        let r = source.row + dr;
        let row_style = src_row_styles.get(&r).copied().flatten();
        for dc in 0..sw {
            let c = source.column + dc;
            let style = src_ws
                .sheet_data
                .get(r, c)
                .map(Cell::get_style)
                .or(row_style)
                .unwrap_or(src_col_styles[dc as usize]);
            source_styles.push(style);
        }
    }

    let tgt_row_styles = row_styles_map(tgt_ws);
    let tgt_col_styles = col_styles_in(tgt_ws, painted.column, painted.column + painted.width - 1);
    let mut cell_changes = Vec::new();
    for dr in 0..painted.height {
        let r = painted.row + dr;
        let row_style = tgt_row_styles.get(&r).copied().flatten();
        let src_row_offset = ((dr % sh) as usize) * (sw as usize);
        for dc in 0..painted.width {
            let c = painted.column + dc;
            let desired = source_styles[src_row_offset + ((dc % sw) as usize)];
            let inherited = row_style.unwrap_or(tgt_col_styles[dc as usize]);
            plan_cell_change(tgt_ws, r, c, desired, inherited, &mut cell_changes);
        }
    }
    Ok(PaintPlan {
        new_cols: None,
        row_changes: Vec::new(),
        cell_changes,
    })
}

impl UserModel<'_> {
    /// Copies cell styles from `source` onto `target` in one undo step; `None` when nothing changed.
    pub fn paint_format(
        &mut self,
        source: &Area,
        target: &Area,
    ) -> Result<Option<Area>, PaintFormatError> {
        let painted = painted_area(source, target)?;
        let plan = {
            let src_ws = self.model.workbook.worksheet(source.sheet)?;
            let tgt_ws = self.model.workbook.worksheet(painted.sheet)?;
            let whole_cols = painted.row == 1 && painted.height == LAST_ROW;
            let whole_rows = painted.column == 1 && painted.width == LAST_COLUMN;
            match (whole_cols, whole_rows) {
                (true, true) => plan_whole_sheet(src_ws, source, tgt_ws)?,
                (true, false) => plan_whole_columns(src_ws, source, tgt_ws, &painted)?,
                (false, true) => plan_whole_rows(src_ws, source, tgt_ws, &painted)?,
                (false, false) => plan_finite(src_ws, source, tgt_ws, &painted)?,
            }
        };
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
                    Some(Cell::EmptyCell { .. }) => ws.remove_cell(change.row, change.column)?,
                    Some(_) => ws.set_cell_style(change.row, change.column, 0)?,
                    None => {}
                },
            }
        }
        Ok(())
    }
}

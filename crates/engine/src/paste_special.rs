use ironcalc::base::ClipboardData;
use ironcalc::base::expressions::parser::stringify::to_english_string;
use ironcalc::base::expressions::parser::{Node, Parser, new_parser_english};
use ironcalc::base::expressions::types::CellReferenceRC;
use ironcalc::base::types::{Border, Style};
use serde_json::{Map, Value};
use zenkai_types::{CellPos, ColIdx, MAX_COLS, MAX_ROWS, Range, RowIdx, SheetId};

use crate::error::EngineError;
use crate::paste_block::{BlankPaint, corners, past_part};
use crate::range_set::RangeSet;
use crate::shared_copies::FilledFormat;
use crate::workbook::{
    Copied, MAX_FILL_CELLS, Workbook, col_i32, is_whole_lines, rejected, row_i32, select,
    tiled_extent,
};

// A sheet index no workbook has: IronCalc then finds no conditional formats to duplicate,
// which a paste of formulas only, or of a transposed block, must not bring along.
const NO_SHEET: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteContent {
    All,
    Formulas,
    Formats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    AsCopied,
    Transposed,
}

// Excel's Skip blanks: a copied cell with no content leaves its target cell as it is,
// formats included, instead of emptying it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blanks {
    Paste,
    Skip,
}

struct SourceCell {
    row: i32,
    col: i32,
    fields: Map<String, Value>,
}

// The copied block in the engine's own clipboard coordinates: 1-based rows and columns.
struct Source {
    // What was asked for, or only `held`, the part that has `cells`. The rest is blank.
    block: Range,
    held: Range,
    range: (i32, i32, i32, i32),
    cells: Vec<SourceCell>,
}

impl Source {
    fn read(copied: &Copied, whole: bool) -> Result<Source, EngineError> {
        let payload = &copied.payload;
        let held = copied.held()?;
        let block = if whole { copied.range } else { held };
        let data = payload
            .get("data")
            .and_then(Value::as_object)
            .ok_or_else(|| rejected("clipboard payload lacks data"))?;
        let mut cells = Vec::new();
        for (row_key, row) in data {
            let row_number: i32 = row_key.parse().map_err(rejected)?;
            let row = row
                .as_object()
                .ok_or_else(|| rejected("clipboard row is not an object"))?;
            for (col_key, cell) in row {
                cells.push(SourceCell {
                    row: row_number,
                    col: col_key.parse().map_err(rejected)?,
                    fields: cell
                        .as_object()
                        .cloned()
                        .ok_or_else(|| rejected("clipboard cell is not an object"))?,
                });
            }
        }
        Ok(Source {
            block,
            held,
            range: corners(block),
            cells,
        })
    }
}

fn is_blank(fields: &Map<String, Value>) -> bool {
    fields
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(str::is_empty)
        && !fields
            .get("is_spill")
            .and_then(Value::as_bool)
            .unwrap_or(false)
}

fn block_extent(span: i32) -> u32 {
    u32::try_from(span).map_or(1, |span| span + 1)
}

// What each tile of a paste writes: the copied block, with the options of the dialog.
struct Tile<'a> {
    source: &'a Source,
    content: PasteContent,
    transposed: bool,
    skip_blanks: bool,
    styled: bool,
    spans: (i32, i32),
    sheet_name: String,
    parser: Option<Parser<'static>>,
}

// `target` is where the block lands; a target that holds the block a whole number of times
// is filled with it, as Excel does, and any other target takes it once from its first cell.
// Returns the cells whose content it wrote.
pub(crate) fn paste_special(
    book: &mut Workbook,
    sheet: SheetId,
    target: Range,
    copied: &Copied,
    content: PasteContent,
    orientation: Orientation,
    blanks: Blanks,
) -> Result<Vec<Range>, EngineError> {
    // Whole lines land whole only as they were copied and where they fit. Otherwise they end
    // where their cells do.
    let (past_row, past_col) = (
        target.start.row.get() + copied.range.rows(),
        u32::from(target.start.col.get()) + u32::from(copied.range.cols()),
    );
    let lands_whole = !is_whole_lines(copied.range)
        || orientation == Orientation::AsCopied
            && blanks == Blanks::Paste
            && past_row <= MAX_ROWS
            && past_col <= u32::from(MAX_COLS);
    let source = Source::read(copied, lands_whole)?;
    let (first_row, first_col, last_row, last_col) = source.range;
    let (rows_span, cols_span) = (last_row - first_row, last_col - first_col);
    let transposed = orientation == Orientation::Transposed;
    let spans = if transposed {
        (cols_span, rows_span)
    } else {
        (rows_span, cols_span)
    };
    let (block_rows, block_cols) = (block_extent(spans.0), block_extent(spans.1));
    let rows = tiled_extent(target.rows(), block_rows);
    let cols = tiled_extent(u32::from(target.cols()), block_cols);
    let end_row = i64::from(target.start.row.get()) + i64::from(rows) - 1;
    let end_col = i64::from(target.start.col.get()) + i64::from(cols) - 1;
    if end_row >= i64::from(MAX_ROWS) || end_col >= i64::from(MAX_COLS) {
        return Err(EngineError::PastSheetEdge);
    }
    let tiles = u64::from(rows / block_rows) * u64::from(cols / block_cols);
    if tiles.saturating_mul(source.held.cell_count()) > MAX_FILL_CELLS {
        return Err(EngineError::FillTooManyCells);
    }
    let sheet_name = book
        .model
        .get_model()
        .workbook
        .worksheet(sheet.0)
        .map_err(|_| EngineError::UnknownSheet(sheet))?
        .get_name();
    let parser = (transposed && content != PasteContent::Formats).then(|| formula_parser(book));
    let mut tile = Tile {
        source: &source,
        content,
        transposed,
        skip_blanks: blanks == Blanks::Skip,
        styled: copied.styled,
        spans,
        sheet_name,
        parser,
    };
    let whole = tile.is_whole();
    let origins: Vec<CellPos> = (0..rows / block_rows)
        .flat_map(|down| {
            (0..cols / block_cols).map(move |across| {
                CellPos::new(
                    target.start.row.offset(i64::from(down * block_rows)),
                    target.start.col.offset(i64::from(across * block_cols)),
                )
            })
        })
        .collect();
    let pasted = Range::new(
        target.start,
        CellPos::new(
            target.start.row.offset(i64::from(rows) - 1),
            target.start.col.offset(i64::from(cols) - 1),
        ),
    );
    let one_formula = origins.len() > 1 && copies_one_formula(book, sheet, copied, &tile, pasted)?;
    let written = if one_formula {
        RangeSet::of([pasted])
    } else {
        written_cells(&source, &origins, pasted, &tile)
    };
    let mut paste_at = |book: &mut Workbook, at: CellPos| {
        if whole {
            let paint = BlankPaint::AfterAllTiles;
            book.paste_block(sheet, at, copied, source.block, paint, false)
        } else {
            tile.paste(book, sheet, at)
        }
    };
    let mut paste_tiles = |book: &mut Workbook| {
        // All at once: each tile on its own would index the sheet's ignores again.
        book.forget_ignores(sheet, &written);
        if one_formula {
            let format = if content == PasteContent::Formulas {
                FilledFormat::Kept
            } else {
                FilledFormat::OfSource
            };
            return paste_one_formula(book, sheet, pasted, format, |book| {
                paste_at(book, pasted.start)
            });
        }
        let brings_formats = content != PasteContent::Formulas && blanks == Blanks::Paste;
        if brings_formats && !transposed && is_whole_lines(source.block) {
            book.paint_lines(sheet, pasted, copied, content)?;
        }
        origins.iter().try_for_each(|at| paste_at(book, *at))?;
        if brings_formats {
            book.paint_blanks(sheet, pasted, copied, content, orientation)?;
        }
        Ok(())
    };
    // Skip blanks pastes one IronCalc undo step per cell, so even a single tile is grouped.
    let areas: Vec<Range> = written.iter().collect();
    book.naming_headers(sheet, &areas, |book| match origins.as_slice() {
        [_] if whole && source.block == source.held => paste_tiles(book),
        _ => book.as_one_undo_step_or_nothing(paste_tiles),
    })?;
    Ok(areas)
}

// Whether `copied` is one cell with a formula that every cell of `target` can share. What a
// paste adds or refuses cell by cell is left to the tiles: conditional formats, the rows a
// filter hides, arrays, the texts of the Text format and the quote prefix a formula read from
// a file can have.
fn copies_one_formula(
    book: &mut Workbook,
    sheet: SheetId,
    copied: &Copied,
    tile: &Tile<'_>,
    target: Range,
) -> Result<bool, EngineError> {
    if tile.transposed || tile.content == PasteContent::Formats {
        return Ok(false);
    }
    let (first_row, first_col, last_row, last_col) = tile.source.range;
    let ([cell], true) = (
        tile.source.cells.as_slice(),
        (first_row, first_col) == (last_row, last_col),
    ) else {
        return Ok(false);
    };
    let brings_rules = tile.is_whole()
        && !copied
            .payload
            .get("conditional_formats")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty);
    let style = |field: &str| cell.fields.get("style").and_then(|style| style.get(field));
    let has_own_way = if tile.content == PasteContent::Formulas {
        style("quote_prefix").and_then(Value::as_bool) != Some(false)
    } else {
        style("num_fmt").is_none_or(|code| code == "@")
    };
    let is_literal = cell
        .fields
        .get("input")
        .is_some_and(|input| input.get("Literal").is_some());
    if brings_rules || has_own_way || is_literal || book.check_paste_rows(sheet, target).is_err() {
        return Ok(false);
    }
    let Some(text) = cell.fields.get("text").and_then(Value::as_str) else {
        return Ok(false);
    };
    let from = CellPos::new(
        RowIdx::clamped(i64::from(cell.row) - 1),
        ColIdx::clamped(i64::from(cell.col) - 1),
    );
    let shared = book.can_share_copies(sheet, text, from, target)?;
    if shared {
        book.check_longest_copy(sheet, from, text, target)?;
    }
    Ok(shared)
}

// Inside a step that is open. Evaluated once at its end: the value of the first cell could
// spill an array of another cell over the rest.
fn paste_one_formula(
    book: &mut Workbook,
    sheet: SheetId,
    target: Range,
    format: FilledFormat,
    paste_first: impl FnOnce(&mut Workbook) -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    book.log_bookkeeping(sheet, target);
    book.evaluated_once(|book| {
        paste_first(book)?;
        book.share_first_cell(sheet, target, format)
    })?;
    book.model
        .select_without_invalidation(|model| select(model, sheet, Range::single(target.end)))
}

fn written_cells(source: &Source, origins: &[CellPos], pasted: Range, tile: &Tile<'_>) -> RangeSet {
    if tile.content == PasteContent::Formats {
        return RangeSet::default();
    }
    if !tile.skip_blanks {
        return RangeSet::of([pasted]);
    }
    let (first_row, first_col, ..) = source.range;
    let offsets: Vec<(i32, i32)> = source
        .cells
        .iter()
        .filter(|cell| !is_blank(&cell.fields))
        .map(|cell| (cell.row - first_row, cell.col - first_col))
        .map(|(row, col)| {
            if tile.transposed {
                (col, row)
            } else {
                (row, col)
            }
        })
        .collect();
    RangeSet::of(origins.iter().flat_map(|at| {
        offsets.iter().map(move |(row, col)| {
            Range::single(CellPos::new(
                at.row.offset(i64::from(*row)),
                at.col.offset(i64::from(*col)),
            ))
        })
    }))
}

impl Tile<'_> {
    // What the engine's own paste does, conditional formats included.
    fn is_whole(&self) -> bool {
        self.content == PasteContent::All && !self.transposed && !self.skip_blanks
    }

    fn paste(
        &mut self,
        book: &mut Workbook,
        sheet: SheetId,
        at: CellPos,
    ) -> Result<(), EngineError> {
        let held = self.source.held;
        let (held_rows, held_cols) = if self.transposed {
            (u32::from(held.cols()), held.rows())
        } else {
            (held.rows(), u32::from(held.cols()))
        };
        let whole_target = Range::new(
            at,
            CellPos::new(
                at.row.offset(i64::from(self.spans.0)),
                at.col.offset(i64::from(self.spans.1)),
            ),
        );
        if self.content != PasteContent::Formats {
            book.check_paste_rows(sheet, whole_target)?;
        }
        self.paste_held(
            book,
            sheet,
            at,
            (held_rows as i32 - 1, held_cols as i32 - 1),
        )?;
        if self.skip_blanks || self.content == PasteContent::Formats {
            return Ok(());
        }
        past_part(whole_target, held_rows, held_cols)
            .into_iter()
            .try_for_each(|blank| book.clear_contents(sheet, blank))
    }

    // The cells the copy holds, over as many rows and columns as `spans` says past the first.
    fn paste_held(
        &mut self,
        book: &mut Workbook,
        sheet: SheetId,
        at: CellPos,
        (new_rows_span, new_cols_span): (i32, i32),
    ) -> Result<(), EngineError> {
        let (first_row, first_col, ..) = self.source.range;
        let target = Range::new(
            at,
            CellPos::new(
                at.row.offset(i64::from(new_rows_span)),
                at.col.offset(i64::from(new_cols_span)),
            ),
        );
        let new_range = (
            first_row,
            first_col,
            first_row + new_rows_span,
            first_col + new_cols_span,
        );
        let (at_row, at_col) = (row_i32(at.row), col_i32(at.col));
        let formats_only = self.content == PasteContent::Formats;
        let mut cells = Map::new();
        let mut styles = if formats_only {
            vec![vec![Style::default(); width_of(new_cols_span)]; width_of(new_rows_span)]
        } else {
            Vec::new()
        };
        for cell in &self.source.cells {
            let blank = self.skip_blanks && is_blank(&cell.fields);
            if blank && !formats_only {
                continue;
            }
            let (row_offset, col_offset) = (cell.row - first_row, cell.col - first_col);
            let (new_row_offset, new_col_offset) = if self.transposed {
                (col_offset, row_offset)
            } else {
                (row_offset, col_offset)
            };
            let mut fields = cell.fields.clone();
            let mut style: Style = serde_json::from_value(
                fields
                    .get("style")
                    .cloned()
                    .ok_or_else(|| rejected("clipboard cell lacks style"))?,
            )
            .map_err(rejected)?;
            if self.transposed {
                swap_borders(&mut style.border);
            }
            if blank || self.content != PasteContent::All {
                let own = book
                    .model
                    .get_model()
                    .get_style_for_cell(sheet.0, at_row + new_row_offset, at_col + new_col_offset)
                    .map_err(rejected)?;
                if blank {
                    style = own;
                } else if formats_only {
                    style.quote_prefix = own.quote_prefix;
                } else {
                    style = Style {
                        quote_prefix: style.quote_prefix,
                        ..own
                    };
                }
            }
            if formats_only {
                if let Some(slot) = usize::try_from(new_row_offset)
                    .ok()
                    .and_then(|row| styles.get_mut(row))
                    .zip(usize::try_from(new_col_offset).ok())
                    .and_then(|(row, col)| row.get_mut(col))
                {
                    *slot = style;
                }
                continue;
            }
            if let Some(parser) = self.parser.as_mut() {
                let text = fields.get("text").and_then(Value::as_str).unwrap_or("");
                let moved = transposed_formula(
                    parser,
                    text,
                    &self.sheet_name,
                    (cell.row, cell.col),
                    (first_row + new_row_offset, first_col + new_col_offset),
                );
                fields.insert("text".to_string(), Value::String(moved));
            }
            fields.insert(
                "style".to_string(),
                serde_json::to_value(&style).map_err(rejected)?,
            );
            cells
                .entry((first_row + new_row_offset).to_string())
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .ok_or_else(|| rejected("clipboard row is not an object"))?
                .insert(
                    (first_col + new_col_offset).to_string(),
                    Value::Object(fields),
                );
        }
        if formats_only {
            select(&mut book.model, sheet, target)?;
            book.model
                .write_within(sheet, target, |model| model.on_paste_styles(&styles))
                .map_err(rejected)?;
            book.model.count_number_format_edit();
            book.model.count_style_edit();
            return Ok(());
        }
        if self.skip_blanks {
            book.log_bookkeeping(sheet, target);
            paste_cells_one_by_one(book, sheet, at, (first_row, first_col), &cells)?;
        } else {
            book.log_content(sheet, target);
            let data: ClipboardData =
                serde_json::from_value(Value::Object(cells)).map_err(rejected)?;
            select(&mut book.model, sheet, Range::single(at))?;
            book.model
                .paste_from_clipboard(NO_SHEET, new_range, &data, false)
                .map_err(rejected)?;
        }
        if self.content == PasteContent::All && self.styled {
            book.model.count_copy_edit();
        }
        Ok(())
    }
}

// A block paste clears the whole block first, so the cells that must stay are left out by
// pasting the others one at a time, each at its offset from the block's first cell.
fn paste_cells_one_by_one(
    book: &mut Workbook,
    sheet: SheetId,
    at: CellPos,
    first: (i32, i32),
    cells: &Map<String, Value>,
) -> Result<(), EngineError> {
    for (row_key, row) in cells {
        let row_number: i32 = row_key.parse().map_err(rejected)?;
        let row = row
            .as_object()
            .ok_or_else(|| rejected("clipboard row is not an object"))?;
        for (col_key, fields) in row {
            let col_number: i32 = col_key.parse().map_err(rejected)?;
            let mut one_row = Map::new();
            one_row.insert(col_key.clone(), fields.clone());
            let mut one = Map::new();
            one.insert(row_key.clone(), Value::Object(one_row));
            let data: ClipboardData =
                serde_json::from_value(Value::Object(one)).map_err(rejected)?;
            let place = CellPos::new(
                at.row.offset(i64::from(row_number - first.0)),
                at.col.offset(i64::from(col_number - first.1)),
            );
            select(&mut book.model, sheet, Range::single(place))?;
            book.model
                .paste_from_clipboard(
                    NO_SHEET,
                    (row_number, col_number, row_number, col_number),
                    &data,
                    false,
                )
                .map_err(rejected)?;
        }
    }
    Ok(())
}

fn width_of(span: i32) -> usize {
    usize::try_from(span).unwrap_or(0) + 1
}

// The parser's tables, not the file's: tables move with row and column edits.
pub(crate) fn formula_parser(book: &Workbook) -> Parser<'static> {
    let model = book.model.get_model();
    let workbook = &model.workbook;
    new_parser_english(
        workbook
            .worksheets
            .iter()
            .map(|sheet| sheet.get_name())
            .collect(),
        workbook.get_defined_names_with_scope(),
        model.parser_tables().clone(),
    )
}

// Excel's transposed edges: what was the left border of a cell is its top border after.
pub(crate) fn swap_borders(border: &mut Border) {
    std::mem::swap(&mut border.left, &mut border.top);
    std::mem::swap(&mut border.right, &mut border.bottom);
}

// A formula written for the cell `from` that reads, from the cell `to`, the cells the
// original read with their row and column offsets swapped. The paste then shifts it from
// `to` to its place, which keeps those swapped offsets.
fn transposed_formula(
    parser: &mut Parser<'_>,
    text: &str,
    sheet_name: &str,
    from: (i32, i32),
    to: (i32, i32),
) -> String {
    let Some(body) = text.strip_prefix('=').filter(|body| !body.is_empty()) else {
        return text.to_string();
    };
    let context = |(row, column): (i32, i32)| CellReferenceRC {
        sheet: sheet_name.to_string(),
        row,
        column,
    };
    let mut node = parser.parse(body, &context(from));
    if matches!(node, Node::ParseErrorKind { .. }) {
        return text.to_string();
    }
    swap_relative_offsets(&mut node);
    format!("={}", to_english_string(&node, &context(to)))
}

// An absolute reference stays where it is; a relative one, or a half-relative one, swaps
// its row and column parts. Whole row and whole column ranges are left alone.
fn swap_relative_offsets(root: &mut Node) {
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        match node {
            Node::ReferenceKind {
                absolute_row,
                absolute_column,
                row,
                column,
                structured,
                ..
            } => {
                // Only [#This Row] is relative among table references, and transposing moves
                // what it reads, so it is pasted as a range; the others stay where they are.
                if !*absolute_row || !*absolute_column {
                    *structured = None;
                }
                swap_reference(absolute_row, absolute_column, row, column);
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
                structured,
                ..
            } => {
                if !(*absolute_row1 && *absolute_column1 && *absolute_row2 && *absolute_column2) {
                    *structured = None;
                }
                let whole_column = *absolute_row1
                    && *absolute_row2
                    && *row1 == 1
                    && *row2 == row_i32(RowIdx::LAST);
                let whole_row = *absolute_column1
                    && *absolute_column2
                    && *column1 == 1
                    && *column2 == col_i32(ColIdx::LAST);
                if !whole_column && !whole_row {
                    swap_reference(absolute_row1, absolute_column1, row1, column1);
                    swap_reference(absolute_row2, absolute_column2, row2, column2);
                }
            }
            Node::OpRangeKind { left, right }
            | Node::OpConcatenateKind { left, right }
            | Node::OpSumKind { left, right, .. }
            | Node::OpProductKind { left, right, .. }
            | Node::OpPowerKind { left, right }
            | Node::CompareKind { left, right, .. } => {
                pending.push(left);
                pending.push(right);
            }
            Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
                pending.extend(args.iter_mut());
            }
            Node::LambdaCallKind { lambda, args } => {
                pending.push(lambda);
                pending.extend(args.iter_mut());
            }
            Node::LambdaDefKind { body: child, .. }
            | Node::ImplicitIntersection { child, .. }
            | Node::SpillRangeOperator { child }
            | Node::ParenthesesKind { child }
            | Node::UnaryKind { right: child, .. } => pending.push(child),
            Node::BooleanKind(_)
            | Node::NumberKind(_)
            | Node::StringKind(_)
            | Node::WrongReferenceKind { .. }
            | Node::WrongRangeKind { .. }
            | Node::ArrayKind(_)
            | Node::DefinedNameKind(_)
            | Node::TableNameKind(_)
            | Node::NamedVariableKind { .. }
            | Node::ErrorKind(_)
            | Node::ParseErrorKind { .. }
            | Node::EmptyArgKind => {}
        }
    }
}

fn swap_reference(
    absolute_row: &mut bool,
    absolute_column: &mut bool,
    row: &mut i32,
    column: &mut i32,
) {
    if *absolute_row && *absolute_column {
        return;
    }
    std::mem::swap(absolute_row, absolute_column);
    std::mem::swap(row, column);
}

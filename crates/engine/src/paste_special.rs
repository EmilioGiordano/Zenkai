use ironcalc::base::ClipboardData;
use ironcalc::base::expressions::parser::stringify::to_english_string;
use ironcalc::base::expressions::parser::{Node, Parser, new_parser_english};
use ironcalc::base::expressions::types::CellReferenceRC;
use ironcalc::base::types::{Border, Style};
use serde_json::{Map, Value};
use zenkai_types::{CellPos, ColIdx, MAX_COLS, MAX_ROWS, Range, RowIdx, SheetId};

use crate::error::EngineError;
use crate::workbook::{Copied, Engine, Workbook, col_i32, rejected, row_i32, select};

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

struct SourceCell {
    row: i32,
    col: i32,
    fields: Map<String, Value>,
}

// The copied block in the engine's own clipboard coordinates: 1-based rows and columns.
struct Source {
    range: (i32, i32, i32, i32),
    cells: Vec<SourceCell>,
}

impl Source {
    fn read(copied: &Copied) -> Result<Source, EngineError> {
        let payload = &copied.payload;
        let range: (i32, i32, i32, i32) = payload
            .get("range")
            .ok_or_else(|| rejected("clipboard payload lacks range"))
            .and_then(|range| serde_json::from_value(range.clone()).map_err(rejected))?;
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
        Ok(Source { range, cells })
    }
}

pub(crate) fn paste_special(
    book: &mut Workbook,
    sheet: SheetId,
    at: CellPos,
    copied: &Copied,
    content: PasteContent,
    orientation: Orientation,
) -> Result<(), EngineError> {
    if content == PasteContent::All && orientation == Orientation::AsCopied {
        return book.paste(sheet, at, copied, false);
    }
    let source = Source::read(copied)?;
    let (first_row, first_col, last_row, last_col) = source.range;
    let (rows_span, cols_span) = (last_row - first_row, last_col - first_col);
    let (new_rows_span, new_cols_span) = match orientation {
        Orientation::AsCopied => (rows_span, cols_span),
        Orientation::Transposed => (cols_span, rows_span),
    };
    let end_row = i64::from(at.row.get()) + i64::from(new_rows_span);
    let end_col = i64::from(at.col.get()) + i64::from(new_cols_span);
    if end_row >= i64::from(MAX_ROWS) || end_col >= i64::from(MAX_COLS) {
        return Err(EngineError::PastSheetEdge);
    }
    let target = Range::new(
        at,
        CellPos::new(RowIdx::clamped(end_row), ColIdx::clamped(end_col)),
    );
    let (at_row, at_col) = (row_i32(at.row), col_i32(at.col));
    let new_range = (
        first_row,
        first_col,
        first_row + new_rows_span,
        first_col + new_cols_span,
    );
    let sheet_name = book
        .model
        .get_model()
        .workbook
        .worksheet(sheet.0)
        .map_err(|_| EngineError::UnknownSheet(sheet))?
        .get_name();
    let transposed = orientation == Orientation::Transposed;
    let formats_only = content == PasteContent::Formats;
    let mut parser = (transposed && !formats_only).then(|| formula_parser(book));
    let mut cells = Map::new();
    let mut styles = if formats_only {
        vec![vec![Style::default(); width_of(new_cols_span)]; width_of(new_rows_span)]
    } else {
        Vec::new()
    };
    for cell in source.cells {
        let (row_offset, col_offset) = (cell.row - first_row, cell.col - first_col);
        let (new_row_offset, new_col_offset) = if transposed {
            (col_offset, row_offset)
        } else {
            (row_offset, col_offset)
        };
        let mut fields = cell.fields;
        let mut style: Style = serde_json::from_value(
            fields
                .get("style")
                .cloned()
                .ok_or_else(|| rejected("clipboard cell lacks style"))?,
        )
        .map_err(rejected)?;
        if transposed {
            swap_borders(&mut style.border);
        }
        if content != PasteContent::All {
            let own = book
                .model
                .get_model()
                .get_style_for_cell(sheet.0, at_row + new_row_offset, at_col + new_col_offset)
                .map_err(rejected)?;
            if formats_only {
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
        if let Some(parser) = parser.as_mut() {
            let text = fields.get("text").and_then(Value::as_str).unwrap_or("");
            let moved = transposed_formula(
                parser,
                text,
                &sheet_name,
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
    let data: ClipboardData = serde_json::from_value(Value::Object(cells)).map_err(rejected)?;
    book.check_paste_rows(sheet, target)?;
    select(&mut book.model, sheet, Range::single(at))?;
    book.log_content(sheet, target);
    book.model
        .paste_from_clipboard(NO_SHEET, new_range, &data, false)
        .map_err(rejected)?;
    if content == PasteContent::All && copied.styled {
        book.model.count_copy_edit();
    }
    Ok(())
}

fn width_of(span: i32) -> usize {
    usize::try_from(span).unwrap_or(0) + 1
}

fn formula_parser(book: &Workbook) -> Parser<'static> {
    let workbook = &book.model.get_model().workbook;
    new_parser_english(
        workbook
            .worksheets
            .iter()
            .map(|sheet| sheet.get_name())
            .collect(),
        workbook.get_defined_names_with_scope(),
        workbook.tables.clone(),
    )
}

// Excel's transposed edges: what was the left border of a cell is its top border after.
fn swap_borders(border: &mut Border) {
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
                ..
            } => swap_reference(absolute_row, absolute_column, row, column),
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

#![allow(clippy::unwrap_used)]

//! # A note on shared formulas
//! Although both Excel and IronCalc uses shared formulas they are used in a slightly different way that cannot be mapped 1-1
//! In IronCalc _all_ formulas are shared and there is a list of shared formulas much like there is a list of shared strings.
//! In Excel the situation in more nuanced. A shared formula is shared amongst a rage of cells.
//! The top left cell would be the "mother" cell that would contain the shared formula:
//! ```xml
//! <c r="F4" t="str">
//!    <f t="shared" ref="F4:F8" si="42">A4+C4</f>
//!    <v>123</v>
//! </c>
//! ```
//! Cells in the range F4:F8 will then link to that formula like so:
//! ```xml
//! <c r="F6">
//!   <f t="shared" si="42"/>
//!   <v>1</v>
//! </c>
//! ```
//! Formula in F6 would then be 'A6+C6'
//! A run of cells down a column that hold the same formula is written this way, so the
//! text is stringified once for the run instead of once per cell.
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};

use ironcalc_base::{
    cf_types::ConditionalFormatting,
    data_table::DataTable,
    expressions::{
        parser::{
            static_analysis::StaticResult,
            stringify::{to_excel_array_string, to_excel_string},
            structured_reference::any_node,
            Node,
        },
        token::Error,
        types::CellReferenceRC,
        utils::number_to_column,
    },
    may_keep_stored_value, reads_a_link, reads_a_name_over_names,
    types::{
        ArrayFormulaCell, ArrayKind, CachedValue, Cell, FormulaValue, Row, SpillValue, StoredKind,
        StoredValue, Worksheet,
    },
    LAST_COLUMN,
};

use crate::export::auto_filter::get_auto_filter_xml;
use crate::export::conditional_formatting::get_conditional_formatting_xml;
use crate::export::escape::space_attribute;

use super::{
    error_codes::{excel_code, is_excel_code, written_code},
    escape::escape_xml,
    number_text::NumberText,
    shared_formulas::written_in_full,
    xml_constants::XML_DECLARATION,
};

enum ExportedFormulaValue<'a> {
    Boolean(bool),
    Number(NumberText),
    Text(&'a str),
    Error(&'static str),
    Stored(&'a StoredValue),
    // The cell has its formula alone, which is evaluated when the file is opened.
    Missing,
}

/// Whether the package written holds the value metadata part the `vm` index of a cell
/// read from it points into: only then is that index written back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueMetadata {
    Kept,
    Dropped,
}

// The type, value metadata attribute and escaped value of a kept value, as the file had them.
fn stored_parts(stored: &StoredValue, value_metadata: ValueMetadata) -> (&str, String, String) {
    let t = match stored.kind {
        StoredKind::Error => "e",
        StoredKind::SharedString => "s",
        StoredKind::Date => "d",
    };
    let vm = match (value_metadata, stored.vm) {
        (ValueMetadata::Kept, Some(vm)) => format!(" vm=\"{vm}\""),
        _ => String::new(),
    };
    (t, vm, escape_xml(&stored.text).to_string())
}

// A file can hold no infinity and no NaN; one read from a hostile file is saved as the error
// Excel gives for them.
fn exported_number<'a>(number: f64) -> ExportedFormulaValue<'a> {
    if number.is_finite() {
        ExportedFormulaValue::Number(NumberText(number))
    } else {
        ExportedFormulaValue::Error(written_code(&Error::NUM))
    }
}

fn write_plain_number<W: Write>(
    writer: &mut W,
    cell_name: &str,
    style: &str,
    number: f64,
) -> io::Result<()> {
    if number.is_finite() {
        let number = NumberText(number);
        write!(writer, "<c r=\"{cell_name}\"{style}><v>{number}</v></c>")
    } else {
        let code = written_code(&Error::NUM);
        write!(
            writer,
            "<c r=\"{cell_name}\" t=\"e\"{style}><v>{code}</v></c>"
        )
    }
}

// An error Excel has no code for goes as another one, which opening the file replaces with what
// the formula gives. For a formula whose stored value may be kept instead, no value is written:
// the other code would be shown as if Excel had computed it. What a name holds is not known here,
// so one counts as if it called a function whose value is kept. A circular error goes as 0, as
// Excel saves a circle it does not iterate: asked to calculate, it iterates from the 0 and never
// from an error or a cell without a value. `keeps_value` tells that opening the file keeps what it
// holds for the formula, which would then be the 0.
fn exported_error<'a>(
    error: &Error,
    formula: &Node,
    keeps_value: bool,
) -> ExportedFormulaValue<'a> {
    let reads_a_name = || any_node(formula, &|node| matches!(node, Node::DefinedNameKind(_)));
    if *error == Error::CIRC {
        return match keeps_value {
            true => ExportedFormulaValue::Missing,
            false => exported_number(0.0),
        };
    }
    if excel_code(error).is_none() && (may_keep_stored_value(formula) || reads_a_name()) {
        return ExportedFormulaValue::Missing;
    }
    ExportedFormulaValue::Error(written_code(error))
}

#[derive(Clone, Copy)]
enum LinkRead {
    Never,
    // Through a name that reads other names, whose text is not known here.
    MaybeByName,
    Always,
}

fn link_read_of(formula: &Node) -> LinkRead {
    if reads_a_link(formula) {
        LinkRead::Always
    } else if reads_a_name_over_names(formula) {
        LinkRead::MaybeByName
    } else {
        LinkRead::Never
    }
}

// The formulas of a sheet, each walked for links once and not in every cell that holds it.
struct SheetFormulas<'a> {
    parsed: &'a [(Node, StaticResult)],
    keep_value: &'a HashSet<i32>,
    link_reads: HashMap<i32, LinkRead>,
}

impl<'a> SheetFormulas<'a> {
    fn new(parsed: &'a [(Node, StaticResult)], keep_value: &'a HashSet<i32>) -> Self {
        SheetFormulas {
            parsed,
            keep_value,
            link_reads: HashMap::new(),
        }
    }

    fn link_read(&mut self, index: i32, formula: &Node) -> LinkRead {
        *self
            .link_reads
            .entry(index)
            .or_insert_with(|| link_read_of(formula))
    }
}

// Without the other workbook a link evaluates to `#REF!` or `#NAME?`, and what reads it to a value
// that is not its own. Saved, the next open would keep that value as if it were the link's. Under
// a name over other names only those two errors tell that there may be a link.
fn may_be_of_an_unread_link(value: &FormulaValue, link_read: LinkRead) -> bool {
    match link_read {
        LinkRead::Never => false,
        LinkRead::MaybeByName => matches!(
            value,
            FormulaValue::Error(error) if matches!(error.ei, Error::REF | Error::NAME)
        ),
        LinkRead::Always => true,
    }
}

fn exported_formula_value<'a>(
    value: &'a FormulaValue,
    formula: &Node,
    link_read: impl FnOnce() -> LinkRead,
    keeps_value: bool,
) -> io::Result<ExportedFormulaValue<'a>> {
    match value {
        FormulaValue::Unevaluated => Err(io::Error::other(
            "Model needs to be evaluated before saving!",
        )),
        FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => match &**cached {
            CachedValue::Boolean(v) => Ok(ExportedFormulaValue::Boolean(*v)),
            CachedValue::Number(v) => Ok(exported_number(*v)),
            CachedValue::Text(v) => Ok(ExportedFormulaValue::Text(v)),
            // A value the file wrote that has no name in the model goes back as written, unless
            // Excel refuses it.
            CachedValue::Error(error) => Ok(match &error.stored {
                Some(stored) if stored.kind != StoredKind::Error || is_excel_code(&stored.text) => {
                    ExportedFormulaValue::Stored(stored)
                }
                Some(_) => ExportedFormulaValue::Missing,
                None => exported_error(&error.ei, formula, keeps_value),
            }),
        },
        value if may_be_of_an_unread_link(value, link_read()) => Ok(ExportedFormulaValue::Missing),
        FormulaValue::Boolean(v) => Ok(ExportedFormulaValue::Boolean(*v)),
        FormulaValue::Number(v) => Ok(exported_number(*v)),
        FormulaValue::Text(v) => Ok(ExportedFormulaValue::Text(v)),
        FormulaValue::Error(error) => Ok(exported_error(&error.ei, formula, keeps_value)),
    }
}

fn get_range_str(row: i32, column: i32, width: i32, height: i32) -> Option<String> {
    let column1 = number_to_column(column)?;
    let column2 = number_to_column(column + width - 1)?;
    let row2 = row + height - 1;
    Some(format!("{}{}:{}{}", column1, row, column2, row2))
}

fn data_table_xml(
    table: &DataTable,
    row: i32,
    column: i32,
    size: (i32, i32),
    formula: &Node,
) -> io::Result<String> {
    let attributes = table
        .attributes_at(row, column, size, formula)
        .ok_or_else(|| io::Error::other("a data table does not read its input cells"))?;
    let mut xml = "<f".to_string();
    for (name, value) in attributes {
        xml.push_str(&format!(" {name}=\"{value}\""));
    }
    xml.push_str("/>");
    Ok(xml)
}

fn get_cell_style_attribute(s: i32) -> String {
    if s == 0 {
        "".to_string()
    } else {
        format!(" s=\"{s}\"")
    }
}

fn get_formula_attribute(
    sheet_name: String,
    row: i32,
    column: i32,
    parsed_formula: &Node,
    to_excel: fn(&Node, &CellReferenceRC) -> String,
) -> String {
    let cell_ref = CellReferenceRC {
        sheet: sheet_name,
        row,
        column,
    };
    let formula = &to_excel(parsed_formula, &cell_ref);
    escape_xml(formula).to_string()
}

/// How a formula cell refers to an Excel shared formula.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedFormula {
    /// The formula is written whole.
    No,
    /// The cell holds the text of shared formula `si`, which covers the range from the
    /// cell down to `last_row` and right to `last_column`.
    Anchor {
        si: i32,
        last_row: i32,
        last_column: i32,
    },
    /// The cell takes shared formula `si`, shifted to its position.
    Follower { si: i32 },
}

// Cells down a column that hold the same formula have it shifted by their row, which
// is what a shared formula stands for. The first cell of a run of two or more writes the
// text and the range, the rest only point at it.
// The formulas flagged in `in_full`, indexed by formula, are written in full in each cell.
fn shared_formula_of(
    worksheet: &Worksheet,
    in_full: &[bool],
    row: i32,
    column: i32,
    cell: &Cell,
    runs: &mut HashMap<i32, i32>,
    next_si: &mut i32,
) -> SharedFormula {
    let Cell::CellFormula { f, .. } = cell else {
        return SharedFormula::No;
    };
    if in_full.get(*f as usize) == Some(&true) {
        return SharedFormula::No;
    }
    let formulas = &worksheet.shared_formulas;
    let same_formula = |row: i32| {
        matches!(
            worksheet.sheet_data.get(row, column),
            Some(Cell::CellFormula { f: other, .. })
                if other == f || formulas.get(*other as usize) == formulas.get(*f as usize)
        )
    };
    if row > 1 && same_formula(row - 1) {
        if let Some(si) = runs.get(&column) {
            return SharedFormula::Follower { si: *si };
        }
    }
    let mut last_row = row;
    while last_row < i32::MAX && same_formula(last_row + 1) {
        last_row += 1;
    }
    if last_row == row {
        return SharedFormula::No;
    }
    let si = *next_si;
    *next_si += 1;
    runs.insert(column, si);
    SharedFormula::Anchor {
        si,
        last_row,
        last_column: column,
    }
}

/// Writes the worksheet part row by row, so a large sheet is never held whole in memory
/// as text. `keep_value` comes from [`Model::formulas_that_keep_file_values`] and only counts for
/// the formulas that show a circular error, so a sheet without any can go with none. `rules` are
/// those of the sheet, from [`get_rules_for_excel`](super::get_rules_for_excel).
///
/// [`Model::formulas_that_keep_file_values`]: ironcalc_base::Model::formulas_that_keep_file_values
pub fn write_worksheet_xml<W: Write>(
    writer: &mut W,
    worksheet: &Worksheet,
    parsed_formulas: &[(Node, StaticResult)],
    keep_value: &HashSet<i32>,
    rules: &[ConditionalFormatting],
    dimension: &str,
    is_sheet_selected: bool,
    value_metadata: ValueMetadata,
) -> io::Result<()> {
    let mut cols_str: Vec<String> = vec![];
    let mut merged_cells_str: Vec<String> = vec![];

    for col in &worksheet.cols {
        // <col min="4" max="4" width="12" customWidth="1"/>
        // Inserting columns moves ranges past the last column and keeps them, so undo can
        // bring them back; only their part inside the sheet is written.
        let min = col.min.max(1);
        let max = col.max.min(LAST_COLUMN);
        if min > max {
            continue;
        }
        let width = NumberText(col.width);
        let custom_width = i32::from(col.custom_width);
        let column_style = match col.style {
            Some(s) => format!(" style=\"{s}\""),
            None => "".to_string(),
        };
        let hidden = if col.hidden { " hidden=\"1\"" } else { "" };
        cols_str.push(format!(
            "<col min=\"{min}\" max=\"{max}\" width=\"{width}\" customWidth=\"{custom_width}\"{column_style}{hidden}/>"
        ));
    }

    // this is a bit of an overkill. A dictionary of the row styles by row_index
    let mut row_style_dict = HashMap::new();
    for row in &worksheet.rows {
        // {
        //     "height": 13,
        //     "r": 7,
        //     "custom_format": false,
        //     "custom_height": true,
        //     "s": 0
        //     "hidden": false,
        //   },
        row_style_dict.insert(row.r, row.clone());
    }

    for merge_cell_ref in &worksheet.merge_cells {
        merged_cells_str.push(format!("<mergeCell ref=\"{merge_cell_ref}\"/>"))
    }
    let merged_cells_count = merged_cells_str.len();

    let cols = cols_str.join("");
    let cols = if cols.is_empty() {
        "".to_string()
    } else {
        format!("<cols>{cols}</cols>")
    };

    let tab_selected = if is_sheet_selected {
        " tabSelected=\"1\""
    } else {
        ""
    };

    let show_grid_lines = if !worksheet.show_grid_lines {
        " showGridLines=\"0\""
    } else {
        ""
    };

    let show_row_col_headers = if !worksheet.show_row_col_headers {
        " showRowColHeaders=\"0\""
    } else {
        ""
    };

    let mut active_cell = "A1".to_string();
    let mut sqref = "A1".to_string();

    let views = &worksheet.views;
    if let Some(view) = views.get(&0) {
        let range = view.range;
        let row = view.row;
        let column = view.column;
        let column_name = number_to_column(column).unwrap_or("A".to_string());
        active_cell = format!("{column_name}{row}");

        let column_start = number_to_column(range[1]).unwrap_or("A".to_string());
        let column_end = number_to_column(range[3]).unwrap_or("A".to_string());
        if range[0] == range[2] && range[1] == range[3] {
            sqref = format!("{column_start}{}", range[0]);
        } else {
            sqref = format!("{}{}:{}{}", column_start, range[0], column_end, range[2]);
        }
    }

    let merge_cells_section = if merged_cells_count > 0 {
        format!(
            "<mergeCells count=\"{}\">{}</mergeCells>",
            merged_cells_count,
            merged_cells_str.join("")
        )
    } else {
        "".to_string()
    };

    let frozen_rows = worksheet.frozen_rows;
    let frozen_columns = worksheet.frozen_columns;

    let pane = if frozen_rows > 0 && frozen_columns > 0 {
        // There are both frozen rows and columns. There are four panes.
        // The first column is the first column after the last frozen column.
        let first_column = number_to_column(frozen_columns + 1).unwrap_or("A".to_string());
        // This is the top left cell of the bottom right pane.
        let top_left_cell = format!("{}{}", first_column, frozen_rows + 1);
        // The meaning of the next two is irrelevant for IronCalc.
        let top_right_active_cell = format!("{first_column}1");
        let bottom_left_active_cell = format!("A{}", frozen_rows + 1);
        // The bottom right active cell is the "true" selected cell and it does not need to reside on this pane.
        format!(
            "<pane xSplit=\"{frozen_columns}\" ySplit=\"{frozen_rows}\" topLeftCell=\"{top_left_cell}\" activePane=\"bottomRight\" state=\"frozen\"/>\
             <selection pane=\"topRight\" activeCell=\"{top_right_active_cell}\" sqref=\"{top_right_active_cell}\"/>\
             <selection pane=\"bottomLeft\" activeCell=\"{bottom_left_active_cell}\" sqref=\"{bottom_left_active_cell}\"/>\
             <selection pane=\"bottomRight\" activeCell=\"{active_cell}\" sqref=\"{sqref}\"/>",
        )
    } else if frozen_rows > 0 {
        // Only frozen rows
        let top_left_cell = format!("A{}", frozen_rows + 1);
        format!(
            "<pane ySplit=\"{frozen_rows}\" topLeftCell=\"{top_left_cell}\" activePane=\"bottomLeft\" state=\"frozen\"/>\
            <selection pane=\"bottomLeft\" activeCell=\"{active_cell}\" sqref=\"{sqref}\"/>",
        )
    } else if frozen_columns > 0 {
        let top_left_cell = format!(
            "{}1",
            number_to_column(frozen_columns + 1).unwrap_or("A".to_string())
        );
        format!(
            "<pane xSplit=\"{frozen_columns}\" topLeftCell=\"{top_left_cell}\" activePane=\"topRight\" state=\"frozen\"/>\
             <selection pane=\"topRight\" activeCell=\"{active_cell}\" sqref=\"{sqref}\"/>"
        )
    } else {
        // No frozen rows or columns
        format!(r#"<selection activeCell="{active_cell}" sqref="{sqref}"/>"#)
    };

    let (cf_sections, cf_ext_lst) = get_conditional_formatting_xml(rules);
    let auto_filter = get_auto_filter_xml(worksheet.auto_filter.as_ref());

    write!(
        writer,
        "{XML_DECLARATION}\
<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
  <dimension ref=\"{dimension}\"/>\
  <sheetViews>\
    <sheetView workbookViewId=\"0\"{show_grid_lines}{show_row_col_headers}{tab_selected}>\
        {pane}\
    </sheetView>\
  </sheetViews>\
  {cols}\
  <sheetData>"
    )?;

    let sheet_name = worksheet.get_name();
    let in_full: Vec<bool> = parsed_formulas
        .iter()
        .map(|(node, _)| written_in_full(node))
        .collect();
    let mut formulas = SheetFormulas::new(parsed_formulas, keep_value);
    let mut shared_runs = HashMap::new();
    let mut next_si = 0;
    for row_index in &worksheet.sheet_data.rows_sorted() {
        write_row(
            writer,
            worksheet,
            &mut formulas,
            &sheet_name,
            *row_index,
            row_style_dict.get(row_index),
            value_metadata,
            |column_index, cell| {
                shared_formula_of(
                    worksheet,
                    &in_full,
                    *row_index,
                    column_index,
                    cell,
                    &mut shared_runs,
                    &mut next_si,
                )
            },
        )?;
    }

    write!(
        writer,
        "</sheetData>\
  {auto_filter}\
  {merge_cells_section}\
  {cf_sections}\
  {cf_ext_lst}\
</worksheet>"
    )
}

fn row_style_attributes(row_style: Option<&Row>) -> String {
    match row_style {
        Some(row_style) => {
            let hidden_str = if row_style.hidden {
                r#" hidden="1""#
            } else {
                ""
            };
            let height_str = if row_style.has_height {
                format!(r#" ht="{}""#, NumberText(row_style.height))
            } else {
                String::new()
            };
            format!(
                r#" s="{}"{} customHeight="{}" customFormat="{}"{}"#,
                row_style.s,
                height_str,
                i32::from(row_style.custom_height),
                i32::from(row_style.custom_format),
                hidden_str,
            )
        }
        None => "".to_string(),
    }
}

fn write_row<W: Write>(
    writer: &mut W,
    worksheet: &Worksheet,
    formulas: &mut SheetFormulas,
    sheet_name: &str,
    row_index: i32,
    row_style: Option<&Row>,
    value_metadata: ValueMetadata,
    mut shared_of: impl FnMut(i32, &Cell) -> SharedFormula,
) -> io::Result<()> {
    let row_style_str = row_style_attributes(row_style);
    write!(writer, "<row r=\"{row_index}\"{row_style_str}>")?;
    for (column_index, cell) in worksheet.sheet_data.row_cells_sorted(row_index) {
        let shared = shared_of(column_index, cell);
        write_cell(
            writer,
            sheet_name,
            row_index,
            column_index,
            cell,
            formulas,
            shared,
            value_metadata,
        )?;
    }
    write!(writer, "</row>")
}

/// The rows of `worksheet` that carry a height or a style, by row number.
pub fn row_styles(worksheet: &Worksheet) -> HashMap<i32, &Row> {
    worksheet.rows.iter().map(|row| (row.r, row)).collect()
}

/// Writes the `<row>` elements of `rows`, in the order given, and nothing else of the
/// part, so the rows can be placed among rows written earlier. A listed row without
/// cells is written empty, with its height and style from `row_styles`, which the caller
/// builds once for all its calls. `shared(row, column)` says how
/// each formula cell refers to a shared formula; answering [`SharedFormula::No`] never
/// starts a shared formula whose `si` could clash with the rows around them. `keep_value` is as
/// for [`write_worksheet_xml`].
pub fn write_rows_xml<W: Write>(
    writer: &mut W,
    worksheet: &Worksheet,
    parsed_formulas: &[(Node, StaticResult)],
    keep_value: &HashSet<i32>,
    row_styles: &HashMap<i32, &Row>,
    rows: &[i32],
    shared: impl Fn(i32, i32) -> SharedFormula,
    value_metadata: ValueMetadata,
) -> io::Result<()> {
    let sheet_name = worksheet.get_name();
    let mut formulas = SheetFormulas::new(parsed_formulas, keep_value);
    for &row_index in rows {
        write_row(
            writer,
            worksheet,
            &mut formulas,
            &sheet_name,
            row_index,
            row_styles.get(&row_index).copied(),
            value_metadata,
            |column_index, _| shared(row_index, column_index),
        )?;
    }
    Ok(())
}

fn write_cell<W: Write>(
    writer: &mut W,
    sheet_name: &str,
    row_index: i32,
    column_index: i32,
    cell: &Cell,
    formulas: &mut SheetFormulas,
    shared: SharedFormula,
    value_metadata: ValueMetadata,
) -> io::Result<()> {
    let parsed_formulas = formulas.parsed;
    let column_name = number_to_column(column_index).unwrap();
    let cell_name = format!("{column_name}{row_index}");
    let node_of = |f: &i32| {
        usize::try_from(*f)
            .ok()
            .and_then(|f| parsed_formulas.get(f))
            .map(|(node, _)| node)
            .ok_or_else(|| io::Error::other("a cell points at a missing formula"))
    };
    let formula_of = |f: &i32| {
        get_formula_attribute(
            sheet_name.to_string(),
            row_index,
            column_index,
            &parsed_formulas[*f as usize].0,
            to_excel_string,
        )
    };
    let formula_xml = |f: &i32| -> io::Result<String> {
        Ok(match shared {
            SharedFormula::No => format!("<f>{}</f>", formula_of(f)),
            SharedFormula::Anchor {
                si,
                last_row,
                last_column,
            } => {
                let last_column_name = number_to_column(last_column).ok_or_else(|| {
                    io::Error::other(format!("column {last_column} is outside the sheet"))
                })?;
                format!(
                    "<f t=\"shared\" ref=\"{cell_name}:{last_column_name}{last_row}\" si=\"{si}\">{}</f>",
                    formula_of(f)
                )
            }
            SharedFormula::Follower { si } => format!("<f t=\"shared\" si=\"{si}\"/>"),
        })
    };
    // The `<f>` of an array formula, or None for one this writer skips.
    let array_formula_xml = |node: &Node, r: &(i32, i32)| {
        let formula = get_formula_attribute(
            sheet_name.to_string(),
            row_index,
            column_index,
            node,
            to_excel_array_string,
        );
        let range = get_range_str(row_index, column_index, r.0, r.1)?;
        Some(format!(r#"<f t="array" ref="{range}">{formula}</f>"#))
    };
    match cell {
        Cell::EmptyCell { s } => {
            // they only hold the style
            let style = get_cell_style_attribute(*s);
            write!(writer, "<c r=\"{cell_name}\"{style}/>")
        }
        Cell::BooleanCell { v, s } => {
            // <c r="A8" t="b" s="1">
            //     <v>1</v>
            // </c>
            let b = i32::from(*v);
            let style = get_cell_style_attribute(*s);
            write!(writer, "<c r=\"{cell_name}\" t=\"b\"{style}><v>{b}</v></c>")
        }
        Cell::NumberCell { v, s } => {
            // Normally the type number is left out. Example:
            // <c r="C6" s="1">
            //     <v>3</v>
            // </c>
            let style = get_cell_style_attribute(*s);
            write_plain_number(writer, &cell_name, &style, *v)
        }
        Cell::ErrorCell { ei, s } => {
            let style = get_cell_style_attribute(*s);
            write!(
                writer,
                "<c r=\"{cell_name}\" t=\"e\"{style}><v>{}</v></c>",
                written_code(ei)
            )
        }
        Cell::SharedString { si, s } => {
            // Example:
            // <c r="A1" s="1" t="s">
            //    <v>5</v>
            // </c>
            // Cell on A1 contains a string (t="s") of style="1". The string is the 6th in the list of shared strings
            let style = get_cell_style_attribute(*s);
            write!(
                writer,
                "<c r=\"{cell_name}\" t=\"s\"{style}><v>{si}</v></c>"
            )
        }
        Cell::CellFormula { f, v, s } => {
            let node = node_of(f)?;
            let keeps_value = formulas.keep_value.contains(f);
            let link_read = || formulas.link_read(*f, node);
            let value = exported_formula_value(v, node, link_read, keeps_value)?;
            let formula = formula_xml(f)?;
            let style = get_cell_style_attribute(*s);
            match value {
                ExportedFormulaValue::Boolean(v) => {
                    let b = i32::from(v);
                    write!(
                        writer,
                        "<c r=\"{cell_name}\" t=\"b\"{style}>{formula}<v>{b}</v></c>"
                    )
                }
                ExportedFormulaValue::Number(v) => {
                    write!(
                        writer,
                        "<c r=\"{cell_name}\"{style}>{formula}<v>{v}</v></c>"
                    )
                }
                ExportedFormulaValue::Text(v) => {
                    let space = space_attribute(v);
                    let escaped_v = escape_xml(v);
                    write!(
                        writer,
                        "<c r=\"{cell_name}\" t=\"str\"{style}>{formula}<v{space}>{escaped_v}</v></c>"
                    )
                }
                ExportedFormulaValue::Error(code) => {
                    write!(
                        writer,
                        "<c r=\"{cell_name}\" t=\"e\"{style}>{formula}<v>{code}</v></c>"
                    )
                }
                ExportedFormulaValue::Stored(stored) => {
                    let (t, vm, v) = stored_parts(stored, value_metadata);
                    write!(
                        writer,
                        "<c r=\"{cell_name}\" t=\"{t}\"{style}{vm}>{formula}<v>{v}</v></c>"
                    )
                }
                ExportedFormulaValue::Missing => {
                    write!(writer, "<c r=\"{cell_name}\"{style}>{formula}</c>")
                }
            }
        }
        Cell::SpillCell(spill) => {
            let style = get_cell_style_attribute(spill.s);
            match &spill.v {
                SpillValue::Boolean(v) => {
                    let b = i32::from(*v);
                    write!(writer, "<c r=\"{cell_name}\" t=\"b\"{style}><v>{b}</v></c>")
                }
                SpillValue::Number(v) => write_plain_number(writer, &cell_name, &style, *v),
                SpillValue::Error(Error::CIRC) => {
                    write_plain_number(writer, &cell_name, &style, 0.0)
                }
                SpillValue::Error(ei) => write!(
                    writer,
                    "<c r=\"{cell_name}\" t=\"e\"{style}><v>{}</v></c>",
                    written_code(ei)
                ),
                SpillValue::Text(v) => {
                    // inline string
                    // <c r="C6" t="str" s="5">
                    //   <v>Hello world!</v>
                    // </c>
                    let space = space_attribute(v);
                    let escaped_v = escape_xml(v);
                    write!(
                        writer,
                        "<c r=\"{cell_name}\" t=\"str\"{style}><v{space}>{escaped_v}</v></c>"
                    )
                }
            }
        }
        Cell::ArrayFormula(array) => {
            let ArrayFormulaCell { f, s, r, kind, v } = &**array;
            let node = node_of(f)?;
            let keeps_value = formulas.keep_value.contains(f);
            let link_read = || formulas.link_read(*f, node);
            let value = exported_formula_value(v, node, link_read, keeps_value)?;
            let (formula, cm) = match kind {
                ArrayKind::Cse => (array_formula_xml(node, r), ""),
                ArrayKind::Dynamic => (array_formula_xml(node, r), r#" cm="1""#),
                ArrayKind::DataTable(table) => {
                    let formula = data_table_xml(table, row_index, column_index, *r, node)?;
                    (Some(formula), "")
                }
            };
            let Some(formula) = formula else {
                return Ok(());
            };
            let style = get_cell_style_attribute(*s);
            match value {
                ExportedFormulaValue::Boolean(v) => {
                    let b = i32::from(v);
                    write!(
                        writer,
                        r#"<c r="{cell_name}"{style} t="b"{cm}>{formula}<v>{b}</v></c>"#
                    )
                }
                ExportedFormulaValue::Number(v) => {
                    write!(
                        writer,
                        r#"<c r="{cell_name}"{style}{cm}>{formula}<v>{v}</v></c>"#
                    )
                }
                ExportedFormulaValue::Text(v) => {
                    let space = space_attribute(v);
                    let escaped_v = escape_xml(v);
                    write!(
                        writer,
                        r#"<c r="{cell_name}"{style} t="str"{cm}>{formula}<v{space}>{escaped_v}</v></c>"#
                    )
                }
                ExportedFormulaValue::Error(code) => {
                    write!(
                        writer,
                        r#"<c r="{cell_name}"{style} t="e"{cm}>{formula}<v>{code}</v></c>"#
                    )
                }
                ExportedFormulaValue::Stored(stored) => {
                    let (t, vm, v) = stored_parts(stored, value_metadata);
                    write!(
                        writer,
                        r#"<c r="{cell_name}"{style} t="{t}"{cm}{vm}>{formula}<v>{v}</v></c>"#
                    )
                }
                ExportedFormulaValue::Missing => {
                    write!(writer, r#"<c r="{cell_name}"{style}{cm}>{formula}</c>"#)
                }
            }
        }
    }
}

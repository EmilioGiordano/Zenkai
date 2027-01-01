#![allow(clippy::unwrap_used)]

use ironcalc_base::expressions::parser::{
    new_parser_english, static_analysis::add_implicit_intersection,
};
use std::{
    collections::{hash_map::RandomState, HashMap, HashSet},
    hash::BuildHasher,
    io::Read,
    num::ParseIntError,
};

use ironcalc_base::{
    cell_store::CellStore,
    data_table::DataTable,
    expressions::{
        parser::{stringify::to_rc_format, DefinedNameS, Node as FormulaNode},
        shifted_text::SharedTexts,
        token::Error,
        types::CellReferenceRC,
        utils::{column_to_number, decode_formula_escapes, is_valid_row, parse_reference_a1},
    },
    has_parse_error,
    open_budget::{ArrayCells, ARRAY_CAP_REFUSAL_PREFIX, MAX_ARRAY_CELLS_PER_SHEET},
    types::{
        ArrayKind, CalculationSettings, Cell, Col, Color, Comment, CompatibilityVersion,
        DateSystem, DefinedName, FormulaValue, Row, SheetState, SpillValue, StoredKind, Table,
        Theme, Worksheet, WorksheetView,
    },
    LAST_COLUMN, MAX_ROW_HEIGHT,
};
use roxmltree::Node;
use thiserror::Error;

use crate::error::XlsxError;

use super::conditional_formatting::{LoadedRules, RuleRoom};
use super::{
    auto_filter::load_auto_filter,
    conditional_formatting::load_conditional_formatting,
    data_tables::{has_whole_data_table, keeps_data_table_value},
    part_names::{is_external, relationship_part_name, relationships_part, PartEntries},
    rich_errors::{stored_error, ErrorOf, RichErrors},
    rule_formats::RuleFormats,
    shared_strings::{decode_xlsx_escapes, is_phonetic_run_text, InlineText, SharedStrings},
    tables::load_table,
    util::{get_attribute, get_bool, get_bool_false, get_color, get_number},
};

// Duplicated from the streaming reader's crates/xlsx-reader/src/limits.rs; the two copies must
// change together.
const MAX_FORMULA_AREA: u64 = 1_000_000;

pub(crate) struct Sheet {
    pub(crate) name: String,
    pub(crate) sheet_id: u32,
    pub(crate) id: String,
    pub(crate) state: SheetState,
}

pub(crate) struct WorkbookXML {
    pub(crate) worksheets: Vec<Sheet>,
    /// The place among `worksheets` of the sheet the first window has in front, when there is one.
    pub(crate) active_tab: Option<usize>,
    pub(crate) defined_names: Vec<DefinedName>,
    pub(crate) date_system: DateSystem,
    pub(crate) calculation: CalculationSettings,
    pub(crate) compatibility_version: CompatibilityVersion,
}

pub(crate) struct Relationship {
    pub(crate) target: String,
    pub(crate) target_mode: Option<String>,
    pub(crate) rel_type: String,
}

impl Relationship {
    /// The part this relationship of `xl/workbook.xml` points at.
    pub(crate) fn part_name(&self) -> Option<String> {
        relationship_part_name("xl/workbook.xml", &self.target, self.target_mode.as_deref())
    }

    pub(crate) fn required_part_name(&self) -> Result<String, XlsxError> {
        self.part_name()
            .ok_or_else(|| unresolved_target(&self.target))
    }

    /// The archive entry holding the part this relationship points at.
    pub(crate) fn entry_name<R: Read + std::io::Seek>(
        &self,
        archive: &mut zip::read::ZipArchive<R>,
        entries: &mut PartEntries,
    ) -> Result<String, XlsxError> {
        entries
            .entry_name(archive, &self.required_part_name()?)
            .map_err(XlsxError::from)
    }
}

fn unresolved_target(target: &str) -> XlsxError {
    // A hostile target can be megabytes long; the start is enough to find it.
    let start: String = target.chars().take(100).collect();
    XlsxError::Workbook(format!(
        "The relationship target {start} does not name a part of the package"
    ))
}

impl WorkbookXML {
    fn get_defined_names_with_scope(&self) -> Vec<DefinedNameS> {
        let sheet_id_index: Vec<u32> = self.worksheets.iter().map(|s| s.sheet_id).collect();

        let defined_names = self
            .defined_names
            .iter()
            .map(|dn| {
                let index = dn
                    .sheet_id
                    .and_then(|sheet_id| {
                        // returns an Option<usize>
                        sheet_id_index.iter().position(|&x| x == sheet_id)
                    })
                    // convert Option<usize> to Option<u32>
                    .map(|pos| pos as u32);
                (dn.name.clone(), index, dn.formula.clone())
            })
            .collect::<Vec<_>>();
        defined_names
    }
}

fn parse_cell_reference(cell: &str) -> Result<(i32, i32), String> {
    if let Some(r) = parse_reference_a1(cell) {
        Ok((r.row, r.column))
    } else {
        Err(format!("Invalid cell reference: '{cell}'"))
    }
}

fn parse_range(range: &str) -> Result<(i32, i32, i32, i32), String> {
    let parts: Vec<&str> = range.split(':').collect();
    if parts.len() == 1 {
        if let Some(r) = parse_reference_a1(parts[0]) {
            Ok((r.row, r.column, r.row, r.column))
        } else {
            Err(format!("Invalid range: '{range}'"))
        }
    } else if parts.len() == 2 {
        match (parse_reference_a1(parts[0]), parse_reference_a1(parts[1])) {
            (Some(left), Some(right)) => Ok((left.row, left.column, right.row, right.column)),
            _ => Err(format!("Invalid range: '{range}'")),
        }
    } else {
        Err(format!("Invalid range: '{range}'"))
    }
}

#[cfg(test)]
mod test {
    use crate::import::worksheets::parse_range;

    #[test]
    fn test_parse_range() {
        assert!(parse_range("3Aw").is_err());
        assert_eq!(parse_range("A1"), Ok((1, 1, 1, 1)));
        assert_eq!(parse_range("B5:C6"), Ok((5, 2, 6, 3)));
        assert!(parse_range("A1:A2:A3").is_err());
        assert!(parse_range("A1:34").is_err());
        assert!(parse_range("A").is_err());
        assert!(parse_range("12").is_err());
    }
}

fn load_dimension(ws: Node) -> String {
    // <dimension ref="A1:O18"/>
    let application_nodes = ws
        .children()
        .filter(|n| n.has_tag_name("dimension"))
        .collect::<Vec<Node>>();
    if application_nodes.len() == 1 {
        application_nodes[0]
            .attribute("ref")
            .unwrap_or("A1")
            .to_string()
    } else {
        "A1".to_string()
    }
}

// A style index past cell_xfs reads as the default style instead of running off the list.
fn known_style(attribute: &str, style_count: usize) -> i32 {
    match attribute.parse::<i32>() {
        Ok(style) if (0..style_count as i32).contains(&style) => style,
        _ => 0,
    }
}

// A save that copies the sheet keeps such an index, which the next format added would answer to.
fn has_column_of_unknown_style(ws: Node, style_count: usize) -> bool {
    ws.children()
        .filter(|n| n.has_tag_name("cols"))
        .flat_map(|cols| cols.children())
        .filter_map(|col| col.attribute("style"))
        .any(|style| {
            !style
                .parse::<usize>()
                .is_ok_and(|style| style < style_count)
        })
}

fn load_columns(ws: Node, style_count: usize) -> Result<Vec<Col>, XlsxError> {
    // cols
    // <cols>
    //     <col min="5" max="5" width="38.26953125" customWidth="1"/>
    //     <col min="6" max="6" width="9.1796875" style="1"/>
    //     <col min="8" max="8" width="4" customWidth="1"/>
    // </cols>
    let mut cols = Vec::new();
    let columns = ws
        .children()
        .filter(|n| n.has_tag_name("cols"))
        .collect::<Vec<Node>>();
    if columns.len() == 1 {
        // Excel writes at most one <col> per column, so more cannot come from a real file.
        let elements: Vec<Node> = columns[0].children().filter(Node::is_element).collect();
        if elements.len() > LAST_COLUMN as usize {
            return Err(XlsxError::Workbook(format!(
                "the sheet has more than {LAST_COLUMN} <col> elements"
            )));
        }
        for col in elements {
            let min = get_attribute(&col, "min")?;
            let min = min.parse::<i32>()?;
            let max = get_attribute(&col, "max")?;
            let max = max.parse::<i32>()?;
            let width = get_attribute(&col, "width")?;
            let width = width.parse::<f64>()?;
            let custom_width = get_bool_false(col, "customWidth");
            let hidden = get_bool_false(col, "hidden");
            let style = col.attribute("style").map(|s| known_style(s, style_count));
            // A range is cut to the sheet and dropped when no column of it is left, so a
            // damaged file cannot give a range with min > max or outside the sheet.
            let (min, max) = (min.max(1), max.min(LAST_COLUMN));
            if min > max {
                continue;
            }
            cols.push(Col {
                min,
                max,
                width,
                custom_width,
                style,
                hidden,
            })
        }
    }
    Ok(cols)
}

fn load_merge_cells(ws: Node) -> Result<Vec<String>, XlsxError> {
    // 18.3.1.55 Merge Cells
    // <mergeCells count="1">
    //    <mergeCell ref="K7:L10"/>
    // </mergeCells>
    let mut merge_cells = Vec::new();
    let merge_cells_nodes = ws
        .children()
        .filter(|n| n.has_tag_name("mergeCells"))
        .collect::<Vec<Node>>();
    if merge_cells_nodes.len() == 1 {
        for merge_cell in merge_cells_nodes[0].children() {
            let reference = get_attribute(&merge_cell, "ref")?.to_string();
            merge_cells.push(reference);
        }
    }
    Ok(merge_cells)
}

fn load_sheet_color(ws: Node, theme: &Theme) -> Result<Color, XlsxError> {
    // <sheetPr>
    //     <tabColor theme="5" tint="-0.249977111117893"/>
    // </sheetPr>
    let mut color = Color::None;
    let sheet_pr = ws
        .children()
        .filter(|n| n.has_tag_name("sheetPr"))
        .collect::<Vec<Node>>();
    if sheet_pr.len() == 1 {
        let tabs = sheet_pr[0]
            .children()
            .filter(|n| n.has_tag_name("tabColor"))
            .collect::<Vec<Node>>();
        if tabs.len() == 1 {
            color = get_color(tabs[0], theme)?;
        }
    }
    Ok(color)
}

fn load_comments<R: Read + std::io::Seek>(
    archive: &mut zip::read::ZipArchive<R>,
    path: &str,
) -> Result<Vec<Comment>, XlsxError> {
    let mut comments = Vec::new();
    let mut file = archive.by_name(path)?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let doc = roxmltree::Document::parse(&text)?;
    let ws = doc
        .root()
        .first_child()
        .ok_or_else(|| XlsxError::Xml("Corrupt XML structure".to_string()))?;
    let comment_list = ws
        .children()
        .filter(|n| n.has_tag_name("commentList"))
        .collect::<Vec<Node>>();
    if comment_list.len() == 1 {
        for comment in comment_list[0]
            .children()
            .filter(|n| n.has_tag_name("comment"))
        {
            let text = comment
                .descendants()
                .filter(|n| n.has_tag_name("t"))
                .filter_map(|n| n.text())
                .map(decode_xlsx_escapes)
                .collect::<String>();
            let cell_ref = get_attribute(&comment, "ref")?.to_string();
            // TODO: Read author_name from the list of authors
            let author_name = "".to_string();
            comments.push(Comment {
                text,
                author_name,
                author_id: None,
                cell_ref,
            });
        }
    }

    Ok(comments)
}

#[derive(Error, Debug, PartialEq)]
enum ParseReferenceError {
    #[error("RowError: {0}")]
    RowError(ParseIntError),
    #[error("ColumnError: {0}")]
    ColumnError(String),
}

// This parses Sheet1!AS23 into sheet, column and row
// FIXME: This is buggy. Does not check that is a valid sheet name
// There is a similar named function in ironcalc_base. We probably should fix both at the same time.
// NB: Maybe use regexes for this?
fn parse_reference(s: &str) -> Result<CellReferenceRC, ParseReferenceError> {
    // A sheet name can hold a '!', a cell cannot.
    let (sheet_name, cell) = s.rsplit_once('!').unwrap_or((s, ""));
    let row_start = cell
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(cell.len());
    let (column, row) = cell.split_at(row_start);
    Ok(CellReferenceRC {
        sheet: sheet_name.to_string(),
        row: row.parse::<i32>().map_err(ParseReferenceError::RowError)?,
        column: column_to_number(column).map_err(ParseReferenceError::ColumnError)?,
    })
}

fn from_a1_to_rc(
    formula: String,
    worksheets: &[String],
    context: String,
    tables: HashMap<String, Table>,
    defined_names: Vec<DefinedNameS>,
    is_array_formula: bool,
) -> Result<String, XlsxError> {
    parse_at_cell(
        &formula,
        worksheets,
        &context,
        tables,
        defined_names,
        is_array_formula,
    )
    .map(|node| to_rc_format(&node))
}

fn parse_at_cell(
    formula: &str,
    worksheets: &[String],
    context: &str,
    tables: HashMap<String, Table>,
    defined_names: Vec<DefinedNameS>,
    is_array_formula: bool,
) -> Result<FormulaNode, XlsxError> {
    let mut parser = new_parser_english(worksheets.to_owned(), defined_names, tables);
    let cell_reference =
        parse_reference(context).map_err(|error| XlsxError::Xml(error.to_string()))?;
    let mut t = parser.parse(formula, &cell_reference);
    if !is_array_formula {
        add_implicit_intersection(&mut t, true);
    }

    Ok(t)
}

/// The formulas of a sheet, each text once, except for the places kept for formulas read later.
#[derive(Default)]
struct StoredFormulas {
    texts: Vec<String>,
    // The first place of each text, but for the kept ones.
    by_hash: HashMap<u64, Vec<i32>>,
    hasher: RandomState,
}

impl StoredFormulas {
    fn add(&mut self, formula: String) -> i32 {
        let known = self.by_hash.get(&self.hasher.hash_one(&formula));
        let place = known
            .into_iter()
            .flatten()
            .find(|index| self.texts.get(**index as usize) == Some(&formula));
        if let Some(index) = place {
            return *index;
        }
        let index = self.keep_place();
        self.fill(index, formula);
        index
    }

    fn keep_place(&mut self) -> i32 {
        self.texts.push(String::new());
        self.texts.len() as i32 - 1
    }

    fn fill(&mut self, index: i32, formula: String) {
        let places = self
            .by_hash
            .entry(self.hasher.hash_one(&formula))
            .or_default();
        let known = places
            .iter_mut()
            .find(|place| self.texts.get(**place as usize) == Some(&formula));
        match known {
            Some(place) => *place = index.min(*place),
            None => places.push(index),
        }
        self.texts[index as usize] = formula;
    }
}

enum CellArrayKind {
    None,
    DynamicArray(i32, i32),
    ArrayFormula(i32, i32),
    DataTable(DataTable, (i32, i32)),
}

// Marks the cells `anchor`, the first one of an array formula, fills down to `last` as part of
// it. Returns whether another one filled any of them.
fn claim_array_cells(
    anchor: (i32, i32),
    last: (i32, i32),
    sheet_name: &str,
    array_cells: &mut ArrayCells,
    array_cell: &mut HashMap<(i32, i32), (i32, i32)>,
) -> Result<bool, XlsxError> {
    let (row1, column1) = anchor;
    let (row2, column2) = last;
    let area = (row2 as u64 - row1 as u64 + 1) * (column2 as u64 - column1 as u64 + 1);
    if area > MAX_FORMULA_AREA {
        return Err(XlsxError::Workbook(format!(
            "{ARRAY_CAP_REFUSAL_PREFIX}: an array formula covers {area} cells, more than the {MAX_FORMULA_AREA} supported"
        )));
    }
    if !array_cells.claim(area) {
        return Err(XlsxError::Workbook(format!(
            "{ARRAY_CAP_REFUSAL_PREFIX}: the array formulas of sheet {sheet_name} claim more than {MAX_ARRAY_CELLS_PER_SHEET} cells"
        )));
    }
    let mut overlaps = array_cell.contains_key(&anchor);
    for r in row1..=row2 {
        for c in column1..=column2 {
            if (r, c) != anchor {
                overlaps |= array_cell.insert((r, c), anchor).is_some();
            }
        }
    }
    Ok(overlaps)
}

fn unread_data_table() -> XlsxError {
    XlsxError::NotImplemented("data table formulas".to_string())
}

fn inline_fonts(inline: Node) -> Option<String> {
    if !inline.descendants().any(|n| n.has_tag_name("rPr")) {
        return None;
    }
    let start = inline.first_child()?.range().start;
    let end = inline.last_child()?.range().end;
    Some(inline.document().input_text().get(start..end)?.to_string())
}

// FIXME
#[allow(clippy::too_many_arguments)]
fn get_cell_from_excel(
    cell_value: Option<&str>,
    value_metadata: Option<&str>,
    cell_type: &str,
    cell_style: i32,
    formula_index: i32,
    sheet_name: &str,
    cell_ref: &str,
    shared_strings: &mut SharedStrings,
    rich_text_inline: Option<InlineText>,
    anchor_cell: Option<(i32, i32)>,
    array_kind: CellArrayKind,
    rich_errors: Option<&RichErrors>,
) -> Cell {
    // Possible cell types:
    // 18.18.11 ST_CellType (Cell Type)
    //   b (Boolean)
    //   d (Date)
    //   e (Error)
    //   inlineStr (Inline String)
    //   n (Number)
    //   s (Shared String)
    //   str (String)

    if formula_index == -1 {
        match cell_type {
            "b" => {
                if let Some(anchor) = anchor_cell {
                    Cell::new_spill_cell(
                        cell_style,
                        anchor,
                        SpillValue::Boolean(cell_value == Some("1")),
                    )
                } else {
                    Cell::BooleanCell {
                        v: cell_value == Some("1"),
                        s: cell_style,
                    }
                }
            }
            // A number cell without a value (openpyxl writes t="n" on styled blanks) is empty.
            "n" if anchor_cell.is_none() && cell_value.is_none_or(str::is_empty) => {
                Cell::EmptyCell { s: cell_style }
            }
            "n" => {
                if let Some(anchor) = anchor_cell {
                    Cell::new_spill_cell(
                        cell_style,
                        anchor,
                        SpillValue::Number(cell_value.unwrap_or("0").parse::<f64>().unwrap_or(0.0)),
                    )
                } else {
                    Cell::NumberCell {
                        v: cell_value.unwrap_or("0").parse::<f64>().unwrap_or(0.0),
                        s: cell_style,
                    }
                }
            }
            "e" => {
                let stored = |of| stored_error(cell_value, value_metadata, of, rich_errors);
                if let Some(anchor) = anchor_cell {
                    Cell::new_spill_cell(
                        cell_style,
                        anchor,
                        SpillValue::Error(stored(ErrorOf::Formula)),
                    )
                } else {
                    Cell::ErrorCell {
                        ei: stored(ErrorOf::Cell),
                        s: cell_style,
                    }
                }
            }
            "s" => Cell::SharedString {
                si: cell_value.unwrap_or("0").parse::<i32>().unwrap_or(0),
                s: cell_style,
            },
            "str" => {
                let s = decode_xlsx_escapes(cell_value.unwrap_or(""));
                let si = shared_strings.index_of(&s) as i32;

                if let Some(anchor) = anchor_cell {
                    Cell::new_spill_cell(cell_style, anchor, SpillValue::Text(s))
                } else {
                    Cell::SharedString { si, s: cell_style }
                }
            }
            "d" => {
                // Not implemented
                Cell::ErrorCell {
                    ei: Error::NIMPL,
                    s: cell_style,
                }
            }
            "inlineStr" => {
                let si = match rich_text_inline {
                    Some(inline) => shared_strings.index_of_inline(&inline),
                    None => shared_strings.index_of(""),
                } as i32;

                Cell::SharedString { si, s: cell_style }
            }
            "empty" => Cell::EmptyCell { s: cell_style },
            _ => {
                // error
                Cell::ErrorCell {
                    ei: Error::ERROR,
                    s: cell_style,
                }
            }
        }
    } else {
        let make_cell = |fv: FormulaValue| match array_kind {
            CellArrayKind::None => Cell::CellFormula {
                f: formula_index,
                s: cell_style,
                v: fv,
            },
            CellArrayKind::DynamicArray(width, height) => Cell::new_array_formula(
                formula_index,
                cell_style,
                (width, height),
                ArrayKind::Dynamic,
                fv,
            ),
            CellArrayKind::ArrayFormula(width, height) => Cell::new_array_formula(
                formula_index,
                cell_style,
                (width, height),
                ArrayKind::Cse,
                fv,
            ),
            CellArrayKind::DataTable(table, size) => Cell::new_array_formula(
                formula_index,
                cell_style,
                size,
                ArrayKind::DataTable(table),
                fv,
            ),
        };
        match cell_type {
            "b" => make_cell(FormulaValue::Boolean(cell_value == Some("1"))),
            // An empty <v/> is no cached value either, not the number 0.
            "n" if cell_value.is_none_or(str::is_empty) => make_cell(FormulaValue::Unevaluated),
            "n" => make_cell(FormulaValue::Number(
                cell_value.unwrap_or("0").parse::<f64>().unwrap_or(0.0),
            )),
            "e" => make_cell(FormulaValue::read_as_error(
                StoredKind::Error,
                stored_error(cell_value, value_metadata, ErrorOf::Formula, rich_errors),
                format!("{sheet_name}!{cell_ref}"),
                cell_value,
                value_metadata,
            )),
            "s" => {
                // Not implemented
                make_cell(FormulaValue::read_as_error(
                    StoredKind::SharedString,
                    Error::NIMPL,
                    format!("{sheet_name}!{cell_ref}"),
                    cell_value,
                    value_metadata,
                ))
            }
            "str" => {
                // In Excel and in IronCalc all strings in cells result of a formula are *not* shared strings.
                make_cell(FormulaValue::Text(decode_xlsx_escapes(
                    cell_value.unwrap_or(""),
                )))
            }
            "d" => {
                // Not implemented
                make_cell(FormulaValue::read_as_error(
                    StoredKind::Date,
                    Error::NIMPL,
                    format!("{sheet_name}!{cell_ref}"),
                    cell_value,
                    value_metadata,
                ))
            }
            "inlineStr" => {
                // NB: This is untested, I don't know of any engine that uses inline strings in formulas
                make_cell(FormulaValue::Text(
                    rich_text_inline.map_or_else(String::new, |inline| inline.text),
                ))
            }
            // A formula written without a cached value (openpyxl and other generators)
            // stays unevaluated until the next evaluation computes it.
            "empty" => make_cell(FormulaValue::Unevaluated),
            _ => {
                // error
                make_cell(FormulaValue::error(
                    Error::ERROR,
                    format!("{sheet_name}!{cell_ref}"),
                    Error::ERROR.to_string(),
                ))
            }
        }
    }
}

// `sheet_part` is the resolved part name, not the entry spelling it: its relationships
// part and their targets follow from it, then are found under the archive's spelling.
fn load_sheet_rels<R: Read + std::io::Seek>(
    archive: &mut zip::read::ZipArchive<R>,
    entries: &mut PartEntries,
    sheet_part: &str,
    tables: &mut HashMap<String, Table>,
    sheet_name: &str,
) -> Result<Vec<Comment>, XlsxError> {
    let mut comments = Vec::new();
    if !sheet_part.contains("/worksheets/") {
        return Err(XlsxError::Workbook(format!(
            "The worksheet {sheet_part} is not in a worksheets folder"
        )));
    }
    let path = entries.entry_name(archive, &relationships_part(sheet_part))?;
    let file = archive.by_name(&path);
    if file.is_err() {
        return Ok(comments);
    }
    let mut text = String::new();
    file.unwrap().read_to_string(&mut text)?;
    let doc = roxmltree::Document::parse(&text)?;

    let rels = doc
        .root()
        .first_child()
        .ok_or_else(|| XlsxError::Xml("Corrupt XML structure".to_string()))?
        .children()
        .filter(|n| n.has_tag_name("Relationship"))
        .collect::<Vec<Node>>();
    for rel in rels {
        let t = get_attribute(&rel, "Type")?.to_string();
        if !t.ends_with("comments") && !t.ends_with("table") {
            continue;
        }
        // It names no part of the file: the sheet is read without its notes or that table.
        if is_external(rel.attribute("TargetMode")) {
            continue;
        }
        let target = get_attribute(&rel, "Target")?;
        let part = relationship_part_name(sheet_part, target, rel.attribute("TargetMode"))
            .ok_or_else(|| unresolved_target(target))?;
        let part = entries.entry_name(archive, &part)?;
        if t.ends_with("comments") {
            comments = load_comments(archive, &part)?;
        } else {
            let table = load_table(archive, &part, sheet_name)?;
            tables.insert(table.name.clone(), table);
        }
    }
    Ok(comments)
}

struct SheetView {
    is_selected: bool,
    selected_row: i32,
    selected_column: i32,
    frozen_columns: i32,
    frozen_rows: i32,
    range: [i32; 4],
    show_grid_lines: bool,
    show_row_col_headers: bool,
}

impl Default for SheetView {
    fn default() -> Self {
        Self {
            is_selected: false,
            selected_row: 1,
            selected_column: 1,
            frozen_rows: 0,
            frozen_columns: 0,
            range: [1, 1, 1, 1],
            show_grid_lines: true,
            show_row_col_headers: true,
        }
    }
}

fn get_sheet_view(ws: Node) -> SheetView {
    // <sheetViews>
    //   <sheetView workbookViewId="0">
    //     <selection activeCell="E10" sqref="E10"/>
    //   </sheetView>
    // </sheetViews>
    // <sheetFormatPr defaultRowHeight="14.5" x14ac:dyDescent="0.35"/>

    // If we have frozen rows and columns:

    // <sheetView tabSelected="1" workbookViewId="0">
    //   <pane xSplit="3" ySplit="2" topLeftCell="D3" activePane="bottomRight" state="frozen"/>
    //   <selection pane="topRight" activeCell="D1" sqref="D1"/>
    //   <selection pane="bottomLeft" activeCell="A3" sqref="A3"/>
    //   <selection pane="bottomRight" activeCell="K16" sqref="K16"/>
    // </sheetView>

    // 18.18.52 ST_Pane (Pane Types)
    // bottomLeft, bottomRight, topLeft, topRight

    // NB: bottomLeft is used when only rows are frozen, etc
    // IronCalc ignores all those.

    let mut frozen_rows = 0;
    let mut frozen_columns = 0;

    // IronCalc keeps one view per sheet: the one of the first workbook window
    let sheet_views = ws
        .children()
        .filter(|n| n.has_tag_name("sheetViews"))
        .collect::<Vec<Node>>();

    // We are only expecting one `sheetViews` element. Otherwise return a default
    if sheet_views.len() != 1 {
        return SheetView::default();
    }

    // A workbook saved with several windows has a sheetView for each; the one of the first
    // window (workbookViewId 0), else the first, is the one that is read.
    let views = sheet_views[0]
        .children()
        .filter(|n| n.has_tag_name("sheetView"))
        .collect::<Vec<Node>>();
    let Some(sheet_view) = views
        .iter()
        .find(|n| n.attribute("workbookViewId").map(str::trim) == Some("0"))
        .or(views.first())
        .copied()
    else {
        return SheetView::default();
    };
    let is_selected = get_bool_false(sheet_view, "tabSelected");
    let show_grid_lines = get_bool(sheet_view, "showGridLines");
    let show_row_col_headers = get_bool(sheet_view, "showRowColHeaders");

    let pane = sheet_view
        .children()
        .filter(|n| n.has_tag_name("pane"))
        .collect::<Vec<Node>>();

    // 18.18.53 ST_PaneState (Pane State)
    // frozen, frozenSplit, split
    if pane.len() == 1 {
        if let Some("frozen") = pane[0].attribute("state") {
            // TODO: Should we assert that topLeft is consistent?
            // let top_left_cell = pane[0].attribute("topLeftCell").unwrap_or("A1").to_string();

            frozen_columns = get_number(pane[0], "xSplit");
            frozen_rows = get_number(pane[0], "ySplit");
        }
    }
    let selections = sheet_view
        .children()
        .filter(|n| n.has_tag_name("selection"))
        .collect::<Vec<Node>>();

    if let Some(selection) = selections.last() {
        let active_cell = match selection.attribute("activeCell").map(parse_cell_reference) {
            Some(Ok(s)) => Some(s),
            _ => None,
        };
        let sqref = match selection.attribute("sqref").map(parse_range) {
            Some(Ok(s)) => Some(s),
            _ => None,
        };

        let (selected_row, selected_column, row1, column1, row2, column2) =
            match (active_cell, sqref) {
                (Some(cell), Some(range)) => (cell.0, cell.1, range.0, range.1, range.2, range.3),
                (Some(cell), None) => (cell.0, cell.1, cell.0, cell.1, cell.0, cell.1),
                (None, Some(range)) => (range.0, range.1, range.0, range.1, range.2, range.3),
                _ => (1, 1, 1, 1, 1, 1),
            };

        SheetView {
            frozen_rows,
            frozen_columns,
            selected_row,
            selected_column,
            is_selected,
            show_grid_lines,
            show_row_col_headers,
            range: [row1, column1, row2, column2],
        }
    } else {
        SheetView {
            frozen_rows,
            frozen_columns,
            is_selected,
            show_grid_lines,
            show_row_col_headers,
            ..Default::default()
        }
    }
}

pub(super) struct SheetSettings {
    pub id: u32,
    pub name: String,
    pub state: SheetState,
    pub comments: Vec<Comment>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn load_sheet<R: Read + std::io::Seek>(
    archive: &mut zip::read::ZipArchive<R>,
    path: &str,
    settings: SheetSettings,
    worksheets: &[String],
    tables: &HashMap<String, Table>,
    shared_strings: &mut SharedStrings,
    defined_names: Vec<DefinedNameS>,
    theme: &Theme,
    formats: &mut RuleFormats,
    style_count: usize,
    room_for_rules: &mut RuleRoom,
    shared_texts: &mut SharedTexts,
    rich_errors: Option<&RichErrors>,
) -> Result<LoadedSheet, XlsxError> {
    let sheet_name = &settings.name;
    let sheet_id = settings.id;
    let state = &settings.state;

    let mut file = archive.by_name(path)?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let doc = roxmltree::Document::parse(&text)?;
    let ws = doc
        .root()
        .first_child()
        .ok_or_else(|| XlsxError::Xml("Corrupt XML structure".to_string()))?;
    let mut shared_formulas = StoredFormulas::default();

    let dimension = load_dimension(ws);

    let sheet_view = get_sheet_view(ws);

    let cols = load_columns(ws, style_count)?;
    let color = load_sheet_color(ws, theme)?;

    // sheetData
    // <row r="1" spans="1:15" x14ac:dyDescent="0.35">
    //     <c r="A1" t="s">
    //         <v>0</v>
    //     </c>
    //     <c r="D1">
    //         <f>C1+1</f>
    //     </c>
    // </row>

    // holds the row heights
    let mut rows = Vec::new();
    let mut sheet_data = CellStore::new();
    let sheet_data_nodes = ws
        .children()
        .filter(|n| n.has_tag_name("sheetData"))
        .collect::<Vec<Node>>()[0];

    let default_row_height = 14.5;

    // Map from the formula index in Excel to the index in IronCalc
    let mut index_map = HashMap::new();
    // The numbers of those whose anchor cell comes after a daughter cell and was not read yet.
    let mut waiting = HashSet::new();
    // By their number, the shared formulas that do not parse, with the cell that holds each.
    let mut unparsed: HashMap<i32, (String, i32, i32)> = HashMap::new();

    // Cells part of an array formula
    let mut array_cell = HashMap::new();
    let mut array_cells = ArrayCells::default();
    // The size of each data table, by its first cell
    let mut data_tables = HashMap::new();

    for row in sheet_data_nodes.children().filter(|n| n.is_element()) {
        // This is the row number 1-indexed
        let mut row_index = match get_attribute(&row, "r") {
            Ok(s) => {
                let r = s.parse::<i32>()?;
                if !is_valid_row(r) {
                    // An empty row outside the sheet holds nothing to keep, so it is dropped;
                    // cells there have no place in the sheet, so the file is refused.
                    if row.children().any(|n| n.is_element()) {
                        return Err(XlsxError::Xml(format!(
                            "a row index outside the sheet: {r}"
                        )));
                    }
                    continue;
                }
                Some(r)
            }
            Err(_) => None,
        };
        // `spans` is not used in IronCalc at the moment (it's an optimization)
        // let spans = row.attribute("spans");
        // This is the height of the row
        let has_height_attribute;
        let height = match row.attribute("ht") {
            Some(s) => {
                has_height_attribute = true;
                match s.parse::<f64>() {
                    Ok(ht) if ht.is_finite() && ht >= 0.0 => ht.min(MAX_ROW_HEIGHT),
                    _ => default_row_height,
                }
            }
            None => {
                has_height_attribute = false;
                default_row_height
            }
        };
        let custom_height = get_bool_false(row, "customHeight");
        // The height of the row is always the visible height of the row
        // If custom_height is false that means the height was calculated automatically:
        // for example because a cell has many lines or a larger font

        let row_style = match row.attribute("s") {
            Some(s) => known_style(s, style_count),
            None => 0,
        };
        let custom_format = get_bool_false(row, "customFormat");
        let hidden = get_bool_false(row, "hidden");

        if let Some(row_index) = row_index {
            if custom_height || custom_format || row_style != 0 || has_height_attribute || hidden {
                rows.push(Row {
                    r: row_index,
                    height,
                    has_height: has_height_attribute,
                    s: row_style,
                    custom_height,
                    custom_format,
                    hidden,
                });
            }
        }

        // Unused attributes:
        // * thickBot, thickTop, ph, collapsed, outlineLevel

        let mut data_row = Vec::new();

        // 18.3.1.4 c (Cell)
        // Child Elements:
        // * v: Cell value
        // * is: Rich Text Inline
        // * f: Formula
        // Attributes:
        // r: reference. A1 style
        // s: style index
        // t: cell type
        // cm: cell metadata (used for dynamic arrays)
        // vm: value metadata (used for #SPILL! and #CALC! errors)
        // ph: Show Phonetic, unused
        for cell in row.children() {
            let cell_ref = get_attribute(&cell, "r")?;
            let (r_index, column_index) = parse_cell_reference(cell_ref).map_err(XlsxError::Xml)?;
            // Update the row_index if it was not set before
            if row_index.is_none() {
                row_index = Some(r_index);
            }

            let value_metadata = cell.attribute("vm");

            // We check the value "v" child.
            let vs: Vec<Node> = cell.children().filter(|n| n.has_tag_name("v")).collect();
            let cell_value = if vs.len() == 1 {
                Some(vs[0].text().unwrap_or(""))
            } else {
                None
            };

            // <c r="A1" t="inlineStr">
            //   <is>
            //     <t>Hello, World!</t>
            //   </is>
            // </c>
            let cell_rich_text_nodes: Vec<Node> =
                cell.children().filter(|n| n.has_tag_name("is")).collect();
            let cell_rich_text = if cell_rich_text_nodes.is_empty() {
                None
            } else {
                let texts: Vec<String> = cell_rich_text_nodes[0]
                    .descendants()
                    .filter(|n| n.has_tag_name("t") && !is_phonetic_run_text(*n))
                    .filter_map(|n| n.text())
                    .map(decode_xlsx_escapes)
                    .collect();

                Some(InlineText {
                    text: texts.join(""),
                    fonts: inline_fonts(cell_rich_text_nodes[0]),
                })
            };

            let cell_metadata = cell.attribute("cm");
            let is_dynamic_array = cell_metadata == Some("1");

            // type, the default type being "n" for number
            // If the cell does not have a value is an empty cell
            let cell_type = match cell.attribute("t") {
                Some(t) => t,
                None => {
                    if cell_value.is_none() {
                        "empty"
                    } else {
                        "n"
                    }
                }
            };

            // style index, the default style is 0
            let cell_style = match cell.attribute("s") {
                Some(s) => known_style(s, style_count),
                None => 0,
            };

            // Check for formula
            // In Excel some formulas are shared and some are not, but in IronCalc all formulas are shared
            // A cell with a "non-shared" formula is like:
            // <c r="E3">
            //   <f>C2+1</f>
            //   <v>3</v>
            // </c>
            // A cell with a shared formula will be either an "anchor" cell:
            // <c r="D2">
            //   <f t="shared" ref="D2:D3" si="0">C2+1</f>
            //   <v>3</v>
            // </c>
            // Or a child cell:
            // <c r="D3">
            //   <f t="shared" si="0"/>
            //   <v>4</v>
            // </c>
            // In IronCalc two cells have the same formula iff the R1C1 representation is the same
            // TODO: This algorithm could end up with "repeated" shared formulas
            //       We could solve that with a second transversal.

            // In Excel a volatile spill formula might have an f element in the spilled cells.
            // But it is not a shared formula. For example:
            // <c r="A19" s="3" cm="1">
            //   <f t="array" aca="1" ref="A19:C21" ca="1">_xlfn.RANDARRAY(3,3, 0, 100,TRUE)</f>
            //   <v>52</v>
            // </c>
            // <c r="B19" s="3">
            //   <f ca="1"/>
            //   <v>20</v>
            // </c>
            // <c r="C19" s="3">
            //   <f ca="1"/>
            //   <v>41</v>
            // </c>
            // aca: Always Calculate Array
            // ca: Calculate Always
            // Those are hints Excel uses to always calculate volatiles
            // We do not use those in IronCalc
            let fs: Vec<Node> = cell.children().filter(|n| n.has_tag_name("f")).collect();
            if fs.len() > 1 && fs.iter().any(|f| f.attribute("t") == Some("dataTable")) {
                return Err(unread_data_table());
            }
            let mut formula_index = -1;
            let mut array_kind = CellArrayKind::None;
            if fs.len() == 1 {
                // formula types:
                // 18.18.6 ST_CellFormulaType (Formula Type)
                // array (Array Formula) Formula is an array formula.
                // dataTable (Table Formula) Formula is a data table formula.
                // normal (Normal) Formula is a regular cell formula. (Default)
                // shared (Shared Formula) Formula is part of a shared formula.
                let formula_node = fs[0];
                let mut formula_type = formula_node.attribute("t").unwrap_or("normal");
                let formula_ref = formula_node.attribute("ref");
                if formula_type == "normal"
                    && formula_node.attribute("ca") == Some("1")
                    && formula_node.text().is_none()
                    && !formula_node.children().any(|n| n.is_element())
                {
                    // A daughter cell of a shared formula (<f t="shared" ca="1" si="1"/>) is
                    // also empty and may carry ca="1"; only an untyped <f ca="1"/> is a
                    // volatile spill placeholder.
                    // This is a volatile formula that needs to be recalculated at each calculation.
                    // exit the if statement
                    // <f ca="1"/>
                    formula_type = "hint-volatile";
                }
                match formula_type {
                    "shared" => {
                        // We have a shared formula
                        let si = get_attribute(&formula_node, "si")?;
                        let si = si.parse::<i32>()?;
                        match formula_ref {
                            Some(_) => {
                                // It's the anchor cell. We do not use the ref attribute in IronCalc
                                let formula =
                                    decode_formula_escapes(formula_node.text().unwrap_or(""));
                                let context = format!("{sheet_name}!{cell_ref}");
                                let node = parse_at_cell(
                                    &formula,
                                    worksheets,
                                    &context,
                                    tables.clone(),
                                    defined_names.clone(),
                                    false,
                                )?;
                                if has_parse_error(&node) {
                                    unparsed.insert(si, (formula, r_index, column_index));
                                } else {
                                    unparsed.remove(&si);
                                }
                                let formula = to_rc_format(&node);
                                formula_index = match index_map.get(&si) {
                                    Some(index) if waiting.remove(&si) => {
                                        shared_formulas.fill(*index, formula);
                                        *index
                                    }
                                    _ => shared_formulas.add(formula),
                                };
                                index_map.insert(si, formula_index);
                            }
                            None => {
                                // It's a daughter cell
                                formula_index = match (index_map.get(&si), unparsed.get(&si)) {
                                    (Some(_), Some((text, row, column))) => {
                                        let text = shared_texts
                                            .shifted(text, r_index - row, column_index - column)
                                            .map_err(XlsxError::Xml)?;
                                        shared_formulas.add(from_a1_to_rc(
                                            text,
                                            worksheets,
                                            format!("{sheet_name}!{cell_ref}"),
                                            tables.clone(),
                                            defined_names.clone(),
                                            false,
                                        )?)
                                    }
                                    (Some(index), None) => *index,
                                    (None, _) => {
                                        // Haven't bumped into the anchor cell yet: keep its place.
                                        let index = shared_formulas.keep_place();
                                        index_map.insert(si, index);
                                        waiting.insert(si);
                                        index
                                    }
                                };
                            }
                        }
                    }
                    "dataTable" => {
                        // <c r="S2">
                        //   <f t="dataTable" ref="S2:T4" dt2D="1" dtr="1" r1="Q1" r2="Q2"/>
                        //   <v>14</v>
                        // </c>
                        // The other cells of the range only have their value.
                        let has_content = formula_node.has_children()
                            || formula_node.attributes().any(|a| a.namespace().is_some())
                            || cell_metadata.is_some();
                        let attributes = formula_node.attributes().map(|a| (a.name(), a.value()));
                        let read = DataTable::read(attributes, r_index, column_index)
                            .filter(|_| !has_content)
                            .filter(|_| {
                                keeps_data_table_value(cell_type, cell_value, value_metadata)
                            })
                            .ok_or_else(unread_data_table)?;
                        let (width, height) = read.size;
                        let overlaps = claim_array_cells(
                            (r_index, column_index),
                            (r_index + height - 1, column_index + width - 1),
                            sheet_name,
                            &mut array_cells,
                            &mut array_cell,
                        )?;
                        if overlaps {
                            return Err(unread_data_table());
                        }
                        data_tables.insert((r_index, column_index), read.size);
                        array_kind = CellArrayKind::DataTable(read.table, read.size);
                        let context = format!("{sheet_name}!{cell_ref}");
                        let formula = from_a1_to_rc(
                            read.formula,
                            worksheets,
                            context,
                            tables.clone(),
                            defined_names.clone(),
                            true,
                        )?;

                        formula_index = shared_formulas.add(formula);
                    }
                    "array" => {
                        let range = match formula_ref {
                            Some(r) => r,
                            None => {
                                return Err(XlsxError::Xml(
                                    "Array formulas must have a ref attribute".to_string(),
                                ))
                            }
                        };
                        // The reference is the set of cell it spills into.
                        let (row1, column1, row2, column2) = parse_range(range)
                            .map_err(|_| XlsxError::Xml(format!("Invalid range: {}", range)))?;
                        // (row1, colum1) has to be this cell. We need to mark all the other ones as part of the array formula
                        if row1 != r_index || column1 != column_index {
                            return Err(XlsxError::Xml(
                                "The first cell of the range of an array formula must be the anchor cell".to_string(),
                            ));
                        }
                        if row2 < row1 || column2 < column1 {
                            return Err(XlsxError::Xml(
                                "an array formula range runs backwards".to_string(),
                            ));
                        }
                        claim_array_cells(
                            (row1, column1),
                            (row2, column2),
                            sheet_name,
                            &mut array_cells,
                            &mut array_cell,
                        )?;
                        if is_dynamic_array {
                            array_kind =
                                CellArrayKind::DynamicArray(column2 - column1 + 1, row2 - row1 + 1);
                        } else {
                            array_kind =
                                CellArrayKind::ArrayFormula(column2 - column1 + 1, row2 - row1 + 1);
                        }
                        let formula = decode_formula_escapes(formula_node.text().unwrap_or(""));
                        let context = format!("{sheet_name}!{cell_ref}");
                        let formula = from_a1_to_rc(
                            formula,
                            worksheets,
                            context,
                            tables.clone(),
                            defined_names.clone(),
                            true,
                        )?;

                        formula_index = shared_formulas.add(formula);
                    }
                    "normal" => {
                        // Its a cell with a simple formula
                        let formula = decode_formula_escapes(formula_node.text().unwrap_or(""));
                        let context = format!("{sheet_name}!{cell_ref}");
                        let formula = from_a1_to_rc(
                            formula,
                            worksheets,
                            context,
                            tables.clone(),
                            defined_names.clone(),
                            false,
                        )?;

                        formula_index = shared_formulas.add(formula);
                    }
                    "hint-volatile" => {}
                    _ => {
                        return Err(XlsxError::Xml(format!(
                            "Invalid formula type {formula_type:?}.",
                        )));
                    }
                }
            }
            let anchor_cell = array_cell.get(&(r_index, column_index)).cloned();
            if anchor_cell.is_some_and(|anchor| data_tables.contains_key(&anchor))
                && (!fs.is_empty()
                    || !keeps_data_table_value(cell_type, cell_value, value_metadata))
            {
                return Err(unread_data_table());
            }
            let cell = get_cell_from_excel(
                cell_value,
                value_metadata,
                cell_type,
                cell_style,
                formula_index,
                sheet_name,
                cell_ref,
                shared_strings,
                cell_rich_text,
                anchor_cell,
                array_kind,
                rich_errors,
            );
            data_row.push((column_index, cell));
        }
        if let Some(row_index) = row_index {
            sheet_data.insert_row(row_index, data_row);
        } else {
            return Err(XlsxError::Xml(
                "Row without a row index (r attribute)".to_string(),
            ));
        }
    }

    let are_whole = data_tables
        .iter()
        .all(|(&(row, column), &size)| has_whole_data_table(&sheet_data, row, column, size));
    if !are_whole {
        return Err(unread_data_table());
    }

    let merge_cells = load_merge_cells(ws)?;

    let LoadedRules {
        rules: conditional_formatting,
        cut: rules_cut,
    } = load_conditional_formatting(ws, theme, formats, room_for_rules)?;
    // pageSetup
    // <pageSetup orientation="portrait" r:id="rId1"/>

    let mut views = HashMap::new();
    views.insert(
        0,
        WorksheetView {
            row: sheet_view.selected_row,
            column: sheet_view.selected_column,
            range: sheet_view.range,
            top_row: 1,
            left_column: 1,
        },
    );

    let mut worksheet = Worksheet {
        dimension,
        cols,
        rows,
        shared_formulas: shared_formulas.texts,
        sheet_data,
        name: sheet_name.to_string(),
        sheet_id,
        state: state.to_owned(),
        color,
        merge_cells,
        comments: settings.comments,
        frozen_rows: sheet_view.frozen_rows,
        frozen_columns: sheet_view.frozen_columns,
        show_grid_lines: sheet_view.show_grid_lines,
        show_row_col_headers: sheet_view.show_row_col_headers,
        views,
        conditional_formatting,
        auto_filter: load_auto_filter(ws),
        default_sizes: Default::default(),
    };
    worksheet.mark_filtered_rows();
    Ok(LoadedSheet {
        worksheet,
        is_selected: sheet_view.is_selected,
        rules_cut,
        unknown_column_style: has_column_of_unknown_style(ws, style_count),
    })
}

pub(super) struct LoadedSheet {
    worksheet: Worksheet,
    is_selected: bool,
    rules_cut: bool,
    unknown_column_style: bool,
}

pub(super) struct LoadedSheets {
    pub(super) worksheets: Vec<Worksheet>,
    pub(super) selected: u32,
    /// The positions of those read without all their conditional formatting rules.
    pub(super) rules_cut: Vec<usize>,
    pub(super) unknown_column_style: bool,
}

pub(super) fn load_sheets<R: Read + std::io::Seek>(
    archive: &mut zip::read::ZipArchive<R>,
    entries: &mut PartEntries,
    rels: &HashMap<String, Relationship>,
    workbook: &WorkbookXML,
    tables: &mut HashMap<String, Table>,
    shared_strings: &mut SharedStrings,
    theme: &Theme,
    formats: &mut RuleFormats,
    style_count: usize,
    rich_errors: Option<&RichErrors>,
) -> Result<LoadedSheets, XlsxError> {
    // load comments and tables
    let mut comments = HashMap::new();
    for sheet in &workbook.worksheets {
        let rel = &rels[&sheet.id];
        if rel.rel_type.ends_with("worksheet") {
            let part = rel.required_part_name()?;
            comments.insert(
                &sheet.id,
                load_sheet_rels(archive, entries, &part, tables, &sheet.name)?,
            );
        }
    }

    // load all sheets
    let worksheets: &Vec<String> = &workbook.worksheets.iter().map(|s| s.name.clone()).collect();
    let mut sheets: Vec<Worksheet> = Vec::new();
    let mut rules_cut = Vec::new();
    let mut unknown_column_style = false;
    let mut room_for_rules = RuleRoom::workbook();
    let mut shared_texts = SharedTexts::default();
    let mut in_front = None;
    let mut first_selected = None;
    let mut first_visible = None;
    let mut sheet_index = 0;

    let defined_names = workbook.get_defined_names_with_scope();

    for (place, sheet) in workbook.worksheets.iter().enumerate() {
        let sheet_name = &sheet.name;
        let rel_id = &sheet.id;
        let state = &sheet.state;
        let rel = &rels[rel_id];
        if rel.rel_type.ends_with("worksheet") {
            let path = rel.entry_name(archive, entries)?;
            let settings = SheetSettings {
                name: sheet_name.to_string(),
                id: sheet.sheet_id,
                state: state.clone(),
                comments: comments
                    .get(rel_id)
                    .ok_or_else(|| XlsxError::Xml("Corrupt XML structure".to_string()))?
                    .to_vec(),
            };
            let loaded = load_sheet(
                archive,
                &path,
                settings,
                worksheets,
                tables,
                shared_strings,
                defined_names.clone(),
                theme,
                formats,
                style_count,
                &mut room_for_rules,
                &mut shared_texts,
                rich_errors,
            )?;
            // Grouped sheets all have their tab selected, and only one of them is in front.
            if *state == SheetState::Visible {
                first_visible.get_or_insert(sheet_index);
                if loaded.is_selected {
                    first_selected.get_or_insert(sheet_index);
                }
                if workbook.active_tab == Some(place) {
                    in_front = Some(sheet_index);
                }
            }
            if loaded.rules_cut {
                rules_cut.push(sheets.len());
            }
            unknown_column_style |= loaded.unknown_column_style;
            sheets.push(loaded.worksheet);
            sheet_index += 1;
        }
    }
    Ok(LoadedSheets {
        worksheets: sheets,
        selected: in_front.or(first_selected).or(first_visible).unwrap_or(0),
        rules_cut,
        unknown_column_style,
    })
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, io::Cursor};

    use crate::import::part_names::PartEntries;
    use crate::import::worksheets::{load_sheet_rels, parse_reference};

    fn archive_with(parts: &[(&str, &str)]) -> zip::ZipArchive<Cursor<Vec<u8>>> {
        use std::io::Write;
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in parts {
            writer
                .start_file(*name, zip::write::FileOptions::default())
                .unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        zip::ZipArchive::new(writer.finish().unwrap()).unwrap()
    }

    #[test]
    fn a_sheet_outside_the_worksheets_folder_is_an_error_not_a_panic() {
        let mut archive = archive_with(&[]);
        let mut tables = HashMap::new();
        for path in ["data/s1.xml", "s1.xml", "xl/sheets/s1.xml", ""] {
            let result = load_sheet_rels(
                &mut archive,
                &mut PartEntries::default(),
                path,
                &mut tables,
                "Sheet1",
            );
            assert!(result.is_err(), "{path}");
        }
    }

    #[test]
    fn a_relationship_target_naming_a_missing_part_is_an_error_not_a_panic() {
        let rels =
            "<Relationships><Relationship Type=\"x/comments\" Target=\"a\"/></Relationships>";
        let mut archive = archive_with(&[("xl/worksheets/_rels/s1.xml.rels", rels)]);
        let mut tables = HashMap::new();
        let result = load_sheet_rels(
            &mut archive,
            &mut PartEntries::default(),
            "xl/worksheets/s1.xml",
            &mut tables,
            "S",
        );
        assert!(result.is_err());
    }

    #[test]
    fn an_external_comments_or_table_relationship_names_nothing_to_load() {
        for kind in ["comments", "table"] {
            for mode in ["External", "external"] {
                let rels = format!(
                    "<Relationships><Relationship Type=\"x/{kind}\" Target=\"../a.xml\" TargetMode=\"{mode}\"/></Relationships>"
                );
                let mut archive = archive_with(&[
                    ("xl/worksheets/_rels/s1.xml.rels", &rels),
                    ("xl/a.xml", COMMENTS),
                ]);
                let mut tables = HashMap::new();
                let comments = load_sheet_rels(
                    &mut archive,
                    &mut PartEntries::default(),
                    "xl/worksheets/s1.xml",
                    &mut tables,
                    "S",
                )
                .unwrap();
                assert!(comments.is_empty(), "{kind} {mode}");
                assert!(tables.is_empty(), "{kind} {mode}");
            }
        }
    }

    const COMMENTS: &str = "<comments><commentList><comment ref=\"A1\"><text><t>hi</t></text></comment></commentList></comments>";

    fn comments_rels(target: &str) -> String {
        format!("<Relationships><Relationship Type=\"x/comments\" Target=\"{target}\"/></Relationships>")
    }

    #[test]
    fn comments_load_from_a_relative_or_an_absolute_target() {
        for target in [
            "../comments/comment1.xml",
            "/xl/comments/comment1.xml",
            "./../comments/./comment1.xml",
        ] {
            let rels = comments_rels(target);
            let mut archive = archive_with(&[
                ("xl/worksheets/_rels/s1.xml.rels", &rels),
                ("xl/comments/comment1.xml", COMMENTS),
            ]);
            let mut tables = HashMap::new();
            let comments = load_sheet_rels(
                &mut archive,
                &mut PartEntries::default(),
                "xl/worksheets/s1.xml",
                &mut tables,
                "S",
            )
            .unwrap();
            assert_eq!(comments.len(), 1, "{target}");
            assert_eq!(comments[0].text, "hi", "{target}");
        }
    }

    // Before targets were resolved, `..//comments1.xml` named the entry spelled that way.
    #[test]
    fn comments_load_from_an_entry_spelled_another_way() {
        for (target, entry) in [
            ("..//comments1.xml", "xl//comments1.xml"),
            ("../Comments1.xml", "xl/comments1.xml"),
            ("../comments1.xml", "xl/./comments1.xml"),
        ] {
            let rels = comments_rels(target);
            let mut archive = archive_with(&[
                ("xl/worksheets/_rels/s1.xml.rels", &rels),
                (entry, COMMENTS),
            ]);
            let mut tables = HashMap::new();
            let comments = load_sheet_rels(
                &mut archive,
                &mut PartEntries::default(),
                "xl/worksheets/s1.xml",
                &mut tables,
                "S",
            )
            .unwrap();
            assert_eq!(comments.len(), 1, "{target}");
            assert_eq!(comments[0].text, "hi", "{target}");
        }
    }

    #[test]
    fn relationships_spelled_another_way_than_their_sheet_still_load() {
        let rels = comments_rels("../comments1.xml");
        for rels_entry in [
            "xl//worksheets/_rels/s1.xml.rels",
            "XL/Worksheets/_rels/S1.xml.rels",
        ] {
            let mut archive = archive_with(&[(rels_entry, &rels), ("xl/comments1.xml", COMMENTS)]);
            let mut tables = HashMap::new();
            let comments = load_sheet_rels(
                &mut archive,
                &mut PartEntries::default(),
                "xl/worksheets/s1.xml",
                &mut tables,
                "S",
            )
            .unwrap();
            assert_eq!(comments.len(), 1, "{rels_entry}");
        }
    }

    #[test]
    fn comments_above_the_package_root_are_an_error() {
        for rels in [comments_rels("../../../x"), comments_rels("/../x")] {
            let mut archive = archive_with(&[
                ("xl/worksheets/_rels/s1.xml.rels", &rels),
                ("x", COMMENTS),
                ("xl/x", COMMENTS),
            ]);
            let mut tables = HashMap::new();
            let result = load_sheet_rels(
                &mut archive,
                &mut PartEntries::default(),
                "xl/worksheets/s1.xml",
                &mut tables,
                "S",
            );
            assert!(result.is_err(), "{rels}");
        }
    }

    #[test]
    fn parse_reference_works() {
        let cell_reference = parse_reference("📈 Overview!B2");
        assert!(cell_reference.is_ok());
        let cell_reference = cell_reference.unwrap();
        assert_eq!(cell_reference.sheet, "📈 Overview");
    }

    #[test]
    fn parse_reference_splits_at_the_last_exclamation_mark() {
        for sheet in ["hey!", "!", "a!B2", "a'!b"] {
            let reference = parse_reference(&format!("{sheet}!AB12")).unwrap();
            assert_eq!(reference.sheet, sheet);
            assert_eq!((reference.row, reference.column), (12, 28));
        }
        for wrong in ["", "!", "A1", "hey!", "hey!!", "hey!A", "hey!A1!"] {
            assert!(parse_reference(wrong).is_err(), "{wrong}");
        }
    }
}

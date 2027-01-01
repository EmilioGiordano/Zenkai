use std::ops::Range as ByteRange;

use ironcalc::base::expressions::utils::decode_formula_escapes;
use roxmltree::Node;
use zenkai_types::{
    CellPos, ColIdx, LineAxis, LineChange, LineOp, MAX_COLS, MAX_ROWS, Range, RowIdx,
};
use zenkai_xlsx_reader::decode_xlsx_escapes;
use zenkai_xlsx_reader::limits::MAX_FORMULA_CHARS;

use crate::table_formula::{RowAnchor, shift_formula};
use crate::table_range::shift_span;
use crate::table_xml_edit::{
    escape_xml_text, find_attribute_value_range, inner_text_range, is_main, splice_edits,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedTable {
    pub(crate) name: String,
    pub(crate) range: Range,
    pub(crate) header_rows: u32,
    pub(crate) totals_rows: u32,
    pub(crate) columns: Vec<String>,
}

// IronCalc's structured-reference parser requires a colon-separated A1 range even for a
// single-cell table, matching how Excel writes table refs.
pub(crate) fn format_table_range(range: Range) -> String {
    format!("{}:{}", range.start, range.end)
}

pub(crate) fn parse_table_range(text: &str) -> Option<Range> {
    Range::parse_a1(text.trim())
}

// As its header cell holds it: the part writes a line break as `_x000a_`.
pub(crate) fn column_name(column: Node<'_, '_>) -> Option<String> {
    Some(decode_xlsx_escapes(column.attribute("name")?).into_owned())
}

pub(crate) fn parse_table(xml: &str) -> Option<ParsedTable> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    if !is_main(root, "table") {
        return None;
    }
    let name = root.attribute("name")?.trim();
    if name.is_empty() {
        return None;
    }
    let range = parse_table_range(root.attribute("ref")?)?;
    let header_rows = match root.attribute("headerRowCount") {
        Some(value) => value.trim().parse::<u32>().ok()?,
        None => 1,
    };
    let totals_rows = match root.attribute("totalsRowCount") {
        Some(value) => value.trim().parse::<u32>().ok()?,
        None => 0,
    };
    if header_rows > 1 || totals_rows > 1 || header_rows + totals_rows >= range.rows() {
        return None;
    }
    let cols_node = root.children().find(|n| is_main(*n, "tableColumns"))?;
    let mut columns = Vec::new();
    for col in cols_node.children().filter(|n| is_main(*n, "tableColumn")) {
        columns.push(column_name(col)?);
    }
    if columns.len() != usize::from(range.cols()) {
        return None;
    }
    Some(ParsedTable {
        name: name.to_string(),
        range,
        header_rows,
        totals_rows,
        columns,
    })
}

// Whether the table's filter has criteria, read as IronCalc's import reads it.
pub(crate) fn has_filters(xml: &str) -> bool {
    roxmltree::Document::parse(xml).is_ok_and(|doc| {
        doc.root_element()
            .children()
            .find(|n| is_main(*n, "autoFilter"))
            .is_some_and(|filter| {
                filter
                    .children()
                    .filter(|n| is_main(*n, "filterColumn"))
                    .any(|column| column.children().any(|n| n.is_element()))
            })
    })
}

// Each column's calculatedColumnFormula, by its offset from the table's first column, as
// written for the first data row. Array formulas are left out: typed, they would not be.
pub(crate) fn calculated_column_formulas(xml: &str) -> Vec<(u16, String)> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    let Some(cols) = doc
        .root_element()
        .children()
        .find(|n| is_main(*n, "tableColumns"))
    else {
        return Vec::new();
    };
    cols.children()
        .filter(|n| is_main(*n, "tableColumn"))
        .enumerate()
        .filter_map(|(offset, col)| {
            let node = col
                .children()
                .find(|n| is_main(*n, "calculatedColumnFormula"))?;
            if matches!(node.attribute("array"), Some("1" | "true"))
                || !node.children().all(|c| c.is_text())
            {
                return None;
            }
            let formula: String = node.children().filter_map(|c| c.text()).collect();
            let formula = decode_formula_escapes(formula.trim());
            if formula.is_empty() || formula.chars().count() > MAX_FORMULA_CHARS {
                return None;
            }
            Some((u16::try_from(offset).ok()?, formula))
        })
        .collect()
}

pub(crate) fn rewrite_table_same_sheet(
    xml: &str,
    parsed: &ParsedTable,
    new_range: Range,
    op: LineOp,
    table_sheet: &str,
    all_sheets: &[String],
) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    if !is_main(root, "table") {
        return None;
    }
    let mut edits: Vec<(ByteRange<usize>, String)> = Vec::new();
    let table_ref = find_attribute_value_range(xml, root, "ref")?;
    edits.push((table_ref, format_table_range(new_range)));

    if let Some(af) = root.children().find(|n| is_main(*n, "autoFilter")) {
        let old_af = parse_table_range(af.attribute("ref")?)?;
        let new_af = shift_auto_filter_range(old_af, parsed, new_range, op)?;
        let af_ref = find_attribute_value_range(xml, af, "ref")?;
        edits.push((af_ref, format_table_range(new_af)));
        if let Some(sort) = af.children().find(|n| is_main(*n, "sortState")) {
            edit_sort_state(xml, sort, parsed, new_range, op, &mut edits)?;
        }
    }
    if let Some(sort) = root.children().find(|n| is_main(*n, "sortState")) {
        edit_sort_state(xml, sort, parsed, new_range, op, &mut edits)?;
    }
    let formula_move = FormulaMove {
        op,
        table_sheet,
        moved_sheet: table_sheet,
        all_sheets,
        calc_anchor: calculated_column_anchor(parsed, new_range, op),
    };
    edit_column_formulas(xml, root, formula_move, &mut edits)?;
    splice_edits(xml, edits)
}

// Rewrites only cross-sheet A1 references in calculatedColumnFormula and totalsRowFormula
// when rows or columns move on another sheet. Returns None on failure, Some(None) when
// nothing changed, and Some(Some(xml)) when the table XML changed.
pub(crate) fn rewrite_table_other_sheet(
    xml: &str,
    op: LineOp,
    table_sheet: &str,
    moved_sheet: &str,
    all_sheets: &[String],
) -> Option<Option<String>> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    if !is_main(root, "table") {
        return None;
    }
    let mut edits = Vec::new();
    let formula_move = FormulaMove {
        op,
        table_sheet,
        moved_sheet,
        all_sheets,
        calc_anchor: RowAnchor::Normal,
    };
    edit_column_formulas(xml, root, formula_move, &mut edits)?;
    if edits.is_empty() {
        return Some(None);
    }
    splice_edits(xml, edits).map(Some)
}

#[derive(Clone, Copy)]
struct FormulaMove<'a> {
    op: LineOp,
    table_sheet: &'a str,
    moved_sheet: &'a str,
    all_sheets: &'a [String],
    calc_anchor: RowAnchor,
}

fn calculated_column_anchor(parsed: &ParsedTable, new_range: Range, op: LineOp) -> RowAnchor {
    if op.axis != LineAxis::Row || op.count == 0 {
        return RowAnchor::Normal;
    }
    let old_first_data = parsed.range.start.row.get() + parsed.header_rows;
    let new_first_data = new_range.start.row.get() + parsed.header_rows;
    let touches_first_data = match op.change {
        LineChange::Insert => parsed.header_rows > 0 && op.at == old_first_data,
        LineChange::Delete => {
            let del_last = op.at.saturating_add(op.count).saturating_sub(1);
            op.at <= old_first_data && del_last >= old_first_data
        }
    };
    if touches_first_data {
        RowAnchor::FirstDataRow {
            old_row: old_first_data,
            new_row: new_first_data,
        }
    } else {
        RowAnchor::Normal
    }
}

fn shift_auto_filter_range(
    old_af: Range,
    parsed: &ParsedTable,
    new_range: Range,
    op: LineOp,
) -> Option<Range> {
    let std_last_row = parsed.range.end.row.get().checked_sub(parsed.totals_rows)?;
    let same_cols =
        old_af.start.col == parsed.range.start.col && old_af.end.col == parsed.range.end.col;
    if same_cols
        && old_af.start.row == parsed.range.start.row
        && old_af.end.row.get() == std_last_row
    {
        let end_row = RowIdx::new(new_range.end.row.get().checked_sub(parsed.totals_rows)?)?;
        return Some(Range::new(
            new_range.start,
            CellPos::new(end_row, new_range.end.col),
        ));
    }
    if old_af == parsed.range {
        return Some(new_range);
    }
    shift_subrange(old_af, op)
}

fn shift_table_data_subrange(
    old: Range,
    parsed: &ParsedTable,
    new_range: Range,
    op: LineOp,
) -> Option<Range> {
    if op.axis == LineAxis::Column {
        return shift_subrange(old, op);
    }
    let old_data_first = parsed.range.start.row.get() + parsed.header_rows;
    let old_data_last = parsed.range.end.row.get().checked_sub(parsed.totals_rows)?;
    if old.start.row.get() == old_data_first
        && old.end.row.get() == old_data_last
        && old.start.col >= parsed.range.start.col
        && old.end.col <= parsed.range.end.col
    {
        let new_data_first = RowIdx::new(new_range.start.row.get() + parsed.header_rows)?;
        let new_data_last = RowIdx::new(new_range.end.row.get().checked_sub(parsed.totals_rows)?)?;
        return Some(Range::new(
            CellPos::new(new_data_first, old.start.col),
            CellPos::new(new_data_last, old.end.col),
        ));
    }
    shift_subrange(old, op)
}

fn shift_subrange(range: Range, op: LineOp) -> Option<Range> {
    match op.axis {
        LineAxis::Row => {
            let (r1, r2) = shift_span(
                range.start.row.get(),
                range.end.row.get(),
                op.at,
                op.count,
                op.change,
                MAX_ROWS,
            )?;
            Some(Range::new(
                CellPos::new(RowIdx::new(r1)?, range.start.col),
                CellPos::new(RowIdx::new(r2)?, range.end.col),
            ))
        }
        LineAxis::Column => {
            let (c1, c2) = shift_span(
                u32::from(range.start.col.get()),
                u32::from(range.end.col.get()),
                op.at,
                op.count,
                op.change,
                u32::from(MAX_COLS),
            )?;
            Some(Range::new(
                CellPos::new(range.start.row, ColIdx::new(u16::try_from(c1).ok()?)?),
                CellPos::new(range.end.row, ColIdx::new(u16::try_from(c2).ok()?)?),
            ))
        }
    }
}

fn edit_sort_state(
    xml: &str,
    sort: Node<'_, '_>,
    parsed: &ParsedTable,
    new_range: Range,
    op: LineOp,
    edits: &mut Vec<(ByteRange<usize>, String)>,
) -> Option<()> {
    let old_sort = parse_table_range(sort.attribute("ref")?)?;
    let Some(new_sort) = shift_table_data_subrange(old_sort, parsed, new_range, op) else {
        edits.push((sort.range(), String::new()));
        return Some(());
    };
    let mut local_edits = Vec::new();
    local_edits.push((
        find_attribute_value_range(xml, sort, "ref")?,
        format_table_range(new_sort),
    ));
    let mut had_conditions = false;
    let mut kept_conditions = 0usize;
    for cond in sort.children().filter(|n| is_main(*n, "sortCondition")) {
        had_conditions = true;
        let old_cond = parse_table_range(cond.attribute("ref")?)?;
        match shift_table_data_subrange(old_cond, parsed, new_range, op) {
            Some(new_cond) => {
                kept_conditions += 1;
                local_edits.push((
                    find_attribute_value_range(xml, cond, "ref")?,
                    format_table_range(new_cond),
                ));
            }
            None => local_edits.push((cond.range(), String::new())),
        }
    }
    if had_conditions && kept_conditions == 0 {
        edits.push((sort.range(), String::new()));
    } else {
        edits.extend(local_edits);
    }
    Some(())
}

fn edit_column_formulas(
    xml: &str,
    root: Node<'_, '_>,
    formula_move: FormulaMove<'_>,
    edits: &mut Vec<(ByteRange<usize>, String)>,
) -> Option<()> {
    let Some(cols) = root.children().find(|n| is_main(*n, "tableColumns")) else {
        return Some(());
    };
    for col in cols.children().filter(|n| is_main(*n, "tableColumn")) {
        for child in col.children() {
            let anchor = if is_main(child, "calculatedColumnFormula") {
                formula_move.calc_anchor
            } else if is_main(child, "totalsRowFormula") {
                RowAnchor::Normal
            } else {
                continue;
            };
            edit_formula_node(xml, child, formula_move, anchor, edits)?;
        }
    }
    Some(())
}

fn edit_formula_node(
    xml: &str,
    node: Node<'_, '_>,
    formula_move: FormulaMove<'_>,
    anchor: RowAnchor,
    edits: &mut Vec<(ByteRange<usize>, String)>,
) -> Option<()> {
    if !node.children().all(|c| c.is_text()) {
        return None;
    }
    let text_bytes: usize = node.children().filter_map(|c| c.text()).map(str::len).sum();
    if text_bytes > MAX_FORMULA_CHARS * 4 {
        return None;
    }
    let original: String = node.children().filter_map(|c| c.text()).collect();
    if original.is_empty() {
        return Some(());
    }
    let shifted = shift_formula(
        &original,
        formula_move.op,
        formula_move.table_sheet,
        formula_move.moved_sheet,
        formula_move.all_sheets,
        anchor,
    )?;
    if shifted != original {
        let inner = inner_text_range(xml, node)?;
        edits.push((inner, escape_xml_text(&shifted)));
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use zenkai_types::{LineAxis, LineChange, LineOp, Range};
    use zenkai_xlsx_reader::limits::MAX_FORMULA_CHARS;

    use super::{
        calculated_column_formulas, parse_table, rewrite_table_other_sheet,
        rewrite_table_same_sheet,
    };

    const SAMPLE_TABLE: &str = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Sales" displayName="Sales" ref="B2:D6" headerRowCount="1" totalsRowCount="1">"#,
        r#"<autoFilter ref="B2:D5"><sortState ref="B3:D5"><sortCondition ref="B3:B5"/></sortState></autoFilter>"#,
        r#"<sortState ref="B3:D5"><sortCondition ref="C3:C5"/></sortState>"#,
        r#"<tableColumns count="3">"#,
        r#"<tableColumn id="1" name="Item"/>"#,
        r#"<tableColumn id="2" name="Price"><totalsRowFormula>SUM(C3:C5)</totalsRowFormula></tableColumn>"#,
        r#"<tableColumn id="3" name="Total"><calculatedColumnFormula>IF([@Price]&lt;$G$1,[@Price]*Sheet2!$A$1,0)</calculatedColumnFormula><totalsRowFormula>SUBTOTAL(109,[Total])</totalsRowFormula></tableColumn>"#,
        r#"</tableColumns>"#,
        r#"<tableStyleInfo name="TableStyleMedium2"/>"#,
        r#"</table>"#,
    );

    #[test]
    fn rewrites_table_ref_filter_sort_state_and_formulas_on_same_sheet_move() {
        let parsed = parse_table(SAMPLE_TABLE).unwrap();
        let op = LineOp {
            axis: LineAxis::Row,
            change: LineChange::Insert,
            at: 0,
            count: 2,
        };
        let new_range = Range::parse_a1("B4:D8").unwrap();
        let sheets = vec!["Sheet1".to_string(), "Sheet2".to_string()];
        let rewritten =
            rewrite_table_same_sheet(SAMPLE_TABLE, &parsed, new_range, op, "Sheet1", &sheets)
                .unwrap();
        assert!(rewritten.contains(r#"ref="B4:D8""#));
        assert!(rewritten.contains(r#"<autoFilter ref="B4:D7">"#));
        assert!(
            rewritten
                .contains(r#"<sortState ref="B5:D7"><sortCondition ref="B5:B7"/></sortState>"#)
        );
        assert!(
            rewritten
                .contains(r#"<sortState ref="B5:D7"><sortCondition ref="C5:C7"/></sortState>"#)
        );
        assert!(rewritten.contains(r#"<totalsRowFormula>SUM(C5:C7)</totalsRowFormula>"#));
        assert!(rewritten.contains(
            r#"<calculatedColumnFormula>IF([@Price]&lt;$G$3,[@Price]*Sheet2!$A$1,0)</calculatedColumnFormula>"#
        ));
        assert!(
            rewritten.contains(r#"<totalsRowFormula>SUBTOTAL(109,[Total])</totalsRowFormula>"#)
        );
    }

    #[test]
    fn growing_before_totals_row_extends_auto_filter_and_sort_state() {
        let parsed = parse_table(SAMPLE_TABLE).unwrap();
        let op = LineOp {
            axis: LineAxis::Row,
            change: LineChange::Insert,
            at: 5,
            count: 1,
        };
        let new_range = Range::parse_a1("B2:D7").unwrap();
        let sheets = vec!["Sheet1".to_string(), "Sheet2".to_string()];
        let rewritten =
            rewrite_table_same_sheet(SAMPLE_TABLE, &parsed, new_range, op, "Sheet1", &sheets)
                .unwrap();
        assert!(rewritten.contains(r#"ref="B2:D7""#));
        assert!(rewritten.contains(r#"<autoFilter ref="B2:D6">"#));
        assert!(
            rewritten
                .contains(r#"<sortState ref="B3:D6"><sortCondition ref="B3:B6"/></sortState>"#)
        );
    }

    #[test]
    fn rewrites_only_cross_sheet_formula_references_on_other_sheet_move() {
        let op = LineOp {
            axis: LineAxis::Row,
            change: LineChange::Insert,
            at: 0,
            count: 3,
        };
        let sheets = vec!["Sheet1".to_string(), "Sheet2".to_string()];
        let rewritten = rewrite_table_other_sheet(SAMPLE_TABLE, op, "Sheet1", "Sheet2", &sheets)
            .unwrap()
            .unwrap();
        assert!(rewritten.contains(r#"ref="B2:D6""#));
        assert!(rewritten.contains(
            r#"<calculatedColumnFormula>IF([@Price]&lt;$G$1,[@Price]*Sheet2!$A$4,0)</calculatedColumnFormula>"#
        ));
        assert!(rewritten.contains(r#"<totalsRowFormula>SUM(C3:C5)</totalsRowFormula>"#));
    }

    #[test]
    fn anchors_calculated_column_formula_on_first_data_row_moves_and_drops_ambiguous() {
        let xml = concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="T" displayName="T" ref="B2:D6" headerRowCount="1" totalsRowCount="1">"#,
            r#"<tableColumns count="3">"#,
            r#"<tableColumn id="1" name="Item"/>"#,
            r#"<tableColumn id="2" name="Price"><totalsRowFormula>SUM(C3:C5)</totalsRowFormula></tableColumn>"#,
            r#"<tableColumn id="3" name="Total"><calculatedColumnFormula>C3*2+$G$1+$G$3</calculatedColumnFormula></tableColumn>"#,
            r#"</tableColumns></table>"#,
        );
        let parsed = parse_table(xml).unwrap();
        let sheets = vec!["Sheet1".to_string()];
        let insert_first = LineOp {
            axis: LineAxis::Row,
            change: LineChange::Insert,
            at: 2,
            count: 1,
        };
        let inserted = rewrite_table_same_sheet(
            xml,
            &parsed,
            Range::parse_a1("B2:D7").unwrap(),
            insert_first,
            "Sheet1",
            &sheets,
        )
        .unwrap();
        assert!(
            inserted.contains("<calculatedColumnFormula>C3*2+$G$1+$G$4</calculatedColumnFormula>")
        );
        assert!(inserted.contains("<totalsRowFormula>SUM(C4:C6)</totalsRowFormula>"));

        let delete_first = LineOp {
            axis: LineAxis::Row,
            change: LineChange::Delete,
            at: 2,
            count: 1,
        };
        let deleted = rewrite_table_same_sheet(
            xml,
            &parsed,
            Range::parse_a1("B2:D5").unwrap(),
            delete_first,
            "Sheet1",
            &sheets,
        )
        .unwrap();
        assert!(
            deleted.contains("<calculatedColumnFormula>C3*2+$G$1+#REF!</calculatedColumnFormula>")
        );

        let ambiguous = xml.replace("C3*2+$G$1+$G$3", "C2+C3");
        let parsed_amb = parse_table(&ambiguous).unwrap();
        assert!(
            rewrite_table_same_sheet(
                &ambiguous,
                &parsed_amb,
                Range::parse_a1("B2:D7").unwrap(),
                insert_first,
                "Sheet1",
                &sheets,
            )
            .is_none()
        );

        let headerless = concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="H" displayName="H" ref="B2:D5" headerRowCount="0">"#,
            r#"<tableColumns count="3">"#,
            r#"<tableColumn id="1" name="Item"/>"#,
            r#"<tableColumn id="2" name="Price"/>"#,
            r#"<tableColumn id="3" name="Total"><calculatedColumnFormula>C2*2</calculatedColumnFormula></tableColumn>"#,
            r#"</tableColumns></table>"#,
        );
        let parsed_hl = parse_table(headerless).unwrap();
        let delete_top = LineOp {
            axis: LineAxis::Row,
            change: LineChange::Delete,
            at: 0,
            count: 2,
        };
        let shifted_hl = rewrite_table_same_sheet(
            headerless,
            &parsed_hl,
            Range::parse_a1("B1:D3").unwrap(),
            delete_top,
            "Sheet1",
            &sheets,
        )
        .unwrap();
        assert!(shifted_hl.contains("<calculatedColumnFormula>C1*2</calculatedColumnFormula>"));
    }

    #[test]
    fn overlong_formula_in_table_xml_returns_none() {
        let huge = "1.".repeat(MAX_FORMULA_CHARS / 2 + 1);
        let xml = format!(
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Big" displayName="Big" ref="B2:C4" headerRowCount="1">"#,
                r#"<tableColumns count="2">"#,
                r#"<tableColumn id="1" name="A"/>"#,
                r#"<tableColumn id="2" name="B"><calculatedColumnFormula>{huge}</calculatedColumnFormula></tableColumn>"#,
                r#"</tableColumns></table>"#,
            ),
            huge = huge
        );
        let parsed = parse_table(&xml).unwrap();
        let op = LineOp {
            axis: LineAxis::Row,
            change: LineChange::Insert,
            at: 0,
            count: 1,
        };
        let sheets = vec!["Sheet1".to_string(), "Sheet2".to_string()];
        assert!(
            rewrite_table_same_sheet(
                &xml,
                &parsed,
                Range::parse_a1("B3:C5").unwrap(),
                op,
                "Sheet1",
                &sheets,
            )
            .is_none()
        );
        assert!(rewrite_table_other_sheet(&xml, op, "Sheet1", "Sheet2", &sheets).is_none());
    }

    #[test]
    fn a_calculated_column_formula_is_read_without_the_escapes_of_its_texts() {
        let xml = r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="T" ref="A1:B3"><tableColumns count="2"><tableColumn id="1" name="A"/><tableColumn id="2" name="B"><calculatedColumnFormula>T[[#This Row],[A]]&amp;"_x005F_x0041_"</calculatedColumnFormula></tableColumn></tableColumns></table>"#;
        assert_eq!(
            calculated_column_formulas(xml),
            [(1, r#"T[[#This Row],[A]]&"_x0041_""#.to_string())]
        );
    }

    #[test]
    fn reads_calculated_column_formulas_but_not_array_or_overlong_ones() {
        assert_eq!(
            calculated_column_formulas(SAMPLE_TABLE),
            vec![(2, "IF([@Price]<$G$1,[@Price]*Sheet2!$A$1,0)".to_string())]
        );
        let huge = "1+".repeat(MAX_FORMULA_CHARS) + "1";
        let xml = format!(
            concat!(
                r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" name="T" ref="A1:C3">"#,
                r#"<tableColumns count="3">"#,
                r#"<tableColumn id="1" name="A"><calculatedColumnFormula array="1">B2:B3*2</calculatedColumnFormula></tableColumn>"#,
                r#"<tableColumn id="2" name="B"><calculatedColumnFormula>{huge}</calculatedColumnFormula></tableColumn>"#,
                r#"<tableColumn id="3" name="C"><calculatedColumnFormula>T[[#This Row],[A]]+1</calculatedColumnFormula></tableColumn>"#,
                r#"</tableColumns></table>"#,
            ),
            huge = huge
        );
        assert_eq!(
            calculated_column_formulas(&xml),
            vec![(2, "T[[#This Row],[A]]+1".to_string())]
        );
    }
}

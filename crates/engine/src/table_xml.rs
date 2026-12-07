use std::ops::Range as ByteRange;

use roxmltree::Node;
use zenkai_types::{CellPos, ColIdx, LineAxis, LineOp, MAX_COLS, MAX_ROWS, Range, RowIdx};

use crate::table_formula::{shift_formula, shift_span};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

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
        columns.push(col.attribute("name")?.to_string());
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
}

fn is_main(node: Node<'_, '_>, name: &str) -> bool {
    node.is_element() && node.has_tag_name((MAIN, name))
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
    let old_data_first = parsed.range.start.row.get() + parsed.header_rows;
    let old_data_last = parsed.range.end.row.get().checked_sub(parsed.totals_rows)?;
    if old.start.row.get() == old_data_first
        && old.end.row.get() == old_data_last
        && old.start.col >= parsed.range.start.col
        && old.end.col <= parsed.range.end.col
    {
        let new_data_first = RowIdx::new(new_range.start.row.get() + parsed.header_rows)?;
        let new_data_last = RowIdx::new(new_range.end.row.get().checked_sub(parsed.totals_rows)?)?;
        let col_offset =
            i64::from(new_range.start.col.get()) - i64::from(parsed.range.start.col.get());
        let start_col =
            ColIdx::new(u16::try_from(i64::from(old.start.col.get()) + col_offset).ok()?)?;
        let end_col = ColIdx::new(u16::try_from(i64::from(old.end.col.get()) + col_offset).ok()?)?;
        return Some(Range::new(
            CellPos::new(new_data_first, start_col),
            CellPos::new(new_data_last, end_col),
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
        for child in col
            .children()
            .filter(|n| is_main(*n, "calculatedColumnFormula") || is_main(*n, "totalsRowFormula"))
        {
            edit_formula_node(xml, child, formula_move, edits)?;
        }
    }
    Some(())
}

fn edit_formula_node(
    xml: &str,
    node: Node<'_, '_>,
    formula_move: FormulaMove<'_>,
    edits: &mut Vec<(ByteRange<usize>, String)>,
) -> Option<()> {
    if !node.children().all(|c| c.is_text()) {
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
    )?;
    if shifted != original {
        let inner = inner_text_range(xml, node)?;
        edits.push((inner, escape_xml_text(&shifted)));
    }
    Some(())
}

fn escape_xml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(ch),
        }
    }
    out
}

fn find_attribute_value_range(
    xml: &str,
    node: Node<'_, '_>,
    attr_name: &str,
) -> Option<ByteRange<usize>> {
    let node_range = node.range();
    let slice = &xml[node_range.clone()];
    let bytes = slice.as_bytes();
    if bytes.first() != Some(&b'<') {
        return None;
    }
    let mut i = 1;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' && bytes[i] != b'/'
    {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' || bytes[i] == b'/' {
            return None;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let name_end = i;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) != Some(&b'=') {
            return None;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let quote = *bytes.get(i)?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let val_end = i;
        i += 1;
        if &slice[name_start..name_end] == attr_name {
            return Some((node_range.start + val_start)..(node_range.start + val_end));
        }
    }
    None
}

fn inner_text_range(xml: &str, node: Node<'_, '_>) -> Option<ByteRange<usize>> {
    let node_range = node.range();
    let slice = &xml[node_range.clone()];
    let bytes = slice.as_bytes();
    let mut i = 0;
    let mut quote = 0u8;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            if i > 0 && bytes[i - 1] == b'/' {
                return None;
            }
            let open_end = i + 1;
            let close_start = slice.rfind("</")?;
            return (open_end <= close_start)
                .then_some((node_range.start + open_end)..(node_range.start + close_start));
        }
        i += 1;
    }
    None
}

fn splice_edits(xml: &str, mut edits: Vec<(ByteRange<usize>, String)>) -> Option<String> {
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut out = String::with_capacity(xml.len());
    let mut cursor = 0;
    for (range, replacement) in edits {
        if range.start < cursor || range.end > xml.len() {
            return None;
        }
        out.push_str(&xml[cursor..range.start]);
        out.push_str(&replacement);
        cursor = range.end;
    }
    out.push_str(&xml[cursor..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use zenkai_types::{LineAxis, LineChange, LineOp, Range};

    use super::{parse_table, rewrite_table_other_sheet, rewrite_table_same_sheet};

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
}

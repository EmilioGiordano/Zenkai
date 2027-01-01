// The columns of a table when a column edit falls inside it: their names, and the parts of
// the table XML that list them.

use std::collections::HashSet;
use std::ops::Range as ByteRange;

use ironcalc::base::{LostColumns, SheetTaken};
use roxmltree::Node;
use zenkai_types::{Language, LineAxis, LineChange, LineOp, MAX_COLS, Range};

use crate::table_range::shift_index;
use crate::table_shift::SheetTables;
use crate::table_xml_edit::{
    escape_xml_text, find_attribute_value_range, inner_text_range, is_main, splice_edits,
};

// The columns of a table over `range` after `op`, `None` when they stay the same. New ones are
// named in `language`.
pub(crate) fn columns_after(
    columns: &[String],
    range: Range,
    op: LineOp,
    language: Language,
) -> Option<Vec<String>> {
    match op.change {
        LineChange::Delete => columns_left(columns, range, op),
        LineChange::Insert => {
            let at = inserted_inside(range, op)?;
            let mut after = columns.to_vec();
            after.splice(at..at, new_names(columns, op.count, language));
            Some(after)
        }
    }
}

// How many columns of a table over `range` come before those `op` inserts inside it. Inserted
// at its first column they move the table instead, as in Excel.
pub(crate) fn inserted_inside(range: Range, op: LineOp) -> Option<usize> {
    let first = u32::from(range.start.col.get());
    let last = u32::from(range.end.col.get());
    let inside = op.axis == LineAxis::Column
        && op.change == LineChange::Insert
        && op.count > 0
        && first < op.at
        && op.at <= last;
    inside
        .then(|| usize::try_from(op.at - first).ok())
        .flatten()
}

// `Column1` and so on, as Excel names them, without those a column has in any case.
pub(crate) fn new_names(columns: &[String], count: u32, language: Language) -> Vec<String> {
    let taken: HashSet<String> = columns.iter().map(|name| name.to_lowercase()).collect();
    let word = match language {
        Language::English => "Column",
        Language::Spanish => "Columna",
    };
    (1u32..)
        .map(|number| format!("{word}{number}"))
        .filter(|name| !taken.contains(&name.to_lowercase()))
        .zip(0..count)
        .map(|(name, _)| name)
        .collect()
}

fn columns_left(columns: &[String], range: Range, op: LineOp) -> Option<Vec<String>> {
    let first = u32::from(range.start.col.get());
    let last = u32::from(range.end.col.get());
    let end = op.at.saturating_add(op.count);
    let deletes = op.axis == LineAxis::Column && op.change == LineChange::Delete;
    if !deletes || op.count == 0 || op.at > last || end <= first {
        return None;
    }
    let left = (first..)
        .zip(columns)
        .filter(|(column, _)| !(op.at..end).contains(column))
        .map(|(_, name)| name.clone());
    Some(left.collect())
}

// The columns `op` deletes from the tables of the edited sheet, known before it runs.
pub(crate) fn lost_columns(state: Option<&SheetTables>, op: LineOp) -> LostColumns {
    let mut lost = LostColumns::default();
    if let Some(SheetTables::Tracked(tables)) = state {
        for table in tables {
            if let Some(left) = columns_left(&table.columns, table.range, op) {
                lost.insert(&table.name, table.columns.iter(), &left);
            }
        }
    }
    lost
}

// The XML of `table` with `#REF!` in its column formulas where they named a column of `lost`,
// `None` when it stays as it is.
pub(crate) fn formulas_without(xml: &str, table: &str, lost: &LostColumns) -> Option<String> {
    if lost.is_empty() {
        return None;
    }
    with_column_formulas(xml, |_, formula| lost.taken_out(formula, Some(table)))
}

// The XML of a table with what is left of its column formulas once `sheet` is deleted, with its
// tables, which are in `lost`, or moved, `None` when it stays as it is.
pub(crate) fn formulas_with_sheet_taken(
    xml: &str,
    sheet: &SheetTaken<'_>,
    lost: &LostColumns,
) -> Option<String> {
    with_column_formulas(xml, |_, formula| {
        let left = sheet.in_formula(formula);
        let without_tables = lost.taken_out(left.as_deref().unwrap_or(formula), None);
        without_tables.or(left)
    })
}

// Where a table part holds a formula, with the column of the table, from 0.
#[derive(Clone, Copy)]
pub(crate) enum FormulaPlace {
    Data(usize),
    Totals(usize),
}

// `changed` gives the new text of a formula, `None` for one that stays.
pub(crate) fn with_column_formulas(
    xml: &str,
    mut changed: impl FnMut(FormulaPlace, &str) -> Option<String>,
) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let mut edits = Vec::new();
    let mut columns = 0usize;
    for node in doc.root_element().descendants() {
        if is_main(node, "tableColumn") {
            columns += 1;
        }
        let column = columns.saturating_sub(1);
        let place = if is_main(node, "calculatedColumnFormula") {
            FormulaPlace::Data(column)
        } else if is_main(node, "totalsRowFormula") {
            FormulaPlace::Totals(column)
        } else {
            continue;
        };
        // `rewrite_table_same_sheet` and `rewrite_table_other_sheet` refuse such a formula.
        if !node.children().all(|child| child.is_text()) {
            continue;
        }
        let formula: String = node.children().filter_map(|child| child.text()).collect();
        if let Some(formula) = changed(place, &formula) {
            edits.push((inner_text_range(xml, node)?, escape_xml_text(&formula)));
        }
    }
    if edits.is_empty() {
        return None;
    }
    splice_edits(xml, edits)
}

// The table XML with the columns `op` leaves a table over `range`, called `names`, and the
// filters on them.
// `None` for a table whose columns something else describes too: a query or an XML map.
pub(crate) fn edit_columns(
    xml: &str,
    names: &[String],
    range: Range,
    new_range: Range,
    op: LineOp,
) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    if !matches!(root.attribute("tableType"), None | Some("worksheet")) {
        return None;
    }
    let first = u32::from(range.start.col.get());
    let new_first = u32::from(new_range.start.col.get());
    let moved = |offset: u32| {
        let column = first.checked_add(offset)?;
        shift_index(column, op.at, op.count, op.change, u32::from(MAX_COLS))
    };
    let mut edits: Vec<(ByteRange<usize>, String)> = Vec::new();
    let list = root.children().find(|n| is_main(*n, "tableColumns"))?;
    if let Some(count) = find_attribute_value_range(xml, list, "count") {
        edits.push((count, new_range.cols().to_string()));
    }
    let columns: Vec<Node<'_, '_>> = list
        .children()
        .filter(|n| is_main(*n, "tableColumn"))
        .collect();
    if let Some(at) = inserted_inside(range, op) {
        edits.push(new_columns(xml, &columns, at, names.get(at..)?, op.count)?);
    }
    for (offset, column) in (0..).zip(&columns) {
        if moved(offset).is_none() {
            edits.push((column.range(), String::new()));
        }
    }
    let filters = root
        .children()
        .filter(|n| is_main(*n, "autoFilter"))
        .flat_map(|filter| filter.children())
        .filter(|n| is_main(*n, "filterColumn"));
    for filter in filters {
        let offset = filter.attribute("colId")?.trim().parse().ok()?;
        match moved(offset) {
            Some(column) => edits.push((
                find_attribute_value_range(xml, filter, "colId")?,
                column.checked_sub(new_first)?.to_string(),
            )),
            None => edits.push((filter.range(), String::new())),
        }
    }
    splice_edits(xml, edits)
}

// The elements of `count` new columns, called as `names` starts, before the one at `at`.
fn new_columns(
    xml: &str,
    columns: &[Node<'_, '_>],
    at: usize,
    names: &[String],
    count: u32,
) -> Option<(ByteRange<usize>, String)> {
    let mut last_id = 0;
    for column in columns {
        last_id = last_id.max(column.attribute("id")?.trim().parse::<u32>().ok()?);
    }
    let first_id = last_id.checked_add(1)?;
    let start = columns.get(at)?.range().start;
    // With the prefix the file gives the namespace, if any.
    let tag = xml
        .get(start + 1..)?
        .split(|c: char| c.is_whitespace() || matches!(c, '/' | '>'))
        .next()?;
    let added = (first_id..first_id.checked_add(count)?)
        .zip(names)
        .map(|(id, name)| format!(r#"<{tag} id="{id}" name="{name}"/>"#))
        .collect();
    Some((start..start, added))
}

#[cfg(test)]
mod tests {
    use ironcalc::base::LostColumns;
    use zenkai_types::{LineAxis, LineChange, LineOp, Range};

    use super::{edit_columns, formulas_without};

    const TABLE: &str = concat!(
        r#"<x:table xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main" "#,
        r#"name="Sales" ref="B2:E5"><x:autoFilter ref="B2:E5">"#,
        r#"<x:filterColumn colId="1"><x:filters><x:filter val="1"/></x:filters></x:filterColumn>"#,
        r#"<x:filterColumn colId="3"><x:filters blank="1"/></x:filterColumn></x:autoFilter>"#,
        r#"<x:tableColumns count="4"><x:tableColumn id="1" name="A"/><x:tableColumn id="2" name="B"/>"#,
        r#"<x:tableColumn id="3" name="C"/><x:tableColumn id="4" name="D"/></x:tableColumns></x:table>"#,
    );

    fn delete(xml: &str, at: u32, count: u32, left: &str) -> Option<String> {
        let op = LineOp {
            axis: LineAxis::Column,
            change: LineChange::Delete,
            at,
            count,
        };
        let [range, left] = ["B2:E5", left].map(|range| Range::parse_a1(range).unwrap());
        edit_columns(xml, &[], range, left, op)
    }

    #[test]
    fn new_columns_take_free_ids_and_push_the_filters_after_them() {
        let [range, grown] = ["B2:E5", "B2:G5"].map(|range| Range::parse_a1(range).unwrap());
        let op = LineOp {
            axis: LineAxis::Column,
            change: LineChange::Insert,
            at: 3,
            count: 2,
        };
        let names = ["A", "B", "Column1", "Column2", "C", "D"].map(String::from);
        let edited = edit_columns(TABLE, &names, range, grown, op).unwrap();
        for held in [
            r#"<x:filterColumn colId="1">"#,
            r#"<x:filterColumn colId="5">"#,
            r#"<x:tableColumns count="6">"#,
            r#"name="B"/><x:tableColumn id="5" name="Column1"/><x:tableColumn id="6" name="Column2"/><x:tableColumn id="3""#,
        ] {
            assert!(edited.contains(held), "{held} in {edited}");
        }
        let last = TABLE.replacen(r#"id="4""#, r#"id="4294967294""#, 1);
        assert_eq!(edit_columns(&last, &names, range, grown, op), None);
    }

    #[test]
    fn filters_follow_their_columns_and_go_with_them() {
        for (at, count, left, filters, columns) in [
            (2, 1, "B2:D5", vec!["2"], vec!["A", "C", "D"]),
            (3, 1, "B2:D5", vec!["1", "2"], vec!["A", "B", "D"]),
            (0, 2, "A2:C5", vec!["0", "2"], vec!["B", "C", "D"]),
            (4, 9, "B2:D5", vec!["1"], vec!["A", "B", "C"]),
            (1, 2, "B2:C5", vec!["1"], vec!["C", "D"]),
        ] {
            let edited = delete(TABLE, at, count, left).unwrap();
            let doc = roxmltree::Document::parse(&edited).unwrap();
            let held = |element: &str, attribute: &str| -> Vec<&str> {
                doc.descendants()
                    .filter(|node| node.tag_name().name() == element)
                    .filter_map(|node| node.attribute(attribute))
                    .collect()
            };
            assert_eq!(held("filterColumn", "colId"), filters, "{count} from {at}");
            assert_eq!(held("tableColumn", "name"), columns, "{count} from {at}");
            assert_eq!(held("tableColumns", "count"), [columns.len().to_string()]);
        }
    }

    // A formula with a comment inside is left as it is, for the rewrite after it to refuse.
    #[test]
    fn a_comment_is_no_part_of_a_formula() {
        let mut lost = LostColumns::default();
        lost.insert("Sales", ["B".to_string()].iter(), &[]);
        let with = |formula: &str| {
            let formula = format!(
                "<x:calculatedColumnFormula>{formula}</x:calculatedColumnFormula></x:tableColumn>"
            );
            let named = r#"name="C"/>"#;
            TABLE.replacen(named, &format!(r#"name="C">{formula}"#), 1)
        };
        let edited = |formula: &str| formulas_without(&with(formula), "Sales", &lost);
        assert_eq!(edited("Sales[B]*2"), Some(with("#REF!*2")));
        assert_eq!(edited("Sales[A]<!--Sales[B]-->*2"), None);
        assert_eq!(edited("Sales[<!--x-->B]*2"), None);
    }

    #[test]
    fn a_table_filled_by_a_query_is_left_alone() {
        let query = TABLE.replacen(" name=", r#" tableType="queryTable" name="#, 1);
        assert_eq!(delete(&query, 2, 1, "B2:D5"), None);
    }
}

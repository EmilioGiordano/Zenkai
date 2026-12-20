// A saved formula names a table only while the file it is written into holds that table:
// Excel drops a formula that names a table it cannot find. Any other is written as the
// range it reads.

use std::collections::BTreeSet;

use ironcalc::base::expressions::parser::Node;
use ironcalc::base::expressions::parser::static_analysis::StaticResult;
use ironcalc::base::expressions::parser::structured_reference::{
    forget_structured_references, names_table,
};
use ironcalc::base::types::Workbook;

use crate::file::Unsupported;
use crate::held::Held;

// The tables of the sheets whose part still links its table parts once the save is written.
pub(crate) fn kept_tables(book: &Workbook, held: &Held) -> BTreeSet<String> {
    let linked: Vec<&str> = book
        .worksheets
        .iter()
        .enumerate()
        .filter(|(index, _)| held.links_to(*index, Unsupported::Tables))
        .map(|(_, sheet)| sheet.name.as_str())
        .collect();
    book.tables
        .iter()
        .filter(|(_, table)| linked.contains(&table.sheet_name.as_str()))
        .map(|(name, _)| name.clone())
        .collect()
}

pub(crate) fn forget_dropped_tables(
    formulas: &mut [(Node, StaticResult)],
    book: &Workbook,
    kept: &BTreeSet<String>,
) {
    if book.tables.is_empty() {
        return;
    }
    for (node, _) in formulas {
        forget_structured_references(node, &|table| kept.contains(table));
    }
}

pub(crate) fn names_any_table(
    formulas: &[(Node, StaticResult)],
    tables: &BTreeSet<String>,
) -> bool {
    formulas
        .iter()
        .any(|(node, _)| names_table(node, &|table| tables.contains(table)))
}

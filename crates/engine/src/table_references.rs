// A saved formula names a table only while the file it is written into holds that table:
// Excel drops a formula that names a table it cannot find. Any other is written as the
// range it reads.

use std::collections::{BTreeSet, HashMap, HashSet};

use ironcalc::base::expressions::parser::Node;
use ironcalc::base::expressions::parser::static_analysis::StaticResult;
use ironcalc::base::expressions::parser::structured_reference::{
    forget_structured_references, names_table,
};
use ironcalc::base::types::Workbook;

use crate::file::Unsupported;
use crate::held::Held;
use crate::sheet_settings::Carried;
use crate::table_shift::SheetTables;

// What a file holds of the tables of a sheet it links to table parts.
enum TablesInFile {
    // Which ones is not known.
    Every,
    // By name in lowercase, as table names are matched without case.
    Named(HashSet<String>),
}

impl TablesInFile {
    // `left` are the table relationships in the file, when a save left some out.
    fn of(tables: Option<&SheetTables>, left: Option<&BTreeSet<String>>) -> TablesInFile {
        let Some(SheetTables::Tracked(tables)) = tables else {
            return TablesInFile::Every;
        };
        let in_file = tables
            .iter()
            .filter(|table| left.is_none_or(|ids| ids.contains(&table.rel_id)));
        TablesInFile::Named(in_file.map(|table| table.name.to_lowercase()).collect())
    }

    fn holds(&self, table: &str) -> bool {
        match self {
            TablesInFile::Every => true,
            TablesInFile::Named(names) => names.contains(&table.to_lowercase()),
        }
    }
}

// The tables of the workbook that a file holds too. `held` and `kept_table_rels` tell of the file,
// as `Contents` keeps them: a table an undo brought back after a save left it out is not there.
pub(crate) fn kept_tables(
    book: &Workbook,
    carried: &Carried,
    held: &Held,
    kept_table_rels: &[Option<BTreeSet<String>>],
) -> BTreeSet<String> {
    let linked: HashMap<&str, TablesInFile> = book
        .worksheets
        .iter()
        .enumerate()
        .filter(|(index, _)| held.links_to(*index, Unsupported::Tables))
        .map(|(index, sheet)| {
            let left = kept_table_rels.get(index).and_then(Option::as_ref);
            let tables = carried.sheet_tables(sheet.sheet_id);
            (sheet.name.as_str(), TablesInFile::of(tables, left))
        })
        .collect();
    book.tables
        .iter()
        .filter(|(_, table)| {
            linked
                .get(table.sheet_name.as_str())
                .is_some_and(|linked| linked.holds(&table.name))
        })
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use zenkai_types::Range;

    use super::TablesInFile;
    use crate::table_shift::{CarriedTable, SheetTables};

    fn table(name: &str, rel_id: &str) -> CarriedTable {
        CarriedTable {
            rel_id: rel_id.to_string(),
            part: format!("xl/tables/{name}.xml"),
            name: name.to_string(),
            range: Range::parse_a1("A1:B4").unwrap(),
            header_rows: 1,
            totals_rows: 0,
            columns: Vec::new(),
            xml: Arc::from(""),
            digest: 0,
            behind: false,
        }
    }

    #[test]
    fn a_file_holds_the_tables_whose_relationships_are_left() {
        let tables = SheetTables::Tracked(vec![table("First", "rId1"), table("Second", "rId2")]);
        let left = BTreeSet::from(["rId1".to_string()]);
        let pruned = TablesInFile::of(Some(&tables), Some(&left));
        assert!(pruned.holds("First") && pruned.holds("FIRST"));
        assert!(!pruned.holds("Second"));
        let as_read = TablesInFile::of(Some(&tables), None);
        assert!(as_read.holds("First") && as_read.holds("Second"));
        assert!(!as_read.holds("Dropped"));
    }

    #[test]
    fn tables_known_only_as_a_group_are_all_held_while_the_sheet_links_some() {
        let unmanaged = SheetTables::Unmanaged {
            dropped_by_move: false,
        };
        let left = BTreeSet::new();
        for tables in [Some(&unmanaged), None] {
            for left in [Some(&left), None] {
                assert!(TablesInFile::of(tables, left).holds("Any"));
            }
        }
    }
}

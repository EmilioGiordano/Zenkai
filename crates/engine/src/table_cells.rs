// A table part names another table only while the file holds it. The column formulas and totals
// that read one it lacks are written with its cells, as a formula in the same place would be.

use std::collections::{BTreeSet, HashMap};

use ironcalc::base::LostColumns;
use ironcalc::base::expressions::parser::stringify::to_excel_string;
use ironcalc::base::expressions::parser::structured_reference::{
    any_node, columns_named, forget_structured_references, names_table,
};
use ironcalc::base::expressions::parser::{Node, Parser, new_parser_english};
use ironcalc::base::expressions::types::CellReferenceRC;
use ironcalc::base::types::{Table, Workbook};
use zenkai_xlsx_reader::limits::check_formula_text;

use crate::table_columns::{FormulaPlace, with_column_formulas};
use crate::table_shift::{CarriedTable, SheetTables};
use crate::table_xml::{format_table_range, has_filters};

// The tables of the workbook with the cells they cover while its sheets have `tables`, without
// those a row or column edit dropped.
pub(crate) fn defined_tables(
    book: &Workbook,
    tables: &HashMap<u32, SheetTables>,
) -> HashMap<String, Table> {
    let mut sheet_by_name = HashMap::with_capacity(book.worksheets.len());
    let mut tracked_by_name = HashMap::new();
    for sheet in &book.worksheets {
        sheet_by_name.insert(sheet.name.to_ascii_lowercase(), sheet.sheet_id);
        if let Some(SheetTables::Tracked(list)) = tables.get(&sheet.sheet_id) {
            for table in list {
                tracked_by_name.insert(table.name.to_ascii_lowercase(), (&sheet.name, table));
            }
        }
    }
    let mut defined = HashMap::new();
    for (key, orig) in &book.tables {
        if let Some((sheet, tracked)) = tracked_by_name.get(&orig.name.to_ascii_lowercase()) {
            let updated = Table {
                sheet_name: (*sheet).clone(),
                reference: format_table_range(tracked.range),
                columns: columns_named(&orig.columns, &tracked.columns),
                // A deleted column takes its criteria with it.
                has_filters: orig.has_filters && has_filters(&tracked.xml),
                ..orig.clone()
            };
            defined.insert(key.clone(), updated);
            continue;
        }
        let owner = sheet_by_name.get(&orig.sheet_name.to_ascii_lowercase());
        match owner.map(|id| tables.get(id)) {
            Some(Some(SheetTables::Unmanaged {
                dropped_by_move: false,
            })) => {
                defined.insert(key.clone(), orig.clone());
            }
            // A row or column edit dropped it.
            Some(Some(SheetTables::Tracked(_) | SheetTables::Unmanaged { .. })) => {}
            // No sheet holds the table any more: its sheet was deleted, maybe for a new
            // one that took its name. Deliberate: known under no sheet, formulas naming it
            // read #REF! as in Excel, and the new sheet does not inherit it.
            Some(None) | None => {
                let orphan = Table {
                    sheet_name: String::new(),
                    ..orig.clone()
                };
                defined.insert(key.clone(), orphan);
            }
        }
    }
    defined
}

// Writes the tables `gone` as the cells they cover in `defined`.
pub(crate) struct TablesAsCells<'g> {
    parser: Parser<'static>,
    gone: &'g BTreeSet<String>,
    lost: LostColumns,
}

impl<'g> TablesAsCells<'g> {
    pub(crate) fn new(
        book: &Workbook,
        defined: HashMap<String, Table>,
        gone: &'g BTreeSet<String>,
    ) -> TablesAsCells<'g> {
        let mut lost = LostColumns::default();
        for table in gone {
            lost.insert_table(table);
        }
        let sheets = book.worksheets.iter().map(|sheet| sheet.get_name());
        TablesAsCells {
            parser: new_parser_english(
                sheets.collect(),
                book.get_defined_names_with_scope(),
                defined,
            ),
            gone,
            lost,
        }
    }

    // The XML of `table`, which is on `sheet`, `None` when its formulas name none of the tables.
    pub(crate) fn in_formulas_of(&mut self, table: &CarriedTable, sheet: &str) -> Option<String> {
        if self.gone.is_empty() {
            return None;
        }
        let first_row = table.range.start.row.get();
        let first_column = i32::from(table.range.start.col.get()) + 1;
        with_column_formulas(&table.xml, |place, formula| {
            // Also what is left of a formula that cannot be read.
            let without = self.lost.taken_out(formula, None)?;
            let (row, column) = match place {
                FormulaPlace::Data(column) => (first_row + table.header_rows, column),
                FormulaPlace::Totals(column) => (table.range.end.row.get(), column),
            };
            let context = CellReferenceRC {
                sheet: sheet.to_string(),
                row: i32::try_from(row).ok()?.checked_add(1)?,
                column: first_column.checked_add(i32::try_from(column).ok()?)?,
            };
            match self.as_cells(formula, &context) {
                Read::AsCells(text) => Some(text),
                Read::NamesNone => None,
                Read::Unreadable => Some(without),
            }
        })
    }

    fn as_cells(&mut self, formula: &str, context: &CellReferenceRC) -> Read {
        // Checked before parsing: the parser recurses once per level of nesting.
        if check_formula_text(formula).is_err() {
            return Read::Unreadable;
        }
        let mut node = self.parser.parse(formula, context);
        if any_node(&node, &|node| matches!(node, Node::ParseErrorKind { .. })) {
            return Read::Unreadable;
        }
        if !names_table(&node, &|table| self.gone.contains(table)) {
            return Read::NamesNone;
        }
        forget_structured_references(&mut node, &|table| !self.gone.contains(table));
        let text = to_excel_string(&node, context);
        match check_formula_text(&text) {
            Ok(()) => Read::AsCells(text),
            Err(_) => Read::Unreadable,
        }
    }
}

enum Read {
    AsCells(String),
    // The text of a table is there, as a variable of a LET.
    NamesNone,
    Unreadable,
}

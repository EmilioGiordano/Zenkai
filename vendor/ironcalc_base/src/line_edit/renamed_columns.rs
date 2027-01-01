//! New names for the columns of a table, which everything that reads them by name follows.

use bitcode::{Decode, Encode};

use super::{LostColumns, LostName};
use crate::expressions::parser::stringify::to_rc_format;
use crate::expressions::parser::structured_reference::{
    change_leaves, escape_column, names_table, StructuredReference,
};
use crate::expressions::parser::Node;
use crate::expressions::token::TableReference;
use crate::expressions::utils::decode_xlsx_escapes;
use crate::model::Model;
use crate::sheet_references::SheetLosses;

/// The columns of a table that take another name, all at once: one may take the name that
/// another leaves. Names are matched without case, as Excel does.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct ColumnRenames {
    table: String,
    // Each name with the one it gets.
    names: Vec<(String, String)>,
}

impl ColumnRenames {
    /// `names` holds each old name with the new one.
    pub fn new(table: &str, names: Vec<(String, String)>) -> ColumnRenames {
        ColumnRenames {
            table: table.to_string(),
            names,
        }
    }

    /// Whether these are columns of the table called `name`.
    pub fn is_of(&self, name: &str) -> bool {
        self.table.to_lowercase() == name.to_lowercase()
    }

    /// The new name of `column`, `None` when it keeps the one it has.
    pub fn new_name(&self, column: &str) -> Option<&String> {
        let column = column.to_lowercase();
        self.names
            .iter()
            .find(|(old, _)| old.to_lowercase() == column)
            .map(|(_, new)| new)
    }

    /// The same with each new name as `write` gives it, for the formulas of a file, which hold
    /// some characters escaped.
    pub fn written_as(&self, write: impl Fn(&str) -> String) -> ColumnRenames {
        let names = self.names.iter();
        ColumnRenames {
            table: self.table.clone(),
            names: names.map(|(old, new)| (old.clone(), write(new))).collect(),
        }
    }

    pub(crate) fn opposite(&self) -> ColumnRenames {
        let names = self.names.iter();
        ColumnRenames {
            table: self.table.clone(),
            names: names.map(|(old, new)| (new.clone(), old.clone())).collect(),
        }
    }

    pub(crate) fn parts(&self) -> (&String, &Vec<(String, String)>) {
        (&self.table, &self.names)
    }

    /// The text of a formula with the new names, `None` when it names none of the columns.
    /// Brackets without a table name, as the formulas of a table can hold, read `own_table`.
    pub fn in_formula(&self, formula: &str, own_table: Option<&str>) -> Option<String> {
        let mut renamed = LostColumns::default();
        renamed.insert(&self.table, self.names.iter().map(|(old, _)| old), &[]);
        renamed.rewritten(formula, own_table, &mut |reference, _| {
            self.in_reference(reference)
        })
    }

    // The text of a structured reference, such as `Sales[[#This Row],[Qty]]`.
    fn in_reference(&self, reference: &str) -> String {
        let Some((table, brackets)) = reference.split_once('[') else {
            return reference.to_string();
        };
        let inside = brackets.strip_suffix(']').unwrap_or(brackets);
        if !holds_brackets(inside) {
            // A file writes `Sales[@x]` for the column called `@x`.
            if inside.starts_with('@') {
                if let Some(new) = self.in_brackets(inside) {
                    return match new.trim() == new {
                        true => format!("{table}[{new}]"),
                        false => format!("{table}[[{new}]]"),
                    };
                }
            }
            let (row, column) = match inside.strip_prefix('@') {
                Some(column) => ("@", column),
                None => ("", inside),
            };
            return match self.in_brackets(column) {
                // `[@Name]` reads only a name without special characters, and a name that
                // starts or ends with a space needs its own brackets too.
                Some(new) if !row.is_empty() || new.trim() != new => {
                    format!("{table}[{row}[{new}]]")
                }
                Some(new) => format!("{table}[{new}]"),
                None => reference.to_string(),
            };
        }
        let mut renamed = format!("{table}[");
        let mut item: Option<String> = None;
        let mut chars = inside.chars();
        while let Some(c) = chars.next() {
            match (c, &mut item) {
                ('[', None) => item = Some(String::new()),
                (']', Some(held)) => {
                    let held = std::mem::take(held);
                    let named = self.in_brackets(&held).unwrap_or(held);
                    renamed.push_str(&format!("[{named}]"));
                    item = None;
                }
                ('\'', Some(held)) => {
                    held.push(c);
                    held.extend(chars.next());
                }
                (_, Some(held)) => held.push(c),
                (_, None) => renamed.push(c),
            }
        }
        renamed.push(']');
        renamed
    }

    // `held` is what a pair of brackets holds: a column as a formula writes it, or an item such
    // as `#Totals`.
    fn in_brackets(&self, held: &str) -> Option<String> {
        if held.starts_with('#') {
            return None;
        }
        let mut column = String::with_capacity(held.len());
        let mut chars = held.chars();
        while let Some(c) = chars.next() {
            match c {
                '\'' => column.extend(chars.next()),
                _ => column.push(c),
            }
        }
        let new = self
            .new_name(&column)
            .or_else(|| self.new_name(&decode_xlsx_escapes(&column)))?;
        Some(escape_column(new))
    }

    // The stored form of a parsed formula with the new names, `None` when it stays.
    fn in_node(&self, node: &Node) -> Option<String> {
        if let Node::ParseErrorKind { formula, .. } = node {
            return self.in_formula(formula, None);
        }
        if !names_table(node, &|table| self.is_of(table)) {
            return None;
        }
        let mut renamed = node.clone();
        let mut changed = false;
        change_leaves(&mut renamed, &mut |leaf| {
            if let Node::ReferenceKind {
                structured: Some(reference),
                ..
            }
            | Node::RangeKind {
                structured: Some(reference),
                ..
            }
            | Node::WrongRangeKind {
                structured: Some(reference),
                ..
            } = leaf
            {
                changed |= self.rename_in(reference);
            }
        });
        changed.then(|| to_rc_format(&renamed))
    }

    fn rename_in(&self, reference: &mut StructuredReference) -> bool {
        if !self.is_of(&reference.table_name) {
            return false;
        }
        let columns = match &mut reference.table_reference {
            None => return false,
            Some(TableReference::ColumnReference(column)) => vec![column],
            Some(TableReference::RangeReference((first, last))) => vec![first, last],
        };
        let mut changed = false;
        for column in columns {
            if let Some(new) = self.new_name(column) {
                column.clone_from(new);
                changed = true;
            }
        }
        changed
    }
}

fn holds_brackets(inside: &str) -> bool {
    let mut chars = inside.chars();
    while let Some(c) = chars.next() {
        match c {
            '[' => return true,
            '\'' => {
                chars.next();
            }
            _ => {}
        }
    }
    false
}

impl Model<'_> {
    /// Gives columns of a table of the parser new names in the formulas of the cells and in the
    /// defined names, and returns what it wrote over. The caller evaluates.
    pub(crate) fn rename_table_columns(&mut self, renames: &ColumnRenames) -> SheetLosses {
        let formulas = self.rewrite_formulas(&|node| renames.in_node(node));
        let mut names = Vec::new();
        for (place, name) in (0u32..).zip(&mut self.workbook.defined_names) {
            if let Some(formula) = renames.in_formula(&name.formula, None) {
                names.push(LostName::new(place, name));
                name.formula = formula;
            }
        }
        self.name_parser_columns(renames);
        SheetLosses {
            formulas,
            names,
            ..SheetLosses::default()
        }
    }

    /// Undoes [`Model::rename_table_columns`].
    pub(crate) fn restore_table_columns(
        &mut self,
        renames: &ColumnRenames,
        losses: &SheetLosses,
    ) -> Result<(), String> {
        self.put_references_back(losses)?;
        self.name_parser_columns(&renames.opposite());
        Ok(())
    }

    // Every formula is parsed again, as the cells may hold new ones.
    fn name_parser_columns(&mut self, renames: &ColumnRenames) {
        let mut tables = self.parser.tables().clone();
        for table in tables.values_mut() {
            if !renames.is_of(&table.name) {
                continue;
            }
            for column in &mut table.columns {
                if let Some(new) = renames.new_name(&column.name) {
                    column.name.clone_from(new);
                }
            }
        }
        self.parser.set_tables(tables);
        self.reload_names();
        self.parsed_formulas = Vec::new();
        self.parse_formulas();
        self.dependencies = None;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn renames(names: &[(&str, &str)]) -> ColumnRenames {
        let owned = |(old, new): &(&str, &str)| (old.to_string(), new.to_string());
        ColumnRenames::new("Sales", names.iter().map(owned).collect())
    }

    #[test]
    fn a_formula_names_the_column_as_excel_writes_it() {
        for (new, formula, renamed) in [
            ("Amount", "SUM(Sales[Qty])", "SUM(Sales[Amount])"),
            ("Amount", "SUM(sales[qty])", "SUM(sales[Amount])"),
            (
                "Amount",
                "Sales[[#This Row],[Qty]]*2",
                "Sales[[#This Row],[Amount]]*2",
            ),
            (
                "Amount",
                "SUM(Sales[[Qty]:[Tax]],Sales[Tax])",
                "SUM(Sales[[Amount]:[Tax]],Sales[Tax])",
            ),
            (" a ", "Sales[Qty]", "Sales[[ a ]]"),
            ("a]b", "Sales[Qty]", "Sales[a']b]"),
            ("50%", "Sales[@Qty]", "Sales[@[50%]]"),
            ("50%", "Sales[@[Qty]]", "Sales[@[50%]]"),
            ("Amount", "Data!Sales[Qty]", "Data!Sales[Amount]"),
            (
                "Amount",
                "\"Sales[Qty]\"&Sales[Qty]",
                "\"Sales[Qty]\"&Sales[Amount]",
            ),
        ] {
            let found = renames(&[("Qty", new)]).in_formula(formula, None);
            assert_eq!(found.as_deref(), Some(renamed), "{formula}");
        }
    }

    #[test]
    fn a_name_with_special_characters_is_found() {
        let renamed = renames(&[("it's [x]", "Plain")]);
        let found = renamed.in_formula("SUM(Sales[it''s '[x']])", None);
        assert_eq!(found.as_deref(), Some("SUM(Sales[Plain])"));
    }

    #[test]
    fn a_name_the_formula_escapes_as_a_file_does_is_found() {
        let renamed = renames(&[("a\nb", "Plain"), ("a_x000a_c", "Other")]);
        let found = renamed.in_formula("Sales[a_x000a_b]+Sales[[a_x005F_x000a_c]]", None);
        assert_eq!(found.as_deref(), Some("Sales[Plain]+Sales[[Other]]"));
    }

    #[test]
    fn a_name_with_an_at_sign_is_told_from_the_row_of_the_formula() {
        let renamed = renames(&[("@x", "Plain"), ("y", "@y")]);
        for (formula, after) in [
            ("Sales[@x]", "Sales[Plain]"),
            ("Sales[[#This Row],[@x]]", "Sales[[#This Row],[Plain]]"),
            ("Sales['@x]", "Sales[Plain]"),
            ("Sales[y]", "Sales[@y]"),
            ("Sales[@y]", "Sales[@[@y]]"),
        ] {
            let found = renamed.in_formula(formula, None);
            assert_eq!(found.as_deref(), Some(after), "{formula}");
        }
    }

    #[test]
    fn other_tables_and_other_columns_keep_their_names() {
        let renamed = renames(&[("Qty", "Amount")]);
        for formula in [
            "Stock[Qty]",
            "Sales[Quantity]",
            "Sales[#Totals]",
            "[1]!Sales[Qty]",
            "Qty",
            "[Qty]",
        ] {
            assert_eq!(renamed.in_formula(formula, None), None, "{formula}");
        }
        let own = renamed.in_formula("[Qty]*2", Some("Sales"));
        assert_eq!(own.as_deref(), Some("[Amount]*2"));
    }

    #[test]
    fn two_columns_change_at_once() {
        let renamed = renames(&[("Qty", "Twice"), ("Twice", "Twice2")]);
        let formula = "Sales[Qty]+Sales[Twice]";
        let after = renamed.in_formula(formula, None).unwrap();
        assert_eq!(after, "Sales[Twice]+Sales[Twice2]");
        let back = renamed.opposite().in_formula(&after, None);
        assert_eq!(back.as_deref(), Some(formula));
    }

    // A column may take the name of a special item, which only its escape tells apart.
    #[test]
    fn a_column_called_as_an_item_is_escaped() {
        let renamed = renames(&[("Qty", "#Totals")]);
        let after = renamed.in_formula("Sales[Qty]", None).unwrap();
        assert_eq!(after, "Sales['#Totals]");
        let back = renamed.opposite().in_formula(&after, None);
        assert_eq!(back.as_deref(), Some("Sales[Qty]"));
    }
}

//! The columns an edit takes from tables, taken out of the formulas kept as text: defined
//! names, and the formulas a table part holds for its columns.

use std::collections::HashSet;

use super::name_text::{bracketed, is_in_word, quoted, word, LOST};

#[derive(Default)]
pub struct LostColumns {
    // Each table in lowercase with the names it lost, in lowercase too.
    tables: Vec<(String, HashSet<String>)>,
}

impl LostColumns {
    /// Records which of the `columns` of `table` are not in `left`.
    pub fn insert<'a>(
        &mut self,
        table: &str,
        columns: impl Iterator<Item = &'a String>,
        left: &[String],
    ) {
        let left: HashSet<&String> = left.iter().collect();
        let lost: HashSet<String> = columns
            .filter(|column| !left.contains(column))
            .map(|column| column.to_lowercase())
            .collect();
        if !lost.is_empty() {
            self.tables.push((table.to_lowercase(), lost));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }

    /// The formula with `#REF!` in place of every structured reference that names a lost
    /// column, `None` when none does. Brackets without a table name, as the formulas of a
    /// table can hold, read `own_table`.
    pub fn taken_out(&self, formula: &str, own_table: Option<&str>) -> Option<String> {
        if self.is_empty() || !formula.contains('[') {
            return None;
        }
        let mut left = String::new();
        let mut copied = 0;
        let mut at = 0;
        while let Some(c) = formula[at..].chars().next() {
            let rest = &formula[at..];
            let table = word(rest);
            let brackets = &rest[table.len()..];
            if !brackets.starts_with('[') {
                at += match c {
                    '"' | '\'' => quoted(rest, c)?,
                    _ => table.len().max(c.len_utf8()),
                };
                continue;
            }
            let end = at + table.len() + bracketed(brackets)?;
            // `[1]Sheet1!A1` reads another workbook.
            let external = formula[end..].starts_with(|c| c == '!' || is_in_word(c));
            let named = if table.is_empty() {
                own_table
            } else {
                Some(table)
            };
            let inside = &formula[at + table.len() + 1..end - 1];
            if !external && named.is_some_and(|table| self.takes(table, inside)) {
                left.push_str(&formula[copied..at]);
                left.push_str(LOST);
                copied = end;
            }
            at = end;
        }
        if copied == 0 {
            return None;
        }
        left.push_str(&formula[copied..]);
        Some(left)
    }

    fn takes(&self, table: &str, inside: &str) -> bool {
        let table = table.to_lowercase();
        self.tables
            .iter()
            .filter(|(lost_from, _)| *lost_from == table)
            .any(|(_, lost)| columns_in(inside).iter().any(|name| lost.contains(name)))
    }
}

// The columns and the special items such as `#Totals` that the brackets of a structured
// reference hold, in lowercase.
fn columns_in(inside: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut item = String::new();
    let mut chars = inside.chars();
    while let Some(c) = chars.next() {
        match c {
            '[' => item.clear(),
            ']' => items.push(std::mem::take(&mut item).to_lowercase()),
            '\'' => item.extend(chars.next()),
            _ => item.push(c),
        }
    }
    if items.is_empty() {
        // `Sales[Price]`, or `Sales[@Price]` for the formula's own row.
        items.push(item.strip_prefix('@').unwrap_or(&item).to_lowercase());
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_naming_a_lost_column_become_errors() {
        let names =
            |names: &[&str]| -> Vec<String> { names.iter().map(|name| name.to_string()).collect() };
        let mut lost = LostColumns::default();
        let columns = names(&["Item", "Unit Price", "A]b", "1"]);
        lost.insert("Sales", columns.iter(), &names(&["Item", "Column1"]));
        for (before, after) in [
            ("Sales[Unit Price]", "#REF!"),
            ("SUM(sales[[Item]:[unit price]])*2", "SUM(#REF!)*2"),
            ("Sales[[#Totals],[Unit Price]]", "#REF!"),
            ("Sales[@[Unit Price]]+Sales[Item]", "#REF!+Sales[Item]"),
            (
                "SUM(Sales[A']b],Sales[Item],Sales[1])",
                "SUM(#REF!,Sales[Item],#REF!)",
            ),
            ("[@Unit Price]*$G$1", "#REF!*$G$1"),
        ] {
            assert_eq!(
                lost.taken_out(before, Some("Sales")).as_deref(),
                Some(after),
                "{before}"
            );
        }
        for kept in [
            "Sales[Item]",
            "Sales[]",
            "Sales[#Totals]",
            "Other[Unit Price]",
            "[1]Data!$A$1",
            "\"Sales[Unit Price]\"",
            "'Sales[1]'!A1",
            "Sales[Unit Price",
            "SUM($A$1:$B$2)",
        ] {
            assert_eq!(lost.taken_out(kept, Some("Sales")), None, "{kept}");
        }
        assert_eq!(lost.taken_out("[Unit Price]", None), None);
    }

    // `'` tells a column whose name starts with `#` or `@` from the item or the row marker.
    #[test]
    fn an_escaped_first_character_belongs_to_the_column_name() {
        let mut lost = LostColumns::default();
        let columns = ["#Totals", "@x", "y"].map(String::from);
        lost.insert("Sales", columns.iter(), &[]);
        for gone in [
            "Sales['#Totals]",
            "Sales[[#All],['#Totals]]",
            "Sales['@x]",
            "Sales[@y]",
        ] {
            assert_eq!(
                lost.taken_out(gone, None).as_deref(),
                Some("#REF!"),
                "{gone}"
            );
        }
        for kept in ["Sales[#Totals]", "Sales[[#Totals],[Item]]", "Sales[@x]"] {
            assert_eq!(lost.taken_out(kept, None), None, "{kept}");
        }
    }
}

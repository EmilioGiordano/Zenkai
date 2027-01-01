//! The columns an edit takes from tables, and the tables that go with their sheet, taken out of
//! the formulas kept as text: defined names, and the formulas a table part holds for its columns.

use std::collections::HashSet;

use crate::expressions::utils::decode_xlsx_escapes;

use super::name_text::{
    bracketed, error_literal, is_in_word, is_of_another_workbook, quoted, word, LOST,
};

#[derive(Default)]
pub struct LostColumns {
    // Each table in lowercase with the names it lost, in lowercase too.
    tables: Vec<(String, HashSet<String>)>,
    // The tables that are gone whole, in lowercase.
    gone: HashSet<String>,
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

    /// Records a table that is gone with all its columns.
    pub fn insert_table(&mut self, table: &str) {
        self.gone.insert(table.to_lowercase());
    }

    pub fn is_empty(&self) -> bool {
        self.tables.is_empty() && self.gone.is_empty()
    }

    /// The formula with `#REF!` in place of every structured reference that names a lost
    /// column or table, `None` when none does. Brackets without a table name, as the formulas of a
    /// table can hold, read `own_table`.
    pub fn taken_out(&self, formula: &str, own_table: Option<&str>) -> Option<String> {
        self.replaced(formula, own_table, &mut |_| LOST.to_string())
    }

    /// As [`LostColumns::taken_out`], with what `write` gives for the text of each reference. One
    /// that names a sheet before the table is a `#REF!`.
    pub fn replaced(
        &self,
        formula: &str,
        own_table: Option<&str>,
        write: &mut dyn FnMut(&str) -> String,
    ) -> Option<String> {
        self.rewritten(formula, own_table, &mut |reference, after_sheet| {
            if after_sheet {
                LOST.to_string()
            } else {
                write(reference)
            }
        })
    }

    // `write` is also told whether the formula names a sheet before the reference.
    pub(super) fn rewritten(
        &self,
        formula: &str,
        own_table: Option<&str>,
        write: &mut dyn FnMut(&str, bool) -> String,
    ) -> Option<String> {
        if self.is_empty() || self.gone.is_empty() && !formula.contains('[') {
            return None;
        }
        let mut left = String::new();
        let mut copied = 0;
        let mut at = 0;
        // `[1]!Sales[Price]` and `'[1]Data'!Sales` name a table of another workbook.
        let mut in_other_book = false;
        while let Some(c) = formula[at..].chars().next() {
            let rest = &formula[at..];
            let table = word(rest);
            let brackets = &rest[table.len()..];
            let (end, is_lost) = if brackets.starts_with('[') {
                let end = at + table.len() + bracketed(brackets)?;
                // `[1]Sheet1!A1` reads another workbook.
                let external =
                    in_other_book || formula[end..].starts_with(|c| c == '!' || is_in_word(c));
                let named = if table.is_empty() {
                    own_table
                } else {
                    Some(table)
                };
                let inside = &formula[at + table.len() + 1..end - 1];
                (
                    end,
                    !external && named.is_some_and(|table| self.takes(table, inside)),
                )
            } else {
                let length = match c {
                    '"' | '\'' => quoted(rest, c)?,
                    '#' => error_literal(rest).max(1),
                    _ => table.len().max(c.len_utf8()),
                };
                // `Tax:Tax` is a range of columns, and `Tax!A1` a cell of a sheet.
                let alone = !table.is_empty()
                    && !in_other_book
                    && !formula[..at].ends_with(['!', ':'])
                    && !brackets.starts_with(['!', '(', ':']);
                (
                    at + length,
                    alone && self.gone.contains(&table.to_lowercase()),
                )
            };
            if is_lost {
                left.push_str(&formula[copied..at]);
                left.push_str(&write(&formula[at..end], formula[..at].ends_with('!')));
                copied = end;
            }
            in_other_book = match c {
                '[' => true,
                '\'' => is_of_another_workbook(&formula[at..end]),
                '!' => in_other_book,
                _ => in_other_book && end == at + table.len(),
            };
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
        self.gone.contains(&table)
            || self
                .tables
                .iter()
                .filter(|(lost_from, _)| *lost_from == table)
                .any(|(_, lost)| {
                    columns_in(inside).iter().any(|name| {
                        lost.contains(name)
                            || lost.contains(&decode_xlsx_escapes(name).to_lowercase())
                    })
                })
    }
}

// The columns that the brackets of a structured reference name, in lowercase, without the
// special items such as `#Totals`.
fn columns_in(inside: &str) -> Vec<String> {
    let mut columns = Vec::new();
    let mut item = String::new();
    let mut is_column = true;
    let mut nested = false;
    let mut chars = inside.chars();
    while let Some(c) = chars.next() {
        match c {
            '[' => {
                item.clear();
                is_column = true;
                nested = true;
            }
            ']' => {
                let column = std::mem::take(&mut item);
                if is_column {
                    columns.push(column.to_lowercase());
                }
            }
            '\'' => item.extend(chars.next()),
            '#' if item.is_empty() => is_column = false,
            // `Sales[@Price]` reads the formula's own row.
            '@' if item.is_empty() && !nested => {}
            _ => item.push(c),
        }
    }
    if !nested && is_column {
        let column = item.to_lowercase();
        // Or the column called `@Price`, as a file writes it.
        if inside.starts_with('@') {
            columns.push(format!("@{column}"));
        }
        columns.push(column);
    }
    columns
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
            ("Data!Sales[Unit Price]", "Data!#REF!"),
            ("'My data'!Sales[Unit Price]", "'My data'!#REF!"),
            ("[@Item]*Sales[Unit Price]", "[@Item]*#REF!"),
        ] {
            assert_eq!(
                lost.taken_out(before, Some("Sales")).as_deref(),
                Some(after),
                "{before}"
            );
        }
        let mut escaped = LostColumns::default();
        escaped.insert("Sales", names(&["a\nb"]).iter(), &[]);
        let taken_out = escaped.taken_out("Sales[a_x000a_b]+Sales[a\nb]+Sales[a b]", None);
        assert_eq!(taken_out.as_deref(), Some("#REF!+#REF!+Sales[a b]"));
        for kept in [
            "Sales[Item]",
            "Sales[]",
            "Sales[#Totals]",
            "Other[Unit Price]",
            "[1]Data!$A$1",
            "[1]!Sales[Unit Price]",
            "[1]Data!Sales[Unit Price]",
            "'[1]My data'!Sales[Unit Price]",
            "\"Sales[Unit Price]\"",
            "'Sales[1]'!A1",
            "Sales[Unit Price",
            "📈Sales[Unit Price]",
            "SUM($A$1:$B$2)",
        ] {
            assert_eq!(lost.taken_out(kept, Some("Sales")), None, "{kept}");
        }
        assert_eq!(lost.taken_out("[Unit Price]", None), None);
    }

    #[test]
    fn references_to_a_lost_table_become_errors() {
        let mut lost = LostColumns::default();
        for table in ["Other", "Tax", "N"] {
            lost.insert_table(table);
        }
        for (before, after) in [
            ("SUM(Other[Q])", "SUM(#REF!)"),
            ("SUM(Other[[#All],[Q]])", "SUM(#REF!)"),
            ("SUM(Other[[Q]:[R]])", "SUM(#REF!)"),
            ("Other[@Q]*2", "#REF!*2"),
            ("ROWS(Other[])", "ROWS(#REF!)"),
            ("ROWS(OTHER)", "ROWS(#REF!)"),
            ("Other", "#REF!"),
            ("Others[Q]+Other[Q]", "Others[Q]+#REF!"),
            ("IF(A1=#N/A,Tax,\"Tax\")", "IF(A1=#N/A,#REF!,\"Tax\")"),
            ("[1]!Other[Q]+Other[Q]", "[1]!Other[Q]+#REF!"),
        ] {
            let taken = lost.taken_out(before, Some("Sales"));
            assert_eq!(taken.as_deref(), Some(after), "{before}");
        }
        for kept in [
            "Others[Q]+My.Other+Another",
            "Sales[Other]+[@Other]",
            "\"Other[Q] or Other\"",
            "Other!A1+'Other'!A1",
            "[1]!Other[Q]+[1]!Other",
            "'[1]Data'!Other",
            "[1]Other!$A$1",
            "SUM(Tax:Tax)",
            "Other(1)",
            "#N/A",
            "",
        ] {
            assert_eq!(lost.taken_out(kept, Some("Sales")), None, "{kept}");
        }
    }

    // `'` tells a column whose name starts with `#` from the item. One that starts with `@` needs
    // none, as in a file.
    #[test]
    fn an_escaped_first_character_belongs_to_the_column_name() {
        let mut lost = LostColumns::default();
        let columns = ["#Totals", "@x", "y"].map(String::from);
        lost.insert("Sales", columns.iter(), &[]);
        for gone in [
            "Sales['#Totals]",
            "Sales[[#All],['#Totals]]",
            "Sales['@x]",
            "Sales[@x]",
            "Sales[@y]",
        ] {
            assert_eq!(
                lost.taken_out(gone, None).as_deref(),
                Some("#REF!"),
                "{gone}"
            );
        }
        for kept in ["Sales[#Totals]", "Sales[[#Totals],[Item]]", "Sales[@z]"] {
            assert_eq!(lost.taken_out(kept, None), None, "{kept}");
        }
    }

    #[test]
    fn each_reference_to_a_lost_table_is_written_apart() {
        let mut lost = LostColumns::default();
        lost.insert_table("Tax");
        let written = |formula: &str| lost.replaced(formula, None, &mut |text| format!("<{text}>"));
        for (formula, expected) in [
            ("[@Item]*SUM(Tax[Q])", "[@Item]*SUM(<Tax[Q]>)"),
            ("ROWS(tax)+Tax[[#All],[Q]]", "ROWS(<tax>)+<Tax[[#All],[Q]]>"),
            ("Data!Tax[Q]+Tax[Q]", "Data!#REF!+<Tax[Q]>"),
        ] {
            assert_eq!(written(formula).as_deref(), Some(expected));
        }
        assert_eq!(written("[@Item]&\"Tax[Q]\"&[1]!Tax[Q]"), None);
    }
}

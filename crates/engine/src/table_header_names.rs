// As in Excel, the text typed over the header of a table names its column. Everything that reads
// the column by its name follows, in the undo step of the typed text. A header that gets no name
// here keeps the table out of the next save, which warns (see `table_headers`).

use std::collections::HashSet;

use ironcalc::base::ColumnRenames;
use ironcalc::base::types::Cell;
use zenkai_types::{CellPos, SheetId};

use crate::error::EngineError;
use crate::table_columns::with_column_formulas;
use crate::table_shift::CarriedTable;
use crate::table_xml_edit::{escape_xml_text, find_attribute_value_range, is_main, splice_edits};
use crate::workbook::{DroppedTables, Workbook, col_i32, row_i32};

// In the characters Excel counts, which are UTF-16 units.
const MAX_NAME_UNITS: usize = 255;

// The header cell typed over, as the table was before.
struct TypedHeader {
    table: String,
    first: CellPos,
    at: usize,
    columns: Vec<String>,
}

impl TypedHeader {
    fn cell_of(&self, column: usize) -> CellPos {
        let offset = i64::try_from(column).unwrap_or(i64::MAX);
        CellPos::new(self.first.row, self.first.col.offset(offset))
    }
}

impl Workbook {
    // Types `text` into a cell, which names a column when it is the header of a table.
    pub(crate) fn enter_input(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
        text: &str,
    ) -> Result<(), EngineError> {
        let Some(header) = self.typed_header(sheet, pos) else {
            return self.enter_in_cell(sheet, pos, text);
        };
        self.as_one_undo_step_or_nothing(|book| {
            book.enter_in_cell(sheet, pos, text)?;
            match book.header_text(sheet, pos) {
                Some(typed) => book.name_columns(sheet, &header, &typed),
                None => Ok(()),
            }
        })
    }

    fn typed_header(&self, sheet: SheetId, pos: CellPos) -> Option<TypedHeader> {
        let table = self
            .carried
            .table_with_header(self.sheet_key(sheet)?, pos)?;
        let first = table.range.start;
        Some(TypedHeader {
            table: table.name.clone(),
            first,
            at: usize::from(pos.col.get().checked_sub(first.col.get())?),
            columns: table.columns.clone(),
        })
    }

    // The name the cell gives its column: its text, or what it shows of a number or a boolean.
    fn header_text(&self, sheet: SheetId, pos: CellPos) -> Option<String> {
        let worksheet = self.model.get_model().workbook.worksheet(sheet.0).ok()?;
        let text = match worksheet.cell(row_i32(pos.row), col_i32(pos.col))? {
            Cell::SharedString { .. } => self.cell_text(sheet, pos),
            Cell::NumberCell { .. } | Cell::BooleanCell { .. } => self.shown_text(sheet, pos),
            _ => None,
        }?;
        can_be_a_name(&text).then_some(text)
    }

    fn name_columns(
        &mut self,
        sheet: SheetId,
        header: &TypedHeader,
        typed: &str,
    ) -> Result<(), EngineError> {
        let names = names_with(&header.columns, header.at, typed);
        // `[@x]` in a formula is also the cell of column x in the same row, and how Excel writes
        // a name with that sign is not known yet.
        if header
            .columns
            .iter()
            .chain(&names)
            .any(|name| name.contains('@'))
        {
            return Ok(());
        }
        let renamed: Vec<usize> = (0..names.len())
            .filter(|&column| names[column] != header.columns[column])
            .collect();
        // Another header that lost its name already keeps the table out of the save.
        let others_hold = renamed.iter().all(|&column| {
            column == header.at
                || self.cell_text(sheet, header.cell_of(column)).as_ref()
                    == Some(&header.columns[column])
        });
        let changes = renamed
            .iter()
            .map(|&column| (header.columns[column].clone(), names[column].clone()));
        let renames = ColumnRenames::new(&header.table, changes.collect());
        if !others_hold || !self.carried.can_rename_columns(&renames) {
            return Ok(());
        }
        // The typed one also when its name stays: a number becomes its text.
        let others = renamed.iter().filter(|&&column| column != header.at);
        for &column in others.chain([&header.at]) {
            self.write_header(sheet, header.cell_of(column), &names[column])?;
        }
        if renamed.is_empty() {
            return Ok(());
        }
        // Inside the open step the model still counts the steps before it.
        let depth = self.model.undo_depth();
        self.model
            .edit_keeping_cells(|model| model.rename_table_columns(&renames));
        self.carried.columns_renamed(&renames, depth);
        self.sync_parser_tables(DroppedTables::Unresolved);
        Ok(())
    }

    fn write_header(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
        name: &str,
    ) -> Result<(), EngineError> {
        if self.cell_text(sheet, pos).as_deref() == Some(name) {
            return Ok(());
        }
        let model = self.model.get_model();
        let input = model.input_for_text(sheet.0, row_i32(pos.row), col_i32(pos.col), name);
        self.enter_in_cell(sheet, pos, &input)
    }
}

// A table part writes control characters as `_x000a_`, which is not done yet, nor is escaping
// the text that looks like one.
fn can_be_a_name(text: &str) -> bool {
    let looks_escaped = || {
        text.match_indices("_x").any(|(at, _)| {
            let code = &text.as_bytes()[at + 2..];
            code.len() > 4 && code[..4].iter().all(u8::is_ascii_hexdigit) && code[4] == b'_'
        })
    };
    !text.is_empty()
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{FFFE}' | '\u{FFFF}'))
        && !looks_escaped()
}

// The names of the columns once `typed` is the header of the one at `at`. Excel gives a number to
// a name an earlier column has; of two later ones with the same name, the later gets it.
fn names_with(columns: &[String], at: usize, typed: &str) -> Vec<String> {
    let mut names = columns.to_vec();
    let typed = cut(typed, MAX_NAME_UNITS);
    let has = |names: &[String], name: &str| {
        let name = name.to_lowercase();
        names.iter().any(|other| other.to_lowercase() == name)
    };
    names[at] = if has(&columns[..at], typed) {
        let others: Vec<String> = [&columns[..at], &columns[at + 1..]].concat();
        numbered(typed, &others)
    } else {
        typed.to_string()
    };
    let later = (at + 1..names.len()).find(|&column| has(&names[column..=column], &names[at]));
    if let Some(column) = later {
        names[column] = numbered(&columns[column], &names);
    }
    names
}

fn numbered(name: &str, taken: &[String]) -> String {
    let taken: HashSet<String> = taken.iter().map(|name| name.to_lowercase()).collect();
    let mut number = 2u32;
    loop {
        let suffix = number.to_string();
        let candidate = format!("{}{suffix}", cut(name, MAX_NAME_UNITS - suffix.len()));
        if !taken.contains(&candidate.to_lowercase()) {
            return candidate;
        }
        number += 1;
    }
}

fn cut(text: &str, units: usize) -> &str {
    let mut left = units;
    let end = text.char_indices().find(|(_, c)| {
        let fits = c.len_utf16() <= left;
        left = left.saturating_sub(c.len_utf16());
        !fits
    });
    end.map_or(text, |(at, _)| &text[..at])
}

// `table` with the new names in its columns and in the formulas it holds, `None` when it has none
// of them.
pub(crate) fn with_columns_renamed(
    table: &CarriedTable,
    renames: &ColumnRenames,
) -> Option<CarriedTable> {
    let is_own = renames.is_of(&table.name);
    let named = match is_own {
        true => Some(column_names_edited(&table.xml, renames)?),
        false => None,
    };
    let xml = named.as_deref().unwrap_or(&table.xml);
    let followed = with_column_formulas(xml, |_, formula| {
        renames.in_formula(formula, Some(&table.name))
    });
    let xml = followed.or(named)?;
    let columns = table.columns.iter().map(|column| {
        let new = is_own.then(|| renames.new_name(column)).flatten();
        new.unwrap_or(column).clone()
    });
    Some(CarriedTable {
        columns: columns.collect(),
        ..table.with_xml(xml)
    })
}

// `None` for a table whose columns something else describes too: a query or an XML map.
fn column_names_edited(xml: &str, renames: &ColumnRenames) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let root = doc.root_element();
    if !matches!(root.attribute("tableType"), None | Some("worksheet")) {
        return None;
    }
    let list = root
        .children()
        .find(|node| is_main(*node, "tableColumns"))?;
    let mut edits = Vec::new();
    for column in list.children().filter(|node| is_main(*node, "tableColumn")) {
        if let Some(new) = renames.new_name(column.attribute("name")?) {
            let name = escape_xml_text(new)
                .replace('"', "&quot;")
                .replace('\'', "&apos;");
            edits.push((find_attribute_value_range(xml, column, "name")?, name));
        }
    }
    splice_edits(xml, edits)
}

#[cfg(test)]
mod tests {
    use super::{can_be_a_name, cut, names_with};

    fn named(columns: &[&str], at: usize, typed: &str) -> Vec<String> {
        let columns: Vec<String> = columns.iter().map(|name| name.to_string()).collect();
        names_with(&columns, at, typed)
    }

    #[test]
    fn a_repeated_name_gets_the_first_free_number() {
        assert_eq!(named(&["A", "B"], 1, "a"), ["A", "a2"]);
        assert_eq!(named(&["A", "a2", "B"], 2, "A"), ["A", "a2", "A3"]);
        assert_eq!(named(&["A", "B", "A2"], 1, "A"), ["A", "A3", "A2"]);
        assert_eq!(named(&["A", "B", "C"], 0, "c"), ["c", "B", "C2"]);
        assert_eq!(named(&["A", "B"], 1, "b"), ["A", "b"]);
    }

    #[test]
    fn a_name_is_cut_with_its_number_and_never_inside_a_character() {
        let long = "x".repeat(255);
        let [first, second] = named(&[&long, "B"], 1, &"x".repeat(300))
            .try_into()
            .unwrap();
        assert_eq!(first, long);
        assert_eq!(second, format!("{}2", "x".repeat(254)));
        assert_eq!(cut("a\u{1F600}b", 2), "a");
        assert_eq!(cut("a\u{1F600}b", 3), "a\u{1F600}");
    }

    #[test]
    fn a_name_the_part_cannot_hold_yet_is_told_apart() {
        for text in ["", "a\nb", "a\tb", "_x000a_", "a\u{FFFF}"] {
            assert!(!can_be_a_name(text), "{text:?}");
        }
        for text in ["_x000_", "_xyzwv_", "ñ_xá", "a b"] {
            assert!(can_be_a_name(text), "{text:?}");
        }
    }
}

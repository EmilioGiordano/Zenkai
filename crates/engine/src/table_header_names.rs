// As in Excel, the text written over the header of a table names its column, and a header left
// blank gets a name of its own. Everything that reads the column by its name follows, in the undo
// step of the edit. A header that gets no name here keeps the table out of the next save, which
// warns (see `table_headers`).

use std::collections::{HashMap, HashSet};

use ironcalc::base::ColumnRenames;
use ironcalc::base::types::Cell;
use zenkai_types::{CellPos, Language, Range, SheetId};

use crate::error::EngineError;
use crate::table_columns::{new_names, with_column_formulas};
use crate::table_shift::CarriedTable;
use crate::table_xml_edit::{escape_xml_text, find_attribute_value_range, is_main, splice_edits};
use crate::workbook::{DroppedTables, Workbook, col_i32, row_i32};

// In the characters Excel counts, which are UTF-16 units.
const MAX_NAME_UNITS: usize = 255;

// A table with a header row, and the names its columns have before they get new ones.
struct Header {
    table: String,
    table_range: Range,
    columns: Vec<String>,
}

impl Header {
    fn of(table: &CarriedTable) -> Header {
        Header {
            table: table.name.clone(),
            table_range: table.range,
            columns: table.columns.clone(),
        }
    }

    fn cell_of(&self, column: usize) -> CellPos {
        let offset = i64::try_from(column).unwrap_or(i64::MAX);
        CellPos::new(
            self.table_range.start.row,
            self.table_range.start.col.offset(offset),
        )
    }
}

impl Workbook {
    // Runs `edit`, which writes the sheet only inside `areas` and moves no cell, and names the
    // columns of the headers whose contents it changed.
    pub fn naming_headers<T>(
        &mut self,
        sheet: SheetId,
        areas: &[Range],
        edit: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        let before: Vec<(CellPos, Option<Cell>)> = self
            .headers_in(sheet, areas)
            .iter()
            .flat_map(|header| (0..header.columns.len()).map(move |column| header.cell_of(column)))
            .filter(|cell| areas.iter().any(|area| area.contains(*cell)))
            .map(|cell| (cell, self.content_of(sheet, cell)))
            .collect();
        if before.is_empty() {
            return edit(self);
        }
        self.as_one_undo_step_or_nothing(|book| {
            let edited = edit(book)?;
            let changed: HashSet<CellPos> = before
                .into_iter()
                .filter(|(cell, content)| book.content_of(sheet, *cell) != *content)
                .map(|(cell, _)| cell)
                .collect();
            for header in book.headers_in(sheet, areas) {
                book.name_changed_headers(sheet, &header, &changed)?;
            }
            Ok(edited)
        })
    }

    // The tables with headers in `areas`. One that an area covers whole is left out: Excel drops
    // it when it is cleared, and keeping its headers as written keeps the warning of the save.
    fn headers_in(&self, sheet: SheetId, areas: &[Range]) -> Vec<Header> {
        let Some(id) = self.sheet_key(sheet) else {
            return Vec::new();
        };
        let mut headers: Vec<Header> = Vec::new();
        for &area in areas {
            for table in self.carried.tables_with_header_in(id, area) {
                let covered = areas
                    .iter()
                    .any(|area| table.range.intersection(area) == Some(table.range));
                if !covered && headers.iter().all(|header| header.table != table.name) {
                    headers.push(Header::of(table));
                }
            }
        }
        headers
    }

    // What a cell holds, whatever its format. `None` when it is blank.
    fn content_of(&self, sheet: SheetId, pos: CellPos) -> Option<Cell> {
        let worksheet = self.model.get_model().workbook.worksheet(sheet.0).ok()?;
        let mut cell = worksheet.cell(row_i32(pos.row), col_i32(pos.col))?.clone();
        cell.set_style(0);
        (!matches!(cell, Cell::EmptyCell { .. })).then_some(cell)
    }

    fn name_changed_headers(
        &mut self,
        sheet: SheetId,
        header: &Header,
        changed: &HashSet<CellPos>,
    ) -> Result<(), EngineError> {
        let mut blank = Vec::new();
        let mut texts = Vec::new();
        for (column, name) in header.columns.iter().enumerate() {
            let cell = header.cell_of(column);
            if !changed.contains(&cell) || self.cell_text(sheet, cell).as_ref() == Some(name) {
                continue;
            }
            if self.content_of(sheet, cell).is_none() {
                blank.push(column);
            } else if let Some(text) = self.header_text(sheet, cell) {
                texts.push((column, text));
            } else {
                return Ok(());
            }
        }
        if blank.is_empty() && texts.is_empty() {
            return Ok(());
        }
        let names = names_with(&header.columns, &blank, &texts, self.display_language);
        let written: Vec<usize> = blank
            .into_iter()
            .chain(texts.into_iter().map(|(column, _)| column))
            .collect();
        self.name_columns(sheet, header, &names, &written)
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

    // Gives the columns their `names`, of which the edit wrote over the headers `written`.
    fn name_columns(
        &mut self,
        sheet: SheetId,
        header: &Header,
        names: &[String],
        written: &[usize],
    ) -> Result<(), EngineError> {
        // `[@x]` in a formula is also the cell of column x in the same row, and how Excel writes
        // a name with that sign is not known yet.
        if header
            .columns
            .iter()
            .chain(names)
            .any(|name| name.contains('@'))
        {
            return Ok(());
        }
        let renamed: Vec<usize> = (0..names.len())
            .filter(|&column| names[column] != header.columns[column])
            .collect();
        // Another header that lost its name already keeps the table out of the save.
        let others_hold = renamed.iter().all(|&column| {
            written.contains(&column)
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
        // Those of the edit also when their name stays: a number becomes its text.
        let others = renamed.iter().filter(|column| !written.contains(column));
        for &column in others.chain(written) {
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

// The names of the columns once `texts` are the headers of theirs, in order, and those at `blank`
// get a name of their own. Excel gives a number to a name an earlier column has; of two later ones
// with the same name, the later gets it.
fn names_with(
    columns: &[String],
    blank: &[usize],
    texts: &[(usize, String)],
    language: Language,
) -> Vec<String> {
    let mut names = columns.to_vec();
    // The old names of the headers written are free.
    for &column in blank.iter().chain(texts.iter().map(|(column, _)| column)) {
        names[column].clear();
    }
    let kept: Vec<String> = names
        .iter()
        .filter(|name| !name.is_empty())
        .cloned()
        .collect();
    let count = u32::try_from(blank.len()).unwrap_or(u32::MAX);
    for (&column, name) in blank.iter().zip(new_names(&kept, count, language)) {
        names[column] = name;
    }
    let mut places: HashMap<String, usize> = (0..)
        .zip(&names)
        .filter(|(_, name)| !name.is_empty())
        .map(|(column, name)| (name.to_lowercase(), column))
        .collect();
    for (at, text) in texts {
        let at = *at;
        let text = cut(text, MAX_NAME_UNITS);
        let holder = places.get(&text.to_lowercase()).copied();
        let name = match holder {
            Some(earlier) if earlier < at => numbered(text, &places),
            _ => text.to_string(),
        };
        places.insert(name.to_lowercase(), at);
        names[at] = name;
        if let Some(later) = holder.filter(|&column| column > at) {
            let name = numbered(&names[later], &places);
            places.insert(name.to_lowercase(), later);
            names[later] = name;
        }
    }
    names
}

fn numbered(name: &str, taken: &HashMap<String, usize>) -> String {
    let mut number = 2u32;
    loop {
        let suffix = number.to_string();
        let candidate = format!("{}{suffix}", cut(name, MAX_NAME_UNITS - suffix.len()));
        if !taken.contains_key(&candidate.to_lowercase()) {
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
    use zenkai_types::Language;

    use super::{can_be_a_name, cut, names_with};

    fn named(columns: &[&str], at: usize, typed: &str) -> Vec<String> {
        pasted(columns, &[(at, typed)])
    }

    fn pasted(columns: &[&str], texts: &[(usize, &str)]) -> Vec<String> {
        let columns: Vec<String> = columns.iter().map(|name| name.to_string()).collect();
        let texts: Vec<(usize, String)> = texts
            .iter()
            .map(|(column, text)| (*column, text.to_string()))
            .collect();
        names_with(&columns, &[], &texts, Language::English)
    }

    #[test]
    fn the_names_about_to_be_written_over_are_free() {
        let columns = ["A", "B", "C"];
        let named =
            |texts: [&str; 3]| pasted(&columns, &[(0, texts[0]), (1, texts[1]), (2, texts[2])]);
        assert_eq!(named(["C", "C", "Z"]), ["C", "C2", "Z"]);
        assert_eq!(named(["B", "C", "A"]), ["B", "C", "A"]);
        assert_eq!(named(["x", "X", "x"]), ["x", "X2", "x3"]);
        assert_eq!(pasted(&columns, &[(0, "C"), (1, "c")]), ["C", "c3", "C2"]);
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
    fn a_blank_header_gets_the_first_free_name_of_its_language() {
        let columns = ["A", "Column1", "B", "Column3"].map(String::from);
        let named = |blank: &[usize]| names_with(&columns, blank, &[], Language::English);
        assert_eq!(named(&[0]), ["Column2", "Column1", "B", "Column3"]);
        assert_eq!(named(&[0, 2]), ["Column2", "Column1", "Column4", "Column3"]);
        assert_eq!(named(&[1]), columns);
        let spanish = names_with(&columns, &[2], &[], Language::Spanish);
        assert_eq!(spanish, ["A", "Column1", "Columna1", "Column3"]);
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

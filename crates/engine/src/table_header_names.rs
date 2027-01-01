// As in Excel, the text written over the header of a table names its column, and a header left
// blank gets a name of its own. Everything that reads the column by its name follows, in the undo
// step of the edit. A header that gets no name here keeps the table out of the next save, which
// warns (see `table_headers`).

use std::borrow::Cow;
use std::collections::HashMap;

use ironcalc::base::ColumnRenames;
use ironcalc::base::types::{Cell, FormulaValue};
use zenkai_types::{CellPos, ColIdx, Language, Range, RowIdx, SheetId};
use zenkai_xlsx_reader::decode_xlsx_escapes;

use crate::error::EngineError;
use crate::table_columns::{new_names, with_column_formulas};
use crate::table_shift::CarriedTable;
use crate::table_xml::column_name;
use crate::table_xml_edit::{escape_xml_text, find_attribute_value_range, is_main, splice_edits};
use crate::workbook::{DroppedTables, Engine, Workbook, col_i32, row_i32};

// In the characters Excel counts, which are UTF-16 units.
const MAX_NAME_UNITS: usize = 255;

// What Excel leaves in a header when a formula is typed over it, whatever the formula gives.
pub(crate) const FORMULA_OVER_HEADER: &str = "'0";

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

// The cells of a sheet an edit writes. A table among them that it leaves without any of its cells,
// all in one of the areas `emptied`, gets no names: Excel drops one that is cleared and moves one
// that is cut, and its blank headers keep the warning of the save.
struct Written {
    sheet: SheetId,
    areas: Vec<Range>,
    emptied: Vec<Range>,
}

impl Workbook {
    // Runs `edit`, which writes the contents of the cells in `areas` and of no other, and moves
    // none, and names the columns of the headers among them. One written again with what it held
    // is named too: that is how a header another command left without its name gets one.
    pub fn naming_headers<T>(
        &mut self,
        sheet: SheetId,
        areas: &[Range],
        edit: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        let written = Written {
            sheet,
            areas: areas.to_vec(),
            emptied: Vec::new(),
        };
        self.naming_written(&[written], edit)
    }

    pub(crate) fn naming_cleared_headers<T>(
        &mut self,
        sheet: SheetId,
        areas: &[Range],
        edit: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        let cleared = Written {
            sheet,
            areas: areas.to_vec(),
            emptied: areas.to_vec(),
        };
        self.naming_written(&[cleared], edit)
    }

    pub(crate) fn naming_cut_headers<T>(
        &mut self,
        (from_sheet, from): (SheetId, Range),
        (to_sheet, to): (SheetId, Range),
        edit: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        let mut landed = Written {
            sheet: to_sheet,
            areas: vec![to],
            emptied: Vec::new(),
        };
        if from_sheet == to_sheet {
            landed.areas.push(from);
            landed.emptied.push(from);
            return self.naming_written(&[landed], edit);
        }
        let left = Written {
            sheet: from_sheet,
            areas: vec![from],
            emptied: vec![from],
        };
        self.naming_written(&[left, landed], edit)
    }

    fn naming_written<T>(
        &mut self,
        written: &[Written],
        edit: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        if written
            .iter()
            .all(|cells| self.headers_in(cells).is_empty())
        {
            return edit(self);
        }
        self.as_one_undo_step_or_nothing(|book| {
            let edited = edit(book)?;
            for cells in written {
                for header in book.headers_in(cells) {
                    book.name_written_headers(cells.sheet, &header, &cells.areas)?;
                }
            }
            Ok(edited)
        })
    }

    // `rows` from `origin` on, as one undo step that names the columns of the headers among them.
    pub fn enter_block(
        &mut self,
        sheet: SheetId,
        origin: CellPos,
        rows: &[Vec<String>],
    ) -> Result<(), EngineError> {
        let last = |count: usize| i64::try_from(count).unwrap_or(i64::MAX) - 1;
        let cols = rows.iter().map(Vec::len).max().unwrap_or_default();
        if cols == 0 {
            return Ok(());
        }
        let end = CellPos::new(
            origin.row.offset(last(rows.len())),
            origin.col.offset(last(cols)),
        );
        let range = Range::new(origin, end);
        let mut rows = Cow::Borrowed(rows);
        for pos in self.header_cells_for_a_formula(sheet, range)? {
            let row = (pos.row.get() - origin.row.get()) as usize;
            let col = usize::from(pos.col.get() - origin.col.get());
            let text = rows.get(row).and_then(|row| row.get(col));
            if text.is_some_and(|text| self.is_formula(text)) {
                rows.to_mut()[row][col] = FORMULA_OVER_HEADER.to_string();
            }
        }
        self.naming_headers(sheet, &[range], |book| {
            book.set_inputs(sheet, origin, &rows)
        })
    }

    // As `naming_headers`, for an `edit` that writes only the `cells`, which can be many.
    pub(crate) fn naming_headers_among<T>(
        &mut self,
        sheet: SheetId,
        cells: impl Iterator<Item = CellPos>,
        edit: impl FnOnce(&mut Workbook) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        let rows = self.header_rows(sheet);
        let over: Vec<Range> = cells
            .filter(|cell| rows.iter().any(|row| row.contains(*cell)))
            .map(Range::single)
            .collect();
        self.naming_headers(sheet, &over, edit)
    }

    // The cells that hold the headers of each table of the sheet.
    pub(crate) fn header_rows(&self, sheet: SheetId) -> Vec<Range> {
        let Some(id) = self.sheet_key(sheet) else {
            return Vec::new();
        };
        let last = CellPos::new(RowIdx::clamped(i64::MAX), ColIdx::clamped(i64::MAX));
        self.carried
            .tables_with_header_in(id, Range::new(CellPos::default(), last))
            .map(|table| {
                let end = CellPos::new(table.range.start.row, table.range.end.col);
                Range::new(table.range.start, end)
            })
            .collect()
    }

    // As Excel does with a formula typed over the header of a table.
    pub(crate) fn formula_typed_over_header(
        &mut self,
        sheet: SheetId,
        pos: CellPos,
    ) -> Result<(), EngineError> {
        let worksheet = self.model.get_model().workbook.worksheet(sheet.0);
        let holds_formula = worksheet.is_ok_and(|worksheet| {
            matches!(
                worksheet.cell(row_i32(pos.row), col_i32(pos.col)),
                Some(Cell::CellFormula { .. } | Cell::ArrayFormula(_))
            )
        });
        let typed = Written {
            sheet,
            areas: vec![Range::single(pos)],
            emptied: Vec::new(),
        };
        if !holds_formula || self.headers_in(&typed).is_empty() {
            return Ok(());
        }
        self.enter_in_cell(sheet, pos, FORMULA_OVER_HEADER)
    }

    fn headers_in(&self, written: &Written) -> Vec<Header> {
        let Some(id) = self.sheet_key(written.sheet) else {
            return Vec::new();
        };
        let mut headers: Vec<Header> = Vec::new();
        for &area in &written.areas {
            for table in self.carried.tables_with_header_in(id, area) {
                if headers.iter().all(|header| header.table != table.name) {
                    headers.push(Header::of(table));
                }
            }
        }
        headers.retain(|header| {
            let whole = Some(header.table_range);
            written
                .emptied
                .iter()
                .all(|area| header.table_range.intersection(area) != whole)
        });
        headers
    }

    fn is_blank(&self, sheet: SheetId, pos: CellPos) -> bool {
        let worksheet = self.model.get_model().workbook.worksheet(sheet.0);
        worksheet.is_ok_and(|worksheet| {
            matches!(
                worksheet.cell(row_i32(pos.row), col_i32(pos.col)),
                None | Some(Cell::EmptyCell { .. })
            )
        })
    }

    fn name_written_headers(
        &mut self,
        sheet: SheetId,
        header: &Header,
        areas: &[Range],
    ) -> Result<(), EngineError> {
        let row = header.table_range.start.row;
        let over_the_row: Vec<&Range> = areas
            .iter()
            .filter(|area| area.start.row <= row && row <= area.end.row)
            .collect();
        let mut blank = Vec::new();
        let mut texts = Vec::new();
        for (column, name) in header.columns.iter().enumerate() {
            let cell = header.cell_of(column);
            if !over_the_row.iter().any(|area| area.contains(cell))
                || self.cell_text(sheet, cell).as_ref() == Some(name)
            {
                continue;
            }
            if self.is_blank(sheet, cell) {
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
            Cell::NumberCell { .. }
            | Cell::BooleanCell { .. }
            | Cell::CellFormula {
                v: FormulaValue::Number(_) | FormulaValue::Boolean(_) | FormulaValue::Text(_),
                ..
            } => self.shown_text(sheet, pos),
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
        let renamed: Vec<usize> = (0..names.len())
            .filter(|&column| names[column] != header.columns[column])
            .collect();
        if !renamed.is_empty() && may_be_confused(&header.columns) {
            return Ok(());
        }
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

// How Excel writes the other control characters in the formulas is not known.
fn can_be_a_name(text: &str) -> bool {
    !text.is_empty()
        && !text.chars().any(|c| {
            c.is_control() && !matches!(c, '\n' | '\t') || matches!(c, '\u{FFFE}' | '\u{FFFF}')
        })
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
    // Excel names the blank ones last: a text keeps the name one of them would take.
    let kept: Vec<String> = names
        .iter()
        .filter(|name| !name.is_empty())
        .cloned()
        .chain(
            texts
                .iter()
                .map(|(_, text)| cut(text, MAX_NAME_UNITS).to_string()),
        )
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
    let in_part = renames.written_as(escaped_in_formula);
    let followed = with_column_formulas(xml, |_, formula| {
        in_part.in_formula(formula, Some(&table.name))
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

// Whether a formula kept as text may read one of the columns where it names another: `[@x]` is the
// row of the formula in the column `x`, or the column `@x`, and a name can spell the escape of one.
fn may_be_confused(columns: &[String]) -> bool {
    let mut places: HashMap<String, usize> = HashMap::new();
    (0..).zip(columns).any(|(at, name)| {
        [name.clone(), decode_xlsx_escapes(name).into_owned()]
            .iter()
            .any(|name| {
                let plain = name.trim_start_matches('@').to_lowercase();
                *places.entry(plain).or_insert(at) != at
            })
    })
}

// A name in a formula as a file holds it: a line break stays as it is.
fn escaped_in_formula(text: &str) -> String {
    escaped(text, |c| match c {
        '_' => Some("_x005F_"),
        '\r' => Some("_x000D_"),
        _ => None,
    })
}

// The name of a column as its table part holds it, where Excel writes the digits in lowercase.
fn escaped_in_name(name: &str) -> String {
    escaped(name, |c| match c {
        '_' => Some("_x005f_"),
        '\r' => Some("_x000d_"),
        '\n' => Some("_x000a_"),
        '\t' => Some("_x0009_"),
        _ => None,
    })
}

// An underscore is escaped only where it starts what reads as an escape.
fn escaped(text: &str, escape: impl Fn(char) -> Option<&'static str>) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        match escape(c) {
            Some(written) if c != '_' || starts_escape(&text.as_bytes()[at..]) => {
                out.push_str(written);
            }
            _ => out.push(c),
        }
    }
    out
}

fn starts_escape(bytes: &[u8]) -> bool {
    bytes.len() >= 7
        && bytes.starts_with(b"_x")
        && bytes[2..6].iter().all(u8::is_ascii_hexdigit)
        && bytes[6] == b'_'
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
        if let Some(new) = renames.new_name(&column_name(column)?) {
            let name = escape_xml_text(&escaped_in_name(new))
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

    use zenkai_xlsx_reader::decode_xlsx_escapes;

    use super::{
        can_be_a_name, cut, escaped_in_formula, escaped_in_name, may_be_confused, names_with,
    };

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
        let with_text = names_with(
            &columns,
            &[0],
            &[(2, "column2".to_string())],
            Language::English,
        );
        assert_eq!(with_text, ["Column4", "Column1", "column2", "Column3"]);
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
        for text in ["", "a\rb", "a\u{1}b", "a\u{FFFF}"] {
            assert!(!can_be_a_name(text), "{text:?}");
        }
        for text in ["a\nb", "a\tb", "_x000a_", "@x", "a b"] {
            assert!(can_be_a_name(text), "{text:?}");
        }
    }

    #[test]
    fn columns_a_formula_may_take_for_each_other_are_told() {
        let confused = |columns: &[&str]| {
            may_be_confused(
                &columns
                    .iter()
                    .map(|name| name.to_string())
                    .collect::<Vec<_>>(),
            )
        };
        for columns in [
            ["x", "@X"],
            ["@x", "@@x"],
            ["a\nb", "a_x000a_b"],
            ["a_x000a_b", "a_x005F_x000a_b"],
        ] {
            assert!(confused(&columns), "{columns:?}");
        }
        for columns in [["x", "y"], ["@x", "a@b"], ["a@b", "ab"]] {
            assert!(!confused(&columns), "{columns:?}");
        }
    }

    #[test]
    fn only_what_reads_as_an_escape_gets_one() {
        for (text, in_name, in_formula) in [
            ("a\nb\tc", "a_x000a_b_x0009_c", "a\nb\tc"),
            ("_x000a_", "_x005f_x000a_", "_x005F_x000a_"),
            (
                "__x0041_x0042_",
                "__x005f_x0041_x005f_x0042_",
                "__x005F_x0041_x005F_x0042_",
            ),
            (
                "_x000_ _xyzwv_ \u{F1}_x\u{E1}",
                "_x000_ _xyzwv_ \u{F1}_x\u{E1}",
                "_x000_ _xyzwv_ \u{F1}_x\u{E1}",
            ),
        ] {
            assert_eq!(escaped_in_name(text), in_name);
            assert_eq!(escaped_in_formula(text), in_formula);
            assert_eq!(decode_xlsx_escapes(in_name), text);
            assert_eq!(decode_xlsx_escapes(in_formula), text);
        }
    }
}

//! Defined names follow the rows and columns they point at.
//!
//! Only the lines written in the text of a name change, so the rest of its formula stays as
//! the file or the user wrote it, also when it does not parse, as a list of areas does not.

use bitcode::{Decode, Encode};

use super::name_text::NameText;
use super::{Axis, LineEdit, LostColumns};
use crate::expressions::parser::structured_reference::TableMoves;
use crate::expressions::utils;
use crate::model::Model;
use crate::types::DefinedName;

/// The formula a defined name held, with the place of the name in the workbook's list.
#[derive(Clone, Encode, Decode)]
pub(crate) struct LostName {
    pub(crate) place: u32,
    pub(crate) name: String,
    pub(crate) sheet_id: Option<u32>,
    pub(crate) formula: String,
}

impl LostName {
    pub(crate) fn new(place: u32, name: &DefinedName) -> LostName {
        LostName {
            place,
            name: name.name.clone(),
            sheet_id: name.sheet_id,
            formula: name.formula.clone(),
        }
    }
}

#[derive(Debug, PartialEq)]
enum Landed {
    Same,
    Moved(String),
    Lost,
}

// The row or the column of one end of a reference, with the text around it.
struct End<'a> {
    before: &'a str,
    line: i32,
    absolute: bool,
    after: &'a str,
}

impl<'a> End<'a> {
    // `None` when the end names no line of the axis, as `$A` names no row.
    fn read(text: &'a str, axis: Axis) -> Option<End<'a>> {
        let dollar = usize::from(text.starts_with('$'));
        let letters = text[dollar..]
            .bytes()
            .take_while(u8::is_ascii_alphabetic)
            .count();
        let column_end = dollar + letters;
        // The `$` of `$5` is the row's.
        let row_start = if letters == 0 {
            dollar
        } else {
            column_end + usize::from(text[column_end..].starts_with('$'))
        };
        match axis {
            Axis::Row => Some(End {
                before: &text[..row_start],
                line: text[row_start..].parse().ok()?,
                absolute: text[..row_start].ends_with('$'),
                after: "",
            }),
            Axis::Column if letters == 0 => None,
            Axis::Column => Some(End {
                before: &text[..dollar],
                line: utils::column_to_number(&text[dollar..column_end].to_uppercase()).ok()?,
                absolute: dollar == 1,
                after: &text[column_end..],
            }),
        }
    }

    fn at(&self, line: i32, axis: Axis) -> Option<String> {
        let line = match axis {
            Axis::Row => line.to_string(),
            Axis::Column => utils::number_to_column(line)?,
        };
        Some(format!("{}{line}{}", self.before, self.after))
    }
}

impl LineEdit {
    // Where a reference such as `$A$1` or `$A:$C` lands. A relative one reads another cell
    // from each formula that uses the name, so it is left alone.
    fn reference(&self, text: &str) -> Landed {
        let (first, last) = match text.split_once(':') {
            Some((first, last)) => (first, Some(last)),
            None => (text, None),
        };
        let on_sheet = |end: &End| end.absolute && (1..=self.limit()).contains(&end.line);
        let Some(first) = End::read(first, self.axis).filter(on_sheet) else {
            return Landed::Same;
        };
        let Some(last) = last else {
            return match self.line(first.line) {
                None => Landed::Lost,
                Some(line) if line == first.line => Landed::Same,
                Some(line) => first
                    .at(line, self.axis)
                    .map_or(Landed::Lost, Landed::Moved),
            };
        };
        let Some(last) = End::read(last, self.axis).filter(on_sheet) else {
            return Landed::Same;
        };
        let inverted = first.line > last.line;
        let (low, high) = (first.line.min(last.line), first.line.max(last.line));
        let Some((a, b)) = self.span(low, high) else {
            return Landed::Lost;
        };
        let (a, b) = (a.min(b), a.max(b));
        if (a, b) == (low, high) {
            return Landed::Same;
        }
        let (new_first, new_last) = if inverted { (b, a) } else { (a, b) };
        match (first.at(new_first, self.axis), last.at(new_last, self.axis)) {
            (Some(first), Some(last)) => Landed::Moved(format!("{first}:{last}")),
            _ => Landed::Lost,
        }
    }

    // The formula of a name after the edit, `None` when it stays as it is. `sheet` is the name
    // of the edited sheet, and `unnamed` whether a reference without a sheet reads it. It
    // moves whole or not at all, or it would read cells that do not go together.
    fn name_formula(&self, formula: &str, sheet: &str, unnamed: bool) -> Option<String> {
        if !formula.contains('$') {
            return None;
        }
        let name = NameText::read(formula)?;
        let mut displaced = String::new();
        let mut copied = 0;
        for reference in &name.references {
            let edited = match &reference.sheet {
                Some(on) => on.to_uppercase() == sheet.to_uppercase(),
                None => unnamed,
            };
            if !edited {
                continue;
            }
            let (kept, landed) = match self.reference(&formula[reference.cells..reference.end]) {
                Landed::Same => continue,
                Landed::Moved(landed) => (reference.cells, landed),
                // Excel keeps the sheet. The parser does not take that, and a name with
                // functions has to parse to be written with the prefixes Excel gives them.
                Landed::Lost if name.calls => (reference.start, "#REF!".to_string()),
                Landed::Lost => (reference.cells, "#REF!".to_string()),
            };
            displaced.push_str(&formula[copied..kept]);
            displaced.push_str(&landed);
            copied = reference.end;
        }
        if copied == 0 {
            return None;
        }
        displaced.push_str(&formula[copied..]);
        Some(displaced)
    }
}

impl Model<'_> {
    /// Points the defined names at the cells they named, and returns the ones the opposite
    /// edit would not give back.
    pub(super) fn displace_names(
        &mut self,
        edit: &LineEdit,
        table_moves: Option<&TableMoves>,
    ) -> Result<Vec<LostName>, String> {
        if self.workbook.defined_names.is_empty() {
            return Ok(Vec::new());
        }
        let sheet = self.workbook.worksheet(edit.sheet)?.get_name();
        // A name without a sheet is read from the first one, see `defined_name_context`.
        let unnamed = edit.sheet == 0;
        let opposite = edit.opposite();
        let of_tables = self.names_of_tables(&|_| true);
        let lost_columns = self.lost_columns(table_moves);
        let mut lost = Vec::new();
        let mut changed = false;
        for (place, name) in (0u32..).zip(&mut self.workbook.defined_names) {
            let mut moved = edit.name_formula(&name.formula, &sheet, unnamed);
            let formula = moved.as_ref().unwrap_or(&name.formula);
            if let Some(left) = lost_columns.taken_out(formula, None) {
                moved = Some(left);
            }
            // Also for a name that stays as it is: a range to the last line does not grow, and
            // the opposite edit would shrink it.
            let after = moved.as_ref().unwrap_or(&name.formula);
            let back = opposite.name_formula(after, &sheet, unnamed);
            if back.as_ref().unwrap_or(after) != &name.formula {
                lost.push(LostName::new(place, name));
            }
            if let Some(moved) = moved {
                name.formula = moved;
                changed = true;
            }
        }
        for name in self.displace_tables_in_names(of_tables, edit, table_moves) {
            changed = true;
            if !lost.iter().any(|lost| lost.place == name.place) {
                lost.push(name);
            }
        }
        if changed {
            self.reload_names();
        }
        Ok(lost)
    }

    // The columns the edit takes from the tables, as the parser still knows them.
    fn lost_columns(&self, table_moves: Option<&TableMoves>) -> LostColumns {
        let mut lost = LostColumns::default();
        let Some(table_moves) = table_moves else {
            return lost;
        };
        for table in self.parser.tables().values() {
            if let Some(left) = table_moves.columns(&table.name) {
                let columns = table.columns.iter().map(|column| &column.name);
                lost.insert(&table.name, columns, left);
            }
        }
        lost
    }

    pub(crate) fn restore_names(&mut self, lost: &[LostName]) -> Result<(), String> {
        if lost.is_empty() {
            return Ok(());
        }
        self.put_names_back(lost)?;
        self.reload_names();
        Ok(())
    }

    /// Gives the names the formulas they held. They still have to be parsed.
    pub(crate) fn put_names_back(&mut self, lost: &[LostName]) -> Result<(), String> {
        let names = &mut self.workbook.defined_names;
        for lost in lost {
            let is_it =
                |name: &DefinedName| name.name == lost.name && name.sheet_id == lost.sheet_id;
            // Undoing the deletion of a name puts it last, so it may not be where it was.
            let place = usize::try_from(lost.place)
                .ok()
                .filter(|place| names.get(*place).is_some_and(is_it))
                .or_else(|| names.iter().position(is_it))
                .ok_or_else(|| "Unknown defined name in an undo step".to_string())?;
            names[place].formula.clone_from(&lost.formula);
        }
        Ok(())
    }

    // The formulas of the cells hold a name, not what it points at, so none is parsed again.
    pub(crate) fn reload_names(&mut self) {
        self.parser.set_worksheets_and_names(
            self.workbook.get_worksheet_names(),
            self.workbook.get_defined_names_with_scope(),
        );
        self.parse_defined_names();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::super::name_text::with_sheet_renamed;
    use super::super::sheet_taken::{with_sheet_lost, SheetTaken};
    use super::*;

    fn rows(formula: &str, edit: LineEdit) -> String {
        edit.name_formula(formula, "Data", true)
            .unwrap_or_else(|| formula.to_string())
    }

    #[test]
    fn deleted_references_are_lost_and_ranges_shrink() {
        let edit = LineEdit::delete(0, Axis::Column, 2, 2);
        for (before, after) in [
            ("Data!$B$1", "Data!#REF!"),
            ("Data!$A$1,Data!$C$1", "Data!$A$1,Data!#REF!"),
            ("Data!$B$1:$C$9", "Data!#REF!"),
            ("Data!$A$1:$C$9", "Data!$A$1:$A$9"),
            ("Data!$E$1:$A$2", "Data!$C$1:$A$2"),
            ("Data!$C:$E", "Data!$B:$C"),
            ("Data!$1:$2", "Data!$1:$2"),
            ("SUM(Data!$D$1, Data!$B$1)", "SUM(Data!$B$1, #REF!)"),
            ("Data!$B$1:INDEX(Data!$D:$D,2)", "#REF!:INDEX(Data!$B:$B,2)"),
        ] {
            assert_eq!(rows(before, edit), after, "{before}");
        }
    }

    #[test]
    fn the_symbols_beside_a_sheet_name_belong_to_it() {
        let edit = LineEdit::insert(0, Axis::Row, 1, 1);
        for other in ["Data😀!$A$3", "Sales📈Data!$A$3", "Data\u{301}!$A$3"] {
            assert_eq!(rows(other, edit), other);
        }
        for name in ["Data😀", "Cafe\u{301}"] {
            assert_eq!(
                edit.name_formula(&format!("{name}!$A$3"), name, true),
                Some(format!("{name}!$A$4"))
            );
        }
    }

    #[test]
    fn a_reference_without_a_sheet_reads_the_first_one() {
        let edit = LineEdit::insert(1, Axis::Row, 1, 1);
        assert_eq!(edit.name_formula("$A$3", "Data", false), None);
    }

    const PIECES: &str = concat!(
        "Data|data|'Data'|Data!|Other!|'It''s'!|Año|'Año 2'!|日本|ß|é|!|!|!|'|\"|[|]|[1]|:|:|$",
        "|#REF!|A|xfd|B2|$A$1|$A$2:$B$9|$C:$D|1|12|99999999999|(|)|,|+| |SUM|_|."
    );

    // The texts of a file can hold anything. The numbers are a fixed sequence, so a failure
    // comes back in every run.
    #[test]
    fn any_text_takes_line_edits_renames_and_deletions() {
        let mut seed: u64 = 1;
        let mut next = |below: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % below
        };
        let names_data = |text: &str| {
            let references = NameText::read(text).map_or(Vec::new(), |read| read.references);
            let mut sheets = references.iter().filter_map(|r| r.sheet.as_ref());
            sheets.any(|sheet| sheet.to_uppercase() == "DATA")
        };
        let sheets = ["Data", "B2", "Other"].map(str::to_string);
        let pieces: Vec<&str> = PIECES.split('|').collect();
        for _ in 0..50_000 {
            let text: String = (0..=next(12)).map(|_| pieces[next(pieces.len())]).collect();
            for axis in [Axis::Row, Axis::Column] {
                for edit in [
                    LineEdit::insert(0, axis, 1, 3),
                    LineEdit::delete(0, axis, 1, 2),
                    LineEdit::block(0, axis, 1, 1, 2),
                ] {
                    edit.name_formula(&text, "Data", true);
                }
            }
            for new in ["Sales", "R&D", "Año's"] {
                if let Some(renamed) = with_sheet_renamed(&text, "Data", new) {
                    assert!(!names_data(&renamed), "{text} {renamed}");
                }
            }
            if let Some(lost) = with_sheet_lost(&text, "Data") {
                assert!(!names_data(&lost), "{text} {lost}");
            }
            SheetTaken::deleted(&sheets, 0).in_formula(&text);
            SheetTaken::moved(&sheets, 0, 2).in_formula(&text);
        }
    }

    #[test]
    fn a_moved_block_takes_its_names_along() {
        let edit = LineEdit::block(0, Axis::Row, 2, 1, 3);
        assert_eq!(rows("Data!$A$2", edit), "Data!$A$5");
        assert_eq!(rows("Data!$A$2:$A$3", edit), "Data!$A$2:$A$5");
    }
}

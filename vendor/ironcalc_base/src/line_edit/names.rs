//! Defined names follow the rows and columns they point at.
//!
//! Only the lines written in the text of a name change, so the rest of its formula stays as
//! the file or the user wrote it, also when it does not parse, as a list of areas does not.

use bitcode::{Decode, Encode};

use super::{Axis, LineEdit};
use crate::expressions::lexer::util::get_tokens;
use crate::expressions::token::TokenType;
use crate::expressions::utils;
use crate::model::Model;

/// The formula a defined name held, with the place of the name in the workbook's list.
#[derive(Clone, Encode, Decode)]
pub(crate) struct LostName {
    place: u32,
    name: String,
    sheet_id: Option<u32>,
    formula: String,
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

// The areas of a name are separated by commas, and one that does not read must not keep the
// others from moving. A comma inside quotes or brackets separates nothing.
fn areas(formula: &str) -> Vec<&str> {
    let mut areas = Vec::new();
    let (mut start, mut quote, mut brackets) = (0, None, 0u32);
    for (at, c) in formula.char_indices() {
        match (quote, c) {
            (Some(open), _) if open == c => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '[') => brackets += 1,
            (None, ']') => brackets = brackets.saturating_sub(1),
            (None, ',') if brackets == 0 => {
                areas.push(&formula[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    areas.push(&formula[start..]);
    areas
}

impl LineEdit {
    // Where a reference such as `$A$1` or `$A:$C` lands. A relative one reads another cell
    // from each formula that uses the name, so it is left alone.
    fn reference(&self, text: &str) -> Landed {
        let (first, last) = match text.split_once(':') {
            Some((first, last)) => (first, Some(last)),
            None => (text, None),
        };
        let Some(first) = End::read(first, self.axis).filter(|end| end.absolute) else {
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
        let Some(last) = End::read(last, self.axis).filter(|end| end.absolute) else {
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

    // One area or formula of a name, `None` when it stays as it is. `sheet` is the name of the
    // edited sheet, and `unnamed` whether a reference without a sheet reads it.
    fn area(&self, area: &str, sheet: &str, unnamed: bool) -> Option<String> {
        let chars: Vec<char> = area.chars().collect();
        let tokens = get_tokens(area);
        let mut displaced = String::new();
        let mut copied = 0;
        for (index, marked) in tokens.iter().enumerate() {
            let (TokenType::Reference { sheet: on, .. } | TokenType::Range { sheet: on, .. }) =
                &marked.token
            else {
                continue;
            };
            let edited = match on {
                Some(on) => on.to_uppercase() == sheet.to_uppercase(),
                None => unnamed,
            };
            let before = |back: usize| index.checked_sub(back).map(|index| &tokens[index].token);
            // `[1]Sheet1!$A$1` reads another workbook and `Sheet1:Sheet3!$A$1` several sheets.
            let elsewhere = match before(1) {
                Some(TokenType::RightBracket) => true,
                Some(TokenType::Colon) => {
                    // A sheet can be called as a cell is, as `Q1:Q4!$A$1` shows.
                    let sheet = before(2);
                    matches!(
                        sheet,
                        Some(TokenType::Ident(_) | TokenType::Reference { sheet: None, .. })
                    )
                }
                _ => false,
            };
            if !edited || elsewhere {
                continue;
            }
            let (Ok(start), Ok(end)) = (usize::try_from(marked.start), usize::try_from(marked.end))
            else {
                continue;
            };
            let text = chars.get(start..end)?;
            let blanks = text.iter().take_while(|c| c.is_whitespace()).count();
            let cells = text
                .iter()
                .rposition(|c| *c == '!')
                .map_or(blanks, |bang| bang + 1);
            let landed = self.reference(&text[cells..].iter().collect::<String>());
            let (kept, landed) = match landed {
                Landed::Same => continue,
                Landed::Moved(landed) => (cells, landed),
                Landed::Lost => (blanks, "#REF!".to_string()),
            };
            displaced.extend(&chars[copied..start + kept]);
            displaced.push_str(&landed);
            copied = end;
        }
        if copied == 0 {
            return None;
        }
        displaced.extend(&chars[copied..]);
        Some(displaced)
    }

    // The formula of a name after the edit, `None` when it stays as it is.
    fn name_formula(&self, formula: &str, sheet: &str, unnamed: bool) -> Option<String> {
        if !formula.contains('$') {
            return None;
        }
        let areas = areas(formula);
        let displaced: Vec<Option<String>> = areas
            .iter()
            .map(|area| self.area(area, sheet, unnamed))
            .collect();
        if displaced.iter().all(Option::is_none) {
            return None;
        }
        let areas: Vec<String> = areas
            .into_iter()
            .zip(displaced)
            .map(|(area, displaced)| displaced.unwrap_or_else(|| area.to_string()))
            .collect();
        Some(areas.join(","))
    }
}

impl Model<'_> {
    /// Points the defined names at the cells they named, and returns the ones the opposite
    /// edit would not give back.
    pub(super) fn displace_names(&mut self, edit: &LineEdit) -> Result<Vec<LostName>, String> {
        if self.workbook.defined_names.is_empty() {
            return Ok(Vec::new());
        }
        let sheet = self.workbook.worksheet(edit.sheet)?.get_name();
        // A name without a sheet is read from the first one, see `defined_name_context`.
        let unnamed = edit.sheet == 0;
        let opposite = edit.opposite();
        let mut lost = Vec::new();
        let mut changed = false;
        for (place, name) in (0u32..).zip(&mut self.workbook.defined_names) {
            let moved = edit.name_formula(&name.formula, &sheet, unnamed);
            // Also for a name that stays as it is: a range to the last line does not grow, and
            // the opposite edit would shrink it.
            let after = moved.as_ref().unwrap_or(&name.formula);
            let back = opposite.name_formula(after, &sheet, unnamed);
            if back.as_ref().unwrap_or(after) != &name.formula {
                lost.push(LostName {
                    place,
                    name: name.name.clone(),
                    sheet_id: name.sheet_id,
                    formula: name.formula.clone(),
                });
            }
            if let Some(moved) = moved {
                name.formula = moved;
                changed = true;
            }
        }
        if changed {
            self.reload_names();
        }
        Ok(lost)
    }

    pub(super) fn restore_names(&mut self, lost: &[LostName]) -> Result<(), String> {
        if lost.is_empty() {
            return Ok(());
        }
        let names = &mut self.workbook.defined_names;
        for lost in lost {
            let is_it = |name: &crate::types::DefinedName| {
                name.name == lost.name && name.sheet_id == lost.sheet_id
            };
            // Undoing the deletion of a name puts it last, so it may not be where it was.
            let place = usize::try_from(lost.place)
                .ok()
                .filter(|place| names.get(*place).is_some_and(is_it))
                .or_else(|| names.iter().position(is_it))
                .ok_or_else(|| "Unknown defined name in an undo step".to_string())?;
            names[place].formula.clone_from(&lost.formula);
        }
        self.reload_names();
        Ok(())
    }

    // The formulas of the cells hold a name, not what it points at, so none is parsed again.
    fn reload_names(&mut self) {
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

    use super::*;

    fn rows(formula: &str, edit: LineEdit) -> String {
        edit.name_formula(formula, "Data", true)
            .unwrap_or_else(|| formula.to_string())
    }

    #[test]
    fn deleted_references_are_lost_and_ranges_shrink() {
        let edit = LineEdit::delete(0, Axis::Column, 2, 2);
        for (before, after) in [
            ("Data!$B$1", "#REF!"),
            ("Data!$A$1,Data!$C$1", "Data!$A$1,#REF!"),
            ("Data!$B$1:$C$9", "#REF!"),
            ("Data!$A$1:$C$9", "Data!$A$1:$A$9"),
            ("Data!$C:$E", "Data!$B:$C"),
            ("Data!$1:$2", "Data!$1:$2"),
            ("SUM(Data!$D$1, Data!$B$1)", "SUM(Data!$B$1, #REF!)"),
        ] {
            assert_eq!(rows(before, edit), after, "{before}");
        }
    }

    #[test]
    fn a_reference_without_a_sheet_reads_the_first_one() {
        let edit = LineEdit::insert(1, Axis::Row, 1, 1);
        assert_eq!(edit.name_formula("$A$3", "Data", false), None);
    }

    #[test]
    fn a_moved_block_takes_its_names_along() {
        let edit = LineEdit::block(0, Axis::Row, 2, 1, 3);
        assert_eq!(rows("Data!$A$2", edit), "Data!$A$5");
        assert_eq!(rows("Data!$A$2:$A$3", edit), "Data!$A$2:$A$5");
    }
}

use super::types::*;
use crate::constants::{LAST_COLUMN, LAST_ROW};

#[cfg(test)]
mod test;

/// Converts column letter identifier to number.
pub fn column_to_number(column: &str) -> Result<i32, String> {
    if column.is_empty() {
        return Err("Column identifier cannot be empty.".to_string());
    }

    if !column.is_ascii() {
        return Err("Column identifier must be ASCII.".to_string());
    }

    let mut column_number: i32 = 0;
    for character in column.chars() {
        if !character.is_ascii_uppercase() {
            return Err("Column identifier can use only A-Z characters".to_string());
        }
        column_number = column_number
            .saturating_mul(26)
            .saturating_add((character as i32) - 64);
    }

    match is_valid_column_number(column_number) {
        true => Ok(column_number),
        false => Err("Column is not valid.".to_string()),
    }
}

/// If input number is outside valid range `None` is returned.
pub fn number_to_column(mut i: i32) -> Option<String> {
    if !is_valid_column_number(i) {
        return None;
    }
    let mut column = "".to_string();
    while i > 0 {
        let r = ((i - 1) % 26) as u8;
        column.insert(0, (65 + r) as char);
        i = (i - 1) / 26;
    }
    Some(column)
}

/// Checks if column number is in valid range.
pub fn is_valid_column_number(column: i32) -> bool {
    (1..=LAST_COLUMN).contains(&column)
}

pub fn is_valid_column(column: &str) -> bool {
    // last column XFD
    if column.len() > 3 {
        return false;
    }

    let column_number = column_to_number(column);

    match column_number {
        Ok(column_number) => is_valid_column_number(column_number),
        Err(_) => false,
    }
}

pub fn is_valid_row(row: i32) -> bool {
    (1..=LAST_ROW).contains(&row)
}

fn is_valid_row_str(row: &str) -> bool {
    match row.parse::<i32>() {
        Ok(r) => is_valid_row(r),
        Err(_r) => false,
    }
}

pub fn parse_reference_r1c1(r: &str) -> Option<ParsedReference> {
    let chars = r.as_bytes();
    let len = chars.len();
    let absolute_column;
    let absolute_row;
    let mut row = "".to_string();
    let mut column = "".to_string();
    if len < 4 {
        return None;
    }
    if chars[0] != b'R' {
        return None;
    }
    let mut i = 1;
    if chars[i] == b'[' {
        i += 1;
        absolute_row = false;
        if chars[i] == b'-' {
            i += 1;
            row.push('-');
        }
    } else {
        absolute_row = true;
    }
    while i < len {
        let ch = chars[i];
        if ch.is_ascii_digit() {
            row.push(ch as char);
        } else {
            break;
        }
        i += 1;
    }
    if !absolute_row {
        if i >= len || chars[i] != b']' {
            return None;
        };
        i += 1;
    }
    if i >= len || chars[i] != b'C' {
        return None;
    };
    i += 1;
    if i < len && chars[i] == b'[' {
        absolute_column = false;
        i += 1;
        if i < len && chars[i] == b'-' {
            i += 1;
            column.push('-');
        }
    } else {
        absolute_column = true;
    }
    while i < len {
        let ch = chars[i];
        if ch.is_ascii_digit() {
            column.push(ch as char);
        } else {
            break;
        }
        i += 1;
    }
    if !absolute_column {
        if i >= len || chars[i] != b']' {
            return None;
        };
        i += 1;
    }
    if i != len {
        return None;
    }
    Some(ParsedReference {
        row: row.parse::<i32>().unwrap_or(0),
        column: column.parse::<i32>().unwrap_or(0),
        absolute_column,
        absolute_row,
    })
}

pub fn parse_reference_a1(r: &str) -> Option<ParsedReference> {
    let chars = r.chars();
    let mut absolute_column = false;
    let mut absolute_row = false;
    let mut row = "".to_string();
    let mut column = "".to_string();
    let mut state = 1; // 1(colum), 2(row)

    for ch in chars {
        match ch {
            'A'..='Z' if state == 1 => {
                column.push(ch);
            }
            '0'..='9' => {
                if state == 1 {
                    state = 2
                }
                row.push(ch);
            }
            '$' => {
                if column == *"" {
                    absolute_column = true;
                } else if state == 1 {
                    absolute_row = true;
                    state = 2;
                } else {
                    return None;
                }
            }
            _ => {
                return None;
            }
        }
    }
    if !is_valid_column(&column) {
        return None;
    }
    if !is_valid_row_str(&row) {
        return None;
    }
    let row = match row.parse::<i32>() {
        Ok(r) => r,
        Err(_) => return None,
    };

    Some(ParsedReference {
        row,
        column: column_to_number(&column).ok()?,
        absolute_column,
        absolute_row,
    })
}

/// Returns true if `name` is a valid identifier in an A1-mode formula expression.
/// This is a superset of `is_valid_identifier`: it permits the single-character
/// names "R" and "C" that are valid as LAMBDA parameters or LET variables but
/// not as worksheet-level defined names.
pub fn is_valid_a1_identifier(name: &str) -> bool {
    // https://support.microsoft.com/en-us/office/names-in-formulas-fc2935f9-115d-4bef-a370-3aa8bb4c91f1
    // https://github.com/MartinTrummer/excel-names/
    let upper = name.to_uppercase();
    let len = upper.chars().count();

    let mut chars = upper.chars();

    if len > 255 || len == 0 {
        return false;
    }
    let first = match chars.next() {
        Some(ch) => ch,
        None => return false,
    };

    // The first character of a name must be a letter, an underscore character (_), or a backslash (\).
    if !(first.is_ascii_alphabetic() || first == '_' || first == '\\') {
        return false;
    }
    if upper == *"TRUE" || upper == *"FALSE" {
        return false;
    }
    if parse_reference_a1(name).is_some() {
        return false;
    }
    if parse_reference_r1c1(name).is_some() {
        return false;
    }
    for ch in chars {
        if !(ch.is_alphanumeric() || ch == '_' || ch == '.') {
            return false;
        }
    }

    true
}

pub fn is_valid_identifier(name: &str) -> bool {
    // You cannot use the uppercase and lowercase characters "C", "c", "R", or "r" as a defined name
    let upper = name.to_uppercase();
    if upper == "R" || upper == "C" {
        return false;
    }
    is_valid_a1_identifier(name)
}

// Without quotes the lexer reads letters, digits, `_` and `.` after a letter or `_`, so any
// other name needs them. Excel writes a sheet of another workbook as `[1]Sheet1`, by its number.
fn name_needs_quoting(name: &str) -> bool {
    let sheet = name
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .filter(|(book, _)| !book.is_empty() && book.bytes().all(|byte| byte.is_ascii_digit()))
        .map_or(name, |(_, sheet)| sheet);
    let starts_as_word = sheet
        .chars()
        .next()
        .is_none_or(|c| c.is_alphabetic() || c == '_');
    let is_word = sheet
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.'));
    if !starts_as_word || !is_word {
        return true;
    }
    // Excel also quotes what reads as a cell, such as B1048576 but not B1048577, or as a
    // boolean, whatever its case.
    let upper = sheet.to_uppercase();
    parse_reference_a1(&upper).is_some()
        || reads_as_r1c1(&upper)
        || matches!(upper.as_str(), "TRUE" | "FALSE")
}

// `R1C1`, and also a part of it, as `R`, `C5` or `RC`.
fn reads_as_r1c1(name: &str) -> bool {
    let without = |text: &'_ str, axis: char| match text.strip_prefix(axis) {
        Some(rest) => rest
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .to_string(),
        None => text.to_string(),
    };
    !name.is_empty() && without(&without(name, 'R'), 'C').is_empty()
}

/// Quotes a string sheet name if it needs to
/// NOTE: Invalid characters in a sheet name \, /, *, \[, \], :, ?
pub fn quote_name(name: &str) -> String {
    if name_needs_quoting(name) {
        return format!("'{}'", name.replace('\'', "''"));
    };
    name.to_string()
}

/// The sheets of a reference over several, `Sheet1:Sheet3`, with quotes around both when one needs
/// them. A first sheet called as a column is, as in `Jan:Dec!A1`, is read here only with them.
pub fn quote_sheets(first: &str, last: &str) -> String {
    let sheets = format!("{first}:{last}");
    let reads_as_column = is_valid_column(&first.to_uppercase());
    if reads_as_column || name_needs_quoting(first) || name_needs_quoting(last) {
        return format!("'{}'", sheets.replace('\'', "''"));
    }
    sheets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_quote_name() {
        assert_eq!(quote_name("Sheet1"), "Sheet1");
        assert_eq!(quote_name("Sheet 1"), "'Sheet 1'");
        // escape and quote
        assert_eq!(quote_name("Sheet1'"), "'Sheet1'''");
        assert_eq!(quote_name("Data(2024)"), "'Data(2024)'");
        assert_eq!(quote_name("Data$2024"), "'Data$2024'");
        assert_eq!(quote_name("Data-2024"), "'Data-2024'");
        assert_eq!(quote_name("Data+2024"), "'Data+2024'");
        assert_eq!(quote_name("Data,2024"), "'Data,2024'");
        assert_eq!(quote_name("Data;2024"), "'Data;2024'");
        assert_eq!(quote_name("Data{2024}"), "'Data{2024}'");
        for sign in "&%#@=<>|~^!\"`€".chars() {
            let name = format!("R{sign}D");
            assert_eq!(quote_name(&name), format!("'{name}'"));
        }
        assert_eq!(quote_name("_Año.2024"), "_Año.2024");
        assert_eq!(quote_name("[1]Sheet1"), "[1]Sheet1");
        assert_eq!(quote_name("[1]R&D"), "'[1]R&D'");
        for book in ["My Book.xlsx", "Sales-2024.xlsx", "Book1"] {
            let name = format!("[{book}]Sheet1");
            assert_eq!(quote_name(&name), format!("'{name}'"));
        }

        assert_eq!(quote_name("2024"), "'2024'");
        assert_eq!(quote_name("1Data"), "'1Data'");
        assert_eq!(quote_name("A1"), "'A1'");
        assert_eq!(quote_name("R1C1"), "'R1C1'");
        for name in ["a1", "r1c1", "R", "c", "RC", "R5", "C12", "true", "FALSE"] {
            assert_eq!(quote_name(name), format!("'{name}'"));
        }
        for name in ["Rows", "Costs", "RC_1", "R1C1D", "Crc", "Truest"] {
            assert_eq!(quote_name(name), name);
        }
        assert_eq!(quote_name("MySheet"), "MySheet");

        assert_eq!(quote_name("B1048576"), "'B1048576'");
        assert_eq!(quote_name("B1048577"), "B1048577");
    }

    #[test]
    fn the_sheets_of_a_reference_over_several_take_quotes_together() {
        for (first, last, quoted) in [
            ("Sheet1", "Sheet3", "Sheet1:Sheet3"),
            ("Sheet1", "My Sheet", "'Sheet1:My Sheet'"),
            ("Bob's", "Sheet3", "'Bob''s:Sheet3'"),
            ("Q1", "Q4", "'Q1:Q4'"),
            ("Jan", "Total", "'Jan:Total'"),
            ("Total", "Jan", "Total:Jan"),
        ] {
            assert_eq!(quote_sheets(first, last), quoted);
        }
    }
}

/// Decodes Excel's `_xXXXX_` escape sequences for characters that are invalid in XML 1.0.
/// For example, `_x0001_` → U+0001 (SOH).
pub fn decode_xlsx_escapes(s: &str) -> String {
    if !s.contains("_x") {
        return s.to_string();
    }

    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut result = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        // Look for _xHHHH_ pattern (7 bytes: '_', 'x', 4 hex digits, '_')
        if i + 6 < len && bytes[i] == b'_' && bytes[i + 1] == b'x' && bytes[i + 6] == b'_' {
            let hex = &s[i + 2..i + 6];

            if hex.chars().all(|c| c.is_ascii_hexdigit()) {
                if let Ok(code) = u32::from_str_radix(hex, 16) {
                    if let Some(c) = char::from_u32(code) {
                        result.push(c);
                        i += 7;
                        continue;
                    }
                }
            }
        }

        if let Some(c) = s[i..].chars().next() {
            result.push(c);
            i += c.len_utf8();
        } else {
            break;
        }
    }

    result
}

enum FormulaPlace {
    Outside,
    Text,
    SheetName,
    Brackets(u32),
}

/// The formula of a file without the escapes of its texts and of the names of columns in
/// brackets. The names of sheets, tables and defined names keep theirs, as the file gives them.
///
/// As Excel does, any escape is read, but for those of a character that would end the text or the
/// name, or change what it says, or that counts in the nesting of the formula.
pub fn decode_formula_escapes(formula: &str) -> String {
    if !formula.contains("_x") {
        return formula.to_string();
    }
    let mut result = String::with_capacity(formula.len());
    let mut place = FormulaPlace::Outside;
    let mut rest = formula;
    while let Some(c) = rest.chars().next() {
        if c == '_' && matches!(place, FormulaPlace::Text | FormulaPlace::Brackets(_)) {
            if let Some(decoded) = formula_escape_at(rest) {
                result.push(decoded);
                rest = &rest[7..];
                continue;
            }
        }
        result.push(c);
        rest = &rest[c.len_utf8()..];
        place = match (place, c) {
            (FormulaPlace::Outside, '"') => FormulaPlace::Text,
            (FormulaPlace::Outside, '\'') => FormulaPlace::SheetName,
            (FormulaPlace::Outside, '[') => FormulaPlace::Brackets(1),
            (FormulaPlace::Text, '"') | (FormulaPlace::SheetName, '\'') => FormulaPlace::Outside,
            (FormulaPlace::Brackets(depth), '[') => FormulaPlace::Brackets(depth + 1),
            (FormulaPlace::Brackets(1), ']') => FormulaPlace::Outside,
            (FormulaPlace::Brackets(depth), ']') => FormulaPlace::Brackets(depth - 1),
            (FormulaPlace::Brackets(depth), '\'') => {
                // The quote escapes one of these characters in the name of a column.
                if let Some(next) = rest.chars().next().filter(|c| "[]#'@".contains(*c)) {
                    result.push(next);
                    rest = &rest[next.len_utf8()..];
                }
                FormulaPlace::Brackets(depth)
            }
            (place, _) => place,
        };
    }
    result
}

fn formula_escape_at(text: &str) -> Option<char> {
    let bytes = text.as_bytes();
    if bytes.len() < 7 || !bytes.starts_with(b"_x") || bytes[6] != b'_' {
        return None;
    }
    if !bytes[2..6].iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let code = u32::from_str_radix(&text[2..6], 16).ok()?;
    char::from_u32(code).filter(|c| !"\"[]'#@(){}".contains(*c))
}

#[cfg(test)]
mod formula_escape_tests {
    use super::decode_formula_escapes;

    #[test]
    fn texts_and_columns_lose_their_escapes_and_names_keep_them() {
        for (in_file, read) in [
            ("\"_x005F_x0041_\"&\"z\"", "\"_x0041_\"&\"z\""),
            ("\"a\"\"_x005f_x0041_\"", "\"a\"\"_x0041_\""),
            ("\"_x005F_x005F_x005F_x0041_\"", "\"_x005F_x0041_\""),
            ("\"a_x000D_b_xFFFF_\"", "\"a\rb\u{FFFF}\""),
            ("\"_x0041_\"&_x0041_", "\"A\"&_x0041_"),
            ("\"_x002B_\"", "\"+\""),
            ("SUM(T[a_x005F_x000a_b])", "SUM(T[a_x000a_b])"),
            ("T[[#This Row],[a_x000a_b]]*2", "T[[#This Row],[a\nb]]*2"),
            ("T[a'[\"b]&\"_x005F_x0041_\"", "T[a'[\"b]&\"_x0041_\""),
            ("T['']]&_x005F_x0041_", "T['']]&_x005F_x0041_"),
            (
                "_x005F_x0041_!A1+_x005F_x0042_",
                "_x005F_x0041_!A1+_x005F_x0042_",
            ),
            ("'a\"_x005F_x0041_'!A1", "'a\"_x005F_x0041_'!A1"),
            ("'it''s _x005F_x0041_'!A1", "'it''s _x005F_x0041_'!A1"),
            (
                "_xlfn.CONCAT(\"_x\",\"_x00\")",
                "_xlfn.CONCAT(\"_x\",\"_x00\")",
            ),
        ] {
            assert_eq!(decode_formula_escapes(in_file), read, "{in_file}");
        }
    }

    #[test]
    fn the_escape_of_a_character_with_a_meaning_stays() {
        for formula in [
            "\"_x0022_&_x0022_\"",
            "T[_x0027_]",
            "\"_x0028_x_x007D_\"",
            "T[_x005D_]",
            "\"_xD800_\"",
            "\"_x004\u{e9}_\"",
        ] {
            assert_eq!(decode_formula_escapes(formula), formula);
        }
    }
}

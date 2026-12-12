use zenkai_types::{MAX_COLS, MAX_ROWS};

#[derive(Clone, Copy, Debug)]
pub(crate) struct CellAddr {
    pub(crate) col_abs: bool,
    pub(crate) col: u32,
    pub(crate) row_abs: bool,
    pub(crate) row: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum A1Ref {
    Cell(CellAddr),
    Range(CellAddr, CellAddr),
    Cols {
        abs1: bool,
        col1: u32,
        abs2: bool,
        col2: u32,
    },
    Rows {
        abs1: bool,
        row1: u32,
        abs2: bool,
        row2: u32,
    },
}

pub(crate) fn is_token_start(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'$' | b'_' | b'\\') || byte >= 0x80
}

fn is_ident_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'\\') || byte >= 0x80
}

pub(crate) fn is_ident_or_dot(byte: u8) -> bool {
    is_ident_char(byte) || byte == b'.'
}

fn is_ref_right_boundary(bytes: &[u8], end: usize, allow_colon: bool) -> bool {
    match bytes.get(end).copied() {
        None => true,
        Some(b':') => allow_colon,
        Some(byte) => !is_ident_or_dot(byte) && !matches!(byte, b'$' | b'(' | b'[' | b'!'),
    }
}

pub(crate) fn scan_string(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            if bytes.get(i + 1) == Some(&b'"') {
                i += 2;
            } else {
                return i + 1;
            }
        } else {
            i += 1;
        }
    }
    bytes.len()
}

pub(crate) fn scan_brackets(bytes: &[u8], start: usize) -> usize {
    let mut depth = 0u32;
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if i + 1 < bytes.len() => i += 2,
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => i += 1,
        }
    }
    bytes.len()
}

pub(crate) fn scan_error_literal(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'/' | b'_')) {
        i += 1;
    }
    if bytes.get(i).is_some_and(|&b| b == b'!' || b == b'?') {
        i += 1;
    }
    i
}

pub(crate) fn scan_quoted_name(formula: &str, start: usize) -> Option<(String, usize)> {
    let bytes = formula.as_bytes();
    let mut name = String::new();
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            if bytes.get(i + 1) == Some(&b'\'') {
                name.push('\'');
                i += 2;
            } else {
                return Some((name, i + 1));
            }
        } else {
            let ch = formula[i..].chars().next()?;
            name.push(ch);
            i += ch.len_utf8();
        }
    }
    None
}

// Advances `no_prefix_before` past any failed run so scanning repeated dots and digits such
// as "1.1.1.1..." stays linear in formula length instead of rescanning the tail each token.
pub(crate) fn scan_unquoted_sheet_prefix(
    formula: &str,
    start: usize,
    no_prefix_before: &mut usize,
) -> Option<usize> {
    if start < *no_prefix_before {
        return None;
    }
    let bytes = formula.as_bytes();
    let mut i = start;
    let mut first_colon: Option<usize> = None;
    let mut part_len = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if is_ident_or_dot(b) {
            let ch = formula[i..].chars().next()?;
            i += ch.len_utf8();
            part_len += 1;
        } else if b == b':' && first_colon.is_none() && part_len > 0 {
            first_colon = Some(i);
            part_len = 0;
            i += 1;
        } else if b == b'!' && part_len > 0 {
            return Some(i + 1);
        } else {
            *no_prefix_before = match (b == b':', first_colon) {
                (true, Some(colon)) => colon + 1,
                _ => i,
            };
            return None;
        }
    }
    *no_prefix_before = i;
    None
}

pub(crate) fn scan_non_ref_token(formula: &str, start: usize) -> usize {
    let bytes = formula.as_bytes();
    if bytes[start] == b'$' {
        return start + 1;
    }
    let mut i = start;
    if bytes[i].is_ascii_digit() {
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if bytes.get(i) == Some(&b'.') {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
        }
        if bytes.get(i).is_some_and(|&b| b == b'e' || b == b'E') {
            let mut exp = i + 1;
            if bytes.get(exp).is_some_and(|&b| b == b'+' || b == b'-') {
                exp += 1;
            }
            if bytes.get(exp).is_some_and(u8::is_ascii_digit) {
                i = exp + 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
        }
        return i;
    }
    while i < bytes.len() && is_ident_or_dot(bytes[i]) {
        if let Some(ch) = formula[i..].chars().next() {
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    i.max(start + 1)
}

pub(crate) fn scan_any_a1_ref(formula: &str, start: usize) -> Option<(A1Ref, usize)> {
    let bytes = formula.as_bytes();
    if let Some((first, after_first)) = scan_cell_addr(bytes, start) {
        if bytes.get(after_first) == Some(&b':')
            && let Some((second, after_second)) = scan_cell_addr(bytes, after_first + 1)
            && is_ref_right_boundary(bytes, after_second, false)
        {
            return Some((A1Ref::Range(first, second), after_second));
        }
        if is_ref_right_boundary(bytes, after_first, true) {
            return Some((A1Ref::Cell(first), after_first));
        }
    }
    if let Some((abs1, col1, after_first)) = scan_col_part(bytes, start)
        && bytes.get(after_first) == Some(&b':')
        && let Some((abs2, col2, after_second)) = scan_col_part(bytes, after_first + 1)
        && is_ref_right_boundary(bytes, after_second, false)
    {
        return Some((
            A1Ref::Cols {
                abs1,
                col1,
                abs2,
                col2,
            },
            after_second,
        ));
    }
    if let Some((abs1, row1, after_first)) = scan_row_part(bytes, start)
        && bytes.get(after_first) == Some(&b':')
        && let Some((abs2, row2, after_second)) = scan_row_part(bytes, after_first + 1)
        && is_ref_right_boundary(bytes, after_second, false)
    {
        return Some((
            A1Ref::Rows {
                abs1,
                row1,
                abs2,
                row2,
            },
            after_second,
        ));
    }
    None
}

fn scan_col_part(bytes: &[u8], start: usize) -> Option<(bool, u32, usize)> {
    let mut i = start;
    let abs = bytes.get(i) == Some(&b'$');
    if abs {
        i += 1;
    }
    let letters_start = i;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
        if i - letters_start > 3 {
            return None;
        }
    }
    if i == letters_start {
        return None;
    }
    let col_1 = bytes[letters_start..i].iter().fold(0u32, |acc, &b| {
        acc * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1
    });
    if col_1 == 0 || col_1 > u32::from(MAX_COLS) {
        return None;
    }
    Some((abs, col_1 - 1, i))
}

fn scan_row_part(bytes: &[u8], start: usize) -> Option<(bool, u32, usize)> {
    let mut i = start;
    let abs = bytes.get(i) == Some(&b'$');
    if abs {
        i += 1;
    }
    let digits_start = i;
    if bytes.get(i) == Some(&b'0') {
        return None;
    }
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        if i - digits_start > 7 {
            return None;
        }
    }
    if i == digits_start {
        return None;
    }
    let row_1 = std::str::from_utf8(&bytes[digits_start..i])
        .ok()?
        .parse::<u32>()
        .ok()?;
    if row_1 == 0 || row_1 > MAX_ROWS {
        return None;
    }
    Some((abs, row_1 - 1, i))
}

fn scan_cell_addr(bytes: &[u8], start: usize) -> Option<(CellAddr, usize)> {
    let (col_abs, col, after_col) = scan_col_part(bytes, start)?;
    let (row_abs, row, after_row) = scan_row_part(bytes, after_col)?;
    Some((
        CellAddr {
            col_abs,
            col,
            row_abs,
            row,
        },
        after_row,
    ))
}

use ironcalc::base::expressions::utils::number_to_column;
use zenkai_types::{LineAxis, LineChange, LineOp, MAX_COLS, MAX_ROWS};

// Shifts A1 cell, range, whole-column and whole-row references in an OOXML table formula
// (calculatedColumnFormula or totalsRowFormula) while leaving structured references,
// string literals, errors and external-workbook references untouched. Returns None when a
// 3D sheet reference spans the moved sheet and cannot be represented after the move.
pub(crate) fn shift_formula(
    formula: &str,
    op: LineOp,
    table_sheet: &str,
    moved_sheet: &str,
    all_sheets: &[String],
) -> Option<String> {
    if op.count == 0 || formula.is_empty() {
        return Some(formula.to_string());
    }
    let same_sheet = table_sheet.eq_ignore_ascii_case(moved_sheet);
    let bytes = formula.as_bytes();
    let mut out = String::with_capacity(formula.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let end = scan_string(bytes, i);
                out.push_str(&formula[i..end]);
                i = end;
            }
            b'[' => {
                let end = scan_brackets(bytes, i);
                out.push_str(&formula[i..end]);
                i = end;
                if let Some(after_bang) = scan_unquoted_sheet_prefix(formula, i) {
                    let after_ref = scan_any_a1_ref(formula, after_bang)
                        .map(|(_, ref_end)| ref_end)
                        .unwrap_or(after_bang);
                    out.push_str(&formula[i..after_ref]);
                    i = after_ref;
                }
            }
            b'#' => {
                let end = scan_error_literal(bytes, i);
                out.push_str(&formula[i..end]);
                i = end;
            }
            b'\'' => {
                let Some((sheet_name, close_end)) = scan_quoted_name(formula, i) else {
                    out.push('\'');
                    i += 1;
                    continue;
                };
                if bytes.get(close_end) != Some(&b'!') {
                    out.push_str(&formula[i..close_end]);
                    i = close_end;
                    continue;
                }
                let after_bang = close_end + 1;
                if sheet_name.starts_with('[') {
                    let after_ref = scan_any_a1_ref(formula, after_bang)
                        .map(|(_, ref_end)| ref_end)
                        .unwrap_or(after_bang);
                    out.push_str(&formula[i..after_ref]);
                    i = after_ref;
                    continue;
                }
                if let Some((first, last)) = sheet_name.split_once(':') {
                    if sheet_in_3d_span(first, last, moved_sheet, all_sheets) {
                        return None;
                    }
                    let after_ref = scan_any_a1_ref(formula, after_bang)
                        .map(|(_, ref_end)| ref_end)
                        .unwrap_or(after_bang);
                    out.push_str(&formula[i..after_ref]);
                    i = after_ref;
                    continue;
                }
                let should_shift = sheet_name.eq_ignore_ascii_case(moved_sheet);
                if let Some((parsed, ref_end)) = scan_any_a1_ref(formula, after_bang) {
                    emit_ref(
                        &mut out,
                        &formula[i..after_bang],
                        &formula[after_bang..ref_end],
                        parsed,
                        should_shift,
                        op,
                    );
                    i = ref_end;
                } else {
                    out.push_str(&formula[i..after_bang]);
                    i = after_bang;
                }
            }
            byte if is_token_start(byte) => {
                if byte != b'$'
                    && let Some(after_bang) = scan_unquoted_sheet_prefix(formula, i)
                {
                    let name = &formula[i..after_bang - 1];
                    if let Some((first, last)) = name.split_once(':') {
                        if sheet_in_3d_span(first, last, moved_sheet, all_sheets) {
                            return None;
                        }
                        let after_ref = scan_any_a1_ref(formula, after_bang)
                            .map(|(_, ref_end)| ref_end)
                            .unwrap_or(after_bang);
                        out.push_str(&formula[i..after_ref]);
                        i = after_ref;
                        continue;
                    }
                    let should_shift = name.eq_ignore_ascii_case(moved_sheet);
                    if let Some((parsed, ref_end)) = scan_any_a1_ref(formula, after_bang) {
                        emit_ref(
                            &mut out,
                            &formula[i..after_bang],
                            &formula[after_bang..ref_end],
                            parsed,
                            should_shift,
                            op,
                        );
                        i = ref_end;
                    } else {
                        out.push_str(&formula[i..after_bang]);
                        i = after_bang;
                    }
                    continue;
                }
                let left_ok = i == 0 || !is_ident_or_dot(bytes[i - 1]);
                if left_ok && let Some((parsed, ref_end)) = scan_any_a1_ref(formula, i) {
                    emit_ref(&mut out, "", &formula[i..ref_end], parsed, same_sheet, op);
                    i = ref_end;
                    continue;
                }
                let end = scan_non_ref_token(formula, i);
                out.push_str(&formula[i..end]);
                i = end;
            }
            _ => {
                let ch = formula[i..].chars().next()?;
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    Some(out)
}

#[derive(Clone, Copy, Debug)]
struct CellAddr {
    col_abs: bool,
    col: u32,
    row_abs: bool,
    row: u32,
}

#[derive(Clone, Copy, Debug)]
enum A1Ref {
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

fn emit_ref(
    out: &mut String,
    sheet_prefix: &str,
    raw_ref: &str,
    parsed: A1Ref,
    should_shift: bool,
    op: LineOp,
) {
    if !should_shift {
        out.push_str(sheet_prefix);
        out.push_str(raw_ref);
        return;
    }
    match shift_a1_ref(parsed, op) {
        Some(shifted) => {
            out.push_str(sheet_prefix);
            out.push_str(&shifted);
        }
        None => out.push_str("#REF!"),
    }
}

fn shift_a1_ref(reference: A1Ref, op: LineOp) -> Option<String> {
    let max_cols = u32::from(MAX_COLS);
    match reference {
        A1Ref::Cell(cell) => {
            let (row, col) = match op.axis {
                LineAxis::Row => (
                    shift_index(cell.row, op.at, op.count, op.change, MAX_ROWS)?,
                    cell.col,
                ),
                LineAxis::Column => (
                    cell.row,
                    shift_index(cell.col, op.at, op.count, op.change, max_cols)?,
                ),
            };
            format_cell(CellAddr { row, col, ..cell })
        }
        A1Ref::Range(a, b) => {
            let (r1, r2, c1, c2) = match op.axis {
                LineAxis::Row => {
                    let (r1, r2) = shift_pair(a.row, b.row, op.at, op.count, op.change, MAX_ROWS)?;
                    (r1, r2, a.col, b.col)
                }
                LineAxis::Column => {
                    let (c1, c2) = shift_pair(a.col, b.col, op.at, op.count, op.change, max_cols)?;
                    (a.row, b.row, c1, c2)
                }
            };
            let left = format_cell(CellAddr {
                row: r1,
                col: c1,
                ..a
            })?;
            let right = format_cell(CellAddr {
                row: r2,
                col: c2,
                ..b
            })?;
            Some(format!("{left}:{right}"))
        }
        A1Ref::Cols {
            abs1,
            col1,
            abs2,
            col2,
        } => {
            let (c1, c2) = match op.axis {
                LineAxis::Row => (col1, col2),
                LineAxis::Column => shift_pair(col1, col2, op.at, op.count, op.change, max_cols)?,
            };
            let left = format_col(abs1, c1)?;
            let right = format_col(abs2, c2)?;
            Some(format!("{left}:{right}"))
        }
        A1Ref::Rows {
            abs1,
            row1,
            abs2,
            row2,
        } => {
            let (r1, r2) = match op.axis {
                LineAxis::Row => shift_pair(row1, row2, op.at, op.count, op.change, MAX_ROWS)?,
                LineAxis::Column => (row1, row2),
            };
            Some(format!(
                "{}{}:{}{}",
                dollar(abs1),
                r1 + 1,
                dollar(abs2),
                r2 + 1
            ))
        }
    }
}

fn dollar(abs: bool) -> &'static str {
    if abs { "$" } else { "" }
}

fn format_col(abs: bool, col: u32) -> Option<String> {
    let letters = number_to_column(i32::try_from(col + 1).ok()?)?;
    Some(format!("{}{letters}", dollar(abs)))
}

fn format_cell(cell: CellAddr) -> Option<String> {
    let col = format_col(cell.col_abs, cell.col)?;
    Some(format!("{col}{}{}", dollar(cell.row_abs), cell.row + 1))
}

fn shift_index(index: u32, at: u32, count: u32, change: LineChange, limit: u32) -> Option<u32> {
    match change {
        LineChange::Insert => {
            if index >= at {
                index.checked_add(count).filter(|&moved| moved < limit)
            } else {
                Some(index)
            }
        }
        LineChange::Delete => {
            let end = at.saturating_add(count);
            if index < at {
                Some(index)
            } else if index >= end {
                Some(index - count)
            } else {
                None
            }
        }
    }
}

pub(crate) fn shift_span(
    first: u32,
    last: u32,
    at: u32,
    count: u32,
    change: LineChange,
    limit: u32,
) -> Option<(u32, u32)> {
    if count == 0 {
        return Some((first, last));
    }
    match change {
        LineChange::Insert => {
            if at <= first {
                let nf = first.checked_add(count).filter(|&v| v < limit)?;
                let nl = last.checked_add(count).filter(|&v| v < limit)?;
                Some((nf, nl))
            } else if at <= last {
                let nl = last.checked_add(count).filter(|&v| v < limit)?;
                Some((first, nl))
            } else {
                Some((first, last))
            }
        }
        LineChange::Delete => {
            let del_last = at.saturating_add(count).saturating_sub(1);
            if at <= first && del_last >= last {
                return None;
            }
            let nf = shift_index(first, at, count, change, limit).unwrap_or(at);
            let nl = shift_index(last, at, count, change, limit)
                .unwrap_or_else(|| at.saturating_sub(1));
            (nf <= nl && nl < limit).then_some((nf, nl))
        }
    }
}

fn shift_pair(
    a: u32,
    b: u32,
    at: u32,
    count: u32,
    change: LineChange,
    limit: u32,
) -> Option<(u32, u32)> {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    let (nlo, nhi) = shift_span(lo, hi, at, count, change, limit)?;
    Some(if a <= b { (nlo, nhi) } else { (nhi, nlo) })
}

fn sheet_in_3d_span(first: &str, last: &str, moved_sheet: &str, all_sheets: &[String]) -> bool {
    let pos = |name: &str| {
        all_sheets
            .iter()
            .position(|sheet| sheet.eq_ignore_ascii_case(name))
    };
    let (Some(a), Some(b), Some(moved)) = (pos(first), pos(last), pos(moved_sheet)) else {
        return true;
    };
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    (lo..=hi).contains(&moved)
}

fn is_token_start(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'$' | b'_' | b'\\') || byte >= 0x80
}

fn is_ident_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'\\') || byte >= 0x80
}

fn is_ident_or_dot(byte: u8) -> bool {
    is_ident_char(byte) || byte == b'.'
}

fn is_ref_right_boundary(bytes: &[u8], end: usize, allow_colon: bool) -> bool {
    match bytes.get(end).copied() {
        None => true,
        Some(b':') => allow_colon,
        Some(byte) => !is_ident_or_dot(byte) && !matches!(byte, b'$' | b'(' | b'[' | b'!'),
    }
}

fn scan_string(bytes: &[u8], start: usize) -> usize {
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

fn scan_brackets(bytes: &[u8], start: usize) -> usize {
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

fn scan_error_literal(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'/' | b'_')) {
        i += 1;
    }
    if bytes.get(i).is_some_and(|&b| b == b'!' || b == b'?') {
        i += 1;
    }
    i
}

fn scan_quoted_name(formula: &str, start: usize) -> Option<(String, usize)> {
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

fn scan_unquoted_sheet_prefix(formula: &str, start: usize) -> Option<usize> {
    let bytes = formula.as_bytes();
    let mut i = start;
    let mut seen_colon = false;
    let mut part_len = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if is_ident_or_dot(b) {
            let ch = formula[i..].chars().next()?;
            i += ch.len_utf8();
            part_len += 1;
        } else if b == b':' && !seen_colon && part_len > 0 {
            seen_colon = true;
            part_len = 0;
            i += 1;
        } else if b == b'!' && part_len > 0 {
            return Some(i + 1);
        } else {
            return None;
        }
    }
    None
}

fn scan_non_ref_token(formula: &str, start: usize) -> usize {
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

fn scan_any_a1_ref(formula: &str, start: usize) -> Option<(A1Ref, usize)> {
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
    }
    let len = i - letters_start;
    if len == 0 || len > 3 {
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
    }
    if i == digits_start || i - digits_start > 7 {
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

#[cfg(test)]
mod tests {
    use zenkai_types::{LineAxis, LineChange, LineOp};

    use super::shift_formula;

    fn row_op(change: LineChange, at: u32, count: u32) -> LineOp {
        LineOp {
            axis: LineAxis::Row,
            change,
            at,
            count,
        }
    }

    fn col_op(change: LineChange, at: u32, count: u32) -> LineOp {
        LineOp {
            axis: LineAxis::Column,
            change,
            at,
            count,
        }
    }

    #[test]
    fn preserves_structured_refs_strings_functions_and_external_refs() {
        let sheets = vec!["Sheet1".to_string(), "Sheet2".to_string()];
        let formula = r#"IF([@Code]="A1",LOG10($G$1)+Table1[@Price]+[1]Sheet1!A1,B3:B5)"#;
        let shifted = shift_formula(
            formula,
            row_op(LineChange::Insert, 0, 2),
            "Sheet1",
            "Sheet1",
            &sheets,
        )
        .unwrap();
        assert_eq!(
            shifted,
            r#"IF([@Code]="A1",LOG10($G$3)+Table1[@Price]+[1]Sheet1!A1,B5:B7)"#
        );
    }

    #[test]
    fn shifts_ranges_expanding_shrinking_and_turning_deleted_refs_into_ref_error() {
        let sheets = vec!["Sheet1".to_string()];
        assert_eq!(
            shift_formula(
                "SUM(B3:B5)",
                row_op(LineChange::Insert, 3, 2),
                "Sheet1",
                "Sheet1",
                &sheets
            )
            .unwrap(),
            "SUM(B3:B7)"
        );
        assert_eq!(
            shift_formula(
                "SUM(B3:B5)",
                row_op(LineChange::Delete, 3, 1),
                "Sheet1",
                "Sheet1",
                &sheets
            )
            .unwrap(),
            "SUM(B3:B4)"
        );
        assert_eq!(
            shift_formula(
                "SUM(B3:B5)+$G$2",
                row_op(LineChange::Delete, 1, 5),
                "Sheet1",
                "Sheet1",
                &sheets
            )
            .unwrap(),
            "SUM(#REF!)+#REF!"
        );
    }

    #[test]
    fn shifts_cross_sheet_and_quoted_sheet_refs_only_when_their_sheet_moves() {
        let sheets = vec!["Data".to_string(), "Tax's Rate".to_string()];
        let formula = r#"$A$1+'Tax''s Rate'!$B$2:$B$4+Data!C3"#;
        let on_tax = shift_formula(
            formula,
            row_op(LineChange::Insert, 0, 1),
            "Data",
            "Tax's Rate",
            &sheets,
        )
        .unwrap();
        assert_eq!(on_tax, r#"$A$1+'Tax''s Rate'!$B$3:$B$5+Data!C3"#);
        let on_data = shift_formula(
            formula,
            col_op(LineChange::Insert, 0, 2),
            "Data",
            "Data",
            &sheets,
        )
        .unwrap();
        assert_eq!(on_data, r#"$C$1+'Tax''s Rate'!$B$2:$B$4+Data!E3"#);
    }

    #[test]
    fn shifts_whole_columns_and_whole_rows_and_rejects_spanning_3d_refs() {
        let sheets = vec!["S1".to_string(), "S2".to_string(), "S3".to_string()];
        assert_eq!(
            shift_formula(
                "SUM(B:D)+SUM(2:5)",
                col_op(LineChange::Insert, 0, 1),
                "S1",
                "S1",
                &sheets
            )
            .unwrap(),
            "SUM(C:E)+SUM(2:5)"
        );
        assert_eq!(
            shift_formula(
                "SUM(B:D)+SUM(2:5)",
                row_op(LineChange::Delete, 2, 1),
                "S1",
                "S1",
                &sheets
            )
            .unwrap(),
            "SUM(B:D)+SUM(2:4)"
        );
        assert!(
            shift_formula(
                "SUM(S1:S3!A1)",
                row_op(LineChange::Insert, 0, 1),
                "S1",
                "S2",
                &sheets
            )
            .is_none()
        );
    }
}

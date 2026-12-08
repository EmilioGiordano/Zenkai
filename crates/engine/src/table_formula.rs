use ironcalc::base::expressions::utils::number_to_column;
use zenkai_types::{LineAxis, LineOp, MAX_COLS, MAX_ROWS};
use zenkai_xlsx_reader::limits::MAX_FORMULA_CHARS;

use crate::table_formula_scan::{
    A1Ref, CellAddr, is_ident_or_dot, is_token_start, scan_any_a1_ref, scan_brackets,
    scan_error_literal, scan_non_ref_token, scan_quoted_name, scan_string,
    scan_unquoted_sheet_prefix,
};
use crate::table_range::{shift_index, shift_pair};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowAnchor {
    Normal,
    // Excel stores calculatedColumnFormula relative to the first data row. When a row
    // insert or delete touches that row, same-row relative references stay anchored to it
    // while other relative row references cannot be shifted unambiguously.
    FirstDataRow { old_row: u32, new_row: u32 },
}

// Shifts A1 cell, range, whole-column and whole-row references in an OOXML table formula
// (calculatedColumnFormula or totalsRowFormula) while leaving structured references,
// string literals, errors and external-workbook references untouched. Returns None when a
// formula exceeds MAX_FORMULA_CHARS, a 3D reference spans the moved sheet, or a relative
// row reference cannot be anchored unambiguously.
pub(crate) fn shift_formula(
    formula: &str,
    op: LineOp,
    table_sheet: &str,
    moved_sheet: &str,
    all_sheets: &[String],
    anchor: RowAnchor,
) -> Option<String> {
    if formula.len() > MAX_FORMULA_CHARS * 4 || formula.chars().count() > MAX_FORMULA_CHARS {
        return None;
    }
    if op.count == 0 || formula.is_empty() {
        return Some(formula.to_string());
    }
    shift_formula_body(formula, op, table_sheet, moved_sheet, all_sheets, anchor)
}

#[derive(Clone, Copy)]
struct ShiftCtx<'a> {
    op: LineOp,
    moved_sheet: &'a str,
    all_sheets: &'a [String],
    anchor: RowAnchor,
}

fn shift_formula_body(
    formula: &str,
    op: LineOp,
    table_sheet: &str,
    moved_sheet: &str,
    all_sheets: &[String],
    anchor: RowAnchor,
) -> Option<String> {
    let same_sheet = table_sheet.eq_ignore_ascii_case(moved_sheet);
    let ctx = ShiftCtx {
        op,
        moved_sheet,
        all_sheets,
        anchor,
    };
    let bytes = formula.as_bytes();
    let mut out = String::with_capacity(formula.len());
    let mut i = 0;
    let mut no_prefix_before = 0usize;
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
                if let Some(after_bang) =
                    scan_unquoted_sheet_prefix(formula, i, &mut no_prefix_before)
                {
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
                i = emit_sheet_ref(&mut out, formula, i, after_bang, &sheet_name, ctx)?;
            }
            byte if is_token_start(byte) => {
                if byte != b'$'
                    && let Some(after_bang) =
                        scan_unquoted_sheet_prefix(formula, i, &mut no_prefix_before)
                {
                    let name = &formula[i..after_bang - 1];
                    i = emit_sheet_ref(&mut out, formula, i, after_bang, name, ctx)?;
                    continue;
                }
                let left_ok = i == 0 || !is_ident_or_dot(bytes[i - 1]);
                if left_ok && let Some((parsed, ref_end)) = scan_any_a1_ref(formula, i) {
                    emit_ref(
                        &mut out,
                        "",
                        &formula[i..ref_end],
                        parsed,
                        same_sheet.then_some((op, anchor)),
                    )?;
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

fn emit_sheet_ref(
    out: &mut String,
    formula: &str,
    prefix_start: usize,
    after_bang: usize,
    sheet_name: &str,
    ctx: ShiftCtx<'_>,
) -> Option<usize> {
    if let Some((first, last)) = sheet_name.split_once(':') {
        if sheet_in_3d_span(first, last, ctx.moved_sheet, ctx.all_sheets) {
            return None;
        }
        let after_ref = scan_any_a1_ref(formula, after_bang)
            .map(|(_, ref_end)| ref_end)
            .unwrap_or(after_bang);
        out.push_str(&formula[prefix_start..after_ref]);
        return Some(after_ref);
    }
    let should_shift = sheet_name.eq_ignore_ascii_case(ctx.moved_sheet);
    if let Some((parsed, ref_end)) = scan_any_a1_ref(formula, after_bang) {
        emit_ref(
            out,
            &formula[prefix_start..after_bang],
            &formula[after_bang..ref_end],
            parsed,
            should_shift.then_some((ctx.op, ctx.anchor)),
        )?;
        Some(ref_end)
    } else {
        out.push_str(&formula[prefix_start..after_bang]);
        Some(after_bang)
    }
}

enum ShiftOutcome<T> {
    Moved(T),
    RefError,
    Unsupported,
}

fn emit_ref(
    out: &mut String,
    sheet_prefix: &str,
    raw_ref: &str,
    parsed: A1Ref,
    shift: Option<(LineOp, RowAnchor)>,
) -> Option<()> {
    let Some((op, anchor)) = shift else {
        out.push_str(sheet_prefix);
        out.push_str(raw_ref);
        return Some(());
    };
    match shift_a1_ref(parsed, op, anchor) {
        ShiftOutcome::Moved(shifted) => {
            out.push_str(sheet_prefix);
            out.push_str(&shifted);
            Some(())
        }
        ShiftOutcome::RefError => {
            out.push_str("#REF!");
            Some(())
        }
        ShiftOutcome::Unsupported => None,
    }
}

fn shift_row_for_cell(cell: CellAddr, op: LineOp, anchor: RowAnchor) -> ShiftOutcome<u32> {
    let normal = || {
        shift_index(cell.row, op.at, op.count, op.change, MAX_ROWS)
            .map_or(ShiftOutcome::RefError, ShiftOutcome::Moved)
    };
    match anchor {
        RowAnchor::Normal => normal(),
        RowAnchor::FirstDataRow { .. } if cell.row_abs => normal(),
        RowAnchor::FirstDataRow { old_row, new_row } if cell.row == old_row => {
            ShiftOutcome::Moved(new_row)
        }
        RowAnchor::FirstDataRow { .. } => ShiftOutcome::Unsupported,
    }
}

fn shift_rows_for_pair(
    abs1: bool,
    row1: u32,
    abs2: bool,
    row2: u32,
    op: LineOp,
    anchor: RowAnchor,
) -> ShiftOutcome<(u32, u32)> {
    let normal = || {
        shift_pair(row1, row2, op.at, op.count, op.change, MAX_ROWS)
            .map_or(ShiftOutcome::RefError, ShiftOutcome::Moved)
    };
    match anchor {
        RowAnchor::Normal => normal(),
        RowAnchor::FirstDataRow { .. } if abs1 && abs2 => normal(),
        RowAnchor::FirstDataRow { old_row, new_row }
            if !abs1 && !abs2 && row1 == old_row && row2 == old_row =>
        {
            ShiftOutcome::Moved((new_row, new_row))
        }
        RowAnchor::FirstDataRow { .. } => ShiftOutcome::Unsupported,
    }
}

fn shift_a1_ref(reference: A1Ref, op: LineOp, anchor: RowAnchor) -> ShiftOutcome<String> {
    let max_cols = u32::from(MAX_COLS);
    match reference {
        A1Ref::Cell(cell) => {
            let (row, col) = match op.axis {
                LineAxis::Row => match shift_row_for_cell(cell, op, anchor) {
                    ShiftOutcome::Moved(row) => (row, cell.col),
                    ShiftOutcome::RefError => return ShiftOutcome::RefError,
                    ShiftOutcome::Unsupported => return ShiftOutcome::Unsupported,
                },
                LineAxis::Column => {
                    match shift_index(cell.col, op.at, op.count, op.change, max_cols) {
                        Some(col) => (cell.row, col),
                        None => return ShiftOutcome::RefError,
                    }
                }
            };
            match format_cell(CellAddr { row, col, ..cell }) {
                Some(text) => ShiftOutcome::Moved(text),
                None => ShiftOutcome::RefError,
            }
        }
        A1Ref::Range(a, b) => {
            let (r1, r2, c1, c2) = match op.axis {
                LineAxis::Row => {
                    match shift_rows_for_pair(a.row_abs, a.row, b.row_abs, b.row, op, anchor) {
                        ShiftOutcome::Moved((r1, r2)) => (r1, r2, a.col, b.col),
                        ShiftOutcome::RefError => return ShiftOutcome::RefError,
                        ShiftOutcome::Unsupported => return ShiftOutcome::Unsupported,
                    }
                }
                LineAxis::Column => {
                    match shift_pair(a.col, b.col, op.at, op.count, op.change, max_cols) {
                        Some((c1, c2)) => (a.row, b.row, c1, c2),
                        None => return ShiftOutcome::RefError,
                    }
                }
            };
            let (Some(left), Some(right)) = (
                format_cell(CellAddr {
                    row: r1,
                    col: c1,
                    ..a
                }),
                format_cell(CellAddr {
                    row: r2,
                    col: c2,
                    ..b
                }),
            ) else {
                return ShiftOutcome::RefError;
            };
            ShiftOutcome::Moved(format!("{left}:{right}"))
        }
        A1Ref::Cols {
            abs1,
            col1,
            abs2,
            col2,
        } => {
            let (c1, c2) = match op.axis {
                LineAxis::Row => (col1, col2),
                LineAxis::Column => {
                    match shift_pair(col1, col2, op.at, op.count, op.change, max_cols) {
                        Some(pair) => pair,
                        None => return ShiftOutcome::RefError,
                    }
                }
            };
            let (Some(left), Some(right)) = (format_col(abs1, c1), format_col(abs2, c2)) else {
                return ShiftOutcome::RefError;
            };
            ShiftOutcome::Moved(format!("{left}:{right}"))
        }
        A1Ref::Rows {
            abs1,
            row1,
            abs2,
            row2,
        } => {
            let (r1, r2) = match op.axis {
                LineAxis::Row => match shift_rows_for_pair(abs1, row1, abs2, row2, op, anchor) {
                    ShiftOutcome::Moved(pair) => pair,
                    ShiftOutcome::RefError => return ShiftOutcome::RefError,
                    ShiftOutcome::Unsupported => return ShiftOutcome::Unsupported,
                },
                LineAxis::Column => (row1, row2),
            };
            ShiftOutcome::Moved(format!(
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

#[cfg(test)]
mod tests {
    use zenkai_types::{LineAxis, LineChange, LineOp};
    use zenkai_xlsx_reader::limits::MAX_FORMULA_CHARS;

    use super::{RowAnchor, shift_formula, shift_formula_body};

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
            RowAnchor::Normal,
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
                &sheets,
                RowAnchor::Normal,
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
                &sheets,
                RowAnchor::Normal,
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
                &sheets,
                RowAnchor::Normal,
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
            RowAnchor::Normal,
        )
        .unwrap();
        assert_eq!(on_tax, r#"$A$1+'Tax''s Rate'!$B$3:$B$5+Data!C3"#);
        let on_data = shift_formula(
            formula,
            col_op(LineChange::Insert, 0, 2),
            "Data",
            "Data",
            &sheets,
            RowAnchor::Normal,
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
                &sheets,
                RowAnchor::Normal,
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
                &sheets,
                RowAnchor::Normal,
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
                &sheets,
                RowAnchor::Normal,
            )
            .is_none()
        );
    }

    #[test]
    fn rejects_formulas_past_max_formula_chars_and_scans_dotted_runs_linearly() {
        let sheets = vec!["Sheet1".to_string()];
        let over_limit = "1.".repeat(MAX_FORMULA_CHARS / 2 + 1);
        assert!(
            shift_formula(
                &over_limit,
                row_op(LineChange::Insert, 0, 1),
                "Sheet1",
                "Sheet1",
                &sheets,
                RowAnchor::Normal,
            )
            .is_none()
        );
        let at_limit = "1.".repeat(MAX_FORMULA_CHARS / 2);
        assert_eq!(
            shift_formula(
                &at_limit,
                row_op(LineChange::Insert, 0, 1),
                "Sheet1",
                "Sheet1",
                &sheets,
                RowAnchor::Normal,
            )
            .as_deref(),
            Some(at_limit.as_str())
        );
        let huge = "1.".repeat(100_000);
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let res = shift_formula_body(
                &huge,
                row_op(LineChange::Insert, 0, 1),
                "Sheet1",
                "Sheet1",
                &sheets,
                RowAnchor::Normal,
            );
            let _ = sender.send(res.map(|s| s.len()));
        });
        let len = receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(len, Some(200_000));
    }

    #[test]
    fn first_data_row_anchor_keeps_same_row_refs_and_rejects_ambiguous_relative_rows() {
        let sheets = vec!["Sheet1".to_string()];
        let anchor_same = RowAnchor::FirstDataRow {
            old_row: 2,
            new_row: 2,
        };
        assert_eq!(
            shift_formula(
                "B3*2+$G$1+$G$3+SUM(B3:C3)+SUM(3:3)",
                row_op(LineChange::Insert, 2, 1),
                "Sheet1",
                "Sheet1",
                &sheets,
                anchor_same,
            )
            .unwrap(),
            "B3*2+$G$1+$G$4+SUM(B3:C3)+SUM(3:3)"
        );
        assert_eq!(
            shift_formula(
                "B3*2+$G$3+$G$5",
                row_op(LineChange::Delete, 2, 1),
                "Sheet1",
                "Sheet1",
                &sheets,
                anchor_same,
            )
            .unwrap(),
            "B3*2+#REF!+$G$4"
        );
        assert!(
            shift_formula(
                "B2+B3",
                row_op(LineChange::Insert, 2, 1),
                "Sheet1",
                "Sheet1",
                &sheets,
                anchor_same,
            )
            .is_none()
        );
        assert!(
            shift_formula(
                "SUM($B$3:B3)",
                row_op(LineChange::Insert, 2, 1),
                "Sheet1",
                "Sheet1",
                &sheets,
                anchor_same,
            )
            .is_none()
        );
    }

    #[test]
    fn inserting_inside_range_at_sheet_edge_clamps_to_last_row_or_column() {
        let sheets = vec!["Sheet1".to_string()];
        assert_eq!(
            shift_formula(
                "SUM(A1:A1048576)+SUM(A1:A1048575)+SUM(A5:A1048576)+SUM(1:1048576)",
                row_op(LineChange::Insert, 2, 5),
                "Sheet1",
                "Sheet1",
                &sheets,
                RowAnchor::Normal,
            )
            .unwrap(),
            "SUM(A1:A1048576)+SUM(A1:A1048576)+SUM(A10:A1048576)+SUM(1:1048576)"
        );
        assert_eq!(
            shift_formula(
                "SUM(B:XFD)",
                col_op(LineChange::Insert, 3, 2),
                "Sheet1",
                "Sheet1",
                &sheets,
                RowAnchor::Normal,
            )
            .unwrap(),
            "SUM(B:XFD)"
        );
        assert_eq!(
            shift_formula(
                "SUM(A1048576:A1048576)+SUM(XFD:XFD)",
                row_op(LineChange::Insert, 0, 1),
                "Sheet1",
                "Sheet1",
                &sheets,
                RowAnchor::Normal,
            )
            .unwrap(),
            "SUM(#REF!)+SUM(XFD:XFD)"
        );
    }
}

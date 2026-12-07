use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use ironcalc::base::types::{Workbook, Worksheet};
use zenkai_types::{
    CellPos, ColIdx, LineAxis, LineChange, LineOp, MAX_COLS, MAX_ROWS, Range, RowIdx,
};
use zenkai_xlsx_reader::SheetTablePart;

use crate::table_headers::header_matches_at;
use crate::table_xml::{
    ParsedTable, parse_table, rewrite_table_other_sheet, rewrite_table_same_sheet,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CarriedTable {
    pub(crate) rel_id: String,
    pub(crate) part: String,
    pub(crate) name: String,
    pub(crate) range: Range,
    pub(crate) header_rows: u32,
    pub(crate) totals_rows: u32,
    pub(crate) columns: Vec<String>,
    pub(crate) xml: Arc<str>,
    pub(crate) digest: u64,
}

impl CarriedTable {
    fn parsed(&self) -> ParsedTable {
        ParsedTable {
            name: self.name.clone(),
            range: self.range,
            header_rows: self.header_rows,
            totals_rows: self.totals_rows,
            columns: self.columns.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SheetTables {
    Tracked(Vec<CarriedTable>),
    // Tables on this sheet could not be parsed or were not read from a patchable file.
    // Once a row or column moves on the sheet, structured references to them are blocked.
    Unmanaged { dropped_by_move: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MoveOutcome {
    pub(crate) changed: bool,
    pub(crate) dropped_any: bool,
    pub(crate) managed: bool,
}

fn xml_digest(xml: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    xml.hash(&mut hasher);
    hasher.finish()
}

pub(crate) fn build_sheet_tables(
    parts: Option<&[SheetTablePart]>,
    sheet_rel_ids: &[String],
    relationships_kept: bool,
) -> SheetTables {
    let Some(parts) = parts else {
        return SheetTables::Unmanaged {
            dropped_by_move: false,
        };
    };
    if parts.is_empty() {
        return if sheet_rel_ids.is_empty() {
            SheetTables::Tracked(Vec::new())
        } else {
            SheetTables::Unmanaged {
                dropped_by_move: false,
            }
        };
    }
    if !relationships_kept || parts.len() != sheet_rel_ids.len() {
        return SheetTables::Unmanaged {
            dropped_by_move: false,
        };
    }
    let mut by_rel: HashMap<&str, &SheetTablePart> = HashMap::with_capacity(parts.len());
    for part in parts {
        if by_rel.insert(part.rel_id.as_str(), part).is_some() {
            return SheetTables::Unmanaged {
                dropped_by_move: false,
            };
        }
    }
    let mut ordered = Vec::with_capacity(sheet_rel_ids.len());
    for rel_id in sheet_rel_ids {
        let Some(part) = by_rel.remove(rel_id.as_str()) else {
            return SheetTables::Unmanaged {
                dropped_by_move: false,
            };
        };
        let Some(parsed) = parse_table(&part.xml) else {
            return SheetTables::Unmanaged {
                dropped_by_move: false,
            };
        };
        ordered.push(CarriedTable {
            rel_id: part.rel_id.clone(),
            part: part.part.clone(),
            name: parsed.name,
            range: parsed.range,
            header_rows: parsed.header_rows,
            totals_rows: parsed.totals_rows,
            columns: parsed.columns,
            digest: xml_digest(&part.xml),
            xml: Arc::from(part.xml.as_str()),
        });
    }
    SheetTables::Tracked(ordered)
}

pub(crate) fn shift_table_range(
    range: Range,
    header_rows: u32,
    totals_rows: u32,
    op: LineOp,
) -> Option<Range> {
    if header_rows > 1 || totals_rows > 1 || header_rows + totals_rows >= range.rows() {
        return None;
    }
    if op.count == 0 {
        return Some(range);
    }
    let r1 = range.start.row.get();
    let r2 = range.end.row.get();
    let c1 = u32::from(range.start.col.get());
    let c2 = u32::from(range.end.col.get());
    let max_cols = u32::from(MAX_COLS);
    match (op.axis, op.change) {
        (LineAxis::Row, LineChange::Insert) => {
            let (nr1, nr2) = if op.at <= r1 {
                (r1.checked_add(op.count)?, r2.checked_add(op.count)?)
            } else if op.at <= r2 {
                (r1, r2.checked_add(op.count)?)
            } else {
                (r1, r2)
            };
            if nr2 >= MAX_ROWS {
                return None;
            }
            Some(Range::new(
                CellPos::new(RowIdx::new(nr1)?, range.start.col),
                CellPos::new(RowIdx::new(nr2)?, range.end.col),
            ))
        }
        (LineAxis::Row, LineChange::Delete) => {
            let del_first = op.at;
            let del_last = op.at.saturating_add(op.count).saturating_sub(1);
            if del_first > r2 {
                return Some(range);
            }
            if del_last < r1 {
                let nr1 = r1.checked_sub(op.count)?;
                let nr2 = r2.checked_sub(op.count)?;
                return Some(Range::new(
                    CellPos::new(RowIdx::new(nr1)?, range.start.col),
                    CellPos::new(RowIdx::new(nr2)?, range.end.col),
                ));
            }
            if header_rows > 0 && del_first < r1 + header_rows && del_last >= r1 {
                return None;
            }
            if totals_rows > 0 && del_first <= r2 && del_last >= r2 + 1 - totals_rows {
                return None;
            }
            let data_first = r1 + header_rows;
            let data_last = r2 - totals_rows;
            let ov_start = del_first.max(data_first);
            let ov_end = del_last.min(data_last);
            let deleted_data = if ov_start <= ov_end {
                ov_end - ov_start + 1
            } else {
                0
            };
            let remaining_data = (data_last - data_first + 1).checked_sub(deleted_data)?;
            if remaining_data == 0 {
                return None;
            }
            let map_row = |row: u32| -> Option<u32> {
                if row < del_first {
                    Some(row)
                } else if row > del_last {
                    Some(row - op.count)
                } else {
                    None
                }
            };
            let nr1 = map_row(r1).unwrap_or(del_first);
            let nr2 = map_row(r2).unwrap_or(del_first.checked_sub(1)?);
            if nr1 > nr2 {
                return None;
            }
            Some(Range::new(
                CellPos::new(RowIdx::new(nr1)?, range.start.col),
                CellPos::new(RowIdx::new(nr2)?, range.end.col),
            ))
        }
        (LineAxis::Column, LineChange::Insert) => {
            if op.at <= c1 {
                let nc1 = c1.checked_add(op.count)?;
                let nc2 = c2.checked_add(op.count)?;
                if nc2 >= max_cols {
                    return None;
                }
                Some(Range::new(
                    CellPos::new(range.start.row, ColIdx::new(u16::try_from(nc1).ok()?)?),
                    CellPos::new(range.end.row, ColIdx::new(u16::try_from(nc2).ok()?)?),
                ))
            } else if op.at > c2 {
                Some(range)
            } else {
                None
            }
        }
        (LineAxis::Column, LineChange::Delete) => {
            let del_first = op.at;
            let del_last = op.at.saturating_add(op.count).saturating_sub(1);
            if del_last < c1 {
                let nc1 = c1.checked_sub(op.count)?;
                let nc2 = c2.checked_sub(op.count)?;
                Some(Range::new(
                    CellPos::new(range.start.row, ColIdx::new(u16::try_from(nc1).ok()?)?),
                    CellPos::new(range.end.row, ColIdx::new(u16::try_from(nc2).ok()?)?),
                ))
            } else if del_first > c2 {
                Some(range)
            } else {
                None
            }
        }
    }
}

pub(crate) fn merged_ranges(sheet: &Worksheet) -> Option<Vec<Range>> {
    sheet
        .merge_cells
        .iter()
        .map(|text| Range::parse_a1(text))
        .collect()
}

pub(crate) fn tables_valid_on_sheet(
    tables: &[CarriedTable],
    book: &Workbook,
    sheet: &Worksheet,
) -> bool {
    if tables.is_empty() {
        return true;
    }
    let Some(merges) = merged_ranges(sheet) else {
        return false;
    };
    for (i, table) in tables.iter().enumerate() {
        if !header_matches_at(book, sheet, table.range, table.header_rows, &table.columns) {
            return false;
        }
        if merges.iter().any(|merge| merge.intersects(&table.range)) {
            return false;
        }
        if tables[i + 1..]
            .iter()
            .any(|other| other.range.intersects(&table.range))
        {
            return false;
        }
    }
    true
}

pub(crate) fn move_same_sheet(
    state: &mut SheetTables,
    op: LineOp,
    sheet: &Worksheet,
    book: &Workbook,
    all_sheets: &[String],
) -> MoveOutcome {
    match state {
        SheetTables::Unmanaged { dropped_by_move } => {
            let changed = !*dropped_by_move;
            *dropped_by_move = true;
            MoveOutcome {
                changed,
                dropped_any: false,
                managed: false,
            }
        }
        SheetTables::Tracked(tables) if tables.is_empty() => MoveOutcome {
            changed: false,
            dropped_any: false,
            managed: false,
        },
        SheetTables::Tracked(tables) => {
            let mut candidates: Vec<Option<CarriedTable>> = Vec::with_capacity(tables.len());
            let mut dropped_any = false;
            let mut changed = false;
            for table in tables.iter() {
                let shifted =
                    shift_table_range(table.range, table.header_rows, table.totals_rows, op)
                        .and_then(|new_range| {
                            let new_xml = rewrite_table_same_sheet(
                                &table.xml,
                                &table.parsed(),
                                new_range,
                                op,
                                &sheet.name,
                                all_sheets,
                            )?;
                            Some((new_range, new_xml))
                        });
                match shifted {
                    Some((new_range, new_xml)) => {
                        let new_digest = xml_digest(&new_xml);
                        if new_range != table.range || new_digest != table.digest {
                            changed = true;
                        }
                        candidates.push(Some(CarriedTable {
                            range: new_range,
                            digest: new_digest,
                            xml: Arc::from(new_xml),
                            ..table.clone()
                        }));
                    }
                    None => {
                        dropped_any = true;
                        changed = true;
                        candidates.push(None);
                    }
                }
            }
            let mut drop_flags = vec![false; candidates.len()];
            for (i, cand_a) in candidates.iter().enumerate() {
                let Some(a) = cand_a else {
                    continue;
                };
                for (offset, cand_b) in candidates[i + 1..].iter().enumerate() {
                    if let Some(b) = cand_b
                        && a.range.intersects(&b.range)
                    {
                        drop_flags[i] = true;
                        drop_flags[i + 1 + offset] = true;
                    }
                }
            }
            match merged_ranges(sheet) {
                Some(merges) => {
                    for (i, cand) in candidates.iter().enumerate() {
                        if let Some(table) = cand
                            && merges.iter().any(|merge| merge.intersects(&table.range))
                        {
                            drop_flags[i] = true;
                        }
                    }
                }
                None => drop_flags.fill(true),
            }
            for (i, cand) in candidates.iter().enumerate() {
                if let Some(table) = cand
                    && !header_matches_at(
                        book,
                        sheet,
                        table.range,
                        table.header_rows,
                        &table.columns,
                    )
                {
                    drop_flags[i] = true;
                }
            }
            let mut next = Vec::with_capacity(candidates.len());
            for (cand, drop_it) in candidates.into_iter().zip(drop_flags) {
                if let Some(table) = cand {
                    if drop_it {
                        dropped_any = true;
                        changed = true;
                    } else {
                        next.push(table);
                    }
                }
            }
            if changed {
                *tables = next;
            }
            MoveOutcome {
                changed,
                dropped_any,
                managed: true,
            }
        }
    }
}

pub(crate) fn move_other_sheet(
    state: &mut SheetTables,
    op: LineOp,
    table_sheet: &str,
    moved_sheet: &str,
    all_sheets: &[String],
) -> MoveOutcome {
    let SheetTables::Tracked(tables) = state else {
        return MoveOutcome {
            changed: false,
            dropped_any: false,
            managed: false,
        };
    };
    if tables.is_empty() {
        return MoveOutcome {
            changed: false,
            dropped_any: false,
            managed: false,
        };
    }
    let mut next = Vec::with_capacity(tables.len());
    let mut changed = false;
    let mut dropped_any = false;
    for table in tables.iter() {
        match rewrite_table_other_sheet(&table.xml, op, table_sheet, moved_sheet, all_sheets) {
            Some(Some(new_xml)) => {
                changed = true;
                let new_digest = xml_digest(&new_xml);
                next.push(CarriedTable {
                    digest: new_digest,
                    xml: Arc::from(new_xml),
                    ..table.clone()
                });
            }
            Some(None) => next.push(table.clone()),
            None => {
                changed = true;
                dropped_any = true;
            }
        }
    }
    if changed {
        *tables = next;
    }
    MoveOutcome {
        changed,
        dropped_any,
        managed: true,
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::{LineAxis, LineChange, LineOp, Range};

    use super::shift_table_range;

    fn r(a1: &str) -> Range {
        Range::parse_a1(a1).unwrap()
    }

    fn op(axis: LineAxis, change: LineChange, at: u32, count: u32) -> LineOp {
        LineOp {
            axis,
            change,
            at,
            count,
        }
    }

    #[test]
    fn row_inserts_shift_above_grow_inside_and_ignore_below() {
        let base = r("B3:D7");
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Insert, 0, 2)),
            Some(r("B5:D9"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Insert, 2, 1)),
            Some(r("B4:D8"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Insert, 3, 2)),
            Some(r("B3:D9"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Insert, 6, 1)),
            Some(r("B3:D8"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Insert, 7, 3)),
            Some(base)
        );
    }

    #[test]
    fn row_deletes_shift_shrink_or_fallback_when_header_totals_or_all_data_go() {
        let base = r("B3:D7");
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 0, 2)),
            Some(r("B1:D5"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 4, 1)),
            Some(r("B3:D6"))
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 7, 2)),
            Some(base)
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 2, 1)),
            None
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 6, 1)),
            None
        );
        assert_eq!(
            shift_table_range(base, 1, 1, op(LineAxis::Row, LineChange::Delete, 3, 3)),
            None
        );
        assert_eq!(
            shift_table_range(
                r("B3:D6"),
                1,
                0,
                op(LineAxis::Row, LineChange::Delete, 4, 5)
            ),
            Some(r("B3:D4"))
        );
    }

    #[test]
    fn column_changes_shift_left_ignore_right_and_fallback_when_touching() {
        let base = r("C2:E5");
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Insert, 0, 2)),
            Some(r("E2:G5"))
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Insert, 2, 1)),
            Some(r("D2:F5"))
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Insert, 5, 2)),
            Some(base)
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Insert, 3, 1)),
            None
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Insert, 4, 1)),
            None
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Delete, 0, 2)),
            Some(r("A2:C5"))
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Delete, 5, 2)),
            Some(base)
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Delete, 2, 1)),
            None
        );
        assert_eq!(
            shift_table_range(base, 1, 0, op(LineAxis::Column, LineChange::Delete, 4, 1)),
            None
        );
    }
}

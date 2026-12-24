use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use ironcalc::base::LostColumns;
use ironcalc::base::expressions::parser::structured_reference::TableMoves;
use ironcalc::base::types::{Workbook, Worksheet};
use zenkai_types::{Language, LineOp, Range};
use zenkai_xlsx_reader::SheetTablePart;

use crate::kept_beside::Weight;
use crate::table_columns::{columns_after, edit_columns, formulas_without};
use crate::table_headers::header_matches_at;
use crate::table_range::{mark_range_conflicts, shift_table_range};
use crate::table_xml::{
    ParsedTable, format_table_range, parse_table, rewrite_table_other_sheet,
    rewrite_table_same_sheet,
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

impl SheetTables {
    fn list(&self) -> &[CarriedTable] {
        match self {
            SheetTables::Tracked(tables) => tables,
            SheetTables::Unmanaged { .. } => &[],
        }
    }

    pub(crate) fn texts(&self) -> impl Iterator<Item = &Arc<str>> {
        self.list().iter().map(|table| &table.xml)
    }

    pub(crate) fn weigh(&self, weight: &mut Weight) {
        weight.texts(self.texts());
        weight.allocation(size_of_val(self.list()));
        for table in self.list() {
            for text in [&table.rel_id, &table.part, &table.name] {
                weight.string(text);
            }
            weight.list(&table.columns);
            table
                .columns
                .iter()
                .for_each(|column| weight.string(column));
        }
    }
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

// The tables of the edited sheet that `op` moves or resizes, with the range each covers
// after it, known before the edit runs. A table the checks after the edit drop is still in:
// formulas naming it are then written as the ranges it covered there.
pub(crate) fn table_moves(state: &SheetTables, op: LineOp, language: Language) -> TableMoves {
    let mut moves = TableMoves::default();
    let SheetTables::Tracked(tables) = state else {
        return moves;
    };
    for table in tables {
        if let Some(range) =
            shift_table_range(table.range, table.header_rows, table.totals_rows, op)
            && range != table.range
        {
            moves.insert(&table.name, format_table_range(range));
            if let Some(columns) = columns_after(&table.columns, table.range, op, language) {
                moves.set_columns(&table.name, columns);
            }
        }
    }
    moves
}

// `lost` holds the columns the edit deletes from the tables of its sheet, and those it inserts
// are named in `language`.
pub(crate) fn move_same_sheet(
    state: &mut SheetTables,
    op: LineOp,
    language: Language,
    lost: &LostColumns,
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
                let columns = columns_after(&table.columns, table.range, op, language);
                let without_lost = formulas_without(&table.xml, &table.name, lost);
                let xml = without_lost.as_deref().unwrap_or(&table.xml);
                let shifted =
                    shift_table_range(table.range, table.header_rows, table.totals_rows, op)
                        .and_then(|new_range| {
                            let edited = match &columns {
                                Some(names) => {
                                    Some(edit_columns(xml, names, table.range, new_range, op)?)
                                }
                                None => None,
                            };
                            let new_xml = rewrite_table_same_sheet(
                                edited.as_deref().unwrap_or(xml),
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
                            columns: columns.unwrap_or_else(|| table.columns.clone()),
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
            mark_range_conflicts(&candidates, sheet, &mut drop_flags);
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
    lost: &LostColumns,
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
        let without_lost = formulas_without(&table.xml, &table.name, lost);
        let xml = without_lost.as_deref().unwrap_or(&table.xml);
        let shifted = rewrite_table_other_sheet(xml, op, table_sheet, moved_sheet, all_sheets);
        match shifted.map(|new_xml| new_xml.or(without_lost)) {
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

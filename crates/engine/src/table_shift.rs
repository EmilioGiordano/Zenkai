use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use ironcalc::base::expressions::parser::structured_reference::TableMoves;
use ironcalc::base::types::{Workbook, Worksheet};
use ironcalc::base::{ColumnRenames, LostColumns, SheetTaken};
use zenkai_types::{Language, LineOp, Range};
use zenkai_xlsx_reader::{SheetRenames, SheetTablePart, with_sheets_renamed_in_xml};

use crate::kept_beside::Weight;
use crate::table_cells::TablesAsCells;
use crate::table_columns::{
    columns_after, edit_columns, formulas_with_sheet_taken, formulas_without, inserted_inside,
};
use crate::table_header_names::with_columns_renamed;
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
    // Of `xml`, kept while only the names of sheets change in it: a save gives them to the
    // file's own copy of the part.
    pub(crate) digest: u64,
    // A formula names a sheet renamed or deleted since in a way that could not be followed, as
    // in a span of sheets, so `xml` may hold the old name.
    pub(crate) behind: bool,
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

    pub(crate) fn with_xml(&self, xml: String) -> CarriedTable {
        CarriedTable {
            digest: xml_digest(&xml),
            xml: xml.into(),
            ..self.clone()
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
    pub(crate) fn list(&self) -> &[CarriedTable] {
        match self {
            SheetTables::Tracked(tables) => tables,
            SheetTables::Unmanaged { .. } => &[],
        }
    }

    // Gives the formulas of the tables the new names. Returns the tables as they were when one
    // changes.
    pub(crate) fn rename_sheets(&mut self, renames: &SheetRenames) -> Option<SheetTables> {
        self.replace(
            |table| match with_sheets_renamed_in_xml(&table.xml, renames) {
                Ok(renamed) => Some(CarriedTable {
                    xml: renamed?.into(),
                    ..table.clone()
                }),
                Err(error) => {
                    // No save writes this text: one into the file that holds the part refuses to.
                    tracing::debug!(%error, table = table.name, "a renamed sheet is not followed");
                    Some(CarriedTable {
                        behind: true,
                        ..table.clone()
                    })
                }
            },
        )
    }

    // Gives the formulas of the tables what is left of them once `sheet` is deleted, with its
    // tables, which are in `lost`, or moved. Returns the tables as they were when one changes.
    pub(crate) fn follow_sheet(
        &mut self,
        sheet: &SheetTaken<'_>,
        lost: &LostColumns,
    ) -> Option<SheetTables> {
        // A name no sheet can have, to find what still reads a deleted one or cannot be read.
        let removed = SheetRenames::new([(sheet.sheet_name(), "?")]).among(sheet.sheet_names());
        self.replace(|table| {
            let left = formulas_with_sheet_taken(&table.xml, sheet, lost);
            let text = left.as_deref().unwrap_or(&table.xml);
            let behind = match with_sheets_renamed_in_xml(text, &removed) {
                Ok(still_read) => sheet.is_deletion() && still_read.is_some(),
                Err(_) => true,
            };
            if left.is_none() && !behind {
                return None;
            }
            Some(CarriedTable {
                behind: table.behind || behind,
                ..left.map_or_else(|| table.clone(), |xml| table.with_xml(xml))
            })
        })
    }

    // Gives the columns their new names. Returns the tables as they were when one changes.
    pub(crate) fn rename_columns(&mut self, renames: &ColumnRenames) -> Option<SheetTables> {
        self.replace(|table| with_columns_renamed(table, renames))
    }

    // Writes the tables that are gone as their cells in the formulas of the tables, on `sheet`.
    // Returns whether one changes.
    pub(crate) fn read_cells(&mut self, cells: &mut TablesAsCells<'_>, sheet: &str) -> bool {
        let before = self.replace(|table| {
            let xml = cells.in_formulas_of(table, sheet)?;
            Some(CarriedTable {
                digest: xml_digest(&xml),
                xml: xml.into(),
                ..table.clone()
            })
        });
        before.is_some()
    }

    // Puts what `changed` gives in place of each table, `None` for one that stays. Returns the
    // tables as they were when one changes.
    fn replace(
        &mut self,
        changed: impl FnMut(&CarriedTable) -> Option<CarriedTable>,
    ) -> Option<SheetTables> {
        let SheetTables::Tracked(tables) = self else {
            return None;
        };
        let changed: Vec<Option<CarriedTable>> = tables.iter().map(changed).collect();
        if changed.iter().all(Option::is_none) {
            return None;
        }
        let before = SheetTables::Tracked(tables.clone());
        for (table, changed) in tables.iter_mut().zip(changed) {
            if let Some(changed) = changed {
                *table = changed;
            }
        }
        Some(before)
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

pub(crate) fn xml_digest(xml: &str) -> u64 {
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
            behind: false,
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

// `table` after `op` on its sheet, `None` when its part cannot follow the edit.
fn moved_table(
    table: &CarriedTable,
    op: LineOp,
    language: Language,
    lost: &LostColumns,
    sheet: &str,
    all_sheets: &[String],
) -> Option<CarriedTable> {
    let range = shift_table_range(table.range, table.header_rows, table.totals_rows, op)?;
    let columns = columns_after(&table.columns, table.range, op, language);
    let without_lost = formulas_without(&table.xml, &table.name, lost);
    let xml = without_lost.as_deref().unwrap_or(&table.xml);
    let edited = match &columns {
        Some(names) => Some(edit_columns(xml, names, table.range, range, op)?),
        None => None,
    };
    let xml = rewrite_table_same_sheet(
        edited.as_deref().unwrap_or(xml),
        &table.parsed(),
        range,
        op,
        sheet,
        all_sheets,
    )?;
    Some(CarriedTable {
        range,
        digest: xml_digest(&xml),
        xml: Arc::from(xml),
        columns: columns.unwrap_or_else(|| table.columns.clone()),
        ..table.clone()
    })
}

// Which tables meet another one or a merged cell, or have header cells that do not hold their
// columns.
fn misplaced(tables: &[Option<CarriedTable>], sheet: &Worksheet, book: &Workbook) -> Vec<bool> {
    let mut flags = vec![false; tables.len()];
    mark_range_conflicts(tables, sheet, &mut flags);
    for (table, flag) in tables.iter().zip(&mut flags) {
        *flag |= table.as_ref().is_some_and(|table| {
            !header_matches_at(book, sheet, table.range, table.header_rows, &table.columns)
        });
    }
    flags
}

// The tables that take the columns `op` inserts, as `move_same_sheet` will leave them, known
// before the edit runs. A misplaced table is one already, as an insert inside a table changes
// neither what it meets nor its own header cells.
pub(crate) fn tables_taking_columns(
    state: &SheetTables,
    op: LineOp,
    language: Language,
    sheet: &Worksheet,
    book: &Workbook,
) -> Vec<CarriedTable> {
    let tables = state.list();
    let takes = |table: &CarriedTable| inserted_inside(table.range, op).is_some();
    if !tables.iter().any(takes) {
        return Vec::new();
    }
    let all_sheets: Vec<String> = book.worksheets.iter().map(|ws| ws.name.clone()).collect();
    let standing: Vec<Option<CarriedTable>> = tables.iter().cloned().map(Some).collect();
    let lost = LostColumns::default();
    tables
        .iter()
        .zip(misplaced(&standing, sheet, book))
        .filter(|(table, misplaced)| takes(table) && !misplaced)
        .filter_map(|(table, _)| moved_table(table, op, language, &lost, &sheet.name, &all_sheets))
        .collect()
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
                dropped_any: changed,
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
                let moved = moved_table(table, op, language, lost, &sheet.name, all_sheets);
                match &moved {
                    Some(moved) => {
                        changed |= moved.range != table.range || moved.digest != table.digest;
                    }
                    None => {
                        dropped_any = true;
                        changed = true;
                    }
                }
                candidates.push(moved);
            }
            let drop_flags = misplaced(&candidates, sheet, book);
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

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use ironcalc::base::types::{Cell, Workbook};

use crate::ReadError;
use crate::formulas::Converted;
use crate::sheet_data::{FormulaEvent, SheetCells, unreadable};

fn unsupported(what: &str) -> ReadError {
    ReadError::Unsupported(what.to_string())
}

fn index(value: usize) -> Result<i32, ReadError> {
    i32::try_from(value).map_err(|_| unsupported("more entries than an index can hold"))
}

pub(crate) struct Filled {
    // By sheet, the number of each formula its part writes as a shared one.
    pub(crate) shared_formulas: Vec<Vec<i32>>,
    pub(crate) text_runs: BTreeMap<usize, Arc<str>>,
}

// Puts the cells into the workbook IronCalc built from the stub, numbering strings and
// formulas in document order, sheet after sheet, exactly as its importer does.
pub(crate) fn fill(
    workbook: &mut Workbook,
    sheets: Vec<SheetCells>,
    converted: Converted,
    shared_runs: &BTreeMap<usize, Arc<str>>,
) -> Result<Filled, ReadError> {
    let mut shared_by_sheet = Vec::with_capacity(sheets.len());
    // The workbook's own strings are only borrowed, never cloned: fresh strings are
    // collected per sheet and appended once, after every lookup is done.
    let base = index(workbook.shared_strings.len())?;
    let mut existing: HashMap<&str, i32> = HashMap::with_capacity(workbook.shared_strings.len());
    // A plain text of a cell must not take the fonts of one of the list with the same letters.
    let plain = |(position, _): &(usize, &String)| !shared_runs.contains_key(position);
    for (position, text) in workbook.shared_strings.iter().enumerate().filter(plain) {
        existing.insert(text.as_str(), index(position)?);
    }
    let mut fresh: HashMap<Arc<str>, i32> = HashMap::new();
    let mut fresh_order: Vec<Arc<str>> = Vec::new();
    let mut text_runs = BTreeMap::new();
    let mut with_fonts: HashMap<Arc<str>, i32> = HashMap::new();
    let mut plain_twins: Vec<Arc<str>> = Vec::new();
    for ((worksheet, cells), ids) in workbook
        .worksheets
        .iter_mut()
        .zip(sheets)
        .zip(&converted.per_sheet)
    {
        if !worksheet.sheet_data.is_empty()
            || !worksheet.rows.is_empty()
            || !worksheet.shared_formulas.is_empty()
        {
            return Err(unsupported("cells outside sheetData"));
        }
        let known_styles = workbook.styles.cell_xfs.len();
        if !usize::try_from(cells.highest_style).is_ok_and(|style| style < known_styles) {
            return Err(unsupported("a style past cellXfs"));
        }
        let mut local = Vec::with_capacity(cells.strings.len());
        for string in &cells.strings {
            let found: &str = &string.text;
            if let Some(fonts) = &string.fonts {
                if let Some(global) = with_fonts.get(&fonts.source) {
                    local.push(*global);
                    continue;
                }
                let global = base
                    .checked_add(index(fresh_order.len())?)
                    .ok_or_else(|| unreadable("too many strings"))?;
                if let Some(runs) = &fonts.runs {
                    let number = workbook.shared_strings.len() + fresh_order.len();
                    text_runs.insert(number, Arc::clone(runs));
                }
                with_fonts.insert(Arc::clone(&fonts.source), global);
                fresh_order.push(Arc::clone(&string.text));
                plain_twins.push(Arc::clone(&string.text));
                local.push(global);
                continue;
            }
            let global = match existing.get(found) {
                Some(global) => *global,
                None => match fresh.get(found) {
                    Some(global) => *global,
                    None => {
                        let global = base
                            .checked_add(index(fresh_order.len())?)
                            .ok_or_else(|| unreadable("too many strings"))?;
                        let shared: Arc<str> = Arc::from(found);
                        fresh_order.push(shared.clone());
                        fresh.insert(shared, global);
                        global
                    }
                },
            };
            local.push(global);
        }
        let (shared_formulas, resolved) =
            resolve_formulas(&cells.events, ids, &converted.distinct)?;
        shared_by_sheet.push(written_as_shared(&cells.events, &resolved));

        let mut data = cells.data;
        for slot in &cells.string_cells {
            let Some(Cell::SharedString { si, .. }) = data.get_mut(slot.row, slot.column) else {
                return Err(unsupported("a lost string"));
            };
            *si = *usize::try_from(*si)
                .ok()
                .and_then(|index| local.get(index))
                .ok_or_else(|| unsupported("a lost string"))?;
        }
        for slot in &cells.formula_cells {
            let Some(f) = data
                .get_mut(slot.row, slot.column)
                .and_then(Cell::formula_mut)
            else {
                return Err(unsupported("a lost formula"));
            };
            *f = *usize::try_from(*f)
                .ok()
                .and_then(|event| resolved.get(event))
                .ok_or_else(|| unsupported("a lost formula"))?;
        }
        worksheet.sheet_data = data;
        worksheet.rows = cells.rows;
        // IronCalc's importer counted the filter's hidden rows before the rows were here.
        worksheet.mark_filtered_rows();
        worksheet.shared_formulas = shared_formulas;
    }
    // A typed text, and a plain one of a cell once the file is saved and opened again, take the
    // last string equal to them, which must not be one with fonts.
    let mut twinned = HashSet::new();
    plain_twins.retain(|text| twinned.insert(Arc::clone(text)));
    index(workbook.shared_strings.len() + fresh_order.len() + plain_twins.len())?;
    fresh_order.append(&mut plain_twins);
    workbook
        .shared_strings
        .extend(fresh_order.into_iter().map(|text| text.to_string()));
    Ok(Filled {
        shared_formulas: shared_by_sheet,
        text_runs,
    })
}

fn written_as_shared(events: &[FormulaEvent], resolved: &[i32]) -> Vec<i32> {
    let mut shared: Vec<i32> = events
        .iter()
        .zip(resolved)
        .filter(|(event, _)| matches!(event, FormulaEvent::SharedAnchor { .. }))
        .map(|(_, formula)| *formula)
        .collect();
    shared.sort_unstable();
    shared.dedup();
    shared
}

// IronCalc keeps one list of formulas per sheet and reuses an entry with the same text. A
// shared formula's child met before its anchor gets an empty placeholder; the anchor then
// inserts before it and shifts every later index, which this reader leaves to IronCalc.
fn resolve_formulas(
    events: &[FormulaEvent],
    ids: &[u32],
    distinct: &[Arc<str>],
) -> Result<(Vec<String>, Vec<i32>), ReadError> {
    let mut formulas: Vec<String> = Vec::new();
    let mut first: HashMap<&str, i32> = HashMap::new();
    let mut shared: HashMap<i32, i32> = HashMap::new();
    let mut resolved = Vec::with_capacity(events.len());
    let text_of = |job: usize| -> Result<&str, ReadError> {
        ids.get(job)
            .and_then(|id| distinct.get(*id as usize))
            .map(|text| &text[..])
            .ok_or_else(|| unsupported("a lost formula"))
    };
    for event in events {
        let found = match event {
            FormulaEvent::Convert { job } => {
                let text = text_of(*job)?;
                add_once(&mut formulas, &mut first, text)?
            }
            FormulaEvent::SharedAnchor { si, job } => {
                if shared.contains_key(si) {
                    return Err(unsupported("a shared formula anchor after its children"));
                }
                let text = text_of(*job)?;
                let found = add_once(&mut formulas, &mut first, text)?;
                shared.insert(*si, found);
                found
            }
            FormulaEvent::SharedChild { si } => match shared.get(si) {
                Some(found) => *found,
                None => {
                    let placeholder = index(formulas.len())?;
                    formulas.push(String::new());
                    first.entry("").or_insert(placeholder);
                    shared.insert(*si, placeholder);
                    placeholder
                }
            },
        };
        resolved.push(found);
    }
    Ok((formulas, resolved))
}

fn add_once<'t>(
    formulas: &mut Vec<String>,
    first: &mut HashMap<&'t str, i32>,
    text: &'t str,
) -> Result<i32, ReadError> {
    if let Some(found) = first.get(text) {
        return Ok(*found);
    }
    let found = index(formulas.len())?;
    formulas.push(text.to_string());
    first.insert(text, found);
    Ok(found)
}

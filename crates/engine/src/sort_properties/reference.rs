// A sort written apart from the one it checks: the order of the rows, where each goes, and what
// the sheet holds afterwards.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use super::landed_formula::landed_on;
use super::sheets::{Case, Command, Header};
use super::state::{SheetState, StoredCell, Value};

// Numbers, texts, logicals, errors.
fn kind(value: &Value) -> Option<u8> {
    match value {
        Value::Nothing => None,
        Value::Number(_) => Some(0),
        Value::Text(_) => Some(1),
        Value::Bool(_) => Some(2),
        Value::Error(_) => Some(3),
        Value::Other(kept) => panic!("no order is known for {kept}"),
    }
}

fn ascending(one: &Value, two: &Value) -> Ordering {
    match (one, two) {
        (Value::Number(one), Value::Number(two)) => one.partial_cmp(two).unwrap(),
        (Value::Text(one), Value::Text(two)) => {
            let letters = |text: &str| {
                text.chars()
                    .flat_map(char::to_lowercase)
                    .collect::<Vec<_>>()
            };
            letters(one).cmp(&letters(two))
        }
        (Value::Bool(one), Value::Bool(two)) => one.cmp(two),
        _ => kind(one).cmp(&kind(two)),
    }
}

// Blanks go last either way.
fn in_order(one: &Value, two: &Value, descending: bool) -> Ordering {
    match (kind(one), kind(two)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        _ if descending => ascending(two, one),
        _ => ascending(one, two),
    }
}

// The rows the sort may move: not the header, nor one that does not show, whatever hid it.
fn movable(case: &Case, before: &SheetState) -> Vec<i32> {
    let (rows, _) = case.lines();
    let first = *rows.start();
    let header = case.header == Header::Titles || case.command == Command::OfFilter;
    rows.filter(|row| !(header && *row == first) && !before.hidden(*row))
        .collect()
}

// The row each movable row lands on.
pub(super) fn landings(case: &Case, before: &SheetState) -> BTreeMap<i32, i32> {
    let rows = movable(case, before);
    let key = i32::from(case.key) + 1;
    let value = |row: i32| {
        before
            .cells
            .get(&(row, key))
            .map_or(&Value::Nothing, |cell| &cell.value)
    };
    let mut sources = rows.clone();
    sources
        .sort_by(|one, two| in_order(value(*one), value(*two), case.descending).then(one.cmp(two)));
    sources.into_iter().zip(rows).collect()
}

// The cells of the sheet after the sort, the results of its formulas left as they were.
pub(super) fn sorted_cells(case: &Case, before: &SheetState) -> BTreeMap<(i32, i32), StoredCell> {
    let (_, columns) = case.lines();
    let landings = landings(case, before);
    let mut cells = before.cells.clone();
    cells.retain(|(row, column), _| !(landings.contains_key(row) && columns.contains(column)));
    for (source, target) in &landings {
        for column in columns.clone() {
            let shown = before.slot_style(*source, column);
            let landed = match before.cells.get(&(*source, column)) {
                Some(cell) => StoredCell {
                    formula: cell
                        .formula
                        .as_ref()
                        .map(|formula| landed_on(formula, *source, *target)),
                    ..cell.clone()
                },
                // Row formats stay with the sheet, so an empty slot takes along what it shows.
                None if shown != before.slot_style(*target, column) => StoredCell {
                    value: Value::Nothing,
                    formula: None,
                    fonts: None,
                    style: shown.clone(),
                },
                None => continue,
            };
            cells.insert((*target, column), landed);
        }
    }
    cells
}

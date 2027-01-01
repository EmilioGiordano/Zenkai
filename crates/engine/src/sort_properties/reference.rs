// A sort written apart from the one it checks: where each row goes, by counting the rows that go
// before it, and what the sheet holds afterwards.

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

fn goes_before(one: &Value, two: &Value, descending: bool) -> bool {
    match (kind(one), kind(two)) {
        (None, _) => false,
        (Some(_), None) => true,
        _ if descending => ascending(one, two) == Ordering::Greater,
        _ => ascending(one, two) == Ordering::Less,
    }
}

// The rows the sort may move: not the header, nor what a filter that hides rows leaves hidden.
fn movable(case: &Case, before: &SheetState) -> Vec<i32> {
    let (rows, _) = case.lines();
    let first = *rows.start();
    let filters = before
        .around
        .auto_filter
        .as_ref()
        .is_some_and(|filter| !filter.filtered_rows.is_empty());
    let hidden_stay = filters || case.command == Command::OfFilter;
    let header = case.header == Header::Titles || case.command == Command::OfFilter;
    rows.filter(|row| {
        if *row == first {
            !header
        } else {
            !(hidden_stay && before.hidden(*row))
        }
    })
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
    rows.iter()
        .map(|row| {
            let own = value(*row);
            let earlier = rows
                .iter()
                .filter(|other| {
                    let (other_first, own_first) = (
                        goes_before(value(**other), own, case.descending),
                        goes_before(own, value(**other), case.descending),
                    );
                    other_first || (!own_first && *other < row)
                })
                .count();
            (*row, rows[earlier])
        })
        .collect()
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
                        .map(|formula| landed_on(formula, *target)),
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

// Without the results of the formulas, which follow from the rest.
pub(super) fn without_results(
    mut cells: BTreeMap<(i32, i32), StoredCell>,
) -> BTreeMap<(i32, i32), StoredCell> {
    for cell in cells.values_mut().filter(|cell| cell.formula.is_some()) {
        cell.value = Value::Nothing;
    }
    cells
}

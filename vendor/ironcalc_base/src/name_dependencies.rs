//! What a formula depends on through the names it reads. A name that reads the same cells from
//! every cell is a node of its own in the dependency index, on a sheet no workbook has: what it
//! reads is kept once, and the cells that use it read that node.

use std::collections::HashMap;

use crate::{
    cell_areas::CellArea,
    dependency_index::CellKey,
    line_edit::{Axis, LineEdit},
    model::{Model, ParsedDefinedName},
    name_formulas::{NameFormula, NameKey},
};

pub(crate) const NAMES_SHEET: u32 = u32::MAX;

/// The node of the name at `place`. Each has its own column, as `NameReaders` joins rows.
pub(crate) fn name_cell(place: i32) -> CellKey {
    (NAMES_SHEET, 1, place)
}

/// The most nodes of a name, those of the names in it included, that are looked at for each cell
/// that uses it. A longer one that reads other cells from each is followed as volatile.
pub(crate) const MAX_NODES_PER_CELL: usize = 64;

pub(crate) enum NameRead<'a> {
    /// A constant, which only a definition changes, and that evaluates everything.
    Nothing,
    Shared {
        place: i32,
        gives_one_value: bool,
    },
    /// Reads other cells from each cell that uses it.
    FromEachCell(&'a NameFormula),
    Unknown,
}

/// The names of a workbook, by their place among all of them in order. An edit of rows or columns
/// changes what they hold but not which there are, so they keep their place.
#[derive(Clone, Copy)]
pub(crate) struct Names<'a>(Option<(&'a [NameKey], &'a HashMap<NameKey, ParsedDefinedName>)>);

impl<'a> Names<'a> {
    /// For who has no use for the nodes of the names: any of them is `Unknown`.
    pub(crate) fn untold() -> Names<'a> {
        Names(None)
    }

    pub(crate) fn at(&self, place: i32) -> Option<&'a ParsedDefinedName> {
        let (order, parsed) = self.0?;
        parsed.get(order.get(usize::try_from(place).ok()?)?)
    }

    pub(crate) fn read(&self, name: &str, scope: Option<u32>) -> NameRead<'a> {
        let Some((order, _)) = self.0 else {
            return NameRead::Unknown;
        };
        let name = name.to_lowercase();
        let place = order
            .binary_search_by(|(of, other)| (*of, other.as_str()).cmp(&(scope, name.as_str())))
            .ok()
            .and_then(|place| i32::try_from(place).ok());
        let Some((place, held)) = place.and_then(|place| Some((place, self.at(place)?))) else {
            return NameRead::Unknown;
        };
        let gives_one_value = match held {
            ParsedDefinedName::LambdaDefinition(..) => return NameRead::Unknown,
            ParsedDefinedName::Formula(formula) => {
                if formula.is_constant() {
                    return NameRead::Nothing;
                }
                if formula.follows_cell() {
                    let is_short = formula.nodes_with_names() <= MAX_NODES_PER_CELL;
                    return if is_short && !formula.reads_table() {
                        NameRead::FromEachCell(formula)
                    } else {
                        NameRead::Unknown
                    };
                }
                formula.gives_one_value()
            }
            ParsedDefinedName::RangeReference(_) => false,
            ParsedDefinedName::CellReference(_)
            | ParsedDefinedName::MissingReference
            | ParsedDefinedName::InvalidDefinedNameFormula => true,
        };
        NameRead::Shared {
            place,
            gives_one_value,
        }
    }

    /// The formula of a name that holds a constant, when it is short.
    pub(crate) fn constant(&self, name: &str, scope: Option<u32>) -> Option<&'a NameFormula> {
        let (_, parsed) = self.0?;
        match parsed.get(&(scope, name.to_lowercase()))? {
            ParsedDefinedName::Formula(formula)
                if formula.is_constant() && formula.nodes_with_names() <= MAX_NODES_PER_CELL =>
            {
                Some(formula.as_ref())
            }
            _ => None,
        }
    }
}

impl Model<'_> {
    pub(crate) fn names_read(&self) -> Names<'_> {
        Names(Some((&self.name_order, &self.parsed_defined_names)))
    }

    /// After the names were parsed. The index knows them by their place, so it is of no use once
    /// there are others.
    pub(crate) fn number_names(&mut self) {
        let mut order: Vec<NameKey> = self.parsed_defined_names.keys().cloned().collect();
        order.sort_unstable();
        if order != self.name_order {
            self.name_order = order;
            self.dependencies = None;
        }
        if let Some(dependencies) = &mut self.dependencies {
            dependencies.index.names_have_changed();
        }
    }
}

// The cells kept one by one until they are joined, 12 bytes each: under 1 MB while a workbook is
// indexed.
const MAX_APART: usize = 65_536;

/// The cells that read a name, those one under the other as one area: a column of a million costs
/// the 20 bytes of an area. Cells with none beside them cost as much each.
#[derive(Default)]
pub(crate) struct NameReaders {
    // One column each, in order and apart.
    areas: Vec<CellArea>,
    added: Vec<CellKey>,
}

impl NameReaders {
    pub(crate) fn push(&mut self, cell: CellKey) {
        self.added.push(cell);
        // As many as there are areas, so that joining them costs each cell the same.
        if self.added.len() >= MAX_APART.max(self.areas.len()) {
            self.join();
        }
    }

    /// Needed after the last `push` before looking at the areas.
    pub(crate) fn join(&mut self) {
        if self.added.is_empty() {
            return;
        }
        self.areas
            .extend(self.added.drain(..).map(CellArea::of_cell));
        self.areas
            .sort_by_key(|area| (area.sheet, area.first.1, area.first.0));
        self.areas.dedup_by(|next, kept| {
            let touches = (next.sheet, next.first.1) == (kept.sheet, kept.first.1)
                && next.first.0 <= kept.last.0.saturating_add(1);
            if touches {
                kept.last.0 = kept.last.0.max(next.last.0);
            }
            touches
        });
    }

    pub(crate) fn areas(&self) -> &[CellArea] {
        &self.areas
    }

    /// Lines inserted inside an area are taken as part of it, which only makes a recalculation
    /// look at them.
    pub(crate) fn shift(&mut self, edit: &LineEdit) {
        self.join();
        self.areas.retain_mut(|area| {
            if area.sheet != edit.sheet {
                return true;
            }
            let landed = match edit.axis {
                Axis::Row => edit
                    .span(area.first.0, area.last.0)
                    .map(|rows| (rows, area.first.1)),
                Axis::Column => edit
                    .line(area.first.1)
                    .map(|column| ((area.first.0, area.last.0), column)),
            };
            let Some(((first, last), column)) = landed else {
                return false;
            };
            area.first = (first, column);
            area.last = (last, column);
            true
        });
    }

    pub(crate) fn shrink_to_fit(&mut self) {
        self.areas.shrink_to_fit();
        self.added.shrink_to_fit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(column: i32, first: i32, last: i32) -> CellArea {
        CellArea {
            sheet: 0,
            first: (first, column),
            last: (last, column),
        }
    }

    #[test]
    fn readers_one_under_the_other_are_one_area() {
        let mut readers = NameReaders::default();
        // As a workbook is read, row by row, and more than are kept apart.
        let count = MAX_APART as i32;
        for row in 1..=count {
            readers.push((0, row, 2));
            readers.push((0, row, 5));
        }
        readers.push((0, 3, 2));
        readers.push((0, count + 2, 2));
        readers.join();
        assert_eq!(
            readers.areas(),
            [
                rows(2, 1, count),
                rows(2, count + 2, count + 2),
                rows(5, 1, count)
            ]
        );
        readers.push((0, count + 1, 2));
        readers.join();
        assert_eq!(readers.areas(), [rows(2, 1, count + 2), rows(5, 1, count)]);
    }

    #[test]
    fn the_nodes_of_names_are_never_joined() {
        let mut readers = NameReaders::default();
        for place in 0..9 {
            readers.push(name_cell(place));
        }
        readers.join();
        assert_eq!(readers.areas().len(), 9);
    }

    #[test]
    fn readers_move_with_the_lines_edited() {
        let shifted = |edit: LineEdit| {
            let mut readers = NameReaders::default();
            for row in 3..=6 {
                readers.push((0, row, 2));
            }
            readers.shift(&edit);
            readers.areas().to_vec()
        };
        let rows_in = |at, count| LineEdit::insert(0, Axis::Row, at, count);
        let rows_out = |at, count| LineEdit::delete(0, Axis::Row, at, count);
        assert_eq!(shifted(rows_in(1, 2)), [rows(2, 5, 8)]);
        assert_eq!(shifted(rows_in(4, 1)), [rows(2, 3, 7)]);
        assert_eq!(shifted(rows_out(4, 1)), [rows(2, 3, 5)]);
        assert!(shifted(rows_out(3, 4)).is_empty());
        assert_eq!(
            shifted(LineEdit::insert(0, Axis::Column, 1, 1)),
            [rows(3, 3, 6)]
        );
        assert!(shifted(LineEdit::delete(0, Axis::Column, 2, 1)).is_empty());
        assert_eq!(
            shifted(LineEdit::insert(1, Axis::Row, 1, 1)),
            [rows(2, 3, 6)]
        );
    }
}

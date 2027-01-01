use std::collections::HashMap;
use std::mem::size_of;

use crate::cf_types::CfCellResult;
use crate::types::Color;

// What the allocator adds to a block and rounds it up to.
pub(crate) const BLOCK_BYTES: usize = 16;

/// A result, and whether its rule stops those before it.
pub(crate) type Given = (CfCellResult, bool);

// How many places a hash table has that took `entries` one by one: a power of two, of which it
// fills seven in every eight.
fn table_places(entries: usize) -> usize {
    match entries {
        0 => 0,
        _ => (entries * 8).div_ceil(7).next_power_of_two().max(4),
    }
}

/// What a hash table of `entries` takes: each place, a byte besides its entry.
pub(crate) fn table_bytes<K, V>(entries: usize) -> usize {
    table_places(entries) * (size_of::<(K, V)>() + 1)
}

/// What a table with a list for each cell takes, without the lists.
pub(crate) fn cells_bytes<L>(cells: &HashMap<(i32, i32), L>) -> usize {
    table_bytes::<(i32, i32), L>(cells.len())
}

/// As `cells_bytes`, by the places the table has.
#[cfg(test)]
pub(crate) fn allocated_cells_bytes<L>(cells: &HashMap<(i32, i32), L>) -> usize {
    table_bytes::<(i32, i32), L>(cells.capacity())
}

/// How much more the table would take with `cell` in it.
pub(crate) fn growth_with<L>(cells: &HashMap<(i32, i32), L>, cell: (i32, i32)) -> usize {
    let with_one_more = table_bytes::<(i32, i32), L>(cells.len() + 1);
    let growth = with_one_more - cells_bytes(cells);
    if growth == 0 || cells.contains_key(&cell) {
        0
    } else {
        growth
    }
}

/// Gives back the places of a table that lost many of its entries, as it is counted by the ones it
/// has. It may keep up to twice those places, so that moving the rest costs less than what was lost.
pub(crate) fn give_places_back<L>(cells: &mut HashMap<(i32, i32), L>) {
    if table_places(cells.capacity()) > 2 * table_places(cells.len()) {
        cells.shrink_to_fit();
    }
}

/// What a list of `places` takes.
pub(crate) fn list_bytes<T>(places: usize) -> usize {
    match places {
        0 => 0,
        _ => places * size_of::<T>() + BLOCK_BYTES,
    }
}

/// How many places a list has that grew one by one from none.
pub(crate) fn list_places(items: usize) -> usize {
    match items {
        0 => 0,
        _ => items.next_power_of_two().max(4),
    }
}

// Almost every cell gets one result from a rule, and its list is made with room for that one.
fn given_bytes(results: usize) -> usize {
    let places = match results {
        1 => 1,
        _ => list_places(results),
    };
    list_bytes::<Given>(places)
}

fn color_bytes(color: &Color) -> usize {
    match color {
        Color::Rgb(text) => text.capacity() + BLOCK_BYTES,
        Color::Theme(..) | Color::None => 0,
    }
}

fn text_bytes(result: &CfCellResult) -> usize {
    match result {
        CfCellResult::Dxf(_) => 0,
        CfCellResult::ColorScale(color)
        | CfCellResult::Icon { color, .. }
        | CfCellResult::Rating { color, .. } => color_bytes(color),
        CfCellResult::DataBar {
            positive_color,
            negative_color,
            ..
        } => color_bytes(positive_color) + color_bytes(negative_color),
    }
}

/// What a rule gave to each cell, in the order it did. What it takes depends only on what it
/// holds, so a rule updated where cells changed takes as much as one evaluated whole.
#[derive(Default)]
pub(crate) struct CfResults {
    cells: HashMap<(i32, i32), Vec<Given>>,
    // What the lists and the texts in them take.
    listed: usize,
}

impl CfResults {
    pub(crate) fn add(&mut self, cell: (i32, i32), given: Given) {
        self.listed += text_bytes(&given.0);
        if let Some(results) = self.cells.get_mut(&cell) {
            self.listed += given_bytes(results.len() + 1) - given_bytes(results.len());
            results.push(given);
        } else {
            self.listed += given_bytes(1);
            self.cells.insert(cell, vec![given]);
        }
    }

    /// Whether the cell had any.
    pub(crate) fn remove(&mut self, cell: (i32, i32)) -> bool {
        let Some(results) = self.cells.remove(&cell) else {
            return false;
        };
        let texts = results.iter().map(|(result, _)| text_bytes(result));
        self.listed -= given_bytes(results.len()) + texts.sum::<usize>();
        true
    }

    pub(crate) fn give_places_back(&mut self) {
        give_places_back(&mut self.cells);
    }

    pub(crate) fn get(&self, cell: (i32, i32)) -> Option<&Vec<Given>> {
        self.cells.get(&cell)
    }

    pub(crate) fn cells(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.cells.keys().copied()
    }

    pub(crate) fn growth_with(&self, cell: (i32, i32)) -> usize {
        growth_with(&self.cells, cell)
    }

    pub(crate) fn bytes(&self) -> usize {
        cells_bytes(&self.cells) + self.listed
    }

    #[cfg(test)]
    pub(crate) fn allocated_bytes(&self) -> usize {
        let lists = self.cells.values().map(|results| {
            let texts = results.iter().map(|(result, _)| text_bytes(result));
            list_bytes::<Given>(results.capacity()) + texts.sum::<usize>()
        });
        allocated_cells_bytes(&self.cells) + lists.sum::<usize>()
    }
}

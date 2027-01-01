use std::collections::BTreeMap;

use crate::{CellNote, NoteKind, Range, RowIdx};

// The places in `notes`, which go in row order, of those inside `range`.
fn notes_in(notes: &[CellNote], range: Range) -> impl Iterator<Item = usize> + '_ {
    let from = notes.partition_point(|note| note.at.row < range.start.row);
    (from..notes.len())
        .take_while(move |&place| notes[place].at.row <= range.end.row)
        .filter(move |&place| range.contains(notes[place].at))
}

// A merged area is one cell, so touching any part of it selects all its notes. Few merged areas
// have a note, so that is asked before looking through the areas.
fn touched<'a>(
    notes: &'a [CellNote],
    areas: &'a [Range],
    merges: &'a [Range],
) -> impl Iterator<Item = &'a Range> {
    merges
        .iter()
        .filter(|merge| notes_in(notes, **merge).next().is_some())
        .filter(|merge| areas.iter().any(|area| area.intersects(merge)))
}

// The places in `notes`, which go in row order, of those on the selected cells. Each comes with
// the row its cell shows on, the first one of a merged area.
pub fn selected_notes(
    notes: &[CellNote],
    areas: &[Range],
    merges: &[Range],
) -> BTreeMap<usize, RowIdx> {
    let mut selected = BTreeMap::new();
    for area in areas {
        selected.extend(notes_in(notes, *area).map(|place| (place, notes[place].at.row)));
    }
    for merge in touched(notes, areas, merges) {
        selected.extend(notes_in(notes, *merge).map(|place| (place, merge.start.row)));
    }
    selected
}

pub fn selects_deletable_note(notes: &[CellNote], areas: &[Range], merges: &[Range]) -> bool {
    areas
        .iter()
        .chain(touched(notes, areas, merges))
        .any(|range| notes_in(notes, *range).any(|place| notes[place].kind == NoteKind::Note))
}

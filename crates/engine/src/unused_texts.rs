// The model's list of texts only grows, as an undo may name any of them. A save that copies the
// file leaves out those no cell holds only past a limit or once a sheet was deleted: finding
// them reads every cell.

use std::collections::BTreeSet;

use ironcalc::base::types::{CachedValue, Cell, FormulaValue, StoredKind, Worksheet};
use zenkai_xlsx_reader::limits::{MAX_ENTRY_BYTES, MAX_WHOLE_PART_BYTES, RATIO_GATE_BYTES};

use crate::save_parts::Packing;

const ITEM: &str = "<si>";
const ITEM_END: &str = "</si>";
pub(crate) const EMPTY_ITEM: &str = "<si><t></t></si>";
// A run of empty items compresses past the ratio an open takes, which it checks from
// `RATIO_GATE_BYTES` on. Up to half of those bytes, the other texts outweigh the run.
const MOST_EMPTY_BYTES: u64 = RATIO_GATE_BYTES / 2;

#[derive(Clone, Copy)]
pub(crate) struct TextLimits {
    // What the shared strings part may take.
    pub(crate) part: u64,
    // What its empty items may take in a compressed part.
    pub(crate) empty: u64,
}

impl TextLimits {
    pub(crate) const OF_AN_OPEN: TextLimits = TextLimits {
        part: MAX_ENTRY_BYTES,
        empty: MOST_EMPTY_BYTES,
    };
}

// `items` are whole <si> elements, the first of them number `first`, that go into a part
// holding `other_bytes` more. Those no cell of `sheets` holds are left empty when the part
// would pass `limit`.
pub(crate) fn fitting<'s>(
    items: String,
    first: usize,
    other_bytes: u64,
    limit: u64,
    sheets: impl Iterator<Item = &'s Worksheet>,
) -> (String, Vec<usize>) {
    if fits(&items, other_bytes, limit) {
        return (items, Vec::new());
    }
    without_unused(items, first, sheets)
}

// `sheets` hold every cell that names one of `items`. Also returns the numbers of those left
// empty, in order.
pub(crate) fn without_unused<'s>(
    items: String,
    first: usize,
    sheets: impl Iterator<Item = &'s Worksheet>,
) -> (String, Vec<usize>) {
    let mut used = vec![false; items.matches(ITEM_END).count()];
    for number in named_in(sheets) {
        let place = number.checked_sub(first);
        if let Some(used) = place.and_then(|place| used.get_mut(place)) {
            *used = true;
        }
    }
    if used.iter().all(|used| *used) {
        return (items, Vec::new());
    }
    let mut emptied = Vec::new();
    let mut kept = String::with_capacity(items.len());
    for (place, piece) in items.split_inclusive(ITEM_END).enumerate() {
        match piece.find(ITEM) {
            Some(start) if used.get(place) == Some(&false) && &piece[start..] != EMPTY_ITEM => {
                kept.push_str(&piece[..start]);
                kept.push_str(EMPTY_ITEM);
                emptied.push(first + place);
            }
            _ => kept.push_str(piece),
        }
    }
    if !emptied.is_empty() {
        tracing::info!(
            texts = emptied.len(),
            "the texts no cell holds are left out"
        );
    }
    (kept, emptied)
}

pub(crate) fn fits(items: &str, other_bytes: u64, limit: u64) -> bool {
    let bytes = items.len() as u64;
    let fits_whole = |item: &str| item.len() as u64 <= MAX_WHOLE_PART_BYTES;
    other_bytes + bytes <= limit
        && (fits_whole(items) || items.split_inclusive(ITEM_END).all(fits_whole))
}

// `numbers` are in order.
pub(crate) fn named_among<'s>(
    sheets: impl Iterator<Item = &'s Worksheet>,
    numbers: &[usize],
) -> BTreeSet<usize> {
    if numbers.is_empty() {
        return BTreeSet::new();
    }
    named_in(sheets)
        .filter(|number| numbers.binary_search(number).is_ok())
        .collect()
}

// The numbers of `texts` no cell of `sheets` holds, in order.
pub(crate) fn unused_in<'s>(
    texts: &[String],
    sheets: impl Iterator<Item = &'s Worksheet>,
) -> Vec<usize> {
    let mut unused: Vec<bool> = texts.iter().map(|text| !text.is_empty()).collect();
    for number in named_in(sheets) {
        if let Some(unused) = unused.get_mut(number) {
            *unused = false;
        }
    }
    (0..)
        .zip(unused)
        .filter_map(|(number, unused)| unused.then_some(number))
        .collect()
}

// For a part that holds `texts`, those numbered in `emptied` as empty ones.
pub(crate) fn packing(texts: &[String], emptied: &[usize], most_empty_bytes: u64) -> Packing {
    let empty = emptied.len() + texts.iter().filter(|text| text.is_empty()).count();
    match empty as u64 * EMPTY_ITEM.len() as u64 > most_empty_bytes {
        true => Packing::Stored,
        false => Packing::Compressed,
    }
}

fn named_in<'s>(sheets: impl Iterator<Item = &'s Worksheet>) -> impl Iterator<Item = usize> {
    sheets
        .flat_map(|sheet| sheet.sheet_data.iter())
        .filter_map(|(_, _, cell)| text_named_by(cell))
}

// A formula Zenkai cannot calculate is written back with the text number its file gave it.
fn text_named_by(cell: &Cell) -> Option<usize> {
    let value = match cell {
        Cell::SharedString { si, .. } => return usize::try_from(*si).ok(),
        Cell::CellFormula { v, .. } => v,
        Cell::ArrayFormula(formula) => &formula.v,
        _ => return None,
    };
    let error = match value {
        FormulaValue::Error(error) => error.as_ref(),
        FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => match cached.as_ref() {
            CachedValue::Error(error) => error,
            _ => return None,
        },
        _ => return None,
    };
    let stored = error.stored.as_ref()?;
    match stored.kind {
        StoredKind::SharedString => stored.text.trim().parse().ok(),
        StoredKind::Error | StoredKind::Date => None,
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use super::*;
    use crate::error::EngineError;
    use crate::save_parts::PartWriter;

    const PAST_THE_GATE: usize = 4_300_000;

    // The writer checks the ratio as an open does.
    fn write(items: &str, packing: Packing) -> Result<(), EngineError> {
        let mut parts = PartWriter::new(Cursor::new(Vec::new()))?;
        parts.start_packed("xl/sharedStrings.xml", packing)?;
        parts
            .write_all(format!("<sst>{items}</sst>").as_bytes())
            .unwrap();
        parts.finish().map(|_| ())
    }

    #[test]
    fn millions_of_texts_left_out_are_written_within_the_ratio_an_open_takes() {
        let items = "<si><t>a</t></si>".repeat(PAST_THE_GATE);
        let (written, emptied) = fitting(items, 0, 0, 1, std::iter::empty());
        assert_eq!(emptied.len(), PAST_THE_GATE);
        write(&written, packing(&[], &emptied, MOST_EMPTY_BYTES)).unwrap();
    }

    // Why such a part is not compressed.
    #[test]
    fn a_compressed_run_of_empty_texts_is_past_the_ratio_an_open_takes() {
        let error = write(&EMPTY_ITEM.repeat(PAST_THE_GATE), Packing::Compressed).unwrap_err();
        assert!(matches!(error, EngineError::VerifyFailed(_)), "{error}");
        assert!(error.to_string().contains("compression limit"), "{error}");
    }

    // A file reopened after its texts were left out holds them as empty ones.
    #[test]
    fn a_part_is_stored_past_so_many_empty_texts_wherever_they_come_from() {
        let most = usize::try_from(MOST_EMPTY_BYTES).unwrap() / EMPTY_ITEM.len();
        let mut texts = vec![String::new(); most];
        texts.push("text".to_string());
        assert_eq!(packing(&texts, &[], MOST_EMPTY_BYTES), Packing::Compressed);
        assert_eq!(packing(&texts, &[most], MOST_EMPTY_BYTES), Packing::Stored);
        texts.push(String::new());
        assert_eq!(packing(&texts, &[], MOST_EMPTY_BYTES), Packing::Stored);
    }

    #[test]
    fn a_text_already_empty_is_not_one_left_out() {
        let items = format!("<sst>{EMPTY_ITEM}<si><t>unused</t></si></sst>");
        let (written, emptied) = fitting(items, 5, 0, 1, std::iter::empty());
        assert_eq!(written, format!("<sst>{EMPTY_ITEM}{EMPTY_ITEM}</sst>"));
        assert_eq!(emptied, [6]);
    }
}

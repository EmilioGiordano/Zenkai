// The model's list of texts only grows, as an undo may name any of them. No save adds to a file
// one that no cell holds. Finding those a copied file has reads every cell, so only a save of the
// document that writes cells, or without a sheet of the file, leaves them out.

use std::collections::{BTreeSet, HashSet};

use ironcalc::base::types::{CachedValue, Cell, FormulaValue, SpillValue, StoredKind, Worksheet};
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

// `items` are the whole <si> elements of `texts`, the first of them number `first`, and
// `sheets` hold every cell that uses one. Also returns the numbers of those left empty, in order.
pub(crate) fn without_unused<'s>(
    items: String,
    texts: &[String],
    first: usize,
    sheets: impl Iterator<Item = &'s Worksheet>,
) -> (String, Vec<usize>) {
    let emptied = unused_in(texts, first, sheets);
    if emptied.is_empty() {
        return (items, emptied);
    }
    let mut left = emptied.iter().copied().peekable();
    let mut kept = String::with_capacity(items.len());
    for (number, piece) in (first..).zip(items.split_inclusive(ITEM_END)) {
        match piece.find(ITEM) {
            Some(start) if left.next_if_eq(&number).is_some() => {
                kept.push_str(&piece[..start]);
                kept.push_str(EMPTY_ITEM);
            }
            _ => kept.push_str(piece),
        }
    }
    tracing::info!(
        texts = emptied.len(),
        "the texts no cell holds are left out"
    );
    (kept, emptied)
}

pub(crate) fn fits(items: &str, other_bytes: u64, limit: u64) -> bool {
    let bytes = items.len() as u64;
    let fits_whole = |item: &str| item.len() as u64 <= MAX_WHOLE_PART_BYTES;
    other_bytes + bytes <= limit
        && (fits_whole(items) || items.split_inclusive(ITEM_END).all(fits_whole))
}

// `numbers` are in order.
pub(crate) fn used_among<'s>(
    sheets: impl Iterator<Item = &'s Worksheet>,
    numbers: &[usize],
    texts: &[String],
) -> BTreeSet<usize> {
    if numbers.is_empty() {
        return BTreeSet::new();
    }
    let mut shown = HashSet::new();
    let mut used = BTreeSet::new();
    for cell in cells_of(sheets) {
        if let Some(text) = text_shown_by(cell) {
            shown.insert(text);
        }
        if let Some(number) = text_named_by(cell)
            && numbers.binary_search(&number).is_ok()
        {
            used.insert(number);
        }
    }
    if !shown.is_empty() {
        let shown_too = |number: &usize| {
            texts
                .get(*number)
                .is_some_and(|text| shown.contains(text.as_str()))
        };
        used.extend(numbers.iter().copied().filter(shown_too));
    }
    used
}

// The numbers of `texts`, whose first is number `first`, whose text no cell of `sheets` uses, in
// order.
pub(crate) fn unused_in<'s>(
    texts: &[String],
    first: usize,
    sheets: impl Iterator<Item = &'s Worksheet>,
) -> Vec<usize> {
    let mut used: Vec<bool> = texts.iter().map(String::is_empty).collect();
    let mut shown = HashSet::new();
    for cell in cells_of(sheets) {
        if let Some(text) = text_shown_by(cell) {
            shown.insert(text);
        }
        let place = text_named_by(cell).and_then(|number| number.checked_sub(first));
        if let Some(used) = place.and_then(|place| used.get_mut(place)) {
            *used = true;
        }
    }
    let shown_too = |text: &String| !shown.is_empty() && shown.contains(text.as_str());
    let mut unused: Vec<usize> = (0..texts.len())
        .filter(|&place| !used[place] && !shown_too(&texts[place]))
        .collect();
    if !unused.is_empty() {
        let candidates: HashSet<&str> = unused.iter().map(|&place| texts[place].as_str()).collect();
        // A string with fonts and the plain one equal to it stay together, so the letters leave the
        // file only when no cell holds either.
        let held: HashSet<&str> = used
            .iter()
            .zip(texts)
            .filter(|(used, text)| **used && candidates.contains(text.as_str()))
            .map(|(_, text)| text.as_str())
            .collect();
        unused.retain(|&place| !held.contains(texts[place].as_str()));
    }
    unused.into_iter().map(|place| first + place).collect()
}

// `numbers` and the others of `emptied` whose text is one of theirs, which left the file together.
pub(crate) fn with_equal_texts(
    mut numbers: BTreeSet<usize>,
    emptied: &[usize],
    texts: &[String],
) -> BTreeSet<usize> {
    let named: HashSet<&String> = numbers.iter().filter_map(|&n| texts.get(n)).collect();
    if !named.is_empty() {
        let equal = |number: &usize| texts.get(*number).is_some_and(|text| named.contains(text));
        numbers.extend(emptied.iter().copied().filter(equal));
    }
    numbers
}

// For a part that holds `texts`, those numbered in `emptied` as empty ones.
pub(crate) fn packing(texts: &[String], emptied: &[usize], most_empty_bytes: u64) -> Packing {
    let empty = emptied.len() + texts.iter().filter(|text| text.is_empty()).count();
    match empty as u64 * EMPTY_ITEM.len() as u64 > most_empty_bytes {
        true => Packing::Stored,
        false => Packing::Compressed,
    }
}

fn cells_of<'s>(sheets: impl Iterator<Item = &'s Worksheet>) -> impl Iterator<Item = &'s Cell> {
    sheets
        .flat_map(|sheet| sheet.sheet_data.iter())
        .map(|(_, _, cell)| cell)
}

// The other cells of an array formula hold their text, not its number, but an open looks for it
// in the list, and a list that lacks it cannot be copied by the next save.
fn text_shown_by(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::SpillCell(spill) => match &spill.v {
            SpillValue::Text(text) => Some(text),
            _ => None,
        },
        _ => None,
    }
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

    use ironcalc::base::Model;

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
        let texts = vec!["a".to_string(); PAST_THE_GATE];
        let (written, emptied) = without_unused(items, &texts, 0, std::iter::empty());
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
        let texts = ["", "unused"].map(String::from);
        let (written, emptied) = without_unused(items, &texts, 5, std::iter::empty());
        assert_eq!(written, format!("<sst>{EMPTY_ITEM}{EMPTY_ITEM}</sst>"));
        assert_eq!(emptied, [6]);
    }

    #[test]
    fn an_unused_text_equal_to_a_used_one_is_not_left_out() {
        let mut model = Model::new_empty("texts", "en", "UTC", "en").unwrap();
        let sheet = &mut model.workbook.worksheets[0];
        let cell = Cell::SharedString { si: 5, s: 0 };
        sheet.sheet_data.insert(1, 1, cell);
        let texts = ["bold", "gone", "bold", "gone"].map(String::from);
        assert_eq!(unused_in(&texts, 5, std::iter::once(&*sheet)), [6, 8]);
    }

    #[test]
    fn a_text_comes_back_with_the_others_equal_to_it() {
        let texts = ["a", "b", "a", "a"].map(String::from);
        let back = with_equal_texts(BTreeSet::from([0]), &[0, 1, 2], &texts);
        assert_eq!(back, BTreeSet::from([0, 2]));
        let none = with_equal_texts(BTreeSet::new(), &[0, 1, 2], &texts);
        assert!(none.is_empty());
    }
}

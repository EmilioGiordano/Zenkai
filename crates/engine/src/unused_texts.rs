// The model's list of texts only grows, as the undo history may still name any of them. Past
// what an open reads, those no cell holds are written empty, and the others keep their numbers.

use std::collections::HashSet;

use ironcalc::base::types::{Cell, Worksheet};
use zenkai_xlsx_reader::limits::MAX_WHOLE_PART_BYTES;

const ITEM: &str = "<si>";
const ITEM_END: &str = "</si>";
const EMPTY_ITEM: &str = "<si><t></t></si>";

// `items` are whole <si> elements, the first of them number `first`, that go into a part
// holding `other_bytes` more, which may take `limit`. `sheets` hold every cell that names
// one of them. Also returns the numbers of those left empty, in order.
pub(crate) fn fitting<'s>(
    items: String,
    first: usize,
    other_bytes: u64,
    limit: u64,
    sheets: impl Iterator<Item = &'s Worksheet>,
) -> (String, Vec<usize>) {
    let mut emptied = Vec::new();
    if fits(&items, other_bytes, limit) {
        return (items, emptied);
    }
    let used: HashSet<usize> = named_in(sheets).collect();
    let mut kept = String::with_capacity(items.len());
    for (number, piece) in (first..).zip(items.split_inclusive(ITEM_END)) {
        match piece.find(ITEM) {
            Some(start) if !used.contains(&number) && &piece[start..] != EMPTY_ITEM => {
                kept.push_str(&piece[..start]);
                kept.push_str(EMPTY_ITEM);
                emptied.push(number);
            }
            _ => kept.push_str(piece),
        }
    }
    if !emptied.is_empty() {
        tracing::info!(
            texts = emptied.len(),
            "the texts no cell holds are left out so that the file still opens"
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
pub(crate) fn name_any<'s>(sheets: impl Iterator<Item = &'s Worksheet>, numbers: &[usize]) -> bool {
    !numbers.is_empty() && named_in(sheets).any(|number| numbers.binary_search(&number).is_ok())
}

fn named_in<'s>(sheets: impl Iterator<Item = &'s Worksheet>) -> impl Iterator<Item = usize> {
    sheets
        .flat_map(|sheet| sheet.sheet_data.iter())
        .filter_map(|(_, _, cell)| match cell {
            Cell::SharedString { si, .. } => usize::try_from(*si).ok(),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_already_empty_is_not_one_left_out() {
        let items = format!("<sst>{EMPTY_ITEM}<si><t>unused</t></si></sst>");
        let (written, emptied) = fitting(items, 5, 0, 1, std::iter::empty());
        assert_eq!(written, format!("<sst>{EMPTY_ITEM}{EMPTY_ITEM}</sst>"));
        assert_eq!(emptied, [6]);
    }
}

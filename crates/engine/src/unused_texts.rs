// The model's list of texts only grows: one no cell holds any more stays in it, as the undo
// history may still name it. A save writes the whole list, which keeps every text under its
// number, until the list is past what an open reads. Then the texts no cell holds are written
// empty, or deleting them would not make the workbook fit again.

use std::collections::HashSet;

use ironcalc::base::types::{Cell, Worksheet};
use zenkai_xlsx_reader::limits::MAX_WHOLE_PART_BYTES;

const ITEM: &str = "<si>";
const ITEM_END: &str = "</si>";
const EMPTY_ITEM: &str = "<si><t></t></si>";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum UnusedTexts {
    #[default]
    Written,
    LeftOut,
}

// `items` are whole <si> elements, the first of them number `first`, that go into a part
// holding `other_bytes` more, which may take `limit`. `sheets` hold every cell that names
// one of them.
pub(crate) fn fitting<'s>(
    items: String,
    first: usize,
    other_bytes: u64,
    limit: u64,
    sheets: impl Iterator<Item = &'s Worksheet>,
) -> (String, UnusedTexts) {
    if fits(&items, other_bytes, limit) {
        return (items, UnusedTexts::Written);
    }
    let used = used_in(sheets);
    let mut kept = String::new();
    let mut unused = UnusedTexts::Written;
    for (number, piece) in (first..).zip(items.split_inclusive(ITEM_END)) {
        match piece.find(ITEM) {
            Some(start) if !used.contains(&number) => {
                kept.push_str(&piece[..start]);
                kept.push_str(EMPTY_ITEM);
                unused = UnusedTexts::LeftOut;
            }
            _ => kept.push_str(piece),
        }
    }
    if unused == UnusedTexts::LeftOut {
        tracing::info!("the texts no cell holds are left out so that the file still opens");
    }
    (kept, unused)
}

fn fits(items: &str, other_bytes: u64, limit: u64) -> bool {
    let bytes = items.len() as u64;
    let fits_whole = |item: &str| item.len() as u64 <= MAX_WHOLE_PART_BYTES;
    other_bytes + bytes <= limit
        && (fits_whole(items) || items.split_inclusive(ITEM_END).all(fits_whole))
}

fn used_in<'s>(sheets: impl Iterator<Item = &'s Worksheet>) -> HashSet<usize> {
    sheets
        .flat_map(|sheet| sheet.sheet_data.iter())
        .filter_map(|(_, _, cell)| match cell {
            Cell::SharedString { si, .. } => usize::try_from(*si).ok(),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use super::*;
    use crate::save_parts::PartWriter;

    // An open refuses a large part that compresses too well.
    #[test]
    fn millions_of_texts_left_out_are_written_within_the_ratio_an_open_takes() {
        const TEXTS: usize = 4_300_000;
        let items = "<si><t>a</t></si>".repeat(TEXTS);
        let (written, _) = fitting(items, 0, 0, 1, std::iter::empty());
        let mut parts = PartWriter::new(Cursor::new(Vec::new())).unwrap();
        parts.start_generated("xl/sharedStrings.xml").unwrap();
        parts
            .write_all(format!("<sst>{written}</sst>").as_bytes())
            .unwrap();
        parts.finish().unwrap();
    }
}

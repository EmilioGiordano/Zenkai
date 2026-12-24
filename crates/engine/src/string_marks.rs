// Marking the white space at the ends of texts must never take the shared strings part past
// what an open reads, or Zenkai could not open the file it saved.

use zenkai_xlsx_reader::EndSpaces;

pub(crate) const MARKS_LEFT_OUT: &str =
    "white space marks are left out of the shared strings so that the file still opens";

const ITEM: &str = "<si><t>";
const MARKED_ITEM: &str = "<si><t xml:space=\"preserve\">";

// `items`, as they go into a part holding `other_bytes` more: without their marks when only
// the marks take it past `limit`.
pub(crate) fn within_limit(items: String, other_bytes: u64, limit: u64) -> String {
    let fits = |items: &str| other_bytes + items.len() as u64 <= limit;
    if fits(&items) {
        return items;
    }
    let unmarked = items.replace(MARKED_ITEM, ITEM);
    if fits(&unmarked) { unmarked } else { items }
}

// The texts a copy of the part marks: those the file left unmarked, or none when marking
// them would take the part, with what the save appends, past `limit`.
pub(crate) fn repair_within_limit(
    found: EndSpaces,
    part_bytes: u64,
    appended_bytes: u64,
    limit: u64,
) -> EndSpaces {
    if part_bytes + appended_bytes + found.marking_bytes() <= limit {
        found
    } else {
        EndSpaces::Marked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_left_out_only_when_they_alone_pass_the_limit() {
        let marked = format!("{MARKED_ITEM} a</t></si>");
        let unmarked = format!("{ITEM} a</t></si>");
        let with_marks = 10 + marked.len() as u64;
        let without = 10 + unmarked.len() as u64;
        assert_eq!(within_limit(marked.clone(), 10, with_marks), marked);
        assert_eq!(within_limit(marked.clone(), 10, with_marks - 1), unmarked);
        assert_eq!(within_limit(marked.clone(), 10, without), unmarked);
        // Past the limit either way: the marks change nothing about opening it.
        assert_eq!(within_limit(marked.clone(), 10, without - 1), marked);
    }

    #[test]
    fn a_repair_that_would_pass_the_limit_is_skipped() {
        let found = EndSpaces::Unmarked(800_000);
        let part = 50 * 1024 * 1024;
        let marked = part + 100 + 800_000 * 21;
        assert_eq!(repair_within_limit(found, part, 100, marked), found);
        assert_eq!(
            repair_within_limit(found, part, 100, marked - 1),
            EndSpaces::Marked
        );
        assert_eq!(
            repair_within_limit(found, part, 100, 64 * 1024 * 1024),
            EndSpaces::Marked
        );
    }
}

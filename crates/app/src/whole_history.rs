// A command that is taken back leaves the undo history as it was, though the step it made
// passed the limit and dropped older ones.
use zenkai_engine::{Engine, Workbook};
use zenkai_types::{CellPos, SheetId};

const SHEET: SheetId = SheetId(0);

fn written() -> CellPos {
    CellPos::parse_a1("Z50").unwrap()
}

// Any step after these passes the limit.
pub fn fill(book: &mut Workbook) {
    for text in ["1", "2", "3"] {
        book.set_input(SHEET, written(), text).unwrap();
    }
    book.limit_undo_history(book.undo_history_bytes());
    assert_eq!(book.dropped_undo_steps(), 0);
}

pub fn assert_whole(book: &mut Workbook) {
    assert!(!book.can_redo(), "the command cannot be redone");
    assert_eq!(book.dropped_undo_steps(), 0);
    for left in ["2", "1", ""] {
        book.undo().unwrap();
        assert_eq!(book.input(SHEET, written()), left);
    }
}

#[test]
fn a_step_past_a_full_history_drops_an_older_one() {
    let mut book = Workbook::new_empty().unwrap();
    fill(&mut book);
    book.set_input(SHEET, CellPos::default(), "4").unwrap();
    assert!(book.dropped_undo_steps() > 0);
}

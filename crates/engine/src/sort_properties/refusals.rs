use std::io::{Cursor, Write};
use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::{Format, Formula, Url, Worksheet};
use zenkai_types::{Range, SheetId};

use super::package::{Files, entries};
use super::sheets::{Command, case};
use super::state::{SheetState, first_difference};
use super::{DATA, pos};
use crate::error::EngineError;
use crate::workbook::{Engine, Workbook};

const SHEET_PART: &str = "xl/worksheets/sheet1.xml";

// What the sort may not take apart, over two rows of the range that would move.
#[derive(Clone, Copy, Debug)]
enum Blocker {
    Merge,
    // Typed with Ctrl+Shift+Enter.
    Array,
    // One of a function the engine does not know, whose values come from the file.
    KeptArray,
    // Spilled from a cell beside the range.
    Spill,
    Link,
}

impl Blocker {
    fn write(self, sheet: &mut Worksheet, over: Range) {
        let (row, column) = (over.start.row.get(), over.start.col.get());
        let last = over.end.row.get();
        match self {
            Blocker::Merge => sheet.merge_range(row, column, last, column, "two", &Format::new()),
            Blocker::Array => sheet.write_array_formula(row, column, last, column, "=ROW(L1:L2)"),
            Blocker::KeptArray => {
                let formula = Formula::new("=_xlfn.NOTKNOWN(L1:L2)").set_result("5");
                sheet.write_array_formula(row, column, last, column, formula)
            }
            Blocker::Link => {
                let url = Url::new("https://example.com/").set_text("two");
                sheet.write_url(row, column, url)
            }
            Blocker::Spill => return,
        }
        .unwrap();
    }

    fn edit_file(self, path: &Path, over: Range) {
        if !matches!(self, Blocker::Link) {
            return;
        }
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, mut text) in entries(&std::fs::read(path).unwrap()) {
            if name == SHEET_PART {
                let one = format!("<hyperlink ref=\"{}\"", over.start);
                let wider = text.replace(&one, &format!("<hyperlink ref=\"{over}\""));
                assert_ne!(wider, text);
                text = wider;
            }
            writer
                .start_file(name, zip::write::FileOptions::default())
                .unwrap();
            writer.write_all(text.as_bytes()).unwrap();
        }
        std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
    }

    fn type_in(self, book: &mut Workbook, over: Range) {
        if matches!(self, Blocker::Spill) {
            let beside = pos(over.start.row.get(), over.start.col.get() - 1);
            book.set_input(DATA, beside, "=SEQUENCE(2,2)").unwrap();
        }
    }

    fn refuses_with(self, error: &EngineError) -> bool {
        let text = error.to_string();
        match self {
            Blocker::Merge => text.contains("are merged"),
            Blocker::Array | Blocker::Spill => text.contains("part of an array"),
            Blocker::KeptArray => text.contains("an array with saved values"),
            Blocker::Link => matches!(error, EngineError::LinkWouldSplit(_)),
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn a_refused_sort_leaves_everything_and_the_undo_depth_as_they_were(
        case in case(),
        blocker in prop::sample::select(vec![
            Blocker::Merge,
            Blocker::Array,
            Blocker::KeptArray,
            Blocker::Spill,
            Blocker::Link,
        ]),
        command in prop::sample::select(vec![Command::Sort, Command::OfFilter]),
    ) {
        let (case, over) = case.reversed_around_two_blank_rows();
        let dir = tempfile::tempdir().unwrap();
        let mut book = case.open_edited(
            dir.path(),
            |sheet| blocker.write(sheet, over),
            |path| blocker.edit_file(path, over),
        );
        blocker.type_in(&mut book, over);
        let case = match command {
            Command::Sort => case,
            // A filter is an edit too, so this is after it.
            Command::OfFilter => {
                book.toggle_auto_filter(DATA, case.range()).unwrap();
                case.of_filter()
            }
        };
        let (before, file) = (SheetState::of_all(&book), Files::of(&book, dir.path()));
        let (depth, redo) = (book.undo_depth(), book.can_redo());

        let refusal = case.sort(&mut book).unwrap_err();
        prop_assert!(blocker.refuses_with(&refusal), "{}", refusal);
        let key = over.start.col;
        let too_many = Range::new(pos(0, 0), pos(1_000_000, 0));
        prop_assert!(matches!(
            book.sort(DATA, too_many, key, false),
            Err(EngineError::SortTooManyCells)
        ));
        prop_assert!(book.sort(SheetId(9), case.range(), key, false).is_err());
        if command == Command::Sort {
            prop_assert!(book.sort_filter(DATA, key, false).is_err());
        }

        prop_assert_eq!(first_difference(&before, &SheetState::of_all(&book)), None);
        prop_assert_eq!((book.undo_depth(), book.can_redo()), (depth, redo));
        prop_assert_eq!(file.difference(&Files::of(&book, dir.path())), None);
    }
}

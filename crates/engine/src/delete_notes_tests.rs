use std::sync::Arc;

use proptest::prelude::*;
use zenkai_types::{
    CellNote, CellPos, ColIdx, NoteKind, NotesDeleted, Range, RowIdx, ShownValues, StyleChange,
    selected_notes, selects_deletable_note,
};

use crate::error::EngineError;
use crate::file::{Unsupported, open_xlsx, open_xlsx_with};
use crate::notes_test_fixture::{
    Fixture, HEADER_PICTURE_VML, SECOND, SHEET, at, note_summary, range, read_part, save_over,
    write_fixture,
};
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};
use crate::xlsx_read::XlsxReader;

const RICH_COMMENTS: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
    r#"<authors><author>Alice</author><author>tc</author></authors><commentList>"#,
    r#"<comment ref="A1" authorId="0"><text><t>thirty</t></text></comment>"#,
    r#"<comment ref="A2" authorId="0"><text><t>ten</t></text></comment>"#,
    r#"<comment ref="A3" authorId="0"><text><t>twenty</t></text></comment>"#,
    r#"<comment ref="B2" authorId="0"><text><t>b2 note</t></text></comment>"#,
    r#"<comment ref="B3" authorId="1"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
    r#"<comment ref="G2" authorId="0"><text><t>inner merge</t></text></comment>"#,
    r#"<comment ref="D10" authorId="0"><text><t>past used</t></text></comment>"#,
    r#"</commentList></comments>"#,
);

const ONE_COMMENT: &str = concat!(
    r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
    r#"<authors><author>Alice</author></authors><commentList>"#,
    r#"<comment ref="A1" authorId="0"><text><t>one</t></text></comment>"#,
    r#"</commentList></comments>"#,
);

const RICH_THREADED: &str = concat!(
    r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
    r#"<threadedComment ref="B3" id="{AA}"><text>reply</text></threadedComment>"#,
    r#"</ThreadedComments>"#,
);

#[test]
fn delete_notes_handles_cells_ranges_whole_lines_merges_threads_and_noops_in_both_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rich.xlsx");
    write_fixture(
        &path,
        &Fixture {
            with_merge: true,
            comments: RICH_COMMENTS,
            vml_cells: &["A1", "A2", "A3", "B2", "B3", "G2", "D10"],
            threaded: Some(RICH_THREADED),
            ..Fixture::default()
        },
    );

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;

        book.set_input(SHEET, at("E5"), "redo-guard").unwrap();
        book.undo().unwrap();
        assert!(book.can_redo());
        assert_eq!(book.undo_depth(), 0);

        // Empty cell deletes nothing, adds no undo step and leaves redo intact.
        assert_eq!(
            book.delete_notes(SHEET, &[range("E5")]).unwrap(),
            NotesDeleted::default()
        );
        assert_eq!(book.undo_depth(), 0);
        assert!(!book.can_undo());
        assert!(book.can_redo());

        // A threaded comment alone is kept and leaves no undo step.
        assert_eq!(
            book.delete_notes(SHEET, &[range("B3")]).unwrap(),
            NotesDeleted {
                deleted: Vec::new(),
                threads_kept: 1,
            }
        );
        assert_eq!(book.undo_depth(), 0);
        assert!(book.can_redo());

        // Single cell delete.
        assert_eq!(
            book.delete_notes(SHEET, &[range("A1")]).unwrap(),
            NotesDeleted {
                deleted: vec![at("A1")],
                threads_kept: 0,
            }
        );
        assert_eq!(book.undo_depth(), 1);
        assert!(!book.can_redo());

        // Selecting the merged area F1:G2 via F1 deletes the note on inner cell G2.
        assert_eq!(
            book.delete_notes(SHEET, &[range("F1")]).unwrap(),
            NotesDeleted {
                deleted: vec![at("G2")],
                threads_kept: 0,
            }
        );
        assert_eq!(book.undo_depth(), 2);

        // Areas covering plain notes and a threaded comment.
        assert_eq!(
            book.delete_notes(SHEET, &[range("A2:B2"), range("B3")])
                .unwrap(),
            NotesDeleted {
                deleted: vec![at("A2"), at("B2")],
                threads_kept: 1,
            }
        );
        assert_eq!(book.undo_depth(), 3);

        // Whole column A deletes only A3.
        assert_eq!(
            book.delete_notes(SHEET, &[range("A1:A1048576")]).unwrap(),
            NotesDeleted {
                deleted: vec![at("A3")],
                threads_kept: 0,
            }
        );
        assert_eq!(book.undo_depth(), 4);

        // Whole sheet deletes remaining D10 and keeps threaded B3.
        assert_eq!(
            book.delete_notes(SHEET, &[range("A1:XFD1048576")]).unwrap(),
            NotesDeleted {
                deleted: vec![at("D10")],
                threads_kept: 1,
            }
        );
        assert_eq!(book.undo_depth(), 5);
        assert_eq!(
            note_summary(&book, SHEET),
            vec![(at("B3"), NoteKind::Threaded, String::new())]
        );

        while book.can_undo() {
            book.undo().unwrap();
        }
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 7);
        while book.can_redo() {
            book.redo().unwrap();
        }
        assert_eq!(
            note_summary(&book, SHEET),
            vec![(at("B3"), NoteKind::Threaded, String::new())]
        );
    }
}

#[test]
fn unreadable_notes_cannot_be_deleted_and_do_not_stop_clear_all_in_both_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unread.xlsx");
    write_fixture(
        &path,
        &Fixture {
            comments: ONE_COMMENT,
            with_foreign_shape: true,
            vml_cells: &["A1"],
            ..Fixture::default()
        },
    );

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert!(matches!(
            book.delete_notes(SHEET, &[range("A1")]),
            Err(EngineError::NotesUnreadable)
        ));
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert_eq!(book.undo_depth(), 0);
        for cleared in [range("A1"), range("A1:XFD1")] {
            book.clear_all(SHEET, cleared).unwrap();
            assert_eq!(book.input(SHEET, at("A1")), "");
            assert_eq!(book.undo_depth(), 1);
            book.undo().unwrap();
            assert_eq!(book.input(SHEET, at("A1")), "30");
        }
    }
}

#[test]
fn undo_and_redo_interleave_with_typing_sort_row_insert_ignored_error_and_sheet_delete() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("interleave.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>thirty</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>ten</t></text></comment>"#,
        r#"<comment ref="A3" authorId="0"><text><t>twenty</t></text></comment>"#,
        r#"<comment ref="D1" authorId="0"><text><t>d1</t></text></comment>"#,
        r#"<comment ref="D2" authorId="0"><text><t>d2</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            second_sheet: true,
            with_text_numbers: true,
            comments,
            vml_cells: &["A1", "A2", "A3", "D1", "D2"],
            ..Fixture::default()
        },
    );

    #[derive(Debug, PartialEq, Eq)]
    struct InterleaveState {
        notes: Vec<(CellPos, NoteKind, String)>,
        e1: String,
        c1_ignored: bool,
        c2_ignored: bool,
        c3_ignored: bool,
        sheets: usize,
    }
    let snapshot = |book: &Workbook| InterleaveState {
        notes: note_summary(book, SHEET),
        e1: book.input(SHEET, at("E1")),
        c1_ignored: book.number_text_ignored(SHEET, at("C1")),
        c2_ignored: book.number_text_ignored(SHEET, at("C2")),
        c3_ignored: book.number_text_ignored(SHEET, at("C3")),
        sheets: book.sheets().len(),
    };

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        let mut states = vec![snapshot(&book)];

        book.delete_notes(SHEET, &[range("D1")]).unwrap();
        states.push(snapshot(&book));

        book.set_input(SHEET, at("E1"), "typed").unwrap();
        states.push(snapshot(&book));

        book.delete_notes(SHEET, &[range("D2")]).unwrap();
        states.push(snapshot(&book));

        book.sort(SHEET, range("A1:B3"), ColIdx::new(0).unwrap(), false)
            .unwrap();
        states.push(snapshot(&book));

        // After ascending sort, "ten" moved to A1.
        book.delete_notes(SHEET, &[range("A1")]).unwrap();
        states.push(snapshot(&book));

        book.insert_rows(SHEET, RowIdx::new(1).unwrap(), 1).unwrap();
        states.push(snapshot(&book));

        assert_eq!(
            book.ignore_number_text(SHEET, &[at("C1")], true).unwrap(),
            1
        );
        states.push(snapshot(&book));

        // Row insert moved "twenty" from A2 to A3.
        book.delete_notes(SHEET, &[range("A3")]).unwrap();
        states.push(snapshot(&book));

        // Row insert shifted C2 ("99") down to C3; ignore it after the delete.
        assert_eq!(
            book.ignore_number_text(SHEET, &[at("C3")], false).unwrap(),
            1
        );
        states.push(snapshot(&book));

        book.delete_sheet(SECOND).unwrap();
        states.push(snapshot(&book));

        // Row insert moved "thirty" from A3 to A4.
        book.delete_notes(SHEET, &[range("A4")]).unwrap();
        states.push(snapshot(&book));
        assert!(book.cell_notes(SHEET).unwrap().is_empty());

        for expected in states[..states.len() - 1].iter().rev() {
            book.undo().unwrap();
            assert_eq!(&snapshot(&book), expected);
        }
        assert!(!book.can_undo());

        for expected in &states[1..] {
            book.redo().unwrap();
            assert_eq!(&snapshot(&book), expected);
        }
        assert!(!book.can_redo());
    }
}

#[test]
fn save_reopen_and_undo_after_save_for_one_of_several_and_last_note() {
    let dir = tempfile::tempdir().unwrap();
    let multi_path = dir.path().join("multi.xlsx");
    let multi_comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>first</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><r><rPr><b/></rPr><t>kept-bytes</t></r></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &multi_path,
        &Fixture {
            comments: multi_comments,
            vml_cells: &["A1", "A2"],
            ..Fixture::default()
        },
    );

    let mut book = open_xlsx_with(&multi_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    book.delete_notes(SHEET, &[range("A1")]).unwrap();
    save_over(&book, &multi_path);

    let saved_comments = read_part(&multi_path, "xl/comments1.xml");
    assert!(!saved_comments.contains(r#"ref="A1""#));
    assert!(saved_comments.contains(
        r#"<comment ref="A2" authorId="0"><text><r><rPr><b/></rPr><t>kept-bytes</t></r></text></comment>"#
    ));
    let reopened = open_xlsx(&multi_path).unwrap().workbook;
    assert_eq!(
        note_summary(&reopened, SHEET),
        vec![(at("A2"), NoteKind::Note, "kept-bytes".to_string())]
    );

    // Undo after save and save again brings the deleted note back.
    book.undo().unwrap();
    save_over(&book, &multi_path);
    let restored = open_xlsx(&multi_path).unwrap().workbook;
    assert_eq!(
        note_summary(&restored, SHEET),
        vec![
            (at("A1"), NoteKind::Note, "first".to_string()),
            (at("A2"), NoteKind::Note, "kept-bytes".to_string()),
        ]
    );

    // Delete the last note of a sheet, save, reopen cleanly, undo and save again.
    let single_path = dir.path().join("single.xlsx");
    let single_comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>only</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &single_path,
        &Fixture {
            comments: single_comments,
            vml_cells: &["A1"],
            ..Fixture::default()
        },
    );

    let mut single = open_xlsx_with(&single_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    single.delete_notes(SHEET, &[range("A1")]).unwrap();
    save_over(&single, &single_path);

    let empty_comments = read_part(&single_path, "xl/comments1.xml");
    let empty_vml = read_part(&single_path, "xl/drawings/vmlDrawing1.vml");
    assert!(roxmltree::Document::parse(&empty_comments).is_ok());
    assert!(roxmltree::Document::parse(&empty_vml).is_ok());
    assert!(!empty_comments.contains("<comment "));
    assert!(!empty_vml.contains("ObjectType=\"Note\""));

    let mut reopened_empty = open_xlsx(&single_path).unwrap().workbook;
    assert!(reopened_empty.cell_notes(SHEET).unwrap().is_empty());
    assert_eq!(
        reopened_empty.delete_notes(SHEET, &[range("A1")]).unwrap(),
        NotesDeleted::default()
    );

    single.undo().unwrap();
    save_over(&single, &single_path);
    let reopened_back = open_xlsx(&single_path).unwrap().workbook;
    assert_eq!(
        note_summary(&reopened_back, SHEET),
        vec![(at("A1"), NoteKind::Note, "only".to_string())]
    );
}

#[test]
fn deleting_notes_keeps_header_picture_form_control_and_threaded_comment_and_standard_warning() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("beside.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author><author>tc</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>gone</t></text></comment>"#,
        r#"<comment ref="B3" authorId="1"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            with_header_picture: true,
            with_form_control: true,
            comments,
            vml_cells: &["A1", "B3"],
            threaded: Some(RICH_THREADED),
            ..Fixture::default()
        },
    );

    // Standard reader deletes from the shown list with undo, while keeping the comments warning.
    let mut standard = open_xlsx_with(&path, XlsxReader::IronCalc)
        .unwrap()
        .workbook;
    assert_eq!(
        standard.delete_notes(SHEET, &[range("A1")]).unwrap(),
        NotesDeleted {
            deleted: vec![at("A1")],
            threads_kept: 0,
        }
    );
    assert_eq!(
        note_summary(&standard, SHEET),
        vec![(at("B3"), NoteKind::Threaded, String::new())]
    );
    let target = dir.path().join("standard-out.xlsx");
    let snap = standard
        .save_snapshot(&target, SaveTarget::Document)
        .unwrap();
    assert!(snap.dropped().contains(&Unsupported::Comments));
    standard.undo().unwrap();
    assert_eq!(standard.cell_notes(SHEET).unwrap().len(), 2);

    let mut fast = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(
        fast.delete_notes(SHEET, &[range("A1:B3")]).unwrap(),
        NotesDeleted {
            deleted: vec![at("A1")],
            threads_kept: 1,
        }
    );
    save_over(&fast, &path);

    let saved_vml = read_part(&path, "xl/drawings/vmlDrawing1.vml");
    assert!(saved_vml.contains("ObjectType=\"Button\""));
    assert!(saved_vml.contains("ObjectType=\"Note\""));
    assert_eq!(
        read_part(&path, "xl/drawings/vmlDrawing2.vml"),
        HEADER_PICTURE_VML
    );
    assert!(read_part(&path, "xl/worksheets/sheet1.xml").contains("legacyDrawingHF"));
    let saved_comments = read_part(&path, "xl/comments1.xml");
    assert!(!saved_comments.contains(r#"ref="A1""#));
    assert!(saved_comments.contains(r#"ref="B3""#));
    assert_eq!(
        read_part(&path, "xl/threadedComments/threadedComment1.xml"),
        RICH_THREADED
    );

    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(
        note_summary(&reopened, SHEET),
        vec![(at("B3"), NoteKind::Threaded, String::new())]
    );

    // Deleting the last note with a header picture and form control keeps both intact.
    let last_path = dir.path().join("beside-last.xlsx");
    let last_comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>last</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &last_path,
        &Fixture {
            with_header_picture: true,
            with_form_control: true,
            comments: last_comments,
            vml_cells: &["A1"],
            ..Fixture::default()
        },
    );
    let mut last = open_xlsx_with(&last_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    last.delete_notes(SHEET, &[range("A1")]).unwrap();
    save_over(&last, &last_path);
    let last_vml = read_part(&last_path, "xl/drawings/vmlDrawing1.vml");
    assert!(last_vml.contains("ObjectType=\"Button\""));
    assert!(!last_vml.contains("ObjectType=\"Note\""));
    assert_eq!(
        read_part(&last_path, "xl/drawings/vmlDrawing2.vml"),
        HEADER_PICTURE_VML
    );
    assert!(read_part(&last_path, "xl/worksheets/sheet1.xml").contains("legacyDrawingHF"));
}

#[test]
fn clear_all_deletes_notes_in_one_step_including_past_used_range_and_filtered_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clear.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>a1</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>a2</t></text></comment>"#,
        r#"<comment ref="Z50" authorId="0"><text><t>far</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "A2", "Z50"],
            ..Fixture::default()
        },
    );

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.apply_style(SHEET, range("A1"), StyleChange::Bold(true))
            .unwrap();

        // Clear contents and Clear formats leave notes untouched.
        book.clear(SHEET, range("A1")).unwrap();
        book.clear_formats(SHEET, range("A1")).unwrap();
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 3);
        book.undo().unwrap();
        book.undo().unwrap();

        // Clear all deletes value, format and note in one undo step.
        let depth = book.undo_depth();
        book.clear_all(SHEET, range("A1")).unwrap();
        assert_eq!(book.undo_depth(), depth + 1);
        assert_eq!(book.input(SHEET, at("A1")), "");
        assert!(!book.cell(SHEET, at("A1")).style.bold);
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 2);
        book.undo().unwrap();
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert!(book.cell(SHEET, at("A1")).style.bold);
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 3);

        // Clear all past the used range deletes the note in one undo step.
        let depth = book.undo_depth();
        book.clear_all(SHEET, range("Z50")).unwrap();
        assert_eq!(book.undo_depth(), depth + 1);
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 2);
        book.undo().unwrap();
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 3);

        // Clear all on a whole column is one undo step for cells, formats and notes.
        let depth = book.undo_depth();
        book.clear_all(SHEET, range("A1:A1048576")).unwrap();
        assert_eq!(book.undo_depth(), depth + 1);
        assert_eq!(book.input(SHEET, at("A1")), "");
        assert_eq!(
            note_summary(&book, SHEET),
            vec![(at("Z50"), NoteKind::Note, "far".to_string())]
        );
        book.undo().unwrap();
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert_eq!(book.cell_notes(SHEET).unwrap().len(), 3);
    }

    // Filtered Clear all skips notes on rows hidden by the AutoFilter.
    let filter_path = dir.path().join("filter-clear.xlsx");
    let filter_comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A2" authorId="0"><text><t>hidden</t></text></comment>"#,
        r#"<comment ref="A3" authorId="0"><text><t>visible</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &filter_path,
        &Fixture {
            with_header_row: true,
            comments: filter_comments,
            vml_cells: &["A2", "A3"],
            ..Fixture::default()
        },
    );
    let mut filtered = open_xlsx_with(&filter_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    filtered.toggle_auto_filter(SHEET, range("A1:B3")).unwrap();
    filtered
        .set_column_filter(
            SHEET,
            ColIdx::new(0).unwrap(),
            Some(ShownValues {
                values: vec!["20".to_string()],
                blanks: false,
            }),
        )
        .unwrap();
    let depth = filtered.undo_depth();
    filtered.clear_all(SHEET, range("A2:A3")).unwrap();
    assert_eq!(filtered.undo_depth(), depth + 1);
    assert_eq!(
        note_summary(&filtered, SHEET),
        vec![(at("A2"), NoteKind::Note, "hidden".to_string())]
    );
    filtered.undo().unwrap();
    assert_eq!(filtered.cell_notes(SHEET).unwrap().len(), 2);
}

#[test]
fn hibernation_recovery_copy_and_undo_limit_preserve_note_deletions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hib.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>one</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>two</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "A2"],
            ..Fixture::default()
        },
    );

    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.delete_notes(SHEET, &[range("A1")]).unwrap();

    // Recovery copy reflects deleted notes and preserves remaining ones.
    let copy_path = dir.path().join("autosave-1-1-0.xlsx");
    let copy_snap = book.save_snapshot(&copy_path, SaveTarget::Copy).unwrap();
    save_xlsx(copy_snap).unwrap();
    let recovered = open_xlsx(&copy_path).unwrap().workbook;
    assert_eq!(
        note_summary(&recovered, SHEET),
        vec![(at("A2"), NoteKind::Note, "two".to_string())]
    );

    // Hibernation and wake preserve the empty step and carried snapshot for undo/redo.
    let dump = dir.path().join("book.zkh");
    let kept = book.hibernate(&dump).unwrap();
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    assert_eq!(
        note_summary(&woken, SHEET),
        vec![(at("A2"), NoteKind::Note, "two".to_string())]
    );
    woken.undo().unwrap();
    assert_eq!(
        note_summary(&woken, SHEET),
        vec![
            (at("A1"), NoteKind::Note, "one".to_string()),
            (at("A2"), NoteKind::Note, "two".to_string()),
        ]
    );
    woken.redo().unwrap();
    assert_eq!(
        note_summary(&woken, SHEET),
        vec![(at("A2"), NoteKind::Note, "two".to_string())]
    );

    // Undo limit drops an old note-delete step cleanly when a new edit exceeds it.
    woken.limit_undo_history(1);
    assert_eq!(woken.dropped_undo_steps(), 0);
    woken.delete_notes(SHEET, &[range("A2")]).unwrap();
    assert_eq!(woken.dropped_undo_steps(), 1);
    woken.undo().unwrap();
    assert_eq!(
        note_summary(&woken, SHEET),
        vec![(at("A2"), NoteKind::Note, "two".to_string())]
    );
    assert!(!woken.can_undo());
}

#[test]
fn clear_all_over_two_noted_areas_undoes_and_redoes_both_notes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two-areas.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>first</t></text></comment>"#,
        r#"<comment ref="B2" authorId="0"><text><t>second</t></text></comment>"#,
        r#"<comment ref="D10" authorId="0"><text><t>kept</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "B2", "D10"],
            ..Fixture::default()
        },
    );

    let all_three = vec![
        (at("A1"), NoteKind::Note, "first".to_string()),
        (at("B2"), NoteKind::Note, "second".to_string()),
        (at("D10"), NoteKind::Note, "kept".to_string()),
    ];
    let kept_only = vec![(at("D10"), NoteKind::Note, "kept".to_string())];

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        // Through the multi-area engine path the app uses.
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        let depth = book.undo_depth();
        book.clear_all_areas(SHEET, &[range("A1"), range("B2")])
            .unwrap();
        assert_eq!(book.undo_depth(), depth + 1);
        assert_eq!(book.input(SHEET, at("A1")), "");
        assert_eq!(book.input(SHEET, at("B2")), "");
        assert_eq!(note_summary(&book, SHEET), kept_only);

        book.undo().unwrap();
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert_eq!(book.input(SHEET, at("B2")), "ten");
        assert_eq!(note_summary(&book, SHEET), all_three);

        book.redo().unwrap();
        assert_eq!(book.input(SHEET, at("A1")), "");
        assert_eq!(book.input(SHEET, at("B2")), "");
        assert_eq!(note_summary(&book, SHEET), kept_only);

        // Through two sequential `clear_all` calls inside one undo step (folds two snapshots).
        let mut grouped = open_xlsx_with(&path, reader).unwrap().workbook;
        let depth = grouped.undo_depth();
        grouped
            .as_one_undo_step(|book| {
                book.clear_all(SHEET, range("A1"))?;
                book.clear_all(SHEET, range("B2"))
            })
            .unwrap();
        assert_eq!(grouped.undo_depth(), depth + 1);
        assert_eq!(note_summary(&grouped, SHEET), kept_only);

        grouped.undo().unwrap();
        assert_eq!(note_summary(&grouped, SHEET), all_three);

        grouped.redo().unwrap();
        assert_eq!(note_summary(&grouped, SHEET), kept_only);
    }
}

#[test]
fn clear_all_refused_on_partial_array_in_later_area_keeps_earlier_note_and_adds_no_step() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("partial-array.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>first</t></text></comment>"#,
        r#"<comment ref="B2" authorId="0"><text><t>second</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            with_array_formula: true,
            comments,
            vml_cells: &["A1", "B2"],
            ..Fixture::default()
        },
    );

    let before_notes = vec![
        (at("A1"), NoteKind::Note, "first".to_string()),
        (at("B2"), NoteKind::Note, "second".to_string()),
    ];

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert!(
            book.clear_all_areas(SHEET, &[range("A1"), range("C5")])
                .is_err()
        );
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert_eq!(book.cell(SHEET, at("C4")).text, "60");
        assert_eq!(book.cell(SHEET, at("C5")).text, "20");
        assert_eq!(note_summary(&book, SHEET), before_notes);
        assert_eq!(book.undo_depth(), 0);
        assert!(!book.can_undo());

        // When the earlier area already deleted its note before the later area is refused.
        let refused = book.as_one_undo_step_or_nothing(|book| {
            book.clear_all(SHEET, range("A1"))?;
            book.clear_all(SHEET, range("C5"))
        });
        assert!(refused.is_err());
        assert_eq!(book.input(SHEET, at("A1")), "30");
        assert_eq!(book.cell(SHEET, at("C4")).text, "60");
        assert_eq!(book.cell(SHEET, at("C5")).text, "20");
        assert_eq!(note_summary(&book, SHEET), before_notes);
        assert_eq!(book.undo_depth(), 0);
        assert!(!book.can_undo());
    }
}

#[test]
fn abandoned_edit_group_after_note_delete_restores_notes_and_keeps_undo_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("abandon.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>one</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>two</t></text></comment>"#,
        r#"<comment ref="B2" authorId="0"><text><t>three</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "A2", "B2"],
            ..Fixture::default()
        },
    );

    let all_three = vec![
        (at("A1"), NoteKind::Note, "one".to_string()),
        (at("A2"), NoteKind::Note, "two".to_string()),
        (at("B2"), NoteKind::Note, "three".to_string()),
    ];
    let after_a1 = vec![
        (at("A2"), NoteKind::Note, "two".to_string()),
        (at("B2"), NoteKind::Note, "three".to_string()),
    ];
    let only_b2 = vec![(at("B2"), NoteKind::Note, "three".to_string())];

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.delete_notes(SHEET, &[range("A1")]).unwrap();
        book.delete_notes(SHEET, &[range("A2")]).unwrap();
        book.undo().unwrap();
        assert_eq!(book.undo_depth(), 1);
        assert!(book.can_undo());
        assert!(book.can_redo());
        assert_eq!(note_summary(&book, SHEET), after_a1);

        let abandoned = book.as_one_undo_step_or_nothing(|book| {
            book.delete_notes(SHEET, &[range("B2")])?;
            book.delete_notes(SHEET, &[range("A2")])?;
            Err::<(), _>(EngineError::Rejected("taken back".to_string()))
        });
        assert!(abandoned.is_err());
        assert_eq!(note_summary(&book, SHEET), after_a1);
        assert_eq!(book.undo_depth(), 1);
        assert!(book.can_undo());
        assert!(book.can_redo());

        book.redo().unwrap();
        assert_eq!(note_summary(&book, SHEET), only_b2);
        book.undo().unwrap();
        assert_eq!(note_summary(&book, SHEET), after_a1);
        book.undo().unwrap();
        assert_eq!(note_summary(&book, SHEET), all_three);
        book.redo().unwrap();
        assert_eq!(note_summary(&book, SHEET), after_a1);
        book.redo().unwrap();
        assert_eq!(note_summary(&book, SHEET), only_b2);
    }
}

const SELECTION_GRID: u32 = 12;

fn prop_row() -> impl Strategy<Value = RowIdx> {
    prop_oneof![
        8 => (0..SELECTION_GRID).prop_map(|row| RowIdx::clamped(i64::from(row))),
        1 => Just(RowIdx::LAST),
    ]
}

fn prop_col() -> impl Strategy<Value = ColIdx> {
    prop_oneof![
        8 => (0..SELECTION_GRID).prop_map(|col| ColIdx::clamped(i64::from(col))),
        1 => Just(ColIdx::LAST),
    ]
}

fn prop_pos() -> impl Strategy<Value = CellPos> {
    (prop_row(), prop_col()).prop_map(|(row, col)| CellPos::new(row, col))
}

fn prop_note() -> impl Strategy<Value = CellNote> {
    (prop_pos(), any::<bool>()).prop_map(|(at, threaded)| CellNote {
        at,
        author: None,
        text: Arc::from(""),
        kind: if threaded {
            NoteKind::Threaded
        } else {
            NoteKind::Note
        },
        styled: false,
        thread: Arc::default(),
    })
}

fn prop_area() -> impl Strategy<Value = Range> {
    let last_row = RowIdx::LAST;
    let last_col = ColIdx::LAST;
    prop_oneof![
        4 => (prop_pos(), prop_pos()).prop_map(|(a, b)| Range::new(a, b)),
        1 => (prop_col(), prop_col()).prop_map(move |(c1, c2)| {
            Range::new(CellPos::new(RowIdx::default(), c1), CellPos::new(last_row, c2))
        }),
        1 => (prop_row(), prop_row()).prop_map(move |(r1, r2)| {
            Range::new(CellPos::new(r1, ColIdx::default()), CellPos::new(r2, last_col))
        }),
        1 => Just(Range::new(CellPos::default(), CellPos::new(last_row, last_col))),
    ]
}

fn prop_disjoint_merges() -> impl Strategy<Value = Vec<Range>> {
    prop::collection::vec((prop_pos(), prop_pos()), 0..16).prop_map(|pairs| {
        let mut merges: Vec<Range> = Vec::new();
        for (a, b) in pairs {
            let candidate = Range::new(a, b);
            if candidate.cell_count() > 1
                && !merges
                    .iter()
                    .any(|existing| existing.intersects(&candidate))
            {
                merges.push(candidate);
            }
        }
        merges
    })
}

fn selected_one_by_one(
    notes: &[CellNote],
    areas: &[Range],
    merges: &[Range],
) -> Vec<(usize, RowIdx)> {
    notes
        .iter()
        .enumerate()
        .filter_map(
            |(place, note)| match merges.iter().find(|merge| merge.contains(note.at)) {
                Some(merge) => areas
                    .iter()
                    .any(|area| area.intersects(merge))
                    .then_some((place, merge.start.row)),
                None => areas
                    .iter()
                    .any(|area| area.contains(note.at))
                    .then_some((place, note.at.row)),
            },
        )
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn the_notes_of_a_selection_are_those_found_one_by_one(
        mut notes in prop::collection::vec(prop_note(), 0..32),
        merges in prop_disjoint_merges(),
        areas in prop::collection::vec(prop_area(), 0..16),
    ) {
        notes.sort_by_key(|note| (note.at.row, note.at.col));
        let expected = selected_one_by_one(&notes, &areas, &merges);
        let deletable = expected
            .iter()
            .any(|&(place, _)| notes[place].kind == NoteKind::Note);
        prop_assert_eq!(selects_deletable_note(&notes, &areas, &merges), deletable);
        let selected: Vec<_> = selected_notes(&notes, &areas, &merges).into_iter().collect();
        prop_assert_eq!(selected, expected);
    }
}

use std::path::Path;

use proptest::prelude::*;
use zenkai_types::{ColIdx, NoteEdit, NoteKind, RowIdx, SheetId};

use crate::error::EngineError;
use crate::file::{Unsupported, open_xlsx, open_xlsx_with};
use crate::notes_test_fixture::{
    Fixture, SHEET, at, note_summary, range, read_part, save_over, write_fixture,
};
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};
use crate::xlsx_read::XlsxReader;

const THREADED_B3: &str = concat!(
    r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
    r#"<threadedComment ref="B3" id="{AA}"><text>reply</text></threadedComment>"#,
    r#"</ThreadedComments>"#,
);

fn reopen_summary(path: &Path) -> Vec<(zenkai_types::CellPos, NoteKind, String)> {
    let fast = open_xlsx_with(path, XlsxReader::Fast).unwrap().workbook;
    let ironcalc = open_xlsx_with(path, XlsxReader::IronCalc).unwrap().workbook;
    let fast_notes = note_summary(&fast, SHEET);
    let ironcalc_notes = note_summary(&ironcalc, SHEET);
    assert_eq!(fast_notes, ironcalc_notes);
    fast_notes
}

#[test]
fn write_undo_redo_noop_empty_and_refusals_in_both_readers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("basic.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author><author>tc</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>first&#10;line</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>Alice:&#10;</t></text></comment>"#,
        r#"<comment ref="B3" authorId="1"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
        r#"<comment ref="G2" authorId="0"><text><t>merged inner</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            with_merge: true,
            comments,
            vml_cells: &["A1", "A2", "B3", "G2"],
            threaded: Some(THREADED_B3),
            ..Fixture::default()
        },
    );

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;

        book.set_input(SHEET, at("E5"), "redo-guard").unwrap();
        book.undo().unwrap();
        assert!(book.can_redo());
        assert_eq!(book.undo_depth(), 0);

        // Same text (including CRLF/CR variants) leaves no step and keeps redo.
        for same in ["first\nline", "first\r\nline", "first\rline"] {
            assert_eq!(
                book.set_note_text(SHEET, at("A1"), same).unwrap(),
                NoteEdit::Unchanged
            );
            assert_eq!(book.undo_depth(), 0);
            assert!(book.can_redo());
        }

        // Empty text on an already-empty note is Unchanged and keeps redo.
        assert_eq!(
            book.set_note_text(SHEET, at("A2"), "").unwrap(),
            NoteEdit::Unchanged
        );
        assert_eq!(book.undo_depth(), 0);
        assert!(book.can_redo());

        // Missing note, top-left of a merge without its own note, threaded comment, unknown sheet.
        for missing in [at("E5"), at("F1"), at("B3")] {
            assert!(matches!(
                book.set_note_text(SHEET, missing, "new"),
                Err(EngineError::NoteGone)
            ));
            assert_eq!(book.undo_depth(), 0);
            assert!(book.can_redo());
        }
        assert!(matches!(
            book.set_note_text(SheetId(9), at("A1"), "new"),
            Err(EngineError::UnknownSheet(SheetId(9)))
        ));

        // Writing new text creates one undo step and clears redo.
        assert_eq!(
            book.set_note_text(SHEET, at("A1"), "updated\r\ntext")
                .unwrap(),
            NoteEdit::Written
        );
        assert_eq!(book.undo_depth(), 1);
        assert!(!book.can_redo());
        assert_eq!(
            book.cell_notes(SHEET).unwrap()[0].text.as_ref(),
            "updated\ntext"
        );

        book.undo().unwrap();
        assert_eq!(
            book.cell_notes(SHEET).unwrap()[0].text.as_ref(),
            "first\nline"
        );
        book.redo().unwrap();
        assert_eq!(
            book.cell_notes(SHEET).unwrap()[0].text.as_ref(),
            "updated\ntext"
        );

        // Blank spaces alone are text, not empty.
        assert_eq!(
            book.set_note_text(SHEET, at("A1"), "   ").unwrap(),
            NoteEdit::Written
        );
        assert_eq!(book.cell_notes(SHEET).unwrap()[0].text.as_ref(), "   ");

        // Empty text on a non-empty note deletes it in one undo step.
        let depth = book.undo_depth();
        assert_eq!(
            book.set_note_text(SHEET, at("A1"), "").unwrap(),
            NoteEdit::Deleted
        );
        assert_eq!(book.undo_depth(), depth + 1);
        assert!(
            book.cell_notes(SHEET)
                .unwrap()
                .iter()
                .all(|note| note.at != at("A1"))
        );
        book.undo().unwrap();
        assert_eq!(book.cell_notes(SHEET).unwrap()[0].text.as_ref(), "   ");
        book.redo().unwrap();
        assert!(
            book.cell_notes(SHEET)
                .unwrap()
                .iter()
                .all(|note| note.at != at("A1"))
        );

        // Editing the exact cell G2 inside a merged area works.
        assert_eq!(
            book.set_note_text(SHEET, at("G2"), "inner edited").unwrap(),
            NoteEdit::Written
        );
        assert_eq!(
            book.cell_notes(SHEET)
                .unwrap()
                .iter()
                .find(|note| note.at == at("G2"))
                .unwrap()
                .text
                .as_ref(),
            "inner edited"
        );
    }

    // Standard reader changes only what is shown and keeps the comments save warning.
    let mut standard = open_xlsx_with(&path, XlsxReader::IronCalc)
        .unwrap()
        .workbook;
    assert_eq!(
        standard
            .set_note_text(SHEET, at("A1"), "shown only")
            .unwrap(),
        NoteEdit::Written
    );
    let out = dir.path().join("standard-out.xlsx");
    let snap = standard.save_snapshot(&out, SaveTarget::Document).unwrap();
    assert!(snap.dropped().contains(&Unsupported::Comments));

    // Unreadable notes refuse edits with NotesUnreadable.
    let unread_path = dir.path().join("unread.xlsx");
    write_fixture(
        &unread_path,
        &Fixture {
            comments: concat!(
                r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
                r#"<authors><author>Alice</author></authors><commentList>"#,
                r#"<comment ref="A1" authorId="0"><text><t>one</t></text></comment>"#,
                r#"</commentList></comments>"#,
            ),
            vml_cells: &["A1"],
            with_foreign_shape: true,
            ..Fixture::default()
        },
    );
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&unread_path, reader).unwrap().workbook;
        assert!(matches!(
            book.set_note_text(SHEET, at("A1"), "x"),
            Err(EngineError::NotesUnreadable)
        ));
    }
}

#[test]
fn save_and_reopen_preserves_special_chars_raw_author_attributes_and_neighbours() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("special.xlsx");
    let neighbour = concat!(
        r#"<comment ref="B2" authorId="1" shapeId="2" xr:uid="{BB}">"#,
        r#"<text><r><rPr><b/></rPr><t>kept neighbour</t></r></text></comment>"#,
    );
    let comments = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" "#,
            r#"xmlns:xr="http://schemas.microsoft.com/office/spreadsheetml/2014/revision">"#,
            r#"<authors><author>Alice &amp; Co_x0001_</author><author>Bob</author></authors><commentList>"#,
            r#"<comment ref="A1" authorId="0" shapeId="0" xr:uid="{{AA}}">"#,
            r#"<text><r><rPr><b/><sz val="9"/><color indexed="81"/><rFont val="Tahoma"/><family val="2"/></rPr><t>Alice &amp; Co_x0001_:</t></r>"#,
            r#"<r><rPr><sz val="9"/><color indexed="81"/><rFont val="Tahoma"/><family val="2"/></rPr><t xml:space="preserve">&#10;old</t></r></text>"#,
            r#"<commentPr/></comment>"#,
            r#"<comment ref="A2" authorId="1" shapeId="1" xr:uid="{{CC}}"><text><t>plain old</t></text></comment>"#,
            r#"{neighbour}"#,
            r#"</commentList></comments>"#,
        ),
        neighbour = neighbour,
    );
    write_fixture(
        &path,
        &Fixture {
            comments: &comments,
            vml_cells: &["A1", "A2", "B2"],
            ..Fixture::default()
        },
    );
    let vml_before = read_part(&path, "xl/drawings/vmlDrawing1.vml");

    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    let tricky = "  line1\r\nline2\rline3 <&>\"' 😀 _x0041_ \x01\x0B  ";
    let expected = "  line1\nline2\nline3 <&>\"' 😀 _x0041_ \x01\x0B  ";
    assert_eq!(
        book.set_note_text(SHEET, at("A1"), tricky).unwrap(),
        NoteEdit::Written
    );
    assert_eq!(
        book.set_note_text(SHEET, at("A2"), tricky).unwrap(),
        NoteEdit::Written
    );
    save_over(&book, &path);

    let saved_comments = read_part(&path, "xl/comments1.xml");
    assert!(saved_comments.contains(neighbour), "{saved_comments}");
    assert!(
        saved_comments.contains(r#"<comment ref="A1" authorId="0" shapeId="0" xr:uid="{AA}">"#),
        "{saved_comments}"
    );
    assert!(
        saved_comments.contains("<commentPr/></comment>"),
        "{saved_comments}"
    );
    assert!(
        saved_comments.contains("Alice &amp; Co_x0001_:"),
        "{saved_comments}"
    );
    assert!(saved_comments.contains("_x005F_x0041_"), "{saved_comments}");
    assert!(saved_comments.contains("_x0001_"), "{saved_comments}");
    assert!(saved_comments.contains("_x000B_"), "{saved_comments}");
    assert!(
        saved_comments.contains(r#"xml:space="preserve""#),
        "{saved_comments}"
    );
    assert_eq!(read_part(&path, "xl/drawings/vmlDrawing1.vml"), vml_before);

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
        let notes = reopened.cell_notes(SHEET).unwrap();
        assert_eq!(notes.len(), 3);
        assert_eq!(notes[0].at, at("A1"));
        assert_eq!(notes[0].author.as_deref(), Some("Alice & Co "));
        assert_eq!(notes[0].text.as_ref(), expected);
        assert!(!notes[0].styled);
        assert_eq!(notes[1].at, at("A2"));
        assert_eq!(notes[1].author, None);
        assert_eq!(notes[1].text.as_ref(), expected);
        assert!(!notes[1].styled);
        assert_eq!(notes[2].at, at("B2"));
        assert_eq!(notes[2].text.as_ref(), "kept neighbour");
        assert!(notes[2].styled);
    }

    // UTF-16 limit: written text (with author line) never exceeds 32,767 UTF-16 units
    // and never splits a surrogate pair.
    let long_ascii = "a".repeat(32_770);
    assert_eq!(
        book.set_note_text(SHEET, at("A1"), &long_ascii).unwrap(),
        NoteEdit::Written
    );
    let long_emoji = "😀".repeat(16_385);
    assert_eq!(
        book.set_note_text(SHEET, at("A2"), &long_emoji).unwrap(),
        NoteEdit::Written
    );
    save_over(&book, &path);

    let shown_a1 = book.cell_notes(SHEET).unwrap()[0].text.to_string();
    let shown_a2 = book.cell_notes(SHEET).unwrap()[1].text.to_string();
    // Raw author "Alice & Co\x01" is 11 UTF-16 units, plus ":\n" (2) = 13 UTF-16 units.
    assert_eq!(shown_a1.encode_utf16().count(), 32_767 - 13);
    assert_eq!(shown_a2.chars().count(), 16_383);
    assert_eq!(shown_a2.encode_utf16().count(), 32_766);

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
        let notes = reopened.cell_notes(SHEET).unwrap();
        assert_eq!(notes[0].text.as_ref(), shown_a1);
        assert_eq!(notes[1].text.as_ref(), shown_a2);
    }
}

#[test]
fn prefixed_comments_and_styled_detection_for_usual_and_rich_notes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefixed.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<x:comments xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<x:authors><x:author>Alice</x:author><x:author>tc</x:author></x:authors><x:commentList>"#,
        r#"<x:comment ref="A1" authorId="0"><x:text>"#,
        r#"<x:r><x:rPr><x:b/><x:sz val="9"/><x:color indexed="81"/><x:rFont val="Tahoma"/><x:family val="2"/></x:rPr><x:t>Alice:</x:t></x:r>"#,
        r#"<x:r><x:rPr><x:sz val="9"/><x:color indexed="81"/><x:rFont val="Tahoma"/><x:family val="2"/></x:rPr><x:t xml:space="preserve">&#10;usual Excel note</x:t></x:r>"#,
        r#"</x:text></x:comment>"#,
        r#"<x:comment ref="A2" authorId="0"><x:text>"#,
        r#"<x:r><x:rPr><x:sz val="9"/><x:color indexed="81"/><x:rFont val="Tahoma"/></x:rPr><x:t>plain part </x:t></x:r>"#,
        r#"<x:r><x:rPr><x:sz val="11"/><x:color indexed="81"/><x:rFont val="Tahoma"/></x:rPr><x:t>bigger part</x:t></x:r>"#,
        r#"</x:text></x:comment>"#,
        r#"<x:comment ref="A3" authorId="0"><x:text>"#,
        r#"<x:r><x:rPr><x:b/></x:rPr><x:t>Alice:</x:t></x:r>"#,
        r#"<x:r><x:rPr><x:color rgb="FFFF0000"/></x:rPr><x:t xml:space="preserve">&#10;red body</x:t></x:r>"#,
        r#"</x:text></x:comment>"#,
        r#"<x:comment ref="B2" authorId="0"><x:text>"#,
        r#"<x:r><x:rPr><x:sz val="9"/><x:color theme="1"/><x:rFont val="Calibri"/><x:family val="2"/><x:charset val="1"/><x:scheme val="minor"/></x:rPr><x:t>one </x:t></x:r>"#,
        r#"<x:r><x:rPr><x:rFont val="Calibri"/><x:sz val="9"/><x:color theme="1"/><x:family val="2"/><x:charset val="1"/><x:scheme val="minor"/></x:rPr><x:t>look</x:t></x:r>"#,
        r#"</x:text></x:comment>"#,
        r#"<x:comment ref="B3" authorId="1"><x:text><x:t>[Threaded comment]&#10;placeholder</x:t></x:text></x:comment>"#,
        r#"</x:commentList></x:comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "A2", "A3", "B2", "B3"],
            threaded: Some(THREADED_B3),
            ..Fixture::default()
        },
    );

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        let notes = book.cell_notes(SHEET).unwrap();
        assert_eq!(notes.len(), 5);
        assert_eq!(notes[0].at, at("A1"));
        assert!(!notes[0].styled);
        assert_eq!(notes[1].at, at("A2"));
        assert!(notes[1].styled);
        assert_eq!(notes[2].at, at("B2"));
        assert!(!notes[2].styled);
        assert_eq!(notes[3].at, at("A3"));
        assert!(notes[3].styled);
        assert_eq!(notes[4].at, at("B3"));
        assert!(!notes[4].styled);
    }

    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(
        book.set_note_text(SHEET, at("A1"), "rewritten usual")
            .unwrap(),
        NoteEdit::Written
    );
    assert_eq!(
        book.set_note_text(SHEET, at("A2"), "now one look").unwrap(),
        NoteEdit::Written
    );
    save_over(&book, &path);

    let saved = read_part(&path, "xl/comments1.xml");
    assert!(roxmltree::Document::parse(&saved).is_ok(), "{saved}");
    assert!(saved.contains("<x:text><x:r><x:rPr><x:b/>"), "{saved}");
    assert!(saved.contains("</x:t></x:r></x:text>"), "{saved}");

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
        let notes = reopened.cell_notes(SHEET).unwrap();
        assert_eq!(notes[0].author.as_deref(), Some("Alice"));
        assert_eq!(notes[0].text.as_ref(), "rewritten usual");
        assert!(!notes[0].styled);
        assert_eq!(notes[1].author, None);
        assert_eq!(notes[1].text.as_ref(), "now one look");
        assert!(!notes[1].styled);
    }
}

#[test]
fn rewritten_then_moved_sorted_deleted_undone_and_saved_repeatedly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moves.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>Alice:&#10;thirty</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>ten</t></text></comment>"#,
        r#"<comment ref="A3" authorId="0"><text><t>twenty</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "A2", "A3"],
            ..Fixture::default()
        },
    );

    // Rewritten twice, row inserted above, sorted, then saved.
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    book.set_note_text(SHEET, at("A1"), "first edit").unwrap();
    book.set_note_text(SHEET, at("A1"), "second edit").unwrap();
    book.insert_rows(SHEET, RowIdx::new(0).unwrap(), 1).unwrap();
    // Rows 2..=4 hold (30, "second edit"), (10, "ten"), (20, "twenty").
    book.sort(SHEET, range("A2:B4"), ColIdx::new(0).unwrap(), false)
        .unwrap();
    save_over(&book, &path);

    // Ascending sort puts 10 at A2, 20 at A3, 30 at A4.
    assert_eq!(
        reopen_summary(&path),
        vec![
            (at("A2"), NoteKind::Note, "ten".to_string()),
            (at("A3"), NoteKind::Note, "twenty".to_string()),
            (at("A4"), NoteKind::Note, "second edit".to_string()),
        ]
    );

    // Save again after a save, then undo back through edits and save again.
    let second_path = dir.path().join("save-cycle.xlsx");
    write_fixture(
        &second_path,
        &Fixture {
            comments,
            vml_cells: &["A1", "A2", "A3"],
            ..Fixture::default()
        },
    );
    let mut cycle = open_xlsx_with(&second_path, XlsxReader::Fast)
        .unwrap()
        .workbook;
    cycle.set_note_text(SHEET, at("A1"), "rewritten").unwrap();
    save_over(&cycle, &second_path);
    save_over(&cycle, &second_path);
    assert_eq!(
        reopen_summary(&second_path)[0],
        (at("A1"), NoteKind::Note, "rewritten".to_string())
    );

    // Rewritten then deleted then undone then saved.
    cycle.delete_notes(SHEET, &[range("A1")]).unwrap();
    save_over(&cycle, &second_path);
    assert_eq!(reopen_summary(&second_path).len(), 2);
    cycle.undo().unwrap();
    save_over(&cycle, &second_path);
    assert_eq!(
        reopen_summary(&second_path)[0],
        (at("A1"), NoteKind::Note, "rewritten".to_string())
    );

    // Undo the rewrite after save and save again restores the original text.
    cycle.undo().unwrap();
    save_over(&cycle, &second_path);
    assert_eq!(
        reopen_summary(&second_path)[0],
        (at("A1"), NoteKind::Note, "thirty".to_string())
    );
}

#[test]
fn abandoned_edit_group_after_note_edit_restores_text_undo_and_redo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("abandon.xlsx");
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

    let initial = vec![
        (at("A1"), NoteKind::Note, "one".to_string()),
        (at("A2"), NoteKind::Note, "two".to_string()),
    ];
    let v1 = vec![
        (at("A1"), NoteKind::Note, "v1".to_string()),
        (at("A2"), NoteKind::Note, "two".to_string()),
    ];
    let v2 = vec![
        (at("A1"), NoteKind::Note, "v2".to_string()),
        (at("A2"), NoteKind::Note, "two".to_string()),
    ];

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        book.set_note_text(SHEET, at("A1"), "v1").unwrap();
        book.set_note_text(SHEET, at("A1"), "v2").unwrap();
        book.undo().unwrap();
        assert_eq!(note_summary(&book, SHEET), v1);
        assert_eq!(book.undo_depth(), 1);
        assert!(book.can_undo());
        assert!(book.can_redo());

        let abandoned = book.as_one_undo_step_or_nothing(|book| {
            book.set_note_text(SHEET, at("A1"), "abandoned")?;
            book.set_note_text(SHEET, at("A2"), "")?;
            Err::<(), _>(EngineError::Rejected("taken back".to_string()))
        });
        assert!(abandoned.is_err());
        assert_eq!(note_summary(&book, SHEET), v1);
        assert_eq!(book.undo_depth(), 1);
        assert!(book.can_undo());
        assert!(book.can_redo());

        book.redo().unwrap();
        assert_eq!(note_summary(&book, SHEET), v2);
        book.undo().unwrap();
        assert_eq!(note_summary(&book, SHEET), v1);
        book.undo().unwrap();
        assert_eq!(note_summary(&book, SHEET), initial);
        book.redo().unwrap();
        assert_eq!(note_summary(&book, SHEET), v1);
        book.redo().unwrap();
        assert_eq!(note_summary(&book, SHEET), v2);
    }
}

#[test]
fn hibernation_recovery_copy_and_undo_limit_preserve_note_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hib.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>Alice</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>Alice:&#10;one</t></text></comment>"#,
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
    assert_eq!(
        book.set_note_text(SHEET, at("A1"), "edited one").unwrap(),
        NoteEdit::Written
    );

    // Recovery copy reflects rewritten note and preserves neighbour.
    let copy_path = dir.path().join("autosave-1-1-0.xlsx");
    let copy_snap = book.save_snapshot(&copy_path, SaveTarget::Copy).unwrap();
    save_xlsx(copy_snap).unwrap();
    let recovered = open_xlsx(&copy_path).unwrap().workbook;
    assert_eq!(
        note_summary(&recovered, SHEET),
        vec![
            (at("A1"), NoteKind::Note, "edited one".to_string()),
            (at("A2"), NoteKind::Note, "two".to_string()),
        ]
    );

    // Hibernation and wake preserve the rewritten text and its undo/redo.
    let dump = dir.path().join("book.zkh");
    let kept = book.hibernate(&dump).unwrap();
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    assert_eq!(
        note_summary(&woken, SHEET),
        vec![
            (at("A1"), NoteKind::Note, "edited one".to_string()),
            (at("A2"), NoteKind::Note, "two".to_string()),
        ]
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
        vec![
            (at("A1"), NoteKind::Note, "edited one".to_string()),
            (at("A2"), NoteKind::Note, "two".to_string()),
        ]
    );

    // Undo limit drops the older edit step cleanly when a new edit exceeds it.
    woken.limit_undo_history(1);
    assert_eq!(woken.dropped_undo_steps(), 0);
    woken.set_note_text(SHEET, at("A2"), "edited two").unwrap();
    assert_eq!(woken.dropped_undo_steps(), 1);
    woken.undo().unwrap();
    assert_eq!(
        note_summary(&woken, SHEET),
        vec![
            (at("A1"), NoteKind::Note, "edited one".to_string()),
            (at("A2"), NoteKind::Note, "two".to_string()),
        ]
    );
    assert!(!woken.can_undo());
}

fn prop_piece() -> impl Strategy<Value = &'static str> {
    prop_oneof![
        Just("abc"),
        Just(" "),
        Just("\t"),
        Just("\n"),
        Just("\r\n"),
        Just("\r"),
        Just("<&>\"'"),
        Just("]]>"),
        Just("<!--x-->"),
        Just("_x0041_"),
        Just("_x005F_"),
        Just("_x"),
        Just("\x00"),
        Just("\x01"),
        Just("\x0B"),
        Just("\x1F"),
        Just("😀"),
        Just("ñ"),
    ]
}

fn prop_note_text() -> impl Strategy<Value = String> {
    prop::collection::vec(prop_piece(), 1..12).prop_map(|pieces| pieces.concat())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn random_note_texts_round_trip_through_save_and_reopen(
        authored_text in prop_note_text(),
        plain_text in prop_note_text(),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prop.xlsx");
        let comments = concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
            r#"<authors><author>Alice</author></authors><commentList>"#,
            r#"<comment ref="A1" authorId="0"><text><r><rPr><b/></rPr><t>Alice:</t></r><r><t xml:space="preserve">&#10;seed</t></r></text></comment>"#,
            r#"<comment ref="A2" authorId="0"><text><t>seed</t></text></comment>"#,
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
        book.set_note_text(SHEET, at("A1"), &authored_text).unwrap();
        book.set_note_text(SHEET, at("A2"), &plain_text).unwrap();
        save_over(&book, &path);

        let expected_authored = authored_text.replace("\r\n", "\n").replace('\r', "\n");
        let expected_plain = plain_text.replace("\r\n", "\n").replace('\r', "\n");

        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
            let notes = reopened.cell_notes(SHEET).unwrap();
            prop_assert_eq!(notes.len(), 2);
            prop_assert_eq!(notes[0].author.as_deref(), Some("Alice"));
            prop_assert_eq!(notes[0].text.as_ref(), expected_authored.as_str());
            prop_assert_eq!(notes[1].author.as_deref(), None);
            prop_assert_eq!(notes[1].text.as_ref(), expected_plain.as_str());
        }
    }
}

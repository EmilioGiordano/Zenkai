use std::sync::Arc;

use zenkai_types::{ColIdx, NoteKind, RowIdx, ThreadComment};

use crate::file::open_xlsx_with;
use crate::notes_test_fixture::{Fixture, SHEET, at, range, read_part, save_over, write_fixture};
use crate::sheet_notes::{MAX_AUTHOR_CHARS, MAX_NOTE_CHARS};
use crate::workbook::Engine;
use crate::xlsx_read::XlsxReader;

const PERSONS: &str = concat!(
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
    r#"<personList xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
    r#"<person displayName="Ann" id="{AA-11}" userId="ann@example.com" providerId="None"/>"#,
    r#"<person displayName="Bob" id="{bb-22}" userId="bob@example.com" providerId="None"/>"#,
    r#"<person displayName="Cara&#10;Lin&#9;_x0001_Jr" id="{CC-33}" userId="cara@example.com" providerId="None"/>"#,
    r#"</personList>"#,
);

fn thread_at(book: &crate::Workbook, a1: &str) -> Vec<(Option<String>, String)> {
    let target = at(a1);
    let note = book
        .cell_notes(SHEET)
        .unwrap()
        .iter()
        .find(|note| note.at == target)
        .cloned()
        .unwrap_or_else(|| panic!("no note at {a1}"));
    assert_eq!(note.kind, NoteKind::Threaded);
    assert_eq!(note.author, None);
    assert_eq!(note.text.as_ref(), "");
    note.thread
        .iter()
        .map(|comment| {
            (
                comment.author.as_deref().map(str::to_string),
                comment.text.to_string(),
            )
        })
        .collect()
}

fn pair(author: Option<&str>, text: &str) -> (Option<String>, String) {
    (author.map(str::to_string), text.to_string())
}

#[test]
fn replies_follow_root_then_date_then_file_order_with_unknown_and_orphan_replies() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("threads.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>tc</author></authors><commentList>"#,
        r#"<comment ref="B2" authorId="0"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
        r#"<comment ref="C3" authorId="0"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let threaded = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
        r#"<threadedComment ref="B2" dT="2026-01-03T10:00:00.00" personId="{BB-22}" id="{R3}" parentId="{ROOT}"><text>late reply</text></threadedComment>"#,
        r#"<threadedComment ref="B2" dT="2026-01-02T10:00:00.00" personId="{aa-11}" id="{R1}" parentId="{ROOT}"><text>same time first</text></threadedComment>"#,
        r#"<threadedComment ref="B2" personId="{UNKNOWN}" id="{R_NODATE}" parentId="{ROOT}"><text>no date after first</text></threadedComment>"#,
        r#"<threadedComment ref="B2" dT="2026-01-02T10:00:00.00" personId="{cc-33}" id="{R2}" parentId="{ROOT}"><text>same time second</text></threadedComment>"#,
        r#"<threadedComment ref="B2" dT="2026-01-05T09:00:00.00" personId="{aa-11}" id="{ROOT}" done="1"><text>root comment</text><mentions><mention mentionpersonId="{bb-22}" mentionId="{M1}" startIndex="0" length="4"/></mentions></threadedComment>"#,
        r#"<threadedComment ref="C3" dT="2026-01-04T08:00:00.00" personId="{aa-11}" id="{ORPHAN}" parentId="{MISSING}"><text>orphan reply</text></threadedComment>"#,
        r#"</ThreadedComments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["B2", "C3"],
            threaded: Some(threaded),
            persons: Some(PERSONS),
            ..Fixture::default()
        },
    );

    let expected_b2 = vec![
        pair(Some("Ann"), "root comment"),
        pair(Some("Ann"), "same time first"),
        pair(None, "no date after first"),
        pair(Some("Cara Lin  Jr"), "same time second"),
        pair(Some("Bob"), "late reply"),
    ];
    let expected_c3 = vec![pair(Some("Ann"), "orphan reply")];

    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(thread_at(&book, "B2"), expected_b2, "{reader:?}");
        assert_eq!(thread_at(&book, "C3"), expected_c3, "{reader:?}");
    }
}

#[test]
fn replies_with_dates_written_in_other_ways_keep_their_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dates.xlsx");
    let comments = concat!(
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>tc</author></authors><commentList>"#,
        r#"<comment ref="B2" authorId="0"><text><t>placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let replies: String = [
        ("2026-01-01T10:00:01Z", "fifth"),
        ("2026-01-01T10:00:00.50Z", "third"),
        ("2026-01-01T10:00:00.5", "fourth"),
        ("2026-01-01T10:00:00Z", "first"),
        ("2026-01-01T10:00:00.00", "second"),
    ]
    .map(|(date, text)| {
        format!(
            r#"<threadedComment ref="B2" dT="{date}" id="{{{text}}}" parentId="{{ROOT}}"><text>{text}</text></threadedComment>"#
        )
    })
    .concat();
    let threaded = format!(
        concat!(
            r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
            r#"{}<threadedComment ref="B2" dT="2026-01-01T09:00:00.00" id="{{ROOT}}"><text>root</text></threadedComment>"#,
            r#"</ThreadedComments>"#,
        ),
        replies
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["B2"],
            threaded: Some(&threaded),
            ..Fixture::default()
        },
    );
    let book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(
        thread_at(&book, "B2"),
        ["root", "first", "second", "third", "fourth", "fifth"].map(|text| pair(None, text))
    );
}

#[test]
fn thread_text_and_names_decode_entities_line_breaks_and_enforce_caps() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("text.xlsx");
    let long_name = "ñ".repeat(MAX_AUTHOR_CHARS + 30);
    let long_text = "a".repeat(MAX_NOTE_CHARS + 200);
    let persons = format!(
        concat!(
            r#"<personList xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
            r#"<person displayName="{long_name}" id="{{LONG}}"/>"#,
            r#"<person displayName="   " id="{{BLANK}}"/>"#,
            r#"</personList>"#,
        ),
        long_name = long_name
    );
    let comments = concat!(
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>tc</author></authors><commentList>"#,
        r#"<comment ref="A1" authorId="0"><text><t>placeholder</t></text></comment>"#,
        r#"<comment ref="A2" authorId="0"><text><t>placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let threaded = format!(
        concat!(
            r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
            r#"<threadedComment ref="A1" personId="{{long}}" id="{{C1}}">"#,
            r#"<text>&amp;&lt;&gt;&quot;&apos; a_x000D__x000A_b_x000D_c&#13;&#10;d&#13;e&#10;f</text>"#,
            r#"</threadedComment>"#,
            r#"<threadedComment ref="A2" personId="{{blank}}" id="{{C2}}"><text>{long_text}</text></threadedComment>"#,
            r#"</ThreadedComments>"#,
        ),
        long_text = long_text
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["A1", "A2"],
            threaded: Some(&threaded),
            persons: Some(&persons),
            ..Fixture::default()
        },
    );

    let book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(
        thread_at(&book, "A1"),
        vec![pair(
            Some(&"ñ".repeat(MAX_AUTHOR_CHARS)),
            "&<>\"' a\nb\nc\nd\ne\nf"
        )]
    );
    assert_eq!(
        thread_at(&book, "A2"),
        vec![pair(None, &"a".repeat(MAX_NOTE_CHARS))]
    );
}

#[test]
fn thread_follows_insert_sort_undo_save_reopen_and_unchanged_save_keeps_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moves.xlsx");
    let comments = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>tc</author></authors><commentList>"#,
        r#"<comment ref="B1" authorId="0"><text><t>[Threaded comment]&#10;placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let threaded = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
        r#"<threadedComment ref="B1" dT="2026-01-01T09:00:00.00" personId="{aa-11}" id="{C1}"><text>thirty thread</text></threadedComment>"#,
        r#"<threadedComment ref="B1" dT="2026-01-01T10:00:00.00" personId="{bb-22}" id="{C2}" parentId="{C1}"><text>second reply</text></threadedComment>"#,
        r#"</ThreadedComments>"#,
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["B1"],
            threaded: Some(threaded),
            persons: Some(PERSONS),
            ..Fixture::default()
        },
    );

    let threaded_before = read_part(&path, "xl/threadedComments/threadedComment1.xml");
    let persons_before = read_part(&path, "xl/persons/person.xml");
    let comments_before = read_part(&path, "xl/comments1.xml");

    let expected = vec![
        pair(Some("Ann"), "thirty thread"),
        pair(Some("Bob"), "second reply"),
    ];

    // Editing an unrelated cell and saving leaves threaded and persons parts byte-identical.
    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    assert_eq!(thread_at(&book, "B1"), expected);
    book.set_input(SHEET, at("D5"), "touch").unwrap();
    save_over(&book, &path);
    assert_eq!(
        read_part(&path, "xl/threadedComments/threadedComment1.xml"),
        threaded_before
    );
    assert_eq!(read_part(&path, "xl/persons/person.xml"), persons_before);
    assert_eq!(read_part(&path, "xl/comments1.xml"), comments_before);

    // Insert row above: B1 moves to B2, undo puts it back on B1.
    book.insert_rows(SHEET, RowIdx::new(0).unwrap(), 1).unwrap();
    assert_eq!(thread_at(&book, "B2"), expected);
    book.undo().unwrap();
    assert_eq!(thread_at(&book, "B1"), expected);
    book.redo().unwrap();
    assert_eq!(thread_at(&book, "B2"), expected);
    book.undo().unwrap();

    // Sort ascending on column A (30, 10, 20): row 1 ("thirty") moves to row 3 (B3).
    book.sort(SHEET, range("A1:B3"), ColIdx::new(0).unwrap(), false)
        .unwrap();
    assert_eq!(thread_at(&book, "B3"), expected);
    book.undo().unwrap();
    assert_eq!(thread_at(&book, "B1"), expected);
    book.redo().unwrap();
    assert_eq!(thread_at(&book, "B3"), expected);

    // Save and reopen under both readers: thread is on B3, persons bytes unchanged.
    save_over(&book, &path);
    assert_eq!(read_part(&path, "xl/persons/person.xml"), persons_before);
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let reopened = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(thread_at(&reopened, "B3"), expected, "{reader:?}");
    }
}

#[test]
fn undo_history_weight_counts_deleted_thread_texts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("weight.xlsx");
    let big = "x".repeat(8_000);
    let comments = concat!(
        r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<authors><author>tc</author></authors><commentList>"#,
        r#"<comment ref="B2" authorId="0"><text><t>placeholder</t></text></comment>"#,
        r#"</commentList></comments>"#,
    );
    let threaded = format!(
        concat!(
            r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
            r#"<threadedComment ref="B2" personId="{{aa-11}}" id="{{C1}}"><text>{big}</text></threadedComment>"#,
            r#"</ThreadedComments>"#,
        ),
        big = big
    );
    write_fixture(
        &path,
        &Fixture {
            comments,
            vml_cells: &["B2"],
            threaded: Some(&threaded),
            persons: Some(PERSONS),
            ..Fixture::default()
        },
    );

    let mut book = open_xlsx_with(&path, XlsxReader::Fast).unwrap().workbook;
    let first: Arc<[ThreadComment]> = Arc::clone(&book.cell_notes(SHEET).unwrap()[0].thread);
    // Moving keeps the Arc shared, so the undo step does not count `big`.
    book.insert_rows(SHEET, RowIdx::new(0).unwrap(), 1).unwrap();
    assert!(Arc::ptr_eq(
        &first,
        &book.cell_notes(SHEET).unwrap()[0].thread
    ));
    let moved_bytes = book.undo_history_bytes();
    assert!(moved_bytes < big.len(), "{moved_bytes}");

    // Deleting the row lets go of the thread, so the undo step counts `big`.
    book.delete_rows(SHEET, RowIdx::new(2).unwrap(), 1).unwrap();
    assert!(book.cell_notes(SHEET).unwrap().is_empty());
    let deleted_bytes = book.undo_history_bytes();
    assert!(
        deleted_bytes >= moved_bytes + big.len(),
        "{deleted_bytes} vs {moved_bytes}"
    );
}

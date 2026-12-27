// Spec: a save warns before losing content. Rows or columns inserted or deleted on a sheet
// whose relationships hold only notes, or notes and tables, take each note to the cell it
// moved to, as Excel does, in the comments, the threaded comments and the VML shapes alike;
// a note whose cell was deleted goes without a warning, and undoing the move brings it back.
// A move that drops a table keeps the notes beside it.
// Notes that cannot be read with certainty are dropped and reported, as before.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};
use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::{Note, Table, Workbook as Source, Worksheet};
use zenkai_engine::{Engine, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

#[path = "note_moves/tables.rs"]
mod tables;

const SHEET: SheetId = SheetId(0);
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const SHEET_RELS: &str = "xl/worksheets/_rels/sheet1.xml.rels";
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const COMMENTS: &str = "xl/comments1.xml";
const DRAWING: &str = "xl/drawings/vmlDrawing1.vml";
const THREADED: &str = "xl/threadedComments/threadedComment1.xml";
const TABLE: &str = "xl/tables/table1.xml";
// Far enough for every note after the moves a case makes.
const SCANNED_ROWS: u32 = 64;
const SCANNED_COLUMNS: u16 = 32;

fn label(index: usize) -> String {
    format!("note{index:02}")
}

fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            (entry.name().to_string(), content)
        })
        .collect()
}

fn zipped(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in entries {
        writer
            .start_file(name.as_str(), zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(content).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn part(bytes: &[u8], name: &str) -> Option<String> {
    entries(bytes)
        .into_iter()
        .find(|(entry, _)| entry == name)
        .map(|(_, content)| String::from_utf8(content).unwrap())
}

fn edit_part(entries: &mut [(String, Vec<u8>)], name: &str, edit: impl FnOnce(String) -> String) {
    let entry = entries.iter_mut().find(|(entry, _)| entry == name).unwrap();
    let text = String::from_utf8(std::mem::take(&mut entry.1)).unwrap();
    entry.1 = edit(text).into_bytes();
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Beside {
    Nothing,
    // A table on K21:M24, under the headers TA, TB and TC, clear of every note.
    Table,
    // That table and a second one on Q21:R24, under TD and TE.
    TwoTables,
}

// Rows 21 to 24 from `first_column` on, a header row and three rows of numbers.
fn write_table(sheet: &mut Worksheet, first_column: u16, headers: &[&str]) {
    for (column, header) in (first_column..).zip(headers) {
        sheet.write_string(20, column, *header).unwrap();
        for row in 21..=23u32 {
            sheet
                .write_number(row, column, f64::from(row * 100 + u32::from(column)))
                .unwrap();
        }
    }
    let last_column = first_column + u16::try_from(headers.len()).unwrap() - 1;
    sheet
        .add_table(20, first_column, 23, last_column, &Table::new())
        .unwrap();
}

// Each note's cell holds the note's own label, so where the label is after the moves is
// where the note must be.
fn write_source(path: &Path, notes: &[CellPos], threaded: bool, beside: Beside) {
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    if beside != Beside::Nothing {
        write_table(sheet, 10, &["TA", "TB", "TC"]);
    }
    if beside == Beside::TwoTables {
        write_table(sheet, 16, &["TD", "TE"]);
    }
    for (index, at) in notes.iter().enumerate() {
        let (row, column) = (at.row.get(), at.col.get());
        sheet.write_string(row, column, label(index)).unwrap();
        sheet
            .insert_note(row, column, &Note::new(label(index)))
            .unwrap();
    }
    book.save(path).unwrap();
    if threaded {
        let mut parts = entries(&std::fs::read(path).unwrap());
        with_threaded_comments(&mut parts, notes);
        std::fs::write(path, zipped(&parts)).unwrap();
    }
}

// A thread on every note, with a reply on the first, as Excel keeps them beside the notes.
fn with_threaded_comments(parts: &mut Vec<(String, Vec<u8>)>, notes: &[CellPos]) {
    let id = |index: usize| format!("{{00000000-0000-0000-0000-0000000000{index:02}}}");
    let mut xml = String::from(
        r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">"#,
    );
    for (index, at) in notes.iter().enumerate() {
        xml.push_str(&format!(
            r#"<threadedComment ref="{at}" dT="2024-01-01T00:00:00.00" id="{}"><text>{}</text></threadedComment>"#,
            id(index),
            label(index)
        ));
    }
    xml.push_str(&format!(
        r#"<threadedComment ref="{}" dT="2024-01-01T00:00:00.00" id="{}" parentId="{}"><text>reply</text></threadedComment>"#,
        notes[0],
        id(99),
        id(0)
    ));
    xml.push_str("</ThreadedComments>");
    parts.push((THREADED.to_string(), xml.into_bytes()));
    edit_part(parts, SHEET_RELS, |rels| {
        rels.replace(
            "</Relationships>",
            concat!(
                r#"<Relationship Id="rId9" "#,
                r#"Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" "#,
                r#"Target="../threadedComments/threadedComment1.xml"/></Relationships>"#
            ),
        )
    });
    edit_part(parts, "[Content_Types].xml", |types| {
        types.replace(
            "</Types>",
            concat!(
                r#"<Override PartName="/xl/threadedComments/threadedComment1.xml" "#,
                r#"ContentType="application/vnd.ms-excel.threadedcomments+xml"/></Types>"#
            ),
        )
    });
}

// Where each note's label is now; None once its cell was deleted.
fn labels(book: &Workbook, count: usize) -> Vec<Option<CellPos>> {
    let mut found = vec![None; count];
    for row in 0..SCANNED_ROWS {
        for column in 0..SCANNED_COLUMNS {
            let at = CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(column).unwrap());
            let text = book.input(SHEET, at);
            if let Some(index) = (0..count).find(|index| text == label(*index)) {
                found[index] = Some(at);
            }
        }
    }
    found
}

// The cell each element named `element` refers to, by the note label its text holds.
fn refs_by_label(xml: &str, element: &str) -> BTreeMap<String, Vec<String>> {
    let document = roxmltree::Document::parse(xml).unwrap();
    let mut refs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for node in document
        .descendants()
        .filter(|node| node.tag_name().name() == element)
    {
        let text: String = node
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect();
        refs.entry(text)
            .or_default()
            .push(node.attribute("ref").unwrap().to_string());
    }
    refs
}

fn shape_cells(vml: &str) -> BTreeSet<(u32, u16)> {
    let document = roxmltree::Document::parse(vml).unwrap();
    let number = |data: roxmltree::Node, name: &str| -> String {
        data.children()
            .find(|child| child.tag_name().name() == name)
            .and_then(|child| child.text())
            .unwrap()
            .trim()
            .to_string()
    };
    document
        .descendants()
        .filter(|node| node.tag_name().name() == "ClientData")
        .map(|data| {
            assert_eq!(data.attribute("ObjectType"), Some("Note"));
            (
                number(data, "Row").parse().unwrap(),
                number(data, "Column").parse().unwrap(),
            )
        })
        .collect()
}

struct Saved {
    dropped: Vec<Unsupported>,
    bytes: Vec<u8>,
}

fn save(book: &Workbook, path: &Path) -> Saved {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    Saved {
        dropped,
        bytes: std::fs::read(path).unwrap(),
    }
}

// Every note the moves left is on its label's cell in each part, and no other is there.
fn assert_notes_follow(bytes: &[u8], expected: &[Option<CellPos>], threaded: bool) {
    let placed: BTreeMap<String, String> = expected
        .iter()
        .enumerate()
        .filter_map(|(index, at)| at.map(|at| (label(index), at.to_string())))
        .collect();
    let comments = refs_by_label(&part(bytes, COMMENTS).unwrap(), "comment");
    let comment_cells: BTreeMap<String, String> = comments
        .into_iter()
        .map(|(text, refs)| {
            assert_eq!(refs.len(), 1, "{text}");
            let label = (0..expected.len())
                .map(label)
                .find(|label| text.contains(label.as_str()))
                .unwrap();
            (label, refs[0].clone())
        })
        .collect();
    assert_eq!(comment_cells, placed);
    let shapes: BTreeSet<(u32, u16)> = expected
        .iter()
        .flatten()
        .map(|at| (at.row.get(), at.col.get()))
        .collect();
    assert_eq!(shape_cells(&part(bytes, DRAWING).unwrap()), shapes);
    if threaded {
        let threads = refs_by_label(&part(bytes, THREADED).unwrap(), "threadedComment");
        let mut expected_threads: BTreeMap<String, Vec<String>> = placed
            .iter()
            .map(|(label, at)| (label.clone(), vec![at.clone()]))
            .collect();
        if let Some(first) = expected[0] {
            expected_threads.insert("reply".to_string(), vec![first.to_string()]);
        }
        assert_eq!(threads, expected_threads);
    }
}

// Excel repairs a file whose sheet names a relationship it lacks, and one whose relationships
// point at a table the sheet does not list or at a part that is not there.
fn assert_sheet_links(bytes: &[u8]) {
    let sheet = part(bytes, SHEET_PART).unwrap();
    let sheet = roxmltree::Document::parse(&sheet).unwrap();
    let named_by = |element: &str| -> BTreeSet<String> {
        sheet
            .descendants()
            .filter(|node| node.tag_name().name() == element)
            .filter_map(|node| node.attribute((RELATIONSHIPS, "id")))
            .map(str::to_string)
            .collect()
    };
    let rels = part(bytes, SHEET_RELS).unwrap();
    let rels = roxmltree::Document::parse(&rels).unwrap();
    let declared = |kind: &str| -> BTreeSet<String> {
        rels.descendants()
            .filter(|node| {
                node.attribute("Type")
                    .is_some_and(|url| url.rsplit('/').next() == Some(kind))
            })
            .map(|node| node.attribute("Id").unwrap().to_string())
            .collect()
    };
    assert_eq!(named_by("tablePart"), declared("table"));
    assert_eq!(named_by("legacyDrawing"), declared("vmlDrawing"));
    let types = part(bytes, "[Content_Types].xml").unwrap();
    assert!(types.contains(r#"Extension="vml""#), "{types}");
    for target in rels
        .descendants()
        .filter_map(|node| node.attribute("Target"))
    {
        let name = target.replacen("../", "xl/", 1);
        assert!(part(bytes, &name).is_some(), "{name} is missing");
        assert!(
            name.ends_with(".vml") || types.contains(&format!("\"/{name}\"")),
            "{name} has no content type: {types}"
        );
    }
}

// Whether a save into the file said it lost a table. A move that drops a table takes it alone,
// never the notes; a later save into that file cannot write the table back, even after an
// undo, and says so.
#[derive(Default)]
struct Reported {
    tables: bool,
}

impl Reported {
    fn save_and_check(
        &mut self,
        book: &Workbook,
        path: &Path,
        count: usize,
        threaded: bool,
        beside: Beside,
    ) {
        let saved = save(book, path);
        let tables = match beside {
            Beside::Nothing => 0,
            Beside::Table => 1,
            Beside::TwoTables => 2,
        };
        self.tables |= tables > 0 && saved.dropped.contains(&Unsupported::Tables);
        if self.tables {
            let told = [Unsupported::Tables];
            assert!(
                saved.dropped.iter().all(|kind| told.contains(kind)),
                "{:?}",
                saved.dropped
            );
        } else {
            assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
            let sheet = part(&saved.bytes, SHEET_PART).unwrap();
            assert_eq!(sheet.matches("<tablePart ").count(), tables, "{sheet}");
        }
        assert_sheet_links(&saved.bytes);
        let expected = labels(book, count);
        assert_notes_follow(&saved.bytes, &expected, threaded);
        let reopened = open_xlsx(path).unwrap().workbook;
        assert_eq!(labels(&reopened, count), expected);
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    InsertRows(u32, u32),
    DeleteRows(u32, u32),
    InsertColumns(u16, u16),
    DeleteColumns(u16, u16),
    Undo,
    Save,
}

// Up to the rows and columns of the tables, so a move also takes a header row or a whole table.
fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0u32..24, 1u32..4).prop_map(|(at, count)| Step::InsertRows(at, count)),
        (0u32..24, 1u32..4).prop_map(|(at, count)| Step::DeleteRows(at, count)),
        (0u16..18, 1u16..3).prop_map(|(at, count)| Step::InsertColumns(at, count)),
        (0u16..18, 1u16..3).prop_map(|(at, count)| Step::DeleteColumns(at, count)),
        Just(Step::Undo),
        Just(Step::Save),
    ]
}

fn apply(book: &mut Workbook, step: Step) {
    let row = |at: u32| RowIdx::new(at).unwrap();
    let column = |at: u16| ColIdx::new(at).unwrap();
    match step {
        Step::InsertRows(at, count) => book.insert_rows(SHEET, row(at), count),
        Step::DeleteRows(at, count) => book.delete_rows(SHEET, row(at), count),
        Step::InsertColumns(at, count) => book.insert_columns(SHEET, column(at), count),
        Step::DeleteColumns(at, count) => book.delete_columns(SHEET, column(at), count),
        Step::Undo | Step::Save => unreachable!("not a move"),
    }
    .unwrap();
}

fn cell(row: u32, column: u16) -> CellPos {
    CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(column).unwrap())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    #[test]
    fn notes_follow_their_cells_through_moves_undos_saves_and_reopens(
        cells in prop::collection::btree_set((0u32..16, 0u16..8), 1..7),
        threaded in any::<bool>(),
        beside in prop_oneof![
            Just(Beside::Nothing),
            Just(Beside::Table),
            Just(Beside::TwoTables),
        ],
        steps in prop::collection::vec(step(), 1..10),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.xlsx");
        let notes: Vec<CellPos> = cells.into_iter().map(|(row, column)| cell(row, column)).collect();
        write_source(&source, &notes, threaded, beside);
        let path = dir.path().join("book.xlsx");
        let mut book = open_xlsx(&source).unwrap().workbook;
        let mut undoable = 0;
        let mut reported = Reported::default();
        for step in steps {
            match step {
                Step::Save => reported.save_and_check(&book, &path, notes.len(), threaded, beside),
                Step::Undo if undoable > 0 => {
                    book.undo().unwrap();
                    undoable -= 1;
                }
                Step::Undo => {}
                moved => {
                    apply(&mut book, moved);
                    undoable += 1;
                }
            }
        }
        reported.save_and_check(&book, &path, notes.len(), threaded, beside);
        // Notes read back from a file this save wrote move again.
        let mut reopened = open_xlsx(&path).unwrap().workbook;
        reopened.insert_rows(SHEET, RowIdx::new(0).unwrap(), 1).unwrap();
        let reopened_path = dir.path().join("reopened.xlsx");
        reported.save_and_check(&reopened, &reopened_path, notes.len(), threaded, beside);
    }
}

// Deliberately as Excel: deleting a noted cell deletes its note with no warning.
#[test]
fn undoing_a_delete_brings_the_note_back() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    let notes = [cell(1, 1), cell(4, 1)];
    write_source(&source, &notes, true, Beside::Nothing);
    let original = std::fs::read(&source).unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = open_xlsx(&source).unwrap().workbook;
    book.delete_rows(SHEET, RowIdx::new(1).unwrap(), 1).unwrap();
    let deleted = save(&book, &path);
    assert!(deleted.dropped.is_empty(), "{:?}", deleted.dropped);
    assert_notes_follow(&deleted.bytes, &[None, Some(cell(3, 1))], true);

    book.undo().unwrap();
    let undone = save(&book, &path);
    assert!(undone.dropped.is_empty(), "{:?}", undone.dropped);
    assert_notes_follow(&undone.bytes, &notes.map(Some), true);
    for name in [COMMENTS, THREADED, SHEET_RELS] {
        assert_eq!(part(&undone.bytes, name), part(&original, name), "{name}");
    }
    book.redo().unwrap();
    let redone = save(&book, &path);
    assert_notes_follow(&redone.bytes, &[None, Some(cell(3, 1))], true);
}

#[test]
fn a_save_without_moves_leaves_the_note_parts_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    write_source(&source, &[cell(2, 2)], true, Beside::Nothing);
    let original = std::fs::read(&source).unwrap();
    let mut book = open_xlsx(&source).unwrap().workbook;
    book.set_input(SHEET, cell(0, 0), "edited").unwrap();
    let saved = save(&book, &dir.path().join("book.xlsx"));
    for name in [COMMENTS, DRAWING, THREADED, SHEET_RELS] {
        assert_eq!(part(&saved.bytes, name), part(&original, name), "{name}");
    }
}

// Notes that cannot be read with certainty go with the relationships, and the save says so.
#[test]
fn notes_that_cannot_be_rewritten_are_dropped_and_reported() {
    let unclosed = |vml: String| vml.replace("</div>", "<br></div>");
    let button = |vml: String| vml.replace("ObjectType=\"Note\"", "ObjectType=\"Button\"");
    let edits: [(&str, &dyn Fn(String) -> String); 2] = [
        ("VML that is not well-formed", &unclosed),
        ("a shape that is not a note", &button),
    ];
    for (case, edit) in edits {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.xlsx");
        write_source(&source, &[cell(2, 2)], false, Beside::Nothing);
        let mut parts = entries(&std::fs::read(&source).unwrap());
        edit_part(&mut parts, DRAWING, edit);
        std::fs::write(&source, zipped(&parts)).unwrap();
        let mut book = open_xlsx(&source).unwrap().workbook;
        book.insert_rows(SHEET, RowIdx::new(0).unwrap(), 1).unwrap();
        let saved = save(&book, &dir.path().join("moved.xlsx"));
        assert!(
            saved.dropped.contains(&Unsupported::Comments),
            "{case}: {:?}",
            saved.dropped
        );
        assert_eq!(part(&saved.bytes, SHEET_RELS), None, "{case}");
    }
}

#[test]
fn a_threaded_comment_without_its_note_drops_and_reports_the_notes() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    write_source(&source, &[cell(2, 2)], true, Beside::Nothing);
    let mut parts = entries(&std::fs::read(&source).unwrap());
    edit_part(&mut parts, THREADED, |xml| {
        xml.replacen("ref=\"C3\"", "ref=\"H9\"", 1)
    });
    std::fs::write(&source, zipped(&parts)).unwrap();
    let mut book = open_xlsx(&source).unwrap().workbook;
    book.delete_columns(SHEET, ColIdx::new(0).unwrap(), 1)
        .unwrap();
    let saved = save(&book, &dir.path().join("moved.xlsx"));
    assert!(
        saved.dropped.contains(&Unsupported::Comments),
        "{:?}",
        saved.dropped
    );
    assert_eq!(part(&saved.bytes, SHEET_RELS), None);
}

// A part name spelled with an empty segment names the same part, so its notes still move.
#[test]
fn a_note_part_spelled_another_way_is_written_where_the_package_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    write_source(&source, &[cell(1, 1)], false, Beside::Nothing);
    let spelled = "xl//comments1.xml";
    let mut parts = entries(&std::fs::read(&source).unwrap());
    let comments = parts.iter_mut().find(|(name, _)| name == COMMENTS).unwrap();
    comments.0 = spelled.to_string();
    edit_part(&mut parts, SHEET_RELS, |rels| {
        assert!(rels.contains("\"../comments1.xml\""), "{rels}");
        rels.replace("\"../comments1.xml\"", "\"..//comments1.xml\"")
    });
    std::fs::write(&source, zipped(&parts)).unwrap();
    let mut book = open_xlsx(&source).unwrap().workbook;
    book.insert_rows(SHEET, RowIdx::new(0).unwrap(), 1).unwrap();
    let saved = save(&book, &dir.path().join("book.xlsx"));
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    let written = part(&saved.bytes, spelled).unwrap();
    assert!(written.contains(r#"ref="B3""#), "{written}");
    assert_eq!(
        shape_cells(&part(&saved.bytes, DRAWING).unwrap()),
        BTreeSet::from([(2, 1)])
    );
}

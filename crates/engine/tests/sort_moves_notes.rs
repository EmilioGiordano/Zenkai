// Issue 1100: a note, a threaded comment and a link stay with the cell they were put on when a
// sort or Remove Duplicates moves it. Each of them carries the text of its cell, so wherever
// the rows end, the cell it names must hold that text.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Cursor, Read, Write};
use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::{Note, Table, Url, Workbook as Source};
use zenkai_engine::{
    Engine, EngineError, HeaderRow, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, Range, SheetId, ShownValues};

const SHEET: SheetId = SheetId(0);
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const SHEET_RELS: &str = "xl/worksheets/_rels/sheet1.xml.rels";
const COMMENTS: &str = "xl/comments1.xml";
const DRAWING: &str = "xl/drawings/vmlDrawing1.vml";
const THREADED: &str = "xl/threadedComments/threadedComment1.xml";
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const COLUMNS: u16 = 4;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn col(letter: &str) -> ColIdx {
    at(&format!("{letter}1")).col
}

fn cell(row: u32, column: u16) -> CellPos {
    CellPos::new(
        zenkai_types::RowIdx::new(row).unwrap(),
        ColIdx::new(column).unwrap(),
    )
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

fn part(bytes: &[u8], name: &str) -> String {
    entries(bytes)
        .into_iter()
        .find(|(entry, _)| entry == name)
        .map(|(_, content)| String::from_utf8(content).unwrap())
        .unwrap_or_else(|| panic!("{name} is missing"))
}

fn edit_part(path: &Path, name: &str, edit: impl FnOnce(String) -> String) {
    let mut parts = entries(&std::fs::read(path).unwrap());
    let entry = parts.iter_mut().find(|(entry, _)| entry == name).unwrap();
    let text = String::from_utf8(std::mem::take(&mut entry.1)).unwrap();
    entry.1 = edit(text).into_bytes();
    std::fs::write(path, zipped(&parts)).unwrap();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Note,
    // A note with a thread of comments on it.
    Thread,
    // Points into the relationships of the sheet.
    WebLink,
    PlaceLink,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Beside {
    Nothing,
    // A table over every row, the first one its header.
    Table,
}

struct Sheet {
    // By row, from A1.
    rows: Vec<Vec<String>>,
    carried: Vec<(CellPos, Kind)>,
    beside: Beside,
}

impl Sheet {
    fn text(&self, pos: CellPos) -> &str {
        &self.rows[pos.row.get() as usize][usize::from(pos.col.get())]
    }

    fn write(&self, path: &Path) {
        let mut book = Source::new();
        let sheet = book.add_worksheet();
        for (row, texts) in (0u32..).zip(&self.rows) {
            for (column, text) in (0u16..).zip(texts) {
                match text.parse::<f64>() {
                    Ok(number) => sheet.write_number(row, column, number).unwrap(),
                    Err(_) => sheet.write_string(row, column, text).unwrap(),
                };
            }
        }
        for (index, (pos, kind)) in (1u32..).zip(&self.carried) {
            let (row, column, text) = (pos.row.get(), pos.col.get(), self.text(*pos));
            match kind {
                Kind::Note | Kind::Thread => {
                    let note = Note::new(text)
                        .set_width(100 + 20 * index)
                        .set_height(60 + 20 * index);
                    sheet.insert_note(row, column, &note).unwrap();
                }
                Kind::WebLink | Kind::PlaceLink => {
                    let link = match kind {
                        Kind::WebLink => format!("https://example.com/{text}"),
                        _ => "internal:Sheet1!A1".to_string(),
                    };
                    let url = Url::new(link).set_text(text).set_tip(text);
                    sheet.write_url(row, column, url).unwrap();
                }
            }
        }
        if self.beside == Beside::Table {
            let last_row = u32::try_from(self.rows.len()).unwrap() - 1;
            let last_column = u16::try_from(self.rows[0].len()).unwrap() - 1;
            sheet
                .add_table(0, 0, last_row, last_column, &Table::new())
                .unwrap();
        }
        book.save(path).unwrap();
        self.add_threads(path);
    }

    fn add_threads(&self, path: &Path) {
        let threads = self
            .carried
            .iter()
            .filter(|(_, kind)| *kind == Kind::Thread);
        let mut xml = String::new();
        for (index, (pos, _)) in threads.enumerate() {
            xml.push_str(&format!(
                r#"<threadedComment ref="{pos}" dT="2024-01-01T00:00:00.00" id="{{00000000-0000-0000-0000-0000000000{index:02}}}"><text>{}</text></threadedComment>"#,
                self.text(*pos)
            ));
        }
        if xml.is_empty() {
            return;
        }
        edit_part(path, SHEET_RELS, |rels| {
            rels.replace(
                "</Relationships>",
                concat!(
                    r#"<Relationship Id="rIdThreads" "#,
                    r#"Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" "#,
                    r#"Target="../threadedComments/threadedComment1.xml"/></Relationships>"#
                ),
            )
        });
        edit_part(path, "[Content_Types].xml", |types| {
            types.replace(
                "</Types>",
                concat!(
                    r#"<Override PartName="/xl/threadedComments/threadedComment1.xml" "#,
                    r#"ContentType="application/vnd.ms-excel.threadedcomments+xml"/></Types>"#
                ),
            )
        });
        let mut parts = entries(&std::fs::read(path).unwrap());
        parts.push((
            THREADED.to_string(),
            format!(
                r#"<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">{xml}</ThreadedComments>"#
            )
            .into_bytes(),
        ));
        std::fs::write(path, zipped(&parts)).unwrap();
    }

    // What a file of it holds of each kind: a thread is on a note.
    fn labels(&self) -> BTreeSet<(Kind, String)> {
        let mut labels = BTreeSet::new();
        for (pos, kind) in &self.carried {
            let text = self.text(*pos).to_string();
            if *kind == Kind::Thread {
                labels.insert((Kind::Note, text.clone()));
            }
            labels.insert((*kind, text));
        }
        labels
    }
}

struct Saved {
    dropped: Vec<Unsupported>,
    bytes: Vec<u8>,
}

fn save_to(book: &Workbook, path: &Path, target: SaveTarget) -> Saved {
    let snapshot = book.save_snapshot(path, target).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    Saved {
        dropped,
        bytes: std::fs::read(path).unwrap(),
    }
}

fn save(book: &Workbook, path: &Path) -> Saved {
    save_to(book, path, SaveTarget::Document)
}

fn texts_of(node: roxmltree::Node) -> String {
    node.descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect()
}

// Each note, thread and link of the file: where it is and the text it was written with. The
// writer puts the author and a line break before the text of a note.
fn carried_in(bytes: &[u8]) -> Vec<(Kind, CellPos, String)> {
    let mut found = Vec::new();
    let names: BTreeSet<String> = entries(bytes).into_iter().map(|(name, _)| name).collect();
    for (name, element, kind) in [
        (COMMENTS, "comment", Kind::Note),
        (THREADED, "threadedComment", Kind::Thread),
    ] {
        if !names.contains(name) {
            continue;
        }
        let xml = part(bytes, name);
        let document = roxmltree::Document::parse(&xml).unwrap();
        for node in document
            .descendants()
            .filter(|node| node.tag_name().name() == element)
        {
            let text = texts_of(node);
            let text = text.rsplit(['\n', ':']).next().unwrap().trim().to_string();
            found.push((kind, at(node.attribute("ref").unwrap()), text));
        }
    }
    let xml = part(bytes, SHEET_PART);
    let document = roxmltree::Document::parse(&xml).unwrap();
    for node in document
        .descendants()
        .filter(|node| node.tag_name().name() == "hyperlink")
    {
        let kind = match node.attribute((RELATIONSHIPS, "id")) {
            Some(id) => {
                let rels = part(bytes, SHEET_RELS);
                assert!(rels.contains(&format!("\"{id}\"")), "{id} points nowhere");
                Kind::WebLink
            }
            None => Kind::PlaceLink,
        };
        let text = node.attribute("tooltip").unwrap().to_string();
        found.push((kind, at(node.attribute("ref").unwrap()), text));
    }
    found
}

// Of each note's box, by the cell it is on: its columns and rows and the offsets in them.
fn boxes(bytes: &[u8]) -> Vec<(CellPos, [i64; 8])> {
    let vml = part(bytes, DRAWING);
    let document = roxmltree::Document::parse(&vml).unwrap();
    document
        .descendants()
        .filter(|node| node.tag_name().name() == "ClientData")
        .filter(|node| node.attribute("ObjectType") == Some("Note"))
        .map(|data| {
            let text = |name: &str| {
                data.children()
                    .find(|child| child.tag_name().name() == name)
                    .and_then(|child| child.text())
                    .unwrap()
            };
            let pos = cell(
                text("Row").trim().parse().unwrap(),
                text("Column").trim().parse().unwrap(),
            );
            let anchor: Vec<i64> = text("Anchor")
                .split(',')
                .map(|number| number.trim().parse().unwrap())
                .collect();
            (pos, anchor.try_into().unwrap())
        })
        .collect()
}

fn size([left, dx, top, dy, right, end_dx, bottom, end_dy]: [i64; 8]) -> [i64; 6] {
    [right - left, bottom - top, dx, dy, end_dx, end_dy]
}

// Every one in the file is on the cell with its text, in the open workbook and in the file.
fn assert_beside(book: &Workbook, saved: &Saved, expected: &BTreeSet<(Kind, String)>, path: &Path) {
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    let reopened = open_xlsx(path).unwrap().workbook;
    let carried = carried_in(&saved.bytes);
    for (kind, pos, text) in &carried {
        assert_eq!(&book.input(SHEET, *pos), text, "{kind:?} on {pos}");
        assert_eq!(&reopened.input(SHEET, *pos), text, "{kind:?} on {pos}");
    }
    let labels: BTreeSet<(Kind, String)> = carried
        .iter()
        .map(|(kind, _, text)| (*kind, text.clone()))
        .collect();
    assert_eq!(&labels, expected);
    assert_eq!(carried.len(), expected.len());
    let notes: HashSet<CellPos> = carried
        .iter()
        .filter(|(kind, ..)| *kind == Kind::Note)
        .map(|(_, pos, _)| *pos)
        .collect();
    if !notes.is_empty() {
        let shapes: HashSet<CellPos> = boxes(&saved.bytes).iter().map(|(pos, _)| *pos).collect();
        assert_eq!(shapes, notes);
    }
}

fn texts(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter()
        .map(|row| row.iter().map(|text| text.to_string()).collect())
        .collect()
}

// The case of the issue: 5 to 1 in A1:A5 and a name beside each.
fn five_records() -> Sheet {
    Sheet {
        rows: texts(&[
            &["5", "ana", "home1"],
            &["4", "bea", "home2"],
            &["3", "cora", "home3"],
            &["2", "dana", "home4"],
            &["1", "eva", "home5"],
        ]),
        carried: vec![
            (at("B1"), Kind::Note),
            (at("B2"), Kind::Thread),
            (at("C1"), Kind::WebLink),
            (at("C4"), Kind::PlaceLink),
        ],
        beside: Beside::Nothing,
    }
}

fn opened(sheet: &Sheet, dir: &Path) -> Workbook {
    let source = dir.join("source.xlsx");
    sheet.write(&source);
    open_xlsx(&source).unwrap().workbook
}

#[test]
fn a_sort_takes_notes_threads_and_links_with_their_cells() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let sheet = five_records();
    let expected = sheet.labels();
    let mut book = opened(&sheet, dir.path());
    let original = std::fs::read(dir.path().join("source.xlsx")).unwrap();

    book.sort(SHEET, range("A1:C5"), col("A"), false).unwrap();
    assert_eq!(book.input(SHEET, at("B5")), "ana");
    let sorted = save(&book, &path);
    assert_beside(&book, &sorted, &expected, &path);
    let of = |kind: Kind| {
        carried_in(&sorted.bytes)
            .into_iter()
            .find(|(own, ..)| *own == kind)
            .unwrap()
            .1
    };
    assert_eq!(of(Kind::Thread), at("B4"));
    assert_eq!(of(Kind::WebLink), at("C5"));
    assert_eq!(of(Kind::PlaceLink), at("C2"));

    book.undo().unwrap();
    let undone = save(&book, &path);
    assert_beside(&book, &undone, &expected, &path);
    for name in [COMMENTS, THREADED, DRAWING, SHEET_RELS] {
        assert_eq!(part(&undone.bytes, name), part(&original, name), "{name}");
    }

    book.redo().unwrap();
    let redone = save(&book, &path);
    assert_beside(&book, &redone, &expected, &path);
    for name in [COMMENTS, THREADED, DRAWING, SHEET_RELS, SHEET_PART] {
        assert_eq!(
            part(&redone.bytes, name),
            part(&sorted.bytes, name),
            "{name}"
        );
    }

    // What the sorted file holds moves again.
    let mut reopened = open_xlsx(&path).unwrap().workbook;
    reopened
        .sort(SHEET, range("A1:C5"), col("A"), true)
        .unwrap();
    let again = dir.path().join("again.xlsx");
    let saved = save(&reopened, &again);
    assert_beside(&reopened, &saved, &expected, &again);
}

#[test]
fn an_undone_sort_that_was_never_saved_leaves_the_parts_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(&five_records(), dir.path());
    let original = std::fs::read(dir.path().join("source.xlsx")).unwrap();
    book.sort(SHEET, range("A1:C5"), col("A"), false).unwrap();
    book.undo().unwrap();
    let saved = save(&book, &dir.path().join("book.xlsx"));
    for name in [COMMENTS, THREADED, DRAWING, SHEET_RELS, SHEET_PART] {
        assert_eq!(part(&saved.bytes, name), part(&original, name), "{name}");
    }
}

#[test]
fn the_box_of_a_note_moves_with_it_and_keeps_its_size() {
    let dir = tempfile::tempdir().unwrap();
    let mut sheet = five_records();
    sheet.carried = vec![
        (at("B2"), Kind::Note),
        (at("B3"), Kind::Note),
        (at("B4"), Kind::Note),
    ];
    let mut book = opened(&sheet, dir.path());
    let before = boxes(&std::fs::read(dir.path().join("source.xlsx")).unwrap());
    book.sort(SHEET, range("A1:C5"), col("A"), false).unwrap();
    let after = boxes(&save(&book, &dir.path().join("book.xlsx")).bytes);
    assert_eq!(before.len(), 3);
    assert_eq!(before.len(), after.len());
    for ((pos, old), (moved, new)) in before.into_iter().zip(after) {
        assert_eq!(moved.row.get(), 4 - pos.row.get());
        assert_eq!(size(new), size(old));
        assert_eq!(
            new[2] - i64::from(moved.row.get()),
            old[2] - i64::from(pos.row.get())
        );
    }
}

#[test]
fn a_sort_of_some_columns_leaves_what_is_on_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let sheet = five_records();
    let mut book = opened(&sheet, dir.path());
    book.sort(SHEET, range("A1:B4"), col("A"), false).unwrap();
    let saved = save(&book, &path);
    assert_beside(&book, &saved, &sheet.labels(), &path);
    let links: Vec<CellPos> = carried_in(&saved.bytes)
        .into_iter()
        .filter(|(kind, ..)| matches!(kind, Kind::WebLink | Kind::PlaceLink))
        .map(|(_, pos, _)| pos)
        .collect();
    assert_eq!(links, [at("C1"), at("C4")]);
}

fn six_cities(beside: Beside) -> Sheet {
    Sheet {
        rows: texts(&[
            &["Number", "City", "Page"],
            &["6", "Rome", "p1"],
            &["5", "Oslo", "p2"],
            &["4", "Lima", "p3"],
            &["3", "Bonn", "p4"],
            &["2", "Cork", "p5"],
        ]),
        carried: vec![
            (at("B1"), Kind::Note),
            (at("B2"), Kind::Note),
            (at("B3"), Kind::Thread),
            (at("B6"), Kind::Note),
            (at("C3"), Kind::WebLink),
            (at("C5"), Kind::WebLink),
        ],
        beside,
    }
}

#[test]
fn the_sort_of_the_filter_list_keeps_what_is_on_hidden_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let sheet = six_cities(Beside::Nothing);
    let mut book = opened(&sheet, dir.path());
    book.toggle_auto_filter(SHEET, range("A1:C6")).unwrap();
    let shown = ShownValues {
        values: ["Rome", "Lima", "Cork"].map(str::to_string).to_vec(),
        blanks: false,
    };
    book.set_column_filter(SHEET, col("B"), Some(shown))
        .unwrap();
    book.sort_filter(SHEET, col("A"), false).unwrap();
    assert_eq!(book.input(SHEET, at("B2")), "Cork");
    assert_eq!(book.input(SHEET, at("B3")), "Oslo");
    let saved = save(&book, &path);
    assert_beside(&book, &saved, &sheet.labels(), &path);
    let threads: Vec<CellPos> = carried_in(&saved.bytes)
        .into_iter()
        .filter(|(kind, ..)| *kind == Kind::Thread)
        .map(|(_, pos, _)| pos)
        .collect();
    assert_eq!(threads, [at("B3")]);
    book.undo().unwrap();
    let undone = save(&book, &path);
    assert_beside(&book, &undone, &sheet.labels(), &path);
    assert_eq!(book.input(SHEET, at("B2")), "Rome");
}

#[test]
fn a_sort_in_a_table_takes_them_too_and_keeps_the_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let sheet = six_cities(Beside::Table);
    let mut book = opened(&sheet, dir.path());
    book.sort(SHEET, range("A1:C6"), col("A"), false).unwrap();
    assert_eq!(book.input(SHEET, at("B2")), "Cork");
    let saved = save(&book, &path);
    assert_beside(&book, &saved, &sheet.labels(), &path);
    assert!(part(&saved.bytes, SHEET_PART).contains("<tablePart "));
}

// Deliberately as Excel deletes a row: what is on the cells of a removed row goes with them.
#[test]
fn removing_duplicates_takes_them_up_with_the_rows_that_are_left() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let sheet = Sheet {
        rows: texts(&[
            &["1", "ana", "home1"],
            &["1", "bea", "home2"],
            &["2", "cora", "home3"],
            &["2", "dana", "home4"],
            &["3", "eva", "home5"],
        ]),
        carried: vec![
            (at("B1"), Kind::Note),
            (at("B2"), Kind::Note),
            (at("B3"), Kind::Thread),
            (at("C4"), Kind::WebLink),
            (at("C5"), Kind::WebLink),
        ],
        beside: Beside::Nothing,
    };
    let mut book = opened(&sheet, dir.path());
    let rows = book
        .remove_duplicate_rows(SHEET, range("A1:C5"), HeaderRow::Absent, &[col("A")])
        .unwrap();
    assert_eq!(rows.removed, 2);
    let mut left = sheet.labels();
    left.remove(&(Kind::Note, "bea".to_string()));
    left.remove(&(Kind::WebLink, "home4".to_string()));
    let saved = save(&book, &path);
    assert_beside(&book, &saved, &left, &path);
    book.undo().unwrap();
    let undone = save(&book, &path);
    assert_beside(&book, &undone, &sheet.labels(), &path);
    book.redo().unwrap();
    let redone = save(&book, &path);
    assert_beside(&book, &redone, &left, &path);
}

#[test]
fn a_recovery_copy_and_a_woken_workbook_hold_them_beside_their_cells() {
    let dir = tempfile::tempdir().unwrap();
    let sheet = five_records();
    let expected = sheet.labels();
    let mut book = opened(&sheet, dir.path());
    book.sort(SHEET, range("A1:C5"), col("A"), false).unwrap();
    let copy = dir.path().join("recovery.xlsx");
    let saved = save_to(&book, &copy, SaveTarget::Copy);
    assert_beside(&book, &saved, &expected, &copy);

    let dump = dir.path().join("book.zkh");
    let kept = book.hibernate(&dump).unwrap();
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    let path = dir.path().join("book.xlsx");
    assert_beside(&woken, &save(&woken, &path), &expected, &path);
    woken.undo().unwrap();
    assert_eq!(woken.input(SHEET, at("B1")), "ana");
    assert_beside(&woken, &save(&woken, &path), &expected, &path);
}

// Every command that moves rows answers `expected`, and neither a cell nor a part changes.
fn assert_refused(sheet: &Sheet, edit: impl Fn(&Path), expected: impl Fn(&EngineError) -> bool) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.xlsx");
    sheet.write(&source);
    edit(&source);
    let mut book = open_xlsx(&source).unwrap().workbook;
    book.toggle_auto_filter(SHEET, range("A1:C6")).unwrap();
    let depth = book.undo_depth();
    let area = range("A2:C6");
    let refusals = [
        book.sort(SHEET, area, col("A"), false),
        book.sort_filter(SHEET, col("A"), false),
        book.remove_duplicate_rows(SHEET, area, HeaderRow::Absent, &[col("C")])
            .map(|_| ()),
    ];
    for refusal in refusals {
        let error = refusal.unwrap_err();
        assert!(expected(&error), "{error}");
    }
    assert_eq!(book.undo_depth(), depth);
    for (row, texts) in (0u32..).zip(&sheet.rows) {
        for (column, text) in (0u16..).zip(texts) {
            assert_eq!(&book.input(SHEET, cell(row, column)), text);
        }
    }
    // Nothing would move, so nothing is refused.
    book.sort(SHEET, area, col("A"), true).unwrap();
    book.remove_duplicate_rows(SHEET, area, HeaderRow::Absent, &[col("B")])
        .unwrap();
    assert_eq!(book.undo_depth(), depth);
    let original = std::fs::read(&source).unwrap();
    let saved = save(&book, &dir.path().join("book.xlsx"));
    assert_eq!(part(&saved.bytes, COMMENTS), part(&original, COMMENTS));
    assert_eq!(part(&saved.bytes, DRAWING), part(&original, DRAWING));
}

fn six_cities_on_one_page() -> Sheet {
    let mut sheet = six_cities(Beside::Nothing);
    for row in &mut sheet.rows[1..] {
        row[2] = "page".to_string();
    }
    sheet
}

fn with_foreign_shape(path: &Path) {
    edit_part(path, DRAWING, |vml| {
        vml.replace("</xml>", r#"<v:rect id="other"></v:rect></xml>"#)
    });
}

#[test]
fn a_sort_is_refused_when_the_notes_cannot_be_moved() {
    assert_refused(&six_cities_on_one_page(), with_foreign_shape, |error| {
        matches!(error, EngineError::NotesCannotMove)
    });
}

#[test]
fn a_sort_that_would_split_a_link_is_refused() {
    let over_two_rows = |path: &Path| {
        edit_part(path, SHEET_PART, |xml| {
            let wider = xml.replace(r#"<hyperlink ref="C3""#, r#"<hyperlink ref="C3:C4""#);
            assert_ne!(wider, xml);
            wider
        });
    };
    assert_refused(
        &six_cities_on_one_page(),
        over_two_rows,
        |error| matches!(error, EngineError::LinkWouldSplit(range) if range.to_string() == "C3:C4"),
    );
}

const HEADER_DRAWING: &str = "xl/drawings/vmlDrawing9.vml";
const HEADER_DRAWING_RELS: &str = "xl/drawings/_rels/vmlDrawing9.vml.rels";
const HEADER_IMAGE: &str = "xl/media/image9.png";
const RELATIONSHIPS_PART: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

// A picture in the page header, as Excel writes it: in a VML part of its own.
fn with_header_picture(path: &Path) {
    edit_part(path, SHEET_PART, |xml| {
        let at = xml.find("<legacyDrawing ").unwrap();
        let end = at + xml[at..].find("/>").unwrap() + 2;
        format!(
            r#"{}<legacyDrawingHF r:id="rIdHeader"/>{}"#,
            &xml[..end],
            &xml[end..]
        )
    });
    edit_part(path, SHEET_RELS, |rels| {
        rels.replace(
            "</Relationships>",
            &format!(
                r#"<Relationship Id="rIdHeader" Type="{RELATIONSHIPS}/vmlDrawing" Target="../drawings/vmlDrawing9.vml"/></Relationships>"#
            ),
        )
    });
    edit_part(path, "[Content_Types].xml", |types| {
        types.replacen(
            "<Override ",
            r#"<Default Extension="png" ContentType="image/png"/><Override "#,
            1,
        )
    });
    let mut parts = entries(&std::fs::read(path).unwrap());
    let drawing = concat!(
        r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" "#,
        r#"xmlns:o="urn:schemas-microsoft-com:office:office" "#,
        r#"xmlns:x="urn:schemas-microsoft-com:office:excel">"#,
        r#"<v:shape id="CH" o:spid="_x0000_s9025" style='width:96pt;height:48pt'>"#,
        r#"<v:imagedata o:relid="rId1" o:title="logo"/></v:shape></xml>"#
    );
    let image = format!(
        r#"<Relationships xmlns="{RELATIONSHIPS_PART}"><Relationship Id="rId1" Type="{RELATIONSHIPS}/image" Target="../media/image9.png"/></Relationships>"#
    );
    for (name, content) in [
        (HEADER_DRAWING, drawing.as_bytes()),
        (HEADER_DRAWING_RELS, image.as_bytes()),
        (HEADER_IMAGE, b"\x89PNG\r\n\x1a\n".as_slice()),
    ] {
        parts.push((name.to_string(), content.to_vec()));
    }
    std::fs::write(path, zipped(&parts)).unwrap();
}

// A button as Excel writes it, in the drawing of the notes.
const BUTTON: &str = concat!(
    r##"<v:shape id="_x0000_s1990" type="#_x0000_t201" "##,
    r##"style='position:absolute;margin-left:300pt;width:60pt' o:button="t">"##,
    r#"<v:textbox><div style='text-align:center'>Run</div></v:textbox>"#,
    r#"<x:ClientData ObjectType="Button"><x:Anchor>5, 1, 1, 2, 6, 3, 3, 4</x:Anchor>"#,
    r#"<x:PrintObject>False</x:PrintObject><x:FmlaMacro>[0]!Run</x:FmlaMacro>"#,
    r#"<x:TextHAlign>Center</x:TextHAlign></x:ClientData></v:shape>"#
);

fn with_button(path: &Path) {
    edit_part(path, DRAWING, |vml| {
        vml.replacen("<v:shape ", &format!("{BUTTON}<v:shape "), 1)
    });
}

fn opened_with(sheet: &Sheet, dir: &Path, edit: impl Fn(&Path)) -> (Workbook, Vec<u8>) {
    let source = dir.join("source.xlsx");
    sheet.write(&source);
    edit(&source);
    let book = open_xlsx(&source).unwrap().workbook;
    (book, std::fs::read(&source).unwrap())
}

fn assert_sorted_and_back(edit: impl Fn(&Path), assert_kept: impl Fn(&[u8], &[u8])) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let sheet = five_records();
    let expected = sheet.labels();
    let (mut book, original) = opened_with(&sheet, dir.path(), edit);
    let check = |book: &Workbook| {
        let saved = save(book, &path);
        assert_beside(book, &saved, &expected, &path);
        assert_kept(&saved.bytes, &original);
        saved
    };
    book.sort(SHEET, range("A1:C5"), col("A"), false).unwrap();
    assert_eq!(book.input(SHEET, at("B5")), "ana");
    let sorted = check(&book);
    book.undo().unwrap();
    let undone = check(&book);
    for name in [COMMENTS, THREADED, DRAWING, SHEET_RELS] {
        assert_eq!(part(&undone.bytes, name), part(&original, name), "{name}");
    }
    book.redo().unwrap();
    let redone = check(&book);
    assert_eq!(part(&redone.bytes, DRAWING), part(&sorted.bytes, DRAWING));

    let mut reopened = open_xlsx(&path).unwrap().workbook;
    reopened
        .sort(SHEET, range("A1:C5"), col("A"), true)
        .unwrap();
    check(&reopened);
}

#[test]
fn a_sort_takes_notes_beside_a_picture_in_the_page_header() {
    assert_sorted_and_back(with_header_picture, |saved, original| {
        let parts = entries(saved);
        for name in [HEADER_DRAWING, HEADER_DRAWING_RELS, HEADER_IMAGE] {
            let of = |parts: &[(String, Vec<u8>)]| {
                parts
                    .iter()
                    .find(|(held, _)| held == name)
                    .unwrap()
                    .1
                    .clone()
            };
            assert_eq!(of(&parts), of(&entries(original)), "{name}");
        }
        assert!(part(saved, SHEET_PART).contains("<legacyDrawingHF "));
    });
}

#[test]
fn a_sort_takes_notes_and_leaves_the_button_in_their_drawing() {
    assert_sorted_and_back(with_button, |saved, _| {
        assert_eq!(part(saved, DRAWING).matches(BUTTON).count(), 1);
    });
}

#[test]
fn a_sort_is_refused_when_nothing_tells_the_drawing_of_the_notes() {
    let unnamed_header = |path: &Path| {
        with_header_picture(path);
        edit_part(path, SHEET_PART, |xml| {
            xml.replace(r#"<legacyDrawingHF r:id="rIdHeader"/>"#, "")
        });
    };
    assert_refused(&six_cities_on_one_page(), unnamed_header, |error| {
        matches!(error, EngineError::NotesCannotMove)
    });
}

#[test]
fn a_sort_is_refused_beside_a_control_of_an_unknown_kind() {
    let unknown = |path: &Path| {
        with_button(path);
        edit_part(path, DRAWING, |vml| {
            vml.replace(r#"ObjectType="Button""#, r#"ObjectType="Gadget""#)
        });
    };
    assert_refused(&six_cities_on_one_page(), unknown, |error| {
        matches!(error, EngineError::NotesCannotMove)
    });
}

// Zenkai cannot shift the header or the button's box, so the relationships go and the save
// says what went with them.
fn assert_an_inserted_row_drops_the_notes(edit: impl Fn(&Path)) {
    let dir = tempfile::tempdir().unwrap();
    let mut sheet = five_records();
    sheet
        .carried
        .retain(|(_, kind)| matches!(kind, Kind::Note | Kind::Thread));
    let (mut book, _) = opened_with(&sheet, dir.path(), edit);
    book.insert_rows(SHEET, at("A2").row, 1).unwrap();
    let saved = save(&book, &dir.path().join("book.xlsx"));
    assert!(
        saved.dropped.contains(&Unsupported::Comments),
        "{:?}",
        saved.dropped
    );
    let parts = entries(&saved.bytes);
    assert!(!parts.iter().any(|(name, _)| name == SHEET_RELS));
    assert!(!part(&saved.bytes, SHEET_PART).contains("<legacyDrawing"));
}

#[test]
fn an_inserted_row_still_drops_notes_beside_a_header_picture() {
    assert_an_inserted_row_drops_the_notes(with_header_picture);
}

#[test]
fn an_inserted_row_still_drops_notes_beside_a_button() {
    assert_an_inserted_row_drops_the_notes(with_button);
}

// Steps of other kinds around the sort find the notes where that step left them.
#[test]
fn inserted_rows_and_sorts_undo_in_turn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut sheet = five_records();
    sheet
        .carried
        .retain(|(_, kind)| matches!(kind, Kind::Note | Kind::Thread));
    let expected = sheet.labels();
    let mut book = opened(&sheet, dir.path());
    let check = |book: &Workbook| assert_beside(book, &save(book, &path), &expected, &path);
    book.sort(SHEET, range("A1:C5"), col("A"), false).unwrap();
    book.insert_rows(SHEET, at("A2").row, 2).unwrap();
    book.sort(SHEET, range("A4:C7"), col("A"), true).unwrap();
    book.set_input(SHEET, at("F1"), "typed").unwrap();
    check(&book);
    for _ in 0..4 {
        book.undo().unwrap();
        check(&book);
    }
    for _ in 0..4 {
        book.redo().unwrap();
        check(&book);
    }
    for _ in 0..2 {
        book.undo().unwrap();
    }
    book.set_input(SHEET, at("F1"), "another").unwrap();
    book.undo().unwrap();
    book.undo().unwrap();
    check(&book);
    book.undo().unwrap();
    check(&book);
}

// More rows than a save writes again for a small edit, so it copies the rest of the sheet's part
// from the file. The last column holds the same in every row.
fn thousand_records(carried: Vec<(CellPos, Kind)>) -> Sheet {
    let rows = (1..=1000).map(|row| {
        vec![
            (2000 - row).to_string(),
            format!("name{row}"),
            format!("page{row}"),
            "same".to_string(),
        ]
    });
    Sheet {
        rows: rows.collect(),
        carried,
        beside: Beside::Nothing,
    }
}

const FOREIGN: &str = r#"<other:mark xmlns:other="urn:example:other"/>"#;

// Zenkai does not hold an element with one of another namespace in it.
fn with_foreign_links(path: &Path) {
    edit_part(path, SHEET_PART, |xml| {
        assert!(xml.contains("</hyperlinks>"));
        xml.replace("</hyperlinks>", &format!("{FOREIGN}</hyperlinks>"))
    });
}

fn with_foreign_drawing(path: &Path) {
    edit_part(path, SHEET_PART, |xml| {
        let start = xml.find("<legacyDrawing ").unwrap();
        let end = start + xml[start..].find("/>").unwrap();
        format!(
            "{}>{FOREIGN}</legacyDrawing>{}",
            &xml[..end],
            &xml[end + 2..]
        )
    });
}

fn sort_a_few(book: &mut Workbook) -> Result<(), EngineError> {
    book.sort(SHEET, range("A3:D10"), col("A"), false)
}

// The file has notes or links on some cells and the workbook does not hold them. A save after a
// small edit copies them where they are, so no row may move under them.
fn assert_refused_beside_unread(
    carried: Vec<(CellPos, Kind)>,
    edit: impl Fn(&Path),
    expected: impl Fn(&EngineError) -> bool,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    let sheet = thousand_records(carried);
    let (mut book, _) = opened_with(&sheet, dir.path(), edit);
    let depth = book.undo_depth();
    let refusals = [
        sort_a_few(&mut book),
        // Nothing tells which cells they are on, so the whole sheet is refused.
        book.sort(SHEET, range("A500:D505"), col("A"), false),
        book.remove_duplicate_rows(SHEET, range("A3:D10"), HeaderRow::Absent, &[col("D")])
            .map(|_| ()),
    ];
    for refusal in refusals {
        let error = refusal.unwrap_err();
        assert!(expected(&error), "{error}");
    }
    assert_eq!(book.undo_depth(), depth);
    book.sort(SHEET, range("A3:D10"), col("A"), true).unwrap();
    assert_eq!(book.undo_depth(), depth);
    book.set_input(SHEET, at("A5"), "7").unwrap();
    let saved = save(&book, &path);
    assert!(part(&saved.bytes, SHEET_PART).contains(FOREIGN));
    assert_beside(&book, &saved, &sheet.labels(), &path);
}

#[test]
fn a_sort_is_refused_beside_notes_that_went_with_unread_links() {
    let carried = vec![(at("B4"), Kind::Note), (at("C6"), Kind::WebLink)];
    assert_refused_beside_unread(carried, with_foreign_links, |error| {
        matches!(error, EngineError::NotesCannotMove)
    });
}

#[test]
fn a_sort_is_refused_beside_notes_whose_drawing_is_not_read() {
    let carried = vec![(at("B4"), Kind::Note), (at("B7"), Kind::Thread)];
    assert_refused_beside_unread(carried, with_foreign_drawing, |error| {
        matches!(error, EngineError::NotesCannotMove)
    });
}

#[test]
fn a_sort_is_refused_beside_unread_links() {
    for kind in [Kind::WebLink, Kind::PlaceLink] {
        let carried = vec![(at("C4"), kind), (at("C6"), kind)];
        assert_refused_beside_unread(carried, with_foreign_links, |error| {
            matches!(error, EngineError::LinksCannotMove)
        });
    }
}

fn assert_left_out(saved: &Saved, kinds: &[Unsupported]) {
    for kind in kinds {
        assert!(saved.dropped.contains(kind), "{:?}", saved.dropped);
    }
    let sheet = part(&saved.bytes, SHEET_PART);
    assert!(!sheet.contains("<hyperlink"), "{sheet}");
    assert!(!sheet.contains("<legacyDrawing"), "{sheet}");
}

// The save after an inserted row writes every row, leaves out what the workbook does not hold
// and says so. Until then an undo makes the sheet equal to the file, which a save copies whole.
#[test]
fn unread_notes_and_links_do_not_stop_a_sort_once_a_save_leaves_them_out() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    let carried = vec![(at("B4"), Kind::Note), (at("C6"), Kind::WebLink)];
    let sheet = thousand_records(carried);
    let (mut book, _) = opened_with(&sheet, dir.path(), with_foreign_links);
    assert!(sort_a_few(&mut book).is_err());
    book.insert_rows(SHEET, at("A500").row, 1).unwrap();
    assert!(sort_a_few(&mut book).is_err());
    book.undo().unwrap();
    assert!(sort_a_few(&mut book).is_err());
    book.redo().unwrap();
    assert!(sort_a_few(&mut book).is_err());
    let saved = save(&book, &path);
    assert_left_out(&saved, &[Unsupported::Comments, Unsupported::Hyperlinks]);

    sort_a_few(&mut book).unwrap();
    book.undo().unwrap();
    book.undo().unwrap();
    sort_a_few(&mut book).unwrap();
    book.set_input(SHEET, at("A5"), "7").unwrap();
    let again = save(&book, &path);
    assert!(again.dropped.is_empty(), "{:?}", again.dropped);
    assert_left_out(&again, &[]);
}

type SourceEdit = fn(&Path);

// Undone, the edit changed nothing, so the save copies the sheet with all the workbook does not
// hold of it, and a sort would still part that from its cells.
fn assert_undone_whole(edit: impl Fn(&mut Workbook)) {
    let notes = vec![(at("B4"), Kind::Note), (at("B7"), Kind::Thread)];
    let both = vec![(at("B4"), Kind::Note), (at("C6"), Kind::WebLink)];
    let places = vec![(at("C6"), Kind::PlaceLink)];
    let sources: [(_, SourceEdit); 4] = [
        (both.clone(), with_foreign_links),
        (both, with_foreign_shape),
        (notes, with_foreign_drawing),
        (places, with_foreign_links),
    ];
    for (carried, unread) in sources {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.xlsx");
        let (mut book, original) = opened_with(&thousand_records(carried), dir.path(), unread);
        let of_sheet = |bytes: &[u8]| {
            let mut parts = entries(bytes);
            parts.retain(|(name, _)| {
                [SHEET_PART, SHEET_RELS, COMMENTS, DRAWING, THREADED].contains(&name.as_str())
            });
            parts.sort();
            parts
        };
        let check = |book: &Workbook| {
            let saved = save(book, &path);
            assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
            assert!(of_sheet(&saved.bytes) == of_sheet(&original));
        };
        edit(&mut book);
        book.undo().unwrap();
        check(&book);
        assert!(sort_a_few(&mut book).is_err());
        book.redo().unwrap();
        book.undo().unwrap();
        assert!(sort_a_few(&mut book).is_err());
        check(&book);
    }
}

#[test]
fn an_undone_inserted_row_leaves_what_is_not_read_as_it_was() {
    assert_undone_whole(|book| book.insert_rows(SHEET, at("A2").row, 1).unwrap());
}

#[test]
fn an_undone_deleted_row_leaves_what_is_not_read_as_it_was() {
    assert_undone_whole(|book| book.delete_rows(SHEET, at("A2").row, 1).unwrap());
}

#[test]
fn an_undone_inserted_column_leaves_what_is_not_read_as_it_was() {
    assert_undone_whole(|book| book.insert_columns(SHEET, col("B"), 1).unwrap());
}

#[test]
fn an_undone_deleted_column_leaves_what_is_not_read_as_it_was() {
    assert_undone_whole(|book| book.delete_columns(SHEET, col("A"), 1).unwrap());
}

// Below the last row nothing moves, so a save copies the sheet with what is not read of it.
#[test]
fn a_row_inserted_below_the_cells_still_leaves_a_sort_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    let sheet = thousand_records(vec![(at("B4"), Kind::Note), (at("C6"), Kind::WebLink)]);
    let (mut book, _) = opened_with(&sheet, dir.path(), with_foreign_links);
    book.insert_rows(SHEET, at("A2000").row, 1).unwrap();
    for _ in 0..2 {
        assert!(sort_a_few(&mut book).is_err());
        assert_beside(&book, &save(&book, &path), &sheet.labels(), &path);
    }
}

// The oldest steps go once the history is full, and what followed their rows goes with them.
#[test]
fn a_sort_the_history_dropped_leaves_them_beside_their_cells() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    let sheet = five_records();
    let mut book = opened(&sheet, dir.path());
    let sort = |book: &mut Workbook, descending: bool| {
        book.sort(SHEET, range("A1:C5"), col("A"), descending)
            .unwrap();
    };
    let check = |book: &Workbook, first: &str| {
        assert_eq!(book.input(SHEET, at("B1")), first);
        assert_beside(book, &save(book, &path), &sheet.labels(), &path);
    };
    // Only the newest step stays.
    book.limit_undo_history(1);
    sort(&mut book, false);
    sort(&mut book, true);
    check(&book, "ana");
    assert!(book.dropped_undo_steps() > 0);
    book.undo().unwrap();
    check(&book, "eva");
    assert!(!book.can_undo());
    book.undo().unwrap();
    check(&book, "eva");
    book.redo().unwrap();
    check(&book, "ana");
    book.set_input(SHEET, at("F1"), "typed").unwrap();
    book.undo().unwrap();
    assert!(!book.can_undo());
    book.undo().unwrap();
    check(&book, "ana");
}

#[test]
fn unread_links_a_save_left_out_do_not_stop_a_sort() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    let mut sheet = five_records();
    sheet.carried = vec![(at("C2"), Kind::PlaceLink)];
    let (mut book, _) = opened_with(&sheet, dir.path(), with_foreign_links);
    let sorted = |book: &mut Workbook| book.sort(SHEET, range("A1:C5"), col("A"), false);
    assert!(sorted(&mut book).is_err());
    book.set_input(SHEET, at("F1"), "typed").unwrap();
    assert!(sorted(&mut book).is_err());
    assert_left_out(&save(&book, &path), &[Unsupported::Hyperlinks]);
    sorted(&mut book).unwrap();
    assert_eq!(book.input(SHEET, at("C4")), "home2");
}

#[test]
fn what_an_inserted_row_dropped_moves_again_once_that_is_undone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    let sheet = thousand_records(vec![(at("B4"), Kind::Note), (at("C6"), Kind::WebLink)]);
    let (mut book, _) = opened_with(&sheet, dir.path(), |_| ());
    book.insert_rows(SHEET, at("A500").row, 1).unwrap();
    sort_a_few(&mut book).unwrap();
    book.undo().unwrap();
    book.undo().unwrap();
    sort_a_few(&mut book).unwrap();
    assert_beside(&book, &save(&book, &path), &sheet.labels(), &path);
}

#[test]
fn a_sort_of_a_few_rows_of_many_takes_them_along() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    let sheet = thousand_records(vec![
        (at("B4"), Kind::Note),
        (at("B7"), Kind::Thread),
        (at("B900"), Kind::Note),
        (at("C6"), Kind::WebLink),
        (at("C8"), Kind::PlaceLink),
        (at("C800"), Kind::WebLink),
    ]);
    let (mut book, _) = opened_with(&sheet, dir.path(), |_| ());
    let check = |book: &Workbook| {
        let saved = save(book, &path);
        assert_beside(book, &saved, &sheet.labels(), &path);
        let places: HashSet<String> = carried_in(&saved.bytes)
            .into_iter()
            .map(|(_, pos, _)| pos.to_string())
            .collect();
        assert!(places.contains("B900") && places.contains("C800"));
        places
    };
    sort_a_few(&mut book).unwrap();
    assert_eq!(book.input(SHEET, at("B3")), "name10");
    let sorted = check(&book);
    for place in ["B9", "B6", "C7", "C5"] {
        assert!(sorted.contains(place), "{sorted:?}");
    }
    // Only some rows change now, and the rest is copied from the sorted file.
    book.set_input(SHEET, at("F400"), "typed").unwrap();
    assert_eq!(check(&book), sorted);
    for _ in 0..2 {
        book.undo().unwrap();
        check(&book);
    }
    book.redo().unwrap();
    assert_eq!(check(&book), sorted);
}

// `change` is one step of the sheets, after a sort and before its undo.
fn assert_undone_around(change: impl Fn(&mut Workbook)) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    let sheet = five_records();
    let mut book = opened(&sheet, dir.path());
    book.add_sheet().unwrap();
    let check = |book: &Workbook, first: &str| {
        assert_eq!(book.input(SHEET, at("B1")), first);
        assert_beside(book, &save(book, &path), &sheet.labels(), &path);
    };
    book.sort(SHEET, range("A1:C5"), col("A"), false).unwrap();
    change(&mut book);
    book.undo().unwrap();
    check(&book, "eva");
    book.redo().unwrap();
    book.undo().unwrap();
    book.undo().unwrap();
    check(&book, "ana");
    book.redo().unwrap();
    check(&book, "eva");
}

#[test]
fn a_sort_is_undone_after_a_renamed_sheet() {
    assert_undone_around(|book| book.rename_sheet(SHEET, "Renamed").unwrap());
}

#[test]
fn a_sort_is_undone_after_a_deleted_sheet() {
    assert_undone_around(|book| book.delete_sheet(SHEET).unwrap());
}

#[test]
fn a_sort_is_undone_after_a_duplicated_sheet() {
    assert_undone_around(|book| {
        book.duplicate_sheet(SHEET).unwrap();
        // The copy holds no notes and no links.
        book.sort(SheetId(1), range("A1:C5"), col("A"), true)
            .unwrap();
        book.undo().unwrap();
    });
}

#[test]
fn a_renamed_sheet_is_saved_with_what_a_sort_moved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.xlsx");
    let sheet = five_records();
    let mut book = opened(&sheet, dir.path());
    book.sort(SHEET, range("A1:C5"), col("A"), false).unwrap();
    book.rename_sheet(SHEET, "Renamed").unwrap();
    let check = |book: &Workbook, name: &str| {
        let saved = save(book, &path);
        assert_beside(book, &saved, &sheet.labels(), &path);
        let location = format!(r#"location="{name}!A1""#);
        assert!(part(&saved.bytes, SHEET_PART).contains(&location));
    };
    check(&book, "Renamed");
    book.undo().unwrap();
    check(&book, "Sheet1");
    book.undo().unwrap();
    check(&book, "Sheet1");
}

// The undo of a sort gives back the elements of the sheet as they were, its ignored errors among
// them, which have an undo of their own.
#[test]
fn the_undo_of_a_sort_keeps_the_ignored_errors_of_every_other_step() {
    for (area, moved_to) in [("A1:C5", "F2"), ("A1:F5", "F4")] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.xlsx");
        let sheet = five_records();
        let mut book = opened(&sheet, dir.path());
        book.set_input(SHEET, at("F1"), "'5").unwrap();
        book.set_input(SHEET, at("F2"), "'6").unwrap();
        book.ignore_number_text(SHEET, &[at("F1")], true).unwrap();
        book.sort(SHEET, range(area), col("A"), false).unwrap();
        let after_sort = book.number_text_ignored(SHEET, at("F1"));
        assert_eq!(after_sort, area == "A1:C5");
        assert_eq!(
            book.ignore_number_text(SHEET, &[at(moved_to)], true)
                .unwrap(),
            1
        );
        let check = |book: &Workbook, expected: [bool; 3]| {
            assert_beside(book, &save(book, &path), &sheet.labels(), &path);
            let reopened = open_xlsx(&path).unwrap().workbook;
            for book in [book, &reopened] {
                let ignored = ["F1", "F2", "F4"].map(|a1| book.number_text_ignored(SHEET, at(a1)));
                assert_eq!(ignored, expected, "{area}");
            }
        };
        let both = [after_sort, moved_to == "F2", moved_to == "F4"];
        check(&book, both);
        while book.input(SHEET, at("B1")) != "ana" {
            book.undo().unwrap();
        }
        check(&book, [true, false, false]);
        book.redo().unwrap();
        check(&book, [after_sort, false, false]);
        book.redo().unwrap();
        check(&book, both);
        while book.input(SHEET, at("B1")) != "ana" {
            book.undo().unwrap();
        }
        // An ignore after the undo is newer than the sort.
        book.ignore_number_text(SHEET, &[at("F2")], true).unwrap();
        assert!(!book.can_redo());
        check(&book, [true, true, false]);
    }
}

#[derive(Clone, Debug)]
enum Step {
    // The first and last row and column, and the direction.
    Sort((u32, u32), (u16, u16), bool),
    RemoveDuplicates((u32, u32), (u16, u16)),
    // Shows only the records of these keys.
    Filter(Vec<u32>),
    SortFilter(u16, bool),
    // Only where nothing but notes is on the cells: Zenkai drops links with an inserted row.
    Insert(u32, u32),
    Undo,
    Redo,
    Save,
}

const MOST_ROWS: u32 = 60;

fn step() -> impl Strategy<Value = Step> {
    let rows = (0..MOST_ROWS, 0..MOST_ROWS);
    let columns = (0u16..COLUMNS, 0u16..COLUMNS);
    prop_oneof![
        4 => (rows.clone(), columns.clone(), any::<bool>())
            .prop_map(|(rows, columns, descending)| Step::Sort(rows, columns, descending)),
        1 => (rows, columns).prop_map(|(rows, columns)| Step::RemoveDuplicates(rows, columns)),
        1 => prop::collection::vec(0u32..5, 1..4).prop_map(Step::Filter),
        1 => (0u16..COLUMNS, any::<bool>())
            .prop_map(|(column, descending)| Step::SortFilter(column, descending)),
        1 => (0..MOST_ROWS, 1u32..4).prop_map(|(row, count)| Step::Insert(row, count)),
        2 => Just(Step::Undo),
        1 => Just(Step::Redo),
        1 => Just(Step::Save),
    ]
}

fn kind() -> impl Strategy<Value = Kind> {
    prop_oneof![
        Just(Kind::Note),
        Just(Kind::Thread),
        Just(Kind::WebLink),
        Just(Kind::PlaceLink),
    ]
}

// The text of each cell the source had something on that is still in the first `rows` rows.
fn left_of(book: &Workbook, sheet: &Sheet, rows: u32) -> BTreeSet<(Kind, String)> {
    let texts: BTreeSet<String> = (0..rows)
        .flat_map(|row| (0..COLUMNS).map(move |column| cell(row, column)))
        .map(|pos| book.input(SHEET, pos))
        .collect();
    let mut labels = sheet.labels();
    labels.retain(|(_, text)| texts.contains(text));
    labels
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, ..ProptestConfig::default() })]

    #[test]
    fn records_notes_and_links_stay_together(
        keys in prop_oneof![
            3 => prop::collection::vec(0u32..5, 2..14),
            1 => prop::collection::vec(0u32..5, 17..MOST_ROWS as usize),
        ],
        carried in prop::collection::btree_map((0..MOST_ROWS, 1u16..COLUMNS), kind(), 1..8),
        only_notes in any::<bool>(),
        steps in prop::collection::vec(step(), 1..10),
    ) {
        let rows: Vec<Vec<String>> = keys
            .iter()
            .enumerate()
            .map(|(row, key)| {
                std::iter::once(key.to_string())
                    .chain((1..COLUMNS).map(|column| format!("t{column}x{row:02}")))
                    .collect()
            })
            .collect();
        let count = u32::try_from(rows.len()).unwrap();
        let carried: BTreeMap<(u32, u16), Kind> = carried
            .into_iter()
            .map(|((row, column), kind)| {
                let kind = match kind {
                    Kind::WebLink if only_notes => Kind::Note,
                    Kind::PlaceLink if only_notes => Kind::Thread,
                    kind => kind,
                };
                ((row % count, column), kind)
            })
            .collect();
        let carried = carried
            .into_iter()
            .map(|((row, column), kind)| (cell(row, column), kind))
            .collect();
        let sheet = Sheet { rows, carried, beside: Beside::Nothing };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = opened(&sheet, dir.path());
        let area = |rows: (u32, u32), columns: (u16, u16)| {
            Range::new(
                cell(rows.0 % count, columns.0),
                cell(rows.1 % count, columns.1),
            )
        };
        let mut most_rows = count;
        for step in steps {
            match step {
                Step::Sort(rows, columns, descending) => {
                    let area = area(rows, columns);
                    book.sort(SHEET, area, area.start.col, descending).unwrap();
                }
                Step::RemoveDuplicates(rows, columns) => {
                    let area = area(rows, columns);
                    book.remove_duplicate_rows(SHEET, area, HeaderRow::Absent, &[area.start.col])
                        .unwrap();
                }
                Step::Filter(keys) => {
                    if book.auto_filter(SHEET).is_none() {
                        book.toggle_auto_filter(SHEET, area((0, count - 1), (0, COLUMNS - 1)))
                            .unwrap();
                    }
                    let shown = ShownValues {
                        values: keys.iter().map(u32::to_string).collect(),
                        blanks: false,
                    };
                    book.set_column_filter(SHEET, col("A"), Some(shown)).unwrap();
                }
                Step::SortFilter(column, descending) => {
                    if book.auto_filter(SHEET).is_some() {
                        book.sort_filter(SHEET, cell(0, column).col, descending)
                            .unwrap();
                    }
                }
                Step::Insert(row, inserted) => {
                    if only_notes {
                        book.insert_rows(SHEET, cell(row % count, 0).row, inserted)
                            .unwrap();
                        most_rows += inserted;
                    }
                }
                Step::Undo => book.undo().unwrap(),
                Step::Redo => book.redo().unwrap(),
                Step::Save => {
                    let expected = left_of(&book, &sheet, most_rows);
                    assert_beside(&book, &save(&book, &path), &expected, &path);
                }
            }
        }
        while book.can_undo() {
            book.undo().unwrap();
        }
        assert_beside(&book, &save(&book, &path), &sheet.labels(), &path);
    }
}

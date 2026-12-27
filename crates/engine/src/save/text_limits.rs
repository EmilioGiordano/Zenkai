// Spec: a save keeps the spaces of every text, and adds none that no cell holds to a file. The
// ones a file has leave it when it is written whole or when a sheet was deleted.
use std::io::Read;
use std::path::Path;

use zenkai_types::{CellPos, SheetId};

use super::tests::edit_part;
use super::{SaveSnapshot, SaveTarget, save_xlsx};
use crate::file::{Unsupported, open_xlsx};
use crate::unused_texts::TextLimits;
use crate::workbook::{Engine, Workbook};

fn strings_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name("xl/sharedStrings.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn snapshot_within(book: &Workbook, path: &Path, target: SaveTarget, limit: u64) -> SaveSnapshot {
    let limits = TextLimits {
        part: limit,
        ..TextLimits::OF_AN_OPEN
    };
    book.save_snapshot_within(path, target, limits).unwrap()
}

fn save_within(book: &Workbook, path: &Path, limit: u64) -> String {
    save_xlsx(snapshot_within(book, path, SaveTarget::Document, limit)).unwrap();
    strings_part(path)
}

const MARKED: &str = "<si><t xml:space=\"preserve\">";

#[test]
fn a_save_marks_the_spaces_at_the_ends_of_texts_past_any_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    // A workbook never saved, so its save writes every part.
    let typed = || {
        let mut book = Workbook::new_empty().unwrap();
        type_in(&mut book, "A1", "  first  ");
        book
    };

    // A full write.
    let marked = save_within(&typed(), &path, u64::MAX);
    assert!(marked.contains(MARKED), "{marked}");
    let limit = marked.len() as u64 - 1;
    assert_eq!(save_within(&typed(), &path, limit), marked);

    // A patch marks the older text of a file without marks, and the one it appends.
    edit_part(&path, "xl/sharedStrings.xml", |part| {
        part.replace(MARKED, "<si><t>")
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    type_in(&mut book, "B1", "  second  ");
    let patched = save_within(&book, &path, u64::MAX);
    for text in ["first", "second"] {
        let item = format!("{MARKED}  {text}  </t></si>");
        assert!(patched.contains(&item), "{patched}");
    }
    assert!(!patched.contains("uniqueCount"), "not a patch: {patched}");
}

fn type_in(book: &mut Workbook, cell: &str, text: &str) {
    let cell = CellPos::parse_a1(cell).unwrap();
    book.set_input(SheetId(0), cell, text).unwrap();
}

fn assert_reads(path: &Path, expected: [&str; 3]) {
    let book = open_xlsx(path).unwrap().workbook;
    let read =
        ["A1", "A2", "A3"].map(|cell| book.input(SheetId(0), CellPos::parse_a1(cell).unwrap()));
    assert_eq!(read, expected);
}

// The history keeps the text replaced in A2, between two others the cells hold.
fn type_and_replace(book: &mut Workbook) {
    type_in(book, "A2", "replaced");
    type_in(book, "A3", "a < b");
    type_in(book, "A2", "last");
}

const REPLACED: &str = "<si><t>replaced</t></si>";
const EMPTY: &str = "<si><t></t></si>";

// After a save without the replaced text, which an undo brings back.
fn assert_undone_and_saved_again(book: &mut Workbook, path: &Path) {
    book.undo().unwrap();
    let undone = save_within(book, path, u64::MAX);
    assert!(undone.contains(REPLACED), "{undone}");
    assert_reads(path, ["first", "replaced", "a < b"]);
    book.redo().unwrap();
    type_in(book, "A1", "other");
    save_within(book, path, u64::MAX);
    assert_reads(path, ["other", "last", "a < b"]);
}

#[test]
fn a_full_save_leaves_out_the_texts_no_cell_holds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    type_in(&mut book, "A1", "first");
    type_and_replace(&mut book);
    let written = save_within(&book, &path, u64::MAX);
    assert!(!written.contains(REPLACED), "{written}");
    assert_eq!(written.matches(EMPTY).count(), 1, "{written}");
    assert_reads(&path, ["first", "last", "a < b"]);
    assert_undone_and_saved_again(&mut book, &path);
}

#[test]
fn a_patched_save_leaves_out_the_new_texts_no_cell_holds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let opened = || {
        let mut book = Workbook::new_empty().unwrap();
        type_in(&mut book, "A1", "first");
        save_within(&book, &path, u64::MAX);
        let mut book = open_xlsx(&path).unwrap().workbook;
        type_and_replace(&mut book);
        book
    };
    let mut book = opened();
    let written = save_within(&book, &path, u64::MAX);
    assert!(!written.contains("uniqueCount"), "not a patch: {written}");
    let added = format!("{EMPTY}<si><t>a &lt; b</t></si><si><t>last</t></si></sst>");
    assert!(written.ends_with(&added), "{written}");
    assert_reads(&path, ["first", "last", "a < b"]);
    assert_undone_and_saved_again(&mut book, &path);
}

const PICTURE: &str = "xl/media/image1.png";

// Only a save that copies the parts it does not change keeps the picture.
fn add_picture(path: &Path) {
    add_part(path, PICTURE, b"picture");
}

fn add_part(path: &Path, name: &str, content: &[u8]) {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path);
    let mut writer = zip::ZipWriter::new_append(file.unwrap()).unwrap();
    writer
        .start_file(name, zip::write::FileOptions::default())
        .unwrap();
    std::io::Write::write_all(&mut writer, content).unwrap();
    writer.finish().unwrap();
}

fn has_picture(path: &Path) -> bool {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    archive.by_name(PICTURE).is_ok()
}

fn opened_with_picture(path: &Path, texts: [&str; 3]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (cell, text) in ["A1", "A2", "A3"].into_iter().zip(texts) {
        type_in(&mut book, cell, text);
    }
    save_within(&book, path, u64::MAX);
    add_picture(path);
    open_xlsx(path).unwrap().workbook
}

#[test]
fn the_texts_of_a_deleted_sheet_leave_a_copied_file_and_one_typed_again_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened_with_picture(&path, ["first", "second", "third"]);
    let gone = book.add_sheet().unwrap();
    for (cell, text) in [("A1", "SECRETSHEET"), ("A2", "first")] {
        book.set_input(gone, CellPos::parse_a1(cell).unwrap(), text)
            .unwrap();
    }
    let held = save_within(&book, &path, u64::MAX);
    assert!(held.contains("SECRETSHEET"), "{held}");

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.delete_sheet(gone).unwrap();
    let written = save_within(&book, &path, u64::MAX);
    assert!(!written.contains("SECRET"), "{written}");
    assert!(has_picture(&path));
    assert_reads(&path, ["first", "second", "third"]);

    for text in ["SECRETSHEET", "  new", "SECRETSHEET"] {
        type_in(&mut book, "A2", text);
        save_within(&book, &path, u64::MAX);
        assert!(has_picture(&path), "{text}");
        assert_reads(&path, ["first", text, "third"]);
    }
}

#[test]
fn a_text_of_a_deleted_sheet_that_was_never_saved_is_in_no_later_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let texts = ["first", "second", "third"];
    for in_cells in [false, true] {
        let mut book = opened_with_picture(&path, texts);
        if in_cells {
            keep_texts_in_the_cells(&path, texts);
            book = open_xlsx(&path).unwrap().workbook;
        }
        let gone = book.add_sheet().unwrap();
        book.set_input(gone, CellPos::default(), "SECRETSHEET")
            .unwrap();
        book.delete_sheet(gone).unwrap();
        // The first save after it writes no cell when the file already is what the workbook is.
        save_xlsx(snapshot_within(
            &book,
            &path,
            SaveTarget::Document,
            u64::MAX,
        ))
        .unwrap();
        type_in(&mut book, "A2", "last");
        let written = save_within(&book, &path, u64::MAX);
        assert!(!written.contains("SECRET"), "{written}");
        assert!(has_picture(&path));
        assert_reads(&path, ["first", "last", "third"]);
    }
}

#[test]
fn a_file_that_got_a_strings_part_is_still_copied_once_reopened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let texts = ["first", "second", "third"];
    let mut book = opened_with_picture(&path, texts);
    let other = book.add_sheet().unwrap();
    save_xlsx(snapshot_within(
        &book,
        &path,
        SaveTarget::Document,
        u64::MAX,
    ))
    .unwrap();
    keep_texts_in_the_cells(&path, texts);

    // The first sheet is copied, with its texts in the cells.
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(other, CellPos::default(), "new").unwrap();
    save_within(&book, &path, u64::MAX);
    assert_reads(&path, texts);

    let mut book = open_xlsx(&path).unwrap().workbook;
    type_in(&mut book, "A1", "edited");
    let snapshot = snapshot_within(&book, &path, SaveTarget::Document, u64::MAX);
    assert!(!snapshot.dropped().contains(&Unsupported::Images));
    save_xlsx(snapshot).unwrap();
    assert!(has_picture(&path));
    assert_reads(&path, ["edited", "second", "third"]);
}

// The other cells of an array formula hold their text in the cell. An open adds it to the list.
#[test]
fn a_file_with_a_text_only_an_array_shows_is_still_copied_after_a_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened_with_picture(&path, ["first", "second", "third"]);
    let gone = book.add_sheet().unwrap();
    book.set_input(gone, CellPos::default(), "shown").unwrap();
    save_within(&book, &path, u64::MAX);
    edit_part(&path, "xl/worksheets/sheet1.xml", |part| {
        let cells = r#"<row r="4"><c r="A4" t="str"><f t="array" ref="A4:B4">{"top","shown"}</f><v>top</v></c><c r="B4" t="str"><v>shown</v></c></row></sheetData>"#;
        part.replace("</sheetData>", cells)
    });

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.delete_sheet(gone).unwrap();
    save_within(&book, &path, u64::MAX);
    assert!(has_picture(&path));

    let mut book = open_xlsx(&path).unwrap().workbook;
    type_in(&mut book, "A1", "edited");
    save_within(&book, &path, u64::MAX);
    assert!(has_picture(&path));
    assert_reads(&path, ["edited", "second", "third"]);
}

// The model has no macro sheets, so it cannot tell which texts are theirs.
#[test]
fn the_texts_of_the_file_stay_when_it_has_a_macro_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened_with_picture(&path, ["first", "of the macro", "third"]);
    let gone = book.add_sheet().unwrap();
    save_within(&book, &path, u64::MAX);
    edit_part(&path, "xl/workbook.xml", |part| {
        let sheet = r#"<sheet name="Macro1" sheetId="77" r:id="rIdMacro"/></sheets>"#;
        part.replace("</sheets>", sheet)
    });
    edit_part(&path, "xl/_rels/workbook.xml.rels", |part| {
        let link = r#"<Relationship Id="rIdMacro" Type="http://schemas.microsoft.com/office/2006/relationships/xlMacrosheet" Target="macrosheets/sheet1.xml"/></Relationships>"#;
        part.replace("</Relationships>", link)
    });
    let macro_sheet = r#"<xm:macrosheet xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main" xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="s"><v>1</v></c></row></sheetData></xm:macrosheet>"#;
    add_part(&path, "xl/macrosheets/sheet1.xml", macro_sheet.as_bytes());

    let mut book = open_xlsx(&path).unwrap().workbook;
    type_in(&mut book, "A2", "");
    let held = save_within(&book, &path, u64::MAX);
    assert!(held.contains("of the macro"), "{held}");

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.delete_sheet(gone).unwrap();
    assert_eq!(save_within(&book, &path, u64::MAX), held);
    assert!(has_picture(&path));
}

// The long text is one the file holds, between two others, and no cell does any more.
fn with_long_text_replaced(path: &Path) -> (Workbook, String) {
    let long = "long ".repeat(200);
    let mut book = opened_with_picture(path, ["first", &long, "third"]);
    type_in(&mut book, "A2", "short");
    (book, long)
}

const BELOW_THE_LONG_TEXT: u64 = 800;

#[test]
fn a_save_that_cannot_copy_the_texts_of_the_file_tells_what_it_loses_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let (mut book, long) = with_long_text_replaced(&path);
    let copied = snapshot_within(&book, &path, SaveTarget::Document, u64::MAX);
    assert!(!copied.dropped().contains(&Unsupported::Images));

    let snapshot = snapshot_within(&book, &path, SaveTarget::Document, BELOW_THE_LONG_TEXT);
    assert!(snapshot.dropped().contains(&Unsupported::Images));
    save_xlsx(snapshot).unwrap();
    assert!(!has_picture(&path));
    let written = strings_part(&path);
    assert!(written.len() as u64 <= BELOW_THE_LONG_TEXT, "{written}");
    assert_reads(&path, ["first", "short", "third"]);

    book.undo().unwrap();
    save_within(&book, &path, u64::MAX);
    assert_reads(&path, ["first", &long, "third"]);
}

#[test]
fn the_text_a_formula_keeps_from_its_file_is_not_left_out() {
    const SHEET: &str = "xl/worksheets/sheet1.xml";
    const TEXT: &str = r#"<c r="A1" t="s"><v>0</v></c>"#;
    const FORMULA: &str = r#"<c r="A1" t="s"><f>BDP(1)</f><v>0</v></c>"#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    with_long_text_replaced(&path);
    edit_part(&path, SHEET, |part| {
        assert!(part.contains(TEXT), "{part}");
        part.replace(TEXT, FORMULA)
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    type_in(&mut book, "A2", "short");
    let written = save_within(&book, &path, BELOW_THE_LONG_TEXT);
    assert!(!written.contains("long "), "{written}");
    assert!(written.contains("<si><t>first</t></si>"), "{written}");
    edit_part(&path, SHEET, |part| {
        assert!(part.contains(FORMULA), "{part}");
        part
    });
}

// Its texts are in the cells, as openpyxl writes them, and it has no shared strings part.
fn keep_texts_in_the_cells(path: &Path, texts: [&str; 3]) {
    let without_the_tag_naming = |xml: String, named: &str| {
        let at = xml.find(named).unwrap();
        let start = xml[..at].rfind('<').unwrap();
        let end = at + xml[at..].find("/>").unwrap() + 2;
        format!("{}{}", &xml[..start], &xml[end..])
    };
    edit_part(path, "[Content_Types].xml", |types| {
        without_the_tag_naming(types, "/xl/sharedStrings.xml")
    });
    edit_part(path, "xl/_rels/workbook.xml.rels", |links| {
        without_the_tag_naming(links, "\"sharedStrings.xml\"")
    });
    edit_part(path, "xl/worksheets/sheet1.xml", |sheet| {
        (0..).zip(texts).fold(sheet, |sheet, (number, text)| {
            let shared = format!(" t=\"s\"><v>{number}</v>");
            assert!(sheet.contains(&shared), "{sheet}");
            let inline = format!(" t=\"inlineStr\"><is><t xml:space=\"preserve\">{text}</t></is>");
            sheet.replace(&shared, &inline)
        })
    });
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).unwrap();
        if entry.name() != "xl/sharedStrings.xml" {
            out.raw_copy_file(entry).unwrap();
        }
    }
    drop(archive);
    std::fs::write(path, out.finish().unwrap().into_inner()).unwrap();
}

#[test]
fn the_strings_part_a_file_gets_leaves_out_the_texts_no_cell_holds() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let texts = ["  first  ", "second", "third"];
    opened_with_picture(&path, texts);
    keep_texts_in_the_cells(&path, texts);
    let mut book = open_xlsx(&path).unwrap().workbook;
    type_in(&mut book, "A2", "replaced");
    type_in(&mut book, "A2", "last");
    let first = format!("{MARKED}  first  </t></si>");
    let used = save_within(&book, &path, u64::MAX);
    assert!(used.contains(&first), "{used}");
    assert!(!used.contains(REPLACED), "{used}");
    assert!(has_picture(&path));
    assert_reads(&path, ["  first  ", "last", "third"]);

    book.undo().unwrap();
    save_within(&book, &path, u64::MAX);
    assert_reads(&path, ["  first  ", "replaced", "third"]);
}

#[test]
fn a_save_that_cannot_mark_the_texts_of_the_file_tells_what_it_loses_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    opened_with_picture(&path, [" a", " b", " c"]);
    edit_part(&path, "xl/sharedStrings.xml", |part| {
        part.replace(MARKED, "<si><t>")
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    type_in(&mut book, "B1", "7");
    let limit = strings_part(&path).len() as u64 + 30;
    let snapshot = snapshot_within(&book, &path, SaveTarget::Document, limit);
    assert!(snapshot.dropped().contains(&Unsupported::Images));
    save_xlsx(snapshot).unwrap();
    assert_eq!(strings_part(&path).matches(MARKED).count(), 3);
    assert_reads(&path, [" a", " b", " c"]);
}

#[test]
fn a_recovery_copy_past_the_limit_leaves_the_next_save_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let copy = dir.path().join("copy.xlsx");
    let (book, _) = with_long_text_replaced(&path);
    let snapshot = snapshot_within(&book, &copy, SaveTarget::Copy, BELOW_THE_LONG_TEXT);
    save_xlsx(snapshot).unwrap();
    assert!(strings_part(&copy).len() as u64 <= BELOW_THE_LONG_TEXT);
    assert_reads(&copy, ["first", "short", "third"]);
    save_within(&book, &path, u64::MAX);
    assert!(has_picture(&path));
    assert_reads(&path, ["first", "short", "third"]);
}

#[test]
fn saves_after_one_that_left_texts_out_copy_the_file_also_when_a_cell_holds_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let unused = "unused ".repeat(100);
    let mut book = opened_with_picture(&path, ["first", "second", "third"]);
    type_in(&mut book, "A2", &unused);
    type_in(&mut book, "A2", "last");
    let limit = 800;
    for text in ["last", "later", "latest"] {
        type_in(&mut book, "A2", text);
        let written = save_within(&book, &path, limit);
        assert!(written.len() as u64 <= limit, "{written}");
        assert!(has_picture(&path), "{text}");
        assert_reads(&path, ["first", text, "third"]);
    }

    // What the file holds now opens and is edited and saved as any other.
    let copy = dir.path().join("reopened.xlsx");
    std::fs::copy(&path, &copy).unwrap();
    let mut reopened = open_xlsx(&copy).unwrap().workbook;
    type_in(&mut reopened, "A1", "edited");
    save_within(&reopened, &copy, u64::MAX);
    assert!(has_picture(&copy));
    assert_reads(&copy, ["edited", "latest", "third"]);

    let a2 = CellPos::parse_a1("A2").unwrap();
    while book.input(SheetId(0), a2) != unused {
        book.undo().unwrap();
    }
    let elsewhere = dir.path().join("undone.xlsx");
    let snapshot = snapshot_within(&book, &elsewhere, SaveTarget::Document, u64::MAX);
    assert!(!snapshot.dropped().contains(&Unsupported::Images));
    save_xlsx(snapshot).unwrap();
    assert!(has_picture(&elsewhere));
    assert_reads(&elsewhere, ["first", &unused, "third"]);
}

#[test]
fn texts_left_out_by_two_saves_of_the_same_file_both_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let copy = dir.path().join("undone.xlsx");
    let earlier = "earlier ".repeat(100);
    let later = "later ".repeat(100);
    let mut book = opened_with_picture(&path, ["first", "second", "third"]);
    for (unused, text) in [(&earlier, "short"), (&later, "last")] {
        type_in(&mut book, "A2", unused);
        type_in(&mut book, "A2", text);
        let written = save_within(&book, &path, 800);
        assert!(!written.contains(unused.as_str()), "{written}");
        assert!(has_picture(&path), "not a patch");
        assert_reads(&path, ["first", text, "third"]);
    }

    // Copies leave what the workbook knows of its file as it was after the second save.
    let a2 = CellPos::parse_a1("A2").unwrap();
    for unused in [&later, &earlier] {
        while book.input(SheetId(0), a2) != *unused {
            book.undo().unwrap();
        }
        save_xlsx(snapshot_within(&book, &copy, SaveTarget::Copy, u64::MAX)).unwrap();
        assert_reads(&copy, ["first", unused, "third"]);
    }
    let written = save_within(&book, &path, u64::MAX);
    assert!(has_picture(&path));
    assert!(!written.contains(later.as_str()), "{written}");
    assert_reads(&path, ["first", &earlier, "third"]);
}

#[test]
fn the_texts_of_every_sheet_are_kept_also_of_a_hidden_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    type_in(&mut book, "A1", "first");
    type_and_replace(&mut book);
    let a1 = CellPos::default();
    for text in ["shown", "hidden"] {
        let sheet = book.add_sheet().unwrap();
        book.set_input(sheet, a1, text).unwrap();
    }
    book.hide_sheet(SheetId(2)).unwrap();
    let assert_other_sheets = |hidden: &str| {
        let read = open_xlsx(&path).unwrap().workbook;
        assert_eq!(read.input(SheetId(1), a1), "shown");
        assert_eq!(read.input(SheetId(2), a1), hidden);
    };

    // A full write, and a patch that writes the hidden sheet alone.
    let whole = save_within(&book, &path, 1);
    assert!(!whole.contains(REPLACED), "{whole}");
    assert_reads(&path, ["first", "last", "a < b"]);
    assert_other_sheets("hidden");
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(SheetId(2), a1, "replaced").unwrap();
    book.set_input(SheetId(2), a1, "other").unwrap();
    let patched = save_within(&book, &path, whole.len() as u64 + 40);
    assert!(!patched.contains("uniqueCount"), "not a patch: {patched}");
    assert!(!patched.contains(REPLACED), "{patched}");
    assert_reads(&path, ["first", "last", "a < b"]);
    assert_other_sheets("other");
}

#[test]
fn a_save_of_some_rows_leaves_out_the_texts_no_cell_holds() {
    const ROWS: usize = 3_000;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    let rows: Vec<Vec<String>> = (0..ROWS).map(|row| vec![format!("text {row}")]).collect();
    book.set_inputs(SheetId(0), CellPos::default(), &rows)
        .unwrap();
    save_within(&book, &path, u64::MAX);
    // Only a save that copies the other rows keeps what follows them as it was.
    let after_rows = "</sheetData><!-- kept -->";
    edit_part(&path, "xl/worksheets/sheet1.xml", |part| {
        part.replace("</sheetData>", after_rows)
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    type_and_replace(&mut book);
    let written = save_within(&book, &path, strings_part(&path).len() as u64 + 62);
    assert!(!written.contains(REPLACED));
    edit_part(&path, "xl/worksheets/sheet1.xml", |part| {
        assert!(part.contains(after_rows), "the sheet was written whole");
        part
    });
    let read = open_xlsx(&path).unwrap().workbook;
    let expected = |row: usize| match row {
        1 => "last".to_string(),
        2 => "a < b".to_string(),
        _ => format!("text {row}"),
    };
    for row in 0..ROWS {
        let cell = CellPos::parse_a1(&format!("A{}", row + 1)).unwrap();
        assert_eq!(read.input(SheetId(0), cell), expected(row));
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Packed {
    Smaller,
    AsItIs,
}

fn packed_within(book: &Workbook, path: &Path, limits: TextLimits) -> Packed {
    let snapshot = book.save_snapshot_within(path, SaveTarget::Document, limits);
    save_xlsx(snapshot.unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let part = archive.by_name("xl/sharedStrings.xml").unwrap();
    match part.compressed_size() < part.size() {
        true => Packed::Smaller,
        false => Packed::AsItIs,
    }
}

// The file holds an empty text, and the patch leaves another out.
#[test]
fn a_patch_counts_the_text_it_leaves_out_among_the_empty_ones() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let two_empty = 2 * EMPTY.len() as u64;
    let cases = [
        (two_empty, Packed::Smaller),
        (two_empty - 1, Packed::AsItIs),
    ];
    for (empty, expected) in cases {
        let mut book = Workbook::new_empty().unwrap();
        type_in(&mut book, "A1", "left out");
        type_and_replace(&mut book);
        save_within(&book, &path, 1);

        let mut book = open_xlsx(&path).unwrap().workbook;
        type_in(&mut book, "A1", &"text ".repeat(100));
        let part = u64::MAX;
        let packed = packed_within(&book, &path, TextLimits { part, empty });
        assert_eq!(packed, expected, "{empty}");
        let written = strings_part(&path);
        assert!(!written.contains("uniqueCount"), "not a patch: {written}");
        assert_eq!(written.matches(EMPTY).count(), 2);
    }
}

#[test]
fn a_save_stores_the_texts_past_so_many_empty_ones() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let repeated = "text ".repeat(100);
    let one_empty = EMPTY.len() as u64;
    let cases = [
        (one_empty, Packed::Smaller),
        (one_empty - 1, Packed::AsItIs),
    ];
    for (empty, expected) in cases {
        // A full write that leaves one text out.
        let mut book = Workbook::new_empty().unwrap();
        type_in(&mut book, "A1", &repeated);
        type_and_replace(&mut book);
        let packed = packed_within(&book, &path, TextLimits { part: 1, empty });
        assert_eq!(packed, expected, "full, {empty}");
        assert_eq!(strings_part(&path).matches(EMPTY).count(), 1);

        // A patch of the file, which holds that text as an empty one.
        let mut book = open_xlsx(&path).unwrap().workbook;
        type_in(&mut book, "A4", "typed");
        let part = u64::MAX;
        let packed = packed_within(&book, &path, TextLimits { part, empty });
        assert_eq!(packed, expected, "patched, {empty}");
        let written = strings_part(&path);
        assert!(!written.contains("uniqueCount"), "not a patch: {written}");
        assert!(written.contains("typed"), "{written}");
        assert_reads(&path, [&repeated, "last", "a < b"]);
    }
}

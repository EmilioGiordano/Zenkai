// Spec: a cell that shows the circular error is saved with its formula and a 0, as Excel saves a
// circle it does not iterate, and the file asks for a full calculation on opening for as long as
// it holds such a cell. Excel iterates from the 0, and never from a cell without a value.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use zenkai_engine::{
    Engine, EngineError, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

const MAIN: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const WORKBOOK_PART: &str = "xl/workbook.xml";
const SHEET_PARTS: [&str; 2] = ["xl/worksheets/sheet1.xml", "xl/worksheets/sheet2.xml"];
// Only a save that copies the part from the file keeps it.
const COPIED: &str = r#"<fileVersion appName="xl"/>"#;
const BARE: &str = "<calcPr/>";
const ITERATIVE: &str = r#"<calcPr calcId="191029" iterate="1" iterateCount="250"/>"#;
const ASKS: &str = r#"fullCalcOnLoad="1""#;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn part_of(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut part = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut part)
        .unwrap();
    part
}

// Two sheets of numbers in many blocks of rows, so an edit of some writes only those.
fn file_with(dir: &Path, calc_pr: &str) -> PathBuf {
    let path = dir.join("book.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    for sheet in [MAIN, OTHER] {
        for row in (1..200).step_by(10) {
            let cell = at(&format!("J{row}"));
            book.set_input(sheet, cell, &row.to_string()).unwrap();
        }
    }
    save(&book, &path, SaveTarget::Document);
    edit_part(&path, WORKBOOK_PART, |body| {
        assert!(body.contains(BARE) && body.contains("<bookViews>"));
        body.replacen(BARE, calc_pr, 1)
            .replacen("<bookViews>", &format!("{COPIED}<bookViews>"), 1)
    });
    path
}

fn edit_part(path: &Path, name: &str, edit: impl Fn(&str) -> String) {
    let mut plain = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..plain.len() {
        let mut entry = plain.by_index(index).unwrap();
        if entry.is_dir() {
            continue;
        }
        let mut body = String::new();
        entry.read_to_string(&mut body).unwrap();
        if entry.name() == name {
            body = edit(&body);
        }
        zip.start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    std::fs::write(path, zip.finish().unwrap().into_inner()).unwrap();
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None, "{reader:?}");
    opened.workbook
}

fn save(book: &Workbook, path: &Path, target: SaveTarget) {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
}

fn type_all(book: &mut Workbook, cells: &[(SheetId, &str, &str)]) {
    for (sheet, cell, text) in cells {
        book.set_input(*sheet, at(cell), text).unwrap();
    }
}

#[track_caller]
fn assert_shown(book: &Workbook, cells: &[(SheetId, &str, &str)], way: &str) {
    for (sheet, cell, text) in cells {
        let shown = book.cell(*sheet, at(cell)).text;
        assert_eq!(shown, *text, "{way}: {sheet:?} {cell}");
    }
}

fn calc_pr(path: &Path) -> String {
    let part = part_of(path, WORKBOOK_PART);
    let start = part.find("<calcPr").unwrap();
    let length = part[start..].find("/>").unwrap() + "/>".len();
    part[start..start + length].to_string()
}

fn asks(path: &Path) -> bool {
    part_of(path, WORKBOOK_PART).contains(ASKS)
}

#[track_caller]
fn assert_copied(path: &Path) {
    let part = part_of(path, WORKBOOK_PART);
    assert!(part.contains(COPIED), "every part was written: {part}");
}

// The `<c>` element of a cell.
#[track_caller]
fn element(path: &Path, sheet: SheetId, cell: &str) -> String {
    let part = part_of(path, SHEET_PARTS[sheet.0 as usize]);
    let start = part.find(&format!(r#"<c r="{cell}""#)).unwrap();
    let tag = start + part[start..].find('>').unwrap();
    let end = match part[..tag].ends_with('/') {
        true => tag + 1,
        false => start + part[start..].find("</c>").unwrap() + "</c>".len(),
    };
    part[start..end].to_string()
}

// The book saved every way there is, each file with the name of its way. The one of the document
// is last, as the next save starts from it.
fn saved_every_way(book: &Workbook, document: &Path) -> Vec<(&'static str, PathBuf)> {
    let beside = |name: &str| document.with_file_name(name);
    save(book, &beside("recovery.xlsx"), SaveTarget::Copy);
    save(book, &beside("recovery.zkr"), SaveTarget::Copy);
    std::fs::write(beside("package.xlsx"), book.to_xlsx().unwrap()).unwrap();
    save(book, document, SaveTarget::Document);
    assert_copied(document);
    vec![
        ("recovery copy", beside("recovery.xlsx")),
        ("whole recovery copy", beside("recovery.zkr")),
        ("package", beside("package.xlsx")),
        ("patch", document.to_path_buf()),
    ]
}

// Two sheets hold the circle, which D1 reads and E1 hides; F1 is an error of its own.
const CIRCLE: [(SheetId, &str, &str); 6] = [
    (MAIN, "C1", "=Sheet2!C1+1"),
    (OTHER, "C1", "=Sheet1!C1"),
    (MAIN, "D1", "=C1*2"),
    (MAIN, "E1", "=IFERROR(C1,7)"),
    (MAIN, "F1", "=1+\"a\""),
    (MAIN, "G1", "=J1+1"),
];
const SHOWN: [(SheetId, &str, &str); 6] = [
    (MAIN, "C1", "#CIRC!"),
    (OTHER, "C1", "#CIRC!"),
    (MAIN, "D1", "#CIRC!"),
    (MAIN, "E1", "7"),
    (MAIN, "F1", "#VALUE!"),
    (MAIN, "G1", "2"),
];

#[test]
fn a_cell_that_shows_the_circular_error_is_saved_as_0_whatever_way_it_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), ITERATIVE);
    let mut book = open(&path, XlsxReader::Fast);
    type_all(&mut book, &CIRCLE);
    assert_shown(&book, &SHOWN, "typed");
    for (way, file) in saved_every_way(&book, &path) {
        for (sheet, cell, written) in [
            (MAIN, "C1", r#"<c r="C1"><f>Sheet2!C1+1</f><v>0</v></c>"#),
            (OTHER, "C1", r#"<c r="C1"><f>Sheet1!C1</f><v>0</v></c>"#),
            (MAIN, "D1", r#"<c r="D1"><f>C1*2</f><v>0</v></c>"#),
            (MAIN, "E1", r#"<c r="E1"><f>IFERROR(C1,7)</f><v>7</v></c>"#),
            (MAIN, "G1", r#"<c r="G1"><f>J1+1</f><v>2</v></c>"#),
        ] {
            assert_eq!(element(&file, sheet, cell), written, "{way}");
        }
        let error = element(&file, MAIN, "F1");
        assert!(error.starts_with(r#"<c r="F1" t="e">"#), "{way}: {error}");
        assert!(error.ends_with("<v>#VALUE!</v></c>"), "{way}: {error}");
        assert!(asks(&file), "{way}");
        assert!(calc_pr(&file).contains(r#"iterate="1""#), "{way}");
        for reader in READERS {
            assert_shown(&open(&file, reader), &SHOWN, way);
        }
    }
    assert_eq!(
        calc_pr(&path),
        r#"<calcPr calcId="191029" iterate="1" iterateCount="250" fullCalcOnLoad="1"/>"#
    );
}

#[test]
fn a_new_workbook_with_a_circle_asks_for_a_calculation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    type_all(&mut book, &[(MAIN, "C1", "=D1"), (MAIN, "D1", "=C1")]);
    save(&book, &path, SaveTarget::Document);
    assert_eq!(calc_pr(&path), r#"<calcPr fullCalcOnLoad="1"/>"#);
    type_all(&mut book, &[(MAIN, "D1", "4")]);
    save(&book, &path, SaveTarget::Document);
    assert_eq!(calc_pr(&path), BARE);
    assert_eq!(
        element(&path, MAIN, "C1"),
        r#"<c r="C1"><f>D1</f><v>4</v></c>"#
    );
}

#[test]
fn a_repaired_circle_takes_the_attribute_out_and_undo_brings_it_back() {
    for original in [ITERATIVE, BARE] {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), original);
        let mut book = open(&path, XlsxReader::Fast);
        type_all(&mut book, &CIRCLE);
        save(&book, &path, SaveTarget::Document);
        assert!(asks(&path));

        // An edit elsewhere leaves it there, once.
        type_all(&mut book, &[(OTHER, "J101", "5")]);
        save(&book, &path, SaveTarget::Document);
        assert_eq!(calc_pr(&path).matches("fullCalcOnLoad").count(), 1);

        type_all(&mut book, &[(OTHER, "C1", "5")]);
        assert_shown(&book, &[(MAIN, "C1", "6"), (MAIN, "D1", "12")], "repaired");
        save(&book, &path, SaveTarget::Document);
        assert_copied(&path);
        assert_eq!(calc_pr(&path), original);
        assert_eq!(
            element(&path, MAIN, "D1"),
            r#"<c r="D1"><f>C1*2</f><v>12</v></c>"#
        );

        book.undo().unwrap();
        assert_shown(&book, &SHOWN, "undone");
        save(&book, &path, SaveTarget::Document);
        assert!(asks(&path));
        assert_eq!(
            element(&path, MAIN, "D1"),
            r#"<c r="D1"><f>C1*2</f><v>0</v></c>"#
        );

        // Repaired and saved as another kind of file, which writes every part.
        book.redo().unwrap();
        let other_kind = path.with_file_name("book.xlsm");
        save(&book, &other_kind, SaveTarget::Document);
        assert!(!asks(&other_kind));
    }
}

#[test]
fn a_file_that_came_with_the_attribute_keeps_it() {
    let own = r#"<calcPr fullCalcOnLoad="1" iterate="1"/>"#;
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), own);
    let mut book = open(&path, XlsxReader::Fast);
    type_all(&mut book, &CIRCLE);
    save(&book, &path, SaveTarget::Document);
    assert_eq!(calc_pr(&path), own);
    type_all(&mut book, &[(OTHER, "C1", "5")]);
    save(&book, &path, SaveTarget::Document);
    assert_eq!(calc_pr(&path), own);
    let other_kind = path.with_file_name("book.xlsm");
    save(&book, &other_kind, SaveTarget::Document);
    assert_eq!(calc_pr(&other_kind), own);
}

#[test]
fn a_file_without_options_gets_them_for_the_circle_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), "");
    let mut book = open(&path, XlsxReader::Fast);
    type_all(&mut book, &[(MAIN, "G1", "=J1+1")]);
    save(&book, &path, SaveTarget::Document);
    assert!(!part_of(&path, WORKBOOK_PART).contains("calcPr"));
    type_all(&mut book, &CIRCLE);
    save(&book, &path, SaveTarget::Document);
    assert_copied(&path);
    assert!(
        part_of(&path, WORKBOOK_PART)
            .contains(r#"</definedNames><calcPr fullCalcOnLoad="1"/></workbook>"#)
    );
    for reader in READERS {
        assert_shown(&open(&path, reader), &SHOWN, "no options");
    }
}

#[test]
fn the_cells_of_a_shared_formula_are_saved_as_0() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), BARE);
    let mut book = open(&path, XlsxReader::Fast);
    let mut shown = Vec::new();
    for row in 1..=5 {
        book.set_input(MAIN, at(&format!("C{row}")), &format!("=D{row}+1"))
            .unwrap();
        // The third row is no circle, though it holds the same formula.
        let other = if row == 3 { "8" } else { "=C%" }.replace('%', &row.to_string());
        book.set_input(MAIN, at(&format!("D{row}")), &other)
            .unwrap();
        shown.push((format!("C{row}"), if row == 3 { "9" } else { "#CIRC!" }));
    }
    for (way, file) in saved_every_way(&book, &path) {
        for (cell, text) in &shown {
            let written = element(&file, MAIN, cell);
            let value = if *text == "#CIRC!" { "0" } else { text };
            let end = format!("<v>{value}</v></c>");
            assert!(written.ends_with(&end), "{way}: {written}");
            assert!(!written.contains(r#"t="e""#), "{way}: {written}");
        }
        if way == "package" {
            let follower = element(&file, MAIN, "C2");
            assert!(follower.contains(r#"t="shared""#), "{follower}");
        }
        assert!(asks(&file), "{way}");
        for reader in READERS {
            let reopened = open(&file, reader);
            for (cell, text) in &shown {
                assert_eq!(reopened.cell(MAIN, at(cell)).text, *text, "{way} {cell}");
                assert_eq!(
                    reopened.input(MAIN, at(cell)),
                    book.input(MAIN, at(cell)),
                    "{way} {cell}"
                );
            }
        }
    }
}

// The array itself has a value, and the circle shows in one of the cells it fills.
#[test]
fn a_circular_error_spilled_from_an_array_is_saved_as_0() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), BARE);
    let mut book = open(&path, XlsxReader::Fast);
    type_all(
        &mut book,
        &[
            (MAIN, "C1", "3"),
            (MAIN, "C2", "=C2"),
            (MAIN, "C3", "5"),
            (MAIN, "E1", "=C1:C3"),
        ],
    );
    let shown = [(MAIN, "E1", "3"), (MAIN, "E2", "#CIRC!"), (MAIN, "E3", "5")];
    assert_shown(&book, &shown, "typed");
    let package = dir.path().join("package.xlsx");
    std::fs::write(&package, book.to_xlsx().unwrap()).unwrap();
    // The file lacks the metadata of a dynamic array, so the first save writes everything.
    save(&book, &path, SaveTarget::Document);
    type_all(&mut book, &[(MAIN, "J1", "2")]);
    save(&book, &path, SaveTarget::Document);
    for (way, file) in [("package", &package), ("rows", &path)] {
        assert_eq!(
            element(file, MAIN, "E2"),
            r#"<c r="E2"><v>0</v></c>"#,
            "{way}"
        );
        assert_eq!(element(file, MAIN, "E3"), r#"<c r="E3"><v>5</v></c>"#);
        assert!(asks(file), "{way}");
        for reader in READERS {
            assert_shown(&open(file, reader), &shown, way);
        }
    }
}

#[test]
fn a_workbook_that_left_memory_saves_its_circle_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), ITERATIVE);
    let mut book = open(&path, XlsxReader::Fast);
    type_all(&mut book, &CIRCLE);
    save(&book, &path, SaveTarget::Document);
    let dump = dir.path().join("dump.bin");
    let kept = book.hibernate(&dump).unwrap();
    drop(book);
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    save(&woken, &path, SaveTarget::Document);
    assert_copied(&path);
    assert!(asks(&path));
    assert_eq!(
        element(&path, MAIN, "D1"),
        r#"<c r="D1"><f>C1*2</f><v>0</v></c>"#
    );
    type_all(&mut woken, &[(OTHER, "C1", "5")]);
    save(&woken, &path, SaveTarget::Document);
    assert_eq!(calc_pr(&path), ITERATIVE);
}

// Where a save cannot tell which options count, it writes everything instead of leaving a 0 that
// nothing asks to calculate.
#[test]
fn options_a_save_cannot_edit_make_the_next_one_write_everything() {
    let wrapped = r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Fallback><calcPr iterate="1"/></mc:Fallback></mc:AlternateContent>"#;
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), wrapped);
    let before = std::fs::read(&path).unwrap();
    let mut book = open(&path, XlsxReader::Fast);
    type_all(&mut book, &CIRCLE);
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    let error = save_xlsx(snapshot).unwrap_err();
    assert!(
        matches!(error, EngineError::SheetListNotCopied { .. }),
        "{error}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    save(&book, &path, SaveTarget::Document);
    assert_eq!(calc_pr(&path), r#"<calcPr fullCalcOnLoad="1"/>"#);
    for reader in READERS {
        assert_shown(&open(&path, reader), &SHOWN, "wrapped");
    }
}

// A file with the circle, saved by Zenkai from one that did not ask for a calculation.
fn saved_with_circle(dir: &Path) -> PathBuf {
    let path = file_with(dir, ITERATIVE);
    let mut book = open(&path, XlsxReader::Fast);
    type_all(&mut book, &CIRCLE);
    save(&book, &path, SaveTarget::Document);
    assert!(asks(&path));
    path
}

#[test]
fn a_file_read_again_asks_only_while_it_has_the_circle() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = saved_with_circle(dir.path());
        let mut book = open(&path, reader);
        assert_shown(&book, &SHOWN, "read again");
        type_all(&mut book, &[(OTHER, "J101", "5")]);
        save(&book, &path, SaveTarget::Document);
        assert_eq!(calc_pr(&path).matches("fullCalcOnLoad").count(), 1);

        let mut book = open(&path, reader);
        type_all(&mut book, &[(OTHER, "C1", "5")]);
        let other_kind = path.with_file_name("book.xlsm");
        save(&book, &other_kind, SaveTarget::Copy);
        assert!(!asks(&other_kind), "{reader:?}");
        save(&book, &path, SaveTarget::Document);
        assert!(!asks(&path), "{reader:?}");
        if reader == XlsxReader::Fast {
            assert_copied(&path);
            assert_eq!(calc_pr(&path), ITERATIVE);
        }

        book.undo().unwrap();
        save(&book, &path, SaveTarget::Document);
        assert!(asks(&path), "{reader:?}");
    }
}

#[test]
fn a_recovery_copy_and_a_dump_do_not_pass_the_attribute_on() {
    let dir = tempfile::tempdir().unwrap();
    let path = saved_with_circle(dir.path());
    let book = open(&path, XlsxReader::Fast);
    for name in ["recovery.xlsx", "recovery.zkr"] {
        let recovery = dir.path().join(name);
        save(&book, &recovery, SaveTarget::Copy);
        assert!(asks(&recovery), "{name}");
        let mut recovered = open(&recovery, XlsxReader::Fast);
        type_all(&mut recovered, &[(OTHER, "C1", "5")]);
        let repaired = dir.path().join(format!("repaired {name}.xlsx"));
        save(&recovered, &repaired, SaveTarget::Document);
        assert!(!asks(&repaired), "{name}");
    }

    let dump = dir.path().join("dump.bin");
    let kept = book.hibernate(&dump).unwrap();
    drop(book);
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    type_all(&mut woken, &[(OTHER, "C1", "5")]);
    save(&woken, &path, SaveTarget::Document);
    assert_eq!(calc_pr(&path), ITERATIVE);
}

// Puts `cells` in the first row of the first sheet, before the one it has.
fn put_cells(path: &Path, cells: &str) {
    edit_part(path, SHEET_PARTS[0], |sheet| {
        let first = r#"<c r="J1""#;
        assert_eq!(sheet.matches(first).count(), 1);
        sheet.replacen(first, &format!("{cells}{first}"), 1)
    });
}

const ZEROS: &str = r#"<c r="C1"><f>D1+1</f><v>0</v></c><c r="D1"><f>C1-1</f><v>0</v></c>"#;

// Each asks for something else than the circles a save wrote as 0.
#[test]
fn a_file_that_asks_for_itself_keeps_its_request() {
    let own = r#"<calcPr fullCalcOnLoad="1" iterate="1"/>"#;
    let with_another = format!(r#"{ZEROS}<c r="E1"><f>J1+1</f></c>"#);
    // As a program writes that gives every formula a 0 and leaves the rest to Excel.
    let with_unknown = format!(r#"{ZEROS}<c r="E1"><f>MYMACRO(1)</f><v>0</v></c>"#);
    for (cells, shown) in [
        (r#"<c r="C1"><f>J1+1</f></c>"#, ["2", ""]),
        (
            r#"<c r="C1" t="e"><f>C1</f><v>#VALUE!</v></c>"#,
            ["#CIRC!", ""],
        ),
        (with_another.as_str(), ["#CIRC!", "#CIRC!"]),
        (with_unknown.as_str(), ["#CIRC!", "#CIRC!"]),
        (
            r#"<c r="C1"><f>D1+1</f><v>5</v></c><c r="D1"><f>C1-1</f><v>4</v></c>"#,
            ["5", "4"],
        ),
        (
            r#"<c r="C1"><f>D1+1</f><v>1</v></c><c r="D1"><f>C1-1</f><v>0</v></c>"#,
            ["1", "0"],
        ),
    ] {
        for reader in READERS {
            let dir = tempfile::tempdir().unwrap();
            let path = file_with(dir.path(), own);
            put_cells(&path, cells);
            let mut book = open(&path, reader);
            let shown = [(MAIN, "C1", shown[0]), (MAIN, "D1", shown[1])];
            assert_shown(&book, &shown, cells);
            type_all(&mut book, &[(OTHER, "J101", "5")]);
            save(&book, &path, SaveTarget::Document);
            assert_shown(&open(&path, reader), &shown, cells);
            type_all(&mut book, &[(MAIN, "C1", "4")]);
            save(&book, &path, SaveTarget::Document);
            assert_eq!(calc_pr(&path), own, "{reader:?} {cells}");
            let other_kind = path.with_file_name("book.xlsm");
            save(&book, &other_kind, SaveTarget::Document);
            assert_eq!(calc_pr(&other_kind), own, "{reader:?} {cells}");
        }
    }
}

// What Excel saves for a circle it does not iterate.
#[test]
fn the_zeros_of_a_file_that_asks_for_nothing_are_its_numbers() {
    for reader in READERS {
        let dir = tempfile::tempdir().unwrap();
        let path = file_with(dir.path(), BARE);
        put_cells(&path, ZEROS);
        let mut book = open(&path, reader);
        assert_shown(&book, &[(MAIN, "C1", "0"), (MAIN, "D1", "0")], "zeros");
        type_all(&mut book, &[(OTHER, "J101", "5")]);
        save(&book, &path, SaveTarget::Document);
        assert!(!asks(&path), "{reader:?}");
    }
}

// Zenkai keeps what a file holds for a formula that leads to a function it does not know, so a 0
// there would pass for the value of Excel.
#[test]
fn a_circle_through_a_name_is_saved_as_0_unless_it_leads_to_a_function_not_known() {
    // Name, its text, the cell of column C that reads it and whether it is saved as 0.
    let names = [
        ("spot", "Sheet1!$D$1", "=spot+1", true),
        ("total", "SUM(Sheet1!$D$2:$D$2)", "=total", true),
        ("twice", "(Sheet1!$D$3+1)*2", "=twice", true),
        ("over", "twice+Sheet1!$D$4", "=over", true),
        ("macro", "Sheet1!$D$5+MYMACRO(1)", "=macro", false),
        ("later", "macro+Sheet1!$D$6", "=later", false),
        ("plus", "_xlfn.LAMBDA(_xlpm.x,_xlpm.x+1)", "=plus(D7)", true),
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), BARE);
    edit_part(&path, WORKBOOK_PART, |part| {
        let end = "</definedNames>";
        assert_eq!(part.matches(end).count(), 1);
        let defined: String = names
            .iter()
            .map(|(name, text, ..)| format!(r#"<definedName name="{name}">{text}</definedName>"#))
            .collect();
        part.replacen(end, &format!("{defined}{end}"), 1)
    });
    let mut book = open(&path, XlsxReader::Fast);
    let mut cells = Vec::new();
    for (row, (.., typed, is_zero)) in (1..).zip(&names) {
        let (reader, closing) = (format!("C{row}"), format!("D{row}"));
        book.set_input(MAIN, at(&reader), typed).unwrap();
        // Each its own formula, so none is written as shared.
        let formula = format!("={reader}*{}", row + 1);
        book.set_input(MAIN, at(&closing), &formula).unwrap();
        cells.push((reader, *is_zero));
        cells.push((closing, true));
    }
    let package = dir.path().join("package.xlsx");
    std::fs::write(&package, book.to_xlsx().unwrap()).unwrap();
    save(&book, &path, SaveTarget::Document);
    for file in [&package, &path] {
        for (cell, is_zero) in &cells {
            assert_eq!(book.cell(MAIN, at(cell)).text, "#CIRC!", "{cell}");
            let written = element(file, MAIN, cell);
            let end = if *is_zero {
                "</f><v>0</v></c>"
            } else {
                "</f></c>"
            };
            assert!(written.ends_with(end), "{written}");
        }
        for reader in READERS {
            let reopened = open(file, reader);
            for (cell, _) in &cells {
                assert_eq!(reopened.cell(MAIN, at(cell)).text, "#CIRC!", "{cell}");
            }
        }
    }
}

// The file has it as #VALUE!, so what reads it shows and is saved as the same.
#[test]
fn a_circular_error_pasted_as_a_value_is_no_circle() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), BARE);
    let mut book = open(&path, XlsxReader::Fast);
    type_all(&mut book, &[(MAIN, "C1", "#CIRC!"), (MAIN, "D1", "=C1")]);
    assert_shown(
        &book,
        &[(MAIN, "C1", "#CIRC!"), (MAIN, "D1", "#VALUE!")],
        "typed",
    );
    for (way, file) in saved_every_way(&book, &path) {
        for (cell, written) in [
            ("C1", r#"<c r="C1" t="e"><v>#VALUE!</v></c>"#),
            ("D1", r#"<c r="D1" t="e"><f>C1</f><v>#VALUE!</v></c>"#),
        ] {
            assert_eq!(element(&file, MAIN, cell), written, "{way}");
        }
        assert!(!asks(&file), "{way}");
        for reader in READERS {
            let reopened = open(&file, reader);
            assert_shown(
                &reopened,
                &[(MAIN, "C1", "#VALUE!"), (MAIN, "D1", "#VALUE!")],
                way,
            );
        }
    }
}

const OTHER_CIRCLE: [(SheetId, &str, &str); 2] = [(OTHER, "C1", "=D1"), (OTHER, "D1", "=C1")];

#[test]
fn a_circle_on_a_hidden_sheet_counts() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), BARE);
    let mut book = open(&path, XlsxReader::Fast);
    type_all(&mut book, &OTHER_CIRCLE);
    book.hide_sheet(OTHER).unwrap();
    save(&book, &path, SaveTarget::Document);
    assert!(asks(&path));
    assert_eq!(
        element(&path, OTHER, "C1"),
        r#"<c r="C1"><f>D1</f><v>0</v></c>"#
    );
    for reader in READERS {
        let reopened = open(&path, reader);
        assert_shown(&reopened, &[(OTHER, "C1", "#CIRC!")], "hidden");
    }
    type_all(&mut book, &[(OTHER, "D1", "4")]);
    save(&book, &path, SaveTarget::Document);
    assert!(!asks(&path));
}

#[test]
fn a_deleted_sheet_takes_its_circle_with_it_until_undone() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), BARE);
    let mut book = open(&path, XlsxReader::Fast);
    type_all(&mut book, &OTHER_CIRCLE);
    save(&book, &path, SaveTarget::Document);
    assert!(asks(&path));
    book.delete_sheet(OTHER).unwrap();
    save(&book, &path, SaveTarget::Document);
    assert!(!asks(&path));
    book.undo().unwrap();
    assert_shown(&book, &[(OTHER, "C1", "#CIRC!")], "undone");
    save(&book, &path, SaveTarget::Document);
    assert!(asks(&path));
}

#[test]
fn a_failed_save_does_not_count_as_one_that_changed_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), BARE);
    let nowhere = dir.path().join("missing").join("book.xlsx");
    let mut book = open(&path, XlsxReader::Fast);
    let fail = |book: &Workbook| {
        let failed = book
            .save_snapshot(&nowhere, SaveTarget::Document)
            .and_then(save_xlsx);
        assert!(failed.is_err());
    };
    type_all(&mut book, &CIRCLE);
    fail(&book);
    assert!(!asks(&path));
    save(&book, &path, SaveTarget::Document);
    assert!(asks(&path));
    type_all(&mut book, &[(OTHER, "C1", "5")]);
    fail(&book);
    assert!(asks(&path));
    save(&book, &path, SaveTarget::Document);
    assert!(!asks(&path));
}

#[test]
fn an_array_formula_that_shows_the_error_is_saved_as_0() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), BARE);
    let mut book = open(&path, XlsxReader::Fast);
    type_all(
        &mut book,
        &[
            (MAIN, "C1", "=C1"),
            (MAIN, "C2", "5"),
            (MAIN, "E1", "=C1:C2"),
        ],
    );
    let shown = [(MAIN, "E1", "#CIRC!"), (MAIN, "E2", "5")];
    assert_shown(&book, &shown, "typed");
    save(&book, &path, SaveTarget::Document);
    type_all(&mut book, &[(MAIN, "J1", "2")]);
    save(&book, &path, SaveTarget::Document);
    let array = element(&path, MAIN, "E1");
    assert!(array.contains(r#"t="array""#), "{array}");
    assert!(array.ends_with("</f><v>0</v></c>"), "{array}");
    assert!(!array.contains(r#"t="e""#), "{array}");
    assert!(asks(&path));
    for reader in READERS {
        assert_shown(&open(&path, reader), &shown, "array");
    }
}

#[test]
fn an_array_over_the_cell_that_sizes_it_shows_the_same_once_reopened() {
    let dir = tempfile::tempdir().unwrap();
    let path = file_with(dir.path(), BARE);
    let mut cells = vec![(MAIN, "B1".to_string(), "3".to_string())];
    cells.extend((3..=8).map(|row| {
        let sum = format!("=SUM(B$1,E{})", row + 2);
        (MAIN, format!("C{row}"), sum)
    }));
    for row in 5..=8 {
        cells.push((MAIN, format!("D{row}"), "=SEQUENCE(B$8)".to_string()));
        cells.push((MAIN, format!("E{row}"), "=SEQUENCE(C$8)".to_string()));
    }
    let shown = [
        (MAIN, "C6", "#CIRC!"),
        (MAIN, "C7", "3"),
        (MAIN, "C8", "3"),
        (MAIN, "E8", "#CIRC!"),
        (MAIN, "E9", ""),
        (MAIN, "E10", ""),
    ];
    for is_reversed in [false, true] {
        let mut book = open(&path, XlsxReader::Fast);
        for (sheet, cell, text) in &cells {
            book.set_input(*sheet, at(cell), text).unwrap();
        }
        cells.reverse();
        assert_shown(&book, &shown, &format!("typed, reversed {is_reversed}"));
        let saved = dir.path().join(format!("saved-{is_reversed}.xlsx"));
        save(&book, &saved, SaveTarget::Copy);
        for reader in READERS {
            assert_shown(&open(&saved, reader), &shown, &format!("{reader:?}"));
        }
    }
}

// Two arrays that read each other's size through a cell, two over the cell that sizes them, and
// a circle of plain cells, which is the only one whose numbers can come back.
#[test]
fn the_arrays_of_circles_a_file_holds_with_numbers_show_the_error_and_nothing_old() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    for row in [1, 11, 21, 31] {
        for (column, text) in [
            ("C", "3".to_string()),
            ("B", format!("=MAX(1,MIN(3,C{row}))")),
            ("A", format!("=SEQUENCE(B{row})")),
        ] {
            let cell = at(&format!("{column}{row}"));
            book.set_input(MAIN, cell, &text).unwrap();
        }
    }
    book.set_input(MAIN, at("Q1"), "7").unwrap();
    book.set_input(MAIN, at("P1"), "=Q1").unwrap();
    save(&book, &path, SaveTarget::Copy);
    edit_part(&path, SHEET_PARTS[0], |body| {
        let mut body = body.to_string();
        for (from, to) in [
            ("MIN(3,C1)", "MIN(3,A1)"),
            ("MIN(3,C11)", "MIN(3,A11)"),
            ("MIN(3,C21)", "MIN(3,A22)"),
            ("MIN(3,C31)", "MIN(3,A32)"),
            (r#"<c r="Q1"><v>7</v>"#, r#"<c r="Q1"><f>P1</f><v>7</v>"#),
        ] {
            assert!(body.contains(from), "{from} in {body}");
            body = body.replacen(from, to, 1);
        }
        body
    });
    let shown = [
        (MAIN, "A1", "#CIRC!"),
        (MAIN, "A2", ""),
        (MAIN, "A11", "#CIRC!"),
        (MAIN, "A12", ""),
        (MAIN, "A21", "#CIRC!"),
        (MAIN, "A22", ""),
        (MAIN, "B21", "3"),
        (MAIN, "A31", "#CIRC!"),
        (MAIN, "A32", ""),
        (MAIN, "P1", "7"),
        (MAIN, "Q1", "7"),
    ];
    for reader in READERS {
        let book = open(&path, reader);
        assert_shown(&book, &shown, &format!("{reader:?}"));
        let again = dir.path().join("again.xlsx");
        save(&book, &again, SaveTarget::Copy);
        assert_shown(&open(&again, reader), &shown, &format!("{reader:?}, again"));
    }
}

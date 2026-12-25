// Spec: defined names follow the rows and columns inserted and deleted, as in Excel 16, and
// the formulas that use them read the cells they moved to. Undo and redo give back the exact
// names, and a saved file holds the ones shown without losing what only the file holds.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Formula, Image, Note, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, ColIdx, DefinedName, RowIdx, SheetId};

mod support;
use support::pixel_png::PIXEL_PNG;

const DATA: SheetId = SheetId(0);
const OTHER: SheetId = SheetId(1);

#[derive(Clone, Copy, Debug)]
enum Edit {
    InsertRows(u32, u32),
    DeleteRows(u32, u32),
    InsertColumns(u16, u16),
    DeleteColumns(u16, u16),
}

impl Edit {
    // Lines are numbered from 1, as Excel shows them.
    fn apply(self, book: &mut Workbook, sheet: SheetId) {
        match self {
            Edit::InsertRows(at, count) => {
                book.insert_rows(sheet, RowIdx::new(at - 1).unwrap(), count)
            }
            Edit::DeleteRows(at, count) => {
                book.delete_rows(sheet, RowIdx::new(at - 1).unwrap(), count)
            }
            Edit::InsertColumns(at, count) => {
                book.insert_columns(sheet, ColIdx::new(at - 1).unwrap(), count)
            }
            Edit::DeleteColumns(at, count) => {
                book.delete_columns(sheet, ColIdx::new(at - 1).unwrap(), count)
            }
        }
        .unwrap();
    }
}

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// Row n holds n in each of its first six columns times ten to the column, from row 2 on; the
// formulas are on the second sheet, one below another, each with its value.
fn source(names: &[(&str, &str)], formulas: &[(&str, &str)]) -> Source {
    let mut source = Source::new();
    let data = source.add_worksheet();
    for row in 1..8u32 {
        for column in 0..6u16 {
            let scale = 10f64.powi(i32::from(column));
            data.write_number(row, column, f64::from(row + 1) * scale)
                .unwrap();
        }
    }
    let other = source.add_worksheet();
    for (row, (formula, value)) in (0..).zip(formulas) {
        other
            .write_formula(row, 0, Formula::new(*formula).set_result(*value))
            .unwrap();
    }
    for (name, formula) in names {
        source.define_name(*name, formula).unwrap();
    }
    source
}

fn opened(mut source: Source, path: &Path) -> Workbook {
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn refers_to(book: &Workbook, name: &str, scope: Option<SheetId>) -> String {
    book.defined_names()
        .into_iter()
        .find(|defined| defined.name == name && defined.scope == scope)
        .unwrap_or_else(|| panic!("{name} is gone"))
        .refers_to
}

fn shown(book: &Workbook) -> Vec<String> {
    (1..=3)
        .map(|row| book.cell(OTHER, pos(&format!("A{row}"))).text)
        .collect()
}

fn reopened(book: &Workbook, path: &Path, target: SaveTarget) -> Workbook {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn part(path: &Path, name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive.by_name(name).ok()?.read_to_string(&mut text).ok()?;
    Some(text)
}

fn assert_edit(
    names: &[(&str, &str)],
    formulas: &[(&str, &str)],
    edit: Edit,
    expected: &[(&str, &str)],
    values: [&str; 3],
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("names.xlsx");
    let mut book = opened(source(names, formulas), &path);
    let (start, start_values) = (book.defined_names(), shown(&book));
    let assert_edited = |book: &Workbook, when: &str| {
        for (name, formula) in expected {
            assert_eq!(refers_to(book, name, None), *formula, "{edit:?} {when}");
        }
        assert_eq!(shown(book), values, "{edit:?} {when}");
    };
    edit.apply(&mut book, DATA);
    assert_edited(&book, "done");
    let copy = dir.path().join("copy.xlsx");
    assert_edited(&reopened(&book, &copy, SaveTarget::Copy), "saved as a copy");
    book.undo().unwrap();
    assert_eq!(book.defined_names(), start, "{edit:?} undone");
    assert_eq!(shown(&book), start_values, "{edit:?} undone");
    book.redo().unwrap();
    assert_edited(&book, "redone");
    assert_edited(&reopened(&book, &path, SaveTarget::Document), "saved");
}

const CELLS: [(&str, &str); 2] = [("nm", "=Sheet1!$A$3"), ("rg", "=Sheet1!$A$2:$A$5")];
const READS: [(&str, &str); 3] = [("=nm", "3"), ("=SUM(rg)", "14"), ("=ROWS(rg)", "4")];

#[test]
fn names_follow_rows_as_in_excel() {
    assert_edit(
        &CELLS,
        &READS,
        Edit::InsertRows(2, 1),
        &[("nm", "Sheet1!$A$4"), ("rg", "Sheet1!$A$3:$A$6")],
        ["3", "14", "4"],
    );
    assert_edit(
        &CELLS,
        &READS,
        Edit::InsertRows(3, 1),
        &[("nm", "Sheet1!$A$4"), ("rg", "Sheet1!$A$2:$A$6")],
        ["3", "14", "5"],
    );
    assert_edit(
        &CELLS,
        &READS,
        Edit::DeleteRows(2, 1),
        &[("nm", "Sheet1!$A$2"), ("rg", "Sheet1!$A$2:$A$4")],
        ["3", "12", "3"],
    );
    assert_edit(
        &CELLS,
        &READS,
        Edit::DeleteRows(2, 2),
        &[("nm", "Sheet1!#REF!"), ("rg", "Sheet1!$A$2:$A$3")],
        ["#REF!", "9", "2"],
    );
    assert_edit(
        &CELLS,
        &READS,
        Edit::DeleteRows(2, 4),
        &[("nm", "Sheet1!#REF!"), ("rg", "Sheet1!#REF!")],
        ["#REF!", "#REF!", "#REF!"],
    );
}

#[test]
fn names_follow_columns_as_they_follow_rows() {
    let names = [("nm", "=Sheet1!$C$2"), ("rg", "=Sheet1!$B$2:$E$2")];
    let reads = [("=nm", "200"), ("=SUM(rg)", "22220"), ("=COLUMNS(rg)", "4")];
    assert_edit(
        &names,
        &reads,
        Edit::InsertColumns(2, 1),
        &[("nm", "Sheet1!$D$2"), ("rg", "Sheet1!$C$2:$F$2")],
        ["200", "22220", "4"],
    );
    assert_edit(
        &names,
        &reads,
        Edit::InsertColumns(3, 1),
        &[("nm", "Sheet1!$D$2"), ("rg", "Sheet1!$B$2:$F$2")],
        ["200", "22220", "5"],
    );
    assert_edit(
        &names,
        &reads,
        Edit::DeleteColumns(2, 1),
        &[("nm", "Sheet1!$B$2"), ("rg", "Sheet1!$B$2:$D$2")],
        ["200", "22200", "3"],
    );
    assert_edit(
        &names,
        &reads,
        Edit::DeleteColumns(2, 2),
        &[("nm", "Sheet1!#REF!"), ("rg", "Sheet1!$B$2:$C$2")],
        ["#REF!", "22000", "2"],
    );
}

#[test]
fn whole_rows_and_columns_several_areas_and_formulas_follow_too() {
    let dir = tempfile::tempdir().unwrap();
    let names = [
        ("columns", "=Sheet1!$A:$B"),
        ("rows", "=Sheet1!$3:$4"),
        ("areas", "=Sheet1!$A$2:$B$3,Sheet1!$D$6"),
        ("calc", "=SUM(Sheet1!$A$2:$A$5)*2+Sheet1!$C$7"),
        ("relative", "=Sheet1!A3"),
        ("there", "=Sheet2!$A$3"),
    ];
    let mut book = opened(source(&names, &[]), &dir.path().join("names.xlsx"));
    let start = book.defined_names();
    let assert_names = |book: &Workbook, expected: [&str; 6]| {
        let found = names.map(|(name, _)| refers_to(book, name, None));
        assert_eq!(found, expected);
    };
    Edit::InsertRows(3, 2).apply(&mut book, DATA);
    assert_names(
        &book,
        [
            "Sheet1!$A:$B",
            "Sheet1!$5:$6",
            "Sheet1!$A$2:$B$5,Sheet1!$D$8",
            "SUM(Sheet1!$A$2:$A$7)*2+Sheet1!$C$9",
            // Not verified in Excel, so a relative reference stays as it is.
            "Sheet1!A3",
            "Sheet2!$A$3",
        ],
    );
    Edit::DeleteColumns(1, 1).apply(&mut book, DATA);
    assert_names(
        &book,
        [
            "Sheet1!$A:$A",
            "Sheet1!$5:$6",
            "Sheet1!$A$2:$A$5,Sheet1!$C$8",
            "SUM(#REF!)*2+Sheet1!$B$9",
            "Sheet1!A3",
            "Sheet2!$A$3",
        ],
    );
    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(book.defined_names(), start);
}

// What a name says around the cells stays as the file wrote it, also when it does not read
// as a formula here.
#[test]
fn only_the_lines_of_absolute_references_change_in_the_text_of_a_name() {
    let cases = [
        ("Sheet1!$A$3", "Sheet1!$A$5"),
        ("Sheet1!$A$2", "Sheet1!$A$2"),
        // Opening the file spells the sheet as its tab does.
        ("sheet1!$A$2:$B$4", "Sheet1!$A$2:$B$6"),
        // Opening the file writes the corners in order, before any edit.
        ("Sheet1!$A$4:$B$2", "Sheet1!$A$2:$B$6"),
        ("Sheet1!$A3", "Sheet1!$A3"),
        ("Sheet1!$A$3:$A9", "Sheet1!$A$3:$A9"),
        ("Other!$A$3", "Other!$A$3"),
        ("Sheet2!$A$3,Sheet1!$B$4", "Sheet2!$A$3,Sheet1!$B$6"),
        ("Sheet1!$A$3 Sheet1!$B$4", "Sheet1!$A$5 Sheet1!$B$6"),
        ("Sheet1!#REF!,Sheet1!$B$4", "Sheet1!#REF!,Sheet1!$B$6"),
        ("\"Sheet1!$A$3\"&Sheet1!$A$3", "\"Sheet1!$A$3\"&Sheet1!$A$5"),
        ("LOG10(Sheet1!$A$3)", "LOG10(Sheet1!$A$5)"),
        ("[1]Sheet1!$A$3", "[1]Sheet1!$A$3"),
        // Opening the file also drops quotes a sheet name does not need.
        ("'[1]Sheet1'!$A$3", "[1]Sheet1!$A$3"),
        ("Sheet2:Sheet1!$A$3", "Sheet2:Sheet1!$A$3"),
        ("Q1:Q4!$A$1", "Q1:Q4!$A$1"),
        ("SUM(Sheet1!$A$3,Q1:Q4!$A$3)", "SUM(Sheet1!$A$3,Q1:Q4!$A$3)"),
        (
            "Sheet1!$A$1:INDEX(Sheet1!$A:$A,COUNTA(Sheet1!$A:$A))",
            "Sheet1!$A$1:INDEX(Sheet1!$A:$A,COUNTA(Sheet1!$A:$A))",
        ),
        (
            "Sheet1!$A$3:INDEX(Sheet1!$A$3:$A$9,COUNTA(Sheet1!$A$3:$A$9))",
            "Sheet1!$A$5:INDEX(Sheet1!$A$5:$A$11,COUNTA(Sheet1!$A$5:$A$11))",
        ),
        ("Sheet1!$A$1:Sheet1!$B$4", "Sheet1!$A$1:Sheet1!$B$6"),
        (
            "OFFSET(Sheet1!$A$3,0,0,COUNTA('Sheet1'!$A:$A),1)",
            "OFFSET(Sheet1!$A$5,0,0,COUNTA(Sheet1!$A:$A),1)",
        ),
    ];
    let mut source = source(&[], &[]);
    for (index, (formula, _)) in cases.iter().enumerate() {
        source
            .define_name(format!("name_{index}"), &format!("={formula}"))
            .unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(source, &dir.path().join("names.xlsx"));
    let start = book.defined_names();
    Edit::InsertRows(3, 2).apply(&mut book, DATA);
    for (index, (before, after)) in cases.iter().enumerate() {
        let found = refers_to(&book, &format!("name_{index}"), None);
        assert_eq!(found, *after, "{before}");
    }
    book.undo().unwrap();
    assert_eq!(book.defined_names(), start);
}

#[test]
fn only_the_names_that_point_at_the_edited_sheet_move() {
    let dir = tempfile::tempdir().unwrap();
    let names = [
        ("Sheet1!local", "=Sheet1!$A$4"),
        ("Sheet2!local", "=Sheet2!$A$4"),
        ("Sheet2!across", "=Sheet1!$A$5"),
        ("nm", "=Sheet1!$A$3"),
    ];
    let mut book = opened(
        source(&names, &[("=nm", "3"), ("=across", "5")]),
        &dir.path().join("names.xlsx"),
    );
    let start = book.defined_names();
    Edit::InsertRows(1, 1).apply(&mut book, DATA);
    assert_eq!(refers_to(&book, "local", Some(DATA)), "Sheet1!$A$5");
    assert_eq!(refers_to(&book, "local", Some(OTHER)), "Sheet2!$A$4");
    assert_eq!(refers_to(&book, "across", Some(OTHER)), "Sheet1!$A$6");
    assert_eq!(refers_to(&book, "nm", None), "Sheet1!$A$4");
    assert_eq!(shown(&book)[..2], ["3", "5"]);
    book.undo().unwrap();
    assert_eq!(book.defined_names(), start);
    Edit::DeleteRows(1, 4).apply(&mut book, OTHER);
    assert_eq!(refers_to(&book, "local", Some(DATA)), "Sheet1!$A$4");
    assert_eq!(refers_to(&book, "local", Some(OTHER)), "Sheet2!#REF!");
    book.undo().unwrap();
    assert_eq!(book.defined_names(), start);
}

#[test]
fn a_cell_a_name_moved_to_recalculates_what_reads_the_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(source(&CELLS, &READS), &dir.path().join("names.xlsx"));
    Edit::InsertRows(3, 1).apply(&mut book, DATA);
    book.set_input(DATA, pos("A4"), "100").unwrap();
    assert_eq!(shown(&book), ["100", "111", "5"]);
    book.set_input(DATA, pos("A3"), "1000").unwrap();
    assert_eq!(shown(&book), ["100", "1111", "5"]);
    book.undo().unwrap();
    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(shown(&book), ["3", "14", "4"]);
    book.set_input(DATA, pos("A3"), "50").unwrap();
    assert_eq!(shown(&book), ["50", "61", "4"]);
}

// Excel keeps the sheet of an area that is gone, and what reads the name gives #REF!.
#[test]
fn a_lost_area_keeps_its_sheet_and_gives_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("names.xlsx");
    let names = [
        ("areas", "=Sheet1!$A$2:$B$3,Sheet1!$D$6"),
        ("calc", "=SUM(Sheet1!$A$2,Sheet1!$A$6)"),
        ("nm", "=Sheet1!$A$3"),
    ];
    let reads = [("=SUM(areas)", "0"), ("=nm", "3"), ("=nm+1", "4")];
    let mut book = opened(source(&names, &reads), &path);
    let start = book.defined_names();
    Edit::DeleteRows(2, 2).apply(&mut book, DATA);
    let assert_lost = |book: &Workbook| {
        assert_eq!(refers_to(book, "areas", None), "Sheet1!#REF!,Sheet1!$D$4");
        assert_eq!(refers_to(book, "calc", None), "SUM(#REF!,Sheet1!$A$4)");
        assert_eq!(refers_to(book, "nm", None), "Sheet1!#REF!");
        assert_eq!(shown(book), ["#REF!", "#REF!", "#REF!"]);
    };
    assert_lost(&book);
    assert_lost(&reopened(&book, &path, SaveTarget::Document));
    let copy = dir.path().join("copy.xlsx");
    assert_lost(&reopened(&book, &copy, SaveTarget::Copy));
    book.undo().unwrap();
    assert_eq!(book.defined_names(), start);
}

#[test]
fn a_renamed_sheet_is_renamed_in_names_that_do_not_parse() {
    let dir = tempfile::tempdir().unwrap();
    let names = [
        ("areas", "=Sheet1!$A$2,Sheet2!$A$2,Sheet1!$B$2"),
        ("nm", "=Sheet1!$A$3"),
    ];
    let mut book = opened(source(&names, &[]), &dir.path().join("names.xlsx"));
    Edit::DeleteRows(3, 1).apply(&mut book, DATA);
    book.rename_sheet(DATA, "My data").unwrap();
    assert_eq!(
        refers_to(&book, "areas", None),
        "'My data'!$A$2,Sheet2!$A$2,'My data'!$B$2"
    );
    assert_eq!(refers_to(&book, "nm", None), "'My data'!#REF!");
    book.undo().unwrap();
    assert_eq!(refers_to(&book, "nm", None), "Sheet1!#REF!");
    book.undo().unwrap();
    assert_eq!(refers_to(&book, "nm", None), "Sheet1!$A$3");
}

#[test]
fn names_follow_a_sheet_whose_name_has_a_sign() {
    let dir = tempfile::tempdir().unwrap();
    let names = [
        ("areas", "=Sheet1!$A$2,Sheet2!$A$2,Sheet1!$B$2"),
        ("nm", "=Sheet1!$A$3"),
    ];
    let mut book = opened(source(&names, &[]), &dir.path().join("names.xlsx"));
    let start = book.defined_names();
    book.rename_sheet(OTHER, "L").unwrap();
    book.rename_sheet(DATA, "P&L").unwrap();
    let renamed = "'P&L'!$A$2,L!$A$2,'P&L'!$B$2";
    assert_eq!(refers_to(&book, "areas", None), renamed);
    Edit::InsertRows(1, 1).apply(&mut book, OTHER);
    assert_eq!(
        refers_to(&book, "areas", None),
        "'P&L'!$A$2,L!$A$3,'P&L'!$B$2"
    );
    Edit::InsertRows(1, 1).apply(&mut book, DATA);
    let edited = book.defined_names();
    assert_eq!(
        refers_to(&book, "areas", None),
        "'P&L'!$A$3,L!$A$3,'P&L'!$B$3"
    );
    assert_eq!(refers_to(&book, "nm", None), "'P&L'!$A$4");
    let copy = reopened(&book, &dir.path().join("copy.xlsx"), SaveTarget::Copy);
    assert_eq!(copy.defined_names(), edited);
    for _ in 0..4 {
        book.undo().unwrap();
    }
    assert_eq!(book.defined_names(), start);
}

#[test]
fn a_name_of_a_deleted_sheet_keeps_its_text() {
    let dir = tempfile::tempdir().unwrap();
    let names = [("gone", "=#REF!$A$3:$D$20")];
    let mut book = opened(source(&names, &[]), &dir.path().join("names.xlsx"));
    let start = refers_to(&book, "gone", None);
    Edit::InsertRows(1, 1).apply(&mut book, DATA);
    assert_eq!(refers_to(&book, "gone", None), start);
}

#[test]
fn undoing_an_insert_does_not_shrink_a_name_that_reaches_the_last_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("names.xlsx");
    let names = [
        ("rows", "=Sheet1!$A$2:$A$1048576"),
        ("columns", "=Sheet1!$B$1:$XFD$1"),
    ];
    let mut book = opened(source(&names, &[]), &path);
    let start = book.defined_names();
    Edit::InsertRows(5, 1).apply(&mut book, DATA);
    Edit::InsertColumns(5, 1).apply(&mut book, DATA);
    assert_eq!(book.defined_names(), start);
    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(book.defined_names(), start);
    let saved = reopened(&book, &path, SaveTarget::Document);
    assert_eq!(saved.defined_names(), start);
}

fn with_workbook_part(path: &Path, change: impl Fn(&str) -> String) {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        entries.push((entry.name().to_string(), body));
    }
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, body) in entries {
        writer
            .start_file(name.as_str(), zip::write::FileOptions::default())
            .unwrap();
        if name == "xl/workbook.xml" {
            let text = change(&String::from_utf8(body).unwrap());
            writer.write_all(text.as_bytes()).unwrap();
        } else {
            writer.write_all(&body).unwrap();
        }
    }
    writer.finish().unwrap();
}

// A save cannot tell which names count there, so it writes the whole file, as for any other
// change of the names.
#[test]
fn a_moved_name_the_file_holds_in_alternate_content_is_saved_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("names.xlsx");
    source(&CELLS, &[]).save(&path).unwrap();
    with_workbook_part(&path, |text| {
        let markup = "http://schemas.openxmlformats.org/markup-compatibility/2006";
        text.replace(
            "<definedNames>",
            &format!(
                r#"<mc:AlternateContent xmlns:mc="{markup}"><mc:Choice Requires="x15"><definedNames>"#
            ),
        )
        .replace(
            "</definedNames>",
            "</definedNames></mc:Choice></mc:AlternateContent>",
        )
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    assert_eq!(refers_to(&book, "nm", None), "Sheet1!$A$3");
    Edit::InsertRows(1, 1).apply(&mut book, DATA);
    let saved = reopened(&book, &path, SaveTarget::Document);
    assert_eq!(refers_to(&saved, "nm", None), "Sheet1!$A$4");
}

fn names_of(book: &Workbook) -> Vec<DefinedName> {
    let mut names = book.defined_names();
    names.sort_by_key(|name| (name.name.clone(), name.scope.map(|sheet| sheet.0)));
    names
}

// The last sheet's note, picture and link are only in the file: a save that wrote the whole
// workbook again would lose them. A chart goes after any row edit on a sheet it may read, see
// `move_keeps_other_sheets.rs`.
#[test]
fn a_save_after_a_print_area_moved_keeps_what_only_the_file_holds() {
    const HELD: [&str; 2] = [
        "xl/worksheets/sheet3.xml",
        "xl/worksheets/_rels/sheet3.xml.rels",
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report.xlsx");
    let mut source = source(&CELLS, &READS);
    let data = source.worksheet_from_index(0).unwrap();
    data.set_print_area(1, 0, 4, 3).unwrap();
    data.set_repeat_rows(1, 1).unwrap();
    data.autofilter(1, 0, 6, 3).unwrap();
    let other = source.worksheet_from_index(1).unwrap();
    other.set_print_area(0, 0, 4, 3).unwrap();
    let held = source.add_worksheet();
    held.insert_note(0, 0, &Note::new("checked")).unwrap();
    let picture = Image::new_from_buffer(&PIXEL_PNG).unwrap();
    held.insert_image(2, 1, &picture).unwrap();
    held.write_url(6, 0, "https://example.com").unwrap();
    let mut book = opened(source, &path);
    let original = HELD.map(|name| part(&path, name).unwrap());

    Edit::InsertRows(1, 1).apply(&mut book, DATA);
    let area = refers_to(&book, "_xlnm.Print_Area", Some(DATA));
    assert_eq!(area, "Sheet1!$A$3:$D$6");
    let titles = refers_to(&book, "_xlnm.Print_Titles", Some(DATA));
    assert_eq!(titles, "Sheet1!$3:$3");
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();

    assert_eq!(HELD.map(|name| part(&path, name).unwrap()), original);
    let xml = part(&path, "xl/workbook.xml").unwrap();
    assert_eq!(xml.matches("_xlnm._FilterDatabase").count(), 1, "{xml}");
    for written in [
        r#"hidden="1">Sheet1!$A$3:$D$8<"#,
        r#"name="_xlnm.Print_Area" localSheetId="0">Sheet1!$A$3:$D$6<"#,
        r#"name="_xlnm.Print_Area" localSheetId="1">Sheet2!$A$1:$D$5<"#,
        r#"name="_xlnm.Print_Titles" localSheetId="0">Sheet1!$3:$3<"#,
        r#"name="nm">Sheet1!$A$4<"#,
        r#"name="rg">Sheet1!$A$3:$A$6<"#,
    ] {
        assert!(xml.contains(written), "{written} is not in {xml}");
    }
    assert_eq!(
        names_of(&open_xlsx(&path).unwrap().workbook),
        names_of(&book)
    );

    // The file now holds the moved names, so an undo is written into it again.
    book.undo().unwrap();
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    assert_eq!(HELD.map(|name| part(&path, name).unwrap()), original);
    let undone = open_xlsx(&path).unwrap().workbook;
    assert_eq!(names_of(&undone), names_of(&book));
    assert_eq!(refers_to(&undone, "nm", None), "Sheet1!$A$3");
}

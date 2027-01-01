// Spec: a formula with a reference over several sheets, which is not calculated here, shows and
// saves the value Excel stored, and the cells that read it calculate with that value.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use zenkai_engine::{
    Engine, HeaderRow, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ValueKind};

const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const PART_TYPE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
const DECLARATION: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

// Each of the first three has one number, in A1, and no formula reads the last one.
const SHEETS: [&str; 5] = ["Sheet1", "Sheet2", "My Sheet", "Total", "Notes"];
const NUMBERS: [u32; 3] = [1, 10, 100];
const TOTAL: SheetId = SheetId(3);
const NOTES: SheetId = SheetId(4);
const TOTAL_PART: &str = "xl/worksheets/sheet4.xml";

// The cells of Total with the formulas and the values Excel stored.
const TOTALS: [(&str, &str, &str); 8] = [
    ("A1", "SUM(Sheet1:Sheet2!A1)", "11"),
    ("A2", "A1*2", "22"),
    ("A3", "SUM('Sheet1:My Sheet'!A1)", "111"),
    ("A4", "A3*2", "222"),
    ("A5", "Twice", "22"),
    ("A6", "SUM(Span)", "111"),
    ("A7", "INDEX(Areas,1,1,2)", "8"),
    ("A8", "INDEX((D20,E20:E21),1,1,2)", "8"),
];
const NAMES: [(&str, &str); 3] = [
    ("Areas", "Total!$D$20,Total!$E$20:$E$21"),
    ("Span", "'Sheet1:My Sheet'!$A$1"),
    ("Twice", "SUM(Sheet1:Sheet2!$A$1)*2"),
];
const AREAS: &str = r#"<row r="20"><c r="D20"><v>7</v></c><c r="E20"><v>8</v></c></row>"#;

fn stored((cell, formula, value): (&str, &str, &str)) -> String {
    let formula = formula.replace('\'', "&apos;");
    format!(r#"<c r="{cell}"><f>{formula}</f><v>{value}</v></c>"#)
}

fn sheet_xml(dimension: &str, rows: &str) -> String {
    format!(
        r#"{DECLARATION}<worksheet xmlns="{MAIN}"><dimension ref="{dimension}"/><sheetData>{rows}</sheetData></worksheet>"#
    )
}

fn write_totals(path: &Path) {
    let totals: String = (1..)
        .zip(TOTALS)
        .map(|(row, total)| format!(r#"<row r="{row}">{}</row>"#, stored(total)))
        .collect();
    write_book(path, "A1:E20", &format!("{totals}{AREAS}"), &NAMES);
}

// With `rows` in the sheet Total.
fn write_book(path: &Path, dimension: &str, rows: &str, names: &[(&str, &str)]) {
    let parts = (1..=SHEETS.len()).map(|number| format!("worksheets/sheet{number}.xml"));
    let parts: Vec<String> = parts.collect();
    let relationships = |list: &str| {
        format!(
            r#"{DECLARATION}<Relationships xmlns="{PACKAGE}/relationships">{list}</Relationships>"#
        )
    };
    let relationship = |id: usize, kind: &str, target: &str| {
        format!(r#"<Relationship Id="rId{id}" Type="{RELATIONSHIPS}/{kind}" Target="{target}"/>"#)
    };
    let sheet_types: String = parts
        .iter()
        .map(|part| {
            format!(r#"<Override PartName="/xl/{part}" ContentType="{PART_TYPE}.worksheet+xml"/>"#)
        })
        .collect();
    let sheet_list: String = (1..)
        .zip(SHEETS)
        .map(|(id, name)| format!(r#"<sheet name="{name}" sheetId="{id}" r:id="rId{id}"/>"#))
        .collect();
    let sheet_relationships: String = (1..)
        .zip(&parts)
        .map(|(id, part)| relationship(id, "worksheet", part))
        .collect();
    let styles = relationship(SHEETS.len() + 1, "styles", "styles.xml");
    let names: String = names
        .iter()
        .map(|(name, formula)| format!(r#"<definedName name="{name}">{formula}</definedName>"#))
        .collect();
    let mut package = vec![
        (
            "[Content_Types].xml".to_string(),
            format!(
                r#"{DECLARATION}<Types xmlns="{PACKAGE}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{PART_TYPE}.sheet.main+xml"/>{sheet_types}<Override PartName="/xl/styles.xml" ContentType="{PART_TYPE}.styles+xml"/></Types>"#
            ),
        ),
        (
            "_rels/.rels".to_string(),
            relationships(&relationship(1, "officeDocument", "xl/workbook.xml")),
        ),
        (
            "xl/workbook.xml".to_string(),
            format!(
                r#"{DECLARATION}<workbook xmlns="{MAIN}" xmlns:r="{RELATIONSHIPS}"><sheets>{sheet_list}</sheets><definedNames>{names}</definedNames><calcPr calcId="191029"/></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels".to_string(),
            relationships(&format!("{sheet_relationships}{styles}")),
        ),
        (
            "xl/styles.xml".to_string(),
            format!(
                r#"{DECLARATION}<styleSheet xmlns="{MAIN}"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#
            ),
        ),
    ];
    let numbers = NUMBERS.map(|number| {
        let row = format!(r#"<row r="1"><c r="A1"><v>{number}</v></c></row>"#);
        sheet_xml("A1", &row)
    });
    let others = [sheet_xml(dimension, rows), sheet_xml("A1", "")];
    let sheets = numbers.into_iter().chain(others);
    package.extend(parts.iter().map(|part| format!("xl/{part}")).zip(sheets));
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in package {
        zip.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    std::fs::write(path, zip.finish().unwrap().into_inner()).unwrap();
}

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// The `@` that the app shows before INDEX is not in the file.
fn formula_at(book: &Workbook, sheet: SheetId, cell: &str) -> String {
    book.input(sheet, at(cell)).replace('@', "")
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    opened.workbook
}

fn part_of(path: &Path, name: &str) -> String {
    let file = std::fs::File::open(path).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut xml = String::new();
    let mut part = archive.by_name(name).unwrap();
    part.read_to_string(&mut xml).unwrap();
    xml.replace("&apos;", "'")
}

// Opens the file, does `edit`, saves it with `name` in the same folder and gives the saved file.
fn saved_as(
    folder: &Path,
    name: &str,
    target: SaveTarget,
    reader: XlsxReader,
    edit: impl FnOnce(&mut Workbook),
) -> PathBuf {
    let path = folder.join("totals.xlsx");
    write_totals(&path);
    let mut book = open(&path, reader);
    edit(&mut book);
    let saved = folder.join(name);
    save_xlsx(book.save_snapshot(&saved, target).unwrap()).unwrap();
    saved
}

fn assert_values_kept(path: &Path, reader: XlsxReader) {
    let part = part_of(path, TOTAL_PART);
    for total in TOTALS {
        let cell = stored(total).replace("&apos;", "'");
        assert!(part.contains(&cell), "{reader:?}: {cell} in {part}");
    }
    assert_values_shown(&open(path, reader), reader);
}

fn assert_values_shown(book: &Workbook, reader: XlsxReader) {
    for (cell, _, value) in TOTALS {
        let shown = book.cell(TOTAL, at(cell)).text;
        assert_eq!(shown, value, "{reader:?} {cell}");
    }
}

#[test]
fn the_text_of_references_over_several_sheets_is_saved_as_it_was() {
    for reader in READERS {
        for (name, target) in [
            ("totals.xlsx", SaveTarget::Document),
            ("totals.xlsm", SaveTarget::Document),
            ("recovery.xlsx", SaveTarget::Copy),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let saved = saved_as(folder.path(), name, target, reader, |_| {});
            let reopened = open(&saved, reader);
            for (cell, formula, _) in TOTALS {
                let text = formula_at(&reopened, TOTAL, cell);
                assert_eq!(text, format!("={formula}"), "{reader:?} {name} {cell}");
            }
        }
    }
}

#[test]
fn a_save_over_the_same_file_without_edits_keeps_their_values() {
    for reader in READERS {
        let folder = tempfile::tempdir().unwrap();
        let target = SaveTarget::Document;
        let saved = saved_as(folder.path(), "totals.xlsx", target, reader, |_| {});
        assert_values_kept(&saved, reader);
    }
}

#[test]
fn a_save_over_the_same_file_after_an_edit_beside_them_keeps_their_values() {
    for reader in READERS {
        let folder = tempfile::tempdir().unwrap();
        let target = SaveTarget::Document;
        let saved = saved_as(folder.path(), "totals.xlsx", target, reader, |book| {
            book.set_input(TOTAL, at("C1"), "5").unwrap();
        });
        assert_values_kept(&saved, reader);
    }
}

// Nothing of the file is copied into one of another kind.
#[test]
fn a_save_as_another_kind_of_file_keeps_their_values() {
    for reader in READERS {
        let folder = tempfile::tempdir().unwrap();
        let target = SaveTarget::Document;
        let saved = saved_as(folder.path(), "totals.xlsm", target, reader, |_| {});
        assert_values_kept(&saved, reader);
    }
}

#[test]
fn a_recovery_copy_keeps_their_values() {
    for reader in READERS {
        let folder = tempfile::tempdir().unwrap();
        let target = SaveTarget::Copy;
        let saved = saved_as(folder.path(), "recovery.xlsx", target, reader, |_| {});
        assert_values_kept(&saved, reader);
    }
}

// As with a function that is not known: the values of the file stay as they were.
#[test]
fn an_edit_of_a_cell_they_read_keeps_their_values() {
    for reader in READERS {
        let folder = tempfile::tempdir().unwrap();
        let target = SaveTarget::Document;
        let saved = saved_as(folder.path(), "totals.xlsx", target, reader, |book| {
            book.set_input(SheetId(1), at("A1"), "1000").unwrap();
            assert_values_shown(book, reader);
            book.undo().unwrap();
            assert_values_shown(book, reader);
            book.redo().unwrap();
            assert_values_shown(book, reader);
        });
        assert_values_kept(&saved, reader);
    }
}

#[test]
fn a_workbook_that_hibernates_keeps_their_values() {
    for reader in READERS {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("totals.xlsx");
        write_totals(&path);
        let mut book = open(&path, reader);
        book.set_input(TOTAL, at("A1"), "2").unwrap();
        assert_eq!(book.cell(TOTAL, at("A2")).text, "4");
        let dump = folder.path().join("dump");
        let kept = book.hibernate(&dump).unwrap();
        let mut woken = Workbook::wake(&dump, &kept).unwrap();
        woken.undo().unwrap();
        assert_values_shown(&woken, reader);
    }
}

#[test]
fn a_formula_typed_here_has_no_value_to_keep() {
    for reader in READERS {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("totals.xlsx");
        write_totals(&path);
        let mut book = open(&path, reader);
        for (cell, formula) in [
            ("A1", "=SUM(Sheet1:Sheet2!A2)"),
            ("A3", "=SUM('Sheet1:My Sheet'!A1)"),
            ("B1", "=SUM(Sheet1:Sheet2!A1)"),
        ] {
            book.set_input(TOTAL, at(cell), formula).unwrap();
            let shown = book.cell(TOTAL, at(cell));
            assert_eq!(shown.kind, ValueKind::Error, "{reader:?} {cell}");
            book.undo().unwrap();
        }
        assert_values_shown(&book, reader);
    }
}

// What the cells of Total and the names hold once Sheet1 is `First` and Sheet2 is `Bob's`.
const RENAMED_CELLS: [&str; 2] = [
    "<f>SUM('First:Bob''s'!A1)</f><v>11</v>",
    "<f>SUM('First:My Sheet'!A1)</f><v>111</v>",
];
const RENAMED_NAMES: [&str; 2] = [">'First:My Sheet'!$A$1<", ">SUM('First:Bob''s'!$A$1)*2<"];

#[test]
fn a_renamed_sheet_is_followed_in_every_way_of_saving() {
    for reader in READERS {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("totals.xlsx");
        write_totals(&path);
        let mut book = open(&path, reader);
        book.rename_sheet(SheetId(0), "First").unwrap();
        book.rename_sheet(SheetId(1), "Bob's").unwrap();
        assert_values_shown(&book, reader);

        let whole = folder.path().join("whole.xlsx");
        std::fs::write(&whole, book.to_xlsx().unwrap()).unwrap();
        let copy = folder.path().join("copy.xlsx");
        for (saved, target) in [(&copy, SaveTarget::Copy), (&path, SaveTarget::Document)] {
            save_xlsx(book.save_snapshot(saved, target).unwrap()).unwrap();
        }
        for saved in [&whole, &copy, &path] {
            let (cells, names) = (
                part_of(saved, TOTAL_PART),
                part_of(saved, "xl/workbook.xml"),
            );
            for cell in RENAMED_CELLS {
                assert!(cells.contains(cell), "{reader:?}: {cell} in {cells}");
            }
            for name in RENAMED_NAMES {
                assert!(names.contains(name), "{reader:?}: {name} in {names}");
            }
            assert_values_shown(&open(saved, reader), reader);
        }

        book.undo().unwrap();
        book.undo().unwrap();
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        assert_values_kept(&path, reader);
        let names = part_of(&path, "xl/workbook.xml");
        for (_, formula) in NAMES {
            assert!(names.contains(&format!(">{formula}<")), "{names}");
        }
    }
}

fn assert_total_shows(book: &Workbook, values: &[(&str, &str)], context: &str) {
    for (cell, value) in values {
        let shown = book.cell(TOTAL, at(cell)).text;
        assert_eq!(shown, *value, "{context} {cell}");
    }
}

#[test]
fn deleting_what_they_do_not_read_keeps_their_values() {
    type Deletion = fn(&mut Workbook);
    type Shown<'a> = &'a [(&'a str, &'a str)];
    let stay = TOTALS.map(|(cell, _, value)| (cell, value));
    // Without the rows of A3 and A4.
    let moved_up = [
        ("A1", "11"),
        ("A2", "22"),
        ("A3", "22"),
        ("A4", "111"),
        ("A5", "8"),
        ("A6", "8"),
    ];
    let deletions: [(&str, Deletion, Shown); 3] = [
        (
            "rows",
            |book| book.delete_rows(TOTAL, RowIdx::clamped(2), 2).unwrap(),
            &moved_up,
        ),
        (
            "a column",
            |book| book.delete_columns(TOTAL, ColIdx::clamped(1), 1).unwrap(),
            &stay,
        ),
        ("a sheet", |book| book.delete_sheet(NOTES).unwrap(), &stay),
    ];
    for reader in READERS {
        for (deleted, delete, left) in deletions {
            let context = format!("{reader:?}, without {deleted}:");
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("totals.xlsx");
            write_totals(&path);
            let mut book = open(&path, reader);
            delete(&mut book);
            assert_total_shows(&book, left, &context);
            book.undo().unwrap();
            assert_values_shown(&book, reader);
            book.redo().unwrap();
            assert_total_shows(&book, left, &context);
            save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
            assert_total_shows(&open(&path, reader), left, &context);
        }
    }
}

// What the formulas that were on row `read` of the file hold on row `row`, with their values. Only
// the last one is calculated here.
fn sums_of(read: u32, row: u32) -> [(String, String, u32); 4] {
    [
        ("B", format!("SUM(Sheet1:Sheet2!A{read})"), read * 10),
        (
            "C",
            format!("SUM('Sheet1:My Sheet'!A{read}:B$9)+A{row}"),
            read * 10 + 1,
        ),
        ("D", "SUM(Span)".to_string(), read * 10 + 2),
        ("E", format!("B{row}*2"), read * 20),
    ]
    .map(|(column, formula, value)| (format!("{column}{row}"), formula, value))
}

fn assert_sums_at(book: &Workbook, rows: &[(u32, u32)]) {
    for (read, row) in rows {
        for (cell, formula, value) in sums_of(*read, *row) {
            assert_eq!(book.input(TOTAL, at(&cell)), format!("={formula}"));
            assert_eq!(
                book.cell(TOTAL, at(&cell)).text,
                value.to_string(),
                "{cell}"
            );
        }
    }
}

// Each pair of `moved` is the row the formulas had in the file and the one `command` takes them to.
fn assert_rows_move_with_their_sums(
    keys: [u32; 3],
    command: impl Fn(&mut Workbook),
    moved: &[(u32, u32)],
) {
    let unmoved = [(2, 2), (3, 3), (4, 4)];
    let rows: String = (2..)
        .zip(keys)
        .map(|(row, key)| {
            let cells: String = sums_of(row, row)
                .iter()
                .map(|(cell, formula, value)| stored((cell, formula, &value.to_string())))
                .collect();
            format!(r#"<row r="{row}"><c r="A{row}"><v>{key}</v></c>{cells}</row>"#)
        })
        .collect();
    for reader in READERS {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sums.xlsx");
        write_book(&path, "A2:E4", &rows, &NAMES);
        let mut book = open(&path, reader);
        assert_sums_at(&book, &unmoved);
        command(&mut book);
        assert_sums_at(&book, moved);
        book.undo().unwrap();
        assert_sums_at(&book, &unmoved);
        book.redo().unwrap();
        assert_sums_at(&book, moved);
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        assert_sums_at(&open(&path, reader), moved);
    }
}

#[test]
fn a_sort_moves_them_with_their_values() {
    let range = Range::new(at("A2"), at("E4"));
    assert_rows_move_with_their_sums(
        [3, 2, 1],
        |book| {
            book.sort(TOTAL, range, ColIdx::clamped(0), false).unwrap();
        },
        &[(4, 2), (3, 3), (2, 4)],
    );
}

#[test]
fn removing_duplicates_moves_them_with_their_values() {
    let range = Range::new(at("A2"), at("E4"));
    assert_rows_move_with_their_sums(
        [1, 1, 2],
        |book| {
            book.remove_duplicate_rows(TOTAL, range, HeaderRow::Absent, &[ColIdx::clamped(0)])
                .unwrap();
        },
        &[(2, 2), (4, 3)],
    );
}

#[test]
fn a_name_that_loses_one_of_its_areas_loses_the_values_read_through_it() {
    type Deletion = fn(&mut Workbook);
    let deletions: [(&str, Deletion); 3] = [
        ("rows", |book| {
            book.delete_rows(TOTAL, RowIdx::clamped(19), 2).unwrap();
        }),
        ("a column", |book| {
            book.delete_columns(TOTAL, ColIdx::clamped(4), 1).unwrap();
        }),
        ("a sheet", |book| book.delete_sheet(NOTES).unwrap()),
    ];
    let names = [("Areas", "Notes!$B$1,Total!$E$20:$E$21")];
    let cells = [
        ("A1", "SUM(Sheet1:Sheet2!A1)", "11"),
        ("A2", "INDEX(Areas,1,1,2)", "8"),
        ("A3", "A2*2", "16"),
    ];
    let rows: String = (1..)
        .zip(cells)
        .map(|(row, cell)| format!(r#"<row r="{row}">{}</row>"#, stored(cell)))
        .collect();
    let as_opened = cells.map(|(cell, _, value)| (cell, value));
    let without_an_area = [
        ("A1", "11"),
        ("A2", "#REF!"),
        ("A3", "#REF!"),
        ("B1", "#REF!"),
    ];
    for reader in READERS {
        for (deleted, delete) in deletions {
            let context = format!("{reader:?}, without {deleted}:");
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("areas.xlsx");
            write_book(&path, "A1:E20", &format!("{rows}{AREAS}"), &names);
            let mut book = open(&path, reader);
            assert_total_shows(&book, &as_opened, &context);
            let assert_lost = |book: &Workbook| {
                assert_total_shows(book, &without_an_area, &context);
                let typed_before = book.cell(SheetId(0), at("B1")).text;
                assert_eq!(typed_before, "#REF!", "{context}");
            };

            delete(&mut book);
            // On a sheet before the one of the value that was kept, and after it on the same one.
            for sheet in [SheetId(0), TOTAL] {
                book.set_input(sheet, at("B1"), "=INDEX(Areas,1,1,1)")
                    .unwrap();
            }
            assert_lost(&book);
            for _ in 0..3 {
                book.undo().unwrap();
            }
            assert_total_shows(&book, &as_opened, &context);
            for _ in 0..3 {
                book.redo().unwrap();
            }
            assert_lost(&book);
            save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
            assert_lost(&open(&path, reader));
        }
    }
}

#[test]
fn cells_that_move_on_one_of_the_sheets_leave_them_as_they_are() {
    type Edit = fn(&mut Workbook, SheetId);
    let edits: [(&str, Edit); 5] = [
        ("insert a row", |book, sheet| {
            book.insert_rows(sheet, RowIdx::clamped(0), 1).unwrap();
        }),
        ("delete a row", |book, sheet| {
            book.delete_rows(sheet, RowIdx::clamped(0), 1).unwrap();
        }),
        ("insert a column", |book, sheet| {
            book.insert_columns(sheet, ColIdx::clamped(0), 1).unwrap();
        }),
        ("delete a column", |book, sheet| {
            book.delete_columns(sheet, ColIdx::clamped(0), 1).unwrap();
        }),
        ("cut the cell", |book, sheet| {
            let copied = book.copy(sheet, Range::new(at("A1"), at("A1"))).unwrap();
            book.paste(sheet, at("C5"), &copied, true).unwrap();
        }),
    ];
    for reader in READERS {
        for (name, edit) in edits {
            for sheet in [SheetId(0), SheetId(1), SheetId(2)] {
                let context = format!("{reader:?}, {name} on {sheet:?}");
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("totals.xlsx");
                write_totals(&path);
                let mut book = open(&path, reader);
                let assert_as_opened = |book: &Workbook| {
                    for (cell, formula, value) in TOTALS {
                        let input = formula_at(book, TOTAL, cell);
                        assert_eq!(input, format!("={formula}"), "{context}");
                        assert_eq!(book.cell(TOTAL, at(cell)).text, value, "{context} {cell}");
                    }
                };
                edit(&mut book, sheet);
                assert_as_opened(&book);
                book.undo().unwrap();
                assert_as_opened(&book);
                book.redo().unwrap();
                assert_as_opened(&book);
                save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
                assert_values_kept(&path, reader);
                let names = part_of(&path, "xl/workbook.xml");
                for (_, formula) in NAMES {
                    assert!(
                        names.contains(&format!(">{formula}<")),
                        "{context}: {names}"
                    );
                }
            }
        }
    }
}

#[test]
fn deleting_a_sheet_between_the_ends_leaves_them_as_they_are() {
    for reader in READERS {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("totals.xlsx");
        write_totals(&path);
        let mut book = open(&path, reader);
        book.move_sheet(NOTES, 1).unwrap();
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();

        let mut book = open(&path, reader);
        let assert_as_opened = |book: &Workbook, total: SheetId| {
            for (cell, formula, value) in TOTALS {
                let input = formula_at(book, total, cell);
                assert_eq!(input, format!("={formula}"), "{reader:?}");
                assert_eq!(book.cell(total, at(cell)).text, value, "{reader:?} {cell}");
            }
        };
        let total_after_notes = SheetId(4);
        assert_as_opened(&book, total_after_notes);
        book.delete_sheet(SheetId(1)).unwrap();
        assert_as_opened(&book, TOTAL);
        book.undo().unwrap();
        assert_as_opened(&book, total_after_notes);
        book.redo().unwrap();
        assert_as_opened(&book, TOTAL);
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
        assert_values_kept(&path, reader);
    }
}

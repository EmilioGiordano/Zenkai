// Excel refuses a whole file for one cell it does not take (#758). Whatever way a save writes
// a sheet, it holds none of what Excel refuses, and reopening gives back the same formulas and
// what Zenkai showed.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use proptest::prelude::*;
use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{
    Engine, EngineError, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx, open_xlsx_with,
    save_xlsx,
};
use zenkai_types::{CellPos, Range, RowIdx, SheetId};

#[path = "support/excel_refusals.rs"]
mod support;
use support::{external_links, part, refusals};

#[path = "excel_refusals/error_values.rs"]
mod error_values;
#[path = "excel_refusals/hostile_links.rs"]
mod hostile_links;
#[path = "excel_refusals/rich_errors.rs"]
mod rich_errors;

const MAIN: SheetId = SheetId(0);
const DATA: SheetId = SheetId(1);
const MAIN_PART: &str = "xl/worksheets/sheet1.xml";
const ROWS: u32 = 200;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(first: &str, last: &str) -> Range {
    Range::new(at(first), at(last))
}

// Written by another application, with every row tagged `spans`, which Zenkai never writes: a
// row that still has it was copied from this file.
fn base_file(path: &Path) {
    let mut book = Source::new();
    for (name, step) in [("Main", 1.0), ("Datos", 10.0)] {
        let sheet = book.add_worksheet().set_name(name).unwrap();
        for row in 0..ROWS {
            sheet
                .write_number(row, 0, f64::from(row + 1) * step)
                .unwrap();
        }
    }
    book.save(path).unwrap();
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

// As the app does: a save that cannot copy the rows it kept is made again, with the sheet whole.
fn save_as_the_app(book: &Workbook, path: &Path) {
    match save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()) {
        Err(EngineError::RowsNotCopied { .. }) => save(book, path),
        written => written.unwrap(),
    }
}

struct Saved {
    way: &'static str,
    book: Workbook,
    file: PathBuf,
}

// The same edits saved by each writer: the rows that changed in place, the changed sheet whole
// into the file, and every part.
fn saved_every_way(dir: &Path, edit: impl Fn(&mut Workbook)) -> Vec<Saved> {
    ["rows", "sheet", "package"]
        .into_iter()
        .map(|way| {
            let file = dir.join(format!("{way}.xlsx"));
            base_file(&file);
            let mut book = open_xlsx(&file).unwrap().workbook;
            edit(&mut book);
            match way {
                "rows" => save(&book, &file),
                "sheet" => {
                    book.set_frozen(MAIN, 1, 0).unwrap();
                    save(&book, &file);
                }
                _ => std::fs::write(&file, book.to_xlsx().unwrap()).unwrap(),
            }
            let copied = part(&file, MAIN_PART).contains("spans=");
            assert_eq!(copied, way == "rows", "{way}");
            Saved { way, book, file }
        })
        .collect()
}

fn shown(book: &Workbook) -> Vec<String> {
    let mut lines = Vec::new();
    for sheet in [MAIN, DATA] {
        for row in 1..=ROWS + 5 {
            for column in 'A'..='J' {
                let cell = at(&format!("{column}{row}"));
                let (input, view) = (book.input(sheet, cell), book.cell(sheet, cell));
                if !input.is_empty() || !view.text.is_empty() {
                    let number = view.number.map(f64::to_bits);
                    lines.push(format!(
                        "{sheet:?} {column}{row} {input} | {} | {number:?}",
                        view.text
                    ));
                }
            }
        }
    }
    lines
}

fn assert_same(expected: &Workbook, actual: &Workbook, context: &str) {
    let (expected, actual) = (shown(expected), shown(actual));
    let difference = expected.iter().zip(&actual).find(|(a, b)| a != b);
    assert_eq!(difference, None, "{context}");
    assert_eq!(expected.len(), actual.len(), "{context}");
}

fn assert_excel_takes(saved: &Saved) {
    let Saved { way, book, file } = saved;
    assert_eq!(refusals(file), Vec::<String>::new(), "{way}");
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let opened = open_xlsx_with(file, reader).unwrap();
        assert_eq!(opened.fallback, None, "{way}");
        assert_same(book, &opened.workbook, way);
    }
}

type Parts = Vec<(String, String)>;

fn edit_parts(file: &Path, edit: impl FnOnce(&mut Parts)) {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(file).unwrap()).unwrap();
    let mut parts: Parts = (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut text = String::new();
            std::io::Read::read_to_string(&mut entry, &mut text).unwrap();
            (entry.name().to_string(), text)
        })
        .collect();
    drop(archive);
    edit(&mut parts);
    let mut writer = zip::ZipWriter::new(std::fs::File::create(file).unwrap());
    for (name, text) in parts.iter().filter(|(name, _)| !name.ends_with('/')) {
        writer
            .start_file(name.as_str(), zip::write::FileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut writer, text.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
}

fn replace_part(file: &Path, name: &str, edit: impl FnOnce(String) -> String) {
    edit_parts(file, |parts| {
        let (_, text) = parts.iter_mut().find(|(part, _)| part == name).unwrap();
        *text = edit(std::mem::take(text));
    });
}

// The base file with `cells(row)` added at the end of each row of its first sheet.
fn file_with_cells(path: &Path, cells: impl Fn(u32) -> String) {
    base_file(path);
    replace_part(path, MAIN_PART, |sheet| {
        let mut rows = sheet.split("</row>");
        let mut out = rows.next().unwrap().to_string();
        for (row, rest) in (1..).zip(rows) {
            out.push_str(&cells(row));
            out.push_str("</row>");
            out.push_str(rest);
        }
        out
    });
}

// A file an earlier Zenkai saved is refused for a sheet nobody touches, so every save leaves
// it in order: with no edit, with one in a few rows, and with one on the other sheet.
fn assert_repaired(cells: impl Fn(u32) -> String, expected: &[(&str, &str, &str)]) {
    let edits: [(&str, Option<(SheetId, &str)>); 3] = [
        ("no edit", None),
        ("an edit in its rows", Some((MAIN, "C100"))),
        ("an edit elsewhere", Some((DATA, "C100"))),
    ];
    for (name, edit) in edits {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("old.xlsx");
        file_with_cells(&file, &cells);
        assert!(!refusals(&file).is_empty());
        let opened = open_xlsx(&file).unwrap();
        assert_eq!(opened.fallback, None);
        let mut book = opened.workbook;
        for (cell, input, text) in expected {
            assert_eq!(book.input(MAIN, at(cell)), *input, "{name} {cell}");
            assert_eq!(book.cell(MAIN, at(cell)).text, *text, "{name} {cell}");
        }
        if let Some((sheet, cell)) = edit {
            book.set_input(sheet, at(cell), "5").unwrap();
        }
        save(&book, &file);
        assert_excel_takes(&Saved {
            way: name,
            book,
            file,
        });
    }
}

#[test]
fn a_filled_formula_that_reads_another_sheet_is_written_in_full_in_each_cell() {
    let dir = tempfile::tempdir().unwrap();
    let saves = saved_every_way(dir.path(), |book| {
        book.set_input(MAIN, at("B1"), "=Datos!A1*2").unwrap();
        book.fill(MAIN, range("B1", "B10"), true).unwrap();
        book.set_input(MAIN, at("C1"), "=A1*2").unwrap();
        book.fill(MAIN, range("C1", "C10"), true).unwrap();
    });
    for saved in &saves {
        let sheet = part(&saved.file, MAIN_PART);
        for row in 1..=10 {
            let formula = format!("<f>Datos!A{row}*2</f>");
            assert!(sheet.contains(&formula), "{} {formula}", saved.way);
        }
        if saved.way != "rows" {
            let shared = r#"<f t="shared" ref="C1:C10" si="0">A1*2</f>"#;
            assert!(sheet.contains(shared), "{}", saved.way);
        }
        assert_excel_takes(saved);
    }
}

#[test]
fn formulas_moved_by_an_inserted_row_are_not_shared_when_they_read_another_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    let mut source = Source::new();
    let main = source.add_worksheet().set_name("Main").unwrap();
    for row in 0..40 {
        let formula = Formula::new(format!("=Datos!A{}*2", row + 1)).set_result("0");
        main.write_formula(row, 1, formula).unwrap();
    }
    source.add_worksheet().set_name("Datos").unwrap();
    source.save(&file).unwrap();
    let mut book = open_xlsx(&file).unwrap().workbook;
    book.insert_rows(MAIN, RowIdx::clamped(0), 1).unwrap();
    save(&book, &file);
    assert_eq!(book.input(MAIN, at("B2")), "=Datos!A1*2");
    assert_excel_takes(&Saved {
        way: "inserted row",
        book,
        file,
    });
}

#[test]
fn only_formulas_excel_shares_are_written_as_shared() {
    let cases = [
        ("=A1*2", true),
        ("=SUM(A$1:A1)", true),
        ("=#REF!+A1", true),
        ("=IF(A1>5,\"Datos!A1\",\"{1,2}\")", true),
        ("=XLOOKUP(A1,A$1:A$50,A$1:A$50)", true),
        ("=Main!A1*2", false),
        ("=SUM(Datos!A1:A3)", false),
        ("=IF(A1>5,-(Datos!A1+1),0)", false),
        ("=Missing!A1+1", false),
        ("=SUM('Main:Datos'!A1)", false),
        ("=[1]Datos!A1+1", false),
        ("=A1+SUM({1,2,3})", false),
        ("=SUM(A1:INDEX(A$1:A$50,3))", false),
        ("=SUM(OFFSET(A1,0,0):A5)", false),
        ("=LET(x,A1,x*2)", false),
        ("=MYFUNCTION(A1)", false),
    ];
    for (formula, shared) in cases {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("book.xlsx");
        base_file(&file);
        let mut book = open_xlsx(&file).unwrap().workbook;
        book.set_input(MAIN, at("C1"), formula).unwrap();
        book.fill(MAIN, range("C1", "C20"), true).unwrap();
        std::fs::write(&file, book.to_xlsx().unwrap()).unwrap();
        let sheet = part(&file, MAIN_PART);
        assert_eq!(sheet.contains("t=\"shared\""), shared, "{formula}");
        assert_eq!(refusals(&file), Vec::<String>::new(), "{formula}");
    }
}

#[test]
fn a_file_that_holds_a_shared_formula_of_another_sheet_is_read_right_and_saved_in_order() {
    let shared = |row: u32| match row {
        1 => r#"<c r="B1"><f t="shared" ref="B1:B200" si="0">Datos!A1*2</f><v>20</v></c>"#.into(),
        row => format!(
            r#"<c r="B{row}"><f t="shared" si="0"/><v>{}</v></c>"#,
            row * 20
        ),
    };
    let expected = [
        ("B1", "=Datos!A1*2", "20"),
        ("B2", "=Datos!A2*2", "40"),
        ("B200", "=Datos!A200*2", "4000"),
    ];
    assert_repaired(shared, &expected);
}

// Whether Excel itself shares it is not known, so the file is not said to be refused for it and
// its sheet stays as it was.
#[test]
fn a_shared_formula_that_names_no_sheet_leaves_an_untouched_sheet_as_it_is() {
    for formula in [
        "SUM(A$1:INDEX(A:A,ROW()))",
        "SUM(A1:INDEX(A$1:A$200,1))",
        "SUM(A$1:A1)*SUM({1})",
    ] {
        let shared = |row: u32| {
            let formula = match row {
                1 => format!(r#"<f t="shared" ref="B1:B200" si="0">{formula}</f>"#),
                _ => r#"<f t="shared" si="0"/>"#.to_string(),
            };
            let sum = row * (row + 1) / 2;
            format!(r#"<c r="B{row}">{formula}<v>{sum}</v></c>"#)
        };
        for edit in [None, Some("C100")] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("book.xlsx");
            file_with_cells(&file, shared);
            let sheet = part(&file, MAIN_PART);
            let mut book = open_xlsx(&file).unwrap().workbook;
            assert_eq!(book.cell(MAIN, at("B200")).text, "20100", "{formula}");
            if let Some(cell) = edit {
                book.set_input(DATA, at(cell), "5").unwrap();
            }
            save(&book, &file);
            assert_eq!(part(&file, MAIN_PART), sheet, "{formula} {edit:?}");
        }
    }
}

// Each formula shows one of the codes that are Zenkai's or newer than the file format: a circle,
// a function not implemented and a formula that does not parse.
fn type_own_codes(book: &mut Workbook) {
    for (cell, typed) in [
        ("C1", "=D1"),
        ("D1", "=C1"),
        ("C2", "=FORECAST.ETS(5,A1:A4,A1:A4)"),
        ("D2", "=C2+1"),
        ("C3", "=A1;A2"),
        ("D3", "=C3+2"),
        ("H2", "=FORECAST.ETS(5,A1:A4,A1:A4)+H3"),
        ("H3", "=H2"),
    ] {
        book.set_input(MAIN, at(cell), typed).unwrap();
    }
}

const OWN_CODES: [(&str, &str); 6] = [
    ("C1", "#CIRC!"),
    ("D1", "#CIRC!"),
    ("C2", "#N/IMPL!"),
    ("D2", "#N/IMPL!"),
    ("C3", "#ERROR!"),
    ("D3", "#ERROR!"),
];

#[test]
fn an_error_code_excel_does_not_have_is_saved_as_one_it_has_and_shown_again() {
    let dir = tempfile::tempdir().unwrap();
    for saved in saved_every_way(dir.path(), type_own_codes) {
        let sheet = part(&saved.file, MAIN_PART);
        for cell in [
            r#"<c r="C1"><f>D1</f><v>0</v></c>"#,
            r#"<c r="D2" t="e"><f>C2+1</f><v>#VALUE!</v></c>"#,
        ] {
            assert!(sheet.contains(cell), "{}: {cell}", saved.way);
        }
        for (cell, code) in OWN_CODES {
            let shown = saved.book.cell(MAIN, at(cell)).text;
            assert_eq!(shown, code, "{} {cell}", saved.way);
        }
        assert_excel_takes(&saved);
    }
}

// E1 is blocked by a value, F1 gives nothing, and G1 spills the codes of three cells.
#[test]
fn the_codes_of_arrays_and_of_the_cells_they_spill_into_are_saved_as_ones_excel_has() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    base_file(&file);
    let mut book = open_xlsx(&file).unwrap().workbook;
    type_own_codes(&mut book);
    for (cell, typed) in [
        ("E1", "=SEQUENCE(3)"),
        ("E2", "7"),
        ("F1", "=FILTER(A1:A3,A1:A3>100)"),
        ("G1", "=C1:C3"),
    ] {
        book.set_input(MAIN, at(cell), typed).unwrap();
    }
    for way in ["package", "rows", "sheet"] {
        match way {
            "rows" => book.set_input(MAIN, at("C100"), "5").unwrap(),
            "sheet" => book.set_frozen(MAIN, 1, 0).unwrap(),
            _ => {}
        }
        save(&book, &file);
        for (cell, code) in [
            ("E1", "#SPILL!"),
            ("F1", "#CALC!"),
            ("G1", "#CIRC!"),
            ("G2", "#N/IMPL!"),
            ("G3", "#ERROR!"),
        ] {
            assert_eq!(book.cell(MAIN, at(cell)).text, code, "{way} {cell}");
        }
        let sheet = part(&file, MAIN_PART);
        assert!(
            sheet.contains(r#"<c r="G2" t="e"><v>#VALUE!</v></c>"#),
            "{way}"
        );
        assert_eq!(refusals(&file), Vec::<String>::new(), "{way}");
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let reopened = open_xlsx_with(&file, reader).unwrap().workbook;
            assert_same(&book, &reopened, way);
        }
    }
}

// The engine keeps the value a file stores for a formula it cannot compute, so a code of its
// own saved as #VALUE! would come back as if Excel had computed it: the formula has no value.
#[test]
fn a_formula_zenkai_cannot_compute_is_saved_without_a_value() {
    let dir = tempfile::tempdir().unwrap();
    for Saved { way, file, .. } in saved_every_way(dir.path(), type_own_codes) {
        let sheet = part(&file, MAIN_PART);
        for cell in [
            r#"<c r="C2"><f>_xlfn.FORECAST.ETS(5,A1:A4,A1:A4)</f></c>"#,
            r#"<c r="C3"><f>A1;A2</f></c>"#,
            r#"<c r="H2"><f>_xlfn.FORECAST.ETS(5,A1:A4,A1:A4)+H3</f></c>"#,
        ] {
            assert!(sheet.contains(cell), "{way}: {cell} in {sheet:.3000}");
        }
    }
}

#[test]
fn a_file_that_holds_a_code_of_an_earlier_zenkai_is_saved_in_order() {
    for (written, formula, text) in [
        ("#CIRC!", "=B1", "#CIRC!"),
        ("#SPILL!", "=1/0", "#DIV/0!"),
        ("#CALC!", "=1/0", "#DIV/0!"),
        ("#ERROR!", "=A1;A2", "#ERROR!"),
        ("#N/IMPL!", "=1/0", "#DIV/0!"),
        ("#N/IMPL", "=1/0", "#DIV/0!"),
    ] {
        let cells = |row: u32| match row {
            1 => format!(
                r#"<c r="B1" t="e"><f>{}</f><v>{written}</v></c>"#,
                &formula[1..]
            ),
            _ => String::new(),
        };
        assert_repaired(cells, &[("B1", formula, text)]);
    }
}

const LONG_NUMBERS: [(&str, &str); 6] = [
    ("1E-307", "1E-307"),
    ("-9.99E+307", "-9.99E+307"),
    ("1.25E-300", "1.25E-300"),
    ("1E+21", "1E+21"),
    ("-0.00000125", "-1.25E-6"),
    ("5E-320", "5E-320"),
];
// Written as before: only what is long gets an exponent.
const PLAIN_NUMBERS: [&str; 7] = [
    "0",
    "0.1",
    "-1234.5",
    "0.30000000000000004",
    "0.00001",
    "1234567890123456",
    "100000000000000000000",
];

#[test]
fn a_number_is_saved_with_no_more_digits_than_excel_writes_and_read_back_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let numbers: Vec<(&str, &str)> = LONG_NUMBERS
        .into_iter()
        .chain(PLAIN_NUMBERS.map(|number| (number, number)))
        .collect();
    let file = dir.path().join("numbers.xlsx");
    let cells = |row: u32| {
        numbers
            .get(row as usize - 1)
            .map(|(number, _)| {
                format!(
                    r#"<c r="B{row}"><v>{number}</v></c><c r="C{row}"><f>B{row}</f><v>{number}</v></c>"#
                )
            })
            .unwrap_or_default()
    };
    for way in ["rows", "sheet", "package"] {
        file_with_cells(&file, cells);
        let mut book = open_xlsx(&file).unwrap().workbook;
        book.set_input(MAIN, at("E1"), "=B1:B13").unwrap();
        match way {
            "rows" => save(&book, &file),
            "sheet" => {
                book.set_frozen(MAIN, 1, 0).unwrap();
                save(&book, &file);
            }
            _ => std::fs::write(&file, book.to_xlsx().unwrap()).unwrap(),
        }
        let sheet = part(&file, MAIN_PART);
        for (row, (number, written)) in (1..).zip(&numbers) {
            let cell = format!(r#"<c r="B{row}"><v>{written}</v></c>"#);
            assert!(sheet.contains(&cell), "{way} {cell}");
            let exact = number.parse::<f64>().unwrap().to_bits();
            for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
                let reopened = open_xlsx_with(&file, reader).unwrap().workbook;
                for column in ["B", "C", "E"] {
                    let cell = at(&format!("{column}{row}"));
                    let read = reopened.cell(MAIN, cell).number.map(f64::to_bits);
                    assert_eq!(read, Some(exact), "{way} {column}{row} {number}");
                }
            }
        }
        assert_excel_takes(&Saved {
            way,
            book,
            file: file.clone(),
        });
    }
}

#[test]
fn a_file_that_holds_a_number_with_all_its_digits_is_saved_in_order() {
    let cells = |row: u32| match row {
        1 => format!(r#"<c r="B1"><v>{}</v></c>"#, 9.99e307),
        2 => format!(r#"<c r="B2"><f>1E-307</f><v>{}</v></c>"#, 1e-307),
        _ => String::new(),
    };
    assert_repaired(
        cells,
        &[("B1", "9.99e307", "9.99E+307"), ("B2", "=1e-307", "1E-307")],
    );
}

const CORE_PART: &str = "docProps/core.xml";

fn without_created(core: &str, instead: &str) -> String {
    let start = core.find("<dcterms:created").unwrap();
    let close = "</dcterms:created>";
    let end = core.find(close).unwrap() + close.len();
    format!("{}{instead}{}", &core[..start], &core[end..])
}

#[test]
fn a_workbook_without_a_creation_date_is_saved_without_one() {
    let empty = r#"<dcterms:created xsi:type="dcterms:W3CDTF"></dcterms:created>"#;
    // As other programs leave it, and as an earlier Zenkai saved it.
    for in_file in ["", empty] {
        for way in ["patch", "package"] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("book.xlsx");
            base_file(&file);
            replace_part(&file, CORE_PART, |core| without_created(&core, in_file));
            let mut book = open_xlsx(&file).unwrap().workbook;
            book.set_input(MAIN, at("C1"), "5").unwrap();
            match way {
                "patch" => save(&book, &file),
                _ => std::fs::write(&file, book.to_xlsx().unwrap()).unwrap(),
            }
            assert!(!part(&file, CORE_PART).contains("dcterms:created"), "{way}");
            assert_excel_takes(&Saved { way, book, file });
        }
    }
}

#[test]
fn a_creation_date_without_seconds_is_kept_as_it_is() {
    let created =
        r#"<dcterms:created xsi:type="dcterms:W3CDTF">2026-12-24T02:08+01:00</dcterms:created>"#;
    for way in ["patch", "package"] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("book.xlsx");
        base_file(&file);
        replace_part(&file, CORE_PART, |core| without_created(&core, created));
        let mut book = open_xlsx(&file).unwrap().workbook;
        book.set_input(MAIN, at("C1"), "5").unwrap();
        match way {
            "patch" => save(&book, &file),
            _ => std::fs::write(&file, book.to_xlsx().unwrap()).unwrap(),
        }
        assert!(part(&file, CORE_PART).contains(created), "{way}");
    }
}

#[test]
fn an_author_with_an_ampersand_does_not_break_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    base_file(&file);
    replace_part(&file, CORE_PART, |core| {
        core.replace("<dc:creator></dc:creator>", "<dc:creator/>")
            .replace("<dc:creator/>", "<dc:creator>A &amp; B</dc:creator>")
    });
    assert!(part(&file, CORE_PART).contains("A &amp; B"));
    let book = open_xlsx(&file).unwrap().workbook;
    std::fs::write(&file, book.to_xlsx().unwrap()).unwrap();
    assert!(part(&file, CORE_PART).contains("<dc:creator>A &amp; B</dc:creator>"));
    assert_eq!(refusals(&file), Vec::<String>::new());
}

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn link_xml(sheet: &str) -> String {
    format!(
        r#"<externalLink xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><externalBook xmlns:r="{RELATIONSHIPS}" r:id="rId1"><sheetNames><sheetName val="{sheet}"/></sheetNames><definedNames><definedName name="Externo" refersTo="='{sheet}'!$B$2"/></definedNames></externalBook></externalLink>"#
    )
}

fn link_rels(target: &str) -> String {
    format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{RELATIONSHIPS}/externalLinkPath" Target="{target}.xlsx" TargetMode="External"/></Relationships>"#
    )
}

const LINKED: [(&str, &str); 4] = [
    ("B1", "=[1]Precios!A1"),
    ("B2", "='[2]Otra hoja'!A1*2"),
    ("B3", "=[1]!Externo*2"),
    ("B4", "=SUM(Fuera)"),
];

// Links to two workbooks, the first in the second part, read by formulas and by a name.
fn linked_file(path: &Path) {
    base_file(path);
    edit_parts(path, |parts| {
        for (name, text) in parts.iter_mut() {
            match name.as_str() {
                "xl/workbook.xml" => {
                    *text = text.replace(
                        "</sheets>",
                        "</sheets><externalReferences><externalReference r:id=\"rId92\"/><externalReference r:id=\"rId91\"/></externalReferences><definedNames><definedName name=\"Fuera\">[1]Precios!$A$1:$A$3</definedName></definedNames>",
                    );
                }
                "xl/_rels/workbook.xml.rels" => {
                    let links: String = (1..3)
                        .map(|n| {
                            format!(
                                r#"<Relationship Id="rId9{n}" Type="{RELATIONSHIPS}/externalLink" Target="externalLinks/externalLink{n}.xml"/>"#
                            )
                        })
                        .collect();
                    *text = text.replace("</Relationships>", &format!("{links}</Relationships>"));
                }
                "[Content_Types].xml" => {
                    let types: String = (1..3)
                        .map(|n| {
                            format!(
                                r#"<Override PartName="/xl/externalLinks/externalLink{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml"/>"#
                            )
                        })
                        .collect();
                    *text = text.replace("</Types>", &format!("{types}</Types>"));
                }
                MAIN_PART => {
                    for (cell, formula) in LINKED {
                        let row = &cell[1..];
                        let formula = &formula[1..];
                        let end =
                            format!("</c></row><row r=\"{}\"", row.parse::<u32>().unwrap() + 1);
                        assert!(text.contains(&end));
                        *text = text.replace(
                            &end,
                            &format!("</c><c r=\"{cell}\"><f>{formula}</f><v>1</v>{end}"),
                        );
                    }
                }
                _ => {}
            }
        }
        for (n, sheet) in [(1, "Otra hoja"), (2, "Precios")] {
            parts.push((
                format!("xl/externalLinks/externalLink{n}.xml"),
                link_xml(sheet),
            ));
            parts.push((
                format!("xl/externalLinks/_rels/externalLink{n}.xml.rels"),
                link_rels(sheet),
            ));
        }
    });
}

fn assert_linked(file: &Path, way: &str) {
    assert_eq!(refusals(file), Vec::<String>::new(), "{way}");
    let linked: Vec<(String, String)> = external_links(file);
    let expected = ["Precios", "Otra hoja"].map(|sheet| (link_xml(sheet), link_rels(sheet)));
    assert_eq!(linked, expected, "{way}");
    let workbook = part(file, "xl/workbook.xml");
    assert!(workbook.contains("[1]Precios"), "{way}: {workbook}");
}

#[test]
fn links_to_other_workbooks_go_with_every_save() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("linked.xlsx");
    for way in [
        "edit",
        "inserted row",
        "copy with a text",
        "every part",
        "package",
        "saved twice",
    ] {
        linked_file(&file);
        let mut book = open_xlsx(&file).unwrap().workbook;
        for (cell, formula) in LINKED {
            assert_eq!(book.input(MAIN, at(cell)), formula);
        }
        // Another kind of file makes the save write every part.
        let target = dir.path().join(match way {
            "every part" => "copy.xlsm",
            _ => "copy.xlsx",
        });
        match way {
            "edit" => book.set_input(MAIN, at("D1"), "5").unwrap(),
            _ => book.insert_rows(MAIN, RowIdx::clamped(0), 1).unwrap(),
        }
        if way == "package" {
            std::fs::write(&target, book.to_xlsx().unwrap()).unwrap();
        } else {
            match way {
                "edit" | "inserted row" | "every part" => {}
                _ => book.set_input(MAIN, at("D1"), "texto").unwrap(),
            }
            let snapshot = book.save_snapshot(&target, SaveTarget::Document).unwrap();
            assert_eq!(snapshot.dropped(), [], "{way}");
            assert_eq!(snapshot.kept(), [Unsupported::ExternalLinks], "{way}");
            save_xlsx(snapshot).unwrap();
        }
        if way == "saved twice" {
            book.set_input(MAIN, at("D2"), "7").unwrap();
            save(&book, &target);
            let added = book.add_sheet().unwrap();
            save(&book, &target);
            book.hide_sheet(added).unwrap();
            save(&book, &target);
        }
        assert_linked(&target, way);
        assert_excel_takes(&Saved {
            way,
            book,
            file: target.clone(),
        });
        let mut reopened = open_xlsx(&target).unwrap().workbook;
        reopened.set_input(DATA, at("D1"), "otro").unwrap();
        let target = dir.path().join("again.xlsx");
        std::fs::write(&target, reopened.to_xlsx().unwrap()).unwrap();
        assert_linked(&target, way);
    }
}

// Excel stores a workbook it was given no path for as a link of its own.
#[test]
fn a_formula_that_names_a_link_the_file_does_not_have_gets_one() {
    let dir = tempfile::tempdir().unwrap();
    let saves = saved_every_way(dir.path(), |book| {
        book.set_input(MAIN, at("C1"), "=[2]Datos!A1+1").unwrap();
        book.set_input(MAIN, at("C2"), "=SUM('[2]Otra ''hoja'!A1:B2)")
            .unwrap();
        book.set_input(MAIN, at("C3"), "=\"[7]Datos!A1\"").unwrap();
    });
    for saved in &saves {
        assert_eq!(external_links(&saved.file).len(), 2, "{}", saved.way);
        let (link, _) = &external_links(&saved.file)[1];
        assert!(link.contains("<sheetName val=\"Datos\"/>"), "{link}");
        assert!(link.contains("Otra 'hoja"), "{link}");
        assert_excel_takes(saved);
    }
}

#[test]
fn a_copy_an_earlier_zenkai_saved_without_its_links_is_saved_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("linked.xlsx");
    linked_file(&file);
    let book = open_xlsx(&file).unwrap().workbook;
    std::fs::write(&file, book.to_xlsx().unwrap()).unwrap();
    edit_parts(&file, |parts| {
        parts.retain(|(name, _)| !name.starts_with("xl/externalLinks/"));
        for (_, text) in parts.iter_mut() {
            for (open, close) in [
                ("<externalReferences", "</externalReferences>"),
                ("<Relationship xmlns", "/>"),
                ("<Override xmlns", "/>"),
            ] {
                while let Some(start) = text.find(open) {
                    let end = start + text[start..].find(close).unwrap() + close.len();
                    text.replace_range(start..end, "");
                }
            }
        }
    });
    assert!(!refusals(&file).is_empty());
    let mut book = open_xlsx(&file).unwrap().workbook;
    book.set_input(DATA, at("C1"), "5").unwrap();
    save(&book, &file);
    assert_excel_takes(&Saved {
        way: "old copy",
        book,
        file,
    });
}

#[derive(Clone, Debug)]
enum Edit {
    Fill {
        column: char,
        row: u32,
        rows: u32,
        formula: String,
    },
    InsertRow(i64),
    DeleteRow(i64),
    Save,
}

// Every formula reads only column A and the other sheet, so no edit makes a circle, whose
// codes depend on where the evaluation starts.
fn formula() -> impl Strategy<Value = String> {
    let operand = prop_oneof![
        4 => (1..60u32).prop_map(|row| format!("A{row}")),
        2 => (1..60u32).prop_map(|row| format!("Datos!A{row}")),
        1 => (1..60u32).prop_map(|row| format!("Datos!$A${row}")),
        1 => (1..60u32).prop_map(|row| format!("Main!A{row}")),
        1 => (1..60u32).prop_map(|row| format!("SUM(Datos!A1:A{row})")),
        1 => (1..60u32).prop_map(|row| format!("SUM(A{row}:INDEX(A$1:A$50,3))")),
        1 => Just("SUM({1,2,3})".to_string()),
        1 => Just("1E-300".to_string()),
        1 => Just("9.99E+300".to_string()),
        1 => Just("#REF!".to_string()),
        1 => Just("FORECAST.ETS(5,A1:A4,A1:A4)".to_string()),
        1 => Just("UNKNOWN(A1)".to_string()),
        1 => Just("LEN(\"Datos!A1\")".to_string()),
    ];
    let joined = prop::collection::vec(operand, 1..4).prop_map(|parts| parts.join("*"));
    prop_oneof![
        12 => joined.prop_map(|formula| format!("={formula}")),
        1 => Just("=A1;A2".to_string()),
        1 => Just("=FILTER(A1:A3,A1:A3<0)".to_string()),
        1 => Just("=SEQUENCE(4)*1E-300".to_string()),
        1 => Just("-1.2345678901234567E-300".to_string()),
    ]
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        6 => (prop::char::range('B', 'H'), 1..100u32, 1..40u32, formula()).prop_map(
            |(column, row, rows, formula)| Edit::Fill { column, row, rows, formula }
        ),
        1 => (0..100i64).prop_map(Edit::InsertRow),
        1 => (0..100i64).prop_map(Edit::DeleteRow),
        2 => Just(Edit::Save),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn no_save_after_random_edits_holds_what_excel_refuses(
        edits in prop::collection::vec(edit(), 1..12),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("book.xlsx");
        base_file(&file);
        let mut book = open_xlsx(&file).unwrap().workbook;
        for edit in edits.into_iter().chain([Edit::Save]) {
            match edit {
                Edit::Fill { column, row, rows, formula } => {
                    let first = format!("{column}{row}");
                    // A cell of a spill refuses the edit, as any part of an array does.
                    if book.set_input(MAIN, at(&first), &formula).is_ok() && rows > 1 {
                        let last = format!("{column}{}", row + rows - 1);
                        let _refused_over_an_array = book.fill(MAIN, range(&first, &last), true);
                    }
                }
                Edit::InsertRow(row) => {
                    let _refused_inside_an_array = book.insert_rows(MAIN, RowIdx::clamped(row), 1);
                }
                Edit::DeleteRow(row) => {
                    let _refused_inside_an_array = book.delete_rows(MAIN, RowIdx::clamped(row), 1);
                }
                Edit::Save => {
                    save_as_the_app(&book, &file);
                    prop_assert_eq!(refusals(&file), Vec::<String>::new());
                }
            }
        }
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let reopened = open_xlsx_with(&file, reader).unwrap().workbook;
            assert_same(&book, &reopened, "random edits");
        }
    }
}

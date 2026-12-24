// Excel refuses a whole file for one cell it does not take (#758). Whatever way a save writes
// a sheet, it holds none of what Excel refuses, and reopening gives back the same formulas and
// what Zenkai showed.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, Range, RowIdx, SheetId};

#[path = "support/excel_refusals.rs"]
mod support;
use support::{part, refusals};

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
            r#"<c r="C1" t="e"><f>D1</f><v>#VALUE!</v></c>"#,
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

#[test]
fn an_error_that_is_not_a_formula_is_saved_as_one_excel_has() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("old.xlsx");
    file_with_cells(&file, |row| match row {
        1 => r##"<c r="B1" t="e"><v>#CIRC!</v></c>"##.to_string(),
        _ => String::new(),
    });
    let book = open_xlsx(&file).unwrap().workbook;
    assert_eq!(book.cell(MAIN, at("B1")).text, "#CIRC!");
    save(&book, &file);
    assert!(part(&file, MAIN_PART).contains(r##"<c r="B1" t="e"><v>#VALUE!</v></c>"##));
    assert_eq!(refusals(&file), Vec::<String>::new());
}

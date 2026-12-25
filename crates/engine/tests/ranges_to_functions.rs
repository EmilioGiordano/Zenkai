// Spec: a range that starts with a cell written with its sheet or with `$` can end in a
// function, a name or a cell of the same sheet (#776, #788). It is calculated on open, follows
// edits, and is saved as it was.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, Range, RowIdx, SheetId};

const DATA: SheetId = SheetId(0);
const USES: SheetId = SheetId(1);

const NAMES: &[(&str, &str)] = &[
    ("last", "=Data!$B$4"),
    ("filled", "=Data!$A$1:INDEX(Data!$A:$A,COUNTA(Data!$A:$A))"),
    // Read from A8, its first cell is D8.
    ("onwards", "=Uses!D1:INDEX(Uses!$D:$D,2)"),
];

// Each formula of column A of Uses with its value.
const FORMULAS: [(&str, &str); 8] = [
    ("=SUM(Data!B1:INDEX(Data!B:B,3))", "60"),
    ("=SUM(Data!$B$1:OFFSET(Data!$B$1,2,0))", "60"),
    ("=SUM(D$1:INDEX(D:D,ROW()))", "6"),
    ("=SUM($D$1:INDEX(D:D,5))", "15"),
    ("=ROWS(Data!B1:last)", "4"),
    ("=SUM(filled)", "15"),
    ("=SUM(Data!B1:Data!B2)", "30"),
    ("=SUM(onwards)", "35"),
];

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// Data holds 1 to 5 in column A and ten times that in B, and column D of Uses 1 to 8. The file
// stores `stored`, or the value of each formula, as what they gave.
fn write_source(path: &Path, stored: Option<&str>) {
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    for row in 0..5u32 {
        let number = f64::from(row + 1);
        data.write_number(row, 0, number).unwrap();
        data.write_number(row, 1, number * 10.0).unwrap();
    }
    let uses = source.add_worksheet().set_name("Uses").unwrap();
    for (row, (formula, value)) in (0..).zip(FORMULAS) {
        uses.write_number(row, 3, f64::from(row + 1)).unwrap();
        let formula = Formula::new(formula).set_result(stored.unwrap_or(value));
        uses.write_formula(row, 0, formula).unwrap();
    }
    for (name, formula) in NAMES {
        source.define_name(*name, formula).unwrap();
    }
    source.save(path).unwrap();
}

fn sheet_named(book: &Workbook, name: &str) -> SheetId {
    let sheets = book.sheets();
    sheets.iter().find(|sheet| sheet.name == name).unwrap().id
}

fn cells() -> impl Iterator<Item = CellPos> {
    (1..=FORMULAS.len()).map(|row| pos(&format!("A{row}")))
}

fn inputs(book: &Workbook) -> Vec<String> {
    let uses = sheet_named(book, "Uses");
    cells().map(|cell| book.input(uses, cell)).collect()
}

fn values(book: &Workbook) -> Vec<String> {
    let uses = sheet_named(book, "Uses");
    cells().map(|cell| book.cell(uses, cell).text).collect()
}

fn names(book: &Workbook) -> Vec<(String, String)> {
    let names = book.defined_names().into_iter();
    let mut names: Vec<_> = names.map(|name| (name.name, name.refers_to)).collect();
    names.sort();
    names
}

fn reopened(book: &Workbook, path: &Path, target: SaveTarget) -> Workbook {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    let mut entry = archive.by_name(name).unwrap();
    entry.read_to_string(&mut text).unwrap();
    text
}

#[test]
fn a_file_calculates_them_and_they_follow_edits() {
    let written = FORMULAS.map(|(formula, _)| formula);
    let start = FORMULAS.map(|(_, value)| value);
    let changed = ["140", "140", "6", "15", "4", "15", "110", "35"];
    let dir = tempfile::tempdir().unwrap();
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let path = dir.path().join("book.xlsx");
        write_source(&path, Some("999"));
        let opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        let mut book = opened.workbook;
        assert_eq!(inputs(&book), written, "{reader:?}");
        assert_eq!(values(&book), start, "{reader:?}");

        book.set_input(DATA, pos("B2"), "100").unwrap();
        assert_eq!(values(&book), changed, "{reader:?}");
        book.undo().unwrap();
        assert_eq!(values(&book), start, "{reader:?}");
        book.redo().unwrap();
        let saved = reopened(&book, &path, SaveTarget::Document);
        assert_eq!(values(&saved), changed, "{reader:?}");
        assert_eq!(inputs(&saved), written, "{reader:?}");
        assert_eq!(names(&saved), names(&book));
    }
}

#[test]
fn a_save_without_edits_keeps_each_formula_with_its_value() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    write_source(&path, None);
    let book = open_xlsx(&path).unwrap().workbook;
    let package = dir.path().join("package.xlsx");
    std::fs::write(&package, book.to_xlsx().unwrap()).unwrap();
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    for saved in [&path, &package] {
        let sheet = part(saved, "xl/worksheets/sheet2.xml");
        for (formula, value) in FORMULAS {
            let cell = format!("<f>{}</f><v>{value}</v>", &formula[1..]);
            assert!(sheet.contains(&cell), "{cell} in {sheet:.3000}");
        }
        let workbook = part(saved, "xl/workbook.xml");
        for (_, formula) in NAMES {
            assert!(
                workbook.contains(&format!(">{}<", &formula[1..])),
                "{formula}"
            );
        }
    }
}

#[test]
fn both_sides_follow_rows_columns_and_sheets() {
    type Edit = fn(&mut Workbook);
    type Expected = (&'static str, Edit, [&'static str; 3], [&'static str; 8]);
    let edits: [Expected; 6] = [
        (
            "insert a row",
            |book| book.insert_rows(DATA, RowIdx::new(0).unwrap(), 1).unwrap(),
            [
                "=SUM(Data!B2:INDEX(Data!B:B,3))",
                "=SUM(Data!$B$2:OFFSET(Data!$B$2,2,0))",
                "=SUM(Data!B2:Data!B3)",
            ],
            ["30", "60", "6", "15", "4", "10", "30", "35"],
        ),
        (
            "delete the first row",
            |book| book.delete_rows(DATA, RowIdx::new(0).unwrap(), 1).unwrap(),
            [
                "=SUM(#REF!:INDEX(Data!B:B,3))",
                "=SUM(#REF!:OFFSET(#REF!,2,0))",
                "=SUM(#REF!:Data!B1)",
            ],
            ["#REF!", "#REF!", "6", "15", "#REF!", "#REF!", "#REF!", "35"],
        ),
        (
            "insert a column",
            |book| book.insert_columns(DATA, pos("A1").col, 1).unwrap(),
            [
                "=SUM(Data!C1:INDEX(Data!C:C,3))",
                "=SUM(Data!$C$1:OFFSET(Data!$C$1,2,0))",
                "=SUM(Data!C1:Data!C2)",
            ],
            FORMULAS.map(|(_, value)| value),
        ),
        (
            "rename the sheet",
            |book| book.rename_sheet(DATA, "My data").unwrap(),
            [
                "=SUM('My data'!B1:INDEX('My data'!B:B,3))",
                "=SUM('My data'!$B$1:OFFSET('My data'!$B$1,2,0))",
                "=SUM('My data'!B1:'My data'!B2)",
            ],
            FORMULAS.map(|(_, value)| value),
        ),
        (
            "move the sheet",
            |book| book.move_sheet(DATA, 1).unwrap(),
            [FORMULAS[0].0, FORMULAS[1].0, FORMULAS[6].0],
            FORMULAS.map(|(_, value)| value),
        ),
        (
            "delete the sheet",
            |book| book.delete_sheet(DATA).unwrap(),
            [
                "=SUM(#REF!:INDEX(#REF!,3))",
                "=SUM(#REF!:OFFSET(#REF!,2,0))",
                "=SUM(#REF!:#REF!)",
            ],
            ["#REF!", "#REF!", "6", "15", "#REF!", "#REF!", "#REF!", "35"],
        ),
    ];
    for (what, edit, formulas, expected) in edits {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        write_source(&path, None);
        let mut book = open_xlsx(&path).unwrap().workbook;
        let start = (names(&book), inputs(&book), values(&book));
        edit(&mut book);
        let after = inputs(&book);
        assert_eq!([&after[0], &after[1], &after[6]], formulas, "{what}");
        assert_eq!(values(&book), expected, "{what}");
        let copy = reopened(&book, &dir.path().join("copy.xlsx"), SaveTarget::Copy);
        assert_eq!(inputs(&copy), after, "{what}, saved");
        assert_eq!(values(&copy), expected, "{what}, saved");
        book.undo().unwrap();
        let undone = (names(&book), inputs(&book), values(&book));
        assert_eq!(undone, start, "{what}, undone");
        book.redo().unwrap();
        assert_eq!(inputs(&book), after, "{what}, redone");
        assert_eq!(values(&book), expected, "{what}, redone");
    }
}

#[test]
fn both_sides_name_their_sheet_once_the_formula_is_cut_to_another() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    write_source(&path, None);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let copied = book.copy(USES, Range::new(pos("A4"), pos("A4"))).unwrap();
    book.paste(DATA, pos("F1"), &copied, true).unwrap();
    let moved = "=SUM(Uses!$D$1:INDEX(Uses!D:D,5))";
    assert_eq!(book.input(DATA, pos("F1")), moved);
    assert_eq!(book.cell(DATA, pos("F1")).text, "15");
    let saved = reopened(&book, &path, SaveTarget::Document);
    assert_eq!(saved.input(DATA, pos("F1")), moved);
    assert_eq!(saved.cell(DATA, pos("F1")).text, "15");
}

const FILLED_ROWS: u32 = 300;

fn running_totals(book: &Workbook) -> Vec<[String; 2]> {
    (1..=FILLED_ROWS)
        .map(|row| ["B", "C"].map(|column| book.cell(DATA, pos(&format!("{column}{row}"))).text))
        .collect()
}

#[test]
fn a_filled_column_of_running_totals_follows_each_edit() {
    let mut book = Workbook::new_empty().unwrap();
    let ones = vec![vec!["1".to_string()]; FILLED_ROWS as usize];
    book.set_inputs(DATA, pos("A1"), &ones).unwrap();
    for (cell, formula) in [
        ("B1", "=SUM(A$1:INDEX(A:A,ROW()))"),
        ("C1", "=SUM(Sheet1!$A$1:INDEX(Sheet1!$A:$A,ROW()))"),
    ] {
        book.set_input(DATA, pos(cell), formula).unwrap();
    }
    let area = Range::new(pos("B1"), pos(&format!("C{FILLED_ROWS}")));
    book.fill(DATA, area, true).unwrap();
    let totals = |added: u32, from: u32| -> Vec<[String; 2]> {
        (1..=FILLED_ROWS)
            .map(|row| {
                let total = if row >= from { row + added } else { row };
                [total.to_string(), total.to_string()]
            })
            .collect()
    };
    assert_eq!(running_totals(&book), totals(0, 1));
    book.set_input(DATA, pos("A200"), "11").unwrap();
    assert_eq!(running_totals(&book), totals(10, 200));

    let dir = tempfile::tempdir().unwrap();
    let copy = reopened(&book, &dir.path().join("copy.xlsx"), SaveTarget::Copy);
    assert_eq!(running_totals(&copy), totals(10, 200));
    let last = pos(&format!("B{FILLED_ROWS}"));
    assert_eq!(copy.input(DATA, last), "=SUM(A$1:INDEX(A:A,ROW()))");
    book.undo().unwrap();
    assert_eq!(running_totals(&book), totals(0, 1));
}

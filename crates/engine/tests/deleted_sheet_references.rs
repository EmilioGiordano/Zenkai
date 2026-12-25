// Spec: deleting a sheet turns the references to it into #REF! for good, as in Excel 2021, in
// cells, names and conditional formats, on screen and in the file. No sheet made or renamed
// later is read in its place, and undo gives back exactly what there was.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{
    Chart, ChartType, ConditionalFormatFormula, DataValidation, Format, Formula, Workbook as Source,
};
use zenkai_engine::{
    Engine, EngineError, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx, open_xlsx_with,
    save_xlsx,
};
use zenkai_types::{CellPos, DefinedName, RowIdx, SheetId};

const READER: SheetId = SheetId(0);
const COSTS: SheetId = SheetId(1);
const SALES: SheetId = SheetId(2);

// The formula, the value the file holds, and both once Sales is deleted.
const FORMULAS: [[&str; 4]; 9] = [
    ["=SUM(Sales!A1:A2)", "3", "=SUM(#REF!)", "#REF!"],
    ["=Sales!A1", "1", "=#REF!", "#REF!"],
    [
        "=SUM(Sales!A:A)+Costs!A1",
        "103",
        "=SUM(#REF!)+Costs!A1",
        "#REF!",
    ],
    ["=glob*3", "3", "=glob*3", "#REF!"],
    ["=SUM(area)", "3", "=SUM(area)", "#REF!"],
    [
        "=COUNTIF(Sales!A1:A2,\">0\")",
        "2",
        "=COUNTIF(#REF!,\">0\")",
        "#REF!",
    ],
    [
        "=IFERROR(Sales!A1,\"lost\")",
        "1",
        "=IFERROR(#REF!,\"lost\")",
        "lost",
    ],
    [
        "=SUM(INDIRECT(\"Sales!A1\"))",
        "1",
        "=SUM(INDIRECT(\"Sales!A1\"))",
        "#REF!",
    ],
    ["=SUM(Costs!A1:A2)", "300", "=SUM(Costs!A1:A2)", "300"],
];

const NAMES: [(&str, &str, &str); 5] = [
    ("area", "Sales!$A$1:$A$2", "#REF!"),
    ("calc", "SUM(Sales!$A$1:$A$2)*2", "SUM(#REF!)*2"),
    ("glob", "Sales!$A$1", "#REF!"),
    ("list", "Sales!$A$1,Costs!$A$1", "#REF!,Costs!$A$1"),
    ("other", "Costs!$A$2", "Costs!$A$2"),
];

fn source() -> Source {
    let mut source = Source::new();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    for (row, [formula, value, ..]) in (0..).zip(FORMULAS) {
        reader
            .write_formula(row, 0, Formula::new(formula).set_result(value))
            .unwrap();
    }
    for (name, scale) in [("Costs", 100), ("Sales", 1)] {
        let sheet = source.add_worksheet().set_name(name).unwrap();
        sheet.write_number(0, 0, scale).unwrap();
        sheet.write_number(1, 0, 2 * scale).unwrap();
    }
    for (name, formula, _) in NAMES {
        source.define_name(name, &format!("={formula}")).unwrap();
    }
    source
}

fn opened(mut source: Source, path: &Path) -> Workbook {
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn at(cell: &str) -> CellPos {
    CellPos::parse_a1(cell).unwrap()
}

fn read(book: &Workbook, column: &str) -> Vec<(String, String)> {
    (1..=FORMULAS.len())
        .map(|row| {
            let cell = at(&format!("{column}{row}"));
            (book.input(READER, cell), book.cell(READER, cell).text)
        })
        .collect()
}

fn names(book: &Workbook) -> Vec<(String, String)> {
    let mut names: Vec<(String, String)> = book
        .defined_names()
        .into_iter()
        .map(|name: DefinedName| (name.name, name.refers_to))
        .collect();
    names.sort();
    names
}

fn save(book: &Workbook, path: &Path, target: SaveTarget) {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
}

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn saved_copy(book: &Workbook) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.xlsx");
    save(book, &path, SaveTarget::Copy);
    (dir, path)
}

fn assert_lost(book: &Workbook, when: &str) {
    let expected: Vec<(String, String)> = FORMULAS
        .iter()
        .map(|[_, _, formula, value]| (formula.to_string(), value.to_string()))
        .collect();
    assert_eq!(read(book, "A"), expected, "{when}");
    let expected: Vec<(String, String)> = NAMES
        .iter()
        .map(|(name, _, lost)| (name.to_string(), lost.to_string()))
        .collect();
    assert_eq!(names(book), expected, "{when}");
}

#[test]
fn deleting_a_sheet_turns_the_references_to_it_into_errors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut book = opened(source(), &path);
    let start = (read(&book, "A"), names(&book));
    for ([formula, value, ..], shown) in FORMULAS.iter().zip(&start.0) {
        assert_eq!((*formula, *value), (shown.0.as_str(), shown.1.as_str()));
    }
    book.delete_sheet(SALES).unwrap();
    assert_lost(&book, "deleted");
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let (_dir, copy) = saved_copy(&book);
        assert_lost(&open_xlsx_with(&copy, reader).unwrap().workbook, "copied");
    }
    book.undo().unwrap();
    assert_eq!((read(&book, "A"), names(&book)), start, "undone");
    book.redo().unwrap();
    assert_lost(&book, "redone");
    save(&book, &path, SaveTarget::Document);
    let sheet = part(&path, "xl/worksheets/sheet1.xml");
    assert!(sheet.contains("<f>SUM(#REF!)</f>"), "{sheet}");
    assert!(!sheet.contains("<f>Sales!"), "{sheet}");
    assert_lost(&open_xlsx(&path).unwrap().workbook, "saved");
}

#[test]
fn a_sheet_called_as_a_deleted_one_is_not_read_in_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(source(), &dir.path().join("book.xlsx"));
    let start = (read(&book, "A"), names(&book));
    book.delete_sheet(SALES).unwrap();
    let lost = read(&book, "A");

    book.rename_sheet(COSTS, "Sales").unwrap();
    let renamed = read(&book, "A");
    for row in [0, 1, 3, 4, 5, 6] {
        assert_eq!(renamed[row], lost[row]);
    }
    assert_eq!(renamed[2].0, "=SUM(#REF!)+Sales!A1");
    // A text names a sheet anew each time it is read.
    assert_eq!(renamed[7].1, "100");
    assert_eq!(renamed[8], ("=SUM(Sales!A1:A2)".into(), "300".into()));
    book.undo().unwrap();
    assert_lost(&book, "rename undone");

    let added = book.add_sheet().unwrap();
    book.rename_sheet(added, "Sales").unwrap();
    book.set_input(added, at("A1"), "7").unwrap();
    let with_new = read(&book, "A");
    assert_eq!(with_new[..7], lost[..7]);
    assert_eq!(with_new[7].1, "7");
    for _ in 0..4 {
        book.undo().unwrap();
    }
    assert_eq!((read(&book, "A"), names(&book)), start);
}

#[test]
fn undoing_a_rename_gives_a_formula_of_a_missing_sheet_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(source(), &dir.path().join("book.xlsx"));
    book.set_input(READER, at("C1"), "=SUM(Nope!A1:A2)")
        .unwrap();
    book.set_input(READER, at("C2"), "=Nope!A1+Costs!A1")
        .unwrap();
    let start = (read(&book, "A"), read(&book, "C"));
    assert_eq!(start.1[0].1, "#REF!");
    book.rename_sheet(COSTS, "Expenses").unwrap();
    assert_eq!(book.input(READER, at("C1")), "=SUM(Nope!A1:A2)");
    book.undo().unwrap();
    assert_eq!((read(&book, "A"), read(&book, "C")), start);

    book.rename_sheet(COSTS, "Nope").unwrap();
    let renamed = (read(&book, "A"), read(&book, "C"));
    assert_eq!(renamed.1[0].1, "300");
    book.set_input(READER, at("C3"), "=Costs!A1").unwrap();
    for _ in 0..2 {
        book.undo().unwrap();
        book.undo().unwrap();
        assert_eq!((read(&book, "A"), read(&book, "C")), start);
        book.redo().unwrap();
        assert_eq!((read(&book, "A"), read(&book, "C")), renamed);
        book.redo().unwrap();
        assert_eq!(book.input(READER, at("C3")), "=Costs!A1");
        assert_eq!(book.cell(READER, at("C3")).text, "#REF!");
    }
}

// Once two formulas read the same, editing rows no longer tells them apart, and undo still has
// to give each cell its own back.
#[test]
fn undo_tells_apart_formulas_that_a_deletion_or_a_rename_made_equal() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(source(), &dir.path().join("book.xlsx"));
    let formulas = [
        "=Sales!A1+Costs!A5",
        "=Sales!A2+Costs!A5",
        "=Sales!$A$5",
        "=Costs!$A$5",
    ];
    for (row, formula) in (1..).zip(formulas) {
        book.set_input(READER, at(&format!("D{row}")), formula)
            .unwrap();
    }
    let start = read(&book, "D");
    book.delete_sheet(SALES).unwrap();
    book.rename_sheet(COSTS, "Sales").unwrap();
    book.insert_rows(COSTS, RowIdx::new(0).unwrap(), 1).unwrap();
    let after = read(&book, "D");
    assert_eq!(after[0].0, "=#REF!+Sales!A6");
    assert_eq!(after[3].0, "=Sales!$A$6");
    for _ in 0..2 {
        for _ in 0..3 {
            book.undo().unwrap();
        }
        assert_eq!(read(&book, "D"), start);
        for _ in 0..3 {
            book.redo().unwrap();
        }
        assert_eq!(read(&book, "D"), after);
    }
}

#[test]
fn undoing_a_new_sheet_gives_a_formula_of_a_missing_sheet_back() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(READER, at("A1"), "=SUM(Sheet2!A1:A2)")
        .unwrap();
    for _ in 0..2 {
        let added = book.add_sheet().unwrap();
        assert_eq!(book.sheets()[1].name, "Sheet2");
        book.set_input(added, at("A1"), "5").unwrap();
        assert_eq!(book.cell(READER, at("A1")).text, "5");
        book.undo().unwrap();
        book.undo().unwrap();
        assert_eq!(book.input(READER, at("A1")), "=SUM(Sheet2!A1:A2)");
    }
}

#[test]
fn filled_and_array_formulas_lose_a_deleted_sheet_and_get_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut source = source();
    let reader = source.worksheet_from_name("Reader").unwrap();
    let bold = Format::new().set_bold();
    for row in 0..40u32 {
        let formula = format!("=Sales!A{}*2", row + 1);
        reader
            .write_formula_with_format(row, 4, Formula::new(formula).set_result("0"), &bold)
            .unwrap();
    }
    reader
        .write_array_formula(0, 6, 1, 6, Formula::new("=Sales!A1:A2*10").set_result("10"))
        .unwrap();
    let mut book = opened(source, &dir.path().join("book.xlsx"));
    let cells = ["E1", "E2", "E40", "G1", "G2"];
    let shown = |book: &Workbook| -> Vec<String> {
        cells
            .iter()
            .map(|cell| {
                format!(
                    "{} {:?}",
                    book.input(READER, at(cell)),
                    book.cell(READER, at(cell))
                )
            })
            .collect()
    };
    let start = shown(&book);
    book.delete_sheet(SALES).unwrap();
    let lost = shown(&book);
    for cell in cells {
        assert_eq!(book.cell(READER, at(cell)).text, "#REF!", "{cell}");
    }
    assert_eq!(book.input(READER, at("E40")), "=#REF!*2");
    let (_dir, copy) = saved_copy(&book);
    let copied = open_xlsx(&copy).unwrap().workbook;
    for cell in cells {
        assert_eq!(copied.input(READER, at(cell)), book.input(READER, at(cell)));
        assert_eq!(copied.cell(READER, at(cell)).text, "#REF!", "{cell}");
    }
    for _ in 0..2 {
        book.undo().unwrap();
        assert_eq!(shown(&book), start);
        book.redo().unwrap();
        assert_eq!(shown(&book), lost);
    }
}

#[test]
fn a_conditional_format_loses_a_deleted_sheet_and_gets_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut source = source();
    let reader = source.worksheet_from_name("Reader").unwrap();
    for formula in ["=Sales!$A$1>0", "=Costs!$A$1>0"] {
        let rule = ConditionalFormatFormula::new()
            .set_rule(formula)
            .set_format(Format::new().set_bold());
        reader.add_conditional_format(0, 3, 2, 3, &rule).unwrap();
    }
    let mut book = opened(source, &dir.path().join("book.xlsx"));
    let rules = |book: &Workbook| {
        let (_dir, copy) = saved_copy(book);
        let xml = part(&copy, "xl/worksheets/sheet1.xml");
        ["Sales!$A$1&gt;0", "#REF!&gt;0", "Costs!$A$1&gt;0"]
            .map(|rule| xml.matches(&format!("<formula>{rule}</formula>")).count())
    };
    assert_eq!(rules(&book), [1, 0, 1]);
    book.delete_sheet(SALES).unwrap();
    assert_eq!(rules(&book), [0, 1, 1]);
    book.undo().unwrap();
    assert_eq!(rules(&book), [1, 0, 1]);
    book.redo().unwrap();
    assert_eq!(rules(&book), [0, 1, 1]);
}

// The new sheet takes the place, the name and the identity of the deleted one, so the book
// looks unchanged while the file still holds a list that reads the old sheet. The list is
// written without it, so the save drops nothing.
#[test]
fn a_save_after_a_sheet_was_replaced_copies_nothing_that_names_the_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut source = Source::new();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    let list = DataValidation::new().allow_list_formula(Formula::new("=Sales!$A$1:$A$2"));
    reader.add_data_validation(0, 2, 0, 2, &list).unwrap();
    source.add_worksheet().set_name("Sales").unwrap();
    let mut book = opened(source, &path);
    book.delete_sheet(SheetId(1)).unwrap();
    let added = book.add_sheet().unwrap();
    book.rename_sheet(added, "Sales").unwrap();
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());

    for _ in 0..3 {
        book.undo().unwrap();
    }
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    for _ in 0..3 {
        book.redo().unwrap();
    }
    save(&book, &path, SaveTarget::Document);
    let xml = part(&path, "xl/worksheets/sheet1.xml");
    assert!(!xml.contains("Sales!"), "{xml}");
    assert!(xml.contains("<formula1>#REF!</formula1>"), "{xml}");
}

#[test]
fn a_save_once_the_history_dropped_the_deletion_names_no_old_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut source = Source::new();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    let list = DataValidation::new().allow_list_formula(Formula::new("=Sales!$A$1:$A$2"));
    reader.add_data_validation(0, 2, 0, 2, &list).unwrap();
    source.add_worksheet().set_name("Sales").unwrap();
    let mut book = opened(source, &path);
    book.delete_sheet(SheetId(1)).unwrap();
    let added = book.add_sheet().unwrap();
    book.rename_sheet(added, "Sales").unwrap();
    book.limit_undo_history(1);
    assert_eq!(book.dropped_undo_steps(), 2);
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();
    let xml = part(&path, "xl/worksheets/sheet1.xml");
    assert!(!xml.contains("Sales!"), "{xml}");
    assert!(xml.contains("<formula1>#REF!</formula1>"), "{xml}");
}

// A chart is copied without being read, so one that shows the deleted sheet would show the new
// one with its name.
#[test]
fn a_chart_of_a_replaced_sheet_is_left_out_also_once_the_history_dropped_the_deletion() {
    for dropped_steps in [0, 2] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut source = Source::new();
        let reader = source.add_worksheet().set_name("Reader").unwrap();
        let mut chart = Chart::new(ChartType::Column);
        chart.add_series().set_values("=Sales!$A$1:$A$2");
        reader.insert_chart(0, 3, &chart).unwrap();
        source.add_worksheet().set_name("Sales").unwrap();
        let mut book = opened(source, &path);
        assert!(part(&path, "xl/charts/chart1.xml").contains("Sales!"));
        book.delete_sheet(SheetId(1)).unwrap();
        let added = book.add_sheet().unwrap();
        book.rename_sheet(added, "Sales").unwrap();
        if dropped_steps > 0 {
            book.limit_undo_history(1);
        }
        assert_eq!(book.dropped_undo_steps(), dropped_steps);
        let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
        let refused = save_xlsx(snapshot).unwrap_err();
        assert!(
            matches!(refused, EngineError::SheetListNotCopied { .. }),
            "{refused}"
        );
        assert!(part(&path, "xl/charts/chart1.xml").contains("Sales!"));
        let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
        assert!(
            snapshot.dropped().contains(&Unsupported::Charts),
            "{dropped_steps}: {:?}",
            snapshot.dropped()
        );
        save_xlsx(snapshot).unwrap();
        let archive = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        assert!(!archive.file_names().any(|name| name.contains("chart")));
    }
}

#[test]
fn the_cells_excel_writes_after_a_lost_sheet_are_read_with_the_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let formulas = [
        ("=#REF!A1", "=#REF!"),
        ("=#REF!$A$1+1", "=#REF!+1"),
        ("=SUM(#REF!A1:A2)", "=SUM(#REF!)"),
        ("=SUM(#REF!$A$1:$B$2,1)", "=SUM(#REF!,1)"),
        ("=SUM(#REF!A:A)", "=SUM(#REF!)"),
        ("=SUM(#REF!2:3)", "=SUM(#REF!)"),
        ("=gone+1", "=gone+1"),
    ];
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (row, (formula, _)) in (0..).zip(formulas) {
        sheet
            .write_formula(row, 0, Formula::new(formula).set_result("#REF!"))
            .unwrap();
    }
    source.define_name("gone", "=#REF!$A$1").unwrap();
    source.save(&path).unwrap();
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        for (row, (formula, read)) in (1..).zip(formulas) {
            let cell = at(&format!("A{row}"));
            assert_eq!(book.input(READER, cell), read, "{formula}");
            assert_eq!(book.cell(READER, cell).text, "#REF!", "{formula}");
            book.set_input(READER, at("C1"), formula).unwrap();
            assert_eq!(book.input(READER, at("C1")), read, "{formula}");
        }
    }
}

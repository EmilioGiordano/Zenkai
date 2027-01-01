// Spec: a name that holds a constant or a formula gives the cells that use it the value Excel
// gives, on open, after an edit of what it reads, undone, saved and opened again, and the saved
// file keeps the definition.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, RowIdx, SheetId};

const DATA: SheetId = SheetId(0);
const USES: SheetId = SheetId(1);

const NAMES: &[(&str, &str)] = &[
    ("rate", "0.21"),
    ("negative", "-5"),
    ("percent", "21%"),
    ("text", r#""a ""b""""#),
    ("yes", "TRUE"),
    ("missing", "#N/A"),
    ("list", "{1,2,3}"),
    ("total", "SUM(Sheet1!$A$1:$A$5)*2"),
    ("nested", "total*rate"),
    ("choice", r#"IF(Sheet1!$A$1>5,"high","low")"#),
    ("products", "SUM(Sheet1!$A$1:$A$3*Sheet1!$B$1:$B$3)"),
    ("zone", "OFFSET(Sheet1!$A$1,0,0,5,1)"),
    ("double", "_xlfn.LAMBDA(_xlpm.x,_xlpm.x*2)"),
    ("called", "double(Sheet1!$A$2)"),
    ("cell", "Sheet1!$A$3"),
    ("area", "Sheet1!$A$1:$A$5"),
    ("counter", "_xlfn.LET(_xlpm.counter,1,_xlpm.counter+1)"),
    (
        "reused",
        "_xlfn.LET(_xlpm.reused,_xlfn.LAMBDA(_xlpm.a,_xlpm.a*2),_xlpm.reused(4))",
    ),
    ("Sheet2!own", "rate*100"),
    ("Sheet1!hidden", "1"),
];

// Each formula with its value, and the one it has once Sheet1!A1 goes from 1 to 11.
const FORMULAS: &[(&str, &str, &str)] = &[
    ("=Sheet1!A1*rate", "0.21", "2.31"),
    ("=100*rate", "21", "21"),
    ("=negative", "-5", "-5"),
    ("=percent*100", "21", "21"),
    ("=text&\"c\"", "a \"b\"c", "a \"b\"c"),
    ("=IF(yes,1,2)", "1", "1"),
    ("=missing", "#N/A", "#N/A"),
    ("=IFNA(missing,3)", "3", "3"),
    ("=SUM(list)", "6", "6"),
    ("=list", "1", "1"),
    ("=ABS(list)", "1", "1"),
    ("=total", "30", "50"),
    ("=total+1", "31", "51"),
    ("=nested", "6.3", "10.5"),
    ("=choice", "low", "high"),
    ("=products", "140", "240"),
    ("=SUM(zone)", "15", "25"),
    ("=ROWS(zone)", "5", "5"),
    ("=called", "4", "4"),
    ("=double(4)", "8", "8"),
    ("=cell", "3", "3"),
    ("=SUM(area)", "15", "25"),
    ("=counter", "2", "2"),
    ("=reused", "8", "8"),
    ("=_xlfn.LET(_xlpm.rate,rate+1,_xlpm.rate*2)", "2.42", "2.42"),
    (
        "=_xlfn.LAMBDA(_xlpm.total,_xlpm.total+rate)(1)",
        "1.21",
        "1.21",
    ),
    ("=own", "21", "21"),
    ("=hidden", "#NAME?", "#NAME?"),
];

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

// Sheet1 holds 1 to 5 in A1:A5 and ten times that in column B; the formulas go down column A of
// Sheet2, each with `stored` as its value in the file.
fn source(names: &[(&str, &str)], formulas: &[&str], stored: &str) -> Source {
    let mut source = Source::new();
    let data = source.add_worksheet();
    for row in 0..5u32 {
        data.write_number(row, 0, f64::from(row + 1)).unwrap();
        data.write_number(row, 1, f64::from(row + 1) * 10.0)
            .unwrap();
    }
    let uses = source.add_worksheet();
    for (row, formula) in (0..).zip(formulas) {
        uses.write_formula(row, 0, Formula::new(*formula).set_result(stored))
            .unwrap();
    }
    for (name, formula) in names {
        source.define_name(*name, &format!("={formula}")).unwrap();
    }
    source
}

fn opened(names: &[(&str, &str)], formulas: &[&str], path: &Path) -> Workbook {
    source(names, formulas, "999").save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn shown(book: &Workbook, count: usize) -> Vec<String> {
    (0..u32::try_from(count).unwrap())
        .map(|row| {
            let at = CellPos::new(RowIdx::new(row).unwrap(), pos("A1").col);
            book.cell(USES, at).text
        })
        .collect()
}

fn reopened(book: &Workbook, path: &Path, target: SaveTarget) -> Workbook {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn saved_names(path: &Path) -> Vec<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut xml = String::new();
    archive
        .by_name("xl/workbook.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let mut names: Vec<String> = xml
        .split("<definedName ")
        .skip(1)
        .map(|name| name.split("</definedName>").next().unwrap())
        // The same text for a reader, and the source file writes the bare quote.
        .map(|name| name.replace("&quot;", "\""))
        .collect();
    names.sort();
    names
}

fn column(values: &[(&str, &str, &str)], changed: bool) -> Vec<String> {
    values
        .iter()
        .map(|(_, before, after)| if changed { after } else { before }.to_string())
        .collect()
}

#[test]
fn cells_take_the_value_of_a_name_with_a_constant_or_a_formula() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("names.xlsx");
    let formulas: Vec<&str> = FORMULAS.iter().map(|(formula, ..)| *formula).collect();
    let mut book = opened(NAMES, &formulas, &path);
    let definitions = saved_names(&path);
    assert_eq!(shown(&book, formulas.len()), column(FORMULAS, false));

    book.set_input(DATA, pos("A1"), "11").unwrap();
    assert_eq!(shown(&book, formulas.len()), column(FORMULAS, true));
    let copy = dir.path().join("copy.xlsx");
    let copied = reopened(&book, &copy, SaveTarget::Copy);
    assert_eq!(shown(&copied, formulas.len()), column(FORMULAS, true));
    assert_eq!(saved_names(&copy), definitions);

    book.undo().unwrap();
    assert_eq!(shown(&book, formulas.len()), column(FORMULAS, false));
    book.redo().unwrap();
    let saved = reopened(&book, &path, SaveTarget::Document);
    assert_eq!(shown(&saved, formulas.len()), column(FORMULAS, true));
    assert_eq!(saved.defined_names(), book.defined_names());
    assert_eq!(saved_names(&path), definitions);
}

// What Zenkai saved before names held formulas.
#[test]
fn a_file_that_stores_name_for_these_formulas_opens_with_their_values() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stored.xlsx");
    let formulas: Vec<&str> = FORMULAS.iter().map(|(formula, ..)| *formula).collect();
    source(NAMES, &formulas, "#NAME?").save(&path).unwrap();
    let book = open_xlsx(&path).unwrap().workbook;
    assert_eq!(shown(&book, formulas.len()), column(FORMULAS, false));
    let saved = reopened(&book, &path, SaveTarget::Document);
    assert_eq!(shown(&saved, formulas.len()), column(FORMULAS, false));
}

#[test]
fn a_typed_formula_reads_the_names_and_spills_an_array() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(NAMES, &[], &dir.path().join("typed.xlsx"));
    for (cell, formula, value) in [
        ("C1", "=10*rate", "2.1"),
        ("C2", "=total", "30"),
        ("C3", "=list", "1"),
        ("C4", "=SUM(zone*2)", "30"),
    ] {
        book.set_input(USES, pos(cell), formula).unwrap();
        assert_eq!(book.cell(USES, pos(cell)).text, value, "{formula}");
        assert_eq!(book.input(USES, pos(cell)), formula);
    }
    assert_eq!(book.cell(USES, pos("E3")).text, "3");
}

// As a range of cells does: the formula of an old file takes the cell of its row.
#[test]
fn a_plain_formula_takes_the_cell_in_its_row_of_a_name_that_gives_a_range() {
    let dir = tempfile::tempdir().unwrap();
    let formulas = [
        "=zone",
        "=zone*2",
        "=ABS(zone)",
        "=SUM(zone*2)",
        "=zone",
        "=zone",
    ];
    let path = dir.path().join("cut.xlsx");
    let book = opened(NAMES, &formulas, &path);
    let expected = ["1", "4", "3", "8", "5", "#VALUE!"];
    assert_eq!(shown(&book, 6), expected);
    let saved = reopened(&book, &path, SaveTarget::Document);
    assert_eq!(shown(&saved, 6), expected);
}

const FOLLOWS: &[&str] = &["=total", "=nested", "=choice", "=products", "=SUM(zone)"];

#[test]
fn values_follow_rows_columns_and_sheets_and_undo_gives_them_back() {
    type Edit = fn(&mut Workbook);
    let edits: [(&str, Edit, [&str; 5]); 5] = [
        (
            "insert rows",
            |book| book.insert_rows(DATA, RowIdx::new(1).unwrap(), 2).unwrap(),
            ["30", "6.3", "low", "140", "6"],
        ),
        (
            "delete a row",
            |book| book.delete_rows(DATA, RowIdx::new(1).unwrap(), 1).unwrap(),
            ["26", "5.46", "low", "100", "13"],
        ),
        (
            "insert a column",
            |book| book.insert_columns(DATA, pos("A1").col, 1).unwrap(),
            ["30", "6.3", "low", "140", "15"],
        ),
        (
            "delete the column",
            |book| book.delete_columns(DATA, pos("A1").col, 1).unwrap(),
            ["#REF!"; 5],
        ),
        (
            "rename the sheet",
            |book| book.rename_sheet(DATA, "My data").unwrap(),
            ["30", "6.3", "low", "140", "15"],
        ),
    ];
    for (what, edit, expected) in edits {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("follow.xlsx");
        let mut book = opened(NAMES, FOLLOWS, &path);
        let (names, values) = (book.defined_names(), shown(&book, 5));
        assert_eq!(values, ["30", "6.3", "low", "140", "15"]);
        edit(&mut book);
        assert_eq!(shown(&book, 5), expected, "{what}");
        let copy = dir.path().join("copy.xlsx");
        let copied = reopened(&book, &copy, SaveTarget::Copy);
        assert_eq!(shown(&copied, 5), expected, "{what}, saved");
        book.undo().unwrap();
        assert_eq!(book.defined_names(), names, "{what}, undone");
        assert_eq!(shown(&book, 5), values, "{what}, undone");
        book.redo().unwrap();
        assert_eq!(shown(&book, 5), expected, "{what}, redone");
    }
}

#[test]
fn deleting_the_sheet_a_name_reads_gives_ref_until_undone() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = opened(NAMES, FOLLOWS, &dir.path().join("deleted.xlsx"));
    let (names, values) = (book.defined_names(), shown(&book, 5));
    book.delete_sheet(DATA).unwrap();
    let left: Vec<String> = ["A1", "A2", "A3", "A4", "A5"]
        .map(|cell| book.cell(SheetId(0), pos(cell)).text)
        .to_vec();
    assert_eq!(left, ["#REF!"; 5]);
    book.undo().unwrap();
    assert_eq!(book.defined_names(), names);
    assert_eq!(shown(&book, 5), values);
}

#[test]
fn a_name_that_reads_itself_gives_name_and_one_that_reads_its_cell_is_circular() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("circular.xlsx");
    let names = [
        ("alone", "alone+1"),
        ("first", "second+1"),
        ("second", "IF(FALSE,first,1)"),
        ("reader", "first*2"),
        ("careful", "IF(TRUE,7,first)"),
        (
            "recursive",
            "_xlfn.LAMBDA(_xlpm.n,IF(_xlpm.n<1,back,recursive(_xlpm.n-1)))",
        ),
        ("back", "recursive(2)"),
        ("through", "Sheet2!$A$7+1"),
    ];
    let formulas = [
        "=alone", "=first", "=second", "=reader", "=careful", "=back", "=through", "=rate",
    ];
    let mut book = opened(&names, &formulas, &path);
    // A circle shows the value of the file until something it reads changes.
    let mut expected = [
        "#NAME?", "#NAME?", "#NAME?", "#NAME?", "7", "#NAME?", "999", "#NAME?",
    ];
    assert_eq!(shown(&book, 8), expected);
    book.set_input(DATA, pos("A1"), "2").unwrap();
    assert_eq!(shown(&book, 8), expected);
    book.set_input(USES, pos("A7"), "=through").unwrap();
    expected[6] = "#CIRC!";
    assert_eq!(shown(&book, 8), expected);
}

fn opens_soon(names: &[(String, String)], formulas: &[&str]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let names: Vec<(&str, &str)> = names
        .iter()
        .map(|(name, formula)| (name.as_str(), formula.as_str()))
        .collect();
    let started = Instant::now();
    let book = opened(&names, formulas, &dir.path().join("hostile.xlsx"));
    assert!(started.elapsed() < Duration::from_secs(60));
    shown(&book, formulas.len())
}

#[test]
fn a_large_array_or_column_read_through_names_gives_its_value() {
    let dir = tempfile::tempdir().unwrap();
    let names = [
        ("whole", "SUM(Sheet2!$C:$C)"),
        ("jittered", "SUM(Sheet2!$C:$C)+RAND()*0"),
        ("next", "jittered+1"),
        ("both", "next+jittered"),
        ("list", "_xlfn.SEQUENCE(1000000)+RAND()*0"),
        ("lists", "SUM(list)+SUM(list)"),
        ("noise", "RAND()"),
        (
            "noisy",
            "SUM(_xlfn.MAP(_xlfn.SEQUENCE(200000),_xlfn.LAMBDA(_xlpm.x,_xlpm.x*noise)))",
        ),
    ];
    let formulas = [
        "=whole=500000500000",
        "=jittered=500000500000",
        "=both=1000001000001",
        "=lists=1000001000000",
        "=noisy>0",
    ];
    let mut book = opened(&names, &formulas, &dir.path().join("large.xlsx"));
    book.set_input(USES, pos("C1"), "=SEQUENCE(1000000)")
        .unwrap();
    assert_eq!(shown(&book, formulas.len()), ["TRUE"; 5]);
}

#[test]
fn names_that_chain_or_multiply_without_end_neither_hang_nor_overflow() {
    let chain = |count: usize, formula: &dyn Fn(usize) -> String| -> Vec<(String, String)> {
        std::iter::once(("n_0".to_string(), "1".to_string()))
            .chain((1..count).map(|index| (format!("n_{index}"), formula(index))))
            .collect()
    };
    let adds = chain(3_000, &|index| format!("n_{}+1", index - 1));
    assert_eq!(
        opens_soon(&adds, &["=n_1000", "=n_2999"]),
        ["1001", "#NAME?"]
    );
    let doubles = chain(64, &|index| format!("n_{0}+n_{0}", index - 1));
    assert_eq!(
        opens_soon(&doubles, &["=n_10", "=n_63"]),
        ["1024", "#NAME?"]
    );
    let singles = chain(64, &|index| format!("_xlfn.SINGLE(n_{})", index - 1));
    assert_eq!(opens_soon(&singles, &["=n_63"]), ["1"]);
    let once = "SUM(_xlfn.RANK.EQ({1,1,1,1,1,1,1,1},n_{}))";
    let twice = "SUM(_xlfn.SINGLE(n_{}))";
    let eight = "SUM(_xlfn.MAP({1,1,1,1,1,1,1,1},_xlfn.LAMBDA(_xlpm.x,_xlpm.x*n_{})))";
    let added = "_xlfn.REDUCE(0,{1,1,1,1,1,1,1,1},_xlfn.LAMBDA(_xlpm.a,_xlpm.x,_xlpm.a+n_{}))";
    let sixteen = "SUM(_xlfn.MAKEARRAY(4,4,_xlfn.LAMBDA(_xlpm.r,_xlpm.c,n_{})))";
    let counted = "SUM(COUNTIF(Sheet1!$A$1:$A$5,IF({1,1,1,1},n_{})))";
    let found = "IFERROR(SUM(IFNA(VLOOKUP({1,1,1,1},Sheet1!$A$1:$B$5,n_{},FALSE),n_{})),n_{})";
    for (formula, value) in [
        (once, None),
        (twice, Some("1^12")),
        (eight, Some("8^12")),
        (added, Some("8^12")),
        (sixteen, Some("16^12")),
        (counted, None),
        (found, None),
    ] {
        let names = chain(13, &|index| formula.replace("{}", &(index - 1).to_string()));
        match value {
            Some(value) => {
                let is_right = format!("=n_12={value}");
                assert_eq!(opens_soon(&names, &[&is_right]), ["TRUE"], "{formula}");
            }
            None => {
                opens_soon(&names, &["=n_12"]);
            }
        }
    }
    let mut missed = chain(64, &|index| twice.replace("{}", &(index - 1).to_string()));
    missed[0].1 = "Sheet1!$F$900:$F$901".to_string();
    opens_soon(&missed, &["=n_63"]);

    let all: Vec<String> = (0..40).map(|index| format!("n_{index}")).collect();
    let everyone = chain(40, &|_| all.join("+"));
    assert_eq!(opens_soon(&everyone, &["=n_1"]), ["#NAME?"]);
}

// Written as cell A1 reads it, so the row above is the last one of the sheet.
#[test]
fn a_formula_with_relative_references_reads_from_the_cell_that_uses_it() {
    let dir = tempfile::tempdir().unwrap();
    let names = [
        ("above", "Sheet2!A1048576*2"),
        ("right", "Sheet1!B1+Sheet1!$A$1"),
        ("three", "SUM(Sheet1!A1:A3)"),
        ("around", "SUM(Sheet1!A1048576:A2)"),
    ];
    let formulas = ["=right", "=above", "=three", "=above", "=around"];
    let path = dir.path().join("relative.xlsx");
    let mut book = opened(&names, &formulas, &path);
    let expected = ["11", "22", "12", "24", "9"];
    assert_eq!(shown(&book, 5), expected);
    assert_eq!(
        shown(&reopened(&book, &path, SaveTarget::Document), 5),
        expected
    );
    book.set_input(DATA, pos("B1"), "20").unwrap();
    assert_eq!(shown(&book, 5), ["21", "42", "12", "24", "9"]);
}

#[test]
fn volatile_functions_in_a_name_are_calculated_at_every_edit() {
    let dir = tempfile::tempdir().unwrap();
    let names = [
        ("random", "RAND()"),
        ("today_too", "TODAY()"),
        ("next", "random+1"),
    ];
    let formulas = ["=random", "=today_too=TODAY()", "=AND(next>=1,next<2)"];
    let mut book = opened(&names, &formulas, &dir.path().join("volatile.xlsx"));
    let before = shown(&book, 3);
    assert_eq!(before[1..], ["TRUE", "TRUE"]);
    book.set_input(DATA, pos("E9"), "1").unwrap();
    let after = shown(&book, 3);
    assert_ne!(after[0], before[0]);
    assert_eq!(after[1..], ["TRUE", "TRUE"]);
}

// What the formula reads cannot be told, so it stays as it was before names held formulas. A
// name of several areas is one Excel reads, so the value of the file stays.
#[test]
fn a_formula_that_cannot_be_read_gives_name_and_is_saved_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unread.xlsx");
    let names = [
        ("areas", "Sheet1!$A$1,Sheet1!$B$1"),
        ("broken", "SUM(Sheet1!$A$1"),
        ("no_sheet", "$A$1*2"),
        ("unknown", "nothing_called_so+1"),
    ];
    let formulas = ["=areas", "=broken", "=no_sheet", "=unknown"];
    let mut book = opened(&names, &formulas, &path);
    let definitions = saved_names(&path);
    let expected = ["999", "#NAME?", "#NAME?", "#NAME?"];
    assert_eq!(shown(&book, 4), expected);
    book.set_input(DATA, pos("A1"), "2").unwrap();
    let saved = reopened(&book, &path, SaveTarget::Document);
    assert_eq!(shown(&saved, 4), expected);
    assert_eq!(saved_names(&path), definitions);
}

#[test]
fn a_name_that_calls_an_unknown_function_keeps_the_value_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let names = [("macro", "MYMACRO(1)"), ("reader", "macro+1")];
    let mut book = opened(
        &names,
        &["=macro", "=reader"],
        &dir.path().join("macro.xlsx"),
    );
    assert_eq!(shown(&book, 2), ["999", "999"]);
    book.set_input(DATA, pos("A1"), "2").unwrap();
    assert_eq!(shown(&book, 2), ["999", "999"]);
}

// Excel has no code for what these show. Saved as another one, the import would keep that one for
// ever, as the names lead to a function that is not known or not implemented.
#[test]
fn an_error_zenkai_gives_through_a_name_is_shown_again_when_the_file_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("codes.xlsx");
    let names = [
        (
            "forecast",
            "_xlfn.FORECAST.ETS(5,Sheet1!$A$1:$A$4,Sheet1!$A$1:$A$4)",
        ),
        ("later", "forecast+1"),
        ("circle", "Sheet2!$A$4+MYMACRO(1)"),
        ("ring", "circle"),
    ];
    let mut book = opened(&names, &["=Sheet1!A1"], &path);
    for (cell, typed) in [("A2", "=forecast"), ("A3", "=later"), ("A4", "=ring")] {
        book.set_input(USES, pos(cell), typed).unwrap();
    }
    let codes = ["1", "#N/IMPL!", "#N/IMPL!", "#CIRC!"];
    assert_eq!(shown(&book, 4), codes);
    let copy = dir.path().join("copy.xlsx");
    let copied = reopened(&book, &copy, SaveTarget::Copy);
    assert_eq!(shown(&copied, 4), codes);
    let mut book = reopened(&book, &path, SaveTarget::Document);
    assert_eq!(shown(&book, 4), codes);
    book.set_input(USES, pos("C1"), "7").unwrap();
    assert_eq!(
        shown(&reopened(&book, &path, SaveTarget::Document), 4),
        codes
    );
}

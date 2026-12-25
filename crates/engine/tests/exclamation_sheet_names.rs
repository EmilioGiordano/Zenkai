// Spec: Excel allows `!` in a sheet name, so such a workbook opens, calculates, saves and is
// renamed exactly as the same workbook with a plain sheet name.
#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{
    ConditionalFormatFormula, DataValidation, Format, Formula, Workbook as Source,
};
use zenkai_engine::{
    Engine, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, SheetId};

const READER: SheetId = SheetId(0);
const DATA: SheetId = SheetId(1);
const PLAIN: &str = "Plain";

const NAMES: [&str; 8] = [
    "hey!",
    "!",
    "wow!!",
    "a!b",
    "x!A1",
    "it's!",
    "a'!b",
    "¡Año! 1",
];

// The `@!` stands for the sheet the tests name, and each text is what the cell shows.
const READING: [(&str, &str); 7] = [
    ("=@!A1+1", "42"),
    ("=SUM(@!A1:A2)", "83"),
    ("=total*2", "82"),
    ("=IFERROR(@!B3,\"bad\")", "bad"),
    ("=@INDIRECT(\"@!A1\")", "41"),
    ("=@!B3", "#DIV/0!"),
    ("=SUM(@!A:A,@!$A$1)", "124"),
];

const READ_BACK: [(&str, &str); 4] = [
    ("=Reader!C1*2", "14"),
    ("=@!A1+Reader!C1", "48"),
    ("=1/0", "#DIV/0!"),
    ("=A1", "41"),
];

fn quoted(sheet: &str) -> String {
    match sheet {
        PLAIN => PLAIN.to_string(),
        _ => format!("'{}'", sheet.replace('\'', "''")),
    }
}

fn naming(text: &str, sheet: &str) -> String {
    text.replace("@!", &format!("{}!", quoted(sheet)))
}

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn write_source(sheet: &str, path: &Path) {
    let naming = |text: &str| naming(text, sheet);
    // A file holds no `@`: the readers add it to a function that may give several cells.
    let result = |(text, shown): (&str, &str)| {
        Formula::new(naming(text).replace("=@", "=")).set_result(shown)
    };
    let mut source = Source::new();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    for (row, formula) in (0..).zip(READING) {
        reader.write_formula(row, 0, result(formula)).unwrap();
    }
    reader.write_number(0, 2, 7).unwrap();
    let doubled = Formula::new(naming("=@!A1:A2*2")).set_result("82");
    reader.write_array_formula(0, 3, 1, 3, doubled).unwrap();
    reader
        .write_url(0, 4, naming("internal:@!A1").as_str())
        .unwrap();
    let rule = ConditionalFormatFormula::new()
        .set_rule(Formula::new(naming("=@!$A$1>0")))
        .set_format(Format::new().set_bold());
    reader.add_conditional_format(0, 2, 2, 2, &rule).unwrap();
    let list = DataValidation::new().allow_list_formula(Formula::new(naming("=@!$A$1:$A$2")));
    reader.add_data_validation(3, 2, 3, 2, &list).unwrap();

    let data = source.add_worksheet().set_name(sheet).unwrap();
    data.write_number(0, 0, 41).unwrap();
    data.write_number(1, 0, 42).unwrap();
    for (row, formula) in (0..).zip(READ_BACK) {
        data.write_formula(row, 1, result(formula)).unwrap();
    }
    data.set_print_area(0, 0, 3, 1).unwrap();
    data.autofilter(0, 0, 3, 1).unwrap();
    source.define_name("total", &naming("=@!$A$1")).unwrap();
    source.save(path).unwrap();
}

fn save(book: &Workbook, path: &Path, target: SaveTarget) {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
}

fn cells(book: &Workbook) -> Vec<(String, String)> {
    let mut cells = Vec::new();
    for sheet in [READER, DATA] {
        for column in ["A", "B", "C", "D"] {
            for row in 1..=READING.len() {
                let cell = at(&format!("{column}{row}"));
                cells.push((book.input(sheet, cell), book.cell(sheet, cell).text));
            }
        }
    }
    let names = book.defined_names().into_iter();
    cells.extend(names.map(|name| (name.name, name.refers_to)));
    cells
}

fn named(cells: Vec<(String, String)>, sheet: &str) -> Vec<(String, String)> {
    let naming = |text: String| text.replace("Plain!", &format!("{}!", quoted(sheet)));
    cells
        .into_iter()
        .map(|(input, text)| (naming(input), naming(text)))
        .collect()
}

// Every text and attribute of the workbook and its sheets, with `sheet` written as `Plain`.
fn written(path: &Path, sheet: &str) -> Vec<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut found = Vec::new();
    for part in [
        "xl/workbook.xml",
        "xl/worksheets/sheet1.xml",
        "xl/worksheets/sheet2.xml",
    ] {
        let mut xml = String::new();
        let mut entry = archive.by_name(part).unwrap();
        entry.read_to_string(&mut xml).unwrap();
        let document = roxmltree::Document::parse(&xml).unwrap();
        for node in document.descendants() {
            let attributes = node.attributes().map(|attribute| attribute.value());
            let own = node.text().filter(|_| node.is_text());
            found.extend(attributes.chain(own).map(|text| match text == sheet {
                true => PLAIN.to_string(),
                false => text.replace(&quoted(sheet), PLAIN),
            }));
        }
    }
    found.sort();
    found
}

#[test]
fn both_readers_open_the_sheet_and_the_formulas_to_and_from_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    for sheet in NAMES.into_iter().chain([PLAIN]) {
        write_source(sheet, &path);
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
            assert_eq!(book.sheets()[1].name, sheet);
            let assert_shows = |book: &Workbook, when: &str| {
                for (id, column, formulas) in
                    [(READER, "A", &READING[..]), (DATA, "B", &READ_BACK[..])]
                {
                    for (row, (formula, shown)) in (1..).zip(formulas) {
                        let cell = at(&format!("{column}{row}"));
                        let formula = naming(formula, sheet);
                        assert_eq!(book.input(id, cell), formula, "{reader:?} {when}");
                        let text = book.cell(id, cell).text;
                        assert_eq!(text, *shown, "{sheet} {formula} {reader:?} {when}");
                    }
                }
            };
            assert_shows(&book, "opened");
            for (id, cell) in [(DATA, "A1"), (READER, "C1")] {
                let before = book.input(id, at(cell));
                book.set_input(id, at(cell), "0").unwrap();
                book.set_input(id, at(cell), &before).unwrap();
            }
            assert_shows(&book, "calculated again");
        }
    }
}

#[test]
fn every_save_writes_what_it_writes_for_a_plain_name() {
    let dir = tempfile::tempdir().unwrap();
    let files_of = |sheet: &str| {
        let path = dir.path().join("book.xlsx");
        write_source(sheet, &path);
        let mut book = open_xlsx(&path).unwrap().workbook;
        let mut files = Vec::new();
        for (target, value) in [(SaveTarget::Copy, "9"), (SaveTarget::Document, "8")] {
            book.set_input(DATA, at("A1"), value).unwrap();
            let saved = match target {
                SaveTarget::Copy => dir.path().join("copy.xlsx"),
                SaveTarget::Document => path.clone(),
            };
            save(&book, &saved, target);
            for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
                let again = open_xlsx_with(&saved, reader).unwrap().workbook;
                assert_eq!(cells(&again), cells(&book), "{sheet} {reader:?} {target:?}");
            }
            files.push(written(&saved, sheet));
        }
        files
    };
    let plain = files_of(PLAIN);
    for sheet in NAMES {
        assert_eq!(files_of(sheet), plain, "{sheet}");
    }
}

#[test]
fn a_rename_to_and_from_such_a_name_is_undone_redone_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let copy = dir.path().join("copy.xlsx");
    write_source(PLAIN, &path);
    // A sheet named inside a text is not renamed, so INDIRECT is left out.
    let without_text = |book: &mut Workbook| book.set_input(READER, at("A5"), "").unwrap();
    let mut opened = open_xlsx(&path).unwrap().workbook;
    without_text(&mut opened);
    let plain = cells(&opened);
    for sheet in NAMES {
        for (from, to) in [(PLAIN, sheet), (sheet, PLAIN), (sheet, "b!'c!")] {
            write_source(from, &path);
            let mut book = open_xlsx(&path).unwrap().workbook;
            without_text(&mut book);
            let before = named(plain.clone(), from);
            let after = named(plain.clone(), to);
            assert_eq!(cells(&book), before, "{from}");
            book.rename_sheet(DATA, to).unwrap();
            assert_eq!(cells(&book), after, "{from} to {to}");
            book.undo().unwrap();
            assert_eq!(cells(&book), before, "{from} to {to} undone");
            book.redo().unwrap();
            assert_eq!(cells(&book), after, "{from} to {to} redone");
            for (saved, target) in [(&copy, SaveTarget::Copy), (&path, SaveTarget::Document)] {
                save(&book, saved, target);
                let again = open_xlsx(saved).unwrap().workbook;
                assert_eq!(cells(&again), after, "{from} to {to} {target:?}");
            }
        }
    }
}

// Spec: a file opened with conditional formatting rules left out for their memory is saved with
// every rule, over the cells an edit moved them to, as if all of them were shown.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use ironcalc::base::open_budget::BUDGET_VARIABLE;
use rust_xlsxwriter::{ConditionalFormatFormula, Format, Image, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, RowIdx, SheetId};

mod support;
use support::pixel_png::PIXEL_PNG;

const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const SHEET: SheetId = SheetId(0);
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const ROWS: u32 = 2000;
// Each takes some 350 KB, so about half of them fit in the budget.
const RULES: u32 = 32;
const BUDGET_MB: &str = "8";
const SOURCE: &str = "source.xlsx";
const FOLDER_VARIABLE: &str = "ZENKAI_TEST_RULES_LEFT_OUT";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    EveryRule,
    SomeRules,
}

// Every rule formats all of A1:A2000. The picture is lost when a save writes every part.
fn source(path: &Path) {
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    for row in 0..ROWS {
        sheet.write_number(row, 0, 100).unwrap();
    }
    for value in 0..RULES {
        let rule = ConditionalFormatFormula::new()
            .set_rule(format!("$A1>{value}").as_str())
            .set_format(Format::new().set_background_color(0x10_00_00 + value));
        sheet
            .add_conditional_format(0, 0, ROWS - 1, 0, &rule)
            .unwrap();
    }
    let picture = Image::new_from_buffer(&PIXEL_PNG).unwrap();
    book.add_worksheet().insert_image(5, 5, &picture).unwrap();
    book.save(path).unwrap();
}

fn assert_shows(book: &Workbook, shown: Shown, what: &str) {
    let left_out = book.conditional_formatting_rules_left_out();
    match shown {
        Shown::EveryRule => assert_eq!(left_out, 0, "{what}"),
        Shown::SomeRules => {
            assert!(
                (1..RULES as usize).contains(&left_out),
                "{what}: {left_out}"
            );
        }
    }
}

fn save(book: &Workbook, path: &Path, lost: &[Unsupported]) {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    assert_eq!(snapshot.dropped(), lost);
    save_xlsx(snapshot).unwrap();
}

// A cell with rules and one without, and a row inside the area of the rules.
fn edit(book: &mut Workbook, row: i64) {
    for (a1, value) in [("A5", "-1"), ("B3", "7")] {
        let cell = CellPos::parse_a1(a1).unwrap();
        book.set_input(SHEET, cell, value).unwrap();
    }
    book.insert_rows(SHEET, RowIdx::clamped(row), 1).unwrap();
}

// IronCalc's reader leaves no file to copy from, so its first save writes every part.
fn lost_by_the_first_save(reader: XlsxReader) -> &'static [Unsupported] {
    match reader {
        XlsxReader::IronCalc => &[Unsupported::Images],
        XlsxReader::Fast | XlsxReader::Shadow => &[],
    }
}

// The file as it was after each of the two saves.
fn saves(folder: &Path, reader: XlsxReader, shown: Shown) -> [PathBuf; 2] {
    ["opened", "woken"].map(|book| folder.join(format!("{reader:?}-{shown:?}-{book}.xlsx")))
}

fn edit_and_save(folder: &Path, reader: XlsxReader, shown: Shown) {
    let [first, second] = saves(folder, reader, shown);
    let path = folder.join(format!("{reader:?}-{shown:?}.xlsx"));
    std::fs::copy(folder.join(SOURCE), &path).unwrap();
    let opened = open_xlsx_with(&path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    let mut book = opened.workbook;
    assert_shows(&book, shown, "opened");
    edit(&mut book, 9);
    assert_shows(&book, shown, "edited");
    save(&book, &path, lost_by_the_first_save(reader));
    std::fs::copy(&path, first).unwrap();

    let dump = path.with_extension("dump");
    let kept = book.hibernate(&dump).unwrap();
    drop(book);
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    assert_shows(&woken, shown, "woken");
    edit(&mut woken, 19);
    save(&woken, &path, &[]);
    std::fs::copy(&path, second).unwrap();
}

fn parts(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().to_string(), bytes)
        })
        .collect()
}

// The budget of the open is read from the environment, which a test cannot change for itself.
#[test]
#[ignore = "run with a small budget by the test below"]
fn in_a_small_budget() {
    let Some(folder) = std::env::var_os(FOLDER_VARIABLE) else {
        return;
    };
    for reader in READERS {
        edit_and_save(Path::new(&folder), reader, Shown::SomeRules);
    }
}

#[test]
fn a_file_opened_without_some_rules_is_edited_and_saved_with_all_of_them() {
    let dir = tempfile::tempdir().unwrap();
    source(&dir.path().join(SOURCE));
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["in_a_small_budget", "--exact", "--ignored"])
        .env(BUDGET_VARIABLE, BUDGET_MB)
        .env(FOLDER_VARIABLE, dir.path())
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success(), "{told}");
    assert!(told.contains("1 passed"), "{told}");

    for reader in READERS {
        edit_and_save(dir.path(), reader, Shown::EveryRule);
        let [some, every] = [Shown::SomeRules, Shown::EveryRule]
            .map(|shown| saves(dir.path(), reader, shown).map(|path| parts(&path)));
        for (step, (some, every)) in some.iter().zip(&every).enumerate() {
            let what = format!("{reader:?}, save {step}");
            let sheet = String::from_utf8(some[SHEET_PART].clone()).unwrap();
            assert_eq!(sheet.matches("<cfRule").count(), RULES as usize, "{what}");
            let area = format!(r#"sqref="A1:A{}""#, ROWS as usize + 1 + step);
            assert!(sheet.contains(&area), "{what}: {area}");
            let copied = lost_by_the_first_save(reader).is_empty();
            assert_eq!(some.contains_key("xl/media/image1.png"), copied, "{what}");
            assert!(some == every, "{what}: the files differ");
        }
    }
}

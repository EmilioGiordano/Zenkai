// An error value typed or pasted, not the result of a formula, that Excel has no code for is
// saved as #VALUE!. The save says so, and only when it is the one that changes the value.
use std::path::{Path, PathBuf};

use zenkai_engine::{Engine, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx};

use super::support::part;
use super::{DATA, MAIN, MAIN_PART, at, base_file, file_with_cells, type_own_codes};

const LOST: [Unsupported; 1] = [Unsupported::ErrorValues];
const OWN: [&str; 5] = ["#CIRC!", "#SPILL!", "#CALC!", "#N/IMPL!", "#ERROR!"];
const OF_EXCEL: [&str; 7] = [
    "#REF!", "#NAME?", "#VALUE!", "#DIV/0!", "#N/A", "#NUM!", "#NULL!",
];
const WAYS: [&str; 5] = ["rows", "sheet", "package", "recovery copy", "new workbook"];

// The workbook, edited, and what makes a save of it go each way.
fn edited(dir: &Path, way: &str, edit: impl Fn(&mut Workbook)) -> (Workbook, PathBuf) {
    let file = dir.join("book.xlsx");
    let mut book = match way {
        "new workbook" => {
            let mut book = Workbook::new_empty().unwrap();
            book.add_sheet().unwrap();
            book
        }
        _ => {
            base_file(&file);
            open_xlsx(&file).unwrap().workbook
        }
    };
    edit(&mut book);
    match way {
        "sheet" => book.set_frozen(MAIN, 1, 0).unwrap(),
        // The base file has no part for texts, so one makes the save write every part.
        "package" => book.set_input(MAIN, at("J1"), "texto").unwrap(),
        _ => {}
    }
    (book, file)
}

fn told(book: &Workbook, file: &Path, way: &str) -> Vec<Unsupported> {
    let (path, target) = match way {
        "recovery copy" => (file.with_file_name("copy.xlsx"), SaveTarget::Copy),
        _ => (file.to_path_buf(), SaveTarget::Document),
    };
    let snapshot = book.save_snapshot(&path, target).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

fn told_after(way: &str, edit: impl Fn(&mut Workbook)) -> Vec<Unsupported> {
    let dir = tempfile::tempdir().unwrap();
    let (book, file) = edited(dir.path(), way, edit);
    told(&book, &file, way)
}

#[test]
fn an_error_value_the_save_changes_is_told_before_it_whatever_way_it_writes() {
    for way in WAYS {
        for code in OWN {
            let typed = |book: &mut Workbook| {
                book.set_input(MAIN, at("C1"), code).unwrap();
                assert_eq!(book.cell(MAIN, at("C1")).text, code);
            };
            assert_eq!(told_after(way, typed), LOST, "{way} {code}");
        }
        for code in OF_EXCEL {
            let typed = |book: &mut Workbook| book.set_input(MAIN, at("C1"), code).unwrap();
            assert_eq!(told_after(way, typed), [], "{way} {code}");
        }
    }
}

#[test]
fn an_error_value_pasted_and_undone_is_not_told() {
    for way in WAYS {
        let undone = |book: &mut Workbook| {
            book.set_input(MAIN, at("C1"), "#SPILL!").unwrap();
            book.undo().unwrap();
        };
        assert_eq!(told_after(way, undone), [], "{way}");
        let redone = |book: &mut Workbook| {
            undone(book);
            book.redo().unwrap();
        };
        assert_eq!(told_after(way, redone), LOST, "{way}");
    }
}

#[test]
fn a_formula_that_shows_one_of_those_codes_is_not_told() {
    let formulas = |book: &mut Workbook| {
        type_own_codes(book);
        for (cell, typed) in [
            ("E1", "=SEQUENCE(3)"),
            ("E2", "7"),
            ("F1", "=FILTER(A1:A3,A1:A3>100)"),
            ("G1", "=C1:C3"),
        ] {
            book.set_input(MAIN, at(cell), typed).unwrap();
        }
        for (cell, code) in [("E1", "#SPILL!"), ("C1", "#CIRC!"), ("G2", "#N/IMPL!")] {
            assert_eq!(book.cell(MAIN, at(cell)).text, code);
        }
    };
    for way in WAYS {
        assert_eq!(told_after(way, formulas), [], "{way}");
    }
}

#[test]
fn a_value_the_file_already_holds_changed_is_told_once() {
    let dir = tempfile::tempdir().unwrap();
    let (mut book, file) = edited(dir.path(), "rows", |book| {
        book.set_input(MAIN, at("C1"), "#SPILL!").unwrap();
    });
    assert_eq!(told(&book, &file, "rows"), LOST);
    let sheet = part(&file, MAIN_PART);

    book.set_input(DATA, at("C1"), "5").unwrap();
    assert_eq!(told(&book, &file, "rows"), [], "another sheet");
    assert_eq!(part(&file, MAIN_PART), sheet);
    book.set_input(MAIN, at("D1"), "5").unwrap();
    assert_eq!(told(&book, &file, "rows"), [], "its row");
    book.set_frozen(MAIN, 1, 0).unwrap();
    assert_eq!(told(&book, &file, "sheet"), [], "its sheet");
    book.set_input(MAIN, at("D2"), "texto").unwrap();
    assert_eq!(told(&book, &file, "package"), [], "every part");
    assert_eq!(told(&book, &file, "recovery copy"), [], "a copy");

    book.set_input(DATA, at("D1"), "#CALC!").unwrap();
    assert_eq!(told(&book, &file, "rows"), LOST, "a new one");
    book.move_sheet(DATA, 0).unwrap();
    assert_eq!(told(&book, &file, "package"), [], "a moved sheet");
    assert_eq!(told(&book, &file.with_file_name("a.xlsx"), "rows"), []);
}

// An earlier Zenkai wrote the code itself, which Excel refuses, so its sheet is written again.
#[test]
fn a_code_the_file_holds_is_told_by_the_save_that_changes_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("old.xlsx");
    file_with_cells(&file, |row| match row {
        1 => r##"<c r="B1" t="e"><v>#CIRC!</v></c>"##.to_string(),
        _ => String::new(),
    });
    let book = open_xlsx(&file).unwrap().workbook;
    assert_eq!(told(&book, &file, "rows"), LOST);
    assert!(part(&file, MAIN_PART).contains(r##"<c r="B1" t="e"><v>#VALUE!</v></c>"##));
    assert_eq!(told(&book, &file, "rows"), []);
}

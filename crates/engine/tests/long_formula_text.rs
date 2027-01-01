// Spec: a formula as long as Excel takes opens, is read, copied, found, saved and closed by a
// thread with a stack of 1 MB, as that of a window.
#![allow(clippy::unwrap_used)]

use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::thread;

use zenkai_engine::find::{Case, Extent, LookIn, Matcher, Scope, Search, SearchOrder, search};
use zenkai_engine::{
    Engine, EngineError, GoalSeek, SaveTarget, Workbook, XlsxReader, open_xlsx_with,
    run_with_engine_stack, save_xlsx,
};
use zenkai_types::{CellPos, Language, Range, SheetId};

const SHEET: SheetId = SheetId(0);
const LONGEST: usize = 8_192;
const SMALL_STACK: usize = 1 << 20;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn on_a_small_stack<T: Send>(job: impl FnOnce() -> T + Send) -> T {
    thread::scope(|scope| {
        let thread = thread::Builder::new()
            .stack_size(SMALL_STACK)
            .spawn_scoped(scope, job);
        thread.unwrap().join().unwrap()
    })
}

// As the app runs an edit.
fn edit(book: &mut Workbook, change: impl FnOnce(&mut Workbook) -> Result<(), EngineError> + Send) {
    run_with_engine_stack(|| change(book)).unwrap();
}

// Each begins by reading B1.
fn formulas() -> Vec<String> {
    let mut formulas: Vec<String> = ["+", "-", "*", "&", "^", "="]
        .iter()
        .map(|operator| format!("=B1{}", format!("{operator}1").repeat((LONGEST - 3) / 2)))
        .collect();
    formulas.push(format!("=B1{}", "%".repeat(LONGEST - 3)));
    let nested = (0..256).fold("1".to_string(), |inner, _| format!("(1=1&1+1*1^{inner}%)"));
    formulas.push(format!("=B1&{nested}"));
    formulas
}

fn cell_of(index: usize) -> CellPos {
    at(&format!("A{}", index + 1))
}

fn assert_read(book: &Workbook, formulas: &[String]) {
    let areas = [Range::new(at("A1"), cell_of(formulas.len() - 1))];
    for (index, formula) in formulas.iter().enumerate() {
        let (cell, start) = (cell_of(index), &formula[..12]);
        assert!(&book.input(SHEET, cell) == formula, "{start}");
        for language in [Language::English, Language::Spanish] {
            assert!(&book.edit_text(SHEET, cell, language) == formula, "{start}");
        }
        let precedents = book.direct_precedents(SHEET, cell);
        assert_eq!(precedents, [(SHEET, Range::single(at("B1")))], "{start}");
        let look_for = Search {
            matcher: Matcher::new(formula, Case::Match, Extent::Whole).unwrap(),
            look_in: LookIn::Formulas,
            order: SearchOrder::ByRows,
            scope: Scope::Sheets(vec![SHEET]),
            language: Language::English,
        };
        let found = search(book, &look_for, &AtomicBool::new(false)).unwrap();
        assert_eq!(found.found.len(), 1, "{start}");
    }
    book.copy(SHEET, areas[0]).unwrap();
    book.direct_dependents(SHEET, at("B1"));
    assert_eq!(book.unparsed_formulas(), 0);
}

#[test]
#[ignore = "run on its own by the test below"]
fn reads_of_the_longest_formulas() {
    let formulas = formulas();
    let mut book = Workbook::new_empty().unwrap();
    edit(&mut book, |book| {
        book.set_input(SHEET, at("B1"), "1")?;
        for (index, formula) in formulas.iter().enumerate() {
            book.set_input(SHEET, cell_of(index), formula)?;
        }
        Ok(())
    });
    on_a_small_stack(|| {
        assert_read(&book, &formulas);
        let request = GoalSeek {
            sheet: SHEET,
            set: cell_of(0),
            target: 5_000.0,
            change: at("B1"),
        };
        let sought = book.goal_seek(request, &AtomicBool::new(false)).unwrap();
        assert!(sought.found);
    });

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("book.xlsx");
    on_a_small_stack(|| {
        save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    });
    edit(&mut book, |book| {
        let copied = book.copy(SHEET, Range::single(at("A1")))?;
        book.paste(SHEET, at("A20"), &copied, false)?;
        book.undo()?;
        book.insert_rows(SHEET, at("A1").row, 1)?;
        book.undo()
    });
    on_a_small_stack(move || {
        assert_read(&book, &formulas);
        drop(book);
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let opened = open_xlsx_with(&path, reader).unwrap();
            assert_eq!(opened.fallback, None);
            assert_read(&opened.workbook, &formulas);
        }
    });
}

#[test]
fn the_longest_formulas_are_read_on_a_small_stack() {
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["reads_of_the_longest_formulas", "--exact", "--ignored"])
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&child.stdout);
    let errors = String::from_utf8_lossy(&child.stderr);
    assert_eq!(child.status.code(), Some(0), "{told}{errors}");
    assert!(told.contains("1 passed"), "{told}{errors}");
}

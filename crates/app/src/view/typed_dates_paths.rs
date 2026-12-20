use gpui_kit::TestAppContext;
use zenkai_engine::{Engine, Workbook, YearlessDates};
use zenkai_types::{CellPos, Language, Range, SheetId, ValueKind};

use super::enter_text;
use super::harness::Harness;

const SHEET: SheetId = SheetId(0);

fn a1() -> CellPos {
    CellPos::default()
}

fn typed_in(language: Language) -> YearlessDates {
    YearlessDates {
        language,
        this_year: 2026,
    }
}

fn serial(iso: &str) -> f64 {
    let mut control = Workbook::new_empty().unwrap();
    control.set_input(SHEET, a1(), iso).unwrap();
    control.cell(SHEET, a1()).number.unwrap()
}

fn book_in(language: Language) -> Workbook {
    let mut wb = Workbook::new_empty().unwrap();
    wb.set_display_language(language);
    wb
}

fn number_at(app: &mut Harness<'_>, a1: &str) -> Option<f64> {
    app.with_workbook(|workbook, sheet| workbook.cell(sheet, CellPos::parse_a1(a1).unwrap()).number)
}

// Issue 531: Excel es-ES reads a full date day first, as it reads a day and month.
#[test]
fn a_typed_full_date_reads_in_the_order_of_the_interface_language() {
    for (language, iso, code) in [
        (Language::Spanish, "2026-02-01", "d/m/yyyy"),
        (Language::English, "2026-01-02", "m/d/yyyy"),
    ] {
        let mut wb = book_in(language);
        enter_text(&mut wb, SHEET, a1(), "1/2/2026", typed_in(language)).unwrap();
        let cell = wb.cell(SHEET, a1());
        assert_eq!(cell.number, Some(serial(iso)), "{language:?}");
        assert_eq!(cell.style.num_fmt, code, "{language:?}");
        wb.undo().unwrap();
        let undone = wb.cell(SHEET, a1());
        assert_eq!(undone.kind, ValueKind::Empty, "{language:?}");
        assert_eq!(undone.style.num_fmt, "general", "{language:?}");
    }
}

#[test]
fn a_dd_mmm_date_shows_the_month_names_of_the_interface_language() {
    for (language, shown) in [(Language::Spanish, "01-abr"), (Language::English, "01-Apr")] {
        let mut wb = book_in(language);
        wb.set_number_format(SHEET, Range::single(a1()), "dd-mmm")
            .unwrap();
        enter_text(&mut wb, SHEET, a1(), "2026-04-01", typed_in(language)).unwrap();
        let cell = wb.cell(SHEET, a1());
        assert_eq!(cell.text, shown);
        assert_eq!(cell.style.num_fmt, "dd-mmm");
    }
}

#[test]
fn one_half_typed_into_a_fraction_cell_is_a_number() {
    for language in [Language::English, Language::Spanish] {
        let mut wb = book_in(language);
        wb.set_number_format(SHEET, Range::single(a1()), "# ?/?")
            .unwrap();
        enter_text(&mut wb, SHEET, a1(), "1/2", typed_in(language)).unwrap();
        let cell = wb.cell(SHEET, a1());
        assert_eq!(cell.number, Some(0.5), "{language:?}");
        assert_eq!(cell.style.num_fmt, "# ?/?", "{language:?}");
    }
}

// F2 then Enter on a date leaves it as it was: the editor starts from the short date, not
// from `15-Mar`, which would read back as a day of this year.
#[gpui_kit::test]
fn editing_a_date_and_pressing_enter_keeps_the_day(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, a1(), "2025-03-15").unwrap();
    book.set_number_format(SHEET, Range::single(a1()), "d-mmm")
        .unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A1");
    app.press("f2");
    app.press("enter");
    assert_eq!(number_at(&mut app, "A1"), Some(serial("2025-03-15")));
    assert_eq!(app.input("A1"), "15-Mar");

    app.select("B1");
    app.press("f2");
    app.type_text("1/2/2026");
    app.press("enter");
    assert_eq!(number_at(&mut app, "B1"), Some(serial("2026-01-02")));
    app.select("B1");
    app.press("f2");
    app.press("enter");
    assert_eq!(number_at(&mut app, "B1"), Some(serial("2026-01-02")));
}

use gpui_kit::{ClipboardItem, TestAppContext};
use zenkai_engine::{Engine, Workbook, YearlessDates};
use zenkai_types::{CellPos, Language, Range, SheetId, ValueKind};

use super::enter_text;
use super::harness::Harness;
use crate::actions;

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

// Issue 747: through the cell editor, the formula bar and Ctrl+Enter.
#[gpui_kit::test]
fn a_time_typed_anywhere_is_a_number(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select("A1");
    app.press("f2");
    app.type_text("10:30");
    app.press("enter");
    assert_eq!(number_at(&mut app, "A1"), Some(0.4375));
    assert_eq!(app.input("A1"), "10:30");
    app.undo();
    assert_eq!(number_at(&mut app, "A1"), None);
    assert_eq!(app.input("A1"), "");

    app.select("B1");
    app.update_in(|workspace, window, cx| workspace.open_formula_bar(window, cx));
    app.type_text("10:30 PM");
    app.press("enter");
    assert_eq!(number_at(&mut app, "B1"), Some(0.9375));

    app.select("C1:C2");
    app.commit_to_selection("25:30");
    assert_eq!(number_at(&mut app, "C2"), Some(1.0625));
}

// The value has a fraction of a second, which the editor does not show.
#[gpui_kit::test]
fn editing_a_time_and_pressing_enter_keeps_its_day_and_seconds(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, a1(), "44730.9923613").unwrap();
    book.set_number_format(SHEET, Range::single(a1()), "h:mm")
        .unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A1");
    app.press("f2");
    app.press("enter");
    assert_eq!(number_at(&mut app, "A1"), Some(44_730.992_361_3));
}

fn shown_as(cells: &[(&str, f64, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    for (at, value, code) in cells {
        let pos = CellPos::parse_a1(at).unwrap();
        book.set_input(SHEET, pos, &value.to_string()).unwrap();
        book.set_number_format(SHEET, Range::single(pos), code)
            .unwrap();
    }
    book
}

// A1 and C1 hold 10:30:45 and show `10:30`; B1 holds 18 June 2022 at 23:49 and shows its date.
fn hidden_parts() -> Workbook {
    let time = 37_845.0 / 86_400.0;
    shown_as(&[
        ("A1", time, "h:mm"),
        ("B1", 44_730.992_361_111_1, "m/d/yyyy"),
        ("C1", time, "h:mm"),
    ])
}

#[gpui_kit::test]
fn typing_the_text_a_cell_shows_drops_what_it_hides(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, hidden_parts());
    assert_eq!(app.input("A1"), "10:30");
    assert_eq!(app.input("B1"), "6/18/2022");
    app.select("A1");
    app.type_text("10:30");
    app.press("enter");
    assert_eq!(number_at(&mut app, "A1"), Some(0.4375));
    app.select("B1");
    app.type_text("6/18/2022");
    app.press("enter");
    assert_eq!(number_at(&mut app, "B1"), Some(44_730.0));
}

#[gpui_kit::test]
fn ctrl_enter_of_the_text_a_cell_shows_drops_what_each_cell_hides(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, hidden_parts());
    for (range, cells, text, value) in [
        ("A1:B1", ["A1", "B1"], "10:30", 0.4375),
        ("B1:C1", ["B1", "C1"], "10:30", 0.4375),
        ("A1:B1", ["A1", "B1"], "6/18/2022", 44_730.0),
        ("B1:C1", ["B1", "C1"], "6/18/2022", 44_730.0),
    ] {
        app.select(range);
        app.commit_to_selection(text);
        for at in cells {
            assert_eq!(number_at(&mut app, at), Some(value), "{text} at {at}");
        }
        app.undo();
    }
}

#[gpui_kit::test]
fn typing_a_time_to_the_second_keeps_only_the_fraction_of_that_second(cx: &mut TestAppContext) {
    let value = 37_845.25 / 86_400.0;
    let mut app = Harness::open(cx, shown_as(&[("A1", value, "h:mm")]));
    app.select("A1");
    app.type_text("10:30:45 AM");
    app.press("enter");
    assert_eq!(number_at(&mut app, "A1"), Some(value));
    app.select("A1");
    app.type_text("10:30:46 AM");
    app.press("enter");
    assert_eq!(number_at(&mut app, "A1"), Some(37_846.0 / 86_400.0));
}

// Issue 748: a cell that shows `23:49` is edited as its whole date and time.
#[gpui_kit::test]
fn the_formula_bar_and_f2_start_from_the_whole_date_and_time(cx: &mut TestAppContext) {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, a1(), "44730.9923611111").unwrap();
    book.set_number_format(SHEET, Range::single(a1()), "h:mm")
        .unwrap();
    let mut app = Harness::open(cx, book);
    app.select("A1");
    let whole = "6/18/2022  11:49:00 PM";
    assert_eq!(
        app.update(|workspace, _| workspace.active_input.to_string()),
        whole
    );
    app.press("f2");
    let editor = app.update(|workspace, cx| {
        let grid = workspace.grid.read(cx);
        grid.editor().map(|editor| editor.text.clone())
    });
    assert_eq!(editor.as_deref(), Some(whole));
    app.press("backspace");
    app.press("backspace");
    app.type_text("AM");
    app.press("enter");
    assert_eq!(
        number_at(&mut app, "A1"),
        Some(44_730.0 + 42_540.0 / 86_400.0)
    );
    assert_eq!(app.input("A1"), "11:49");
}

// Issue 786: dragging the handle and filling down to the data beside it, from a typed time.
#[gpui_kit::test]
fn a_typed_time_fills_by_the_hour(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    app.select("A1");
    app.type_text("10:30");
    app.press("enter");
    app.drag_fill_handle("A1", "A1:A3");
    assert_eq!(app.input("A3"), "12:30");
    assert_eq!(number_at(&mut app, "A3"), Some(750.0 / 1_440.0));

    app.select("B1");
    app.type_text("23:30");
    app.press("enter");
    app.select("B1");
    app.dispatch(actions::FillDownToData);
    assert_eq!(app.input("B3"), "1:30");
    assert_eq!(number_at(&mut app, "B3"), Some(1.0 + 90.0 / 1_440.0));
    assert_eq!(number_at(&mut app, "B4"), None);
}

// Issue 797: the same two ways of filling, from a typed percent and a typed dollar amount.
#[gpui_kit::test]
fn typed_percents_and_dollars_fill_with_their_format(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    for (a1, text) in [("A1", "10%"), ("A2", "20%"), ("B1", "$10")] {
        app.select(a1);
        app.type_text(text);
        app.press("enter");
    }
    let shown = |app: &mut Harness<'_>, a1: &str| {
        let pos = CellPos::parse_a1(a1).unwrap();
        app.with_workbook(|workbook, sheet| workbook.cell(sheet, pos).text)
    };
    app.drag_fill_handle("A1:A2", "A1:A4");
    assert_eq!(["A3", "A4"].map(|a1| shown(&mut app, a1)), ["30%", "40%"]);

    app.select("B1");
    app.dispatch(actions::FillDownToData);
    let filled = ["B2", "B3", "B4", "B5"].map(|a1| shown(&mut app, a1));
    assert_eq!(filled, ["$11", "$12", "$13", ""]);
    app.undo();
    assert_eq!(shown(&mut app, "B2"), "");
    app.undo();
    assert_eq!(shown(&mut app, "A3"), "");

    app.ctrl_drag_fill_handle("A1:A2", "A1:A4");
    assert_eq!(["A3", "A4"].map(|a1| shown(&mut app, a1)), ["10%", "20%"]);
    app.ctrl_drag_fill_handle("B1", "B1:B3");
    assert_eq!(["B2", "B3"].map(|a1| shown(&mut app, a1)), ["$10", "$10"]);
}

#[gpui_kit::test]
fn a_time_after_a_sign_pasted_from_outside_is_text(cx: &mut TestAppContext) {
    let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
    let pasted = "-10:30\t+10:30\n-10:30:15\t-10:300";
    app.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(pasted.to_string())));
    app.select("A1");
    app.dispatch(actions::Paste);
    for (a1, text) in [
        ("A1", "-10:30"),
        ("B1", "+10:30"),
        ("A2", "-10:30:15"),
        ("B2", "-10:300"),
    ] {
        assert_eq!(app.input(a1), text);
        let kind = app.with_workbook(|workbook, sheet| {
            workbook.cell(sheet, CellPos::parse_a1(a1).unwrap()).kind
        });
        assert_eq!(kind, ValueKind::Text, "{text}");
    }
}

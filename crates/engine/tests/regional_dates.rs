// Issue 531: under the Spanish interface a date typed with its year reads day first and date
// formats show Spanish month names, as in Excel es-ES; `1/2` typed into a fraction cell is one
// half. Formulas, number separators and the saved file stay as they are in English.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use zenkai_engine::{Engine, Workbook, YearlessDates, open_xlsx};
use zenkai_types::{CellPos, Language, Range, SheetId, ValueKind};

const SHEET: SheetId = SheetId(0);
const LANGUAGES: [Language; 2] = [Language::English, Language::Spanish];

fn dates(language: Language) -> YearlessDates {
    YearlessDates {
        language,
        this_year: 2026,
    }
}

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn serial(iso: &str) -> f64 {
    let mut control = Workbook::new_empty().unwrap();
    control.set_input(SHEET, at("A1"), iso).unwrap();
    control.cell(SHEET, at("A1")).number.unwrap()
}

fn book_in(language: Language) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_display_language(language);
    book
}

fn formatted(code: &str, language: Language) -> Workbook {
    let mut book = book_in(language);
    book.set_number_format(SHEET, Range::single(at("A1")), code)
        .unwrap();
    book
}

fn typed(text: &str, language: Language) -> Workbook {
    let mut book = book_in(language);
    book.enter_typed(SHEET, at("A1"), text, dates(language))
        .unwrap();
    book
}

#[test]
fn a_full_date_reads_in_the_order_of_the_language() {
    for (text, language, iso, code) in [
        ("1/2/2026", Language::Spanish, "2026-02-01", "d/m/yyyy"),
        ("1/2/2026", Language::English, "2026-01-02", "m/d/yyyy"),
        ("31-12-2026", Language::Spanish, "2026-12-31", "dd-mm-yyyy"),
        ("05/02/26", Language::Spanish, "2026-02-05", "dd/mm/yy"),
        ("1-feb-2026", Language::Spanish, "2026-02-01", "d-mmm-yyyy"),
        ("1/13/2026", Language::English, "2026-01-13", "m/dd/yyyy"),
    ] {
        let cell = typed(text, language).cell(SHEET, at("A1"));
        assert_eq!(cell.number, Some(serial(iso)), "{text} in {language:?}");
        assert_eq!(cell.style.num_fmt, code, "{text} in {language:?}");
    }
}

// Excel es-ES keeps these as text: the month is not one, or the name is English.
#[test]
fn what_spanish_cannot_read_day_first_stays_text() {
    for text in ["1/13/2026", "12/31/2026", "Apr-2-2026", "1-Apr-2026"] {
        let book = typed(text, Language::Spanish);
        let cell = book.cell(SHEET, at("A1"));
        assert_eq!(cell.kind, ValueKind::Text, "{text}");
        assert_eq!(cell.text, text);
        assert_eq!(cell.style.num_fmt, "general", "{text}");
    }
}

#[test]
fn a_date_or_text_cell_keeps_its_format() {
    let mut book = formatted("dd/mm/yyyy", Language::Spanish);
    book.enter_typed(SHEET, at("A1"), "1/2/2026", dates(Language::Spanish))
        .unwrap();
    let cell = book.cell(SHEET, at("A1"));
    assert_eq!(cell.number, Some(serial("2026-02-01")));
    assert_eq!(cell.style.num_fmt, "dd/mm/yyyy");
    assert_eq!(cell.text, "01/02/2026");

    let mut book = formatted("@", Language::Spanish);
    book.enter_typed(SHEET, at("A1"), "1/13/2026", dates(Language::Spanish))
        .unwrap();
    assert_eq!(book.input(SHEET, at("A1")), "1/13/2026");
    assert_eq!(book.cell(SHEET, at("A1")).kind, ValueKind::Text);
}

#[test]
fn typing_a_full_date_is_one_undo_step() {
    let mut book = book_in(Language::Spanish);
    book.set_input(SHEET, at("A1"), "old").unwrap();
    let before = book.cell(SHEET, at("A1"));
    book.enter_typed(SHEET, at("A1"), "1/2/2026", dates(Language::Spanish))
        .unwrap();
    let entered = book.cell(SHEET, at("A1"));
    book.undo().unwrap();
    assert_eq!(book.cell(SHEET, at("A1")), before);
    assert_eq!(book.input(SHEET, at("A1")), "old");
    book.redo().unwrap();
    assert_eq!(book.cell(SHEET, at("A1")), entered);
}

#[test]
fn date_formats_show_the_names_of_the_language() {
    for (code, english, spanish) in [
        ("dd-mmm", "15-Jan", "15-ene"),
        ("d-mmm-yy", "15-Jan-26", "15-ene-26"),
        ("dddd d mmmm", "Thursday 15 January", "jueves 15 enero"),
        ("dd/mm/yyyy", "15/01/2026", "15/01/2026"),
    ] {
        for (language, shown) in [(Language::English, english), (Language::Spanish, spanish)] {
            let mut book = formatted(code, language);
            book.set_input(SHEET, at("A1"), "2026-01-15").unwrap();
            assert_eq!(book.cell(SHEET, at("A1")).text, shown, "{code}");
        }
    }
    let mut book = formatted("#,##0.00", Language::Spanish);
    book.set_input(SHEET, at("A1"), "1234.5").unwrap();
    assert_eq!(book.cell(SHEET, at("A1")).text, "1,234.50");
}

#[test]
fn formulas_do_not_change_with_the_language() {
    let mut book = typed("1/2/2026", Language::Spanish);
    for (a1, formula) in [
        ("B1", "=MONTH(A1)"),
        ("C1", "=TEXT(A1,\"mmm\")"),
        ("D1", "=DATEVALUE(\"1/2/2026\")"),
    ] {
        book.set_input(SHEET, at(a1), formula).unwrap();
    }
    assert_eq!(book.cell(SHEET, at("B1")).text, "2");
    assert_eq!(book.cell(SHEET, at("C1")).text, "Feb");
    assert_eq!(
        book.cell(SHEET, at("D1")).number,
        Some(serial("2026-01-02"))
    );
    assert_eq!(book.input(SHEET, at("C1")), "=TEXT(A1,\"mmm\")");
}

#[test]
fn a_fraction_typed_into_a_fraction_cell_is_its_value() {
    for language in LANGUAGES {
        for (code, text, value) in [
            ("# ?/?", "1/2", 0.5),
            ("# ?/?", "3 1/4", 3.25),
            ("# ??/??", "-3/4", -0.75),
        ] {
            let mut book = formatted(code, language);
            book.enter_typed(SHEET, at("A1"), text, dates(language))
                .unwrap();
            let cell = book.cell(SHEET, at("A1"));
            assert_eq!(cell.number, Some(value), "{text} in {language:?}");
            assert_eq!(cell.style.num_fmt, code, "{text} in {language:?}");
        }
        let mut book = formatted("# ?/?", language);
        book.enter_typed(SHEET, at("A1"), "1/0", dates(language))
            .unwrap();
        assert_eq!(book.cell(SHEET, at("A1")).kind, ValueKind::Text);
    }
}

#[test]
fn ctrl_enter_reads_a_full_date_and_a_fraction_in_every_cell() {
    let range = Range::parse_a1("A1:A3").unwrap();
    for text in ["1/2/2026", "1/13/2026", "1/2"] {
        let prepared = || {
            let mut book = book_in(Language::Spanish);
            for (a1, code) in [("A2", "# ?/?"), ("A3", "@")] {
                book.set_number_format(SHEET, Range::single(at(a1)), code)
                    .unwrap();
            }
            book
        };
        let mut filled = prepared();
        filled
            .fill_typed(SHEET, at("A1"), text, range, dates(Language::Spanish))
            .unwrap();
        let mut keyed = prepared();
        for a1 in ["A1", "A2", "A3"] {
            keyed
                .enter_typed(SHEET, at(a1), text, dates(Language::Spanish))
                .unwrap();
        }
        for a1 in ["A1", "A2", "A3"] {
            assert_eq!(
                filled.cell(SHEET, at(a1)),
                keyed.cell(SHEET, at(a1)),
                "{text} at {a1}"
            );
            assert_eq!(
                filled.input(SHEET, at(a1)),
                keyed.input(SHEET, at(a1)),
                "{text} at {a1}"
            );
        }
        filled.undo().unwrap();
        let fresh = prepared();
        for a1 in ["A1", "A2", "A3"] {
            assert_eq!(filled.cell(SHEET, at(a1)), fresh.cell(SHEET, at(a1)));
        }
    }
}

// Through the app's open path. The interface language changes what the grid shows, never
// what the file stores.
#[test]
fn the_saved_value_and_format_do_not_depend_on_the_language() {
    let saved_in = |language: Language| {
        let mut book = formatted("dd-mmm", language);
        book.set_input(SHEET, at("A1"), "2026-01-15").unwrap();
        book.enter_typed(SHEET, at("A2"), "1-feb-2026", dates(Language::Spanish))
            .unwrap();
        book.set_number_format(SHEET, Range::single(at("A3")), "# ?/?")
            .unwrap();
        book.enter_typed(SHEET, at("A3"), "1/2", dates(language))
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        std::fs::write(&path, book.to_xlsx().unwrap()).unwrap();
        let reopened = open_xlsx(&path).unwrap().workbook;
        ["A1", "A2", "A3"].map(|a1| {
            let cell = reopened.cell(SHEET, at(a1));
            (cell.number, cell.style.num_fmt, cell.text)
        })
    };
    let english = saved_in(Language::English);
    assert_eq!(saved_in(Language::Spanish), english);
    assert_eq!(english[0].2, "15-Jan");
    assert_eq!(
        english.map(|(number, code, _)| (number, code)),
        [
            (Some(serial("2026-01-15")), "dd-mmm".to_string()),
            (Some(serial("2026-02-01")), "d-mmm-yyyy".to_string()),
            (Some(0.5), "# ?/?".to_string()),
        ]
    );
}

#[test]
fn the_edit_text_of_other_cells_is_their_input() {
    let mut book = book_in(Language::Spanish);
    for (a1, input) in [
        ("A1", "1.5"),
        ("A2", "=1+1"),
        ("A3", "abc"),
        ("A4", "'1/2/2026"),
    ] {
        book.set_input(SHEET, at(a1), input).unwrap();
    }
    book.set_input(SHEET, at("A5"), "2026-02-01").unwrap();
    book.set_number_format(SHEET, Range::single(at("A5")), "d/m/yyyy h:mm")
        .unwrap();
    for a1 in ["A1", "A2", "A3", "A4", "A5", "A6"] {
        for language in LANGUAGES {
            assert_eq!(
                book.edit_text(SHEET, at(a1), language),
                book.input(SHEET, at(a1)),
                "{a1}"
            );
        }
    }
}

const DATE_ONLY_FORMATS: [&str; 7] = [
    "m/d/yyyy",
    "d/m/yyyy",
    "d-mmm",
    "dd-mmm-yy",
    "yyyy-mm-dd",
    "mmmm d, yyyy",
    "dddd",
];

proptest! {
    // F2 then Enter: the text the editor starts from reads back as the same day, in the same
    // format, whatever the order of the language.
    #[test]
    fn editing_a_date_and_entering_it_back_changes_nothing(
        day in 1u32..=2_958_465,
        code in prop::sample::select(DATE_ONLY_FORMATS.to_vec()),
        spanish in any::<bool>(),
    ) {
        let language = if spanish { Language::Spanish } else { Language::English };
        let mut book = formatted(code, language);
        book.set_input(SHEET, at("A1"), &day.to_string()).unwrap();
        let before = book.cell(SHEET, at("A1"));
        let text = book.edit_text(SHEET, at("A1"), language);
        book.enter_typed(SHEET, at("A1"), &text, dates(language)).unwrap();
        prop_assert_eq!(book.cell(SHEET, at("A1")), before, "{}", text);
    }
}

// What Format Cells' Font tab reads and writes: a font name, a size in half points and the
// underline kind survive open, edit, save and reopen; a change that leaves the underline
// keeps its kind; a selection's summary agrees with its cells read one by one; one OK is one
// undo step.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::{Format, FormatUnderline, Workbook as Source};
use zenkai_engine::{
    Engine, EngineError, SaveTarget, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{
    CellPos, CellStyle, ColIdx, FontName, FontSize, FontSummary, Range, Rgb, RowIdx, SheetId,
    StyleChange, Underline, Uniform,
};

const SHEET: SheetId = SheetId(0);
const KINDS: [(FormatUnderline, Underline); 5] = [
    (FormatUnderline::None, Underline::None),
    (FormatUnderline::Single, Underline::Single),
    (FormatUnderline::Double, Underline::Double),
    (
        FormatUnderline::SingleAccounting,
        Underline::SingleAccounting,
    ),
    (
        FormatUnderline::DoubleAccounting,
        Underline::DoubleAccounting,
    ),
];

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

fn range(text: &str) -> Range {
    Range::parse_a1(text).unwrap()
}

fn style(book: &Workbook, text: &str) -> CellStyle {
    book.cell(SHEET, at(text)).style
}

fn name(text: &str) -> StyleChange {
    StyleChange::FontName(FontName::new(text).unwrap())
}

fn size(points: f64) -> StyleChange {
    StyleChange::FontSize(FontSize::from_points(points).unwrap())
}

// A1:A5 hold each underline kind, B1 a font name and a half-point size, as Excel writes them.
fn fonts_file(path: &Path) {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (row, (kind, _)) in (0u32..).zip(KINDS) {
        let format = Format::new().set_underline(kind);
        sheet
            .write_string_with_format(row, 0, "text", &format)
            .unwrap();
    }
    let named = Format::new().set_font_name("Georgia").set_font_size(10.5);
    sheet
        .write_string_with_format(0, 1, "named", &named)
        .unwrap();
    let huge = Format::new().set_font_size(1000.0);
    sheet.write_string_with_format(1, 1, "huge", &huge).unwrap();
    source.save(path).unwrap();
}

fn saved_and_reopened(book: &Workbook, path: &Path) -> [Workbook; 2] {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
    [XlsxReader::Fast, XlsxReader::IronCalc]
        .map(|reader| open_xlsx_with(path, reader).unwrap().workbook)
}

fn assert_file_fonts(book: &Workbook) {
    for (row, (_, kind)) in (1..).zip(KINDS) {
        assert_eq!(style(book, &format!("A{row}")).underline, kind, "A{row}");
    }
    let named = style(book, "B1");
    assert_eq!(named.font_name, "Georgia");
    assert_eq!(named.font_size, Some(10.5));
}

#[test]
fn underline_kinds_names_and_half_point_sizes_from_a_file_survive_an_edit_and_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let document = dir.path().join("fonts.xlsx");
    fonts_file(&document);
    let mut book = open_xlsx(&document).unwrap().workbook;
    assert_file_fonts(&book);
    book.apply_style(SHEET, range("A1:B5"), StyleChange::Bold(true))
        .unwrap();
    assert_file_fonts(&book);
    for reopened in saved_and_reopened(&book, &document) {
        assert_file_fonts(&reopened);
        assert!(style(&reopened, "A3").bold);
    }
}

#[test]
fn the_underline_button_replaces_any_kind_with_single_or_none() {
    let dir = tempfile::tempdir().unwrap();
    let document = dir.path().join("fonts.xlsx");
    fonts_file(&document);
    let mut book = open_xlsx(&document).unwrap().workbook;
    book.apply_style(SHEET, range("A3"), StyleChange::Underline(true))
        .unwrap();
    book.apply_style(SHEET, range("A5"), StyleChange::Underline(false))
        .unwrap();
    for reopened in saved_and_reopened(&book, &document) {
        assert_eq!(style(&reopened, "A3").underline, Underline::Single);
        assert_eq!(
            style(&reopened, "A4").underline,
            Underline::SingleAccounting
        );
        assert_eq!(style(&reopened, "A5").underline, Underline::None);
    }
}

#[test]
fn a_size_past_excels_range_shows_as_the_largest_one() {
    let dir = tempfile::tempdir().unwrap();
    let document = dir.path().join("fonts.xlsx");
    fonts_file(&document);
    let book = open_xlsx(&document).unwrap().workbook;
    assert_eq!(style(&book, "B2").font_size, Some(409.0));
    let summary = book.font_summary(SHEET, range("B2")).unwrap().unwrap();
    assert_eq!(summary.size, Uniform::Same(FontSize::MAX));
}

#[test]
fn a_font_name_and_a_half_point_size_set_here_survive_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "x").unwrap();
    book.apply_style(SHEET, range("A1"), name("Times New Roman"))
        .unwrap();
    book.apply_style(SHEET, range("A1"), size(10.5)).unwrap();
    book.apply_style(SHEET, range("A1"), StyleChange::Underline(true))
        .unwrap();
    let written = dir.path().join("written.xlsx");
    for reopened in saved_and_reopened(&book, &written) {
        let a1 = style(&reopened, "A1");
        assert_eq!(a1.font_name, "Times New Roman");
        assert_eq!(a1.font_size, Some(10.5));
        assert_eq!(a1.underline, Underline::Single);
    }
}

fn formatted_block() -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("B2"), "7").unwrap();
    let red = Rgb(0xC0_00_00);
    for change in [
        name("Arial"),
        size(10.5),
        StyleChange::Bold(true),
        StyleChange::Underline(true),
        StyleChange::Strike(true),
        StyleChange::FontColor(Some(red)),
    ] {
        book.apply_style(SHEET, range("A1:C3"), change).unwrap();
    }
    book
}

#[test]
fn the_summary_of_a_uniform_selection_gives_every_setting() {
    let book = formatted_block();
    let summary = book.font_summary(SHEET, range("A1:C3")).unwrap();
    assert_eq!(
        summary,
        Some(FontSummary {
            name: Uniform::Same("Arial".to_string()),
            size: Uniform::Same(FontSize::from_points(10.5).unwrap()),
            bold: Uniform::Same(true),
            italic: Uniform::Same(false),
            underline: Uniform::Same(Underline::Single),
            strike: Uniform::Same(true),
            color: Uniform::Same(Some(Rgb(0xC0_00_00))),
        })
    );
}

#[test]
fn the_summary_of_a_mixed_selection_marks_only_what_differs() {
    let mut book = formatted_block();
    book.apply_style(SHEET, range("B2"), StyleChange::Bold(false))
        .unwrap();
    book.apply_style(SHEET, range("C3"), name("Georgia"))
        .unwrap();
    let summary = book.font_summary(SHEET, range("A1:C3")).unwrap().unwrap();
    assert_eq!(summary.name, Uniform::Mixed);
    assert_eq!(summary.bold, Uniform::Mixed);
    assert_eq!(summary.italic, Uniform::Same(false));
    assert_eq!(summary.underline, Uniform::Same(Underline::Single));
    assert_eq!(
        summary.size,
        Uniform::Same(FontSize::from_points(10.5).unwrap())
    );
    // Reaching past the block takes in cells with the workbook's default font.
    let wider = book.font_summary(SHEET, range("A1:D3")).unwrap().unwrap();
    assert_eq!(wider.strike, Uniform::Mixed);
}

#[test]
fn the_summary_of_whole_columns_reads_their_column_styles() {
    let mut book = Workbook::new_empty().unwrap();
    book.apply_style(SHEET, range("B1:B1048576"), name("Verdana"))
        .unwrap();
    book.set_input(SHEET, at("B5"), "kept").unwrap();
    let column = book
        .font_summary(SHEET, range("B1:B1048576"))
        .unwrap()
        .unwrap();
    assert_eq!(column.name, Uniform::Same("Verdana".to_string()));
    let two = book
        .font_summary(SHEET, range("A1:B1048576"))
        .unwrap()
        .unwrap();
    assert_eq!(two.name, Uniform::Mixed);
}

#[test]
fn the_summary_of_an_unknown_sheet_is_an_error() {
    let book = Workbook::new_empty().unwrap();
    assert!(matches!(
        book.font_summary(SheetId(7), range("A1")),
        Err(EngineError::UnknownSheet(SheetId(7)))
    ));
}

#[test]
fn every_setting_of_one_ok_is_one_undo_step() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, at("A1"), "x").unwrap();
    let before = style(&book, "A1");
    book.as_one_undo_step(|book| {
        for change in [
            name("Georgia"),
            size(13.5),
            StyleChange::Italic(true),
            StyleChange::Underline(true),
            StyleChange::FontColor(Some(Rgb(0x00_70_C0))),
        ] {
            book.apply_style(SHEET, range("A1:B2"), change)?;
        }
        Ok(())
    })
    .unwrap();
    let after = style(&book, "A1");
    assert_eq!(after.font_name, "Georgia");
    book.undo().unwrap();
    assert_eq!(style(&book, "A1"), before);
    assert_eq!(book.input(SHEET, at("A1")), "x");
    book.redo().unwrap();
    assert_eq!(style(&book, "A1"), after);
}

// A sheet with cell, row and column styles side by side, so a summary reads all three.
#[derive(Clone, Debug)]
enum Edit {
    Input(u32, u16),
    Cells(u32, u16, u32, u16, StyleChange),
    Row(u32, StyleChange),
    Column(u16, StyleChange),
}

fn change() -> impl Strategy<Value = StyleChange> {
    prop_oneof![
        prop::sample::select(vec!["Arial", "Georgia"]).prop_map(name),
        prop::sample::select(vec![10.0, 10.5, 12.0]).prop_map(size),
        any::<bool>().prop_map(StyleChange::Bold),
        any::<bool>().prop_map(StyleChange::Underline),
        prop::option::of(Just(Rgb(0x12_34_56))).prop_map(StyleChange::FontColor),
    ]
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        2 => (0u32..10, 0u16..6).prop_map(|(row, col)| Edit::Input(row, col)),
        3 => (0u32..10, 0u16..6, 0u32..10, 0u16..6, change())
            .prop_map(|(a, b, c, d, change)| Edit::Cells(a, b, c, d, change)),
        1 => (0u32..10, change()).prop_map(|(row, change)| Edit::Row(row, change)),
        1 => (0u16..6, change()).prop_map(|(col, change)| Edit::Column(col, change)),
    ]
}

fn cell(row: u32, col: u16) -> CellPos {
    CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(col).unwrap())
}

fn run(book: &mut Workbook, edit: &Edit) {
    let applied = match edit {
        Edit::Input(row, col) => book.set_input(SHEET, cell(*row, *col), "1"),
        Edit::Cells(a, b, c, d, change) => book.apply_style(
            SHEET,
            Range::new(cell(*a, *b), cell(*c, *d)),
            change.clone(),
        ),
        Edit::Row(row, change) => {
            let line = Range::new(
                cell(*row, 0),
                CellPos::new(RowIdx::new(*row).unwrap(), ColIdx::LAST),
            );
            book.apply_style(SHEET, line, change.clone())
        }
        Edit::Column(col, change) => {
            let line = Range::new(
                cell(0, *col),
                CellPos::new(RowIdx::LAST, ColIdx::new(*col).unwrap()),
            );
            book.apply_style(SHEET, line, change.clone())
        }
    };
    applied.unwrap();
}

fn one_by_one(book: &Workbook, range: Range) -> FontSummary {
    let mut cells = range.positions().map(|pos| book.cell(SHEET, pos).style);
    let first = cells.next().unwrap();
    let size = |style: &CellStyle| FontSize::nearest(f64::from(style.font_size.unwrap()));
    let mut summary = FontSummary {
        name: Uniform::Same(first.font_name.clone()),
        size: Uniform::Same(size(&first)),
        bold: Uniform::Same(first.bold),
        italic: Uniform::Same(first.italic),
        underline: Uniform::Same(first.underline),
        strike: Uniform::Same(first.strike),
        color: Uniform::Same(first.font_color),
    };
    for style in cells {
        summary = FontSummary {
            name: summary.name.with(style.font_name.clone()),
            size: summary.size.with(size(&style)),
            bold: summary.bold.with(style.bold),
            italic: summary.italic.with(style.italic),
            underline: summary.underline.with(style.underline),
            strike: summary.strike.with(style.strike),
            color: summary.color.with(style.font_color),
        };
    }
    summary
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn the_summary_agrees_with_every_cell_read_alone(edits in prop::collection::vec(edit(), 0..14), corners in (0u32..14, 0u16..9, 0u32..14, 0u16..9)) {
        let mut book = Workbook::new_empty().unwrap();
        for edit in &edits {
            run(&mut book, edit);
        }
        let (a, b, c, d) = corners;
        let query = Range::new(cell(a, b), cell(c, d));
        prop_assert_eq!(book.font_summary(SHEET, query).unwrap(), Some(one_by_one(&book, query)));
    }
}

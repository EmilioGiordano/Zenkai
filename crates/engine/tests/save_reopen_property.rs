// Spec: open, edit, save, reopen never changes what the user sees. Every cell's input and
// value, its style (fonts included: name, half-point size and underline kind), the sizes,
// hidden lines, frozen panes and merges survive a save, in both of Excel's date systems.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use proptest::prelude::*;
use rust_xlsxwriter::{Format, FormatUnderline, Workbook as Source};
use zenkai_engine::{DateSystem, Engine, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{
    CellPos, ColIdx, FontName, FontSize, HAlign, NumberFormat, Range, Rgb, RowIdx, SheetId,
    StyleChange, VAlign,
};

const SIDE: i64 = 6;
const SHEET: SheetId = SheetId(0);
const FONT_NAMES: [&str; 3] = ["Georgia", "Times New Roman", "A & <B>"];
const UNDERLINES: [FormatUnderline; 5] = [
    FormatUnderline::None,
    FormatUnderline::Single,
    FormatUnderline::Double,
    FormatUnderline::SingleAccounting,
    FormatUnderline::DoubleAccounting,
];

#[derive(Clone, Debug)]
enum Op {
    Set(i64, i64, String),
    Style(i64, i64, i64, i64, StyleChange),
    RowHeight(i64, u16),
    ColumnWidth(i64, u16),
    HideRows(i64, i64, bool),
    HideColumns(i64, i64, bool),
    Freeze(u32, u16),
    Sort(i64, bool),
}

fn pos(row: i64, col: i64) -> CellPos {
    CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col))
}

fn range(a: i64, b: i64, c: i64, d: i64) -> Range {
    Range::new(pos(a, b), pos(c, d))
}

fn input() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        (-1000i32..1000).prop_map(|n| n.to_string()),
        (-1000i32..1000, 1u32..99).prop_map(|(n, f)| format!("{n}.{f}")),
        "[a-zA-Z ]{1,8}",
        "[a-z]{1,3}[0-9]{1,3}",
        (0..SIDE, 0..SIDE).prop_map(|(r, c)| format!("={}{}+1", char::from(b'A' + c as u8), r + 1)),
        Just("=SUM(A1:C3)".to_string()),
        Just("=1/0".to_string()),
        Just("=\"x\"&A1".to_string()),
        Just("TRUE".to_string()),
        (1u32..=12, 1u32..=28, 1900u32..2100).prop_map(|(m, d, y)| format!("{m}/{d}/{y}")),
        prop::sample::select(vec!["1/1/1904", "2/29/1904", "12/31/1903", "2/29/1900"])
            .prop_map(str::to_string),
        Just("=DATE(2020,2,29)".to_string()),
        Just("=EDATE(A1,1)".to_string()),
        Just("=TEXT(B1,\"yyyy-mm-dd\")".to_string()),
    ]
}

fn date_system() -> impl Strategy<Value = DateSystem> {
    prop::sample::select(vec![DateSystem::Date1900, DateSystem::Date1904])
}

// An empty workbook in `date_system`. A 1904 one is read from a file that says so, the way
// Excel for Mac writes it.
fn empty_book(date_system: DateSystem, dir: &Path) -> Workbook {
    let book = Workbook::new_empty().unwrap();
    if date_system == DateSystem::Date1900 {
        return book;
    }
    let plain = dir.join("plain.xlsx");
    save_xlsx(book.save_snapshot(&plain, SaveTarget::Document).unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&plain).unwrap()).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut body = Vec::new();
        entry.read_to_end(&mut body).unwrap();
        if name == "xl/workbook.xml" {
            let xml = String::from_utf8(body).unwrap();
            assert!(xml.contains("<bookViews>"));
            body = xml
                .replacen("<bookViews>", r#"<workbookPr date1904="1"/><bookViews>"#, 1)
                .into_bytes();
        }
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&body).unwrap();
    }
    let mac = dir.join("mac.xlsx");
    std::fs::write(&mac, writer.finish().unwrap().into_inner()).unwrap();
    let book = open_xlsx(&mac).unwrap().workbook;
    assert_eq!(book.date_system(), DateSystem::Date1904);
    book
}

fn style() -> impl Strategy<Value = StyleChange> {
    prop_oneof![
        any::<bool>().prop_map(StyleChange::Bold),
        any::<bool>().prop_map(StyleChange::Italic),
        any::<bool>().prop_map(StyleChange::Underline),
        any::<bool>().prop_map(StyleChange::Strike),
        any::<bool>().prop_map(StyleChange::Wrap),
        (2u16..=818).prop_map(|half_points| StyleChange::FontSize(half_point_size(half_points))),
        prop::sample::select(FONT_NAMES.to_vec())
            .prop_map(|name| StyleChange::FontName(FontName::new(name).unwrap())),
        prop::sample::select(vec![
            HAlign::Left,
            HAlign::Center,
            HAlign::Right,
            HAlign::CenterContinuous,
        ])
        .prop_map(StyleChange::Align),
        prop::sample::select(vec![
            VAlign::Top,
            VAlign::Center,
            VAlign::Bottom,
            VAlign::Justify,
            VAlign::Distributed,
        ])
        .prop_map(StyleChange::VAlign),
        any::<bool>().prop_map(StyleChange::ShrinkToFit),
        prop::sample::select(vec![
            NumberFormat::General,
            NumberFormat::Number,
            NumberFormat::Currency,
            NumberFormat::Percent,
            NumberFormat::Date,
            NumberFormat::Time,
        ])
        .prop_map(StyleChange::NumberFormat),
        prop::option::of(0u32..0x0100_0000).prop_map(|c| StyleChange::Fill(c.map(Rgb))),
        prop::option::of(0u32..0x0100_0000).prop_map(|c| StyleChange::FontColor(c.map(Rgb))),
    ]
}

fn half_point_size(half_points: u16) -> FontSize {
    FontSize::from_points(f64::from(half_points) / 2.0).unwrap()
}

// A font another application wrote into the file, with any of Excel's underline kinds.
#[derive(Clone, Debug)]
struct FileFont {
    name: usize,
    half_points: u16,
    underline: usize,
    bold: bool,
}

fn file_font() -> impl Strategy<Value = FileFont> {
    (
        0..FONT_NAMES.len(),
        2u16..=818,
        0..UNDERLINES.len(),
        any::<bool>(),
    )
        .prop_map(|(name, half_points, underline, bold)| FileFont {
            name,
            half_points,
            underline,
            bold,
        })
}

// The grid's cells, row by row, each in its own font.
fn book_with_fonts(fonts: &[FileFont], path: &Path) -> Workbook {
    let side = u32::try_from(SIDE).unwrap();
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (index, font) in (0u32..).zip(fonts) {
        let mut format = Format::new()
            .set_font_name(FONT_NAMES[font.name])
            .set_font_size(f64::from(font.half_points) / 2.0)
            .set_underline(UNDERLINES[font.underline]);
        if font.bold {
            format = format.set_bold();
        }
        let col = u16::try_from(index % side).unwrap();
        sheet
            .write_string_with_format(index / side, col, "text", &format)
            .unwrap();
    }
    source.save(path).unwrap();
    open_xlsx(path).unwrap().workbook
}

fn op() -> impl Strategy<Value = Op> {
    let at = || 0..SIDE;
    prop_oneof![
        4 => (at(), at(), input()).prop_map(|(r, c, v)| Op::Set(r, c, v)),
        3 => (at(), at(), at(), at(), style()).prop_map(|(a, b, c, d, s)| Op::Style(a, b, c, d, s)),
        1 => (at(), 10u16..120).prop_map(|(r, h)| Op::RowHeight(r, h)),
        1 => (at(), 20u16..300).prop_map(|(c, w)| Op::ColumnWidth(c, w)),
        1 => (at(), at(), any::<bool>()).prop_map(|(a, b, h)| Op::HideRows(a, b, h)),
        1 => (at(), at(), any::<bool>()).prop_map(|(a, b, h)| Op::HideColumns(a, b, h)),
        1 => (0u32..4, 0u16..4).prop_map(|(r, c)| Op::Freeze(r, c)),
        1 => (0..SIDE, any::<bool>()).prop_map(|(key, desc)| Op::Sort(key, desc)),
    ]
}

fn apply(book: &mut Workbook, op: &Op) {
    // An edit the engine refuses is not part of the state being checked.
    let _ = match op {
        Op::Set(r, c, v) => book.set_input(SHEET, pos(*r, *c), v),
        Op::Style(a, b, c, d, change) => {
            book.apply_style(SHEET, range(*a, *b, *c, *d), change.clone())
        }
        Op::RowHeight(r, h) => book.set_row_height(SHEET, RowIdx::clamped(*r), f32::from(*h)),
        Op::ColumnWidth(c, w) => book.set_column_width(SHEET, ColIdx::clamped(*c), f32::from(*w)),
        Op::HideRows(a, b, hidden) => book.set_rows_hidden(SHEET, range(*a, 0, *b, 0), *hidden),
        Op::HideColumns(a, b, hidden) => {
            book.set_columns_hidden(SHEET, range(0, *a, 0, *b), *hidden)
        }
        Op::Freeze(rows, cols) => book.set_frozen(SHEET, *rows, *cols),
        Op::Sort(key, desc) => book.sort(
            SHEET,
            range(0, 0, SIDE - 1, SIDE - 1),
            ColIdx::clamped(*key),
            *desc,
        ),
    };
}

fn snapshot(book: &Workbook) -> Vec<String> {
    let mut lines = vec![format!("date system {:?}", book.date_system())];
    for sheet in book.sheets() {
        lines.push(format!("sheet {:?}", sheet));
        for row in 0..SIDE + 2 {
            for col in 0..SIDE + 2 {
                let at = pos(row, col);
                lines.push(format!(
                    "{row},{col}|{}|{:?}",
                    book.input(sheet.id, at),
                    book.cell(sheet.id, at)
                ));
            }
        }
        let mut sizes = book.sizes(sheet.id);
        sizes.rows.sort_by_key(|(row, _)| row.get());
        lines.push(format!("sizes {sizes:?}"));
        lines.push(format!("frozen {:?}", book.frozen(sheet.id)));
        lines.push(format!("merged {:?}", book.merged(sheet.id)));
    }
    lines
}

fn difference(expected: &[String], actual: &[String]) -> String {
    expected
        .iter()
        .zip(actual)
        .filter(|(a, b)| a != b)
        .map(|(a, b)| {
            format!(
                "expected {a}
  actual {b}"
            )
        })
        .collect::<Vec<_>>()
        .join(
            "
",
        )
}

fn save_and_reopen(book: &Workbook, dir: &Path, name: &str) -> Workbook {
    let path = dir.join(name);
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    open_xlsx(&path).unwrap().workbook
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn save_then_reopen_keeps_every_cell_style_size_and_pane(ops in prop::collection::vec(op(), 1..20), date_system in date_system()) {
        let dir = tempfile::tempdir().unwrap();
        let mut book = empty_book(date_system, dir.path());
        for op in &ops {
            apply(&mut book, op);
        }
        let before = snapshot(&book);
        let reopened = save_and_reopen(&book, dir.path(), "first.xlsx");
        let after = snapshot(&reopened);
        prop_assert!(after == before, "{}", difference(&before, &after));
        let again = save_and_reopen(&reopened, dir.path(), "second.xlsx");
        let after = snapshot(&again);
        prop_assert!(after == before, "second save: {}", difference(&before, &after));
    }

    #[test]
    fn save_then_reopen_keeps_the_fonts_of_a_file(fonts in prop::collection::vec(file_font(), 1..36), ops in prop::collection::vec(op(), 0..12)) {
        let dir = tempfile::tempdir().unwrap();
        let document = dir.path().join("fonts.xlsx");
        let mut book = book_with_fonts(&fonts, &document);
        for op in &ops {
            apply(&mut book, op);
        }
        let before = snapshot(&book);
        save_xlsx(book.save_snapshot(&document, SaveTarget::Document).unwrap()).unwrap();
        let in_place = open_xlsx(&document).unwrap().workbook;
        let after = snapshot(&in_place);
        prop_assert!(after == before, "saved in place: {}", difference(&before, &after));
        let elsewhere = save_and_reopen(&in_place, dir.path(), "copy.xlsx");
        let after = snapshot(&elsewhere);
        prop_assert!(after == before, "saved elsewhere: {}", difference(&before, &after));
    }

    #[test]
    fn save_then_reopen_keeps_cells_of_every_sheet(ops in prop::collection::vec(op(), 1..10), names in prop::collection::vec("[A-Za-z][A-Za-z0-9 ]{0,10}", 1..3)) {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Workbook::new_empty().unwrap();
        for op in &ops {
            apply(&mut book, op);
        }
        for name in &names {
            let id = book.add_sheet().unwrap();
            let _ = book.rename_sheet(id, name);
            book.set_input(id, pos(0, 0), "=Sheet1!A1").unwrap();
            book.set_input(id, pos(1, 0), "7").unwrap();
        }
        let before = snapshot(&book);
        let reopened = save_and_reopen(&book, dir.path(), "multi.xlsx");
        let after = snapshot(&reopened);
        prop_assert!(after == before, "{}", difference(&before, &after));
    }
}

#[test]
fn center_across_selection_round_trips_as_its_own_alignment() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos(0, 1), "Quarterly results")
        .unwrap();
    book.apply_style(
        SHEET,
        range(0, 1, 0, 5),
        StyleChange::Align(HAlign::CenterContinuous),
    )
    .unwrap();
    let path = dir.path().join("across.xlsx");
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let mut styles = String::new();
    archive
        .by_name("xl/styles.xml")
        .unwrap()
        .read_to_string(&mut styles)
        .unwrap();
    assert!(
        styles.contains("horizontal=\"centerContinuous\""),
        "expected centerContinuous in styles.xml"
    );
    let reopened = open_xlsx(&path).unwrap().workbook;
    for col in 1..=5 {
        assert_eq!(
            reopened.cell(SHEET, pos(0, col)).style.align,
            HAlign::CenterContinuous,
            "column {col}"
        );
    }
    assert_eq!(reopened.cell(SHEET, pos(0, 1)).text, "Quarterly results");
    assert_eq!(reopened.cell(SHEET, pos(0, 0)).style.align, HAlign::General);
}

#[test]
fn center_across_selection_is_one_undo_step() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_input(SHEET, pos(0, 1), "Quarterly results")
        .unwrap();
    book.as_one_undo_step(|book| {
        book.apply_style(
            SHEET,
            range(0, 1, 0, 5),
            StyleChange::Align(HAlign::CenterContinuous),
        )
    })
    .unwrap();
    for col in 1..=5 {
        assert_eq!(
            book.cell(SHEET, pos(0, col)).style.align,
            HAlign::CenterContinuous
        );
    }
    book.undo().unwrap();
    for col in 1..=5 {
        assert_eq!(
            book.cell(SHEET, pos(0, col)).style.align,
            HAlign::General,
            "column {col}"
        );
    }
}

#[test]
fn merges_sizes_and_panes_from_a_file_survive_a_save() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/compat/merges-freeze-sizes.xlsx");
    let dir = tempfile::tempdir().unwrap();
    let original = open_xlsx(&fixture).unwrap().workbook;
    assert!(
        !original.merged(SHEET).is_empty(),
        "the fixture must hold merges"
    );
    let reopened = save_and_reopen(&original, dir.path(), "copy.xlsx");
    assert_eq!(snapshot(&reopened), snapshot(&original));
}

// Spec: undoing a format on whole columns or rows takes back only the format. A hidden column
// stays hidden, and every width, group and flag of the file comes back. A format on a whole
// column does not change the width Excel draws it at, and one on a row starts from what the
// row shows.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Format, Workbook as Source};
use zenkai_engine::{Engine, EngineError, SaveTarget, Workbook, open_xlsx, save_xlsx};
use zenkai_types::{BorderPreset, CellPos, ColIdx, Range, RowIdx, SheetId, StyleChange};

const SHEET: SheetId = SheetId(0);
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
// Columns B to D share one hidden entry, F has a width and a style, H a width that is not
// marked as custom.
const COLUMNS: &str = concat!(
    r#"<cols><col min="2" max="4" width="20" customWidth="1" hidden="1"/>"#,
    r#"<col min="6" max="6" width="15" style="2" customWidth="1"/>"#,
    r#"<col min="8" max="8" width="12"/></cols>"#
);
// A row whose style the file says not to apply, and a hidden one that applies its own.
const ROWS: &str = concat!(
    r#"<row r="5" s="3" customFormat="0"><c r="A5"><v>5</v></c></row>"#,
    r#"<row r="6" s="1" customFormat="1" ht="30" customHeight="1" hidden="1"/>"#
);

type Edit = (
    &'static str,
    fn(&mut Workbook, Range) -> Result<(), EngineError>,
);

const EDITS: [Edit; 5] = [
    ("bold", |book, range| {
        book.apply_style(SHEET, range, StyleChange::Bold(true))
    }),
    ("borders", |book, range| {
        book.apply_style(SHEET, range, StyleChange::Borders(BorderPreset::All))
    }),
    ("number format", |book, range| {
        book.set_number_format(SHEET, range, "0.000")
    }),
    ("clear formats", |book, range| {
        book.clear_formats(SHEET, range)
    }),
    ("bold, then clear formats", |book, range| {
        book.as_one_undo_step(|book| {
            book.apply_style(SHEET, range, StyleChange::Bold(true))?;
            book.clear_formats(SHEET, range)
        })
    }),
];

fn columns(first: i64, last: i64) -> Range {
    Range::new(
        CellPos::new(RowIdx::clamped(0), ColIdx::clamped(first)),
        CellPos::new(RowIdx::LAST, ColIdx::clamped(last)),
    )
}

fn rows(first: i64, last: i64) -> Range {
    Range::new(
        CellPos::new(RowIdx::clamped(first), ColIdx::clamped(0)),
        CellPos::new(RowIdx::clamped(last), ColIdx::LAST),
    )
}

fn sheet_part(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name(SHEET_PART)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn source(dir: &Path) -> PathBuf {
    source_with_format(dir, "<sheetFormatPr")
}

// `sheet_format` starts the tag with the default sizes of the sheet.
fn source_with_format(dir: &Path, sheet_format: &str) -> PathBuf {
    let plain = dir.join("plain.xlsx");
    let mut book = Source::new();
    let sheet = book.add_worksheet();
    let formats = [
        Format::new().set_bold(),
        Format::new().set_italic(),
        Format::new().set_num_format("0.00"),
    ];
    for (column, format) in (0u16..).zip(&formats) {
        sheet
            .write_number_with_format(0, column, 1.0, format)
            .unwrap();
    }
    book.save(&plain).unwrap();

    let path = dir.join("source.xlsx");
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&plain).unwrap()).unwrap();
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if entry.name() == SHEET_PART {
            let text = String::from_utf8(bytes).unwrap();
            assert!(text.contains("<sheetData>") && !text.contains("<cols>"));
            assert!(text.contains("<sheetFormatPr") && !text.contains("defaultColWidth"));
            bytes = text
                .replace("<sheetFormatPr", sheet_format)
                .replace("<sheetData>", &format!("{COLUMNS}<sheetData>"))
                .replace("</sheetData>", &format!("{ROWS}</sheetData>"))
                .into_bytes();
        }
        writer
            .start_file(entry.name(), zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&bytes).unwrap();
    }
    writer.finish().unwrap();
    path
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

// The column and row entries a save writes. A save copies the text of a sheet nobody edited and
// writes an edited one anew, with its attributes in another order, no `spans` and the size
// flags spelled out when they are off.
fn saved_lines(book: &Workbook, dir: &Path) -> Vec<String> {
    let path = dir.join("saved.xlsx");
    save(book, &path);
    sheet_part(&path)
        .split('<')
        .filter(|tag| tag.starts_with("col ") || tag.starts_with("row "))
        .map(|tag| {
            let mut words: Vec<&str> = tag
                .trim_end_matches(['/', '>'])
                .split_whitespace()
                .filter(|word| {
                    !word.starts_with("spans=")
                        && !["customWidth=\"0\"", "customHeight=\"0\""].contains(word)
                })
                .collect();
            words.sort_unstable();
            words.join(" ")
        })
        .collect()
}

fn widths(book: &Workbook) -> Vec<Option<f32>> {
    let sizes = book.sizes(SHEET);
    (0..10)
        .map(|index| {
            let column = ColIdx::clamped(index);
            sizes
                .columns
                .iter()
                .find(|span| span.first <= column && column <= span.last)
                .map(|span| span.width)
        })
        .collect()
}

fn heights(book: &Workbook) -> Vec<(RowIdx, f32)> {
    let mut rows = book.sizes(SHEET).rows;
    rows.sort_by_key(|(row, _)| *row);
    rows
}

fn styles(book: &Workbook) -> Vec<String> {
    (0..8)
        .flat_map(|row| (0..10).map(move |column| (row, column)))
        .map(|(row, column)| {
            let at = CellPos::new(RowIdx::clamped(row), ColIdx::clamped(column));
            format!("{:?}", book.shown_style(SHEET, at).unwrap())
        })
        .collect()
}

#[test]
fn undoing_bold_on_a_hidden_column_leaves_it_hidden() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_columns_hidden(SHEET, columns(1, 1), true).unwrap();
    let hidden = widths(&book);
    assert_eq!(hidden[1], Some(0.0));
    book.apply_style(SHEET, columns(1, 1), StyleChange::Bold(true))
        .unwrap();
    book.undo().unwrap();
    assert_eq!(widths(&book), hidden);
}

#[test]
fn undoing_bold_on_a_hidden_column_keeps_its_custom_width() {
    let mut book = Workbook::new_empty().unwrap();
    book.set_column_width(SHEET, ColIdx::clamped(1), 145.0)
        .unwrap();
    book.set_columns_hidden(SHEET, columns(1, 1), true).unwrap();
    book.apply_style(SHEET, columns(1, 1), StyleChange::Bold(true))
        .unwrap();
    book.undo().unwrap();
    assert_eq!(widths(&book)[1], Some(0.0));
    book.set_columns_hidden(SHEET, columns(1, 1), false)
        .unwrap();
    assert_eq!(widths(&book)[1], Some(145.0));
}

#[test]
fn clearing_the_formats_of_a_hidden_column_leaves_it_hidden() {
    let mut book = Workbook::new_empty().unwrap();
    book.apply_style(SHEET, columns(1, 1), StyleChange::Bold(true))
        .unwrap();
    book.set_columns_hidden(SHEET, columns(1, 1), true).unwrap();
    let hidden = widths(&book);
    book.clear_formats(SHEET, columns(1, 1)).unwrap();
    assert_eq!(widths(&book), hidden);
    let at = CellPos::new(RowIdx::clamped(3), ColIdx::clamped(1));
    assert!(!book.shown_style(SHEET, at).unwrap().bold);
    book.undo().unwrap();
    assert_eq!(widths(&book), hidden);
    assert!(book.shown_style(SHEET, at).unwrap().bold);
}

#[test]
fn a_format_reaches_a_column_inside_a_group() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = open_xlsx(&source(dir.path())).unwrap().workbook;
    book.apply_style(SHEET, columns(2, 2), StyleChange::Bold(true))
        .unwrap();
    let bold = |book: &Workbook, column| {
        let at = CellPos::new(RowIdx::clamped(3), ColIdx::clamped(column));
        book.shown_style(SHEET, at).unwrap().bold
    };
    assert_eq!(
        [1, 2, 3].map(|column| bold(&book, column)),
        [false, true, false]
    );
}

#[test]
fn undoing_a_format_on_whole_lines_gives_back_every_entry_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let source = source(dir.path());
    let targets = [
        ("the first column of a group", columns(1, 1)),
        ("a column inside a group", columns(2, 2)),
        ("a whole group", columns(1, 3)),
        ("hidden and shown columns", columns(0, 6)),
        ("a styled column", columns(5, 5)),
        ("a width that is not custom", columns(7, 7)),
        ("every column", columns(0, 16_383)),
        ("a row that does not apply its style", rows(4, 4)),
        ("a hidden row", rows(5, 5)),
        ("rows with and without entries", rows(3, 7)),
    ];
    for (place, target) in targets {
        for (name, edit) in EDITS {
            let context = format!("{name} on {place}");
            let mut book = open_xlsx(&source).unwrap().workbook;
            let state = |book: &Workbook| {
                (
                    saved_lines(book, dir.path()),
                    widths(book),
                    heights(book),
                    styles(book),
                )
            };
            let before = state(&book);
            assert_eq!(before.1[1..4], [Some(0.0); 3]);
            let unapplied = r#"customFormat="0" r="5" row s="3""#;
            assert!(before.0.iter().any(|line| line == unapplied));

            edit(&mut book, target).unwrap();
            let after = state(&book);
            assert_eq!(after.1, before.1, "{context}: widths");
            assert_eq!(after.2, before.2, "{context}: heights");

            for _ in 0..2 {
                book.undo().unwrap();
                assert_eq!(state(&book), before, "{context}: undo");
                book.redo().unwrap();
                assert_eq!(state(&book), after, "{context}: redo");
            }
            let reopened = dir.path().join("reopened.xlsx");
            save(&book, &reopened);
            let redone = open_xlsx(&reopened).unwrap().workbook;
            assert_eq!(widths(&redone), before.1, "{context}: reopened after redo");
            assert_eq!(styles(&redone), after.3, "{context}: reopened after redo");

            book.undo().unwrap();
            save(&book, &reopened);
            let undone = open_xlsx(&reopened).unwrap().workbook;
            assert_eq!(state(&undone), before, "{context}: reopened after undo");
        }
    }
}

fn col_entries(book: &Workbook, dir: &Path) -> Vec<String> {
    let lines = saved_lines(book, dir).into_iter();
    lines.filter(|line| line.starts_with("col ")).collect()
}

#[test]
fn a_format_on_a_whole_column_saves_the_default_width_of_the_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let wrap: Edit = ("wrap", |book, range| {
        book.apply_style(SHEET, range, StyleChange::Wrap(true))
    });
    for (name, edit) in EDITS[..3].iter().chain([&wrap]) {
        for (pixels, width) in [(None, "9.140625"), (Some(145.0), "20.7109375")] {
            let mut book = Workbook::new_empty().unwrap();
            let a1 = CellPos::default();
            book.set_input(SHEET, a1, "=RAND()").unwrap();
            if let Some(pixels) = pixels {
                book.set_default_column_width(SHEET, pixels).unwrap();
            }
            let random = book.cell(SHEET, a1).text;
            let context = format!("{name}, {width}");
            edit(&mut book, columns(1, 2)).unwrap();
            // Wrapping is two edits in one step, and closing a step recalculates RAND.
            if *name != "wrap" {
                assert_eq!(book.cell(SHEET, a1).text, random, "{context}");
            }
            let formatted = col_entries(&book, dir.path());
            assert_eq!(formatted.len(), 1, "{context}: {formatted:?}");
            assert!(
                formatted[0].contains(&format!("width=\"{width}\"")),
                "{context}: {formatted:?}"
            );
            assert_eq!(widths(&book), [None; 10], "{context}");
            book.undo().unwrap();
            assert!(col_entries(&book, dir.path()).is_empty(), "{context}");
            book.redo().unwrap();
            assert_eq!(col_entries(&book, dir.path()), formatted, "{context}");
        }
    }
}

#[test]
fn a_format_on_a_whole_column_keeps_the_width_its_entry_has() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = open_xlsx(&source(dir.path())).unwrap().workbook;
    book.apply_style(SHEET, columns(5, 8), StyleChange::Bold(true))
        .unwrap();
    let saved = col_entries(&book, dir.path());
    for (at, width) in [
        ("6", "15"),
        ("7", "9.140625"),
        ("8", "12"),
        ("9", "9.140625"),
    ] {
        let min = format!("min=\"{at}\"");
        let entry = saved.iter().find(|entry| entry.contains(&min)).unwrap();
        assert!(entry.contains(&format!("width=\"{width}\"")), "{saved:?}");
    }
}

#[test]
fn a_format_painted_on_a_whole_column_saves_the_default_width_of_the_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let mut book = Workbook::new_empty().unwrap();
    book.set_default_column_width(SHEET, 145.0).unwrap();
    let a1 = Range::single(CellPos::default());
    book.apply_style(SHEET, a1, StyleChange::Bold(true))
        .unwrap();
    book.paint_format(SHEET, a1, SHEET, columns(1, 1)).unwrap();
    let painted = col_entries(&book, dir.path());
    assert_eq!(painted.len(), 1, "{painted:?}");
    assert!(painted[0].contains("width=\"20.7109375\""), "{painted:?}");
    book.undo().unwrap();
    assert!(col_entries(&book, dir.path()).is_empty());
}

// 15.13 is one of the widths that change when multiplied and divided by 9; 1e308 is no width.
#[test]
fn a_formatted_column_takes_the_default_width_of_the_file_to_the_last_digit() {
    let dir = tempfile::tempdir().unwrap();
    for (written, width) in [("15.13", "15.13"), ("1e308", "9.140625")] {
        let tag = format!("<sheetFormatPr defaultColWidth=\"{written}\"");
        let mut book = open_xlsx(&source_with_format(dir.path(), &tag))
            .unwrap()
            .workbook;
        book.apply_style(SHEET, columns(6, 6), StyleChange::Bold(true))
            .unwrap();
        let saved = col_entries(&book, dir.path());
        let entry = saved.iter().find(|entry| entry.contains("min=\"7\""));
        let entry = entry.unwrap();
        assert!(entry.contains(&format!("width=\"{width}\"")), "{saved:?}");
        assert_eq!(widths(&book)[6], None, "{written}");
    }
}

#[test]
fn a_text_column_of_a_csv_saves_the_default_width() {
    let dir = tempfile::tempdir().unwrap();
    let rows = [vec!["007".to_string(), "1".to_string()]];
    let book =
        Workbook::from_inputs_with_text(&rows, |column| column == ColIdx::clamped(0)).unwrap();
    let saved = col_entries(&book, dir.path());
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert!(saved[0].contains("width=\"9.140625\""), "{saved:?}");
}

// Checked in Excel: bold on such a row leaves its cells in General.
#[test]
fn a_row_format_does_not_start_from_a_style_the_file_does_not_apply() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let c5 = CellPos::parse_a1("C5").unwrap();
    for (name, edit) in &EDITS[..2] {
        let mut book = open_xlsx(&path).unwrap().workbook;
        assert_eq!(book.cell(SHEET, c5).style.num_fmt.to_lowercase(), "general");
        edit(&mut book, rows(4, 4)).unwrap();
        let style = book.shown_style(SHEET, c5).unwrap();
        assert_eq!(style.num_fmt.to_lowercase(), "general", "{name}");
        assert_eq!(style.bold, *name == "bold", "{name}");
    }
}

#![allow(clippy::unwrap_used)]

use std::io::Read;
use std::path::Path;

use rust_xlsxwriter::{Format, FormatBorder, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, open_xlsx, save_xlsx};
use zenkai_types::{CellPos, Range, SheetId, StyleChange};

const STYLES: [(FormatBorder, &str); 13] = [
    (FormatBorder::Thin, "thin"),
    (FormatBorder::Hair, "hair"),
    (FormatBorder::Dotted, "dotted"),
    (FormatBorder::DashDotDot, "dashDotDot"),
    (FormatBorder::DashDot, "dashDot"),
    (FormatBorder::Dashed, "dashed"),
    (FormatBorder::MediumDashDotDot, "mediumDashDotDot"),
    (FormatBorder::SlantDashDot, "slantDashDot"),
    (FormatBorder::MediumDashDot, "mediumDashDot"),
    (FormatBorder::MediumDashed, "mediumDashed"),
    (FormatBorder::Medium, "medium"),
    (FormatBorder::Thick, "thick"),
    (FormatBorder::Double, "double"),
];

fn part(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    let mut part = archive.by_name(name).unwrap();
    part.read_to_string(&mut text).unwrap();
    text
}

fn between<'t>(text: &'t str, start: &str, end: &str) -> &'t str {
    let (_, rest) = text.split_once(start).unwrap();
    rest.split_once(end).unwrap().0
}

fn top_line_of(path: &Path, cell: &str) -> String {
    let sheet = part(path, "xl/worksheets/sheet1.xml");
    let styles = part(path, "xl/styles.xml");
    let tag = between(&sheet, &format!(r#"<c r="{cell}""#), ">");
    let format: usize = between(tag, r#"s=""#, "\"").parse().unwrap();
    let formats = between(&styles, "<cellXfs", "</cellXfs>");
    let format = formats.split("<xf ").nth(format + 1).unwrap();
    let border: usize = between(format, r#"borderId=""#, "\"").parse().unwrap();
    let borders = between(&styles, "<borders", "</borders>");
    let border = borders.split("<border>").nth(border + 1).unwrap();
    between(border, r#"<top style=""#, "\"").to_string()
}

// The rest of the file is copied; only the new formats of the cells are written.
#[test]
fn a_cell_that_changes_format_keeps_the_line_of_its_border() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("borders.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    let cell = |index: usize| format!("A{}", 2 * index + 1);
    for (index, (line, _)) in STYLES.into_iter().enumerate() {
        let format = Format::new().set_border(line);
        sheet
            .write_number_with_format(2 * index as u32, 0, 1, &format)
            .unwrap();
    }
    source.save(&path).unwrap();

    let mut book = open_xlsx(&path).unwrap().workbook;
    for index in 0..STYLES.len() {
        let area = Range::single(CellPos::parse_a1(&cell(index)).unwrap());
        book.apply_style(SheetId(0), area, StyleChange::Bold(true))
            .unwrap();
    }
    save_xlsx(book.save_snapshot(&path, SaveTarget::Document).unwrap()).unwrap();

    let written: Vec<String> = (0..STYLES.len())
        .map(|index| top_line_of(&path, &cell(index)))
        .collect();
    assert_eq!(written, STYLES.map(|(_, name)| name));
}

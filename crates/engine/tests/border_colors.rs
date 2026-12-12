// A border's colour from the file, and from a conditional format's Red Border, reaches the
// style the grid draws; a border without a colour stays automatic.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use rust_xlsxwriter::{Color, Format, FormatBorder, Workbook as Source};
use zenkai_engine::{Engine, XlsxReader, open_xlsx_with};
use zenkai_types::{CellPos, CellStyle, Rgb, SheetId};

const SHEET: SheetId = SheetId(0);
const RED: Rgb = Rgb(0xFF_00_00);
const BLUE: Rgb = Rgb(0x00_00_FF);

fn at(text: &str) -> CellPos {
    CellPos::parse_a1(text).unwrap()
}

// A1 has red borders, C1 thin borders without a colour, E1 a red top and a blue bottom only,
// G1 theme-coloured borders next to a font in the same theme colour. The cells keep a blank
// one between them because a cell also shows the borders its neighbours draw on its side.
fn borders_file(path: &Path) {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    let red = Format::new()
        .set_border(FormatBorder::Thin)
        .set_border_color(Color::RGB(0xFF_00_00));
    let plain = Format::new().set_border(FormatBorder::Thin);
    let mixed = Format::new()
        .set_border_top(FormatBorder::Thin)
        .set_border_top_color(Color::RGB(0xFF_00_00))
        .set_border_bottom(FormatBorder::Thin)
        .set_border_bottom_color(Color::RGB(0x00_00_FF));
    let theme = Format::new()
        .set_border(FormatBorder::Thin)
        .set_border_color(Color::Theme(4, 3))
        .set_font_color(Color::Theme(4, 3));
    sheet.write_string_with_format(0, 0, "a", &red).unwrap();
    sheet.write_string_with_format(0, 2, "b", &plain).unwrap();
    sheet.write_string_with_format(0, 4, "c", &mixed).unwrap();
    sheet.write_string_with_format(0, 6, "d", &theme).unwrap();
    source.save(path).unwrap();
}

fn style(path: &Path, reader: XlsxReader, cell: &str) -> CellStyle {
    open_xlsx_with(path, reader)
        .unwrap()
        .workbook
        .cell(SHEET, at(cell))
        .style
}

#[test]
fn a_border_with_a_colour_carries_it_and_one_without_stays_automatic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("borders.xlsx");
    borders_file(&path);
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let red = style(&path, reader, "A1");
        assert!(red.border_top && red.border_left && red.border_bottom && red.border_right);
        let sides = red.border_colors;
        assert_eq!(
            [sides.top, sides.left, sides.bottom, sides.right],
            [Some(RED); 4]
        );

        let plain = style(&path, reader, "C1");
        assert!(plain.border_top && plain.border_bottom);
        assert_eq!(plain.border_colors, Default::default());
    }
}

#[test]
fn each_side_keeps_its_own_colour() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("borders.xlsx");
    borders_file(&path);
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let mixed = style(&path, reader, "E1");
        let sides = mixed.border_colors;
        assert_eq!(
            [sides.top, sides.left, sides.bottom, sides.right],
            [Some(RED), None, Some(BLUE), None]
        );
    }
}

#[test]
fn a_theme_coloured_border_resolves_as_a_theme_coloured_font_does() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("borders.xlsx");
    borders_file(&path);
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let themed = style(&path, reader, "G1");
        assert!(themed.font_color.is_some());
        assert_eq!(themed.border_colors.top, themed.font_color);
        assert_eq!(themed.border_colors.right, themed.font_color);
    }
}

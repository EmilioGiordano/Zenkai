// Spec: a threshold of a colour scale, a data bar or an icon set may take its number from a cell
// (#1212). It is painted from that cell, follows it, and is saved with the type it had.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use rust_xlsxwriter::Workbook as Source;
use tempfile::TempDir;
use zenkai_engine::{
    Blanks, Engine, Orientation, PasteContent, SaveTarget, Workbook, XlsxReader, open_xlsx_with,
    save_xlsx,
};
use zenkai_types::{CellPos, Range, Rgb, RowIdx, SheetId};

mod support;
use support::parts;

const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const SHEET: SheetId = SheetId(0);
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const TYPES: [&str; 4] = ["num", "percent", "percentile", "formula"];
const ROWS: u32 = 10;

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    Range::parse_a1(a1).unwrap()
}

fn scale_over(area: &str, kind: &str, [low, high]: [&str; 2]) -> String {
    format!(
        r#"<conditionalFormatting sqref="{area}"><cfRule type="colorScale" priority="1"><colorScale><cfvo type="{kind}" val="{low}"/><cfvo type="{kind}" val="{high}"/><color rgb="FFFF0000"/><color rgb="FF00FF00"/></colorScale></cfRule></conditionalFormatting>"#
    )
}

fn scale(kind: &str, thresholds: [&str; 2]) -> String {
    scale_over("A1:A10", kind, thresholds)
}

// 1 to 10 in A1:A10, and the cells the thresholds name in C1:C4.
fn write(path: &Path, rules: &str) {
    let mut source = Source::new();
    let sheet = source.add_worksheet().set_name("Data").unwrap();
    for row in 0..ROWS {
        sheet.write_number(row, 0, f64::from(row + 1)).unwrap();
    }
    for (row, value) in (0..).zip([3.0, 8.0, 30.0, 80.0]) {
        sheet.write_number(row, 2, value).unwrap();
    }
    source.save(path).unwrap();
    let plain = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(plain)).unwrap();
    let mut file = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for index in 0..archive.len() {
        let mut part = archive.by_index(index).unwrap();
        let mut content = String::new();
        part.read_to_string(&mut content).unwrap();
        if part.name() == SHEET_PART {
            assert!(content.contains("</sheetData>"));
            content = content.replace("</sheetData>", &format!("</sheetData>{rules}"));
        }
        file.start_file(part.name(), zip::write::FileOptions::default())
            .unwrap();
        file.write_all(content.as_bytes()).unwrap();
    }
    file.finish().unwrap();
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    open_xlsx_with(path, reader).unwrap().workbook
}

// The book is saved from its file, which goes with the folder.
fn book_with(rules: &str, reader: XlsxReader) -> (Workbook, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    write(&path, rules);
    (open(&path, reader), dir)
}

type Shades = Vec<Option<Rgb>>;

fn shades_on(book: &Workbook, sheet: SheetId, area: &str) -> Shades {
    let Range { start, end } = range(area);
    (start.row.get()..=end.row.get())
        .map(|row| {
            let cell = CellPos::new(RowIdx::new(row).unwrap(), start.col);
            book.shown_style(sheet, cell).unwrap().fill
        })
        .collect()
}

fn shades(book: &Workbook) -> Shades {
    shades_on(book, SHEET, "A1:A10")
}

// What a scale from red to green gives to 1 to 10.
fn between(low: f64, high: f64) -> Shades {
    (1..=ROWS)
        .map(|value| {
            let green = ((f64::from(value) - low) / (high - low)).clamp(0.0, 1.0);
            let red = (255.0 - 255.0 * green).round() as u32;
            Some(Rgb(red << 16 | ((255.0 * green).round() as u32) << 8))
        })
        .collect()
}

fn unpainted() -> Shades {
    vec![None; ROWS as usize]
}

fn saved_sheet(book: &Workbook, path: &Path, target: SaveTarget) -> String {
    save_xlsx(book.save_snapshot(path, target).unwrap()).unwrap();
    String::from_utf8(parts(path)[SHEET_PART].clone()).unwrap()
}

fn saved_copy(book: &Workbook) -> String {
    let dir = tempfile::tempdir().unwrap();
    saved_sheet(book, &dir.path().join("copy.xlsx"), SaveTarget::Copy)
}

#[test]
fn a_scale_between_two_cells_is_painted_from_them() {
    for reader in READERS {
        for kind in ["num", "formula"] {
            let (mut book, _file) = book_with(&scale(kind, ["$C$1", "$C$2"]), reader);
            let painted = between(3.0, 8.0);
            assert_eq!(shades(&book), painted, "{reader:?}, {kind}");
            book.set_input(SHEET, at("C1"), "5").unwrap();
            assert_eq!(shades(&book), between(5.0, 8.0), "{reader:?}, {kind}");
            book.undo().unwrap();
            assert_eq!(shades(&book), painted, "{reader:?}, {kind}");
            book.redo().unwrap();
            assert_eq!(shades(&book), between(5.0, 8.0), "{reader:?}, {kind}");
        }
    }
}

// Measured in Excel 2021 for the type Number (#1212).
#[test]
fn what_the_cells_of_the_thresholds_hold_decides_as_in_excel() {
    let cases = [
        (["", "8"], between(0.0, 8.0)),
        (["3", ""], between(0.0, 3.0)),
        (["8", "3"], between(3.0, 8.0)),
        (["abc", "8"], unpainted()),
        (["3", "abc"], unpainted()),
        (["=NA()", "8"], unpainted()),
        (["3", "=NA()"], unpainted()),
        (["TRUE", "8"], unpainted()),
        (["'3", "8"], unpainted()),
    ];
    for kind in ["num", "formula"] {
        let (mut book, _file) = book_with(&scale(kind, ["$C$1", "$C$2"]), XlsxReader::Fast);
        for (inputs, painted) in &cases {
            for (cell, input) in ["C1", "C2"].into_iter().zip(inputs) {
                book.set_input(SHEET, at(cell), input).unwrap();
            }
            assert_eq!(shades(&book), *painted, "{kind}, {inputs:?}");
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("book.xlsx");
            saved_sheet(&book, &path, SaveTarget::Copy);
            let reopened = open(&path, XlsxReader::Fast);
            assert_eq!(shades(&reopened), *painted, "{kind}, {inputs:?}, reopened");
        }
    }
}

#[test]
fn a_percent_and_a_percentile_are_taken_from_their_cells() {
    for reader in READERS {
        let (mut book, _file) = book_with(&scale("percent", ["$C$3", "$C$4"]), reader);
        assert_eq!(shades(&book), between(3.7, 8.2), "{reader:?}");
        book.set_input(SHEET, at("C3"), "50").unwrap();
        assert_eq!(shades(&book), between(5.5, 8.2), "{reader:?}");
        book.set_input(SHEET, at("C3"), "abc").unwrap();
        assert_eq!(shades(&book), unpainted(), "{reader:?}");

        let (mut book, _file) = book_with(&scale("percentile", ["$C$3-30", "$C$4+20"]), reader);
        assert_eq!(shades(&book), between(1.0, 10.0), "{reader:?}");
        book.set_input(SHEET, at("C4"), "=NA()").unwrap();
        assert_eq!(shades(&book), unpainted(), "{reader:?}");
    }
}

// Measured in Excel 2021 with the icons (#1212).
#[test]
fn a_percent_is_not_cut_at_0_nor_at_100() {
    let (mut book, _file) = book_with(&scale("percent", ["$C$3", "$C$4"]), XlsxReader::Fast);
    for (cell, input) in [("C3", "-20"), ("C4", "150")] {
        book.set_input(SHEET, at(cell), input).unwrap();
    }
    assert_eq!(shades(&book), between(-0.8, 14.5));
}

// These give a range, also for one cell.
#[test]
fn a_formula_that_gives_a_reference_to_a_cell_is_read_from_that_cell() {
    for (kind, [low, high], values, painted) in [
        (
            "num",
            ["C1", "C2"],
            ["5", ""],
            [(3.0, 8.0), (5.0, 8.0), (0.0, 8.0)],
        ),
        (
            "formula",
            ["C1", "C2"],
            ["5", ""],
            [(3.0, 8.0), (5.0, 8.0), (0.0, 8.0)],
        ),
        (
            "percent",
            ["C3", "C4"],
            ["50", ""],
            [(3.7, 8.2), (5.5, 8.2), (1.0, 8.2)],
        ),
        (
            "percentile",
            ["C3", "C4"],
            ["50", ""],
            [(3.0, 8.0), (5.0, 8.0), (1.0, 8.0)],
        ),
    ] {
        let offset = |cell: &str| format!("OFFSET(${}${},0,0)", &cell[..1], &cell[1..]);
        let indirect = |cell: &str| format!("INDIRECT(&quot;{cell}&quot;)");
        for thresholds in [[offset(low), offset(high)], [indirect(low), indirect(high)]] {
            let rule = scale(kind, [&thresholds[0], &thresholds[1]]);
            let (mut book, _file) = book_with(&rule, XlsxReader::Fast);
            let [as_read, edited, emptied] = painted.map(|(low, high)| between(low, high));
            assert_eq!(shades(&book), as_read, "{kind}, {thresholds:?}");
            for (value, painted) in values.into_iter().zip([edited, emptied]) {
                book.set_input(SHEET, at(low), value).unwrap();
                assert_eq!(shades(&book), painted, "{kind}, {thresholds:?}, {value:?}");
            }
            book.set_input(SHEET, at(low), "abc").unwrap();
            assert_eq!(shades(&book), unpainted(), "{kind}, {thresholds:?}");
            book.undo().unwrap();
            book.undo().unwrap();
            book.undo().unwrap();
            assert_eq!(shades(&book), as_read, "{kind}, {thresholds:?}");
        }
    }
}

#[test]
fn a_threshold_follows_its_cell_when_lines_and_sheets_change() {
    for reader in READERS {
        for kind in TYPES {
            let rule = scale(kind, ["Data!$C$1", "$C$2"]);
            let (mut book, _file) = book_with(&rule, reader);
            let val = |formula: &str| format!(r#"<cfvo type="{kind}" val="{formula}"/>"#);
            let assert_saved = |book: &Workbook, formulas: [&str; 2], step: &str| {
                let sheet = saved_copy(book);
                for formula in formulas {
                    let written = val(formula);
                    assert!(
                        sheet.contains(&written),
                        "{step}: {written} is not in {sheet}"
                    );
                }
            };
            book.insert_rows(SHEET, at("A1").row, 2).unwrap();
            assert_saved(&book, ["Data!$C$3", "$C$4"], "rows inserted");
            book.insert_columns(SHEET, at("B1").col, 1).unwrap();
            assert_saved(&book, ["Data!$D$3", "$D$4"], "column inserted");
            book.rename_sheet(SHEET, "Sales").unwrap();
            assert_saved(&book, ["Sales!$D$3", "$D$4"], "sheet renamed");
            book.delete_rows(SHEET, at("A1").row, 1).unwrap();
            assert_saved(&book, ["Sales!$D$2", "$D$3"], "row deleted");
            for (step, formulas) in [
                ("row back", ["Sales!$D$3", "$D$4"]),
                ("name back", ["Data!$D$3", "$D$4"]),
                ("column gone", ["Data!$C$3", "$C$4"]),
                ("rows gone", ["Data!$C$1", "$C$2"]),
            ] {
                book.undo().unwrap();
                assert_saved(&book, formulas, step);
            }
        }
    }
}

// The name of the sheet in the file is changed where the save copies the part.
#[test]
fn a_renamed_sheet_has_its_new_name_in_the_thresholds_of_every_save() {
    for formula in ["Data!$C$1", "SUM(Data!$C$1:$C$2)"] {
        for kind in TYPES {
            for reader in READERS {
                for target in [SaveTarget::Document, SaveTarget::Copy] {
                    let dir = tempfile::tempdir().unwrap();
                    let path = dir.path().join("book.xlsx");
                    write(&path, &every_rule(kind, formula));
                    let mut book = open(&path, reader);
                    book.rename_sheet(SHEET, "R&D").unwrap();
                    let saved = match target {
                        SaveTarget::Document => path,
                        SaveTarget::Copy => dir.path().join("copy.xlsx"),
                    };
                    let sheet = saved_sheet(&book, &saved, target);
                    let written = formula.replace("Data", "&apos;R&amp;D&apos;");
                    let sheet = sheet.replace('\'', "&apos;");
                    let what = format!("{kind}, {reader:?}, {target:?}");
                    assert_every_threshold(&sheet, kind, &written, &what);
                }
            }
        }
    }
}

#[test]
fn a_scale_is_painted_from_its_cells_where_a_row_inserted_left_them() {
    let (mut book, _file) = book_with(&scale("num", ["$C$1", "$C$2"]), XlsxReader::Fast);
    book.insert_rows(SHEET, at("A1").row, 1).unwrap();
    assert_eq!(shades_on(&book, SHEET, "A2:A11"), between(3.0, 8.0));
    book.set_input(SHEET, at("C2"), "5").unwrap();
    assert_eq!(shades_on(&book, SHEET, "A2:A11"), between(5.0, 8.0));
}

#[test]
fn a_rule_copied_keeps_the_cells_and_the_types_of_its_thresholds() {
    let (mut book, _file) = book_with(&scale("num", ["$C$1", "$C$2"]), XlsxReader::Fast);
    let copied = book.copy(SHEET, range("A1:A10")).unwrap();
    book.paste_special(
        SHEET,
        range("E1"),
        &copied,
        PasteContent::All,
        Orientation::AsCopied,
        Blanks::Paste,
    )
    .unwrap();
    assert_eq!(shades_on(&book, SHEET, "E1:E10"), between(3.0, 8.0));
    book.set_input(SHEET, at("C1"), "5").unwrap();
    assert_eq!(shades_on(&book, SHEET, "E1:E10"), between(5.0, 8.0));

    book.duplicate_sheet(SHEET).unwrap();
    let copy = SheetId(1);
    book.set_input(copy, at("C1"), "4").unwrap();
    assert_eq!(shades_on(&book, copy, "A1:A10"), between(4.0, 8.0));
    assert_eq!(shades(&book), between(5.0, 8.0));
}

#[test]
fn a_rule_at_rest_keeps_its_thresholds() {
    let dir = tempfile::tempdir().unwrap();
    for kind in TYPES {
        let (book, _file) = book_with(&scale(kind, ["$C$1", "$C$2"]), XlsxReader::Fast);
        let dump = dir.path().join(format!("{kind}.zkh"));
        let kept = book.hibernate(&dump).unwrap();
        let mut awake = Workbook::wake(&dump, &kept).unwrap();
        assert_eq!(shades(&awake), shades(&book), "{kind}");
        awake.set_input(SHEET, at("F1"), "1").unwrap();
        let written = format!(r#"<cfvo type="{kind}" val="$C$1"/>"#);
        assert!(saved_copy(&awake).contains(&written), "{kind}");
    }
}

// Each kind of rule, and the ones kept in the extension list too: the limits of the bar and the
// stars, which the main part cannot hold.
fn every_rule(kind: &str, formula: &str) -> String {
    let value = format!(r#"<cfvo type="{kind}" val="{formula}"/>"#);
    let extended = format!(r#"<x14:cfvo type="{kind}"><xm:f>{formula}</xm:f></x14:cfvo>"#);
    let least = r#"<cfvo type="percent" val="0"/>"#;
    let least_extended = r#"<x14:cfvo type="percent"><xm:f>0</xm:f></x14:cfvo>"#;
    let rule = |priority: u32, kind: &str, inside: &str| {
        format!(
            r#"<conditionalFormatting sqref="A1:A10"><cfRule type="{kind}" priority="{priority}">{inside}</cfRule></conditionalFormatting>"#
        )
    };
    let colors = r#"<color rgb="FFFF0000"/><color rgb="FF00FF00"/>"#;
    [
        rule(
            1,
            "colorScale",
            &format!("<colorScale>{value}<cfvo type=\"max\"/>{colors}</colorScale>"),
        ),
        rule(
            2,
            "iconSet",
            &format!(
                r#"<iconSet iconSet="3Arrows">{least}{value}<cfvo type="num" val="9"/></iconSet>"#
            ),
        ),
        rule(
            3,
            "dataBar",
            &format!(
                r#"<dataBar>{value}<cfvo type="max"/><color rgb="FF638EC6"/></dataBar><extLst><ext uri="{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:id>{{1}}</x14:id></ext></extLst>"#
            ),
        ),
        format!(
            r#"<extLst><ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:conditionalFormattings xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:conditionalFormatting><x14:cfRule type="dataBar" id="{{1}}"><x14:dataBar>{extended}<x14:cfvo type="max"/></x14:dataBar></x14:cfRule><xm:sqref>A1:A10</xm:sqref></x14:conditionalFormatting><x14:conditionalFormatting><x14:cfRule type="iconSet" priority="4" id="{{2}}"><x14:iconSet iconSet="3Stars">{least_extended}{extended}<x14:cfvo type="num"><xm:f>9</xm:f></x14:cfvo></x14:iconSet></x14:cfRule><xm:sqref>A1:A10</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>"#
        ),
    ]
    .concat()
}

fn assert_every_threshold(sheet: &str, kind: &str, formula: &str, what: &str) {
    for (written, rules) in [
        (format!(r#"<cfvo type="{kind}" val="{formula}"/>"#), 3),
        (
            format!(r#"<x14:cfvo type="{kind}"><xm:f>{formula}</xm:f></x14:cfvo>"#),
            2,
        ),
    ] {
        assert_eq!(
            sheet.matches(&written).count(),
            rules,
            "{what}: {written} in {sheet}"
        );
    }
}

#[test]
fn every_rule_saves_the_types_and_the_formulas_it_had() {
    // The last three are no formulas: nothing is painted from them, and nothing is lost.
    for formula in [
        "$C$1",
        "MAX($C$1,2)",
        "LEN(&quot;_x005F_x0041_&quot;)",
        "$C$1+",
        "1,5",
        "NaN",
    ] {
        for kind in TYPES {
            for reader in READERS {
                for target in [SaveTarget::Document, SaveTarget::Copy] {
                    let dir = tempfile::tempdir().unwrap();
                    let path = dir.path().join("book.xlsx");
                    write(&path, &every_rule(kind, formula));
                    let mut book = open(&path, reader);
                    let what = format!("{kind}, {reader:?}, {target:?}");
                    book.set_input(SHEET, at("F1"), "1").unwrap();
                    let saved = match target {
                        SaveTarget::Document => path.clone(),
                        SaveTarget::Copy => dir.path().join("copy.xlsx"),
                    };
                    let sheet = saved_sheet(&book, &saved, target);
                    assert_every_threshold(&sheet, kind, formula, &what);

                    // The rule moves, so a save cannot copy it from the file.
                    let mut again = open(&saved, reader);
                    assert_eq!(shades(&again), shades(&book), "{what}");
                    again.insert_rows(SHEET, at("A6").row, 1).unwrap();
                    let sheet = saved_sheet(&again, &saved, target);
                    assert!(sheet.contains(r#"sqref="A1:A11""#), "{what}");
                    assert_every_threshold(&sheet, kind, formula, &what);
                }
            }
        }
    }
}

#[test]
fn a_threshold_that_is_no_formula_paints_nothing() {
    for formula in ["$C$1+", "1,5", "NaN", "inf", ""] {
        for kind in TYPES {
            let (book, _file) = book_with(&scale(kind, [formula, "$C$2"]), XlsxReader::Fast);
            assert_eq!(shades(&book), unpainted(), "{kind}, {formula:?}");
        }
    }
}

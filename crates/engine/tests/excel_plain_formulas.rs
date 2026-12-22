// Plain formulas over ranges, with the text and the value Excel 2021 gives when it opens them.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const FORMULA_COLUMN: u16 = 4;
const COLUMNS: [[f64; 3]; 3] = [[-1.0, 2.0, -3.0], [10.0, -20.0, 30.0], [1.0, 2.0, 2.0]];
const NEW_NAMES: [&str; 4] = ["XOR(", "IFS(", "IFNA(", "SWITCH("];
// The writer makes a dynamic array of a formula with SWITCH, so it is given another name.
const SWITCH_AS_WRITTEN: &str = "SWITXH";

// Row, how Excel shows the formula and its value. The file holds it without the `@`.
type Answer = (u32, &'static str, &'static str);
const ANSWERS: [Answer; 30] = [
    (2, "SUMPRODUCT(MAX((A1:A3>0)*B1:B3))", "0"),
    (10, "SUMPRODUCT(MIN(ABS(@A1:A3)))", "#VALUE!"),
    (14, "SUMPRODUCT(AVERAGE(ABS(@A1:A3)))", "#VALUE!"),
    (18, "SUMPRODUCT(SUM(ABS(@A1:A3)))", "#VALUE!"),
    (30, "MIN(ABS(@A1:A3))", "#VALUE!"),
    (38, "COUNT(ABS(@A1:A3))", "0"),
    (42, "AND(ABS(@A1:A3)>0)", "#VALUE!"),
    (46, "OR(@A1:A3>1)", "#VALUE!"),
    (50, "XOR(@A1:A3>0)", "#VALUE!"),
    (98, "SUMPRODUCT(IFERROR(@A1:A3,B1:B3))", "20"),
    (102, "SUMPRODUCT(IFERROR(1/0,ABS(@A1:A3)))", "#VALUE!"),
    (106, "SUMPRODUCT(IFNA(@A1:A3,0))", "#VALUE!"),
    (110, "SUMPRODUCT(IFS(@A1:A3>0,B1:B3,TRUE,0))", "#VALUE!"),
    (114, "SUM(IFS($A$1=-1,B1:B3))", "20"),
    (118, "SUMPRODUCT(SWITCH(@C1:C3,1,B1:B3,0))", "#VALUE!"),
    (122, "SUM(SWITCH(1,1,B1:B3))", "20"),
    (126, "INDEX(IF($A$1=-1,A1:A3,B1:B3),3)", "-3"),
    (134, "INDEX(IF(@A1:A3>0,B1:B3,0),2)", "#VALUE!"),
    (138, "SUM(IF(@A1:A3>0,B1:B3))", "#VALUE!"),
    (150, "SUMPRODUCT((A1:A3>0)*B1:B3)", "-20"),
    (154, "COUNTIF(A1:A3,@A1:A3)", "0"),
    (158, "SUM(COUNTIF(A1:A3,@A1:A3))", "0"),
    (174, "WORKDAY(46000,5,C1:C3)", "46007"),
    (178, "NETWORKDAYS(46000,46010,C1:C3)", "9"),
    (218, "SUMPRODUCT(VLOOKUP(@A1:A3,A1:B3,2,FALSE))", "#VALUE!"),
    (222, "SUM(SUMIF(A1:A3,@A1:A3,B1:B3))", "0"),
    (226, "T(A1:A3)", ""),
    (230, "TYPE(@A1:A3)", "16"),
    (241, "N(A1:A3)", "-1"),
    (245, "SUMPRODUCT(N(A1:A3))", "-1"),
];

// Over the numbers from 1 to 9, from rows no range is in line with.
const COUNTED: [[f64; 9]; 1] = [[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]];
const COUNTED_ANSWERS: [Answer; 4] = [
    (12, "SUM(IFERROR(@A1:A3*1,0))", "0"),
    (13, "SUMPRODUCT(IFERROR(@A1:A3*1,0))", "0"),
    (14, "INDEX(A1:A9,MATCH(1,(@A1:A9>1)*1,0))", "#VALUE!"),
    (15, "SUM(N(A1:A3))", "1"),
];

fn in_file(shown: &str) -> String {
    NEW_NAMES.iter().fold(shown.replace('@', ""), |text, name| {
        text.replace(name, &format!("_xlfn.{name}"))
    })
}

fn name_switch(path: &Path) {
    let mut archive = zip::ZipArchive::new(Cursor::new(std::fs::read(path).unwrap())).unwrap();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut content = String::new();
        entry.read_to_string(&mut content).unwrap();
        let options = zip::write::FileOptions::default();
        writer.start_file(entry.name(), options).unwrap();
        let content = content.replace(SWITCH_AS_WRITTEN, "SWITCH");
        writer.write_all(content.as_bytes()).unwrap();
    }
    std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

fn assert_shown(book: &Workbook, answers: &[Answer]) {
    for &(row, shown, value) in answers {
        let at = CellPos::new(
            RowIdx::clamped(i64::from(row) - 1),
            ColIdx::clamped(i64::from(FORMULA_COLUMN)),
        );
        assert_eq!(book.input(SHEET, at), format!("={shown}"));
        assert_eq!(book.cell(SHEET, at).text, value, "{shown}");
    }
}

// Changes every cell the formulas read and changes it back, so no value saved in the file counts.
fn recalculate<const ROWS: usize>(book: &mut Workbook, columns: &[[f64; ROWS]]) {
    for (col, values) in (0..).zip(columns) {
        for (row, value) in (0..).zip(values) {
            let at = CellPos::new(RowIdx::clamped(row), ColIdx::clamped(col));
            book.set_input(SHEET, at, "0").unwrap();
            book.set_input(SHEET, at, &value.to_string()).unwrap();
        }
    }
}

fn check_opened_and_saved<const ROWS: usize>(columns: &[[f64; ROWS]], answers: &[Answer]) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (col, values) in (0..).zip(columns) {
        for (row, value) in (0..).zip(values) {
            sheet.write_number(row, col, *value).unwrap();
        }
    }
    for &(row, shown, value) in answers {
        let written = in_file(shown).replace("SWITCH", SWITCH_AS_WRITTEN);
        let formula = Formula::new(format!("={written}")).set_result(value);
        sheet
            .write_formula(row - 1, FORMULA_COLUMN, formula)
            .unwrap();
    }
    source.save(&path).unwrap();
    name_switch(&path);
    for reader in [XlsxReader::IronCalc, XlsxReader::Fast] {
        let mut opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        assert_shown(&opened.workbook, answers);
        recalculate(&mut opened.workbook, columns);
        assert_shown(&opened.workbook, answers);
        let saved = dir.path().join("saved.xlsx");
        let snapshot = opened.workbook.save_snapshot(&saved, SaveTarget::Document);
        save_xlsx(snapshot.unwrap()).unwrap();
        assert_shown(&open_xlsx_with(&saved, reader).unwrap().workbook, answers);
    }
}

#[test]
fn both_readers_show_what_excel_shows_and_a_save_keeps_it() {
    check_opened_and_saved(&COLUMNS, &ANSWERS);
}

#[test]
fn a_formula_out_of_line_with_its_ranges_opens_as_in_excel() {
    check_opened_and_saved(&COUNTED, &COUNTED_ANSWERS);
}

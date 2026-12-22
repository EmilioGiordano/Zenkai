// Plain formulas over ranges, with the text and the value Excel 2021 gives when it opens them.
#![allow(clippy::unwrap_used)]

use rust_xlsxwriter::{Formula, Workbook as Source};
use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, ColIdx, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const FORMULA_COLUMN: u16 = 4;
const COLUMNS: [[f64; 3]; 3] = [[-1.0, 2.0, -3.0], [10.0, -20.0, 30.0], [1.0, 2.0, 2.0]];
const NEW_NAMES: [&str; 4] = ["XOR(", "IFS(", "IFNA(", "SWITCH("];

// Row, how Excel shows the formula and its value. The file holds it without the `@`.
const ANSWERS: [(u32, &str, &str); 27] = [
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
    (230, "TYPE(@A1:A3)", "16"),
];

fn in_file(shown: &str) -> String {
    NEW_NAMES.iter().fold(shown.replace('@', ""), |text, name| {
        text.replace(name, &format!("_xlfn.{name}"))
    })
}

fn assert_shown(book: &Workbook) {
    for (row, shown, value) in ANSWERS {
        let at = CellPos::new(
            RowIdx::clamped(i64::from(row) - 1),
            ColIdx::clamped(i64::from(FORMULA_COLUMN)),
        );
        assert_eq!(book.input(SHEET, at), format!("={shown}"));
        assert_eq!(book.cell(SHEET, at).text, value, "{shown}");
    }
}

#[test]
fn both_readers_show_what_excel_shows_and_a_save_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.xlsx");
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for (col, values) in (0..).zip(COLUMNS) {
        for (row, value) in (0..).zip(values) {
            sheet.write_number(row, col, value).unwrap();
        }
    }
    for (row, shown, value) in ANSWERS {
        let formula = Formula::new(format!("={}", in_file(shown))).set_result(value);
        sheet
            .write_formula(row - 1, FORMULA_COLUMN, formula)
            .unwrap();
    }
    source.save(&path).unwrap();
    for reader in [XlsxReader::IronCalc, XlsxReader::Fast] {
        let opened = open_xlsx_with(&path, reader).unwrap();
        assert_eq!(opened.fallback, None);
        assert_shown(&opened.workbook);
        let saved = dir.path().join("saved.xlsx");
        let snapshot = opened.workbook.save_snapshot(&saved, SaveTarget::Document);
        save_xlsx(snapshot.unwrap()).unwrap();
        assert_shown(&open_xlsx_with(&saved, reader).unwrap().workbook);
    }
}

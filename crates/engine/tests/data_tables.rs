// A what-if data table keeps the values of the file while the rest of the workbook is edited,
// and a save writes it back as the file had it.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use rust_xlsxwriter::{Table, TableColumn};
use zenkai_engine::find::{Case, Extent, Matcher, Scope, replace_all};
use zenkai_engine::{
    Blanks, CellEntry, Engine, EngineError, FillMode, MathPaste, Operand, Operation, Orientation,
    SaveTarget, Workbook, XlsxReader, YearlessDates, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, Language, Range, RowIdx, SheetId};

const SHEET: SheetId = SheetId(0);
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];

// The block of a workbook saved by Excel 2021: R1 is Q1*Q2, the row above holds the values of
// Q1 and the column before those of Q2.
const TWO_INPUTS: [&str; 3] = [
    r#"<c r="S2"><f t="dataTable" ref="S2:T4" dt2D="1" dtr="1" r1="Q1" r2="Q2"/><v>14</v></c><c r="T2"><v>16</v></c>"#,
    r#"<c r="S3"><v>21</v></c><c r="T3"><v>24</v></c>"#,
    r#"<c r="S4"><v>28</v></c><c r="T4"><v>32</v></c>"#,
];
const BY_ROW: &str = r#"<c r="C4"><f t="dataTable" ref="C4:D4" dt2D="0" dtr="1" r1="A1"/><v>14</v></c><c r="D4"><v>16</v></c>"#;
const BY_COLUMN: [&str; 2] = [
    r#"<c r="C9"><f t="dataTable" ref="C9:C10" dt2D="0" dtr="0" r1="A1"/><v>6</v></c>"#,
    r#"<c r="C10"><v>9</v></c>"#,
];
const ANCHORS: [(&str, &str); 3] = [
    ("S2", "=TABLE(Q1,Q2)"),
    ("C4", "=TABLE(A1,)"),
    ("C9", "=TABLE(,A1)"),
];
const RESULTS: [(&str, &str); 10] = [
    ("S2", "14"),
    ("T2", "16"),
    ("S3", "21"),
    ("T3", "24"),
    ("S4", "28"),
    ("T4", "32"),
    ("C4", "14"),
    ("D4", "16"),
    ("C9", "6"),
    ("C10", "9"),
];

fn worksheet(rows: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView tabSelected="1" workbookViewId="0"/></sheetViews><sheetData>{rows}</sheetData></worksheet>"#
    )
}

fn three_tables() -> String {
    let [second, third, fourth] = TWO_INPUTS;
    let [ninth, tenth] = BY_COLUMN;
    worksheet(&format!(
        r#"<row r="1"><c r="A1"><v>5</v></c><c r="Q1"><v>5</v></c><c r="R1"><f>Q1*Q2</f><v>30</v></c><c r="S1"><v>7</v></c><c r="T1"><v>8</v></c></row><row r="2"><c r="Q2"><v>6</v></c><c r="R2"><v>2</v></c>{second}</row><row r="3"><c r="C3"><v>7</v></c><c r="D3"><v>8</v></c><c r="R3"><v>3</v></c>{third}</row><row r="4"><c r="B4"><f>A1*2</f><v>10</v></c>{BY_ROW}<c r="R4"><v>4</v></c>{fourth}</row><row r="8"><c r="C8"><f>A1*3</f><v>15</v></c></row><row r="9"><c r="B9"><v>2</v></c>{ninth}</row><row r="10"><c r="B10"><v>3</v></c>{tenth}</row><row r="20"><c r="A20"><f>SUM(S2:T4)</f><v>135</v></c></row><row r="900"><c r="A900"><v>1</v></c></row>"#
    ))
}

fn build_xlsx(sheet1: &str) -> Vec<u8> {
    build_xlsx_naming(sheet1, "")
}

// `names` are the `<definedName>` elements of the workbook.
fn build_xlsx_naming(sheet1: &str, names: &str) -> Vec<u8> {
    let workbook = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets>{names}</workbook>"#
    );
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default();
    let parts = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/styles.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#,
        ),
        ("xl/workbook.xml", workbook.as_str()),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        ("xl/worksheets/sheet1.xml", sheet1),
    ];
    for (name, body) in parts {
        zip.start_file(name, options).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn sheet1_of(xlsx: Vec<u8>) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(xlsx)).unwrap();
    let mut part = archive.by_name("xl/worksheets/sheet1.xml").unwrap();
    let mut xml = String::new();
    part.read_to_string(&mut xml).unwrap();
    xml
}

fn try_open(sheet1: &str, reader: XlsxReader) -> Result<Workbook, EngineError> {
    try_open_xlsx(&build_xlsx(sheet1), reader)
}

fn try_open_xlsx(xlsx: &[u8], reader: XlsxReader) -> Result<Workbook, EngineError> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    std::fs::write(&path, xlsx).unwrap();
    open_xlsx_with(&path, reader).map(|opened| {
        assert_eq!(opened.fallback, None);
        opened.workbook
    })
}

fn opened(reader: XlsxReader) -> Workbook {
    try_open(&three_tables(), reader).unwrap()
}

// As the app does: a save that cannot copy from the file is made again, whole.
fn save(book: &Workbook, path: &Path) -> String {
    match save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()) {
        Err(EngineError::RowsNotCopied { .. }) => {
            save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap()
        }
        written => written.unwrap(),
    }
    sheet1_of(std::fs::read(path).unwrap())
}

// Without the view: an edit moves the selected cell of the engine, also one that is refused.
fn saved(book: &Workbook) -> String {
    let xml = sheet1_of(book.to_xlsx().unwrap());
    let (before, rest) = xml.split_once("<sheetViews>").unwrap();
    let (_, after) = rest.split_once("</sheetViews>").unwrap();
    format!("{before}{after}")
}

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn range(a1: &str) -> Range {
    let (start, end) = a1.split_once(':').unwrap_or((a1, a1));
    Range::new(pos(start), pos(end))
}

fn row(number: i64) -> RowIdx {
    RowIdx::clamped(number - 1)
}

fn col(letter: &str) -> ColIdx {
    pos(&format!("{letter}1")).col
}

fn assert_cells(book: &Workbook, sheet: SheetId, cells: &[(&str, &str)]) {
    for (cell, text) in cells {
        assert_eq!(book.cell(sheet, pos(cell)).text, *text, "{cell}");
    }
}

fn assert_inputs(book: &Workbook, sheet: SheetId, cells: &[(&str, &str)]) {
    for (cell, input) in cells {
        assert_eq!(book.input(sheet, pos(cell)), *input, "{cell}");
    }
}

fn assert_tables(book: &Workbook) {
    assert_inputs(book, SHEET, &ANCHORS);
    assert_cells(book, SHEET, &RESULTS);
}

fn assert_written(xml: &str, cells: &[&str]) {
    for cell in cells {
        assert!(xml.contains(cell), "{cell}\n{xml}");
    }
}

fn assert_tables_written(xml: &str) {
    assert_written(xml, &TWO_INPUTS);
    assert_written(xml, &[BY_ROW]);
    assert_written(xml, &BY_COLUMN);
}

fn cut(book: &mut Workbook, from: &str, sheet: SheetId, to: &str) -> Result<(), EngineError> {
    let copied = book.copy(SHEET, range(from)).unwrap();
    book.paste(sheet, pos(to), &copied, true)
}

fn copy(book: &mut Workbook, from: &str, to: &str) -> Result<(), EngineError> {
    let copied = book.copy(SHEET, range(from)).unwrap();
    book.paste(SHEET, pos(to), &copied, false)
}

type Edit = fn(&mut Workbook) -> Result<(), EngineError>;
type Cells = [(&'static str, &'static str)];

#[test]
fn the_three_kinds_of_table_open_with_the_values_of_the_file() {
    for reader in READERS {
        let book = opened(reader);
        assert_tables(&book);
        assert_cells(&book, SHEET, &[("R1", "30"), ("A20", "135")]);
        assert!(book.unknown_functions().is_empty());
        assert_eq!(book.unparsed_formulas(), 0);
        assert_eq!(book.data_tables(), 3);
    }
}

// A copied part, blocks of rows far from a table and over it, and the whole sheet.
#[test]
fn each_way_of_saving_writes_the_tables_back() {
    let edits: [(&str, Edit); 4] = [
        ("none", |_| Ok(())),
        ("far", |book| book.set_input(SHEET, pos("A900"), "2")),
        ("beside", |book| book.set_input(SHEET, pos("R3"), "9")),
        ("frame", |book| book.set_frozen(SHEET, 1, 0)),
    ];
    for reader in READERS {
        for (label, edit) in edits {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("book.xlsx");
            std::fs::write(&path, build_xlsx(&three_tables())).unwrap();
            let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
            edit(&mut book).unwrap();
            for _ in 0..2 {
                assert_tables_written(&save(&book, &path));
                for again in READERS {
                    let reopened = open_xlsx_with(&path, again).unwrap();
                    assert_eq!(reopened.fallback, None, "{label}");
                    assert_tables(&reopened.workbook);
                }
                book.set_input(SHEET, pos("A901"), "3").unwrap();
            }
        }
    }
}

#[test]
fn the_attributes_keep_their_order_and_their_spelling() {
    for written in [
        r#"<f t="dataTable" ref="C2:C3" dt2D="0" dtr="0" r1="A1" ca="1"/>"#,
        r#"<f ca="0" r1="A1" ref="C2:C3" t="dataTable"/>"#,
        r#"<f t="dataTable" ref="C2:C3" dt2D="false" dtr="true" r1="A1"/>"#,
        r#"<f dtr="true" r2="A2" r1="A1" dt2D="true" ref="C2:C3" t="dataTable"/>"#,
        r#"<f t="dataTable" ref="C2:C3" dt2D="1" dtr="1" r1="A1" r2="A2" ca="1"/>"#,
    ] {
        let sheet = worksheet(&format!(
            r#"<row r="1"><c r="A1"><v>1</v></c></row><row r="2"><c r="C2">{written}<v>1.5</v></c></row><row r="3"><c r="C3"><v>2</v></c></row>"#
        ));
        for reader in READERS {
            let mut book = try_open(&sheet, reader).unwrap();
            book.set_input(SHEET, pos("E3"), "7").unwrap();
            assert_written(&saved(&book), &[written, r#"<c r="C3"><v>2</v></c>"#]);
        }
    }
}

#[test]
fn a_table_keeps_results_that_are_not_numbers() {
    let cells = [
        r#"<c r="C2" t="str"><f t="dataTable" ref="C2:C5" dt2D="0" dtr="0" r1="A1"/><v>a &amp; b</v></c>"#,
        r#"<c r="C3" t="b"><v>1</v></c>"#,
        r#"<c r="C4" t="e"><v>#DIV/0!</v></c>"#,
        r#"<c r="C5" t="str"><v></v></c>"#,
    ];
    let rows: String = (2..)
        .zip(cells)
        .map(|(row, cell)| format!(r#"<row r="{row}">{cell}</row>"#))
        .collect();
    let shown = [("C2", "a & b"), ("C3", "TRUE"), ("C4", "#DIV/0!")];
    for reader in READERS {
        let mut book = try_open(&worksheet(&rows), reader).unwrap();
        assert_cells(&book, SHEET, &shown);
        book.set_input(SHEET, pos("A1"), "4").unwrap();
        assert_cells(&book, SHEET, &shown);
        let xml = saved(&book);
        let again = try_open(&xml, reader).unwrap();
        assert_cells(&again, SHEET, &shown);
        assert_inputs(&again, SHEET, &[("C2", "=TABLE(,A1)")]);
    }
}

// What a save would not write back as it was keeps the whole workbook read only.
#[test]
fn a_table_in_another_form_does_not_open() {
    let first = r#"<c r="C2"><f t="dataTable" ref="C2:C3" dt2D="0" dtr="0" r1="A1"/><v>1</v></c>"#;
    let rest = r#"<c r="C3"><v>2</v></c>"#;
    let read = |first: &str, rest: &str, reader| {
        try_open(
            &worksheet(&format!(
                r#"<row r="2">{first}</row><row r="3">{rest}</row>"#
            )),
            reader,
        )
    };
    let firsts = [
        ("dt2D", "del1=\"0\" dt2D"),
        ("dt2D", "del2=\"1\" dt2D"),
        ("dt2D", "bx=\"0\" dt2D"),
        ("r1=\"A1\"", "r1=\"A1\" other=\"1\""),
        ("r1=\"A1\"", "r1=\"$A$1\""),
        ("r1=\"A1\"", "r1=\"A1:A2\""),
        ("r1=\"A1\"", "r1=\"\""),
        ("r1=\"A1\"", ""),
        ("r1=\"A1\"", "r1=\"A1\" r2=\"A2\""),
        ("dt2D=\"0\"", "dt2D=\"1\""),
        ("dt2D=\"0\"", "dt2D=\"no\""),
        ("dt2D=\"0\" dtr=\"0\"", "dt2D=\"1\" dtr=\"0\" r2=\"A2\""),
        ("ref=\"C2:C3\"", "ref=\"$C$2:C3\""),
        ("ref=\"C2:C3\"", "ref=\"C3:C4\""),
        ("ref=\"C2:C3\"", "ref=\"C2:C4\""),
        ("ref=\"C2:C3\"", ""),
        ("ref=\"C2:C3\"", "ref=\"C2:C2\""),
        ("/><v>", ">A1</f><v>"),
        ("<v>1</v>", "<f>A1</f><v>1</v>"),
        ("<f t", "<f>A1</f><f t"),
        ("<v>1</v>", ""),
        ("<v>1</v>", "<v></v>"),
        ("<v>1</v>", "<v>one</v>"),
        ("<c r=\"C2\">", "<c r=\"C2\" t=\"s\">"),
    ];
    let rests = [
        "",
        r#"<c r="C3"/>"#,
        r#"<c r="C3"><v>two</v></c>"#,
        r#"<c r="C3" t="s"><v>0</v></c>"#,
        r#"<c r="C3" t="e"><v>#CALC!</v></c>"#,
        r#"<c r="C3"><f>A1</f><v>2</v></c>"#,
        r#"<c r="C3"><f ca="1"/><v>2</v></c>"#,
    ];
    for reader in READERS {
        assert!(read(first, rest, reader).is_ok());
        for (from, to) in firsts {
            assert!(first.contains(from), "{from}");
            let other = first.replacen(from, to, 1);
            assert!(read(&other, rest, reader).is_err(), "{other}");
        }
        for other in rests {
            assert!(read(first, other, reader).is_err(), "{other}");
        }
    }
}

#[test]
fn an_edit_of_part_of_a_table_is_refused_and_changes_nothing() {
    let edits: [(&str, Edit); 22] = [
        ("type over a result", |book| {
            book.set_input(SHEET, pos("S3"), "1")
        }),
        ("type over the first cell", |book| {
            book.set_input(SHEET, pos("S2"), "1")
        }),
        ("type a formula", |book| {
            book.set_input(SHEET, pos("D4"), "=A1")
        }),
        ("empty a result", |book| {
            book.set_input(SHEET, pos("C10"), "")
        }),
        ("paste over a result", |book| copy(book, "A1", "T4")),
        ("paste over the first cell", |book| {
            copy(book, "R1:R2", "S1")
        }),
        ("fill down into it", |book| {
            book.fill(SHEET, range("S1:S2"), true)
        }),
        ("drag into it", |book| {
            book.extend(SHEET, range("R3"), range("R3:S3"), FillMode::Copy)
        }),
        ("sort it", |book| {
            book.sort(SHEET, range("R2:T4"), col("R"), true)
        }),
        ("sort a column of it", |book| {
            book.sort(SHEET, range("T2:T4"), col("T"), true)
        }),
        ("clear a column of it", |book| {
            book.clear(SHEET, range("S2:S4"))
        }),
        ("clear its first cell", |book| {
            book.clear(SHEET, range("C9"))
        }),
        ("insert a row in it", |book| {
            book.insert_rows(SHEET, row(3), 1)
        }),
        ("delete a row of it", |book| {
            book.delete_rows(SHEET, row(3), 1)
        }),
        ("insert a column in it", |book| {
            book.insert_columns(SHEET, col("T"), 1)
        }),
        ("delete a column of it", |book| {
            book.delete_columns(SHEET, col("T"), 1)
        }),
        ("insert a row below its header", |book| {
            book.insert_rows(SHEET, row(2), 1)
        }),
        ("insert a column after its header", |book| {
            book.insert_columns(SHEET, col("S"), 1)
        }),
        ("delete the column of its header", |book| {
            book.delete_columns(SHEET, col("R"), 1)
        }),
        ("cut a part of it", |book| cut(book, "S2:T3", SHEET, "V2")),
        ("cut it whole", |book| cut(book, "S2:T4", SHEET, "V2")),
        ("cut it with its inputs", |book| {
            cut(book, "Q1:T4", SheetId(1), "A1")
        }),
    ];
    refuse_each(&edits);
}

// For now: Excel does them, with #REF! in the results and `del1` in the file.
#[test]
fn an_edit_that_leaves_a_table_without_an_input_is_refused() {
    let edits: [(&str, Edit); 5] = [
        ("delete the row of an input", |book| {
            book.delete_rows(SHEET, row(1), 1)
        }),
        ("delete the column of two inputs", |book| {
            book.delete_columns(SHEET, col("Q"), 1)
        }),
        ("delete the column of one input", |book| {
            book.delete_columns(SHEET, col("A"), 1)
        }),
        ("cut an input to another sheet", |book| {
            cut(book, "Q1", SheetId(1), "A1")
        }),
        ("cut over an input", |book| cut(book, "R3", SHEET, "Q2")),
    ];
    refuse_each(&edits);
}

fn refuse_each(edits: &[(&str, Edit)]) {
    for reader in READERS {
        let mut book = opened(reader);
        book.add_sheet().unwrap();
        let (depth, before) = (book.undo_depth(), saved(&book));
        for (label, edit) in edits {
            let refused = edit(&mut book);
            assert!(
                matches!(refused, Err(EngineError::ArrayCellsKept)),
                "{label}: {refused:?}"
            );
            assert_tables(&book);
            assert_eq!(book.undo_depth(), depth, "{label}");
            assert_eq!(saved(&book), before, "{label}");
        }
    }
}

#[test]
fn a_whole_table_is_cleared_and_comes_back() {
    for reader in READERS {
        for cleared in ["S2:T4", "R1:U5"] {
            let mut book = opened(reader);
            book.clear(SHEET, range(cleared)).unwrap();
            assert_cells(&book, SHEET, &[("S2", ""), ("T4", ""), ("A20", "0")]);
            assert!(!saved(&book).contains(r#"ref="S2:T4""#));
            book.undo().unwrap();
            assert_tables(&book);
            assert_tables_written(&saved(&book));
            book.redo().unwrap();
            assert_cells(&book, SHEET, &[("S2", ""), ("T4", ""), ("C4", "14")]);
            book.set_input(SHEET, pos("S2"), "1").unwrap();
            assert_cells(&book, SHEET, &[("S2", "1")]);
        }
    }
}

#[test]
fn a_table_and_its_inputs_follow_the_lines_inserted_and_deleted_elsewhere() {
    let edits: [(&str, Edit, [&str; 3]); 4] = [
        (
            "a row above",
            |book| book.insert_rows(SHEET, row(1), 1),
            [
                r#"<c r="S3"><f t="dataTable" ref="S3:T5" dt2D="1" dtr="1" r1="Q2" r2="Q3"/><v>14</v></c>"#,
                r#"<c r="C5"><f t="dataTable" ref="C5:D5" dt2D="0" dtr="1" r1="A2"/><v>14</v></c>"#,
                r#"<c r="C10"><f t="dataTable" ref="C10:C11" dt2D="0" dtr="0" r1="A2"/><v>6</v></c>"#,
            ],
        ),
        (
            "two columns before",
            |book| book.insert_columns(SHEET, col("A"), 2),
            [
                r#"<c r="U2"><f t="dataTable" ref="U2:V4" dt2D="1" dtr="1" r1="S1" r2="S2"/><v>14</v></c>"#,
                r#"<c r="E4"><f t="dataTable" ref="E4:F4" dt2D="0" dtr="1" r1="C1"/><v>14</v></c>"#,
                r#"<c r="E9"><f t="dataTable" ref="E9:E10" dt2D="0" dtr="0" r1="C1"/><v>6</v></c>"#,
            ],
        ),
        (
            "a row between",
            |book| book.delete_rows(SHEET, row(6), 1),
            [
                TWO_INPUTS[0],
                BY_ROW,
                r#"<c r="C8"><f t="dataTable" ref="C8:C9" dt2D="0" dtr="0" r1="A1"/><v>6</v></c>"#,
            ],
        ),
        (
            "a column between",
            |book| book.delete_columns(SHEET, col("G"), 1),
            [
                r#"<c r="R2"><f t="dataTable" ref="R2:S4" dt2D="1" dtr="1" r1="P1" r2="P2"/><v>14</v></c>"#,
                BY_ROW,
                BY_COLUMN[0],
            ],
        ),
    ];
    for reader in READERS {
        for (label, edit, expected) in edits {
            let mut book = opened(reader);
            edit(&mut book).unwrap();
            assert_written(&saved(&book), &expected);
            book.undo().unwrap();
            assert_tables(&book);
            assert_tables_written(&saved(&book));
            book.redo().unwrap();
            let xml = saved(&book);
            assert_written(&xml, &expected);
            assert!(try_open(&xml, reader).is_ok(), "{label}");
        }
    }
}

#[test]
fn a_table_follows_its_inputs_when_they_are_cut() {
    let edits = [
        (
            "Q1",
            "P12",
            r#"<c r="S2"><f t="dataTable" ref="S2:T4" dt2D="1" dtr="1" r1="P12" r2="Q2"/><v>14</v></c>"#,
        ),
        (
            "A1:B2",
            "G12",
            r#"<c r="C4"><f t="dataTable" ref="C4:D4" dt2D="0" dtr="1" r1="G12"/><v>14</v></c>"#,
        ),
    ];
    for reader in READERS {
        for (from, to, expected) in edits {
            let mut book = opened(reader);
            cut(&mut book, from, SHEET, to).unwrap();
            assert_written(&saved(&book), &[expected]);
            book.undo().unwrap();
            assert_tables(&book);
            assert_tables_written(&saved(&book));
            book.redo().unwrap();
            assert_written(&saved(&book), &[expected]);
        }
    }
}

#[test]
fn a_whole_table_is_written_over_or_deleted_with_its_header() {
    let edits: [(&str, Edit, &Cells); 3] = [
        (
            "one value over it",
            |book| book.fill_with(SHEET, pos("S2"), "1", range("S2:T4")),
            &[("S2", "1"), ("T4", "1"), ("A20", "6")],
        ),
        (
            "a paste over it",
            |book| copy(book, "A1:D4", "Q1"),
            &[("S2", ""), ("S3", "7"), ("T4", "16")],
        ),
        (
            "its rows and its header",
            |book| book.delete_rows(SHEET, row(8), 3),
            &[("C9", ""), ("S2", "14"), ("A17", "135")],
        ),
    ];
    for reader in READERS {
        for (label, edit, expected) in edits {
            let mut book = opened(reader);
            edit(&mut book).unwrap_or_else(|error| panic!("{label}: {error}"));
            assert_cells(&book, SHEET, expected);
            assert!(try_open(&saved(&book), reader).is_ok(), "{label}");
            book.undo().unwrap();
            assert_tables(&book);
            assert_tables_written(&saved(&book));
            book.redo().unwrap();
            assert_cells(&book, SHEET, expected);
        }
    }
}

#[test]
fn a_copy_and_a_fill_of_its_cells_give_values() {
    for reader in READERS {
        let mut book = opened(reader);
        copy(&mut book, "S2:T4", "V2").unwrap();
        assert_inputs(
            &book,
            SHEET,
            &[("V2", "14"), ("W2", "16"), ("V3", "21"), ("W4", "32")],
        );
        copy(&mut book, "C9", "G9").unwrap();
        assert_inputs(&book, SHEET, &[("G9", "6")]);
        copy(&mut book, "R1:S2", "G12").unwrap();
        assert_inputs(&book, SHEET, &[("H13", "14")]);
        for (source, target, filled, value) in [
            ("S2", "S1:S2", "S1", "14"),
            ("S4", "S4:S5", "S5", "28"),
            ("T4", "T4:U4", "U4", "32"),
        ] {
            book.extend(SHEET, range(source), range(target), FillMode::Copy)
                .unwrap();
            assert_inputs(&book, SHEET, &[(filled, value)]);
        }
        assert_tables(&book);
        for _ in 0..6 {
            book.undo().unwrap();
        }
        assert_eq!(book.undo_depth(), 0);
        assert_inputs(&book, SHEET, &[("V2", ""), ("S1", "7"), ("U4", "")]);
        assert_tables(&book);
        assert_tables_written(&saved(&book));
    }
}

#[test]
fn a_table_goes_with_its_sheet() {
    for reader in READERS {
        let mut book = opened(reader);
        book.rename_sheet(SHEET, "What if").unwrap();
        assert_tables(&book);
        assert_tables_written(&saved(&book));

        book.duplicate_sheet(SHEET).unwrap();
        let second = SheetId(1);
        assert_inputs(&book, second, &ANCHORS);
        assert_cells(&book, second, &RESULTS);
        book.delete_rows(second, row(6), 1).unwrap();
        assert_inputs(&book, second, &[("C8", "=TABLE(,A1)")]);
        assert_tables(&book);

        book.delete_sheet(SHEET).unwrap();
        assert_inputs(&book, SHEET, &[("S2", "=TABLE(Q1,Q2)")]);
        for _ in 0..4 {
            book.undo().unwrap();
        }
        assert_tables(&book);
        assert_tables_written(&saved(&book));
        for _ in 0..3 {
            book.redo().unwrap();
        }
        assert_inputs(&book, second, &[("C8", "=TABLE(,A1)")]);
    }
}

// As in Excel, a number goes over the result of a table of one cell. Its rows stay where they
// are, as its formula would read other inputs from another row.
#[test]
fn a_table_of_one_cell_is_written_over_and_never_moved() {
    let cell = r#"<c r="C5"><f t="dataTable" ref="C5" dt2D="0" dtr="0" r1="B2"/><v>6</v></c>"#;
    let sheet = worksheet(&format!(
        r#"<row r="2"><c r="B2"><v>5</v></c></row><row r="4"><c r="C4"><f>B2*2</f><v>10</v></c></row><row r="5"><c r="B5"><v>3</v></c>{cell}</row><row r="6"><c r="C6"><v>3</v></c></row>"#
    ));
    for reader in READERS {
        let mut book = try_open(&sheet, reader).unwrap();
        for refused in [
            book.sort(SHEET, range("C5:C6"), col("C"), false),
            cut(&mut book, "C5", SHEET, "E5"),
            book.insert_rows(SHEET, row(5), 1),
        ] {
            assert!(
                matches!(refused, Err(EngineError::ArrayCellsKept)),
                "{refused:?}"
            );
        }
        book.set_input(SHEET, pos("E1"), "1").unwrap();
        assert_written(&saved(&book), &[cell]);
        for input in ["7", ""] {
            book.set_input(SHEET, pos("C5"), input).unwrap();
            assert_cells(&book, SHEET, &[("C5", input)]);
            book.undo().unwrap();
            assert_written(&saved(&book), &[cell]);
        }
    }
}

const DATES: YearlessDates = YearlessDates {
    language: Language::English,
    this_year: 2027,
};

fn one_cell_table() -> String {
    worksheet(
        r#"<row r="1"><c r="A1"><v>5</v></c></row><row r="5"><c r="C5"><f t="dataTable" ref="C5" dt2D="0" dtr="0" r1="A1"/><v>6</v></c></row>"#,
    )
}

// Excel takes TABLE in no formula that is entered, so the text of a table never replaces it.
#[test]
fn the_formula_of_a_table_is_not_entered_in_any_way() {
    type Enter = fn(&mut Workbook, &str, &str) -> Result<(), EngineError>;
    let ways: [(&str, Enter); 7] = [
        ("the formula bar", |book, area, text| {
            book.enter_typed(SHEET, range(area).start, text, DATES)
        }),
        ("Ctrl+Enter", |book, area, text| {
            book.fill_typed(SHEET, range(area).start, text, range(area), DATES)
        }),
        ("a fill", |book, area, text| {
            book.fill_with(SHEET, range(area).start, text, range(area))
        }),
        ("a fill over more", |book, area, text| {
            book.fill_with(SHEET, range(area).start, text, range("C2:U10"))
        }),
        ("a block of texts", |book, area, text| {
            let area = range(area);
            let row = vec![text.to_string(); usize::from(area.cols())];
            book.set_inputs(SHEET, area.start, &vec![row; area.rows() as usize])
        }),
        ("texts after others", |book, _, text| {
            let rows = [vec!["1".to_string()], vec![text.to_string()]];
            book.set_inputs(SHEET, pos("X1"), &rows)
        }),
        ("another cell", |book, _, text| {
            book.set_input(SHEET, pos("X1"), text)
        }),
    ];
    let tables = [
        (one_cell_table(), "C5", "=TABLE(,A1)"),
        (three_tables(), "C9:C10", "=TABLE(,A1)"),
        (three_tables(), "S2:T4", "=TABLE(Q1,Q2)"),
        (one_cell_table(), "C5", "=1+table (,A1)"),
    ];
    for reader in READERS {
        for (sheet, area, text) in &tables {
            let mut book = try_open(sheet, reader).unwrap();
            let before = saved(&book);
            assert!(
                book.typed_refusal(SHEET, range(area).start, text).is_some()
                    && book.fill_refusal(SHEET, text, &[range(area)]).is_some()
            );
            for (way, enter) in ways {
                let entered = enter(&mut book, area, text);
                assert!(entered.is_err(), "{way} {area} {text}");
                assert_eq!(saved(&book), before, "{way} {area} {text}");
                assert_eq!(book.undo_depth(), 0, "{way} {area} {text}");
            }
        }
    }
}

#[test]
fn a_replacement_writes_no_formula_of_a_table() {
    for reader in READERS {
        let mut book = opened(reader);
        let before = saved(&book);
        for (find, with) in [("SUM", "TABLE"), ("TABLE", "SUM")] {
            let matcher = Matcher::new(find, Case::Ignore, Extent::Part).unwrap();
            let scope = Scope::Sheets(vec![SHEET]);
            let never = AtomicBool::new(false);
            let (_, result) = replace_all(&mut book, &matcher, with, &scope, DATES, &never);
            result.unwrap();
            assert_eq!(saved(&book), before, "{find}");
            assert_eq!(book.undo_depth(), 0, "{find}");
        }
    }
}

#[test]
fn the_word_table_is_entered_where_it_is_no_function() {
    let mut book = Workbook::new_empty().unwrap();
    book.rename_sheet(SHEET, "Table (2)").unwrap();
    for (cell, input, shown) in [
        ("A1", "=LEN(\"TABLE(1)\")", "8"),
        ("A2", "='Table (2)'!A1+1", "9"),
        ("A3", "'=TABLE(1)", "=TABLE(1)"),
        ("A4", "TABLE(1)", "TABLE(1)"),
    ] {
        book.set_input(SHEET, pos(cell), input).unwrap();
        assert_cells(&book, SHEET, &[(cell, shown)]);
    }
}

// Not a data table, but a formula that Excel does not know: it stays as it is, also when its
// column grows.
#[test]
fn a_table_function_in_an_ordinary_formula_opens_and_stays() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    let sheet = source.add_worksheet();
    sheet.write_formula(0, 5, "=TABLE(1,2)").unwrap();
    let columns = [
        TableColumn::new().set_header("Amount"),
        TableColumn::new()
            .set_header("Result")
            .set_formula("TABLE(3,4)"),
    ];
    let table = Table::new().set_columns(&columns);
    sheet.add_table(0, 0, 3, 1, &table).unwrap();
    source.save(&path).unwrap();
    for reader in READERS {
        let mut book = open_xlsx_with(&path, reader).unwrap().workbook;
        assert_eq!(book.data_tables(), 0);
        let formulas = [("F1", "=TABLE(1,2)"), ("B2", "=TABLE(3,4)")];
        assert_inputs(&book, SHEET, &formulas);
        book.insert_rows(SHEET, row(3), 1).unwrap();
        assert_inputs(&book, SHEET, &formulas);
        assert_inputs(&book, SHEET, &[("B3", ""), ("B5", "=TABLE(3,4)")]);
        copy(&mut book, "F1", "G1").unwrap();
        assert_inputs(&book, SHEET, &[("G1", "=TABLE(1,2)")]);
    }
    let fields = [vec!["=TABLE(1,2)".to_string()]];
    let book = Workbook::from_inputs_with_text(&fields, |_| false).unwrap();
    assert_inputs(&book, SHEET, &[("A1", "=TABLE(1,2)")]);
}

// As over an array: "You can't change part of an array", also over all of it.
#[test]
fn a_paste_with_an_operation_over_a_table_of_one_cell_is_refused() {
    let source = [vec![Operand::Number(5.0)]];
    let never = AtomicBool::new(false);
    for reader in READERS {
        let mut book = try_open(&one_cell_table(), reader).unwrap();
        let before = saved(&book);
        for operation in [
            Operation::Add,
            Operation::Subtract,
            Operation::Multiply,
            Operation::Divide,
        ] {
            for target in ["C5", "B4:D6"] {
                let math = MathPaste {
                    source: &source,
                    orientation: Orientation::AsCopied,
                    operation,
                    blanks: Blanks::Paste,
                };
                let losses = book.math_losses(SHEET, range(target), &math, &never);
                assert!(
                    matches!(losses, Err(EngineError::ArrayCellsKept)),
                    "{operation:?} {target}: {losses:?}"
                );
                let pasted = book.paste_math(SHEET, range(target), &math, &[], &never);
                assert!(
                    matches!(pasted, Err(EngineError::ArrayCellsKept)),
                    "{operation:?} {target}: {pasted:?}"
                );
                assert_eq!(saved(&book), before, "{operation:?} {target}");
            }
        }
        assert_eq!(book.undo_depth(), 0);
    }
}

#[test]
fn a_fill_continues_the_results_of_a_table_as_numbers() {
    for reader in READERS {
        for (source, target, mode, filled) in [
            (
                "C9:C10",
                "C9:C12",
                FillMode::Auto,
                [("C11", "12"), ("C12", "15")],
            ),
            (
                "C4:D4",
                "C4:F4",
                FillMode::Auto,
                [("E4", "18"), ("F4", "20")],
            ),
            ("C9", "C9:E9", FillMode::Series, [("D9", "7"), ("E9", "8")]),
        ] {
            let mut book = opened(reader);
            book.extend(SHEET, range(source), range(target), mode)
                .unwrap();
            assert_inputs(&book, SHEET, &filled);
            assert_tables(&book);
            book.undo().unwrap();
            assert_tables_written(&saved(&book));
        }
    }
}

// As the app puts back what an agent wrote over.
#[test]
fn a_table_written_over_is_put_back_from_its_entries() {
    for reader in READERS {
        for (sheet, area) in [(one_cell_table(), "C5"), (three_tables(), "S2:T4")] {
            let mut book = try_open(&sheet, reader).unwrap();
            let (before, area) = (saved(&book), range(area));
            let cells: Vec<CellPos> = area.positions().collect();
            let entries: Vec<Vec<CellEntry>> = book
                .cell_entries(SHEET, cells)
                .chunks(usize::from(area.cols()))
                .map(<[CellEntry]>::to_vec)
                .collect();
            book.fill_with(SHEET, area.start, "1", area).unwrap();
            assert_ne!(saved(&book), before);
            book.restore_entries(SHEET, area.start, &entries).unwrap();
            assert_eq!(saved(&book), before);
            book.undo().unwrap();
            book.undo().unwrap();
            assert_eq!(saved(&book), before);
        }
    }
}

// A name cannot make the formula of a table one that is calculated.
#[test]
fn a_name_table_leaves_the_values_of_a_table() {
    let names = r#"<definedNames><definedName name="TABLE">_xlfn.LAMBDA(_xlpm.a,_xlpm.b,_xlpm.a+_xlpm.b)</definedName></definedNames>"#;
    let xlsx = build_xlsx_naming(&three_tables(), names);
    for reader in READERS {
        let mut book = try_open_xlsx(&xlsx, reader).unwrap();
        assert_tables(&book);
        book.set_input(SHEET, pos("Q1"), "50").unwrap();
        assert_tables(&book);
        assert_tables_written(&saved(&book));
    }
}

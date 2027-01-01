#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Read, Write};
use std::path::Path;

use ironcalc::base::UserModel;
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, ValueKind};
use zenkai_xlsx_reader::limits::MAX_FORMULA_CHARS;

use crate::file::{Unsupported, open_xlsx};
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

struct ExtraSheetParts {
    sheet_index: usize,
    merge_cells: Vec<String>,
    table_parts: Vec<(String, String, String)>,
    drawing_rel: Option<(String, String, String)>,
}

fn write_book_with_tables(path: &Path, book: &Workbook, extras: &[ExtraSheetParts]) {
    let base = book.to_xlsx().unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(base)).unwrap();
    let mut out = Cursor::new(Vec::new());
    let mut extra_files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut content_overrides = String::new();
    for extra in extras {
        let mut rels_body = String::new();
        for (rel_id, part, xml) in &extra.table_parts {
            let target = part
                .strip_prefix("xl/")
                .map(|rest| format!("../{rest}"))
                .unwrap_or_else(|| format!("/{part}"));
            rels_body.push_str(&format!(
                r#"<Relationship Id="{rel_id}" Type="{REL_NS}/table" Target="{target}"/>"#
            ));
            extra_files.push((part.clone(), xml.as_bytes().to_vec()));
            content_overrides.push_str(&format!(
                r#"<Override PartName="/{part}" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/>"#
            ));
        }
        if let Some((rel_id, part, xml)) = &extra.drawing_rel {
            let target = part
                .strip_prefix("xl/")
                .map(|rest| format!("../{rest}"))
                .unwrap_or_else(|| format!("/{part}"));
            rels_body.push_str(&format!(
                r#"<Relationship Id="{rel_id}" Type="{REL_NS}/drawing" Target="{target}"/>"#
            ));
            extra_files.push((part.clone(), xml.as_bytes().to_vec()));
            content_overrides.push_str(&format!(
                r#"<Override PartName="/{part}" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/>"#
            ));
        }
        if !rels_body.is_empty() {
            let rels_path = format!(
                "xl/worksheets/_rels/sheet{}.xml.rels",
                extra.sheet_index + 1
            );
            let rels_xml = format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="{PKG_RELS}">{rels_body}</Relationships>"#
            );
            extra_files.push((rels_path, rels_xml.into_bytes()));
        }
    }
    {
        let mut writer = zip::ZipWriter::new(&mut out);
        let options =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            let name = entry.name().to_string();
            let mut body = Vec::new();
            entry.read_to_end(&mut body).unwrap();
            if name == "[Content_Types].xml" && !content_overrides.is_empty() {
                let text = String::from_utf8(body).unwrap();
                body = text
                    .replacen("</Types>", &format!("{content_overrides}</Types>"), 1)
                    .into_bytes();
            }
            for extra in extras {
                let sheet_part = format!("xl/worksheets/sheet{}.xml", extra.sheet_index + 1);
                if name == sheet_part {
                    let mut text = String::from_utf8(body).unwrap();
                    if !extra.merge_cells.is_empty() {
                        let merges: String = extra
                            .merge_cells
                            .iter()
                            .map(|r| format!(r#"<mergeCell ref="{r}"/>"#))
                            .collect();
                        let block = format!(
                            r#"<mergeCells count="{}">{merges}</mergeCells>"#,
                            extra.merge_cells.len()
                        );
                        if let Some(at) = text.find("</autoFilter>") {
                            let end = at + "</autoFilter>".len();
                            text.insert_str(end, &block);
                        } else {
                            text =
                                text.replacen("</sheetData>", &format!("</sheetData>{block}"), 1);
                        }
                    }
                    let mut tail = String::new();
                    if let Some((rel_id, _, _)) = &extra.drawing_rel {
                        tail.push_str(&format!(r#"<drawing r:id="{rel_id}"/>"#));
                    }
                    if !extra.table_parts.is_empty() {
                        let parts: String = extra
                            .table_parts
                            .iter()
                            .map(|(rel_id, _, _)| format!(r#"<tablePart r:id="{rel_id}"/>"#))
                            .collect();
                        tail.push_str(&format!(
                            r#"<tableParts count="{}">{parts}</tableParts>"#,
                            extra.table_parts.len()
                        ));
                    }
                    text = text.replacen("</worksheet>", &format!("{tail}</worksheet>"), 1);
                    body = text.into_bytes();
                }
            }
            writer.start_file(&name, options).unwrap();
            writer.write_all(&body).unwrap();
        }
        for (name, body) in extra_files {
            writer.start_file(&name, options).unwrap();
            writer.write_all(&body).unwrap();
        }
        writer.finish().unwrap();
    }
    std::fs::write(path, out.into_inner()).unwrap();
}

fn read_zip_text(path: &Path, entry: &str) -> Option<String> {
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut file = archive.by_name(entry).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    Some(text)
}

fn sample_table_xml(
    id: u32,
    name: &str,
    range: &str,
    filter: &str,
    sort: &str,
    cond: &str,
) -> String {
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<table xmlns="{main}" id="{id}" name="{name}" displayName="{name}" ref="{range}" headerRowCount="1" totalsRowCount="1">"#,
            r#"<autoFilter ref="{filter}"><sortState ref="{sort}"><sortCondition ref="{cond}"/></sortState></autoFilter>"#,
            r#"<tableColumns count="3">"#,
            r#"<tableColumn id="1" name="Item" totalsRowLabel="Total"/>"#,
            r#"<tableColumn id="2" name="Price" totalsRowFunction="sum"><totalsRowFormula>SUM(C3:C5)</totalsRowFormula></tableColumn>"#,
            r#"<tableColumn id="3" name="Total" totalsRowFunction="custom">"#,
            r#"<calculatedColumnFormula>[@Price]*$G$1</calculatedColumnFormula>"#,
            r#"<totalsRowFormula>SUBTOTAL(109,[Total])</totalsRowFormula>"#,
            r#"</tableColumn>"#,
            r#"</tableColumns>"#,
            r#"<tableStyleInfo name="TableStyleMedium2" showRowStripes="1"/>"#,
            r#"</table>"#
        ),
        main = MAIN,
        id = id,
        name = name,
        range = range,
        filter = filter,
        sort = sort,
        cond = cond,
    )
}

fn build_sample_book(path: &Path, with_sheet_filter: bool) {
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    book.set_input(sheet, pos("G1"), "2").unwrap();
    let rows = vec![
        vec!["Item".to_string(), "Price".to_string(), "Total".to_string()],
        vec!["A".to_string(), "10".to_string(), "=C3*$G$1".to_string()],
        vec!["B".to_string(), "20".to_string(), "=C4*$G$1".to_string()],
        vec!["C".to_string(), "30".to_string(), "=C5*$G$1".to_string()],
        vec![
            "Total".to_string(),
            "=SUM(C3:C5)".to_string(),
            "=SUM(D3:D5)".to_string(),
        ],
    ];
    book.set_inputs(sheet, pos("B2"), &rows).unwrap();
    if with_sheet_filter {
        let filter_rows = vec![
            vec!["Key".to_string(), "Val".to_string()],
            vec!["x".to_string(), "1".to_string()],
            vec!["y".to_string(), "2".to_string()],
        ];
        book.set_inputs(sheet, pos("H2"), &filter_rows).unwrap();
        book.toggle_auto_filter(sheet, Range::parse_a1("H2:I4").unwrap())
            .unwrap();
    }
    let table_xml = sample_table_xml(1, "Sales", "B2:D6", "B2:D5", "B3:D5", "C3:C5");
    write_book_with_tables(
        path,
        &book,
        &[ExtraSheetParts {
            sheet_index: 0,
            merge_cells: Vec::new(),
            table_parts: vec![(
                "rId1".to_string(),
                "xl/tables/table1.xml".to_string(),
                table_xml,
            )],
            drawing_rel: None,
        }],
    );
}

#[test]
fn shift_table_rows_and_columns_updates_xml_sheet_filter_and_reopens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales.xlsx");
    build_sample_book(&path, true);

    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    // Insert 2 rows above -> B4:D8, filter B4:D7, sort B5:D7, cond C5:C7, $G$3, SUM(C5:C7)
    book.insert_rows(sheet, RowIdx::new(0).unwrap(), 2).unwrap();
    // Insert 1 row inside data (at 1-based row 6) -> B4:D9, filter B4:D8, sort B5:D8, SUM(C5:C8)
    book.insert_rows(sheet, RowIdx::new(5).unwrap(), 1).unwrap();
    // Insert 1 row right above totals (at 1-based row 9) -> B4:D10, filter B4:D9, sort B5:D9
    book.insert_rows(sheet, RowIdx::new(8).unwrap(), 1).unwrap();
    // Delete 1 data row (1-based row 6) -> B4:D9, filter B4:D8, sort B5:D8
    book.delete_rows(sheet, RowIdx::new(5).unwrap(), 1).unwrap();
    // Insert 1 column to the left -> C4:E9, filter C4:E8, sort C5:E8, cond D5:D8, $H$3
    book.insert_columns(sheet, ColIdx::new(0).unwrap(), 1)
        .unwrap();

    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();

    let table_xml = read_zip_text(&path, "xl/tables/table1.xml").unwrap();
    assert!(table_xml.contains(r#"ref="C4:E9""#), "{table_xml}");
    assert!(
        table_xml.contains(r#"<autoFilter ref="C4:E8">"#),
        "{table_xml}"
    );
    assert!(
        table_xml.contains(r#"<sortState ref="C5:E8"><sortCondition ref="D5:D8"/></sortState>"#),
        "{table_xml}"
    );
    assert!(
        table_xml.contains(r#"<calculatedColumnFormula>[@Price]*$H$3</calculatedColumnFormula>"#),
        "{table_xml}"
    );
    assert!(
        table_xml.contains(r#"<totalsRowFormula>SUM(D5:D7)</totalsRowFormula>"#),
        "{table_xml}"
    );
    let sheet_xml = read_zip_text(&path, "xl/worksheets/sheet1.xml").unwrap();
    assert!(
        sheet_xml.contains(r#"<autoFilter ref="I4:J6""#),
        "{sheet_xml}"
    );
    assert!(sheet_xml.contains("<tableParts"), "{sheet_xml}");
    let workbook_xml = read_zip_text(&path, "xl/workbook.xml").unwrap();
    assert!(workbook_xml.contains("Sheet1!$I$4:$J$6"), "{workbook_xml}");

    let mut reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(reopened.cell(sheet, pos("D9")).number, Some(60.0));
    assert_eq!(reopened.cell(sheet, pos("E9")).number, Some(120.0));
    reopened
        .set_input(sheet, pos("A1"), "=SUM(Sales[Price])")
        .unwrap();
    assert_eq!(reopened.cell(sheet, pos("A1")).number, Some(60.0));
}

#[test]
fn undo_and_redo_restore_table_xml_and_parser_ranges_before_and_after_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("undo.xlsx");
    build_sample_book(&path, false);

    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    book.insert_rows(sheet, RowIdx::new(0).unwrap(), 3).unwrap();
    book.undo().unwrap();
    book.redo().unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().is_empty(), "{:?}", snap.dropped());
    save_xlsx(snap).unwrap();
    let shifted = read_zip_text(&path, "xl/tables/table1.xml").unwrap();
    assert!(shifted.contains(r#"ref="B5:D9""#), "{shifted}");

    book.undo().unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().is_empty(), "{:?}", snap.dropped());
    save_xlsx(snap).unwrap();
    let restored = read_zip_text(&path, "xl/tables/table1.xml").unwrap();
    assert!(restored.contains(r#"ref="B2:D6""#), "{restored}");
    let reopened = open_xlsx(&path).unwrap().workbook;
    assert_eq!(reopened.cell(sheet, pos("C6")).number, Some(60.0));
}

// A command over many runs must keep one snapshot of the tables, not one per run.
#[test]
fn moves_of_one_step_keep_one_entry_and_undo_and_redo_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("runs.xlsx");
    build_sample_book(&path, false);

    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    let before = book.carried.moves_taken();
    book.as_one_undo_step(|book| {
        for _ in 0..3 {
            book.insert_rows(sheet, RowIdx::new(0).unwrap(), 1)?;
            assert_eq!(book.carried.moves_taken(), before + 1);
        }
        Ok(())
    })
    .unwrap();
    let table_ref = |book: &Workbook| {
        let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
        assert!(snap.dropped().is_empty(), "{:?}", snap.dropped());
        save_xlsx(snap).unwrap();
        read_zip_text(&path, "xl/tables/table1.xml").unwrap()
    };
    assert!(table_ref(&book).contains(r#"ref="B5:D9""#));
    book.undo().unwrap();
    assert!(table_ref(&book).contains(r#"ref="B2:D6""#));
    book.redo().unwrap();
    assert!(table_ref(&book).contains(r#"ref="B5:D9""#));
    book.undo().unwrap();
    assert!(table_ref(&book).contains(r#"ref="B2:D6""#));
}

#[test]
fn cross_sheet_move_shifts_table_formulas_without_dropping_tables() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cross.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    let s1 = SheetId(0);
    let s2 = SheetId(1);
    book.set_input(s2, pos("A1"), "5").unwrap();
    book.set_inputs(
        s1,
        pos("B2"),
        &[
            vec!["Item".to_string(), "Price".to_string(), "Total".to_string()],
            vec![
                "A".to_string(),
                "10".to_string(),
                "=C3*Sheet2!$A$1".to_string(),
            ],
            vec![
                "B".to_string(),
                "20".to_string(),
                "=C4*Sheet2!$A$1".to_string(),
            ],
        ],
    )
    .unwrap();
    let table_xml = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<table xmlns="{MAIN}" id="1" name="T1" displayName="T1" ref="B2:D4" headerRowCount="1">"#,
            r#"<autoFilter ref="B2:D4"/>"#,
            r#"<tableColumns count="3">"#,
            r#"<tableColumn id="1" name="Item"/>"#,
            r#"<tableColumn id="2" name="Price"/>"#,
            r#"<tableColumn id="3" name="Total"><calculatedColumnFormula>[@Price]*Sheet2!$A$1</calculatedColumnFormula></tableColumn>"#,
            r#"</tableColumns></table>"#
        ),
        MAIN = MAIN,
    );
    write_book_with_tables(
        &path,
        &book,
        &[ExtraSheetParts {
            sheet_index: 0,
            merge_cells: Vec::new(),
            table_parts: vec![(
                "rId1".to_string(),
                "xl/tables/table1.xml".to_string(),
                table_xml,
            )],
            drawing_rel: None,
        }],
    );

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_rows(s2, RowIdx::new(0).unwrap(), 2).unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().is_empty(), "{:?}", snap.dropped());
    save_xlsx(snap).unwrap();

    let table_xml = read_zip_text(&path, "xl/tables/table1.xml").unwrap();
    assert!(table_xml.contains(r#"ref="B2:D4""#), "{table_xml}");
    assert!(
        table_xml
            .contains("<calculatedColumnFormula>[@Price]*Sheet2!$A$3</calculatedColumnFormula>"),
        "{table_xml}"
    );
}

#[test]
fn sheet_with_table_and_drawing_keeps_table_and_reports_only_drawing_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mixed.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    book.set_inputs(
        sheet,
        pos("B2"),
        &[
            vec!["Item".to_string(), "Price".to_string(), "Total".to_string()],
            vec!["A".to_string(), "10".to_string(), "20".to_string()],
            vec!["B".to_string(), "20".to_string(), "40".to_string()],
            vec!["C".to_string(), "30".to_string(), "60".to_string()],
            vec!["Total".to_string(), "60".to_string(), "120".to_string()],
        ],
    )
    .unwrap();
    let table_xml = sample_table_xml(1, "Sales", "B2:D6", "B2:D5", "B3:D5", "C3:C5");
    let drawing_xml = r#"<?xml version="1.0" encoding="UTF-8"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing"/>"#.to_string();
    write_book_with_tables(
        &path,
        &book,
        &[ExtraSheetParts {
            sheet_index: 0,
            merge_cells: Vec::new(),
            table_parts: vec![(
                "rId1".to_string(),
                "xl/tables/table1.xml".to_string(),
                table_xml,
            )],
            drawing_rel: Some((
                "rId2".to_string(),
                "xl/drawings/drawing1.xml".to_string(),
                drawing_xml,
            )),
        }],
    );

    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_rows(sheet, RowIdx::new(0).unwrap(), 1).unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert_eq!(snap.dropped(), &[Unsupported::Images]);
    save_xlsx(snap).unwrap();

    let rels = read_zip_text(&path, "xl/worksheets/_rels/sheet1.xml.rels").unwrap();
    assert!(rels.contains(r#"Id="rId1""#), "{rels}");
    assert!(!rels.contains(r#"Id="rId2""#), "{rels}");
    let table_xml = read_zip_text(&path, "xl/tables/table1.xml").unwrap();
    assert!(table_xml.contains(r#"ref="B3:D7""#), "{table_xml}");
}

#[test]
fn structured_references_typed_after_move_resolve_shifted_and_block_after_drop() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sref.xlsx");
    build_sample_book(&path, false);

    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    book.insert_rows(sheet, RowIdx::new(0).unwrap(), 2).unwrap();
    book.insert_columns(sheet, ColIdx::new(0).unwrap(), 1)
        .unwrap();
    book.set_input(sheet, pos("A1"), "=SUM(Sales[Price])")
        .unwrap();
    assert_eq!(book.cell(sheet, pos("A1")).number, Some(60.0));

    // Hibernate and wake must preserve the shifted table ranges for the parser.
    let dump = dir.path().join("book.hib");
    let kept = book.hibernate(&dump).unwrap();
    let mut woken = Workbook::wake(&dump, &kept).unwrap();
    woken
        .set_input(sheet, pos("A2"), "=SUM(Sales[Price])")
        .unwrap();
    assert_eq!(woken.cell(sheet, pos("A2")).number, Some(60.0));

    // Fallback drop removes the table from IronCalc's parser so stale refs cannot resolve.
    woken
        .delete_columns(sheet, ColIdx::new(2).unwrap(), 3)
        .unwrap();
    woken
        .set_input(sheet, pos("A3"), "=SUM(Sales[Price])")
        .unwrap();
    assert_eq!(woken.cell(sheet, pos("A3")).kind, ValueKind::Error);

    // Undo restores the table in the parser.
    woken.undo().unwrap();
    woken.undo().unwrap();
    woken
        .set_input(sheet, pos("A3"), "=SUM(Sales[Price])")
        .unwrap();
    assert_eq!(woken.cell(sheet, pos("A3")).number, Some(60.0));
}

fn assert_fallback_drops_table(action: impl FnOnce(&mut Workbook, SheetId)) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fallback.xlsx");
    build_sample_book(&path, false);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    action(&mut book, sheet);
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(
        snap.dropped().contains(&Unsupported::Tables),
        "expected Tables dropped, got {:?}",
        snap.dropped()
    );
    save_xlsx(snap).unwrap();
    let sheet_xml = read_zip_text(&path, "xl/worksheets/sheet1.xml").unwrap();
    assert!(!sheet_xml.contains("<tableParts"), "{sheet_xml}");
    assert!(read_zip_text(&path, "xl/worksheets/_rels/sheet1.xml.rels").is_none());
}

// Each new column is in the part under a name and an id of its own, and its header cell holds
// the name.
#[test]
fn inserting_columns_inside_a_table_adds_them_to_the_table_part() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("columns.xlsx");
    build_sample_book(&path, false);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_columns(SheetId(0), ColIdx::new(2).unwrap(), 2)
        .unwrap();
    assert_eq!(book.input(SheetId(0), pos("C2")), "Column1");
    assert_eq!(book.input(SheetId(0), pos("D2")), "Column2");
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert_eq!(snap.dropped(), &[]);
    save_xlsx(snap).unwrap();
    let xml = read_zip_text(&path, "xl/tables/table1.xml").unwrap();
    for held in [
        r#"ref="B2:F6""#,
        r#"<autoFilter ref="B2:F5"><sortState ref="B3:F5"><sortCondition ref="E3:E5"/>"#,
        r#"<tableColumns count="5"><tableColumn id="1" name="Item" totalsRowLabel="Total"/><tableColumn id="4" name="Column1"/><tableColumn id="5" name="Column2"/><tableColumn id="2" name="Price""#,
        "<calculatedColumnFormula>[@Price]*$I$1</calculatedColumnFormula>",
    ] {
        assert!(xml.contains(held), "{held} in {xml}");
    }
}

#[test]
fn fallback_column_delete_of_every_table_column_drops_and_reports() {
    assert_fallback_drops_table(|book, sheet| {
        book.delete_columns(sheet, ColIdx::new(1).unwrap(), 3)
            .unwrap();
    });
}

// The part keeps the columns that are left and their formulas, with #REF! where they named the
// deleted one, as Excel writes them.
#[test]
fn deleting_a_table_column_takes_it_out_of_the_table_part() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("column.xlsx");
    build_sample_book(&path, false);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.delete_columns(SheetId(0), ColIdx::new(2).unwrap(), 1)
        .unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert_eq!(snap.dropped(), &[]);
    save_xlsx(snap).unwrap();
    let xml = read_zip_text(&path, "xl/tables/table1.xml").unwrap();
    for held in [
        r#"ref="B2:C6""#,
        r#"<autoFilter ref="B2:C5">"#,
        r#"<tableColumns count="2"><tableColumn id="1" name="Item" totalsRowLabel="Total"/><tableColumn id="3" name="Total""#,
        "<calculatedColumnFormula>#REF!*$F$1</calculatedColumnFormula>",
        "<totalsRowFormula>SUBTOTAL(109,[Total])</totalsRowFormula>",
    ] {
        assert!(xml.contains(held), "{held} in {xml}");
    }
    assert!(!xml.contains("Price"), "{xml}");
    assert!(!xml.contains("sortState"), "{xml}");
}

#[test]
fn fallback_row_delete_removing_header_drops_and_reports() {
    assert_fallback_drops_table(|book, sheet| {
        book.delete_rows(sheet, RowIdx::new(1).unwrap(), 1).unwrap();
    });
}

#[test]
fn fallback_row_delete_removing_totals_drops_and_reports() {
    assert_fallback_drops_table(|book, sheet| {
        book.delete_rows(sheet, RowIdx::new(5).unwrap(), 1).unwrap();
    });
}

#[test]
fn fallback_row_delete_removing_every_data_row_drops_and_reports() {
    assert_fallback_drops_table(|book, sheet| {
        book.delete_rows(sheet, RowIdx::new(2).unwrap(), 3).unwrap();
    });
}

#[test]
fn fallback_overlap_with_merged_range_drops_and_reports() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("merged.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    book.set_inputs(
        sheet,
        pos("B2"),
        &[
            vec!["Item".to_string(), "Price".to_string(), "Total".to_string()],
            vec!["A".to_string(), "10".to_string(), "20".to_string()],
            vec!["B".to_string(), "20".to_string(), "40".to_string()],
            vec!["C".to_string(), "30".to_string(), "60".to_string()],
            vec!["Total".to_string(), "60".to_string(), "120".to_string()],
        ],
    )
    .unwrap();
    let table_xml = sample_table_xml(1, "Sales", "B2:D6", "B2:D5", "B3:D5", "C3:C5");
    write_book_with_tables(
        &path,
        &book,
        &[ExtraSheetParts {
            sheet_index: 0,
            merge_cells: vec!["C4:D4".to_string()],
            table_parts: vec![(
                "rId1".to_string(),
                "xl/tables/table1.xml".to_string(),
                table_xml,
            )],
            drawing_rel: None,
        }],
    );
    let mut book = open_xlsx(&path).unwrap().workbook;
    // The file merges cells of its table, and the insert moves both.
    book.insert_rows(sheet, RowIdx::new(0).unwrap(), 3).unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().contains(&Unsupported::Tables));
    save_xlsx(snap).unwrap();
    let sheet_xml = read_zip_text(&path, "xl/worksheets/sheet1.xml").unwrap();
    assert!(!sheet_xml.contains("<tableParts"), "{sheet_xml}");
}

#[test]
fn fallback_overlap_with_another_table_drops_and_reports() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("overlap.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    book.set_inputs(
        sheet,
        pos("B2"),
        &[
            vec!["Item".to_string(), "Price".to_string(), "Total".to_string()],
            vec!["A".to_string(), "10".to_string(), "20".to_string()],
            vec!["B".to_string(), "20".to_string(), "40".to_string()],
            vec!["C".to_string(), "30".to_string(), "60".to_string()],
            vec!["Total".to_string(), "60".to_string(), "120".to_string()],
        ],
    )
    .unwrap();
    let t1 = sample_table_xml(1, "T1", "B2:D6", "B2:D5", "B3:D5", "C3:C5");
    let t2 = sample_table_xml(2, "T2", "B2:D6", "B2:D5", "B3:D5", "C3:C5");
    write_book_with_tables(
        &path,
        &book,
        &[ExtraSheetParts {
            sheet_index: 0,
            merge_cells: Vec::new(),
            table_parts: vec![
                ("rId1".to_string(), "xl/tables/table1.xml".to_string(), t1),
                ("rId2".to_string(), "xl/tables/table2.xml".to_string(), t2),
            ],
            drawing_rel: None,
        }],
    );
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_rows(sheet, RowIdx::new(0).unwrap(), 1).unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().contains(&Unsupported::Tables));
    save_xlsx(snap).unwrap();
    let sheet_xml = read_zip_text(&path, "xl/worksheets/sheet1.xml").unwrap();
    assert!(!sheet_xml.contains("<tableParts"), "{sheet_xml}");
}

#[test]
fn fallback_header_mismatch_checks_shifted_position_and_not_stale_position() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("headers.xlsx");
    build_sample_book(&path, false);

    // Editing a header before a move triggers fallback during the move.
    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    lose_header(&mut book, sheet, pos("B2"));
    book.insert_rows(sheet, RowIdx::new(0).unwrap(), 1).unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().contains(&Unsupported::Tables));

    // Editing the old pre-move header cell after a shift keeps the table; editing the new
    // shifted header cell drops it on save.
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.insert_rows(sheet, RowIdx::new(0).unwrap(), 2).unwrap();
    book.set_input(sheet, pos("B2"), "NotAHeaderAnymore")
        .unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().is_empty(), "{:?}", snap.dropped());
    save_xlsx(snap).unwrap();

    lose_header(&mut book, sheet, pos("B4"));
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().contains(&Unsupported::Tables));
    save_xlsx(snap).unwrap();
    let sheet_xml = read_zip_text(&path, "xl/worksheets/sheet1.xml").unwrap();
    assert!(!sheet_xml.contains("<tableParts"), "{sheet_xml}");
}

#[test]
fn dropping_one_of_two_tables_on_a_sheet_keeps_the_other_shifted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two_tables.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    let sheet = SheetId(0);
    let rows = vec![
        vec!["Item".to_string(), "Price".to_string(), "Total".to_string()],
        vec!["A".to_string(), "10".to_string(), "20".to_string()],
        vec!["B".to_string(), "20".to_string(), "40".to_string()],
        vec!["C".to_string(), "30".to_string(), "60".to_string()],
        vec!["Total".to_string(), "60".to_string(), "120".to_string()],
    ];
    book.set_inputs(sheet, pos("B2"), &rows).unwrap();
    book.set_inputs(sheet, pos("F2"), &rows).unwrap();
    let t1 = sample_table_xml(1, "Left", "B2:D6", "B2:D5", "B3:D5", "C3:C5");
    let t2 = sample_table_xml(2, "Right", "F2:H6", "F2:H5", "F3:H5", "G3:G5");
    write_book_with_tables(
        &path,
        &book,
        &[ExtraSheetParts {
            sheet_index: 0,
            merge_cells: Vec::new(),
            table_parts: vec![
                ("rId1".to_string(), "xl/tables/table1.xml".to_string(), t1),
                ("rId2".to_string(), "xl/tables/table2.xml".to_string(), t2),
            ],
            drawing_rel: None,
        }],
    );

    let mut book = open_xlsx(&path).unwrap().workbook;
    // Deleting columns B to D drops Left and shifts Right to C2:E6.
    book.delete_columns(sheet, ColIdx::new(1).unwrap(), 3)
        .unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().contains(&Unsupported::Tables));
    save_xlsx(snap).unwrap();

    let rels = read_zip_text(&path, "xl/worksheets/_rels/sheet1.xml.rels").unwrap();
    assert!(!rels.contains(r#"Id="rId1""#), "{rels}");
    assert!(rels.contains(r#"Id="rId2""#), "{rels}");
    let sheet_xml = read_zip_text(&path, "xl/worksheets/sheet1.xml").unwrap();
    assert!(
        sheet_xml.contains(r#"<tableParts count="1"><tablePart r:id="rId2"/></tableParts>"#),
        "{sheet_xml}"
    );
    let t2_xml = read_zip_text(&path, "xl/tables/table2.xml").unwrap();
    assert!(t2_xml.contains(r#"ref="C2:E6""#), "{t2_xml}");
}

#[test]
fn overlong_table_formula_drops_and_reports_table_on_move() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("overlong.xlsx");
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    let s1 = SheetId(0);
    let s2 = SheetId(1);
    book.set_inputs(
        s1,
        pos("B2"),
        &[
            vec!["Item".to_string(), "Price".to_string(), "Total".to_string()],
            vec!["A".to_string(), "10".to_string(), "20".to_string()],
            vec!["B".to_string(), "20".to_string(), "40".to_string()],
        ],
    )
    .unwrap();
    let huge = "1.".repeat(MAX_FORMULA_CHARS / 2 + 1);
    let table_xml = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<table xmlns="{MAIN}" id="1" name="Big" displayName="Big" ref="B2:D4" headerRowCount="1">"#,
            r#"<tableColumns count="3">"#,
            r#"<tableColumn id="1" name="Item"/>"#,
            r#"<tableColumn id="2" name="Price"/>"#,
            r#"<tableColumn id="3" name="Total"><calculatedColumnFormula>{huge}</calculatedColumnFormula></tableColumn>"#,
            r#"</tableColumns></table>"#
        ),
        MAIN = MAIN,
        huge = huge,
    );
    write_book_with_tables(
        &path,
        &book,
        &[ExtraSheetParts {
            sheet_index: 0,
            merge_cells: Vec::new(),
            table_parts: vec![(
                "rId1".to_string(),
                "xl/tables/table1.xml".to_string(),
                table_xml,
            )],
            drawing_rel: None,
        }],
    );

    let mut same = open_xlsx(&path).unwrap().workbook;
    same.insert_rows(s1, RowIdx::new(0).unwrap(), 1).unwrap();
    let snap = same.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().contains(&Unsupported::Tables));

    let mut other = open_xlsx(&path).unwrap().workbook;
    other.insert_rows(s2, RowIdx::new(0).unwrap(), 1).unwrap();
    let snap = other.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().contains(&Unsupported::Tables));
    save_xlsx(snap).unwrap();
    let sheet_xml = read_zip_text(&path, "xl/worksheets/sheet1.xml").unwrap();
    assert!(!sheet_xml.contains("<tableParts"), "{sheet_xml}");
}

#[test]
fn calculated_column_formula_stays_anchored_at_first_data_row_and_drops_when_ambiguous() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("anchor.xlsx");
    let build = |p: &Path, formula: &str| {
        let mut book = Workbook::new_empty().unwrap();
        let sheet = SheetId(0);
        book.set_input(sheet, pos("G1"), "2").unwrap();
        book.set_inputs(
            sheet,
            pos("B2"),
            &[
                vec!["Item".to_string(), "Price".to_string(), "Total".to_string()],
                vec!["A".to_string(), "10".to_string(), "=C3*$G$1".to_string()],
                vec!["B".to_string(), "20".to_string(), "=C4*$G$1".to_string()],
                vec!["C".to_string(), "30".to_string(), "=C5*$G$1".to_string()],
                vec!["Total".to_string(), "60".to_string(), "120".to_string()],
            ],
        )
        .unwrap();
        let table_xml = format!(
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<table xmlns="{MAIN}" id="1" name="Sales" displayName="Sales" ref="B2:D6" headerRowCount="1" totalsRowCount="1">"#,
                r#"<tableColumns count="3">"#,
                r#"<tableColumn id="1" name="Item"/>"#,
                r#"<tableColumn id="2" name="Price"/>"#,
                r#"<tableColumn id="3" name="Total"><calculatedColumnFormula>{formula}</calculatedColumnFormula></tableColumn>"#,
                r#"</tableColumns></table>"#
            ),
            MAIN = MAIN,
            formula = formula,
        );
        write_book_with_tables(
            p,
            &book,
            &[ExtraSheetParts {
                sheet_index: 0,
                merge_cells: Vec::new(),
                table_parts: vec![(
                    "rId1".to_string(),
                    "xl/tables/table1.xml".to_string(),
                    table_xml,
                )],
                drawing_rel: None,
            }],
        );
    };

    build(&path, "C3*$G$1");
    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    // Insert at the first data row (row 3): C3 must stay anchored to C3.
    book.insert_rows(sheet, RowIdx::new(2).unwrap(), 1).unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().is_empty(), "{:?}", snap.dropped());
    save_xlsx(snap).unwrap();
    let xml = read_zip_text(&path, "xl/tables/table1.xml").unwrap();
    assert!(xml.contains(r#"ref="B2:D7""#), "{xml}");
    assert!(
        xml.contains("<calculatedColumnFormula>C3*$G$1</calculatedColumnFormula>"),
        "{xml}"
    );

    // Delete the first data row (row 3): C3 must stay anchored to C3 instead of #REF!.
    book.delete_rows(sheet, RowIdx::new(2).unwrap(), 1).unwrap();
    let snap = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().is_empty(), "{:?}", snap.dropped());
    save_xlsx(snap).unwrap();
    let xml = read_zip_text(&path, "xl/tables/table1.xml").unwrap();
    assert!(xml.contains(r#"ref="B2:D6""#), "{xml}");
    assert!(
        xml.contains("<calculatedColumnFormula>C3*$G$1</calculatedColumnFormula>"),
        "{xml}"
    );

    // Cross-row relative formula cannot be anchored unambiguously on a first-data-row move.
    let amb_path = dir.path().join("ambiguous.xlsx");
    build(&amb_path, "C2+C3");
    let mut book = open_xlsx(&amb_path).unwrap().workbook;
    book.insert_rows(sheet, RowIdx::new(2).unwrap(), 1).unwrap();
    let snap = book.save_snapshot(&amb_path, SaveTarget::Document).unwrap();
    assert!(snap.dropped().contains(&Unsupported::Tables));
    save_xlsx(snap).unwrap();
    let sheet_xml = read_zip_text(&amb_path, "xl/worksheets/sheet1.xml").unwrap();
    assert!(!sheet_xml.contains("<tableParts"), "{sheet_xml}");
}

// A book of two sheets where each listed sheet holds a table of that name over B2:D6, whose
// Price column sums to 60.
fn open_with_tables(path: &Path, tables: &[(u32, &str)]) -> Workbook {
    let mut book = Workbook::new_empty().unwrap();
    book.add_sheet().unwrap();
    let mut extras = Vec::new();
    for (id, (sheet, name)) in (1..).zip(tables) {
        book.set_inputs(
            SheetId(*sheet),
            pos("B2"),
            &[
                vec!["Item".to_string(), "Price".to_string(), "Total".to_string()],
                vec!["A".to_string(), "10".to_string(), "20".to_string()],
                vec!["B".to_string(), "20".to_string(), "40".to_string()],
                vec!["C".to_string(), "30".to_string(), "60".to_string()],
                vec!["Total".to_string(), "60".to_string(), "120".to_string()],
            ],
        )
        .unwrap();
        extras.push(ExtraSheetParts {
            sheet_index: *sheet as usize,
            merge_cells: Vec::new(),
            table_parts: vec![(
                "rId1".to_string(),
                format!("xl/tables/table{id}.xml"),
                sample_table_xml(id, name, "B2:D6", "B2:D5", "B3:D5", "C3:C5"),
            )],
            drawing_rel: None,
        });
    }
    write_book_with_tables(path, &book, &extras);
    open_xlsx(path).unwrap().workbook
}

// Sheet2 holds the table Sales.
fn open_sales_on_second_sheet(path: &Path) -> Workbook {
    open_with_tables(path, &[(1, "Sales")])
}

#[test]
fn deleting_sheet_clears_tables_prevents_id_reuse_inheritance_and_restores_on_undo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("delete_sheet.xlsx");
    let s1 = SheetId(0);
    let s2 = SheetId(1);
    let mut book = open_sales_on_second_sheet(&path);
    let orig_s2_id = book.sheet_key(s2).unwrap();
    book.set_input(s1, pos("A1"), "=SUM(Sales[Price])").unwrap();
    assert_eq!(book.cell(s1, pos("A1")).number, Some(60.0));

    book.delete_sheet(s2).unwrap();
    book.set_input(s1, pos("A2"), "=SUM(Sales[Price])").unwrap();
    assert_eq!(book.cell(s1, pos("A2")).kind, ValueKind::Error);

    // Adding a new sheet reuses the deleted sheet's id and name; it must not inherit Sales.
    let reused = book.add_sheet().unwrap();
    assert_eq!(book.sheet_key(reused), Some(orig_s2_id));
    book.set_input(reused, pos("C3"), "999").unwrap();
    // Renaming the reused sheet resyncs the parser tables, which used to bring Sales back.
    book.rename_sheet(reused, "Other").unwrap();
    book.set_input(s1, pos("A3"), "=SUM(Sales[Price])").unwrap();
    assert_eq!(book.cell(s1, pos("A3")).kind, ValueKind::Error);

    // Undo back to before delete_sheet: Sales must resolve again.
    for _ in 0..6 {
        book.undo().unwrap();
    }
    assert_eq!(book.sheet_key(s2), Some(orig_s2_id));
    book.set_input(s1, pos("A4"), "=SUM(Sales[Price])").unwrap();
    assert_eq!(book.cell(s1, pos("A4")).number, Some(60.0));

    // Deleting, undoing, and redoing delete_sheet must clear Sales again on redo.
    book.delete_sheet(s2).unwrap();
    book.undo().unwrap();
    book.redo().unwrap();
    book.set_input(s1, pos("A5"), "=SUM(Sales[Price])").unwrap();
    assert_eq!(book.cell(s1, pos("A5")).kind, ValueKind::Error);
}

// Deliberate: as in Excel, deleting the sheet of a table turns the formulas naming it into
// #REF!, also in the file; undo gives them back.
#[test]
fn deleting_the_sheet_of_a_table_makes_references_to_it_ref_errors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("delete_sheet.xlsx");
    let (s1, s2) = (SheetId(0), SheetId(1));
    let mut book = open_sales_on_second_sheet(&path);
    book.set_input(s1, pos("A1"), "=SUM(Sales[Price])").unwrap();

    book.delete_sheet(s2).unwrap();
    assert_eq!(book.input(s1, pos("A1")), "=SUM(#REF!)");
    assert_eq!(book.cell(s1, pos("A1")).text, "#REF!");
    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    let sheet_xml = read_zip_text(&saved, "xl/worksheets/sheet1.xml").unwrap();
    assert!(sheet_xml.contains("<f>SUM(#REF!)</f>"), "{sheet_xml}");

    book.undo().unwrap();
    assert_eq!(book.input(s1, pos("A1")), "=SUM(Sales[Price])");
    assert_eq!(book.cell(s1, pos("A1")).number, Some(60.0));
}

// Excel deletes a sheet's tables with it and saves without a warning (#547).
#[test]
fn deleting_the_sheet_of_a_table_is_no_loss_to_warn_about_on_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("delete_sheet.xlsx");
    let mut book = open_sales_on_second_sheet(&path);

    book.delete_sheet(SheetId(1)).unwrap();
    let saved = dir.path().join("saved.xlsx");
    let snapshot = book.save_snapshot(&saved, SaveTarget::Document).unwrap();
    assert!(
        !snapshot.dropped().contains(&Unsupported::Tables),
        "{:?}",
        snapshot.dropped()
    );
}

#[test]
fn deleting_a_table_sheet_keeps_the_table_of_a_sheet_left() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two_tables.xlsx");
    let mut book = open_with_tables(&path, &[(0, "Costs"), (1, "Sales")]);
    book.delete_sheet(SheetId(1)).unwrap();

    // A save as another kind of file writes every part, and no table part among them.
    let other = dir.path().join("two_tables.xlsm");
    let whole = book.save_snapshot(&other, SaveTarget::Copy).unwrap();
    assert!(
        whole.dropped().contains(&Unsupported::Tables),
        "{:?}",
        whole.dropped()
    );

    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();
    let names: Vec<String> = open_xlsx(&path)
        .unwrap()
        .workbook
        .model
        .get_model()
        .workbook
        .tables
        .keys()
        .cloned()
        .collect();
    assert_eq!(names, ["Costs"]);
}

#[test]
fn undoing_the_delete_of_a_table_sheet_saves_the_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("undo_delete.xlsx");
    let mut book = open_sales_on_second_sheet(&path);

    book.delete_sheet(SheetId(1)).unwrap();
    book.undo().unwrap();
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();
    let sheet_xml = read_zip_text(&path, "xl/worksheets/sheet2.xml").unwrap();
    assert!(sheet_xml.contains("<tablePart "), "{sheet_xml}");
    let mut reopened = open_xlsx(&path).unwrap().workbook;
    reopened
        .set_input(SheetId(0), pos("A1"), "=SUM(Sales[Price])")
        .unwrap();
    assert_eq!(reopened.cell(SheetId(0), pos("A1")).number, Some(60.0));
}

// A deleted totals row drops the table. A formula that still named the table keeps reading
// the same cells, written as their range, and undo gives back the structured text.
#[test]
fn formulas_naming_a_table_a_move_drops_keep_reading_its_cells() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("drop.xlsx");
    build_sample_book(&path, false);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    let assert_reads = |book: &Workbook, expected: [(&str, &str, f64); 2]| {
        for (cell, formula, value) in expected {
            assert_eq!(book.input(sheet, pos(cell)), formula, "{cell}");
            assert_eq!(book.cell(sheet, pos(cell)).number, Some(value), "{cell}");
        }
    };
    let named = [
        ("A1", "=COUNTA(Sales[Item])", 3.0),
        ("A2", "=SUM(Sales[Price])", 60.0),
    ];
    let dropped = [
        ("A1", "=COUNTA($B$3:$B$5)", 3.0),
        ("A2", "=SUM($C$3:$C$5)", 60.0),
    ];
    for (cell, formula, _) in named {
        book.set_input(sheet, pos(cell), formula).unwrap();
    }
    assert_reads(&book, named);

    book.delete_rows(sheet, RowIdx::new(5).unwrap(), 1).unwrap();
    assert_reads(&book, dropped);
    book.undo().unwrap();
    assert_reads(&book, named);
    book.redo().unwrap();
    assert_reads(&book, dropped);
}

// A transposed [#This Row] is pasted as the range it reads, which is where the table is now.
#[test]
fn a_transposed_this_row_reference_reads_the_table_where_a_move_left_it() {
    use crate::paste_special::{Blanks, Orientation, PasteContent};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moved.xlsx");
    build_sample_book(&path, false);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    // Sales moves to C2:E6, so the Price of row 3 is D3.
    book.insert_columns(sheet, ColIdx::new(0).unwrap(), 1)
        .unwrap();
    let transposed = |book: &mut Workbook, formula: &str| {
        book.set_input(sheet, pos("G3"), formula).unwrap();
        let copied = book.copy(sheet, Range::single(pos("G3"))).unwrap();
        book.paste_special(
            sheet,
            Range::single(pos("G8")),
            &copied,
            PasteContent::All,
            Orientation::Transposed,
            Blanks::Paste,
        )
        .unwrap();
        book.input(sheet, pos("G8"))
    };
    let named = transposed(&mut book, "=Sales[[#This Row],[Price]]*2");
    let plain = transposed(&mut book, "=$D3*2");
    assert_eq!(named, plain);
}

// A row inserted above the totals row grows the table, and a formula naming its column
// reads the new row, as in Excel. Neither the edit nor its undo evaluates the whole workbook:
// the table that moved only sends the formulas naming it back to evaluation.
#[test]
fn a_row_edit_that_grows_a_table_evaluates_only_what_it_reaches() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grow.xlsx");
    build_sample_book(&path, false);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    book.set_input(sheet, pos("A1"), "=SUM(Sales[Price])")
        .unwrap();
    let full_evaluations = |book: &Workbook| book.model.get_model().full_evaluations();

    let before = full_evaluations(&book);
    book.insert_rows(sheet, RowIdx::new(5).unwrap(), 1).unwrap();
    assert_eq!(full_evaluations(&book), before);
    assert_eq!(book.input(sheet, pos("A1")), "=SUM(Sales[Price])");
    book.set_input(sheet, pos("C6"), "5").unwrap();
    assert_eq!(book.cell(sheet, pos("A1")).number, Some(65.0));

    book.undo().unwrap();
    let before = full_evaluations(&book);
    book.undo().unwrap();
    assert_eq!(full_evaluations(&book), before);
    assert_eq!(book.cell(sheet, pos("A1")).number, Some(60.0));
}

// Deliberate: as in Excel, a formula naming a table of a deleted sheet reads #REF!, and a
// row edit after the delete writes it so; undoing both gives back the table's name.
#[test]
fn undoing_a_row_edit_and_a_sheet_delete_gives_back_a_formula_naming_the_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("delete_then_insert.xlsx");
    let (s1, s2) = (SheetId(0), SheetId(1));
    let mut book = open_sales_on_second_sheet(&path);
    book.set_input(s1, pos("A5"), "1").unwrap();
    book.set_input(s1, pos("B1"), "=SUM(Sales[Price])+A5")
        .unwrap();

    book.delete_sheet(s2).unwrap();
    assert_eq!(book.input(s1, pos("B1")), "=SUM(#REF!)+A5");
    book.insert_rows(s1, RowIdx::new(3).unwrap(), 1).unwrap();
    assert_eq!(book.input(s1, pos("B1")), "=SUM(#REF!)+A6");

    book.undo().unwrap();
    assert_eq!(book.input(s1, pos("B1")), "=SUM(#REF!)+A5");
    book.undo().unwrap();
    assert_eq!(book.input(s1, pos("B1")), "=SUM(Sales[Price])+A5");
    assert_eq!(book.cell(s1, pos("B1")).number, Some(61.0));
}

// Excel keeps a structured reference as written when a row edit grows the table, also from a
// row inserted at its first data row, which a range written out instead would leave out.
#[test]
fn a_row_inserted_at_the_first_data_row_keeps_the_references_to_the_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("first_row.xlsx");
    build_sample_book(&path, false);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    let named = [
        ("F1", "=SUM(Sales[Price])"),
        ("H1", "=COUNTA(Sales[#All])"),
        ("I1", "=COUNTA(Sales[#Data])"),
        ("J1", "=SUM(Sales[#Totals])"),
    ];
    for (cell, formula) in named {
        book.set_input(sheet, pos(cell), formula).unwrap();
    }
    let assert_reads = |book: &Workbook, values: [f64; 4]| {
        for ((cell, formula), value) in named.into_iter().zip(values) {
            assert_eq!(book.input(sheet, pos(cell)), formula, "{cell}");
            assert_eq!(book.cell(sheet, pos(cell)).number, Some(value), "{cell}");
        }
    };
    let before = [60.0, 15.0, 9.0, 180.0];
    // The totals row holds `=SUM(C3:C5)`, a plain range that does not grow.
    let filled = [65.0, 16.0, 10.0, 180.0];
    assert_reads(&book, before);
    let full_evaluations = |book: &Workbook| book.model.get_model().full_evaluations();

    let evaluated = full_evaluations(&book);
    book.insert_rows(sheet, RowIdx::new(2).unwrap(), 1).unwrap();
    assert_eq!(full_evaluations(&book), evaluated);
    assert_reads(&book, before);
    book.set_input(sheet, pos("C3"), "5").unwrap();
    assert_reads(&book, filled);
    let saved = dir.path().join("saved.xlsx");
    save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap()).unwrap();
    let sheet_xml = read_zip_text(&saved, "xl/worksheets/sheet1.xml").unwrap();
    assert!(
        sheet_xml.contains("<f>SUM(Sales[Price])</f>"),
        "{sheet_xml}"
    );
    let table_xml = read_zip_text(&saved, "xl/tables/table1.xml").unwrap();
    assert!(table_xml.contains(r#"ref="B2:D7""#), "{table_xml}");

    book.undo().unwrap();
    book.undo().unwrap();
    assert_reads(&book, before);
    book.redo().unwrap();
    book.redo().unwrap();
    assert_reads(&book, filled);
}

#[test]
fn row_and_column_edits_that_move_a_table_keep_the_references_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("moves.xlsx");
    build_sample_book(&path, false);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    book.set_input(sheet, pos("F1"), "=SUM(Sales[Price])+G1")
        .unwrap();
    let assert_reads = |book: &Workbook, cell: &str, formula: &str, value: f64| {
        assert_eq!(book.input(sheet, pos(cell)), formula, "{cell}");
        assert_eq!(book.cell(sheet, pos(cell)).number, Some(value), "{cell}");
    };
    assert_reads(&book, "F1", "=SUM(Sales[Price])+G1", 62.0);

    // Row 4, the middle data row with Price 20, goes.
    book.delete_rows(sheet, RowIdx::new(3).unwrap(), 1).unwrap();
    assert_reads(&book, "F1", "=SUM(Sales[Price])+G1", 42.0);
    book.insert_columns(sheet, ColIdx::new(0).unwrap(), 1)
        .unwrap();
    assert_reads(&book, "G1", "=SUM(Sales[Price])+H1", 42.0);
    book.delete_columns(sheet, ColIdx::new(0).unwrap(), 1)
        .unwrap();
    assert_reads(&book, "F1", "=SUM(Sales[Price])+G1", 42.0);

    book.undo().unwrap();
    assert_reads(&book, "G1", "=SUM(Sales[Price])+H1", 42.0);
    book.undo().unwrap();
    book.undo().unwrap();
    assert_reads(&book, "F1", "=SUM(Sales[Price])+G1", 62.0);
    book.redo().unwrap();
    book.redo().unwrap();
    assert_reads(&book, "G1", "=SUM(Sales[Price])+H1", 42.0);
}

// A table the edit moves but a check after it drops, here for a header that no longer
// matches, leaves its formulas the range it covered where the edit took it.
#[test]
fn a_table_dropped_after_a_row_edit_leaves_the_range_it_grew_to() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dropped_after.xlsx");
    build_sample_book(&path, false);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let sheet = SheetId(0);
    lose_header(&mut book, sheet, pos("B2"));
    book.set_input(sheet, pos("F1"), "=SUM(Sales[Price])")
        .unwrap();

    book.insert_rows(sheet, RowIdx::new(2).unwrap(), 1).unwrap();
    assert_eq!(book.input(sheet, pos("F1")), "=SUM($C$3:$C$6)");
    assert_eq!(book.cell(sheet, pos("F1")).number, Some(60.0));
    book.undo().unwrap();
    assert_eq!(book.input(sheet, pos("F1")), "=SUM(Sales[Price])");
    assert_eq!(book.cell(sheet, pos("F1")).number, Some(60.0));
    book.redo().unwrap();
    assert_eq!(book.input(sheet, pos("F1")), "=SUM($C$3:$C$6)");
    assert_eq!(book.cell(sheet, pos("F1")).number, Some(60.0));
}

fn parser_reference(book: &Workbook, table: &str) -> Option<String> {
    book.model
        .get_model()
        .parser_tables()
        .values()
        .find(|known| known.name == table)
        .map(|known| known.reference.clone())
}

// An insert refused after it was handed the tables it would move leaves no move behind for
// the next edit, which moves no table.
#[test]
fn a_refused_row_insert_leaves_the_tables_and_formulas_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("refused.xlsx");
    build_sample_book(&path, false);
    let mut book = open_xlsx(&path).unwrap().workbook;
    let (s1, s2) = (SheetId(0), SheetId(1));
    let other = book.add_sheet().unwrap();
    assert_eq!(other, s2);
    book.set_input(s1, pos("F1"), "=SUM(Sales[Price])").unwrap();
    book.set_input(s2, pos("A3"), "=SUM(Sales[Price])+A1")
        .unwrap();
    // A CSE array over H3:H5 that an insert at row 4 would split.
    book.model
        .set_user_array_formula(0, 3, 8, 1, 3, "=ROW()")
        .unwrap();

    assert!(book.insert_rows(s1, RowIdx::new(3).unwrap(), 1).is_err());
    book.insert_rows(s2, RowIdx::new(1).unwrap(), 1).unwrap();
    assert_eq!(book.input(s1, pos("F1")), "=SUM(Sales[Price])");
    assert_eq!(book.cell(s1, pos("F1")).number, Some(60.0));
    assert_eq!(book.input(s2, pos("A4")), "=SUM(Sales[Price])+A1");
    assert_eq!(book.cell(s2, pos("A4")).number, Some(60.0));
    assert_eq!(parser_reference(&book, "Sales").as_deref(), Some("B2:D6"));
}

// A formula on another sheet names the table the same way through the edit that moves it.
#[test]
fn a_formula_on_another_sheet_keeps_naming_a_table_a_row_edit_moves() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("other_sheet.xlsx");
    let (s1, s2) = (SheetId(0), SheetId(1));
    let mut book = open_sales_on_second_sheet(&path);
    book.set_input(s1, pos("A1"), "=SUM(Sales[Price])").unwrap();
    let assert_reads = |book: &Workbook, value: f64, reference: &str| {
        assert_eq!(book.input(s1, pos("A1")), "=SUM(Sales[Price])");
        assert_eq!(book.cell(s1, pos("A1")).number, Some(value));
        assert_eq!(parser_reference(book, "Sales").as_deref(), Some(reference));
    };
    assert_reads(&book, 60.0, "B2:D6");

    // Row 3 is the first data row of Sales.
    book.insert_rows(s2, RowIdx::new(2).unwrap(), 1).unwrap();
    book.set_input(s2, pos("C3"), "5").unwrap();
    assert_reads(&book, 65.0, "B2:D7");
    book.undo().unwrap();
    book.undo().unwrap();
    assert_reads(&book, 60.0, "B2:D6");
    book.redo().unwrap();
    book.redo().unwrap();
    assert_reads(&book, 65.0, "B2:D7");
}

pub(crate) struct Random(pub(crate) u64);

impl Random {
    pub(crate) fn up_to(&mut self, last: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        u32::try_from(self.0 % u64::from(last)).unwrap() + 1
    }

    fn pick<'a>(&mut self, texts: &[&'a str]) -> &'a str {
        texts[self.up_to(u32::try_from(texts.len()).unwrap()) as usize - 1]
    }

    fn step(&mut self, book: &mut Workbook) -> Result<(), crate::EngineError> {
        let sheet = SheetId(0);
        let row = RowIdx::new(self.up_to(9) - 1).unwrap();
        let column = ColIdx::new(u16::try_from(self.up_to(7) - 1).unwrap()).unwrap();
        match self.up_to(13) {
            1..=3 => book.insert_rows(sheet, row, self.up_to(2)),
            4 | 5 => book.delete_rows(sheet, row, 1),
            6 => book.insert_columns(sheet, column, 1),
            7 if self.up_to(3) == 1 => book.delete_columns(sheet, column, 1),
            7 | 8 => {
                let price = self.up_to(90).to_string();
                book.set_input(sheet, CellPos::new(row, ColIdx::new(2).unwrap()), &price)
            }
            9 => {
                let formula = self.pick(&STRUCTURED);
                let on = SheetId(self.up_to(2) - 1);
                book.set_input(on, CellPos::new(row, ColIdx::new(8).unwrap()), formula)
            }
            10 | 11 => book.undo(),
            12 if self.up_to(3) == 1 => {
                let last = ColIdx::new(column.get() + 2).unwrap();
                book.delete_column_runs(sheet, &[(column, 1), (last, 1)])
            }
            _ => book.redo(),
        }
    }
}

const STRUCTURED: [&str; 10] = [
    "=SUM(Sales[Price])",
    "=Sales[[#This Row],[Price]]*2",
    "=SUM(Sales[[#Totals],[Price]])",
    "=COUNTA(Sales[#All])",
    "=INDEX(Sales[Total],2)",
    "=SUM(Sales[[Price]:[Total]])",
    "=MATCH(20,Sales[Price],0)",
    "=ROWS(Sales[#Data])",
    "=ROWS(Sales[])",
    "=SUM(Sales[[Item]:[Total]])",
];

#[test]
fn a_history_with_structured_references_leaves_what_a_full_evaluation_gives() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.xlsx");
    build_sample_book(&path, false);
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let (mut incremental, mut named) = (0, 0);
    for round in 0..150 {
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.add_sheet().unwrap();
        for (row, formula) in (0..).zip(STRUCTURED) {
            for sheet in [SheetId(0), SheetId(1)] {
                let at = CellPos::new(RowIdx::new(row).unwrap(), ColIdx::new(5).unwrap());
                book.set_input(sheet, at, formula).unwrap();
            }
        }
        for step in 0..12 {
            let before = book.model.get_model().full_evaluations();
            if random.step(&mut book).is_err() {
                continue;
            }
            let model = book.model.get_model();
            let was_incremental = model.full_evaluations() == before;
            // As a workbook wakes: a file opened with the columns it had would keep the values of
            // the formulas that name a column typed since.
            let dump = book.model.to_bytes_with_history().unwrap();
            let mut full = UserModel::from_bytes_with_history(&dump, "en").unwrap();
            full.set_parser_tables(model.parser_tables().clone());
            full.evaluate();
            let full = full.get_model();
            let sheets = model.workbook.worksheets.iter();
            for (sheet, (kept, full)) in (0..).zip(sheets.zip(&full.workbook.worksheets)) {
                for (row, column, cell) in full.sheet_data.iter() {
                    let formula = model.get_cell_formula(sheet, row, column).unwrap();
                    assert_eq!(
                        kept.sheet_data.get(row, column),
                        Some(cell),
                        "round {round}, step {step}, sheet {sheet}, row {row}, column {column}: \
                         {formula:?}"
                    );
                    if was_incremental && formula.is_some_and(|text| text.contains("Sales[")) {
                        named += 1;
                    }
                }
                assert!(
                    kept.sheet_data == full.sheet_data,
                    "round {round}, step {step}"
                );
            }
            incremental += i32::from(was_incremental);
        }
    }
    writeln!(
        std::io::stderr(),
        "{incremental} incremental, {named} structured references compared after them"
    )
    .unwrap();
    assert!(incremental > 500, "{incremental} incremental");
    assert!(named > 2_000, "{named} structured references");
}

// Nothing in the header of a table names its column then, so the save leaves the table out.
pub(crate) fn lose_header(
    book: &mut Workbook,
    sheet: zenkai_types::SheetId,
    header: zenkai_types::CellPos,
) {
    let beside = zenkai_types::CellPos::parse_a1("XFD9000").unwrap();
    book.set_input(sheet, beside, "=1/0").unwrap();
    let copied = book
        .copy(sheet, zenkai_types::Range::new(beside, beside))
        .unwrap();
    book.undo().unwrap();
    book.paste(sheet, header, &copied, false).unwrap();
}

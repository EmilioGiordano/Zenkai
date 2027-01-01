// The fast xlsx reader must build exactly the workbook IronCalc's importer builds, or leave
// the file to it. Every file here is read by both and compared field by field: the corpus,
// hand-written sheets for each importer quirk, and damaged copies of the corpus.
// ZENKAI_READER_CORPUS adds files or folders, separated by ';' (the heavy file, the
// benchmark fixtures).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;
use std::path::PathBuf;

use proptest::prelude::*;
use zenkai_engine::{
    Engine, ReaderComparison, Unsupported, XlsxReader, compare_readers, open_xlsx_with,
};

#[path = "../../../test-support/xlsx_damage.rs"]
mod xlsx_damage;

use xlsx_damage::{apply, corpus, damage, parts_of, zip_of};

fn extra_corpus() -> Vec<PathBuf> {
    let Ok(list) = std::env::var("ZENKAI_READER_CORPUS") else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for entry in list.split(';').filter(|e| !e.is_empty()) {
        let path = PathBuf::from(entry);
        if path.is_dir() {
            let mut found: Vec<PathBuf> = std::fs::read_dir(&path)
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|ext| ext == "xlsx"))
                .collect();
            found.sort();
            files.extend(found);
        } else {
            files.push(path);
        }
    }
    files
}

fn assert_agree(label: &str, bytes: &[u8], may_decline: bool) {
    match compare_readers(bytes) {
        ReaderComparison::Same | ReaderComparison::BothRefused => {}
        ReaderComparison::FastDeclined(reason) => {
            assert!(may_decline, "{label}: the fast reader declined: {reason}");
        }
        other => panic!("{label}: {other:#?}"),
    }
}

#[test]
fn the_corpus_reads_the_same_with_both_readers() {
    let files: Vec<PathBuf> = corpus().into_iter().chain(extra_corpus()).collect();
    assert!(files.len() >= 10);
    for path in files {
        assert_agree(
            &path.display().to_string(),
            &std::fs::read(&path).unwrap(),
            false,
        );
    }
}

fn workbook(sheets: &[&str], shared_strings: Option<&str>) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default();
    let mut parts = vec![
        (
            "[Content_Types].xml".to_string(),
            r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string(),
        ),
        (
            "_rels/.rels".to_string(),
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.to_string(),
        ),
        (
            "xl/styles.xml".to_string(),
            r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="4" fontId="0" fillId="0" borderId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#.to_string(),
        ),
    ];
    let mut book_sheets = String::new();
    let mut rels = String::new();
    for (index, sheet) in sheets.iter().enumerate() {
        let n = index + 1;
        book_sheets.push_str(&format!(
            r#"<sheet name="Sheet{n}" sheetId="{n}" r:id="rId{n}"/>"#
        ));
        rels.push_str(&format!(r#"<Relationship Id="rId{n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{n}.xml"/>"#));
        parts.push((format!("xl/worksheets/sheet{n}.xml"), sheet.to_string()));
    }
    parts.push((
        "xl/workbook.xml".to_string(),
        format!(r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>{book_sheets}</sheets><definedNames><definedName name="Rate">Sheet1!$A$1</definedName><definedName name="Local" localSheetId="0">Sheet1!$B$1:$B$3</definedName></definedNames></workbook>"#),
    ));
    parts.push((
        "xl/_rels/workbook.xml.rels".to_string(),
        format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#),
    ));
    if let Some(strings) = shared_strings {
        parts.push((
            "xl/sharedStrings.xml".to_string(),
            format!(r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">{strings}</sst>"#),
        ));
    }
    for (name, body) in parts {
        zip.start_file(name, options).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn sheet(data: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:x14ac="http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac"><dimension ref="A1:D9"/><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft" activeCell="B3" sqref="B3"/></sheetView></sheetViews><cols><col min="1" max="2" width="12.5" customWidth="1"/></cols><sheetData>{data}</sheetData><mergeCells count="1"><mergeCell ref="C8:D9"/></mergeCells></worksheet>"#
    )
}

const QUIRKS: [(&str, &str); 28] = [
    (
        "formulas without cached values",
        r#"<row r="1"><c r="A1"><f>1+1</f></c><c r="B1"><f>A1*2</f><v/></c><c r="C1"><f>B1+1</f><v></v></c><c r="D1" t="n"><f>C1</f><v/></c><c r="E1" t="str"><f>""</f><v></v></c></row>"#,
    ),
    (
        "numbers",
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>-0</v></c><c r="C1"><v>1e400</v></c><c r="D1"><v> 7 </v></c></row>"#,
    ),
    (
        "types",
        r#"<row r="1"><c r="A1" t="b"><v>1</v></c><c r="B1" t="e"><v>#DIV/0!</v></c><c r="C1" t="e" vm="2"><v>#VALUE!</v></c><c r="D1" t="d"><v>2020-01-01</v></c><c r="E1" t="zz"><v>1</v></c><c r="F1" s="1"/></row>"#,
    ),
    (
        "inline strings",
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>a_x0001_b</t></is></c><c r="B1" t="inlineStr"><is><r><rPr><b/></rPr><t xml:space="preserve">x </t></r><r><t>y</t></r></is></c><c r="C1" t="inlineStr"><is><t>x y</t></is></c><c r="D1" t="inlineStr"/></row>"#,
    ),
    // The phonetic reading is not part of the text; the fast reader leaves it to IronCalc's,
    // whose whole-sheet check reports it.
    (
        "phonetic runs",
        r#"<row r="1"><c r="A1" t="inlineStr"><is><r><t>x</t></r><rPh sb="0" eb="1"><t>z</t></rPh></is></c></row>"#,
    ),
    (
        "str values",
        r#"<row r="1"><c r="A1" t="str"><v>a_x0041_</v></c><c r="B1" t="str"><v>hello</v></c><c r="C1" t="s"><v>1</v></c><c r="D1" t="s"><v>x</v></c></row>"#,
    ),
    (
        "entities",
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>&lt;&amp;&gt;&quot;&apos;&#65;&#x42;</t></is></c><c r="B1"><f>IF(A1&lt;&gt;"",1,2)</f><v>1</v></c></row>"#,
    ),
    (
        "formulas",
        r#"<row r="1"><c r="A1"><f>B1+$C$1+SUM(D1:D3)</f><v>3</v></c><c r="B1"><f>Rate*2</f></c><c r="C1"><f>Sheet1!A1&amp;"x"</f><v>s</v></c></row><row r="2"><c r="A2"><f>B2+$C$1+SUM(D2:D4)</f><v>3</v></c><c r="B2"><f>LOG10(100)</f></c><c r="C2" t="str"><f>"t"&amp;"u"</f><v>tu</v></c><c r="D2" t="e"><f>1/0</f><v>#DIV/0!</v></c></row>"#,
    ),
    (
        "swapped ranges",
        r#"<row r="1"><c r="A1"><f>SUM($B$9:B1)</f></c></row><row r="5"><c r="A5"><f>SUM($B$9:B5)</f></c></row><row r="12"><c r="A12"><f>SUM($B$9:B12)</f></c></row>"#,
    ),
    (
        "parse errors",
        r#"<row r="1"><c r="A1"><f>SUM(</f></c><c r="B1"><f>1+</f></c><c r="C1"><f></f></c><c r="D1"><f>Nope!A1</f></c></row><row r="2"><c r="A2"><f>SUM(</f></c><c r="B2"><f>1+</f></c></row>"#,
    ),
    (
        "filled formulas that do not parse",
        r#"<row r="1"><c r="A1"><f>B1*(2</f></c><c r="B1"><f>C1+Nope!A1</f></c></row><row r="2"><c r="A2"><f>B2*(2</f></c><c r="B2"><f>C2+Nope!A2</f></c></row><row r="3"><c r="A3"><f>B3*(2</f></c><c r="B3"><f>C3+Nope!A3</f></c></row>"#,
    ),
    (
        "shared formulas",
        r#"<row r="1"><c r="A1"><f t="shared" ref="A1:A3" si="0">B1*2</f><v>0</v></c><c r="B1"><v>1</v></c></row><row r="2"><c r="A2"><f t="shared" si="0"/><v>0</v></c></row><row r="3"><c r="A3"><f t="shared" si="0"/><v>0</v></c><c r="B3"><f>B2*2</f></c></row>"#,
    ),
    (
        "shared formulas that do not parse",
        r#"<row r="1"><c r="A1"><f t="shared" ref="A1:B3" si="0">C1*(2</f></c><c r="B1"><f t="shared" si="0"/></c><c r="D1"><f>C2*(2</f></c></row><row r="2"><c r="A2"><f t="shared" si="0"/></c><c r="B2"><f>C1*(2</f></c><c r="D2"><f>1+1</f></c></row><row r="3"><c r="A3"><f t="shared" ref="A3:B3" si="1">E1*2</f></c><c r="B3"><f t="shared" si="1"/></c></row>"#,
    ),
    (
        "shared children without an anchor",
        r#"<row r="1"><c r="A1"><f t="shared" si="0"/></c><c r="B1"><f></f></c><c r="C1"><f t="shared" si="1"/></c><c r="D1"><f></f></c><c r="E1"><f>1+1</f></c></row>"#,
    ),
    (
        "shared child before anchor",
        r#"<row r="1"><c r="A1"><f t="shared" si="3"/></c><c r="B1"><f t="shared" ref="B1:B2" si="3">A1</f></c></row>"#,
    ),
    (
        "array formulas",
        r#"<row r="1"><c r="A1" cm="1"><f t="array" ref="A1:B2">SEQUENCE(2,2)</f><v>1</v></c><c r="B1" t="str"><v>2</v></c></row><row r="2"><c r="A2" t="b"><v>0</v></c><c r="B2" t="e"><v>#N/A</v></c></row><row r="4"><c r="A4"><f t="array" ref="A4">SUM(B1:B2*2)</f><v>1</v></c></row>"#,
    ),
    (
        "volatile hints",
        r#"<row r="1"><c r="A1"><f ca="1"/><v>3</v></c><c r="B1"><f t="shared" ca="1" ref="B1:B2" si="0">RAND()</f><v>1</v></c></row><row r="2"><c r="B2"><f t="shared" ca="1" si="0"/><v>1</v></c></row>"#,
    ),
    (
        "rows",
        r#"<row r="1" ht="30" customHeight="1"><c r="A1"><v>1</v></c></row><row r="2" s="1" customFormat="true"/><row r="3" hidden="1" x14ac:dyDescent="0.25"/><row r="4" ht="abc"/><row r="6" spans="1:3"><c r="B6"><v>2</v></c></row><row><c r="A7"><v>7</v></c></row>"#,
    ),
    (
        "styles",
        r#"<row r="1"><c r="A1" s="1"><v>1</v></c><c r="B1" s="x"><v>2</v></c><c r="C1" s="-3"><v>3</v></c></row>"#,
    ),
    (
        "several values",
        r#"<row r="1"><c r="A1"><v>1</v><v>2</v></c><c r="B1"><f>1</f><f>2</f></c><c r="C1"><v/></c><c r="D1"><v></v></c><c r="E1"><extLst><ext uri="x"/></extLst><v>5</v></c></row>"#,
    ),
    (
        "data table",
        r#"<row r="1"><c r="A1"><f t="dataTable" ref="A1:B2"/></c></row>"#,
    ),
    (
        "data table with its values",
        r#"<row r="1"><c r="A1"><v>5</v></c><c r="B1"><v>6</v></c></row><row r="3"><c r="B3" s="1"><f t="dataTable" ref="B3:C4" dt2D="1" dtr="1" r1="A1" r2="B1" ca="1"/><v>14</v></c><c r="C3" t="str"><v>x</v></c></row><row r="4"><c r="B4" t="b"><v>1</v></c><c r="C4" t="e" s="1"><v>#N/A</v></c></row><row r="6"><c r="B6"><f t="dataTable" ref="B6:C6" dtr="1" r1="A1"/><v>2</v></c><c r="C6"><v>3</v></c></row>"#,
    ),
    (
        "whitespace between rows",
        "<row r=\"1\"><c r=\"A1\"><v>1</v></c></row>\n<row r=\"2\"/>",
    ),
    (
        "rows out of order",
        r#"<row r="2"><c r="A2"><v>1</v></c></row><row r="1"><c r="A1"><v>2</v></c></row>"#,
    ),
    (
        "duplicate cells",
        r#"<row r="1"><c r="A1"><v>1</v></c><c r="A1" t="inlineStr"><is><t>x</t></is></c></row>"#,
    ),
    (
        "bad references",
        r#"<row r="1"><c r="a1"><v>1</v></c></row>"#,
    ),
    (
        "cdata",
        r#"<row r="1"><c r="A1"><f><![CDATA[1+2]]></f></c></row>"#,
    ),
    ("empty", ""),
];

#[test]
fn every_importer_quirk_reads_the_same() {
    let strings = Some(
        "<si><t>x</t></si><si><t>hello</t></si><si><r><t>a</t></r><r><t>_x0042_</t></r></si><si><t>x</t></si>",
    );
    for (label, data) in QUIRKS {
        let other = sheet(
            r#"<row r="1"><c r="A1" t="inlineStr"><is><t>hello</t></is></c><c r="B1"><f>Sheet1!A1+1</f></c></row>"#,
        );
        let bytes = workbook(&[&sheet(data), &other], strings);
        assert_agree(label, &bytes, true);
        assert_agree(label, &workbook(&[&sheet(data)], None), true);
    }
}

#[test]
fn a_style_past_cell_xfs_reads_the_same_with_both_readers() {
    let data =
        r#"<row r="1" s="40"><c r="A1" s="99"><v>1</v></c><c r="B1" s="1"><v>2</v></c></row>"#;
    let bytes = workbook(&[&sheet(data)], None);
    assert_agree("style past cellXfs", &bytes, true);
    assert!(matches!(
        compare_readers(&bytes),
        ReaderComparison::FastDeclined(_)
    ));
}

#[test]
fn the_fast_reader_handles_the_ordinary_quirks_itself() {
    let declined = [
        "shared child before anchor",
        "data table",
        "rows out of order",
        "duplicate cells",
        "bad references",
        "cdata",
        "phonetic runs",
    ];
    for (label, data) in QUIRKS {
        let bytes = workbook(&[&sheet(data)], None);
        let declined_here = matches!(compare_readers(&bytes), ReaderComparison::FastDeclined(_));
        assert_eq!(declined_here, declined.contains(&label), "{label}");
    }
}

#[test]
fn a_declined_file_falls_back_and_opens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("child-first.xlsx");
    let data = QUIRKS
        .iter()
        .find(|(label, _)| *label == "shared child before anchor")
        .unwrap()
        .1;
    std::fs::write(&path, workbook(&[&sheet(data)], None)).unwrap();
    let fast = open_xlsx_with(&path, XlsxReader::Fast).unwrap();
    assert!(fast.fallback.is_some());
    let plain = open_xlsx_with(&path, XlsxReader::IronCalc).unwrap();
    assert!(plain.fallback.is_none());
    let b1 = zenkai_types::CellPos::parse_a1("B1").unwrap();
    let first = zenkai_types::SheetId(0);
    assert_eq!(
        fast.workbook.input(first, b1),
        plain.workbook.input(first, b1)
    );
}

// None of these sheets has a formula or another element that has the part parsed whole.
#[test]
fn what_a_save_drops_from_a_sheet_is_told_by_both_readers() {
    let plain = sheet(r#"<row r="1"><c r="A1"><v>1</v></c></row>"#);
    let with = |from: &str, to: &str| {
        assert!(plain.contains(from), "{from}");
        plain.replace(from, to)
    };
    let declared = r#"<worksheet xmlns:q="urn:other" "#;
    for (sheet, expected) in [
        (plain.clone(), vec![]),
        (
            with("<worksheet ", &format!("{declared}q:note=\"1\" ")),
            vec![Unsupported::UnknownExtensions],
        ),
        (
            with("<worksheet ", declared).replace("<mergeCells ", "<mergeCells q:note=\"1\" "),
            vec![Unsupported::UnknownExtensions],
        ),
        (
            with(
                "</worksheet>",
                r#"<extLst><ext uri="{0}"><q:own xmlns:q="urn:other"/></ext></extLst></worksheet>"#,
            ),
            vec![Unsupported::UnknownExtensions],
        ),
        (
            with(
                "<sheetData>",
                r#"<sheetData xmlns:q="urn:other" q:note="1">"#,
            ),
            vec![Unsupported::UnknownExtensions],
        ),
        (
            with("<mergeCells ", "<dataConsolidate/><mergeCells "),
            vec![Unsupported::OtherSheetContent],
        ),
    ] {
        let bytes = workbook(&[&sheet], None);
        assert_agree(&sheet, &bytes, false);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        std::fs::write(&path, bytes).unwrap();
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let opened = open_xlsx_with(&path, reader).unwrap();
            assert_eq!(opened.unsupported, expected, "{reader:?}: {sheet}");
        }
    }
}

#[test]
fn the_fast_reader_refuses_what_the_preflight_refuses() {
    let deep = format!(
        r#"<row r="1"><c r="A1"><f>{}1</f></c></row>"#,
        "(".repeat(300)
    );
    let long = format!(
        r#"<row r="1"><c r="A1"><f>{}1</f></c></row>"#,
        "1+".repeat(5_000)
    );
    let huge = r#"<row r="1"><c r="A1"><f t="array" ref="A1:XFD1048576">1</f></c></row>"#;
    let nested = format!(
        r#"<row r="1"><c r="A1"><extLst><f>{}1</f></extLst></c></row>"#,
        "(".repeat(300)
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hostile.xlsx");
    for data in [deep.as_str(), long.as_str(), huge, nested.as_str()] {
        let bytes = workbook(&[&sheet(data)], None);
        assert_agree(&format!("{data:.60}"), &bytes, true);
        std::fs::write(&path, &bytes).unwrap();
        let refused = open_xlsx_with(&path, XlsxReader::Fast).err().unwrap();
        assert!(
            matches!(refused, zenkai_engine::EngineError::Unsafe(_)),
            "{data:.60}: {refused}"
        );
    }
}

#[test]
fn the_longest_allowed_formula_opens_with_the_fast_reader() {
    let formula = format!("{}1", "1+".repeat((8_192 - 2) / 2));
    let data = format!(r#"<row r="1"><c r="A1"><f>{formula}</f></c></row>"#);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.xlsx");
    std::fs::write(&path, workbook(&[&sheet(&data)], None)).unwrap();
    let opened = open_xlsx_with(&path, XlsxReader::Fast).unwrap();
    assert!(opened.fallback.is_none());
    let a1 = zenkai_types::CellPos::parse_a1("A1").unwrap();
    assert_eq!(
        opened.workbook.cell(zenkai_types::SheetId(0), a1).text,
        "4096"
    );
}

const RELATIONSHIP: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

const COMMENTS: &str = r#"<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><authors><author>a</author></authors><commentList><comment ref="A1" authorId="0"><text><t>kept</t></text></comment></commentList></comments>"#;

fn relationships(items: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{items}</Relationships>"#
    )
}

fn one_number_and(workbook_relationships: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    let path = tempfile::NamedTempFile::new().unwrap();
    let sheet = sheet(r#"<row r="1"><c r="A1"><v>1</v></c></row>"#);
    std::fs::write(path.path(), workbook(&[&sheet], None)).unwrap();
    let mut parts = parts_of(path.path());
    for (name, body) in &mut parts {
        if name == "xl/_rels/workbook.xml.rels" {
            *body = relationships(workbook_relationships).into_bytes();
        }
    }
    parts.extend(
        extra
            .iter()
            .map(|(name, body)| (name.to_string(), body.as_bytes().to_vec())),
    );
    zip_of(&parts)
}

fn assert_left_to_ironcalc(label: &str, bytes: &[u8]) {
    let comparison = compare_readers(bytes);
    assert!(
        matches!(comparison, ReaderComparison::FastDeclined(_)),
        "{label}: {comparison:#?}"
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("skipped-folder.xlsx");
    std::fs::write(&path, bytes).unwrap();
    let opened = open_xlsx_with(&path, XlsxReader::Fast).unwrap();
    assert!(opened.fallback.is_some(), "{label}");
}

#[test]
fn a_theme_in_a_skipped_folder_is_not_lost() {
    let relationships = format!(
        r#"<Relationship Id="rId1" Type="{RELATIONSHIP}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{RELATIONSHIP}/theme" Target="media/theme1.xml"/>"#
    );
    let theme = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Own"><a:themeElements><a:clrScheme name="Own"><a:accent1><a:srgbClr val="112233"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#;
    for entry in ["xl/media/theme1.xml", "xl/Media/./Theme1.xml"] {
        assert_left_to_ironcalc(entry, &one_number_and(&relationships, &[(entry, theme)]));
    }
}

#[test]
fn the_relationships_of_a_sheet_in_a_skipped_folder_are_not_lost() {
    let workbook_relationships = format!(
        r#"<Relationship Id="rId1" Type="{RELATIONSHIP}/worksheet" Target="media/worksheets/sheet1.xml"/>"#
    );
    let sheet = sheet(r#"<row r="1"><c r="A1"><v>1</v></c></row>"#);
    let sheet_relationships = relationships(&format!(
        r#"<Relationship Id="rId1" Type="{RELATIONSHIP}/comments" Target="/xl/comments1.xml"/>"#
    ));
    let bytes = one_number_and(
        &workbook_relationships,
        &[
            ("xl/media/worksheets/sheet1.xml", &sheet),
            (
                "xl/media/worksheets/_rels/sheet1.xml.rels",
                &sheet_relationships,
            ),
            ("xl/comments1.xml", COMMENTS),
        ],
    );
    assert_left_to_ironcalc("a sheet in xl/media", &bytes);
}

#[test]
fn comments_in_a_skipped_folder_are_not_lost() {
    let workbook_relationships = format!(
        r#"<Relationship Id="rId1" Type="{RELATIONSHIP}/worksheet" Target="worksheets/sheet1.xml"/>"#
    );
    let sheet_relationships = relationships(&format!(
        r#"<Relationship Id="rId1" Type="{RELATIONSHIP}/comments" Target="../media/comments1.xml"/>"#
    ));
    let bytes = one_number_and(
        &workbook_relationships,
        &[
            ("xl/worksheets/_rels/sheet1.xml.rels", &sheet_relationships),
            ("xl/media/comments1.xml", COMMENTS),
        ],
    );
    assert_left_to_ironcalc("comments in xl/media", &bytes);
}

// Past a few megabytes a sheet is read in pieces; strings, shared formulas, formulas that
// repeat one shape and row order must come out as if it were read in one go.
fn large_sheet_data(rows: usize, with_array: bool) -> String {
    let mut data = String::new();
    for row in 1..=rows {
        let r = if row % 1_000 == 7 {
            String::new()
        } else {
            format!(" r=\"{row}\"")
        };
        let shared = if row == 1 {
            r#"<f t="shared" ref="D1:D99999" si="0">A1*2</f>"#.to_string()
        } else {
            r#"<f t="shared" si="0"/>"#.to_string()
        };
        data.push_str(&format!(
            r#"<row{r}><c r="A{row}"><v>{row}</v></c><c r="B{row}" t="inlineStr"><is><t>name {}</t></is></c><c r="C{row}" t="str"><v>v{}</v></c><c r="D{row}">{shared}<v>0</v></c><c r="E{row}"><f>A{row}+D{row}*$A$1+{}</f></c><c r="F{row}"><f>E{row}*(2</f></c></row>"#,
            row % 37,
            row % 11,
            row % 7,
        ));
    }
    if with_array {
        data.push_str(&format!(
            r#"<row r="{}"><c r="A{0}"><f t="array" ref="A{0}:A{1}">SEQUENCE(2)</f></c></row><row r="{1}"><c r="A{1}"><v>2</v></c></row>"#,
            rows + 1,
            rows + 2,
        ));
    }
    data
}

#[test]
fn a_sheet_read_in_pieces_reads_the_same() {
    for with_array in [false, true] {
        let data = large_sheet_data(20_000, with_array);
        assert!(data.len() > 4 * 1024 * 1024 + 100_000, "{}", data.len());
        let bytes = workbook(&[&sheet(&data), &sheet(&large_sheet_data(50, false))], None);
        assert_agree(&format!("pieces, array {with_array}"), &bytes, false);
    }
}

fn damaged_case(file: prop::sample::Index, damages: &[xlsx_damage::Damage]) -> Vec<u8> {
    let files = corpus();
    let mut parts = parts_of(&files[file.index(files.len())]);
    for damage in damages {
        if parts.is_empty() {
            break;
        }
        apply(&mut parts, damage);
    }
    zip_of(&parts)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

    #[test]
    fn damaged_files_read_the_same_or_fall_back(
        file in any::<prop::sample::Index>(),
        damages in prop::collection::vec(damage(), 1..4),
    ) {
        let bytes = damaged_case(file, &damages);
        assert_agree(&format!("{damages:?}"), &bytes, true);
    }
}

#[test]
fn damaged_sheet_data_tags_fall_back() {
    let root = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#;
    let row = r#"<row r="1"><c r="A1"><v>1</v></c></row>"#;
    for sheet_data in [
        format!(r#"<sheetData a="1"b="2">{row}</sheetData>"#),
        r#"<sheetData a="1"b="2"></sheetData>"#.to_string(),
        r#"<sheetData a="1"b="2"/>"#.to_string(),
        format!(r#"<sheetData>{row}</sheetData x="1">"#),
        format!(r#"<sheetData>{row}</x:sheetData>"#),
    ] {
        let bytes = workbook(&[&format!("{root}{sheet_data}</worksheet>")], None);
        assert_agree(&sheet_data, &bytes, true);
        let outcome = compare_readers(&bytes);
        assert!(
            matches!(outcome, ReaderComparison::FastDeclined(_)),
            "{sheet_data}: {outcome:#?}"
        );
    }
}

#[test]
fn a_damaged_space_between_row_attributes_falls_back() {
    let path = corpus()
        .into_iter()
        .find(|path| path.ends_with("sheet-edges.xlsx"))
        .unwrap();
    let last_row = br#"<row r="1048576""#;
    for byte in [64u8, 83] {
        let mut parts = parts_of(&path);
        let sheet = &mut parts
            .iter_mut()
            .find(|(name, _)| name == "xl/worksheets/sheet1.xml")
            .unwrap()
            .1;
        let space = sheet
            .windows(last_row.len() + 1)
            .position(|window| window.starts_with(last_row) && window.ends_with(b" "))
            .unwrap()
            + last_row.len();
        sheet[space] ^= byte | 1;
        let bytes = zip_of(&parts);
        let label = format!("space before spans xor {byte}");
        assert_agree(&label, &bytes, true);
        let outcome = compare_readers(&bytes);
        assert!(
            matches!(outcome, ReaderComparison::FastDeclined(_)),
            "{label}: {outcome:#?}"
        );
    }
}

struct Shape {
    sheets: u32,
    rows: u32,
    columns: u16,
    formula_percent: u64,
    string_percent: u64,
    distinct_formulas: bool,
    styles: usize,
}

fn generated(shape: &Shape) -> Vec<u8> {
    use rust_xlsxwriter::{Format, Formula, Workbook};
    let formats: Vec<Format> = (0..shape.styles)
        .map(|n| Format::new().set_num_format(format!("0.{}", "0".repeat(n % 4 + 1)).as_str()))
        .collect();
    let mut book = Workbook::new();
    let mut state = 11u64;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        state >> 33
    };
    for _ in 0..shape.sheets {
        let sheet = book.add_worksheet();
        for row in 0..shape.rows {
            for column in 0..shape.columns {
                let roll = next() % 100;
                let format = formats.get(next() as usize % formats.len().max(1));
                let line = row + 1;
                if column >= 2 && roll < shape.formula_percent {
                    let text = if shape.distinct_formulas {
                        format!("=A{line}*{}+B{line}", next() % 1_000)
                    } else {
                        format!("=A{line}*2+B{line}")
                    };
                    let written = match format {
                        Some(f) => {
                            sheet.write_formula_with_format(row, column, Formula::new(text), f)
                        }
                        None => sheet.write_formula(row, column, Formula::new(text)),
                    };
                    written.unwrap();
                } else if column >= 2 && roll >= 100 - shape.string_percent {
                    let text = format!("item {}", next() % 50);
                    let written = match format {
                        Some(f) => sheet.write_string_with_format(row, column, text, f),
                        None => sheet.write_string(row, column, text),
                    };
                    written.unwrap();
                } else {
                    let value = (next() % 100_000) as f64 / 100.0;
                    let written = match format {
                        Some(f) => sheet.write_number_with_format(row, column, value, f),
                        None => sheet.write_number(row, column, value),
                    };
                    written.unwrap();
                }
            }
        }
    }
    book.save_to_buffer().unwrap()
}

#[test]
fn generated_shapes_read_the_same_with_both_readers() {
    for (sheets, rows, columns, formula_percent, string_percent, distinct_formulas, styles) in [
        (1, 400, 3, 0, 0, false, 0),
        (1, 300, 12, 30, 0, false, 0),
        (1, 300, 12, 30, 0, true, 0),
        (1, 300, 8, 0, 60, false, 0),
        (1, 300, 8, 20, 30, true, 5),
        (3, 150, 6, 50, 20, false, 3),
        (2, 1, 40, 80, 10, true, 0),
    ] {
        let shape = Shape {
            sheets,
            rows,
            columns,
            formula_percent,
            string_percent,
            distinct_formulas,
            styles,
        };
        assert_agree(
            &format!(
                "sheets {sheets} rows {rows} columns {columns} formulas {formula_percent} strings {string_percent} distinct {distinct_formulas} styles {styles}"
            ),
            &generated(&shape),
            false,
        );
    }
}

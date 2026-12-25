// Spec: every part a reader parses as XML gets the nesting check, whatever its name, and a
// part nothing parses is left alone.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::Path;

use zenkai_engine::{Engine, EngineError, SaveTarget, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const READERS: [XlsxReader; 3] = [XlsxReader::Fast, XlsxReader::IronCalc, XlsxReader::Shadow];
const MAX_LEVELS: usize = 256;
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

type Parts = Vec<(String, Vec<u8>)>;

fn relationships(targets: &[(&str, &str)]) -> String {
    let items: String = targets
        .iter()
        .enumerate()
        .map(|(at, (kind, target))| {
            let id = at + 1;
            format!(
                r#"<Relationship Id="rId{id}" Type="{RELATIONSHIPS}/{kind}" Target="{target}"/>"#
            )
        })
        .collect();
    format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{items}</Relationships>"#
    )
}

// One sheet with a comment and a table, and every part the readers find by its name.
fn workbook() -> Parts {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    [
        (
            "[Content_Types].xml",
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#
                .to_string(),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="{MAIN}" xmlns:r="{RELATIONSHIPS}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            relationships(&[
                ("worksheet", "worksheets/sheet1.xml"),
                ("theme", "theme/theme1.xml"),
            ]),
        ),
        (
            "xl/styles.xml",
            format!(
                r#"<styleSheet xmlns="{MAIN}"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs></styleSheet>"#
            ),
        ),
        (
            "xl/sharedStrings.xml",
            format!(r#"<sst xmlns="{MAIN}"><si><t>header</t></si></sst>"#),
        ),
        (
            "xl/theme/theme1.xml",
            r#"<theme xmlns="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office"><themeElements><clrScheme name="Office"/></themeElements></theme>"#
                .to_string(),
        ),
        (
            "docProps/app.xml",
            r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"></Properties>"#
                .to_string(),
        ),
        (
            "docProps/core.xml",
            r#"<coreProperties xmlns="http://schemas.openxmlformats.org/package/2006/metadata/core-properties"></coreProperties>"#
                .to_string(),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(
                r#"<worksheet xmlns="{MAIN}"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData></worksheet>"#
            ),
        ),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            relationships(&[
                ("comments", "../comments1.xml"),
                ("table", "../tables/table1.xml"),
            ]),
        ),
        (
            "xl/comments1.xml",
            format!(
                r#"<comments xmlns="{MAIN}"><authors><author>a</author></authors><commentList><comment ref="A1" authorId="0"><text><t>note</t></text></comment></commentList></comments>"#
            ),
        ),
        (
            "xl/tables/table1.xml",
            format!(
                r#"<table xmlns="{MAIN}" id="1" name="T" displayName="T" ref="A1:A2"><tableColumns count="1"><tableColumn id="1" name="header"/></tableColumns></table>"#
            ),
        ),
    ]
    .into_iter()
    .map(|(name, body)| (name.to_string(), body.into_bytes()))
    .collect()
}

fn write(path: &Path, parts: &Parts) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, body) in parts {
        zip.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        zip.write_all(body).unwrap();
    }
    zip.finish().unwrap();
}

// The parts a relationship names, with another extension there and in the relationship.
fn with_extension(file: &str) -> Parts {
    let (stem, _) = file.rsplit_once('.').unwrap();
    let renamed = format!("{stem}.dat");
    workbook()
        .into_iter()
        .map(|(name, body)| {
            let body = String::from_utf8(body).unwrap().replace(file, &renamed);
            (name.replace(file, &renamed), body.into_bytes())
        })
        .collect()
}

// A part a relationship of the sheet names, in a folder the readers skip.
fn in_skipped_folder(part: &str, skipped: &str) -> Parts {
    let target = |part: &str| part.replacen("xl/", "../", 1);
    workbook()
        .into_iter()
        .map(|(name, body)| {
            let body = String::from_utf8(body)
                .unwrap()
                .replace(&target(part), &target(skipped));
            let name = match name == part {
                true => skipped.to_string(),
                false => name,
            };
            (name, body.into_bytes())
        })
        .collect()
}

// A part found by its name, in an entry that spells the name another way.
fn with_spelling(part: &str) -> Parts {
    workbook()
        .into_iter()
        .map(|(name, body)| match name == part {
            true => (format!("{name}/."), body),
            false => (name, body),
        })
        .collect()
}

// Fills the part with elements until they lie `levels` deep, its root included.
fn deepened(mut parts: Parts, entry: &str, levels: usize) -> Parts {
    let (_, body) = parts.iter_mut().find(|(name, _)| name == entry).unwrap();
    let text = String::from_utf8(std::mem::take(body)).unwrap();
    let (before, root_end) = text.split_at(text.rfind("</").unwrap());
    let inner = levels - 1;
    *body = format!(
        "{before}{}{}{root_end}",
        "<x>".repeat(inner),
        "</x>".repeat(inner)
    )
    .into_bytes();
    parts
}

fn skipped_cases() -> Vec<(String, Parts)> {
    [
        ("xl/comments1.xml", "xl/media/comments1.xml"),
        ("xl/comments1.xml", "xl/drawings/comments1.xml"),
        ("xl/tables/table1.xml", "xl/media/table1.xml"),
        ("xl/tables/table1.xml", "xl/pivotTables/table1.xml"),
    ]
    .into_iter()
    .map(|(part, entry)| (entry.to_string(), in_skipped_folder(part, entry)))
    .collect()
}

fn cases() -> Vec<(String, Parts)> {
    let by_relationship = [
        ("theme1.xml", "xl/theme/theme1.dat"),
        ("sheet1.xml", "xl/worksheets/sheet1.dat"),
        ("comments1.xml", "xl/comments1.dat"),
        ("table1.xml", "xl/tables/table1.dat"),
    ];
    let by_name = [
        "xl/workbook.xml",
        "xl/_rels/workbook.xml.rels",
        "xl/styles.xml",
        "xl/sharedStrings.xml",
        "docProps/app.xml",
        "docProps/core.xml",
        "xl/worksheets/_rels/sheet1.xml.rels",
    ];
    by_relationship
        .into_iter()
        .map(|(file, entry)| (entry.to_string(), with_extension(file)))
        .chain(
            by_name
                .into_iter()
                .map(|part| (format!("{part}/."), with_spelling(part))),
        )
        .collect()
}

#[test]
fn a_parsed_part_nested_past_the_cap_is_refused_whatever_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deep.xlsx");
    let mut passed = Vec::new();
    for (entry, parts) in cases().into_iter().chain(skipped_cases()) {
        write(&path, &deepened(parts, &entry, MAX_LEVELS + 1));
        for reader in READERS {
            let error = open_xlsx_with(&path, reader).err();
            if !matches!(&error, Some(EngineError::Unsafe(reason)) if reason.contains("nests elements deeper"))
            {
                passed.push(format!("{entry} {reader:?}: {error:?}"));
            }
        }
    }
    assert!(passed.is_empty(), "{}", passed.join("\n"));
}

#[test]
fn a_parsed_part_opens_whatever_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.xlsx");
    for (entry, parts) in cases() {
        for parts in [parts.clone(), deepened(parts, &entry, MAX_LEVELS)] {
            write(&path, &parts);
            for reader in READERS {
                let opened = open_xlsx_with(&path, reader)
                    .unwrap_or_else(|error| panic!("{entry} {reader:?}: {error}"));
                assert_eq!(opened.fallback, None, "{entry} {reader:?}");
                let header = opened
                    .workbook
                    .input(SheetId(0), CellPos::parse_a1("A1").unwrap());
                assert_eq!(header, "header", "{entry} {reader:?}");
            }
        }
    }
}

#[test]
fn the_fast_reader_itself_refuses_a_parsed_part_in_a_skipped_folder() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deep.xlsx");
    for (entry, parts) in skipped_cases() {
        write(&path, &deepened(parts, &entry, MAX_LEVELS + 1));
        let error = open_xlsx_with(&path, XlsxReader::Fast).err().unwrap();
        let reason = error.to_string();
        assert!(
            reason.contains("nests elements deeper"),
            "{entry}: {reason}"
        );
        assert!(!reason.contains("fall back"), "{entry}: {reason}");
    }
}

// The streaming reader leaves these files to the fallback, which has to open them.
#[test]
fn a_parsed_part_in_a_skipped_folder_opens_at_the_cap() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("skipped.xlsx");
    for (entry, parts) in skipped_cases() {
        write(&path, &deepened(parts, &entry, MAX_LEVELS));
        for reader in READERS {
            let opened = open_xlsx_with(&path, reader)
                .unwrap_or_else(|error| panic!("{entry} {reader:?}: {error}"));
            let header = opened
                .workbook
                .input(SheetId(0), CellPos::parse_a1("A1").unwrap());
            assert_eq!(header, "header", "{entry} {reader:?}");
        }
    }
}

#[test]
fn a_part_nothing_parses_is_left_alone() {
    let unclosed = "<br>".repeat(MAX_LEVELS + 50);
    let drawing = format!(
        r#"<xml xmlns:v="urn:schemas-microsoft-com:vml"><v:formulas><v:f eqn="val 1"/></v:formulas>{unclosed}</xml>"#
    );
    let mut binary = unclosed.clone().into_bytes();
    binary.extend([0, 0xFF, 0xFE]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unparsed.xlsx");
    for (entry, body) in [
        ("xl/worksheets/notes1.vml", drawing.clone().into_bytes()),
        ("xl/drawings/vmlDrawing1.vml", drawing.into_bytes()),
        ("xl/printerSettings/printerSettings1.bin", binary.clone()),
        ("xl/vbaProject.bin", binary.clone()),
        ("xl/embeddings/image1.png", binary.clone()),
        ("xl/media/image1.png", binary),
    ] {
        let mut parts = workbook();
        parts.push((entry.to_string(), body));
        write(&path, &parts);
        for reader in READERS {
            let opened = open_xlsx_with(&path, reader)
                .unwrap_or_else(|error| panic!("{entry} {reader:?}: {error}"));
            assert_eq!(opened.fallback, None, "{entry} {reader:?}");
        }
    }
}

// The formula of the second is refused too, so the error tells which entry was read.
fn stored_twice(entry: &str) -> Parts {
    let twice = |formula: &str| {
        (
            entry.to_string(),
            format!("<part><f>{formula}</f></part>").into_bytes(),
        )
    };
    let second = deepened(
        vec![twice(&format!("{}1", "(".repeat(300)))],
        entry,
        MAX_LEVELS + 1,
    );
    workbook()
        .into_iter()
        .filter(|(name, _)| name != entry)
        .chain([twice("1")])
        .chain(second)
        .collect()
}

#[test]
fn a_part_is_read_again_from_the_entry_that_was_checked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("twice.xlsx");
    for reader in READERS {
        write(&path, &stored_twice("xl/worksheets/notes1.vml"));
        let opened = open_xlsx_with(&path, reader)
            .unwrap_or_else(|error| panic!("a part nothing parses, {reader:?}: {error}"));
        let header = opened
            .workbook
            .input(SheetId(0), CellPos::parse_a1("A1").unwrap());
        assert_eq!(header, "header", "{reader:?}");
        write(&path, &stored_twice("xl/styles.xml"));
        let error = open_xlsx_with(&path, reader).err().unwrap().to_string();
        assert!(
            error.contains("nests elements deeper"),
            "{reader:?}: {error}"
        );
    }
}

fn with_sheet(edit: impl FnOnce(&str) -> String) -> Parts {
    let mut parts = workbook();
    let (_, body) = parts
        .iter_mut()
        .find(|(name, _)| name == "xl/worksheets/sheet1.xml")
        .unwrap();
    *body = edit(std::str::from_utf8(body).unwrap()).into_bytes();
    parts
}

// The settings of a sheet are parsed without its cells: a sheet tag that is only text must not
// move the place they are cut from.
#[test]
fn a_sheet_tag_that_is_only_text_neither_refuses_the_file_nor_loses_settings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.xlsx");
    let copy = dir.path().join("copy.xlsx");
    let deep = format!(
        "<!-- ]]>{}{} --></worksheet>",
        "<x>".repeat(MAX_LEVELS),
        "</x>".repeat(MAX_LEVELS)
    );
    let view = r#"<sheetViews><sheetView zoomScale="130" workbookViewId="0"/></sheetViews>"#;
    let commented = with_sheet(|sheet| {
        sheet.replace(
            "<sheetData>",
            &format!("<!-- > <sheetData> -->{view}<sheetData>"),
        )
    });
    let nested = with_sheet(|sheet| {
        sheet
            .replace(
                "<sheetData>",
                &format!("{view}<![CDATA[ > <sheetData> ]]><sheetData>"),
            )
            .replace("</worksheet>", &deep)
    });
    for parts in [commented, nested] {
        write(&path, &parts);
        for reader in READERS {
            let mut opened =
                open_xlsx_with(&path, reader).unwrap_or_else(|error| panic!("{reader:?}: {error}"));
            opened
                .workbook
                .set_input(SheetId(0), CellPos::parse_a1("B1").unwrap(), "edited")
                .unwrap();
            let snapshot = opened.workbook.save_snapshot(&copy, SaveTarget::Copy);
            save_xlsx(snapshot.unwrap()).unwrap();
            let saved = saved_sheet(&copy);
            assert!(saved.contains(r#"zoomScale="130""#), "{reader:?}: {saved}");
        }
    }
}

// Cut from the first start tag to the last end tag, the elements around the first cells hold
// those after the second ones, deeper than any in the part.
#[test]
fn a_sheet_that_nests_too_deep_only_without_its_cells_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("twice.xlsx");
    let opened_and_closed = |levels: usize| ("<x>".repeat(levels), "</x>".repeat(levels));
    let (open, close) = opened_and_closed(200);
    let (open_after, close_after) = opened_and_closed(100);
    let parts = with_sheet(|sheet| {
        sheet
            .replace(
                "<sheetData>",
                &format!("{open}<sheetData></sheetData>{close}<sheetData>"),
            )
            .replace(
                "</worksheet>",
                &format!("{open_after}{close_after}</worksheet>"),
            )
    });
    write(&path, &parts);
    for reader in READERS {
        let error = open_xlsx_with(&path, reader).err();
        assert!(
            matches!(&error, Some(EngineError::Unsafe(reason)) if reason.contains("nests elements deeper")),
            "{reader:?}: {error:?}"
        );
    }
}

// More grouped rows than the levels a part may nest, with the attributes Excel gives them.
fn with_grouped_rows(count: usize) -> Parts {
    let rows: String = (2..2 + count)
        .map(|row| {
            format!(
                r#"<row r="{row}" spans="1:1" outlineLevel="1" x14ac:dyDescent="0.25"><c r="A{row}"><v>{row}</v></c></row>"#
            )
        })
        .collect();
    let mut parts = workbook();
    let (_, body) = parts
        .iter_mut()
        .find(|(name, _)| name == "xl/worksheets/sheet1.xml")
        .unwrap();
    *body = String::from_utf8(std::mem::take(body))
        .unwrap()
        .replace(
            "<worksheet ",
            r#"<worksheet xmlns:x14ac="http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac" "#,
        )
        .replace("</sheetData>", &format!("{rows}</sheetData>"))
        .into_bytes();
    parts
}

fn saved_sheet(path: &Path) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut sheet = String::new();
    archive
        .by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut sheet)
        .unwrap();
    sheet
}

#[test]
fn a_sheet_with_hundreds_of_grouped_rows_opens_and_keeps_their_levels() {
    const ROWS: usize = 300;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grouped.xlsx");
    let copy = dir.path().join("copy.xlsx");
    let grouped = with_grouped_rows(ROWS);
    // The fast reader leaves a file with a part stored twice to the fallback.
    let mut left_to_fallback = grouped.clone();
    left_to_fallback.push(left_to_fallback[0].clone());
    for (parts, falls_back) in [(grouped, false), (left_to_fallback, true)] {
        write(&path, &parts);
        for reader in READERS {
            let mut opened = open_xlsx_with(&path, reader)
                .unwrap_or_else(|error| panic!("{reader:?}, falls back {falls_back}: {error}"));
            assert_eq!(
                opened.fallback.is_some(),
                falls_back && reader == XlsxReader::Fast,
                "{reader:?}"
            );
            opened
                .workbook
                .set_input(SheetId(0), CellPos::parse_a1("B1").unwrap(), "edited")
                .unwrap();
            let snapshot = opened.workbook.save_snapshot(&copy, SaveTarget::Copy);
            save_xlsx(snapshot.unwrap()).unwrap();
            let levels = saved_sheet(&copy).matches(r#"outlineLevel="1""#).count();
            assert_eq!(levels, ROWS, "{reader:?}, falls back {falls_back}");
        }
    }
}

// A link per cell gives a sheet a relationships part of many megabytes.
#[test]
fn a_sheet_with_tens_of_thousands_of_relationships_still_opens() {
    let links: String = (0..60_000)
        .map(|at| {
            format!(
                r#"<Relationship Id="rLink{at}" Type="{RELATIONSHIPS}/hyperlink" Target="https://example.com/reports/2026/{at}" TargetMode="External"/>"#
            )
        })
        .collect();
    let mut parts = workbook();
    let (_, body) = parts
        .iter_mut()
        .find(|(name, _)| name == "xl/worksheets/_rels/sheet1.xml.rels")
        .unwrap();
    *body = String::from_utf8(std::mem::take(body))
        .unwrap()
        .replace("</Relationships>", &format!("{links}</Relationships>"))
        .into_bytes();
    assert!(body.len() > 8 * 1024 * 1024);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("links.xlsx");
    write(&path, &parts);
    let opened = open_xlsx_with(&path, XlsxReader::Fast).unwrap();
    assert_eq!(opened.fallback, None);
}

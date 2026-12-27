// Excel stores an error newer than the file format as #VALUE! with a value metadata index,
// which leads to a rich value that tells the code. A picture placed in a cell is stored so too.
use std::path::Path;

use zenkai_engine::{Engine, Unsupported, Workbook, XlsxReader, open_xlsx_with};

use super::error_values::{LOST, told};
use super::{MAIN, MAIN_PART, at, edit_parts, file_with_cells, part};

const SPILL: &str = r#"<rv s="1"><v>0</v><v>8</v><v>1</v><v>0</v></rv>"#;
const CALC: &str = r#"<rv s="0"><v>13</v><v>3</v></rv>"#;
const PICTURE: &str = r#"<rv s="2"><v>0</v><v>5</v></rv>"#;
const NEWER: &str = r#"<rv s="0"><v>99</v><v>0</v></rv>"#;

const STRUCTURES: &str = r#"<rvStructures xmlns="http://schemas.microsoft.com/office/spreadsheetml/2017/richdata" count="3"><s t="_error"><k n="errorType" t="i"/><k n="subType" t="i"/></s><s t="_error"><k n="colOffset" t="i"/><k n="errorType" t="i"/><k n="rwOffset" t="i"/><k n="subType" t="i"/></s><s t="_localImage"><k n="_rvRel:LocalImageIdentifier" t="i"/><k n="CalcOrigin" t="i"/></s></rvStructures>"#;

fn values(rich: &[&str]) -> String {
    format!(
        r#"<rvData xmlns="http://schemas.microsoft.com/office/spreadsheetml/2017/richdata" count="{}">{}</rvData>"#,
        rich.len(),
        rich.concat()
    )
}

// Index 1 of a cell leads to the last rich value, 2 to the one before, and so on.
fn metadata(count: usize) -> String {
    let future: String = (0..count)
        .rev()
        .map(|index| format!(r#"<bk><extLst><ext uri="{{3e2802c4-a4d2-4d8b-9148-e3be6c30e623}}"><xlrd:rvb i="{index}"/></ext></extLst></bk>"#))
        .collect();
    let of_values: String = (0..count)
        .map(|index| format!(r#"<bk><rc t="2" v="{index}"/></bk>"#))
        .collect();
    format!(
        r#"<metadata xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:xlrd="http://schemas.microsoft.com/office/spreadsheetml/2017/richdata" xmlns:xda="http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray"><metadataTypes count="2"><metadataType name="XLDAPR" minSupportedVersion="120000" cellMeta="1"/><metadataType name="XLRICHVALUE" minSupportedVersion="120000"/></metadataTypes><futureMetadata name="XLDAPR" count="1"><bk><extLst><ext uri="{{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}}"><xda:dynamicArrayProperties fDynamic="1" fCollapsed="0"/></ext></extLst></bk></futureMetadata><futureMetadata name="XLRICHVALUE" count="{count}">{future}</futureMetadata><cellMetadata count="1"><bk><rc t="1" v="0"/></bk></cellMetadata><valueMetadata count="{count}">{of_values}</valueMetadata></metadata>"#
    )
}

const PARTS: [(&str, &str, &str); 3] = [
    (
        "metadata.xml",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sheetMetadata",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml",
    ),
    (
        "richData/rdrichvalue.xml",
        "http://schemas.microsoft.com/office/2017/06/relationships/rdRichValue",
        "application/vnd.ms-excel.rdrichvalue+xml",
    ),
    (
        "richData/rdrichvaluestructure.xml",
        "http://schemas.microsoft.com/office/2017/06/relationships/rdRichValueStructure",
        "application/vnd.ms-excel.rdrichvaluestructure+xml",
    ),
];

// A file whose B20, B21 and so on hold #VALUE! with the index 1, 2 and so on.
fn file_with_values(path: &Path, rich_values: &str, count: usize) {
    file_with_cells(path, |row| match row.checked_sub(19) {
        Some(index) if (1..=count as u32).contains(&index) => {
            format!(r#"<c r="B{row}" t="e" vm="{index}"><v>#VALUE!</v></c>"#)
        }
        _ => String::new(),
    });
    let texts = [
        metadata(count),
        rich_values.to_string(),
        STRUCTURES.to_string(),
    ];
    edit_parts(path, |parts| {
        for (name, text) in parts.iter_mut() {
            let (close, added): (&str, String) = match name.as_str() {
                "xl/_rels/workbook.xml.rels" => (
                    "</Relationships>",
                    (1..)
                        .zip(PARTS)
                        .map(|(id, (target, kind, _))| {
                            format!(r#"<Relationship Id="rIdRich{id}" Type="{kind}" Target="{target}"/>"#)
                        })
                        .collect(),
                ),
                "[Content_Types].xml" => (
                    "</Types>",
                    PARTS
                        .map(|(target, _, kind)| {
                            format!(r#"<Override PartName="/xl/{target}" ContentType="{kind}"/>"#)
                        })
                        .concat(),
                ),
                _ => continue,
            };
            *text = text.replace(close, &format!("{added}{close}"));
        }
        for ((target, _, _), text) in PARTS.iter().zip(texts) {
            parts.push((format!("xl/{target}"), text));
        }
    });
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    opened.workbook
}

fn shown(book: &Workbook, count: usize) -> Vec<String> {
    (20..20 + count)
        .map(|row| book.cell(MAIN, at(&format!("B{row}"))).text)
        .collect()
}

#[test]
fn the_code_of_an_error_is_the_one_its_rich_value_tells() {
    let cases: [(&[&str], &[&str]); 3] = [
        (&[SPILL], &["#SPILL!"]),
        (&[SPILL, CALC], &["#CALC!", "#SPILL!"]),
        (
            &[CALC, NEWER, SPILL, PICTURE],
            &["#ERROR!", "#SPILL!", "#ERROR!", "#CALC!"],
        ),
    ];
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        for (rich, expected) in cases {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("book.xlsx");
            file_with_values(&file, &values(rich), rich.len());
            let book = open(&file, reader);
            assert_eq!(shown(&book, rich.len()), expected, "{reader:?}");
        }
    }
}

#[test]
fn a_value_no_code_stands_for_is_told_by_the_save_that_writes_its_cell() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("book.xlsx");
    file_with_values(&file, &values(&[PICTURE, NEWER, CALC, SPILL]), 4);
    let mut book = open(&file, XlsxReader::Fast);
    book.set_input(MAIN, at("C150"), "5").unwrap();
    assert_eq!(told(&book, &file, "rows"), [], "its cells are copied");
    for index in 1..=4 {
        let kept = format!(r#"t="e" vm="{index}"><v>#VALUE!</v>"#);
        assert!(part(&file, MAIN_PART).contains(&kept), "{index}");
    }
    for row in [22, 23] {
        file_with_values(&file, &values(&[PICTURE, NEWER, CALC, SPILL]), 4);
        let mut book = open(&file, XlsxReader::Fast);
        for other in (20..24).filter(|other| *other != row) {
            book.set_input(MAIN, at(&format!("B{other}")), "1").unwrap();
        }
        assert_eq!(told(&book, &file, "rows"), LOST, "row {row}");
    }
}

#[test]
fn a_file_with_damaged_rich_values_opens_and_its_values_are_told() {
    let whole = values(&[SPILL, SPILL, SPILL]);
    for damaged in ["", "<rvData", &whole[..whole.len() - 20]] {
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("book.xlsx");
            file_with_values(&file, damaged, 3);
            let book = open(&file, reader);
            assert_eq!(shown(&book, 3), ["#ERROR!"; 3], "{reader:?}");
            assert_eq!(
                told(&book, &file.with_extension("xlsm"), "package"),
                [Unsupported::ErrorValues],
                "{reader:?}"
            );
        }
    }
}

#[test]
fn an_error_an_array_formula_spills_stays_a_value_error() {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("book.xlsx");
        file_with_values(&file, &values(&[NEWER, SPILL]), 2);
        edit_parts(&file, |parts| {
            let (_, sheet) = parts
                .iter_mut()
                .find(|(name, _)| name == MAIN_PART)
                .unwrap();
            *sheet = sheet.replacen(
                "<v>#VALUE!</v>",
                r#"<f t="array" ref="B20:B21">BDQ(1)</f><v>#VALUE!</v>"#,
                1,
            );
        });
        let book = open(&file, reader);
        assert_eq!(shown(&book, 2), ["#SPILL!", "#VALUE!"], "{reader:?}");
    }
}

#[test]
fn a_result_no_code_stands_for_stays_a_value_error() {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("book.xlsx");
        file_with_values(&file, &values(&[NEWER, SPILL]), 2);
        edit_parts(&file, |parts| {
            let (_, sheet) = parts
                .iter_mut()
                .find(|(name, _)| name == MAIN_PART)
                .unwrap();
            *sheet = sheet.replace("<v>#VALUE!</v>", "<f>BDQ(1)</f><v>#VALUE!</v>");
        });
        let book = open(&file, reader);
        assert_eq!(shown(&book, 2), ["#SPILL!", "#VALUE!"], "{reader:?}");
        let saved = file.with_extension("xlsm");
        assert_eq!(told(&book, &saved, "package"), [], "{reader:?}");
    }
}

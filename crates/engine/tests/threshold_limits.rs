// Spec: the formula of a threshold of a colour scale, a data bar or an icon set has the limits
// of any other formula of a file.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::Write;
use std::path::Path;
use std::process::Command;

use rust_xlsxwriter::Workbook as Source;
use zenkai_engine::{EngineError, Opened, XlsxReader, open_xlsx_with};
use zenkai_xlsx_reader::limits::{MAX_FORMULA_CHARS, MAX_FORMULA_DEPTH};

mod support;
use support::parts;

const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const SHEET_PART: &str = "xl/worksheets/sheet1.xml";
const PATH_VARIABLE: &str = "ZENKAI_TEST_THRESHOLD_LIMITS";

#[derive(Clone, Copy, Debug)]
enum Rule {
    ColorScale,
    DataBar,
    IconSet,
}

const RULES: [Rule; 3] = [Rule::ColorScale, Rule::DataBar, Rule::IconSet];
// A threshold of each of them may be a formula.
const TYPES: [&str; 4] = ["formula", "num", "percent", "percentile"];

fn rule_xml(rule: Rule, value: &str, formula: &str) -> String {
    let threshold = format!(r#"<cfvo type="{value}" val="{formula}"/>"#);
    let (kind, look) = match rule {
        Rule::ColorScale => (
            "colorScale",
            format!(
                r#"<colorScale>{threshold}<cfvo type="max"/><color rgb="FFF8696B"/><color rgb="FF63BE7B"/></colorScale>"#
            ),
        ),
        Rule::DataBar => (
            "dataBar",
            format!(r#"<dataBar>{threshold}<cfvo type="max"/><color rgb="FF638EC6"/></dataBar>"#),
        ),
        Rule::IconSet => (
            "iconSet",
            format!(
                r#"<iconSet iconSet="3Arrows"><cfvo type="percent" val="0"/>{threshold}<cfvo type="percent" val="67"/></iconSet>"#
            ),
        ),
    };
    format!(
        r#"<conditionalFormatting sqref="A1:A3"><cfRule type="{kind}" priority="1">{look}</cfRule></conditionalFormatting>"#
    )
}

// No other formula is in the sheet, so what is refused is the threshold.
fn write(path: &Path, rule: Rule, value: &str, formula: &str) {
    let mut source = Source::new();
    let sheet = source.add_worksheet();
    for row in 0..3 {
        sheet.write_number(row, 0, f64::from(row)).unwrap();
    }
    source.save(path).unwrap();
    let mut parts = parts(path);
    let xml = String::from_utf8(parts[SHEET_PART].clone()).unwrap();
    let ruled = xml.replace(
        "</sheetData>",
        &format!("</sheetData>{}", rule_xml(rule, value, formula)),
    );
    assert_ne!(ruled, xml);
    parts.insert(SHEET_PART.to_string(), ruled.into_bytes());
    let mut file = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, content) in parts {
        file.start_file(name, zip::write::FileOptions::default())
            .unwrap();
        file.write_all(&content).unwrap();
    }
    file.finish().unwrap();
}

fn nested(depth: usize) -> String {
    format!("{}1{}", "(".repeat(depth), ")".repeat(depth))
}

fn is_refused(opened: Result<Opened, EngineError>) -> bool {
    matches!(opened, Err(EngineError::Unsafe(_)))
}

#[test]
fn a_threshold_is_refused_past_the_limits_of_a_formula_and_not_before() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let cases = [
        (nested(MAX_FORMULA_DEPTH), false),
        (nested(MAX_FORMULA_DEPTH + 1), true),
        ("1".repeat(MAX_FORMULA_CHARS), false),
        ("1".repeat(MAX_FORMULA_CHARS + 1), true),
    ];
    for rule in RULES {
        for value in TYPES {
            for (formula, refused) in &cases {
                write(&path, rule, value, formula);
                for reader in READERS {
                    let opened = open_xlsx_with(&path, reader);
                    let length = formula.len();
                    let what = format!("{rule:?}, {value}, {reader:?}, {length} characters");
                    match refused {
                        true => assert!(is_refused(opened), "{what}"),
                        false => assert!(opened.is_ok(), "{what}"),
                    }
                }
            }
        }
    }
}

#[test]
fn a_threshold_with_many_brackets_in_a_text_opens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    let text = "(".repeat(MAX_FORMULA_DEPTH + 1);
    for rule in RULES {
        for value in TYPES {
            write(&path, rule, value, &format!("LEN(&quot;{text}&quot;)"));
            for reader in READERS {
                let opened = open_xlsx_with(&path, reader);
                assert!(opened.is_ok(), "{rule:?}, {value}, {reader:?}");
            }
        }
    }
}

#[test]
#[ignore = "run on its own by the test below"]
fn in_a_process_of_its_own() {
    let Some(path) = std::env::var_os(PATH_VARIABLE) else {
        return;
    };
    for reader in READERS {
        assert!(is_refused(open_xlsx_with(Path::new(&path), reader)));
    }
}

#[test]
fn a_threshold_far_past_the_limits_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.xlsx");
    for (rule, value) in RULES.into_iter().zip(["formula", "num", "percentile"]) {
        write(&path, rule, value, &nested(1_000_000));
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["in_a_process_of_its_own", "--exact", "--ignored"])
            .env(PATH_VARIABLE, &path)
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(0), "{rule:?}");
        assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
    }
}

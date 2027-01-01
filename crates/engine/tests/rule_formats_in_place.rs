// Spec: the formats of conditional rules never make a save write every part, which loses the
// charts, as in Excel. Those the sheets add go at the end of the styles part, and the ones a
// rule in the extension list holds stay there.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use proptest::prelude::*;
use rust_xlsxwriter::{Chart, ChartType, ConditionalFormatFormula, Format, Workbook as Source};
use zenkai_engine::{
    Engine, HighlightRule, Preset, SaveTarget, Unsupported, Workbook, open_xlsx, save_xlsx,
};
use zenkai_types::{CellPos, Range, Rgb, SheetId};

const READER: SheetId = SheetId(0);
const DATA: SheetId = SheetId(1);
const READER_PART: &str = "xl/worksheets/sheet1.xml";
const SHEET_PARTS: [&str; 2] = [READER_PART, "xl/worksheets/sheet2.xml"];
const STYLES_PART: &str = "xl/styles.xml";
const OWN: Rgb = Rgb(0x12_34_56);
const EXTENDED: Rgb = Rgb(0xFE_DC_BA);
const PRESET: Rgb = Rgb(0xFF_C7_CE);

// As Excel writes a rule whose formula reads another sheet.
const EXTENDED_RULE: &str = concat!(
    r#"<extLst><ext uri="{78C0D931-6437-407d-A8EE-F0AAD7539E65}" "#,
    r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
    r#"<x14:conditionalFormattings><x14:conditionalFormatting "#,
    r#"xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">"#,
    r#"<x14:cfRule type="expression" priority="2" id="{B7D9DC0D-0000-4000-8000-000000000001}">"#,
    r#"<xm:f>Data!$A$1&gt;0</xm:f><x14:dxf><fill><patternFill patternType="solid">"#,
    r#"<bgColor rgb="FFFEDCBA"/></patternFill></fill></x14:dxf></x14:cfRule>"#,
    r#"<xm:sqref>B1:B3</xm:sqref></x14:conditionalFormatting></x14:conditionalFormattings>"#,
    r#"</ext></extLst></worksheet>"#
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OwnRule {
    Held,
    None,
}

fn at(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn parts(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().to_string(), bytes)
        })
        .collect()
}

fn text(path: &Path, name: &str) -> String {
    String::from_utf8(parts(path)[name].clone()).unwrap()
}

fn formats(path: &Path) -> usize {
    let styles = text(path, STYLES_PART);
    let document = roxmltree::Document::parse(&styles).unwrap();
    let Some(list) = document
        .descendants()
        .find(|node| node.has_tag_name("dxfs"))
    else {
        return 0;
    };
    let held = list.children().filter(|node| node.is_element()).count();
    assert_eq!(list.attribute("count"), Some(held.to_string().as_str()));
    held
}

fn source(dir: &Path, own: OwnRule) -> PathBuf {
    let path = dir.join("book.xlsx");
    let mut book = Source::new();
    for name in ["Reader", "Data"] {
        let sheet = book.add_worksheet().set_name(name).unwrap();
        for row in 0..3 {
            for col in 0..4 {
                sheet.write_number(row, col, 1).unwrap();
            }
        }
        let mut chart = Chart::new(ChartType::Column);
        chart.add_series().set_values((name, 0, 0, 2, 0));
        sheet.insert_chart(5, 5, &chart).unwrap();
        if name == "Reader" && own == OwnRule::Held {
            let rule = ConditionalFormatFormula::new()
                .set_rule("$A$1>0")
                .set_format(Format::new().set_background_color(OWN.0));
            sheet.add_conditional_format(0, 0, 2, 0, &rule).unwrap();
        }
    }
    book.save(&path).unwrap();
    rewrite(&path, READER_PART, |reader| {
        reader.replace("</worksheet>", EXTENDED_RULE)
    });
    path
}

fn rewrite(path: &Path, part: &str, change: impl Fn(&str) -> String) {
    let mut held = parts(path);
    let changed = change(&text(path, part));
    held.insert(part.to_string(), changed.into_bytes());
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, bytes) in held {
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(&bytes).unwrap();
    }
    writer.finish().unwrap();
}

fn fill(book: &Workbook, sheet: SheetId, a1: &str) -> Option<Rgb> {
    book.rule_style(sheet, at(a1)).unwrap()?.fill
}

fn add_rule(book: &mut Workbook, sheet: SheetId, a1: &str, preset: Preset) {
    let rule = HighlightRule::GreaterThan("0".to_string());
    let cells = [Range::new(at(a1), at(a1))];
    book.add_highlight_rule(sheet, &cells, &rule, preset, || false)
        .unwrap();
}

fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

fn assert_charts_and_formats(path: &Path) {
    let held = parts(path);
    let charts = held.keys().filter(|name| name.starts_with("xl/charts/"));
    assert_eq!(charts.count(), 2);
    for part in SHEET_PARTS {
        assert!(text(path, part).contains("<drawing "), "{part}");
    }
    assert_formats_are_held(path);
}

fn assert_formats_are_held(path: &Path) {
    let formats = formats(path);
    for part in SHEET_PARTS {
        for rule in text(path, part).split("dxfId=\"").skip(1) {
            let id: usize = rule.split('"').next().unwrap().parse().unwrap();
            assert!(id < formats, "{part} points at {id} of {formats}");
        }
    }
}

#[test]
fn a_rule_that_reads_another_sheet_does_not_make_a_save_drop_the_charts() {
    for own in [OwnRule::Held, OwnRule::None] {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path(), own);
        let before = parts(&path);
        let mut book = open_xlsx(&path).unwrap().workbook;
        assert_eq!(fill(&book, READER, "B1"), Some(EXTENDED), "{own:?}");
        assert_eq!(save(&book, &path), [], "{own:?}");
        assert_eq!(parts(&path), before, "{own:?}");

        for value in ["5", "6"] {
            book.set_input(DATA, at("D3"), value).unwrap();
            assert_eq!(save(&book, &path), [], "{own:?} {value}");
        }
        assert_charts_and_formats(&path);
        assert!(text(&path, READER_PART).contains(EXTENDED_RULE), "{own:?}");
        assert_eq!(parts(&path)[STYLES_PART], before[STYLES_PART], "{own:?}");

        // A sheet this small is written from the model, and its rule then needs a format there.
        book.set_input(READER, at("D3"), "7").unwrap();
        assert_eq!(save(&book, &path), [], "{own:?}");
        assert_charts_and_formats(&path);
        assert!(!text(&path, READER_PART).contains(EXTENDED_RULE), "{own:?}");
        let again = open_xlsx(&path).unwrap().workbook;
        assert_eq!(fill(&again, READER, "B1"), Some(EXTENDED), "{own:?}");
    }
}

#[test]
fn a_new_rule_adds_its_format_and_keeps_the_charts() {
    for own in [OwnRule::Held, OwnRule::None] {
        for sheet in [READER, DATA] {
            let dir = tempfile::tempdir().unwrap();
            let path = source(dir.path(), own);
            let mut book = open_xlsx(&path).unwrap().workbook;
            add_rule(&mut book, sheet, "C1", Preset::LightRedFill);
            assert_eq!(save(&book, &path), [], "{own:?} {sheet:?}");
            assert_charts_and_formats(&path);
            for book in [&book, &open_xlsx(&path).unwrap().workbook] {
                assert_eq!(fill(book, sheet, "C1"), Some(PRESET), "{own:?} {sheet:?}");
                assert_eq!(fill(book, READER, "B1"), Some(EXTENDED), "{own:?}");
                let first = (own == OwnRule::Held).then_some(OWN);
                assert_eq!(fill(book, READER, "A1"), first, "{own:?} {sheet:?}");
            }
        }
    }
}

// Excel refuses a file whose rule points at a format it lacks, or whose format has its parts
// in another order.
#[test]
fn a_rule_with_no_format_shows_none_and_is_saved_with_an_empty_one() {
    for others in [OwnRule::Held, OwnRule::None] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = Source::new();
        let sheet = book.add_worksheet();
        for row in 0..3 {
            sheet.write_number(row, 0, 1).unwrap();
            sheet.write_number(row, 1, 1).unwrap();
        }
        let rule = ConditionalFormatFormula::new().set_rule("$A$1>0");
        sheet.add_conditional_format(0, 0, 2, 0, &rule).unwrap();
        if others == OwnRule::Held {
            let shown = rule
                .clone()
                .set_format(Format::new().set_background_color(OWN.0));
            sheet.add_conditional_format(0, 1, 2, 1, &shown).unwrap();
        }
        book.save(&path).unwrap();
        assert!(
            !text(&path, READER_PART).contains("sqref=\"A1:A3\"><cfRule type=\"expression\" dxfId")
        );

        let mut book = open_xlsx(&path).unwrap().workbook;
        let shown = (others == OwnRule::Held).then_some(OWN);
        book.set_input(READER, at("A2"), "5").unwrap();
        assert_eq!(save(&book, &path), [], "{others:?}");
        let sheet = text(&path, READER_PART);
        let held = formats(&path);
        let pointed: Vec<usize> = sheet
            .split("dxfId=\"")
            .skip(1)
            .map(|rest| rest.split('"').next().unwrap().parse().unwrap())
            .collect();
        assert!(!pointed.is_empty(), "{sheet}");
        assert!(pointed.iter().all(|&id| id < held), "{held} {sheet}");
        for book in [&book, &open_xlsx(&path).unwrap().workbook] {
            assert_eq!(fill(book, READER, "A1"), None, "{others:?}");
            assert_eq!(fill(book, READER, "B1"), shown, "{others:?}");
        }
    }
}

// The extended rule holds a format the styles part lacks, and a part with a prefix takes none.
#[test]
fn a_styles_part_that_takes_no_formats_is_written_whole_when_a_written_rule_needs_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), OwnRule::Held);
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    rewrite(&path, STYLES_PART, |styles| {
        styles
            .replace("<dxfs ", &format!("<m:dxfs xmlns:m=\"{main}\" "))
            .replace("</dxfs>", "</m:dxfs>")
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(DATA, at("D1"), "5").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_charts_and_formats(&path);
    assert!(text(&path, STYLES_PART).contains("<m:dxfs "));

    book.set_input(READER, at("D1"), "5").unwrap();
    let dropped = [Unsupported::Charts, Unsupported::Images];
    assert_eq!(save(&book, &path), dropped);
    assert_formats_are_held(&path);
    for book in [&book, &open_xlsx(&path).unwrap().workbook] {
        assert_eq!(fill(book, READER, "A1"), Some(OWN));
        assert_eq!(fill(book, READER, "B1"), Some(EXTENDED));
    }
}

// A copied sheet holds its own format, so the part must not take it on every save.
#[test]
fn the_formats_of_rules_do_not_pile_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), OwnRule::Held);
    let held = formats(&path);
    for round in 0..4 {
        let mut book = open_xlsx(&path).unwrap().workbook;
        book.set_input(DATA, at("D1"), &round.to_string()).unwrap();
        assert_eq!(save(&book, &path), []);
        assert_eq!(formats(&path), held, "{round}");
    }
}

#[test]
fn a_rule_added_in_each_session_adds_only_its_own_format() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), OwnRule::Held);
    rewrite(&path, READER_PART, |reader| {
        reader.replace(
            "<conditionalFormatting ",
            r#"<conditionalFormatting sqref="D1"><cfRule type="expression" priority="9"><formula>D1</formula></cfRule></conditionalFormatting><conditionalFormatting "#,
        )
    });
    let mut held = Vec::new();
    for cell in ["B1", "B2", "B3", "C1"] {
        let mut book = open_xlsx(&path).unwrap().workbook;
        add_rule(&mut book, DATA, cell, Preset::LightRedFill);
        assert_eq!(save(&book, &path), []);
        assert_charts_and_formats(&path);
        held.push(formats(&path));
    }
    // The first save adds those of the other sheet too.
    let first = held[0];
    assert_eq!(held, [first, first + 1, first + 2, first + 3]);
    let book = open_xlsx(&path).unwrap().workbook;
    assert_eq!(fill(&book, READER, "A1"), Some(OWN));
    assert_eq!(fill(&book, READER, "B1"), Some(EXTENDED));
    assert_eq!(fill(&book, READER, "D1"), None);
    assert_eq!(fill(&book, DATA, "C1"), Some(PRESET));
}

// The model reads no gradient, so it takes this format for an empty one.
#[test]
fn a_rule_with_no_format_does_not_take_one_the_model_cannot_read_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), OwnRule::Held);
    rewrite(&path, STYLES_PART, |styles| {
        let start = styles.find("<dxf>").unwrap();
        let end = styles.find("</dxf>").unwrap();
        let gradient = r#"<dxf><fill><gradientFill><stop position="0"><color rgb="FFFF0000"/></stop><stop position="1"><color rgb="FF00FF00"/></stop></gradientFill></fill>"#;
        format!("{}{gradient}{}", &styles[..start], &styles[end..])
    });
    rewrite(&path, READER_PART, |reader| {
        reader.replace("dxfId=\"0\"", "")
    });
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_input(READER, at("D1"), "7").unwrap();
    save(&book, &path);
    let reader = text(&path, READER_PART);
    assert!(reader.contains("dxfId=\"1\""), "{reader}");
    assert!(!reader.contains("dxfId=\"0\""), "{reader}");
}

#[test]
fn undoing_a_rule_saves_without_it_and_a_redo_brings_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), OwnRule::Held);
    let mut book = open_xlsx(&path).unwrap().workbook;
    add_rule(&mut book, DATA, "C1", Preset::LightRedFill);
    for (step, expected) in [
        ("add", Some(PRESET)),
        ("undo", None),
        ("redo", Some(PRESET)),
    ] {
        match step {
            "undo" => book.undo().unwrap(),
            "redo" => book.redo().unwrap(),
            _ => (),
        }
        assert_eq!(save(&book, &path), [], "{step}");
        assert_charts_and_formats(&path);
        let again = open_xlsx(&path).unwrap().workbook;
        assert_eq!(fill(&again, DATA, "C1"), expected, "{step}");
        assert_eq!(fill(&again, READER, "A1"), Some(OWN), "{step}");
    }
}

#[derive(Clone, Debug)]
enum Step {
    Type(SheetId, u32, u8),
    Rule(SheetId, u32, Preset),
    Undo,
    Redo,
    Save,
    Reopen,
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let sheet = || prop_oneof![Just(READER), Just(DATA)];
    let preset = prop_oneof![
        Just(Preset::LightRedFill),
        Just(Preset::YellowFillDarkYellowText),
        Just(Preset::GreenFillDarkGreenText),
    ];
    let step = prop_oneof![
        3 => (sheet(), 1u32..4, any::<u8>()).prop_map(|(s, row, value)| Step::Type(s, row, value)),
        3 => (sheet(), 1u32..4, preset).prop_map(|(s, row, preset)| Step::Rule(s, row, preset)),
        2 => Just(Step::Undo),
        1 => Just(Step::Redo),
        3 => Just(Step::Save),
        1 => Just(Step::Reopen),
    ];
    prop::collection::vec(step, 1..14)
}

fn all_fills(book: &Workbook) -> Vec<Option<Rgb>> {
    let mut fills = Vec::new();
    for sheet in [READER, DATA] {
        for row in 1..4 {
            for col in ["A", "B", "C", "D"] {
                fills.push(fill(book, sheet, &format!("{col}{row}")));
            }
        }
    }
    fills
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, failure_persistence: None, ..Default::default() })]

    #[test]
    fn every_save_keeps_the_charts_and_the_format_each_rule_shows(steps in steps()) {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path(), OwnRule::Held);
        let mut book = open_xlsx(&path).unwrap().workbook;
        for step in steps {
            match step {
                Step::Type(sheet, row, value) => book
                    .set_input(sheet, at(&format!("D{row}")), &value.to_string())
                    .unwrap(),
                Step::Rule(sheet, row, preset) => {
                    add_rule(&mut book, sheet, &format!("C{row}"), preset);
                }
                Step::Undo => book.undo().unwrap(),
                Step::Redo => book.redo().unwrap(),
                Step::Save | Step::Reopen => {
                    prop_assert_eq!(save(&book, &path), []);
                    assert_charts_and_formats(&path);
                    let again = open_xlsx(&path).unwrap().workbook;
                    prop_assert_eq!(all_fills(&again), all_fills(&book));
                    if matches!(step, Step::Reopen) {
                        book = again;
                    }
                }
            }
        }
    }
}

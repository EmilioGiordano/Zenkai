// Spec: renaming, adding, copying, moving or deleting a sheet keeps the charts, links, tables,
// pivot sources and everything else the file holds of the others, and gives each the new name, in
// the next save, after an undo and in any path.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use proptest::prelude::*;
use rust_xlsxwriter::{
    Chart, ChartType, ConditionalFormatFormula, DataValidation, Format, Formula, Note, Shape,
    Sparkline, Table, TableColumn, Workbook as Source,
};
use zenkai_engine::{
    Engine, EngineError, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx, open_xlsx_with,
    save_xlsx,
};
use zenkai_types::{CellPos, ColIdx, Range, RowIdx, SheetId, SheetVisibility};

const NAMES: [&str; 3] = ["Data", "Plots", "Q&A's"];
const DATA: SheetId = SheetId(0);
const PLOTS: SheetId = SheetId(1);

const PIVOT_CACHE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<pivotCacheDefinition xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" recordCount="0"><cacheSource type="worksheet"><worksheetSource ref="A1:B4" sheet="Data"/></cacheSource><cacheFields count="0"/></pivotCacheDefinition>"#;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

type Parts = BTreeMap<String, String>;

fn pos(a1: &str) -> CellPos {
    CellPos::parse_a1(a1).unwrap()
}

fn parts(path: &Path) -> Parts {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut content = String::new();
            entry.read_to_string(&mut content).unwrap();
            (entry.name().to_string(), content)
        })
        .collect()
}

fn write_parts(path: &Path, parts: &Parts) {
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in parts {
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(content.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
}

fn edit_part(path: &Path, name: &str, from: &str, to: &str) {
    let mut held = parts(path);
    let part = held.get_mut(name).unwrap();
    assert!(part.contains(from), "{name}: {part}");
    *part = part.replacen(from, to, 1);
    write_parts(path, &held);
}

// Sheet `Data` with a table, `Plots` with all that reads the others, and `Q&A's`.
fn source(dir: &Path) -> PathBuf {
    let path = dir.join("source.xlsx");
    let mut book = Source::new();
    let data = book.add_worksheet().set_name(NAMES[0]).unwrap();
    for row in 1..4u32 {
        data.write_number(row, 0, f64::from(row)).unwrap();
    }
    let columns = [
        TableColumn::new().set_header("Item"),
        TableColumn::new()
            .set_header("Total")
            .set_formula("[@Item]*'Q&A''s'!$A$1"),
    ];
    data.add_table(
        0,
        0,
        3,
        1,
        &Table::new().set_name("Sales").set_columns(&columns),
    )
    .unwrap();
    let plots = book.add_worksheet().set_name(NAMES[1]).unwrap();
    plots.write_number(0, 0, 7.0).unwrap();
    plots
        .write_formula(1, 0, Formula::new("=Data!A2+'Q&A''s'!A1").set_result("6"))
        .unwrap();
    plots.write_url(2, 0, "internal:Data!A1").unwrap();
    plots
        .write_url(3, 0, "https://example.com/#Data!A1")
        .unwrap();
    plots.insert_note(4, 0, &Note::new("Data!A1")).unwrap();
    let list = DataValidation::new().allow_list_formula(Formula::new("=Data!$A$2:$A$4"));
    plots.add_data_validation(5, 0, 5, 0, &list).unwrap();
    let line = Sparkline::new().set_range("Data!A2:A4");
    plots.add_sparkline(6, 0, &line).unwrap();
    let mut chart = Chart::new(ChartType::Column);
    for (values, name) in [
        (("Data", 1, 0, 3, 0), "Data!$B$1"),
        (("Q&A's", 0, 0, 1, 0), "Plots!$A$1"),
    ] {
        chart.add_series().set_values(values).set_name(name);
    }
    plots.insert_chart(8, 4, &chart).unwrap();
    let shape = Shape::textbox().set_text_link("=Data!$A$2");
    plots.insert_shape(20, 4, &shape).unwrap();
    let questions = book.add_worksheet().set_name(NAMES[2]).unwrap();
    for row in 0..2u32 {
        questions.write_number(row, 0, 5.0).unwrap();
    }
    book.define_name("Items", "=Data!$A$2:$A$4").unwrap();
    for (index, name) in NAMES.into_iter().enumerate() {
        let sheet = book.worksheet_from_index(index).unwrap();
        sheet.write_number(0, 25, index as f64).unwrap();
        // An edit of the first rows leaves most of the sheet, so a save copies around them.
        for row in [500, 1000, 1500] {
            sheet.write_number(row, 25, 1.0).unwrap();
        }
        sheet
            .write_formula(
                0,
                2,
                Formula::new("=Mine+1").set_result((index + 1).to_string()),
            )
            .unwrap();
        let mine = format!("'{}'", name.replace('\'', "''"));
        book.define_name(format!("{mine}!Mine"), &format!("={mine}!$Z$1"))
            .unwrap();
    }
    book.save(&path).unwrap();

    let mut held = parts(&path);
    held.insert(
        "xl/pivotCache/pivotCacheDefinition1.xml".into(),
        PIVOT_CACHE.into(),
    );
    write_parts(&path, &held);
    edit_part(
        &path,
        "[Content_Types].xml",
        "</Types>",
        r#"<Override PartName="/xl/pivotCache/pivotCacheDefinition1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.pivotCacheDefinition+xml"/></Types>"#,
    );
    edit_part(
        &path,
        "xl/_rels/workbook.xml.rels",
        "</Relationships>",
        r#"<Relationship Id="rIdPivot" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/pivotCacheDefinition" Target="pivotCache/pivotCacheDefinition1.xml"/></Relationships>"#,
    );
    let drawing_rels = "xl/drawings/_rels/drawing1.xml.rels";
    edit_part(
        &path,
        drawing_rels,
        "</Relationships>",
        r##"<Relationship Id="rIdLink" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="#Data!A1"/></Relationships>"##,
    );
    path
}

fn open(path: &Path) -> Workbook {
    open_xlsx(path).unwrap().workbook
}

// Saves, and answers what the save said it drops.
fn save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    let dropped = snapshot.dropped().to_vec();
    save_xlsx(snapshot).unwrap();
    dropped
}

fn unescaped(text: &str) -> String {
    text.replace("&apos;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

// What a save must keep of a part: a worksheet without its rows, which the model writes, and
// without the mark of a selected tab, which `assert_one_tab_is_active` checks.
fn around_rows(part: &str) -> String {
    let part = part
        .replace(" tabSelected=\"1\"", "")
        .replace(" tabSelected=\"0\"", "");
    match (part.find("<sheetData"), part.find("</sheetData>")) {
        (Some(start), Some(end)) => format!("{}{}", &part[..start], &part[end..]),
        _ => part,
    }
}

fn quoted(name: &str) -> String {
    let plain = name.chars().all(char::is_alphanumeric);
    match plain && !name.ends_with(|c: char| c.is_ascii_digit()) {
        true => name.to_string(),
        false => format!("'{}'", name.replace('\'', "''")),
    }
}

// As a target of a relationship holds it.
fn percent_coded(name: &str) -> String {
    name.replace(' ', "%20")
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace('"', "%22")
}

// `part` of the source as it must be once its sheets are called `names`.
fn expected(part: &str, names: [&str; 3]) -> String {
    let mut text = unescaped(&around_rows(part))
        .replace("display=\"Data!", "display=\"\u{1}")
        .replace(".com/#Data!", ".com/#\u{1}")
        // The end of the web address of its relationship, which names no sheet of the workbook.
        .replace(
            "r:id=\"rId1\" location=\"Data!",
            "r:id=\"rId1\" location=\"\u{1}",
        );
    for (index, old) in NAMES.iter().enumerate() {
        text = text
            .replace(&format!("#{old}!"), &format!("#\u{2}{index}"))
            .replace(&format!("{}!", quoted(old)), &format!("\u{3}{index}"))
            .replace(
                &format!("sheet=\"{old}\""),
                &format!("sheet=\"\u{4}{index}\""),
            );
    }
    for (index, new) in names.iter().enumerate() {
        text = text
            .replace(
                &format!("\u{2}{index}"),
                &format!("{}!", percent_coded(&quoted(new))),
            )
            .replace(&format!("\u{3}{index}"), &format!("{}!", quoted(new)))
            .replace(&format!("\u{4}{index}"), new);
    }
    text.replace('\u{1}', "Data!")
}

const PARTS_OF_THE_MODEL: [&str; 6] = [
    "xl/workbook.xml",
    "xl/sharedStrings.xml",
    "xl/styles.xml",
    "xl/calcChain.xml",
    "docProps/app.xml",
    "docProps/core.xml",
];

// A new sheet adds to them.
const LISTS_OF_PARTS: [&str; 2] = ["[Content_Types].xml", "xl/_rels/workbook.xml.rels"];

fn assert_relationships_resolve(parts: &Parts) {
    for (name, part) in parts.iter().filter(|(name, _)| name.ends_with(".rels")) {
        let (folder, _) = name.split_once("_rels/").unwrap();
        let document = roxmltree::Document::parse(part).unwrap();
        for target in document
            .descendants()
            .filter(|node| node.attribute("TargetMode") != Some("External"))
            .filter_map(|node| node.attribute("Target"))
            .filter(|target| !target.starts_with('#'))
        {
            let mut path: Vec<&str> = match target.strip_prefix('/') {
                Some(_) => Vec::new(),
                None => folder.split_terminator('/').collect(),
            };
            for segment in target.trim_start_matches('/').split('/') {
                match segment {
                    ".." => drop(path.pop()),
                    segment => path.push(segment),
                }
            }
            assert!(parts.contains_key(&path.join("/")), "{name}: {target}");
        }
    }
}

fn assert_follows(source: &Parts, saved: &Path, names: [&str; 3]) {
    assert_parts_follow(source, saved, names);
    assert!(!parts(saved)["docProps/app.xml"].contains("TitlesOfParts"));
}

fn assert_follows_with_titles(source: &Parts, saved: &Path) {
    assert_parts_follow(source, saved, NAMES);
    assert!(parts(saved)["docProps/app.xml"].contains("TitlesOfParts"));
}

fn assert_parts_follow(source: &Parts, saved: &Path, names: [&str; 3]) {
    let saved = parts(saved);
    for name in saved.keys().filter(|name| !source.contains_key(*name)) {
        assert!(name.starts_with("xl/worksheets/sheet"), "{name}");
    }
    assert_relationships_resolve(&saved);
    for (name, part) in source {
        if PARTS_OF_THE_MODEL.contains(&name.as_str()) || name.starts_with("xl/comments") {
            continue;
        }
        let written = unescaped(&around_rows(&saved[name]));
        if LISTS_OF_PARTS.contains(&name.as_str()) {
            let lost = part.split('<').find(|piece| !written.contains(*piece));
            assert_eq!(lost, None, "{name}: {written}");
            continue;
        }
        assert_eq!(written, expected(part, names), "{name}");
    }
    for part in saved.values() {
        roxmltree::Document::parse(part).unwrap();
    }
}

fn names_of(book: &Workbook) -> Vec<String> {
    book.sheets().into_iter().map(|sheet| sheet.name).collect()
}

// The names the sheets of the source have now, wherever they are.
fn names_of_the_source(book: &Workbook) -> [String; 3] {
    let names = names_of(book);
    [0, 1, 2].map(|index: usize| {
        let at = (0..names.len())
            .find(|&at| book.input(SheetId(at as u32), pos("Z1")) == index.to_string());
        names[at.unwrap()].clone()
    })
}

// The place of the sheet the file opens on, which has to be visible, and whether each of its
// sheets has its tab selected.
fn tabs(saved: &Path) -> (usize, Vec<bool>) {
    let parts = parts(saved);
    let workbook = roxmltree::Document::parse(&parts["xl/workbook.xml"]).unwrap();
    let named = |name: &str| {
        let nodes = workbook
            .descendants()
            .filter(|node| node.has_tag_name((MAIN, name)));
        nodes.collect::<Vec<_>>()
    };
    let active = named("workbookView")[0]
        .attribute("activeTab")
        .unwrap_or("0");
    let active: usize = active.parse().unwrap();
    let state = named("sheet")[active].attribute("state");
    assert!(matches!(state, None | Some("visible")), "{state:?}");
    let relationships = roxmltree::Document::parse(&parts["xl/_rels/workbook.xml.rels"]).unwrap();
    let selected = named("sheet").into_iter().map(|sheet| {
        let id = sheet.attribute((RELATIONSHIPS, "id"));
        let relationship = relationships
            .descendants()
            .find(|node| node.attribute("Id") == id && id.is_some());
        let target = relationship.unwrap().attribute("Target").unwrap();
        let part = &parts[&format!("xl/{}", target.trim_start_matches("/xl/"))];
        part.contains("tabSelected=\"1\"")
    });
    (active, selected.collect())
}

// Excel edits all the selected sheets at once.
fn assert_one_tab_is_active(saved: &Path) {
    let (active, tabs) = tabs(saved);
    for (index, is_selected) in tabs.into_iter().enumerate() {
        assert_eq!(is_selected, index == active, "{index}");
    }
}

fn visibilities(book: &Workbook) -> Vec<SheetVisibility> {
    let sheets = book.sheets().into_iter();
    sheets.map(|sheet| sheet.visibility).collect()
}

fn assert_same_model(book: &Workbook, saved: &Path) {
    let reopened = open(saved);
    assert_eq!(names_of(&reopened), names_of(book));
    assert_eq!(visibilities(&reopened), visibilities(book));
    assert_one_tab_is_active(saved);
    for sheet in (0..names_of(book).len() as u32).map(SheetId) {
        for at in ["A1", "A2", "A3", "B2", "B4", "C1"].map(pos) {
            assert_eq!(reopened.input(sheet, at), book.input(sheet, at));
            assert_eq!(reopened.cell(sheet, at).text, book.cell(sheet, at).text);
        }
    }
}

#[test]
fn every_part_that_names_a_renamed_sheet_follows_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let held = parts(&path);
    for new in ["Sales", "R&D <'x'> \"y\"", "Año 2024", "data", "A1"] {
        let mut book = open(&path);
        book.rename_sheet(DATA, new).unwrap();
        let saved = dir.path().join("renamed.xlsx");
        assert_eq!(save(&book, &saved), [], "{new}");
        assert_follows(&held, &saved, [new, NAMES[1], NAMES[2]]);
        assert_same_model(&book, &saved);
        let workbook = &parts(&saved)["xl/workbook.xml"];
        let document = roxmltree::Document::parse(workbook).unwrap();
        let items = document
            .descendants()
            .find(|node| node.attribute("name") == Some("Items"))
            .unwrap();
        assert_eq!(items.text().unwrap(), format!("{}!$A$2:$A$4", quoted(new)));
    }
}

// `Reader`, whose only row reads `Data`, with a sparkline.
fn small_reader(dir: &Path) -> PathBuf {
    let path = dir.join("small.xlsx");
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    data.write_number(0, 0, 4.0).unwrap();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    let formula = Formula::new("=Data!A1*2").set_result("8");
    reader.write_formula(0, 0, formula).unwrap();
    let line = Sparkline::new().set_range("Data!A1:A3");
    reader.add_sparkline(0, 1, &line).unwrap();
    source.save(&path).unwrap();
    path
}

#[test]
fn a_sheet_whose_every_row_reads_the_renamed_one_keeps_its_sparklines() {
    let dir = tempfile::tempdir().unwrap();
    let path = small_reader(dir.path());
    let mut book = open(&path);
    book.rename_sheet(DATA, "New data").unwrap();
    assert_eq!(save(&book, &path), []);
    let written = unescaped(&parts(&path)["xl/worksheets/sheet2.xml"]);
    assert!(written.contains("<f>'New data'!A1*2</f>"), "{written}");
    assert!(
        written.contains("<xm:f>'New data'!A1:A3</xm:f>"),
        "{written}"
    );
    assert_same_model(&book, &path);
}

// Only a save that copies around the rows keeps it.
const COPIED: &str = "<!-- as the file has it -->";

// Every row of `Reader` reads `Data`, and the file holds `value` for each of them.
fn all_rows_read_data(path: &Path, value: &str, add: impl Fn(&mut rust_xlsxwriter::Worksheet)) {
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    data.write_number(0, 0, 4.0).unwrap();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    for row in 0..40 {
        let formula = Formula::new("=Data!$A$1*2").set_result(value);
        reader.write_formula(row, 0, formula).unwrap();
    }
    let mut chart = Chart::new(ChartType::Line);
    chart.add_series().set_values("Data!$A$1:$A$3");
    reader.insert_chart(2, 4, &chart).unwrap();
    reader.insert_note(4, 1, &Note::new("a note")).unwrap();
    let list = DataValidation::new().allow_list_formula(Formula::new("=Data!$A$1:$A$3"));
    reader.add_data_validation(5, 1, 5, 1, &list).unwrap();
    reader.write_url(6, 1, "internal:Data!A1").unwrap();
    add(reader);
    source.save(path).unwrap();
    edit_part(
        path,
        "xl/worksheets/sheet2.xml",
        "</sheetData>",
        &format!("</sheetData>{COPIED}"),
    );
}

#[test]
fn a_sheet_with_every_row_changed_is_written_whole_unless_it_loses_something() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("every-row.xlsx");
    let line = Sparkline::new().set_range("Data!A1:A3");
    let edits: [fn(&mut Workbook); 2] = [
        |book| book.rename_sheet(DATA, "New data").unwrap(),
        |book| book.move_sheet(DATA, 1).unwrap(),
    ];
    for edit in edits {
        for has_sparkline in [false, true] {
            all_rows_read_data(&path, "8", |reader| {
                if has_sparkline {
                    reader.add_sparkline(7, 1, &line).unwrap();
                }
            });
            let mut book = open(&path);
            edit(&mut book);
            assert_eq!(save(&book, &path), []);
            let sheet = &parts(&path)["xl/worksheets/sheet2.xml"];
            assert_eq!(sheet.contains(COPIED), has_sparkline, "{sheet}");
            assert_eq!(sheet.contains("sparkline>"), has_sparkline, "{sheet}");
            assert_same_model(&book, &path);
        }
    }
}

// openpyxl writes no values, so the first save finds every row changed.
#[test]
fn a_renamed_sheet_is_written_whole_when_the_file_lacks_its_values() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("values.xlsx");
    for (value, is_copied) in [("8", true), ("", false)] {
        all_rows_read_data(&path, value, |_| {});
        let mut book = open(&path);
        book.rename_sheet(SheetId(1), "Totals").unwrap();
        assert_eq!(save(&book, &path), []);
        let sheet = &parts(&path)["xl/worksheets/sheet2.xml"];
        assert_eq!(sheet.contains(COPIED), is_copied, "{sheet}");
        assert_eq!(sheet.matches("<v>8</v>").count(), 40, "{sheet}");
        assert_same_model(&book, &path);
    }
}

#[test]
fn a_rename_leaves_an_error_only_the_file_holds_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("field.xlsx");
    all_rows_read_data(&path, "8", |reader| {
        reader.write_number(500, 0, 7.0).unwrap();
    });
    let field = r##"<c r="A501" t="e"><v>#FIELD!</v></c>"##;
    let part = "xl/worksheets/sheet2.xml";
    edit_part(&path, part, r#"<c r="A501"><v>7</v></c>"#, field);
    let mut book = open(&path);
    book.rename_sheet(DATA, "New data").unwrap();
    assert_eq!(save(&book, &path), []);
    let sheet = unescaped(&parts(&path)[part]);
    assert!(sheet.contains(field), "{sheet}");
    assert_eq!(sheet.matches("'New data'!$A$1*2").count(), 40, "{sheet}");
}

// The deletion takes one table out of the file, and its undo does not bring it back there.
#[test]
fn a_rename_does_not_tell_again_of_a_table_the_file_lost_before() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tables.xlsx");
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    data.write_number(0, 0, 4.0).unwrap();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    for row in 0..40 {
        let formula = Formula::new("=Data!$A$1*2").set_result("8");
        reader.write_formula(row, 0, formula).unwrap();
    }
    for (first, name) in [(2, "First"), (10, "Second")] {
        let table = Table::new().set_name(name);
        reader.add_table(first, 3, first + 3, 4, &table).unwrap();
    }
    source.save(&path).unwrap();
    let mut book = open(&path);
    let reader = SheetId(1);
    book.delete_rows(reader, RowIdx::clamped(2), 4).unwrap();
    save(&book, &path);
    book.undo().unwrap();
    assert_eq!(save(&book, &path), [Unsupported::Tables]);
    book.rename_sheet(DATA, "New data").unwrap();
    assert_eq!(save(&book, &path), []);
    let sheet = unescaped(&parts(&path)["xl/worksheets/sheet2.xml"]);
    assert_eq!(sheet.matches("'New data'!$A$1*2").count(), 40, "{sheet}");
    assert_eq!(sheet.matches("<tablePart ").count(), 1, "{sheet}");
    assert_relationships_resolve(&parts(&path));
}

#[test]
fn an_ordinary_edit_of_every_row_writes_the_sheet_whole_and_says_what_it_loses() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edited.xlsx");
    let line = Sparkline::new().set_range("Data!A1:A3");
    all_rows_read_data(&path, "8", |reader| {
        reader.add_sparkline(7, 1, &line).unwrap();
    });
    let mut book = open(&path);
    book.set_input(DATA, pos("A1"), "9").unwrap();
    assert_eq!(save(&book, &path), [Unsupported::Sparklines]);
    let sheet = &parts(&path)["xl/worksheets/sheet2.xml"];
    assert!(!sheet.contains(COPIED), "{sheet}");
}

#[test]
fn a_sheet_written_whole_by_a_rename_keeps_what_hangs_from_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hangs.xlsx");
    all_rows_read_data(&path, "8", |_| {});
    let held = parts(&path);
    let mut book = open(&path);
    book.rename_sheet(DATA, "New data").unwrap();
    assert_eq!(save(&book, &path), []);
    let saved = parts(&path);
    let sheet = unescaped(&saved["xl/worksheets/sheet2.xml"]);
    assert!(!sheet.contains(COPIED), "{sheet}");
    for written in [
        "<f>'New data'!$A$1*2</f>",
        "<formula1>'New data'!$A$1:$A$3</formula1>",
        "location=\"'New data'!A1\"",
        "<drawing ",
        "<legacyDrawing ",
    ] {
        assert!(sheet.contains(written), "{written} in {sheet}");
    }
    let chart = unescaped(&saved["xl/charts/chart1.xml"]);
    assert!(chart.contains("'New data'!$A$1:$A$3"), "{chart}");
    for part in [
        "xl/comments1.xml",
        "xl/drawings/vmlDrawing1.vml",
        "xl/drawings/drawing1.xml",
        "xl/worksheets/_rels/sheet2.xml.rels",
    ] {
        assert_eq!(saved[part], held[part], "{part}");
    }
    assert_relationships_resolve(&saved);
    assert_same_model(&book, &path);
    // What it wrote is the file the next save copies from.
    book.undo().unwrap();
    assert_eq!(save(&book, &path), []);
    let chart = parts(&path)["xl/charts/chart1.xml"].clone();
    assert!(
        chart.contains("Data!$A$1:$A$3") && !chart.contains("New data"),
        "{chart}"
    );
}

#[test]
fn an_undone_rename_gives_the_names_back_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let held = parts(&path);
    let mut book = open(&path);
    book.rename_sheet(DATA, "My data").unwrap();
    assert_eq!(save(&book, &path), []);
    book.undo().unwrap();
    assert_eq!(save(&book, &path), []);
    assert_follows(&held, &path, NAMES);
    book.redo().unwrap();
    book.set_input(PLOTS, pos("A1"), "8").unwrap();
    let copy = dir.path().join("copy.xlsx");
    assert_eq!(save(&book, &copy), []);
    assert_follows(&held, &copy, ["My data", NAMES[1], NAMES[2]]);
    assert_same_model(&book, &copy);
}

#[test]
fn sheets_that_swap_their_names_are_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let held = parts(&path);
    let mut book = open(&path);
    book.rename_sheet(DATA, "Other").unwrap();
    book.rename_sheet(PLOTS, "Data").unwrap();
    book.rename_sheet(DATA, "Plots").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_follows(&held, &path, ["Plots", "Data", NAMES[2]]);
    assert_same_model(&book, &path);
}

// Nothing is guessed: the save says it cannot, and the next one writes everything and warns.
#[test]
fn a_reference_that_cannot_be_read_leaves_the_rename_to_a_whole_save() {
    for (part, from, to) in [
        ("xl/charts/chart1.xml", "Data!$B$1", "Data:Plots!$B$1"),
        ("xl/drawings/drawing1.xml", "textlink=", "unknown="),
        ("xl/workbook.xml", "Data!$A$2:$A$4", "SUM(total:Data!$A$2)"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path());
        edit_part(&path, part, from, to);
        let before = std::fs::read(&path).unwrap();
        let mut book = open(&path);
        book.set_input(SheetId(2), pos("A2"), "6").unwrap();
        let copy = dir.path().join("copy.xlsx");
        assert_eq!(save(&book, &copy), [], "{part}");
        std::fs::write(&path, &before).unwrap();

        let mut book = open(&path);
        book.rename_sheet(DATA, "Sales").unwrap();
        let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
        let refused = save_xlsx(snapshot);
        assert!(
            matches!(refused, Err(EngineError::SheetListNotCopied { .. })),
            "{part}: {refused:?}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let dropped = save(&book, &path);
        assert!(dropped.contains(&Unsupported::Charts), "{dropped:?}");
        assert_eq!(names_of(&open(&path))[0], "Sales");
    }
}

// The model does not hold these, so a save that copies them would leave an end that Excel leaves
// out. The other moves keep every part.
#[test]
fn a_part_that_reads_sheets_whose_ends_pass_leaves_the_move_to_a_whole_save() {
    for (part, from, to) in [
        ("xl/charts/chart1.xml", "Data!$B$1", "Data:Plots!$B$1"),
        ("xl/worksheets/sheet2.xml", "Data!A2:A4", "Data:Plots!A2:A4"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path());
        edit_part(&path, part, from, to);
        let before = std::fs::read(&path).unwrap();
        let mut book = open(&path);
        book.move_sheet(SheetId(2), 1).unwrap();
        let copy = dir.path().join("copy.xlsx");
        assert_eq!(save(&book, &copy), [], "{part}");
        assert!(parts(&copy)[part].contains(to), "{part}");

        std::fs::write(&path, &before).unwrap();
        let mut book = open(&path);
        // A save that copies the part leaves it reading them.
        book.set_input(PLOTS, pos("A1"), "8").unwrap();
        assert_eq!(save(&book, &path), [], "{part}");
        let before = std::fs::read(&path).unwrap();
        book.move_sheet(DATA, 1).unwrap();
        let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
        let refused = save_xlsx(snapshot);
        assert!(
            matches!(refused, Err(EngineError::SheetListNotCopied { .. })),
            "{part}: {refused:?}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let dropped = save(&book, &path);
        assert!(dropped.contains(&Unsupported::Charts), "{dropped:?}");
        assert_eq!(names_of(&open(&path))[..2], ["Plots", "Data"]);
    }
}

// The quote left open keeps the validation from being read, so every save leaves it as it was.
#[test]
fn a_sheet_written_whole_is_still_looked_at_when_sheets_pass() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    edit_part(
        &path,
        "xl/worksheets/sheet2.xml",
        "<formula1>Data!$A$2:$A$4",
        "<formula1>Data:Plots!$A$2:$A$4&amp;\"",
    );
    let mut book = open(&path);
    for _ in 0..2 {
        book.move_sheet(SheetId(0), 1).unwrap();
        let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
        let refused = save_xlsx(snapshot);
        assert!(
            matches!(refused, Err(EngineError::SheetListNotCopied { .. })),
            "{refused:?}"
        );
        // This one writes everything.
        save(&book, &path);
    }
}

// Excel refuses these when typed, and a file can hold them.
#[test]
fn a_validation_and_a_rule_over_several_sheets_leave_out_an_end_that_is_gone() {
    type Change = fn(&mut Workbook) -> Result<(), EngineError>;
    let changes: [(Change, &str); 3] = [
        (|book| book.move_sheet(DATA, 2), "'Plots:Q&A''s'"),
        (|book| book.delete_sheet(DATA), "'Plots:Q&A''s'"),
        (|book| book.delete_sheet(SheetId(2)), "Data:Plots"),
    ];
    for (change, left) in changes {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path());
        let before = "'Data:Q&amp;A''s'!$A$2:$A$4";
        edit_part(
            &path,
            "xl/worksheets/sheet2.xml",
            "<formula1>Data!$A$2:$A$4",
            &format!("<formula1>{before}"),
        );
        let rule = format!(
            r#"<conditionalFormatting sqref="B1"><cfRule type="expression" priority="9"><formula>SUM({before})&gt;1</formula></cfRule></conditionalFormatting><dataValidations"#
        );
        edit_part(&path, "xl/worksheets/sheet2.xml", "<dataValidations", &rule);
        let mut book = open(&path);
        // Only one sheet has a validation, and a whole save numbers the parts again.
        let sheet_of = |path: &Path| {
            let mut held = parts(path).into_values();
            unescaped(&held.find(|part| part.contains("<formula1>")).unwrap())
        };
        let assert_reads = |sheet: &str, sheets: &str| {
            let validation = format!("<formula1>{sheets}!$A$2:$A$4</formula1>");
            assert!(sheet.contains(&validation), "{validation}: {sheet}");
            let rule = format!("<formula>SUM({sheets}!$A$2:$A$4)>1</formula>");
            assert!(sheet.contains(&rule), "{rule}: {sheet}");
        };
        let copy = dir.path().join("copy.xlsx");
        // What a save cannot copy the next one writes from the model.
        let save_copy = |book: &Workbook, path: &Path| {
            let save = || save_xlsx(book.save_snapshot(path, SaveTarget::Copy).unwrap());
            save().or_else(|_| save()).or_else(|_| save()).unwrap();
        };
        change(&mut book).unwrap();
        save_copy(&book, &copy);
        assert_reads(&sheet_of(&copy), left);
        book.undo().unwrap();
        save_copy(&book, &copy);
        assert_reads(&sheet_of(&copy), "'Data:Q&A''s'");
        book.redo().unwrap();
        save_copy(&book, &copy);
        assert_reads(&sheet_of(&copy), left);
    }
}

#[test]
fn a_sheet_no_uncertain_reference_names_can_be_renamed() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    edit_part(
        &path,
        "xl/charts/chart1.xml",
        "Data!$B$1",
        "Data:Plots!$B$1",
    );
    let mut book = open(&path);
    book.rename_sheet(SheetId(2), "Answers").unwrap();
    assert_eq!(save(&book, &path), []);
}

// A conditional format lives in the model, so its sheet is written whole, with its chart.
#[test]
fn a_conditional_format_follows_and_the_chart_of_its_sheet_stays() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rules.xlsx");
    let mut source = Source::new();
    source.add_worksheet().set_name("Data").unwrap();
    let plots = source.add_worksheet().set_name("Plots").unwrap();
    let rule = ConditionalFormatFormula::new()
        .set_rule("=Data!$A$1>0")
        .set_format(Format::new().set_bold());
    plots.add_conditional_format(0, 0, 2, 0, &rule).unwrap();
    plots.write_url(2, 0, "internal:Data!A1").unwrap();
    let mut chart = Chart::new(ChartType::Line);
    chart.add_series().set_values("Data!$A$1:$A$3");
    plots.insert_chart(1, 1, &chart).unwrap();
    source.save(&path).unwrap();

    let mut book = open(&path);
    book.rename_sheet(DATA, "New one").unwrap();
    assert_eq!(save(&book, &path), []);
    let held = parts(&path);
    let sheet = unescaped(&held["xl/worksheets/sheet2.xml"]);
    assert!(
        sheet.contains("<formula>'New one'!$A$1>0</formula>"),
        "{sheet}"
    );
    assert!(sheet.contains("location=\"'New one'!A1\""), "{sheet}");
    assert!(sheet.contains("<drawing"), "{sheet}");
    assert!(unescaped(&held["xl/charts/chart1.xml"]).contains("<c:f>'New one'!$A$1:$A$3</c:f>"));

    book.undo().unwrap();
    assert_eq!(save(&book, &path), []);
    let sheet = &parts(&path)["xl/worksheets/sheet2.xml"];
    assert!(sheet.contains("location=\"Data!A1\""), "{sheet}");
}

// The table lost its part, and SUBTOTAL then took in the rows its filter still hid.
#[test]
fn a_filtered_table_keeps_its_filter_and_its_subtotal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("filtered.xlsx");
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    data.write_string(0, 0, "Item").unwrap();
    for row in 1..=6u32 {
        data.write_number(row, 0, f64::from(row)).unwrap();
    }
    for row in [2, 5] {
        data.set_row_hidden(row).unwrap();
    }
    let table = Table::new().set_name("Sales");
    data.add_table(0, 0, 6, 0, &table).unwrap();
    let total = Formula::new("=SUBTOTAL(9,A2:A7)").set_result("14");
    data.write_formula(9, 2, total).unwrap();
    source.save(&path).unwrap();
    edit_part(
        &path,
        "xl/tables/table1.xml",
        r#"<autoFilter ref="A1:A7"/>"#,
        r#"<autoFilter ref="A1:A7"><filterColumn colId="0"><filters><filter val="1"/><filter val="3"/><filter val="4"/><filter val="6"/></filters></filterColumn></autoFilter>"#,
    );
    let mut book = open(&path);
    book.rename_sheet(DATA, "Sold").unwrap();
    assert_eq!(save(&book, &path), []);
    assert!(parts(&path)["xl/tables/table1.xml"].contains("<filterColumn"));
    let mut reopened = open(&path);
    reopened.set_input(DATA, pos("A2"), "11").unwrap();
    assert_eq!(reopened.cell(DATA, pos("C10")).text, "24");
}

#[test]
fn an_undone_deletion_leaves_the_tables_with_their_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let held = parts(&path);
    let mut book = open(&path);
    book.delete_sheet(DATA).unwrap();
    let added = book.add_sheet().unwrap();
    book.rename_sheet(added, "Data").unwrap();
    for _ in 0..3 {
        book.undo().unwrap();
    }
    book.set_input(SheetId(2), pos("A2"), "6").unwrap();
    assert_eq!(save(&book, &path), []);
    let tables = "xl/tables/table1.xml";
    assert_eq!(parts(&path)[tables], held[tables]);
    assert_same_model(&book, &path);
}

#[test]
fn a_formula_of_a_table_moves_with_the_rows_of_the_renamed_sheet_it_reads() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let mut book = open(&path);
    let formula = |path: &Path| {
        let table = parts(path)["xl/tables/table1.xml"].clone();
        let document = roxmltree::Document::parse(&table).unwrap();
        let formula = document
            .descendants()
            .find(|node| node.tag_name().name() == "calculatedColumnFormula");
        formula.unwrap().text().unwrap().to_string()
    };
    book.rename_sheet(SheetId(2), "Rates").unwrap();
    book.insert_rows(SheetId(2), RowIdx::clamped(0), 1).unwrap();
    save(&book, &path);
    assert!(formula(&path).ends_with("Rates!$A$2"), "{}", formula(&path));
    book.undo().unwrap();
    book.undo().unwrap();
    save(&book, &path);
    assert!(
        formula(&path).ends_with("'Q&A''s'!$A$1"),
        "{}",
        formula(&path)
    );
}

#[test]
fn a_hidden_sheet_keeps_every_part_and_opens_on_a_visible_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let held = parts(&path);
    let mut book = open(&path);
    for sheet in [DATA, PLOTS] {
        book.hide_sheet(sheet).unwrap();
        assert_eq!(save(&book, &path), []);
        assert_follows_with_titles(&held, &path);
        assert_same_model(&book, &path);
        let mut reopened = open(&path);
        reopened.set_input(sheet, pos("A2"), "11").unwrap();
        assert_eq!(save(&reopened, &dir.path().join("edited.xlsx")), []);
    }
    book.unhide_sheets(&[DATA, PLOTS]).unwrap();
    book.set_input(PLOTS, pos("A1"), "8").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_follows_with_titles(&held, &path);
    assert_same_model(&book, &path);
}

// Excel saves grouped sheets with several tabs selected, and other programs select none.
#[test]
fn hiding_a_sheet_never_leaves_one_grouped_that_was_not() {
    let cases: [(&str, &[usize], usize, u32); 8] = [
        ("0", &[0, 1], 1, 0),
        ("0", &[0, 1], 1, 2),
        ("0", &[0, 1], 0, 2),
        ("0", &[0, 1], 0, 1),
        ("2", &[], 0, 1),
        ("2", &[], 2, 0),
        ("1", &[0, 1, 2], 1, 0),
        ("7", &[0], 1, 2),
    ];
    for (active, selected, hidden, front) in cases {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path());
        let mut held = parts(&path);
        let workbook = held.get_mut("xl/workbook.xml").unwrap();
        *workbook = workbook.replace(
            "<workbookView ",
            &format!("<workbookView activeTab=\"{active}\" "),
        );
        for index in 0..NAMES.len() {
            let sheet = held
                .get_mut(&format!("xl/worksheets/sheet{}.xml", index + 1))
                .unwrap();
            *sheet = sheet.replace(" tabSelected=\"1\"", "");
            if selected.contains(&index) {
                *sheet = sheet.replace("<sheetView ", "<sheetView tabSelected=\"1\" ");
            }
        }
        write_parts(&path, &held);
        let case = format!("{active} {selected:?} {hidden} {front}");

        let mut book = open(&path);
        book.hide_sheet(SheetId(hidden as u32)).unwrap();
        book.select_sheet(SheetId(front));
        assert_eq!(save(&book, &path), [], "{case}");
        assert_follows_with_titles(&held, &path);
        let (opens_on, tabs) = tabs(&path);
        let stayed = active.parse::<usize>().unwrap();
        let expected = front as usize;
        assert_eq!(opens_on, expected, "{case}");
        let may_be_selected = |index: usize| {
            index == expected
                || (expected == stayed && index != hidden && selected.contains(&index))
        };
        for (index, is_selected) in tabs.into_iter().enumerate() {
            assert!(!is_selected || may_be_selected(index), "{case}: {index}");
        }
        book.set_input(SheetId(front), pos("A2"), "8").unwrap();
        assert_eq!(save(&book, &path), [], "{case}");
        assert_eq!(self::tabs(&path).0, expected, "{case}");
    }
}

#[test]
fn a_new_sheet_is_hidden_in_its_first_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let held = parts(&path);
    let mut book = open(&path);
    let added = book.add_sheet().unwrap();
    book.hide_sheet(added).unwrap();
    book.move_sheet(added, 0).unwrap();
    book.hide_sheet(SheetId(1)).unwrap();
    assert_eq!(save(&book, &path), []);
    assert_follows(&held, &path, NAMES);
    assert_same_model(&book, &path);
}

#[test]
fn a_new_sheet_joins_the_file_and_nothing_else_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let held = parts(&path);
    let mut book = open(&path);
    let added = book.add_sheet().unwrap();
    book.rename_sheet(added, "R&D <new>").unwrap();
    book.set_input(added, pos("A1"), "some text").unwrap();
    book.set_input(added, pos("A2"), "=Data!A2*3").unwrap();
    book.set_input(PLOTS, pos("A3"), "='R&D <new>'!A2").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_follows(&held, &path, NAMES);
    assert_same_model(&book, &path);

    let mut book = open(&path);
    book.set_input(added, pos("A2"), "=Data!A2*4").unwrap();
    book.rename_sheet(added, "Later").unwrap();
    book.add_sheet().unwrap();
    let copy = dir.path().join("copy.xlsx");
    assert_eq!(save(&book, &copy), []);
    assert_follows(&held, &copy, NAMES);
    assert_same_model(&book, &copy);
    assert_eq!(names_of(&book).len(), 5);
}

#[test]
fn an_undone_new_sheet_leaves_the_file_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let before = std::fs::read(&path).unwrap();
    let mut book = open(&path);
    book.add_sheet().unwrap();
    book.undo().unwrap();
    // The undo leaves the last sheet on screen, which a save puts in front.
    book.select_sheet(DATA);
    assert_eq!(save(&book, &path), []);
    let held = parts(&path);
    std::fs::write(&path, before).unwrap();
    assert_eq!(held, parts(&path));
}

// The model does not hold chart sheets, so it may give a new sheet the number of one.
#[test]
fn a_new_sheet_with_the_number_of_a_chart_sheet_is_left_to_a_whole_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chart_sheet.xlsx");
    let mut source = Source::new();
    source.add_worksheet().set_name("Data").unwrap();
    let mut chart = Chart::new(ChartType::Line);
    chart.add_series().set_values("Data!$A$1:$A$3");
    let shown = source.add_chartsheet().set_name("Chart1").unwrap();
    shown.insert_chart(0, 0, &chart).unwrap();
    source.save(&path).unwrap();
    let mut book = open(&path);
    assert_eq!(names_of(&book), ["Data"]);

    book.rename_sheet(DATA, "New").unwrap();
    assert_eq!(save(&book, &path), []);
    assert!(parts(&path)["xl/charts/chart1.xml"].contains("New!$A$1:$A$3"));

    book.rename_sheet(DATA, "Chart1").unwrap();
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    let refused = save_xlsx(snapshot);
    assert!(matches!(
        refused,
        Err(EngineError::SheetListNotCopied { .. })
    ));
    book.undo().unwrap();

    let mut book = open(&path);
    book.add_sheet().unwrap();
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    let refused = save_xlsx(snapshot);
    assert!(matches!(
        refused,
        Err(EngineError::SheetListNotCopied { .. })
    ));
    assert!(save(&book, &path).contains(&Unsupported::Charts));
    assert_eq!(names_of(&open(&path)).len(), 2);
}

#[test]
fn a_moved_sheet_takes_what_the_file_tells_by_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let held = parts(&path);
    let mut book = open(&path);
    book.move_sheet(DATA, 2).unwrap();
    assert_eq!(names_of(&book), ["Plots", "Q&A's", "Data"]);
    assert_eq!(save(&book, &path), []);
    assert_follows(&held, &path, NAMES);
    assert_same_model(&book, &path);
    assert!(parts(&path)["xl/workbook.xml"].contains(r#"activeTab="2""#));
    assert!(!parts(&path).contains_key("xl/calcChain.xml"));

    book.undo().unwrap();
    book.set_input(PLOTS, pos("A1"), "8").unwrap();
    let copy = dir.path().join("copy.xlsx");
    assert_eq!(save(&book, &copy), []);
    assert_follows(&held, &copy, NAMES);
    assert_same_model(&book, &copy);

    let mut book = open(&path);
    book.move_sheet(SheetId(2), 0).unwrap();
    book.rename_sheet(DATA, "Sales").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_follows(&held, &path, ["Sales", "Plots", "Q&A's"]);
    assert_same_model(&book, &path);
}

#[test]
fn a_workbook_part_that_wraps_a_view_in_a_sheet_leaves_the_move_to_a_whole_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let listed = "<sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"";
    edit_part(
        &path,
        "xl/workbook.xml",
        &format!("{listed}/>"),
        &format!("{listed}><workbookView activeTab=\"0\"/></sheet>"),
    );
    let mut book = open(&path);
    book.move_sheet(DATA, 2).unwrap();
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    let refused = save_xlsx(snapshot);
    assert!(
        matches!(refused, Err(EngineError::SheetListNotCopied { .. })),
        "{refused:?}"
    );
    assert!(save(&book, &path).contains(&Unsupported::Charts));
    assert_same_model(&book, &path);
}

#[test]
fn a_sheet_that_reads_a_moved_one_keeps_its_sparklines() {
    let dir = tempfile::tempdir().unwrap();
    let path = small_reader(dir.path());
    let held = parts(&path);
    let mut book = open(&path);
    book.move_sheet(DATA, 1).unwrap();
    assert_eq!(save(&book, &path), []);
    let sparklines = |parts: &Parts| {
        let sheet = &parts["xl/worksheets/sheet2.xml"];
        sheet[sheet.find("<extLst>").unwrap()..].to_string()
    };
    assert_eq!(sparklines(&parts(&path)), sparklines(&held));
    assert_same_model(&book, &path);

    book.undo().unwrap();
    book.set_input(PLOTS, pos("A2"), "8").unwrap();
    book.add_sheet().unwrap();
    book.undo().unwrap();
    assert_eq!(save(&book, &path), []);
    assert_eq!(sparklines(&parts(&path)), sparklines(&held));
    assert_same_model(&book, &path);
}

#[test]
fn the_filters_of_moved_sheets_keep_their_names() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("filters.xlsx");
    let mut source = Source::new();
    for (index, name) in ["One", "Two", "Three"].into_iter().enumerate() {
        let sheet = source.add_worksheet().set_name(name).unwrap();
        for row in 0..4 {
            sheet.write_number(row, 0, f64::from(row)).unwrap();
        }
        if index < 2 {
            sheet.autofilter(0, 0, 2 + index as u32, 0).unwrap();
        }
    }
    source.save(&path).unwrap();
    let mut book = open(&path);
    book.move_sheet(SheetId(0), 2).unwrap();
    assert_eq!(save(&book, &path), []);
    let names = |path: &Path| {
        let workbook = parts(path).remove("xl/workbook.xml").unwrap();
        let document = roxmltree::Document::parse(&workbook).unwrap();
        let mut names: Vec<(String, String)> = document
            .descendants()
            .filter(|node| node.has_tag_name("definedName"))
            .map(|node| {
                let place = node.attribute("localSheetId").unwrap().to_string();
                (place, node.text().unwrap().to_string())
            })
            .collect();
        names.sort();
        names
    };
    let named = |place: &str, area: &str| (place.to_string(), area.to_string());
    assert_eq!(
        names(&path),
        [named("0", "Two!$A$1:$A$4"), named("2", "One!$A$1:$A$3")]
    );

    let mut book = open(&path);
    book.toggle_auto_filter(SheetId(1), Range::parse_a1("A1:A2").unwrap())
        .unwrap();
    book.move_sheet(SheetId(1), 0).unwrap();
    assert_eq!(save(&book, &path), []);
    assert_eq!(names(&path).len(), 3);
    assert_eq!(names(&path)[0].0, "0");
    assert!(names(&path)[0].1.starts_with("Three!"));
    assert_eq!(names(&path)[1], named("1", "Two!$A$1:$A$4"));
    assert_eq!(names(&path)[2], named("2", "One!$A$1:$A$3"));
}

#[test]
fn a_copied_sheet_goes_next_to_its_source() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copied.xlsx");
    let mut source = Source::new();
    for name in ["One", "Two"] {
        let sheet = source.add_worksheet().set_name(name).unwrap();
        sheet.write_string(0, 0, name).unwrap();
        let mut chart = Chart::new(ChartType::Line);
        chart.add_series().set_values((name, 0, 0, 2, 0));
        sheet.insert_chart(2, 2, &chart).unwrap();
    }
    source.save(&path).unwrap();
    let held = parts(&path);
    let mut book = open(&path);
    book.duplicate_sheet(SheetId(0)).unwrap();
    // The copy does not get them, which only the save that writes it says.
    let not_copied = [Unsupported::Charts, Unsupported::Images];
    let elsewhere = dir.path().join("elsewhere.xlsx");
    assert_eq!(save(&book, &elsewhere), not_copied);
    book.undo().unwrap();
    book.add_sheet().unwrap();
    assert_eq!(save(&book, &elsewhere), []);
    book.undo().unwrap();
    book.duplicate_sheet(SheetId(0)).unwrap();
    book.undo().unwrap();
    book.redo().unwrap();
    assert_eq!(save(&book, &path), not_copied);
    book.set_input(SheetId(0), pos("A5"), "7").unwrap();
    assert_eq!(save(&book, &path), []);
    book.undo().unwrap();
    assert_eq!(save(&book, &path), []);
    let saved = parts(&path);
    assert_relationships_resolve(&saved);
    for name in [
        "xl/charts/chart1.xml",
        "xl/charts/chart2.xml",
        "xl/worksheets/sheet2.xml",
    ] {
        assert_eq!(saved[name], held[name], "{name}");
    }
    // The copy takes the id of the sheet added before it but not its part, which goes.
    let sheets: Vec<&String> = saved
        .keys()
        .filter(|name| name.starts_with("xl/worksheets/sheet"))
        .collect();
    let [_, _, copy] = sheets[..] else {
        panic!("{sheets:?}");
    };
    let copy = roxmltree::Document::parse(&saved[copy]).unwrap();
    assert!(!copy.descendants().any(|node| node.has_tag_name("drawing")));
    assert_same_model(&book, &path);
}

#[test]
fn a_copy_of_a_sheet_that_holds_only_cells_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copied.xlsx");
    let mut source = Source::new();
    source.add_worksheet().set_name("Data").unwrap();
    let plots = source.add_worksheet().set_name("Plots").unwrap();
    plots.write_string(0, 0, "text").unwrap();
    plots.write_url(2, 0, "internal:Data!A1").unwrap();
    plots.insert_note(4, 0, &Note::new("a note")).unwrap();
    let list = DataValidation::new().allow_list_formula(Formula::new("=Data!$A$2:$A$4"));
    plots.add_data_validation(5, 0, 5, 0, &list).unwrap();
    let line = Sparkline::new().set_range("Data!A2:A4");
    plots.add_sparkline(6, 0, &line).unwrap();
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values("Data!$A$1:$A$3");
    plots.insert_chart(8, 4, &chart).unwrap();
    source.save(&path).unwrap();
    let held = parts(&path);
    let mut book = open(&path);
    book.duplicate_sheet(DATA).unwrap();
    assert_eq!(save(&book, &path), []);
    let mut book = open(&path);
    book.duplicate_sheet(SheetId(2)).unwrap();
    let dropped = save(&book, &path);
    for part in ["xl/charts/chart1.xml", "xl/comments1.xml"] {
        assert_eq!(parts(&path)[part], held[part], "{part}");
    }
    for kind in [
        Unsupported::Charts,
        Unsupported::Images,
        Unsupported::Comments,
        Unsupported::Hyperlinks,
        Unsupported::Sparklines,
    ] {
        assert!(dropped.contains(&kind), "{kind:?}: {dropped:?}");
    }
    assert!(
        !dropped.contains(&Unsupported::DataValidation),
        "{dropped:?}"
    );
}

// The first save is refused, `book` in `path` stays, and the next ones end in a whole one.
fn assert_left_to_a_whole_save(book: &Workbook, path: &Path) -> Vec<Unsupported> {
    let before = std::fs::read(path).unwrap();
    let mut refusals = 0;
    loop {
        let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
        let dropped = snapshot.dropped().to_vec();
        match save_xlsx(snapshot) {
            Ok(()) => {
                assert!(refusals > 0);
                assert_same_model(book, path);
                return dropped;
            }
            Err(EngineError::RowsNotCopied { .. } | EngineError::SheetListNotCopied { .. }) => {
                refusals += 1;
                assert!(refusals < 5);
                assert_eq!(std::fs::read(path).unwrap(), before);
            }
            Err(error) => panic!("{error}"),
        }
    }
}

#[test]
fn a_table_that_cannot_follow_is_not_written_with_the_old_name_by_a_new_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let table = "xl/tables/table1.xml";
    let formula = parts(&path)[table].clone();
    let start = formula.find("<calculatedColumnFormula>").unwrap();
    let end = formula.find("</calculatedColumnFormula>").unwrap();
    let uncertain = "<calculatedColumnFormula>SUM(Plots:Other!$A$1)";
    edit_part(&path, table, &formula[start..end], uncertain);
    let mut book = open(&path);
    book.rename_sheet(PLOTS, "Shown").unwrap();
    book.insert_rows(DATA, RowIdx::clamped(2), 1).unwrap();
    let dropped = assert_left_to_a_whole_save(&book, &path);
    assert!(dropped.contains(&Unsupported::Tables), "{dropped:?}");
}

// The conditional format of the sheet makes a save write it from the model.
#[test]
fn a_link_that_cannot_follow_is_not_written_with_the_old_name_by_its_whole_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rules.xlsx");
    let mut source = Source::new();
    source.add_worksheet().set_name("Data").unwrap();
    let plots = source.add_worksheet().set_name("Plots").unwrap();
    let rule = ConditionalFormatFormula::new()
        .set_rule("=Data!$A$1>0")
        .set_format(Format::new().set_bold());
    plots.add_conditional_format(0, 0, 2, 0, &rule).unwrap();
    plots.write_url(2, 0, "internal:Data!B7").unwrap();
    source.save(&path).unwrap();
    let sheet = "xl/worksheets/sheet2.xml";
    edit_part(
        &path,
        sheet,
        "location=\"Data!B7",
        "location=\"Data:Plots!B7",
    );
    let mut book = open(&path);
    book.rename_sheet(DATA, "Sales").unwrap();
    let dropped = assert_left_to_a_whole_save(&book, &path);
    assert!(dropped.contains(&Unsupported::Hyperlinks), "{dropped:?}");
    assert!(!parts(&path)[sheet].contains("Data:Plots"));
}

// The rows of the sheet are copied around, and what follows them names the renamed sheet.
#[test]
fn a_copy_of_rows_that_a_rename_refuses_ends_in_a_whole_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = small_reader(dir.path());
    let sheet = "xl/worksheets/sheet2.xml";
    edit_part(&path, sheet, "<xm:f>Data!A1:A3", "<xm:f>Data:Reader!A1:A3");
    let mut book = open(&path);
    book.rename_sheet(DATA, "Sales").unwrap();
    book.set_input(PLOTS, pos("B4"), "5").unwrap();
    let dropped = assert_left_to_a_whole_save(&book, &path);
    assert_eq!(dropped, [Unsupported::Sparklines]);
}

#[test]
fn a_defined_name_the_model_does_not_follow_leaves_the_rename_to_a_whole_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    edit_part(
        &path,
        "xl/workbook.xml",
        "Data!$A$2:$A$4",
        "SUM(total:Data!$A$2)",
    );
    let mut book = open(&path);
    book.rename_sheet(SheetId(2), "Answers").unwrap();
    assert_eq!(save(&book, &path), []);
    book.rename_sheet(DATA, "Sales").unwrap();
    let dropped = assert_left_to_a_whole_save(&book, &path);
    assert!(dropped.contains(&Unsupported::Charts), "{dropped:?}");
}

#[test]
fn a_chart_that_names_a_sheet_with_a_symbol_and_no_quotes_follows_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let chart = "xl/charts/chart1.xml";
    edit_part(&path, "xl/workbook.xml", "name=\"Data\"", "name=\"Data😀\"");
    edit_part(&path, chart, "Data!$B$1", "Data😀!$B$1");
    edit_part(&path, chart, "Plots!$A$1", "Sales📈Plots!$A$1");
    let mut book = open(&path);
    book.rename_sheet(DATA, "New").unwrap();
    book.rename_sheet(PLOTS, "Shown").unwrap();
    assert_eq!(save(&book, &path), []);
    let chart = &parts(&path)[chart];
    assert!(chart.contains(">New!$B$1<"), "{chart}");
    assert!(chart.contains(">Sales📈Plots!$A$1<"), "{chart}");
}

// The model lists no chart sheets, and the name of a filter tells its sheet by its place.
#[test]
fn the_name_of_a_filter_beside_a_chart_sheet_leaves_the_rename_to_a_whole_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chart_sheet.xlsx");
    let mut source = Source::new();
    let mut chart = Chart::new(ChartType::Line);
    chart.add_series().set_values("Data!$A$1:$A$3");
    let shown = source.add_chartsheet().set_name("Chart1").unwrap();
    shown.insert_chart(0, 0, &chart).unwrap();
    let data = source.add_worksheet().set_name("Data").unwrap();
    for row in 0..4 {
        data.write_number(row, 0, f64::from(row)).unwrap();
    }
    data.autofilter(0, 0, 3, 0).unwrap();
    source.save(&path).unwrap();
    let mut book = open(&path);
    book.rename_sheet(DATA, "Sales").unwrap();
    let dropped = assert_left_to_a_whole_save(&book, &path);
    assert!(dropped.contains(&Unsupported::Charts), "{dropped:?}");
}

#[test]
fn a_comment_moves_with_its_cell_while_a_sheet_is_renamed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.xlsx");
    let mut source = Source::new();
    source.add_worksheet().set_name("Data").unwrap();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    let formula = Formula::new("=Data!A1+1").set_result("1");
    reader.write_formula(0, 0, formula).unwrap();
    reader.insert_note(4, 0, &Note::new("See Data!A1")).unwrap();
    source.save(&path).unwrap();
    let mut book = open(&path);
    book.rename_sheet(DATA, "Sales").unwrap();
    book.insert_rows(PLOTS, RowIdx::clamped(1), 2).unwrap();
    assert_eq!(save(&book, &path), []);
    let held = parts(&path);
    assert_relationships_resolve(&held);
    let comments = &held["xl/comments1.xml"];
    assert!(comments.contains("ref=\"A7\""), "{comments}");
    assert!(comments.contains("See Data!A1"), "{comments}");
    assert!(held["xl/worksheets/sheet2.xml"].contains("<f>Sales!A1+1</f>"));
    assert_same_model(&book, &path);

    book.undo().unwrap();
    assert_eq!(save(&book, &path), []);
    assert!(parts(&path)["xl/comments1.xml"].contains("ref=\"A5\""));
}

#[test]
fn print_titles_of_rows_and_columns_follow_the_sheets() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("titles.xlsx");
    let mut source = Source::new();
    for name in ["One", "Two"] {
        let sheet = source.add_worksheet().set_name(name).unwrap();
        sheet.write_number(0, 0, 1.0).unwrap();
        sheet.set_repeat_rows(0, 1).unwrap();
        sheet.set_repeat_columns(0, 0).unwrap();
    }
    source.save(&path).unwrap();
    let titles = |path: &Path| {
        let workbook = parts(path).remove("xl/workbook.xml").unwrap();
        let document = roxmltree::Document::parse(&workbook).unwrap();
        let mut titles: Vec<(String, String)> = document
            .descendants()
            .filter(|node| node.attribute("name") == Some("_xlnm.Print_Titles"))
            .map(|node| {
                let place = node.attribute("localSheetId").unwrap().to_string();
                (place, node.text().unwrap().to_string())
            })
            .collect();
        titles.sort();
        titles
    };
    let at = |place: &str, areas: &str| (place.to_string(), areas.to_string());
    let mut book = open(&path);
    book.rename_sheet(DATA, "My one").unwrap();
    book.move_sheet(DATA, 1).unwrap();
    assert_eq!(save(&book, &path), []);
    let two = at("0", "Two!$A:$A,Two!$1:$2");
    assert_eq!(
        titles(&path),
        [two.clone(), at("1", "'My one'!$A:$A,'My one'!$1:$2")]
    );
    book.rename_sheet(SheetId(1), "Three").unwrap();
    book.rename_sheet(DATA, "My one").unwrap();
    book.rename_sheet(SheetId(1), "Two").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_eq!(
        titles(&path),
        [
            at("0", "'My one'!$A:$A,'My one'!$1:$2"),
            at("1", "Two!$A:$A,Two!$1:$2")
        ]
    );
}

// The sheet each reference of `formula` names, without quotes. None of the names holds a `!`.
fn sheets_in(formula: &str) -> Vec<String> {
    let mut sheets = Vec::new();
    for (at, _) in formula.match_indices('!') {
        let before = &formula[..at];
        if before.ends_with("#REF") {
            continue;
        }
        let name = match before.strip_suffix('\'') {
            Some(quoted) => {
                let plain = quoted.replace("''", "\u{1}\u{1}");
                let start = plain.rfind('\'').unwrap() + 1;
                quoted[start..].replace("''", "'")
            }
            None => {
                let is_edge = |c: char| !c.is_alphanumeric() && c != '_';
                let start = before.rfind(is_edge).map_or(0, |at| at + 1);
                before[start..].to_string()
            }
        };
        sheets.push(name);
    }
    sheets
}

fn assert_names_only_its_sheets(saved: &Path, names: &[String]) {
    assert_reads_only(saved, names, names);
}

// Excel leaves the links and the pivot sources that lead to a deleted sheet, so those may name one
// of `linked` too.
fn assert_reads_only(saved: &Path, names: &[String], linked: &[String]) {
    const FORMULAS: [&str; 6] = [
        "f",
        "formula",
        "formula1",
        "formula2",
        "definedName",
        "calculatedColumnFormula",
    ];
    let parts = parts(saved);
    assert_relationships_resolve(&parts);
    for (part, text) in &parts {
        let document = roxmltree::Document::parse(text).unwrap();
        for node in document.descendants().filter(|node| node.is_element()) {
            let formula = FORMULAS
                .contains(&node.tag_name().name())
                .then(|| node.text().unwrap_or_default().to_string());
            let has_target = node.attributes().any(|held| held.name() == "id");
            let link = node.attribute("Target").and_then(|to| to.strip_prefix('#'));
            let decoded = |to: &str| {
                to.replace("%20", " ")
                    .replace("%3C", "<")
                    .replace("%3E", ">")
            };
            let read = [formula, node.attribute("textlink").map(str::to_string)];
            for text in read.into_iter().flatten() {
                // The formula of a table column keeps the name of a deleted sheet.
                let names = match node.tag_name().name() == "calculatedColumnFormula" {
                    true => linked,
                    false => names,
                };
                for sheet in sheets_in(&text) {
                    assert!(names.contains(&sheet), "{part}: {sheet:?} in {names:?}");
                }
            }
            let location = node.attribute("location").filter(|_| !has_target);
            let links = [location.map(str::to_string), link.map(decoded)];
            for sheet in links
                .into_iter()
                .flatten()
                .flat_map(|text| sheets_in(&text))
            {
                assert!(linked.contains(&sheet), "{part}: {sheet:?} in {linked:?}");
            }
            if node.tag_name().name() == "worksheetSource" {
                let sheet = node.attribute("sheet").unwrap().to_string();
                assert!(linked.contains(&sheet), "{part}: {sheet:?} in {linked:?}");
            }
        }
    }
}

// The file holds what `held` does but for the parts in `gone`.
fn assert_only_lost(held: &Parts, saved: &Path, gone: &[&str]) {
    let written = parts(saved);
    let lost: Vec<&str> = held
        .keys()
        .map(String::as_str)
        .filter(|name| !written.contains_key(*name) && *name != "xl/calcChain.xml")
        .collect();
    assert_eq!(lost, gone);
    assert_relationships_resolve(&written);
    for name in gone {
        assert!(!written["[Content_Types].xml"].contains(&format!("\"/{name}\"")));
    }
    for (name, part) in &written {
        let follows = PARTS_OF_THE_MODEL
            .iter()
            .chain(&LISTS_OF_PARTS)
            .any(|part| part == name);
        if !follows && let Some(before) = held.get(name) {
            let unselected = |part: &str| {
                let part = around_rows(part);
                part.replace(" tabSelected=\"1\"", "")
                    .replace(" tabSelected=\"0\"", "")
            };
            assert_eq!(unselected(part), unselected(before), "{name}");
        }
    }
}

const PARTS_OF_PLOTS: [&str; 7] = [
    "xl/charts/chart1.xml",
    "xl/comments1.xml",
    "xl/drawings/_rels/drawing1.xml.rels",
    "xl/drawings/drawing1.xml",
    "xl/drawings/vmlDrawing1.vml",
    "xl/worksheets/_rels/sheet2.xml.rels",
    "xl/worksheets/sheet2.xml",
];

#[test]
fn a_deleted_sheet_takes_only_its_own_parts() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let held = parts(&path);
    let mut book = open(&path);
    book.delete_sheet(PLOTS).unwrap();
    assert_eq!(save(&book, &path), []);
    assert_only_lost(&held, &path, &PARTS_OF_PLOTS);
    assert_names_only_its_sheets(&path, &names_of(&book));
    assert_same_model(&book, &path);
    assert_eq!(open(&path).defined_names(), book.defined_names());

    book.set_input(DATA, pos("A2"), "9").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_same_model(&book, &path);

    book.undo().unwrap();
    book.undo().unwrap();
    assert_eq!(names_of(&book), NAMES);
    save(&book, &path);
    assert_same_model(&book, &path);
}

#[test]
fn an_undone_deletion_leaves_the_file_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let held = parts(&path);
    let mut book = open(&path);
    book.delete_sheet(PLOTS).unwrap();
    book.undo().unwrap();
    assert_eq!(save(&book, &path), []);
    assert_follows_with_titles(&held, &path);
    book.redo().unwrap();
    assert_eq!(save(&book, &path), []);
    assert_only_lost(&held, &path, &PARTS_OF_PLOTS);
    assert_same_model(&book, &path);
}

// The new sheet gets the number the deleted one had.
#[test]
fn another_sheet_takes_the_place_the_number_and_the_name_of_a_deleted_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let mut book = open(&path);
    book.move_sheet(PLOTS, 2).unwrap();
    assert_eq!(save(&book, &path), []);
    let held = parts(&path);
    book.delete_sheet(SheetId(2)).unwrap();
    let added = book.add_sheet().unwrap();
    book.rename_sheet(added, "Plots").unwrap();
    book.set_input(added, pos("A1"), "=Data!A2").unwrap();
    book.move_sheet(added, 0).unwrap();
    assert_eq!(save(&book, &path), []);
    assert_only_lost(&held, &path, &PARTS_OF_PLOTS);
    assert_names_only_its_sheets(&path, &names_of(&book));
    assert_same_model(&book, &path);
}

#[test]
fn a_deletion_leaves_every_window_on_a_visible_sheet_that_is_not_grouped() {
    for (active, selected, hidden) in [
        (1, vec![0, 1], None),
        (1, vec![1, 2], Some(2)),
        (0, vec![0, 1, 2], Some(0)),
        (2, vec![1, 2], None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path());
        let mut held = parts(&path);
        let workbook = held.get_mut("xl/workbook.xml").unwrap();
        *workbook = workbook.replace(
            "<workbookView ",
            &format!("<workbookView activeTab=\"{active}\" "),
        );
        for index in 0..NAMES.len() {
            let sheet = held
                .get_mut(&format!("xl/worksheets/sheet{}.xml", index + 1))
                .unwrap();
            *sheet = sheet.replace(" tabSelected=\"1\"", "");
            if selected.contains(&index) {
                *sheet = sheet.replace("<sheetView ", "<sheetView tabSelected=\"1\" ");
            }
        }
        write_parts(&path, &held);
        let mut book = open(&path);
        if let Some(hidden) = hidden {
            book.hide_sheet(SheetId(hidden)).unwrap();
        }
        book.delete_sheet(PLOTS).unwrap();
        assert_eq!(save(&book, &path), [], "{active} {selected:?} {hidden:?}");
        assert_only_lost(&held, &path, &PARTS_OF_PLOTS);
        assert_same_model(&book, &path);
    }
}

// The sheet each window of a file has active and those with their tab selected in it, by place.
type Windows<'a> = [(usize, &'a [usize]); 2];

fn sheet_parts(parts: &Parts) -> Vec<String> {
    let workbook = roxmltree::Document::parse(&parts["xl/workbook.xml"]).unwrap();
    let relationships = roxmltree::Document::parse(&parts["xl/_rels/workbook.xml.rels"]).unwrap();
    let sheets = workbook
        .descendants()
        .filter(|node| node.has_tag_name((MAIN, "sheet")));
    sheets
        .map(|sheet| {
            let id = sheet.attribute((RELATIONSHIPS, "id")).unwrap();
            let relationship = relationships
                .descendants()
                .find(|node| node.attribute("Id") == Some(id));
            format!("xl/{}", relationship.unwrap().attribute("Target").unwrap())
        })
        .collect()
}

fn give_windows(path: &Path, windows: Windows) {
    let mut held = parts(path);
    let between = |text: &str, list: &str, inside: &str| {
        let (open, close) = (format!("<{list}>"), format!("</{list}>"));
        let start = text.find(&open).unwrap() + open.len();
        let end = text.find(&close).unwrap();
        format!("{}{inside}{}", &text[..start], &text[end..])
    };
    for (place, part) in sheet_parts(&held).into_iter().enumerate() {
        let views: String = (0..windows.len())
            .map(|window| match windows[window].1.contains(&place) {
                true => format!(r#"<sheetView tabSelected="1" workbookViewId="{window}"/>"#),
                false => format!(r#"<sheetView workbookViewId="{window}"/>"#),
            })
            .collect();
        let sheet = held.get_mut(&part).unwrap();
        *sheet = between(sheet, "sheetViews", &views);
    }
    let views = windows.map(|(active, _)| format!(r#"<workbookView activeTab="{active}"/>"#));
    let workbook = held.get_mut("xl/workbook.xml").unwrap();
    *workbook = between(workbook, "bookViews", &views.concat());
    write_parts(path, &held);
}

fn assert_windows(path: &Path, expected: Windows, case: &str) {
    let held = parts(path);
    let workbook = roxmltree::Document::parse(&held["xl/workbook.xml"]).unwrap();
    let active: Vec<usize> = workbook
        .descendants()
        .filter(|node| node.has_tag_name((MAIN, "workbookView")))
        .map(|view| view.attribute("activeTab").unwrap().parse().unwrap())
        .collect();
    let mut selected = [Vec::new(), Vec::new()];
    for (place, part) in sheet_parts(&held).into_iter().enumerate() {
        let sheet = roxmltree::Document::parse(&held[&part]).unwrap();
        for view in sheet
            .descendants()
            .filter(|node| node.has_tag_name((MAIN, "sheetView")))
        {
            if view.attribute("tabSelected") == Some("1") {
                let window = view.attribute("workbookViewId").unwrap();
                selected[window.parse::<usize>().unwrap()].push(place);
            }
        }
    }
    for (window, (opens_on, tabs)) in expected.into_iter().enumerate() {
        assert_eq!(active[window], opens_on, "{case}, window {window}");
        assert_eq!(selected[window], tabs, "{case}, window {window}");
    }
}

#[test]
fn each_window_marks_the_tab_it_moves_to_when_a_sheet_is_hidden() {
    let cases: [(&str, u32, Windows, Windows); 4] = [
        (
            "only the second window moves",
            0,
            [(0, &[0]), (1, &[1])],
            [(0, &[0]), (0, &[0])],
        ),
        (
            "the first moves to the sheet of the second",
            2,
            [(1, &[1]), (2, &[2])],
            [(2, &[2]), (2, &[2])],
        ),
        (
            "a group of the second stays",
            2,
            [(1, &[1]), (0, &[0, 2])],
            [(2, &[2]), (0, &[0, 2])],
        ),
        (
            "the hidden sheet leaves the group of the second",
            0,
            [(0, &[0]), (0, &[0, 1, 2])],
            [(0, &[0]), (0, &[0, 2])],
        ),
    ];
    for (case, front, before, after) in cases {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path());
        give_windows(&path, before);
        let mut book = open(&path);
        book.hide_sheet(PLOTS).unwrap();
        book.select_sheet(SheetId(front));
        assert_eq!(save(&book, &path), [], "{case}");
        assert_windows(&path, after, case);
    }
}

#[test]
fn a_deletion_in_front_of_one_window_leaves_the_tabs_of_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    give_windows(&path, [(1, &[1]), (0, &[0])]);
    let mut book = open(&path);
    book.delete_sheet(PLOTS).unwrap();
    assert_eq!(save(&book, &path), []);
    assert_windows(&path, [(1, &[1]), (0, &[0])], "deleted");
}

fn chart_sheet_between_two(dir: &Path) -> PathBuf {
    let path = dir.join("chart_sheet.xlsx");
    let mut source = Source::new();
    source.add_worksheet().set_name("Data").unwrap();
    let mut chart = Chart::new(ChartType::Line);
    chart.add_series().set_values("Data!$A$1:$A$3");
    let shown = source.add_chartsheet().set_name("Chart1").unwrap();
    shown.insert_chart(0, 0, &chart).unwrap();
    source.add_worksheet().set_name("Other").unwrap();
    source.save(&path).unwrap();
    path
}

#[test]
fn a_chart_sheet_does_not_stay_grouped_with_a_sheet_a_window_moves_to() {
    let cases: [(&str, Windows, Windows); 2] = [
        (
            "grouped in both windows",
            [(0, &[0, 1]), (0, &[0, 1])],
            [(2, &[2]), (2, &[2])],
        ),
        (
            "the second window is on it",
            [(0, &[0, 1]), (1, &[1])],
            [(2, &[2]), (1, &[1])],
        ),
    ];
    for (case, before, after) in cases {
        let dir = tempfile::tempdir().unwrap();
        let path = chart_sheet_between_two(dir.path());
        give_windows(&path, before);
        let held = parts(&path);

        let mut book = open(&path);
        assert_eq!(names_of(&book), ["Data", "Other"]);
        book.hide_sheet(DATA).unwrap();
        book.select_sheet(SheetId(1));
        assert_eq!(save(&book, &path), [], "{case}");
        assert_windows(&path, after, case);
        let chart_sheet = "xl/chartsheets/sheet1.xml";
        let written = parts(&path);
        assert_eq!(
            around_rows(&written[chart_sheet]),
            around_rows(&held[chart_sheet])
        );
        assert_relationships_resolve(&written);
    }
}

#[test]
fn a_chart_sheet_whose_tab_cannot_be_changed_is_copied_as_it_is() {
    let chart_sheet = "xl/chartsheets/sheet1.xml";
    for (from, to) in [
        ("<sheetViews>", "<sheetViews><!DOCTYPE x>"),
        ("chartsheet", "unknownsheet"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = chart_sheet_between_two(dir.path());
        give_windows(&path, [(0, &[0, 1]), (0, &[0, 1])]);
        let mut held = parts(&path);
        let part = held.get_mut(chart_sheet).unwrap();
        *part = part.replace(from, to);
        write_parts(&path, &held);
        let mut book = open(&path);
        book.hide_sheet(DATA).unwrap();
        assert_eq!(save(&book, &path), [], "{to}");
        let written = parts(&path);
        assert_eq!(written[chart_sheet], held[chart_sheet]);
        assert!(written.contains_key("xl/charts/chart1.xml"));
    }
}

// A sheet of a kind the model does not hold, as Excel writes it.
struct ForeignSheet {
    label: &'static str,
    part: &'static str,
    relationship: &'static str,
    content_type: &'static str,
    content: &'static str,
}

const FOREIGN_SHEETS: [ForeignSheet; 3] = [
    ForeignSheet {
        label: "macros",
        part: "macrosheets/sheet1.xml",
        relationship: "http://schemas.microsoft.com/office/2006/relationships/xlMacrosheet",
        content_type: "application/vnd.ms-excel.macrosheet+xml",
        content: r#"<xm:macrosheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><sheetViews><sheetView workbookViewId="0"/></sheetViews><sheetData><row r="1"><c r="A1"><f>Data!A1</f><v>1</v></c></row></sheetData></xm:macrosheet>"#,
    },
    ForeignSheet {
        label: "macros",
        part: "macrosheets/intlsheet1.xml",
        relationship: "http://schemas.microsoft.com/office/2006/relationships/xlIntlMacrosheet",
        content_type: "application/vnd.ms-excel.intlmacrosheet+xml",
        content: r#"<xm:macrosheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><sheetViews><sheetView workbookViewId="0"/></sheetViews><sheetData/></xm:macrosheet>"#,
    },
    ForeignSheet {
        label: "dialog sheets",
        part: "dialogsheets/sheet1.xml",
        relationship: "http://schemas.openxmlformats.org/officeDocument/2006/relationships/dialogsheet",
        content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.dialogsheet+xml",
        content: r#"<dialogsheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetViews><sheetView workbookViewId="0"/></sheetViews><sheetFormatPr defaultRowHeight="15"/></dialogsheet>"#,
    },
];

impl ForeignSheet {
    fn between_two(&self, dir: &Path) -> PathBuf {
        let path = dir.join("foreign.xlsx");
        let mut source = Source::new();
        for name in ["Data", "Foreign", "Other"] {
            let sheet = source.add_worksheet().set_name(name).unwrap();
            sheet.write_number(0, 0, 1.0).unwrap();
        }
        source.save(&path).unwrap();
        edit_part(
            &path,
            "xl/_rels/workbook.xml.rels",
            &format!("{RELATIONSHIPS}/worksheet\" Target=\"worksheets/sheet2.xml\""),
            &format!("{}\" Target=\"{}\"", self.relationship, self.part),
        );
        edit_part(
            &path,
            "[Content_Types].xml",
            "/xl/worksheets/sheet2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"",
            &format!("/xl/{}\" ContentType=\"{}\"", self.part, self.content_type),
        );
        let mut held = parts(&path);
        held.remove("xl/worksheets/sheet2.xml").unwrap();
        held.insert(self.entry(), self.content.to_string());
        write_parts(&path, &held);
        path
    }

    fn entry(&self) -> String {
        format!("xl/{}", self.part)
    }

    fn assert_copied(&self, path: &Path, names: &[&str]) {
        let written = parts(path);
        assert_eq!(written[&self.entry()], self.content);
        assert_eq!(listed_sheets(&written), names, "{}", self.part);
        assert_relationships_resolve(&written);
    }
}

fn listed_sheets(parts: &Parts) -> Vec<String> {
    let workbook = roxmltree::Document::parse(&parts["xl/workbook.xml"]).unwrap();
    workbook
        .descendants()
        .filter(|node| node.has_tag_name((MAIN, "sheet")))
        .map(|sheet| sheet.attribute("name").unwrap().to_string())
        .collect()
}

fn labels(kinds: &[Unsupported]) -> Vec<&'static str> {
    kinds.iter().map(|kind| kind.label()).collect()
}

#[test]
fn macro_and_dialog_sheets_are_told_on_open_and_before_a_whole_save() {
    for sheet in &FOREIGN_SHEETS {
        let dir = tempfile::tempdir().unwrap();
        let path = sheet.between_two(dir.path());
        for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
            let opened = open_xlsx_with(&path, reader).unwrap();
            assert_eq!(names_of(&opened.workbook), ["Data", "Other"], "{reader:?}");
            assert_eq!(labels(&opened.unsupported), [sheet.label], "{reader:?}");
        }

        let whole = dir.path().join("whole.xlsm");
        let snapshot = open(&path)
            .save_snapshot(&whole, SaveTarget::Document)
            .unwrap();
        assert_eq!(labels(snapshot.dropped()), [sheet.label]);
        save_xlsx(snapshot).unwrap();
        assert_eq!(listed_sheets(&parts(&whole)), ["Data", "Other"]);
        assert_eq!(open_xlsx(&whole).unwrap().unsupported, []);
    }
}

#[test]
fn macro_and_dialog_sheets_stay_when_sheets_are_edited_added_or_deleted() {
    for sheet in &FOREIGN_SHEETS {
        let dir = tempfile::tempdir().unwrap();
        let path = sheet.between_two(dir.path());
        let mut book = open(&path);
        book.set_input(DATA, pos("A2"), "8").unwrap();
        assert_eq!(save(&book, &path), []);
        sheet.assert_copied(&path, &["Data", "Foreign", "Other"]);

        let added = book.add_sheet().unwrap();
        book.rename_sheet(added, "New").unwrap();
        assert_eq!(save(&book, &path), []);
        sheet.assert_copied(&path, &["Data", "Foreign", "Other", "New"]);

        book.delete_sheet(SheetId(1)).unwrap();
        assert_eq!(save(&book, &path), []);
        sheet.assert_copied(&path, &["Data", "Foreign", "New"]);
        assert_eq!(
            labels(&open_xlsx(&path).unwrap().unsupported),
            [sheet.label]
        );
    }
}

// The model does not know the place of such a sheet among the others.
#[test]
fn a_moved_sheet_beside_a_macro_or_dialog_sheet_is_left_to_a_whole_save_that_tells_it() {
    for sheet in &FOREIGN_SHEETS {
        let dir = tempfile::tempdir().unwrap();
        let path = sheet.between_two(dir.path());
        let mut book = open(&path);
        book.move_sheet(DATA, 1).unwrap();
        let dropped = assert_left_to_a_whole_save(&book, &path);
        assert_eq!(labels(&dropped), [sheet.label]);
        assert_eq!(listed_sheets(&parts(&path)), ["Other", "Data"]);
        assert_eq!(save(&book, &path), []);
    }
}

#[test]
fn a_macro_or_dialog_sheet_in_front_gives_its_tab_up_to_the_sheet_chosen() {
    for sheet in &FOREIGN_SHEETS {
        let dir = tempfile::tempdir().unwrap();
        let path = sheet.between_two(dir.path());
        give_windows(&path, [(1, &[1]), (1, &[1])]);
        let held = parts(&path);
        let mut book = open(&path);
        book.select_sheet(DATA);
        book.set_input(DATA, pos("A2"), "8").unwrap();
        assert_eq!(save(&book, &path), []);
        assert_windows(&path, [(1, &[1]), (1, &[1])], sheet.part);

        book.select_sheet(SheetId(1));
        assert_eq!(save(&book, &path), []);
        assert_windows(&path, [(2, &[2]), (1, &[1])], sheet.part);
        let written = parts(&path);
        let on = |part: &str| part.replace("tabSelected=\"0\"", "tabSelected=\"1\"");
        assert_eq!(on(&written[&sheet.entry()]), held[&sheet.entry()]);
        assert_relationships_resolve(&written);
    }
}

#[test]
fn a_macro_or_dialog_sheet_does_not_stay_grouped_when_the_sheet_in_front_goes() {
    type Edit = fn(&mut Workbook);
    let cases: [(Edit, u32, Windows); 2] = [
        (
            |book| book.hide_sheet(DATA).unwrap(),
            1,
            [(2, &[2]), (2, &[2])],
        ),
        // The second window moves to the next sheet, which is this one.
        (
            |book| book.delete_sheet(DATA).unwrap(),
            0,
            [(1, &[1]), (0, &[0])],
        ),
    ];
    // The first one reads `Data`, so its deletion is left to a whole save.
    for sheet in &FOREIGN_SHEETS[1..] {
        for (edit, other, after) in cases {
            let dir = tempfile::tempdir().unwrap();
            let path = sheet.between_two(dir.path());
            give_windows(&path, [(0, &[0, 1]), (0, &[0, 1])]);
            let mut book = open(&path);
            edit(&mut book);
            book.select_sheet(SheetId(other));
            assert_eq!(save(&book, &path), []);
            assert_windows(&path, after, sheet.part);
        }
    }
}

#[test]
fn a_macro_sheet_follows_a_renamed_sheet_as_its_tab_changes() {
    let sheet = &FOREIGN_SHEETS[0];
    let dir = tempfile::tempdir().unwrap();
    let path = sheet.between_two(dir.path());
    give_windows(&path, [(0, &[0, 1]), (0, &[0, 1])]);
    let mut book = open(&path);
    book.rename_sheet(DATA, "Sales").unwrap();
    book.select_sheet(SheetId(1));
    assert_eq!(save(&book, &path), []);
    assert_windows(&path, [(2, &[2]), (0, &[0, 1])], sheet.part);
    let written = &parts(&path)[&sheet.entry()];
    assert!(written.contains("<f>Sales!A1</f>"), "{written}");
}

fn written_names(parts: &Parts) -> Vec<(String, String)> {
    let workbook = roxmltree::Document::parse(&parts["xl/workbook.xml"]).unwrap();
    workbook
        .descendants()
        .filter(|node| node.has_tag_name((MAIN, "definedName")))
        .map(|node| {
            let name = node.attribute("name").unwrap().to_string();
            (name, node.text().unwrap().to_string())
        })
        .collect()
}

#[test]
fn a_name_that_reads_a_macro_sheet_loses_it_only_when_the_sheet_is_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = FOREIGN_SHEETS[0].between_two(dir.path());
    let names = [
        ("_xlnm.Auto_Open", "", "Foreign!$A$1"),
        ("Both", "", "Data!$A$1+Foreign!$A$1"),
        ("Local", r#" localSheetId="1""#, "Data!$A$1"),
        ("MyMacro", r#" function="1" xlm="1""#, "foreign!$A$1"),
        ("Stays", "", "Data!$A$1"),
    ];
    let elements: String = names
        .iter()
        .map(|(name, attributes, formula)| {
            format!(r#"<definedName name="{name}"{attributes}>{formula}</definedName>"#)
        })
        .collect();
    let listed = format!("</sheets><definedNames>{elements}</definedNames>");
    edit_part(&path, "xl/workbook.xml", "</sheets>", &listed);
    let held = written_names(&parts(&path));

    let mut book = open(&path);
    book.set_input(DATA, pos("A2"), "8").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_eq!(written_names(&parts(&path)), held);

    let whole = dir.path().join("whole.xlsm");
    assert_eq!(labels(&save(&book, &whole)), ["macros"]);
    let left = [
        ("_xlnm.Auto_Open", "#REF!"),
        ("Both", "Data!$A$1+#REF!"),
        ("MyMacro", "#REF!"),
        ("Stays", "Data!$A$1"),
    ];
    let left = left.map(|(name, formula)| (name.to_string(), formula.to_string()));
    assert_eq!(written_names(&parts(&whole)), left);
    open(&whole);
}

// `Charted` has a chart and a text box that read `Gone`, and `Other` a chart that does not.
fn charts_of_a_sheet_to_delete(dir: &Path) -> PathBuf {
    let path = dir.join("charts.xlsx");
    let mut book = Source::new();
    let charted = book.add_worksheet().set_name("Charted").unwrap();
    let mut chart = Chart::new(ChartType::Column);
    let series = chart.add_series();
    series
        .set_name("Gone!$B$1")
        .set_categories("Gone!$A$2:$A$4");
    series.set_values("Gone!$B$2:$B$4");
    chart.add_series().set_values("Charted!$A$1:$A$3");
    for row in 0..3u32 {
        charted.write_number(row, 0, f64::from(row) + 4.0).unwrap();
    }
    charted.insert_chart(4, 1, &chart).unwrap();
    let shape = Shape::textbox().set_text_link("=Gone!$A$2");
    charted.insert_shape(30, 1, &shape).unwrap();
    let gone = book.add_worksheet().set_name("Gone").unwrap();
    gone.write_string(0, 1, "SecretTitle").unwrap();
    for row in 1..4u32 {
        gone.write_string(row, 0, format!("Secret{row}")).unwrap();
        gone.write_number(row, 1, f64::from(row) + 7000.0).unwrap();
    }
    let other = book.add_worksheet().set_name("Other").unwrap();
    other.write_number(0, 0, 1.0).unwrap();
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values("Other!$A$1:$A$1");
    other.insert_chart(4, 1, &chart).unwrap();
    book.save(&path).unwrap();
    path
}

const CHART_OF_CHARTED: &str = "xl/charts/chart1.xml";

#[test]
fn a_chart_that_reads_a_deleted_sheet_loses_only_what_it_read_there() {
    let dir = tempfile::tempdir().unwrap();
    let path = charts_of_a_sheet_to_delete(dir.path());
    let held = parts(&path);
    let mut book = open(&path);
    book.delete_sheet(SheetId(1)).unwrap();
    assert_eq!(save(&book, &path), []);
    assert_names_only_its_sheets(&path, &names_of(&book));
    assert_same_model(&book, &path);

    let written = parts(&path);
    for (name, references) in [
        (
            CHART_OF_CHARTED,
            ["Gone!$B$1", "Gone!$A$2:$A$4", "Gone!$B$2:$B$4"].as_slice(),
        ),
        ("xl/drawings/drawing1.xml", &["Gone!$A$2"]),
        ("xl/charts/chart2.xml", &[]),
        ("xl/drawings/drawing2.xml", &[]),
    ] {
        let mut expected = held[name].clone();
        for reference in references {
            assert!(expected.contains(reference), "{expected}");
            expected = expected.replace(reference, "#REF!");
        }
        assert_eq!(written[name], expected, "{name}");
    }

    book.set_input(SheetId(0), pos("A1"), "9").unwrap();
    assert_eq!(save(&book, &path), []);
    assert_eq!(parts(&path)[CHART_OF_CHARTED], written[CHART_OF_CHARTED]);
    assert_same_model(&book, &path);
}

#[test]
fn a_chart_loses_a_deleted_sheet_while_another_takes_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = charts_of_a_sheet_to_delete(dir.path());
    let mut book = open(&path);
    book.delete_sheet(SheetId(1)).unwrap();
    book.rename_sheet(SheetId(0), "Gone").unwrap();
    assert_eq!(save(&book, &path), []);
    let chart = &parts(&path)[CHART_OF_CHARTED];
    assert_eq!(chart.matches("<c:f>#REF!</c:f>").count(), 3, "{chart}");
    assert!(chart.contains("<c:f>Gone!$A$1:$A$3</c:f>"), "{chart}");
    assert_same_model(&book, &path);
}

// What Excel writes there was not measured.
#[test]
fn a_chart_that_joins_cells_of_a_deleted_sheet_leaves_the_deletion_to_a_whole_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = charts_of_a_sheet_to_delete(dir.path());
    edit_part(
        &path,
        CHART_OF_CHARTED,
        "Gone!$B$2:$B$4",
        "(Gone!$B$2,Charted!$A$1)",
    );
    let mut book = open(&path);
    book.delete_sheet(SheetId(1)).unwrap();
    let dropped = assert_left_to_a_whole_save(&book, &path);
    assert!(dropped.contains(&Unsupported::Charts), "{dropped:?}");
}

#[test]
fn a_deleted_sheet_takes_a_table_nothing_reads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    let mut source = Source::new();
    let charted = source.add_worksheet().set_name("Charted").unwrap();
    charted.write_number(0, 0, 1.0).unwrap();
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values(("Charted", 0, 0, 2, 0));
    charted.insert_chart(4, 1, &chart).unwrap();
    let listed = source.add_worksheet().set_name("Listed").unwrap();
    let columns = [TableColumn::new().set_header("Item")];
    let table = Table::new().set_name("Items").set_columns(&columns);
    listed.add_table(0, 0, 2, 0, &table).unwrap();
    source.save(&path).unwrap();
    let held = parts(&path);
    let mut book = open(&path);
    book.delete_sheet(SheetId(1)).unwrap();
    assert_eq!(save(&book, &path), []);
    let gone = [
        "xl/tables/table1.xml",
        "xl/worksheets/_rels/sheet2.xml.rels",
        "xl/worksheets/sheet2.xml",
    ];
    assert_only_lost(&held, &path, &gone);
    book.set_input(SheetId(0), pos("A1"), "8").unwrap();
    assert_eq!(save(&book, &path), []);
    let written = parts(&path);
    assert_relationships_resolve(&written);
    for part in ["xl/charts/chart1.xml", "xl/drawings/drawing1.xml"] {
        assert_eq!(written[part], held[part]);
    }
    assert_eq!(names_of(&open(&path)), ["Charted"]);
}

// The model does not hold sparklines, so the sheets with one that reads the deleted sheet lose it.
#[test]
fn only_the_sheets_that_read_a_deleted_one_outside_their_cells_are_written_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sparkline.xlsx");
    let mut source = Source::new();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    reader.write_number(0, 0, 1.0).unwrap();
    let line = Sparkline::new().set_range("Data!A1:A3");
    reader.add_sparkline(0, 1, &line).unwrap();
    let second = source.add_worksheet().set_name("Second").unwrap();
    second.write_number(0, 0, 1.0).unwrap();
    second.add_sparkline(0, 1, &line).unwrap();
    let charted = source.add_worksheet().set_name("Charted").unwrap();
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values(("Charted", 0, 0, 2, 0));
    charted.insert_chart(4, 1, &chart).unwrap();
    source.add_worksheet().set_name("Data").unwrap();
    source.save(&path).unwrap();
    let held = parts(&path);
    let mut book = open(&path);
    book.delete_sheet(SheetId(3)).unwrap();
    let snapshot = book.save_snapshot(&path, SaveTarget::Document).unwrap();
    let refused = save_xlsx(snapshot).unwrap_err();
    assert!(
        matches!(refused, EngineError::RowsNotCopied { .. }),
        "{refused}"
    );
    assert_eq!(parts(&path), held);
    assert_eq!(save(&book, &path), [Unsupported::Sparklines]);
    let written = parts(&path);
    assert_eq!(
        written["xl/charts/chart1.xml"],
        held["xl/charts/chart1.xml"]
    );
    for part in ["xl/worksheets/sheet1.xml", "xl/worksheets/sheet2.xml"] {
        assert!(!written[part].contains("Data!"), "{part}");
    }
    assert_names_only_its_sheets(&path, &names_of(&book));
    assert_one_tab_is_active(&path);
}

#[test]
fn a_formula_that_reads_a_table_of_a_deleted_sheet_leaves_the_deletion_to_a_whole_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("table.xlsx");
    let mut source = Source::new();
    let data = source.add_worksheet().set_name("Data").unwrap();
    data.write_number(1, 0, 3.0).unwrap();
    let columns = [TableColumn::new().set_header("Item")];
    let table = Table::new().set_name("Sales").set_columns(&columns);
    data.add_table(0, 0, 1, 0, &table).unwrap();
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    reader
        .write_formula(0, 0, Formula::new("=SUM(Sales[Item])").set_result("3"))
        .unwrap();
    source.save(&path).unwrap();
    let mut book = open(&path);
    book.delete_sheet(DATA).unwrap();
    save(&book, &path);
    for (name, part) in parts(&path) {
        assert!(!part.contains("Sales"), "{name}: {part}");
    }
    assert_eq!(open(&path).cell(DATA, pos("A1")).text, "#REF!");
}

// The model does not read `[@Item]` without its table, and keeps the text of the formula.
#[test]
fn a_cell_formula_the_model_does_not_read_follows_the_rename() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let mut book = open(&path);
    let before = book.input(DATA, pos("B2"));
    assert!(before.contains("'Q&A''s'!$A$1"), "{before}");
    book.rename_sheet(SheetId(2), "Rates").unwrap();
    assert_eq!(save(&book, &path), []);
    let sheet = unescaped(&parts(&path)["xl/worksheets/sheet1.xml"]);
    assert_eq!(sheet.matches("*Rates!$A$1</f>").count(), 3, "{sheet}");
    assert!(!sheet.contains("Q&A"), "{sheet}");
    book.undo().unwrap();
    assert_eq!(book.input(DATA, pos("B2")), before);
    assert_eq!(save(&book, &path), []);
    assert_same_model(&book, &path);
}

#[test]
fn a_cell_formula_the_model_does_not_read_loses_a_deleted_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path());
    let mut book = open(&path);
    let before = book.input(DATA, pos("B2"));
    assert!(before.contains("'Q&A''s'!$A$1"), "{before}");
    book.delete_sheet(SheetId(2)).unwrap();
    assert_eq!(save(&book, &path), []);
    let sheet = unescaped(&parts(&path)["xl/worksheets/sheet1.xml"]);
    assert_eq!(sheet.matches("*#REF!</f>").count(), 3, "{sheet}");
    assert!(!sheet.contains("Q&A"), "{sheet}");
    book.undo().unwrap();
    assert_eq!(book.input(DATA, pos("B2")), before);
}

#[test]
fn an_error_in_a_formula_the_model_does_not_read_is_no_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("errors.xlsx");
    let mut source = Source::new();
    let formula = "[[#This Row],Item]*Value!$A$1+IFERROR(#VALUE!,#REF!A1)";
    let reader = source.add_worksheet().set_name("Reader").unwrap();
    reader.write_formula(0, 0, Formula::new(formula)).unwrap();
    source.add_worksheet().set_name("Value").unwrap();
    source.save(&path).unwrap();
    let mut book = open(&path);
    assert_eq!(book.input(DATA, pos("A1")), format!("={formula}"));
    book.rename_sheet(SheetId(1), "Totals").unwrap();
    let renamed = formula.replace("Value!", "Totals!");
    assert_eq!(book.input(DATA, pos("A1")), format!("={renamed}"));
    assert_eq!(save(&book, &path), []);
    let sheet = unescaped(&parts(&path)["xl/worksheets/sheet1.xml"]);
    assert!(sheet.contains(&format!("<f>{renamed}</f>")), "{sheet}");
}

#[derive(Clone, Debug)]
enum LineStep {
    InsertRows(u32, u32),
    DeleteRows(u32, u32),
    InsertColumns(u32, u16),
    DeleteColumns(u32, u16),
    Sheets(Step),
}

fn line_step() -> impl Strategy<Value = LineStep> {
    prop_oneof![
        1 => (0u32..3, 0u32..5).prop_map(|(s, at)| LineStep::InsertRows(s, at)),
        1 => (0u32..3, 0u32..5).prop_map(|(s, at)| LineStep::DeleteRows(s, at)),
        1 => (0u32..3, 0u16..3).prop_map(|(s, at)| LineStep::InsertColumns(s, at)),
        1 => (0u32..3, 0u16..3).prop_map(|(s, at)| LineStep::DeleteColumns(s, at)),
        6 => step().prop_map(LineStep::Sheets),
    ]
}

#[derive(Clone, Debug)]
enum Step {
    Move(u32, u32),
    Add,
    Rename(u32, &'static str),
    Hide(u32),
    Show(u32),
    Select(u32),
    Set(u32, i32),
    Undo,
    Redo,
    Save,
    SaveElsewhere,
}

fn step() -> impl Strategy<Value = Step> {
    let names = [
        "Data",
        "Plots",
        "Q&A's",
        "Sales",
        "My <data>",
        "it's",
        "R1C1",
        "Año",
    ];
    prop_oneof![
        1 => Just(Step::Add),
        2 => (0u32..3, 0u32..3).prop_map(|(from, to)| Step::Move(from, to)),
        4 => (0u32..3, prop::sample::select(names.to_vec())).prop_map(|(s, n)| Step::Rename(s, n)),
        3 => (0u32..3).prop_map(Step::Hide),
        2 => (0u32..3).prop_map(Step::Show),
        1 => (0u32..3).prop_map(Step::Select),
        2 => (0u32..3, -9i32..9).prop_map(|(s, n)| Step::Set(s, n)),
        2 => Just(Step::Undo),
        1 => Just(Step::Redo),
        2 => Just(Step::Save),
        1 => Just(Step::SaveElsewhere),
    ]
}

#[derive(Clone, Debug)]
enum DeletionStep {
    Delete(u32),
    Other(Step),
}

fn deletion_step() -> impl Strategy<Value = DeletionStep> {
    prop_oneof![
        1 => (0u32..3).prop_map(DeletionStep::Delete),
        4 => step().prop_map(DeletionStep::Other),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    // What a row or column edit drops is said by the save, so here only what the file holds counts:
    // it reads as the model and names no sheet by a name it had.
    #[test]
    fn row_column_and_sheet_edits_leave_no_name_a_sheet_had(
        steps in prop::collection::vec(line_step(), 1..12),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path());
        let mut book = open(&path);
        let last = LineStep::Sheets(Step::Save);
        for (at, step) in steps.into_iter().chain([last]).enumerate() {
            let edited = match step {
                LineStep::InsertRows(sheet, row) => {
                    book.insert_rows(SheetId(sheet), RowIdx::clamped(row.into()), 1)
                }
                LineStep::DeleteRows(sheet, row) => {
                    book.delete_rows(SheetId(sheet), RowIdx::clamped(row.into()), 1)
                }
                LineStep::InsertColumns(sheet, column) => {
                    book.insert_columns(SheetId(sheet), ColIdx::clamped(column.into()), 1)
                }
                LineStep::DeleteColumns(sheet, column) => {
                    book.delete_columns(SheetId(sheet), ColIdx::clamped(column.into()), 1)
                }
                LineStep::Sheets(Step::Add) => book.add_sheet().map(|_| ()),
                LineStep::Sheets(Step::Move(from, to)) => book.move_sheet(SheetId(from), to),
                LineStep::Sheets(Step::Rename(sheet, name)) => {
                    book.rename_sheet(SheetId(sheet), name)
                }
                LineStep::Sheets(Step::Hide(sheet)) => book.hide_sheet(SheetId(sheet)),
                LineStep::Sheets(Step::Show(sheet)) => book.unhide_sheets(&[SheetId(sheet)]),
                LineStep::Sheets(Step::Select(sheet)) => {
                    book.select_sheet(SheetId(sheet));
                    Ok(())
                }
                LineStep::Sheets(Step::Set(sheet, value)) => {
                    book.set_input(SheetId(sheet), pos("A2"), &value.to_string())
                }
                LineStep::Sheets(Step::Undo) => book.undo(),
                LineStep::Sheets(Step::Redo) => book.redo(),
                LineStep::Sheets(save @ (Step::Save | Step::SaveElsewhere)) => {
                    let saved = match save {
                        Step::Save => path.clone(),
                        _ => dir.path().join(format!("copy{at}.xlsx")),
                    };
                    let mut attempts = 0;
                    while let Err(error) =
                        save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap())
                    {
                        attempts += 1;
                        let again = matches!(
                            error,
                            EngineError::RowsNotCopied { .. }
                                | EngineError::SheetListNotCopied { .. }
                        );
                        prop_assert!(again && attempts < 9, "{}", error);
                    }
                    assert_names_only_its_sheets(&saved, &names_of(&book));
                    assert_same_model(&book, &saved);
                    continue;
                }
            };
            // An edit may be refused, as a name another sheet has or a row of a table's header.
            drop(edited);
        }
    }

    // What a deletion drops is said by the save, so here only what the file holds counts.
    #[test]
    fn deletions_among_other_edits_leave_the_file_with_the_sheets_of_the_model(
        steps in prop::collection::vec(deletion_step(), 1..12),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path());
        let mut book = open(&path);
        let mut names_had = names_of(&book);
        for (at, step) in steps.into_iter().chain([DeletionStep::Other(Step::Save)]).enumerate() {
            names_had.extend(names_of(&book));
            let sheet_of = |book: &Workbook, sheet: u32| {
                SheetId(sheet % names_of(book).len() as u32)
            };
            let edited = match step {
                DeletionStep::Delete(sheet) => book.delete_sheet(sheet_of(&book, sheet)),
                DeletionStep::Other(step) => match step {
                    Step::Add => book.add_sheet().map(|_| ()),
                    Step::Move(from, to) => {
                        let (from, to) = (sheet_of(&book, from), sheet_of(&book, to));
                        book.move_sheet(from, to.0)
                    }
                    Step::Rename(sheet, name) => book.rename_sheet(sheet_of(&book, sheet), name),
                    Step::Hide(sheet) => book.hide_sheet(sheet_of(&book, sheet)),
                    Step::Show(sheet) => book.unhide_sheets(&[sheet_of(&book, sheet)]),
                    Step::Select(sheet) => {
                        book.select_sheet(sheet_of(&book, sheet));
                        Ok(())
                    }
                    Step::Set(sheet, value) => {
                        book.set_input(sheet_of(&book, sheet), pos("A2"), &value.to_string())
                    }
                    Step::Undo => book.undo(),
                    Step::Redo => book.redo(),
                    Step::Save | Step::SaveElsewhere => {
                        let saved = match step {
                            Step::Save => path.clone(),
                            _ => dir.path().join(format!("copy{at}.xlsx")),
                        };
                        let mut attempts = 0;
                        while let Err(error) =
                            save_xlsx(book.save_snapshot(&saved, SaveTarget::Document).unwrap())
                        {
                            attempts += 1;
                            let again = matches!(
                                error,
                                EngineError::RowsNotCopied { .. }
                                    | EngineError::SheetListNotCopied { .. }
                            );
                            prop_assert!(again && attempts < 9, "{}", error);
                        }
                        assert_reads_only(&saved, &names_of(&book), &names_had);
                        assert_same_model(&book, &saved);
                        Ok(())
                    }
                },
            };
            // An edit may be refused, as deleting the last visible sheet or a name another has.
            drop(edited);
        }
    }

    #[test]
    fn any_sheet_edits_and_undos_leave_the_file_with_the_sheets_of_the_model(
        steps in prop::collection::vec(step(), 1..14),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path());
        let held = parts(&path);
        let mut book = open(&path);
        let mut in_file = NAMES.len();
        for (at, step) in steps.into_iter().chain([Step::Save]).enumerate() {
            let saved = match step {
                Step::Add => {
                    book.add_sheet().unwrap();
                    continue;
                }
                Step::Move(from, to) => {
                    book.move_sheet(SheetId(from), to).unwrap();
                    continue;
                }
                // Refused when another sheet has the name.
                Step::Rename(sheet, name) => {
                    let taken = names_of(&book).iter().any(|held| held == name);
                    prop_assert!(book.rename_sheet(SheetId(sheet), name).is_ok() || taken);
                    continue;
                }
                // Refused for the last visible sheet and for one that already is so.
                Step::Hide(sheet) => {
                    let visible = visibilities(&book);
                    let shown = visible.iter().filter(|held| **held == SheetVisibility::Visible);
                    let refused = visible[sheet as usize] != SheetVisibility::Visible
                        || shown.count() < 2;
                    prop_assert_eq!(book.hide_sheet(SheetId(sheet)).is_err(), refused);
                    continue;
                }
                Step::Show(sheet) => {
                    let refused = visibilities(&book)[sheet as usize] == SheetVisibility::Visible;
                    prop_assert_eq!(book.unhide_sheets(&[SheetId(sheet)]).is_err(), refused);
                    continue;
                }
                Step::Select(sheet) => {
                    book.select_sheet(SheetId(sheet));
                    continue;
                }
                Step::Set(sheet, value) => {
                    book.set_input(SheetId(sheet), pos("A2"), &value.to_string()).unwrap();
                    continue;
                }
                Step::Undo => {
                    book.undo().unwrap();
                    continue;
                }
                Step::Redo => {
                    book.redo().unwrap();
                    continue;
                }
                Step::Save => path.clone(),
                Step::SaveElsewhere => dir.path().join(format!("copy{at}.xlsx")),
            };
            let names = names_of(&book);
            // Undoing the addition of a sheet the file has takes it out, which a whole save does.
            if names.len() < in_file {
                break;
            }
            in_file = names.len();
            prop_assert_eq!(save(&book, &saved), []);
            let renamed = names_of_the_source(&book);
            let renamed = renamed.each_ref().map(String::as_str);
            // The first save that renames nothing leaves the titles of the sheets.
            if parts(&saved)["docProps/app.xml"].contains("TitlesOfParts") {
                prop_assert_eq!(renamed, NAMES);
                continue;
            }
            assert_follows(&held, &saved, renamed);
            assert_same_model(&book, &saved);
        }
    }
}

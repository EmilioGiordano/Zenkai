// Spec: open + save without edits leaves the file equivalent. The package format lets a
// relationship name its part from the package root (`/xl/comments1.xml`), as openpyxl
// writes it; Excel opens such a file like its relative twin, and so must the fast reader.
// A target that climbs out of the package or is absurdly long is refused, and an external
// one of a sheet leaves out only the part it names.
#![allow(
    clippy::unwrap_used,
    reason = "a failed unwrap in a test is a failed test"
)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::{Format, Formula, Image, Note, Table, Workbook as Source};
use zenkai_engine::{
    Engine, SaveTarget, Unsupported, Workbook, XlsxReader, open_xlsx, open_xlsx_with, save_xlsx,
};
use zenkai_types::{CellPos, CellView, SheetId};

mod support;
use support::pixel_png::PIXEL_PNG;

const DATA_RELS: &str = "xl/worksheets/_rels/sheet1.xml.rels";
const COMMENTS: &str = "xl/comments1.xml";

// Shared strings, a bold number format, a formula, notes on both sheets and a picture.
fn relative_twin(dir: &Path) -> PathBuf {
    let path = dir.join("relative.xlsx");
    let mut book = Source::new();
    let data = book.add_worksheet().set_name("Data").unwrap();
    data.write_string(0, 0, "alpha").unwrap();
    data.write_string(1, 0, "beta").unwrap();
    let bold = Format::new().set_bold().set_num_format("0.00");
    data.write_number_with_format(0, 1, 42.0, &bold).unwrap();
    data.write_formula(1, 1, Formula::new("=B1*2").set_result("84"))
        .unwrap();
    data.insert_note(0, 0, &Note::new("first note")).unwrap();
    data.insert_image(4, 2, &Image::new_from_buffer(&PIXEL_PNG).unwrap())
        .unwrap();
    let notes = book.add_worksheet().set_name("Notes").unwrap();
    notes.write_string(0, 0, "gamma").unwrap();
    notes.write_number(1, 0, 7.0).unwrap();
    notes.insert_note(1, 0, &Note::new("second note")).unwrap();
    book.save(&path).unwrap();
    path
}

fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            (entry.name().to_string(), content)
        })
        .collect()
}

fn part(bytes: &[u8], name: &str) -> Option<String> {
    entries(bytes)
        .into_iter()
        .find(|(entry, _)| entry == name)
        .map(|(_, content)| String::from_utf8(content).unwrap())
}

fn write_entries(path: &Path, entries: &[(String, Vec<u8>)]) {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::FileOptions::default();
    for (name, content) in entries {
        writer.start_file(name.as_str(), options).unwrap();
        writer.write_all(content).unwrap();
    }
    std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

// `xl/worksheets/_rels/sheet1.xml.rels` belongs to `xl/worksheets/sheet1.xml`, and the
// package's own `_rels/.rels` to the root.
fn source_folder(rels: &str) -> Vec<&str> {
    let (folder, _) = rels.split_once("_rels/").unwrap();
    folder
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect()
}

fn absolute(folder: &[&str], target: &str) -> String {
    let mut segments = folder.to_vec();
    for segment in target.split('/') {
        match segment {
            ".." => {
                segments.pop().unwrap();
            }
            "." | "" => {}
            name => segments.push(name),
        }
    }
    format!("/{}", segments.join("/"))
}

// Every internal relationship target of every part, rewritten from the package root.
fn with_absolute_targets(path: &Path) -> PathBuf {
    let mut parts = entries(&std::fs::read(path).unwrap());
    for (name, content) in &mut parts {
        if !name.ends_with(".rels") {
            continue;
        }
        let folder = source_folder(name);
        let text = String::from_utf8(content.clone()).unwrap();
        let mut pieces = text.split("<Relationship ");
        let mut rewritten = pieces.next().unwrap().to_string();
        for piece in pieces {
            rewritten.push_str("<Relationship ");
            if piece.contains(r#"TargetMode="External""#) {
                rewritten.push_str(piece);
                continue;
            }
            let (before, rest) = piece.split_once(r#"Target=""#).unwrap();
            let (target, after) = rest.split_once('"').unwrap();
            assert!(!target.starts_with('/'), "{name}: {target}");
            let target = absolute(&folder, target);
            rewritten.push_str(&format!(r#"{before}Target="{target}"{after}"#));
        }
        *content = rewritten.into_bytes();
    }
    let absolute = path.with_file_name("absolute.xlsx");
    write_entries(&absolute, &parts);
    absolute
}

fn with_part_replaced(path: &Path, name: &str, from: &str, to: &str) {
    let mut parts = entries(&std::fs::read(path).unwrap());
    let part = parts.iter_mut().find(|(entry, _)| entry == name).unwrap();
    let text = String::from_utf8(part.1.clone()).unwrap();
    assert!(text.contains(from), "{name}: {from}");
    part.1 = text.replacen(from, to, 1).into_bytes();
    write_entries(path, &parts);
}

fn opened_editable(path: &Path) -> Workbook {
    let opened = open_xlsx(path).unwrap();
    assert_eq!(opened.fallback, None, "{}", path.display());
    opened.workbook
}

fn cells(book: &Workbook) -> Vec<(String, Vec<CellView>)> {
    book.sheets()
        .into_iter()
        .map(|sheet| {
            let views = ["A1", "A2", "B1", "B2", "C5"]
                .iter()
                .map(|a1| book.cell(sheet.id, CellPos::parse_a1(a1).unwrap()))
                .collect();
            (sheet.name, views)
        })
        .collect()
}

fn save(book: &Workbook, path: &Path) -> Vec<u8> {
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    assert!(snapshot.dropped().is_empty(), "{:?}", snapshot.dropped());
    save_xlsx(snapshot).unwrap();
    std::fs::read(path).unwrap()
}

#[test]
fn a_workbook_with_absolute_targets_opens_editable_like_its_relative_twin() {
    let dir = tempfile::tempdir().unwrap();
    let relative = relative_twin(dir.path());
    let absolute = with_absolute_targets(&relative);
    let rels = part(&std::fs::read(&absolute).unwrap(), DATA_RELS).unwrap();
    assert!(rels.contains(r#"Target="/xl/comments1.xml""#), "{rels}");

    let twin = open_xlsx(&relative).unwrap();
    let opened = open_xlsx(&absolute).unwrap();
    assert_eq!(opened.fallback, None);
    assert_eq!(opened.unsupported, twin.unsupported);
    assert_eq!(cells(&opened.workbook), cells(&twin.workbook));
    assert_eq!(
        opened
            .workbook
            .cell(SheetId(0), CellPos::parse_a1("B1").unwrap())
            .text,
        "42.00"
    );
}

#[test]
fn a_workbook_with_absolute_targets_keeps_everything_through_save_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let absolute = with_absolute_targets(&relative_twin(dir.path()));
    let original = std::fs::read(&absolute).unwrap();
    for (sheet, name) in [(SheetId(0), "same.xlsx"), (SheetId(1), "other.xlsx")] {
        let mut book = opened_editable(&absolute);
        book.set_input(sheet, CellPos::parse_a1("D10").unwrap(), "5")
            .unwrap();
        let expected = cells(&book);
        let target = dir.path().join(name);
        let saved = save(&book, &target);

        assert_eq!(part(&saved, COMMENTS), part(&original, COMMENTS), "{name}");
        let rels = part(&saved, DATA_RELS).unwrap();
        assert!(
            rels.contains(r#"Target="/xl/comments1.xml""#),
            "{name}: {rels}"
        );
        let reopened = open_xlsx(&target).unwrap();
        assert_eq!(reopened.fallback, None, "{name}");
        assert_eq!(cells(&reopened.workbook), expected, "{name}");
        assert_eq!(
            reopened
                .workbook
                .cell(sheet, CellPos::parse_a1("D10").unwrap())
                .text,
            "5",
            "{name}"
        );
    }
}

#[test]
fn a_relative_target_with_dot_segments_opens_like_its_plain_twin() {
    let dir = tempfile::tempdir().unwrap();
    let relative = relative_twin(dir.path());
    let twin = cells(&opened_editable(&relative));
    let dotted = dir.path().join("dotted.xlsx");
    std::fs::copy(&relative, &dotted).unwrap();
    with_part_replaced(
        &dotted,
        "xl/_rels/workbook.xml.rels",
        r#"Target="worksheets/sheet1.xml""#,
        r#"Target="./worksheets/../worksheets/sheet1.xml""#,
    );
    with_part_replaced(
        &dotted,
        DATA_RELS,
        r#"Target="../comments1.xml""#,
        r#"Target="./../comments1.xml""#,
    );
    assert_eq!(cells(&opened_editable(&dotted)), twin);
}

// A target past the package root names nothing: it is never clamped to the root, where a
// part an attacker planted would be read in its place.
#[test]
fn a_target_that_escapes_the_package_or_is_overlong_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let relative = relative_twin(dir.path());
    let sheet = part(
        &std::fs::read(&relative).unwrap(),
        "xl/worksheets/sheet1.xml",
    )
    .unwrap();
    let comments = part(&std::fs::read(&relative).unwrap(), COMMENTS).unwrap();
    let overlong = format!("/{}comments1.xml", "a/".repeat(5_000));
    let cases = [
        (
            "xl/_rels/workbook.xml.rels",
            r#"Target="worksheets/sheet1.xml""#,
            r#"Target="../../x""#.to_string(),
        ),
        (
            DATA_RELS,
            r#"Target="../comments1.xml""#,
            r#"Target="../../../x""#.to_string(),
        ),
        (
            DATA_RELS,
            r#"Target="../comments1.xml""#,
            r#"Target="/../x""#.to_string(),
        ),
        (
            DATA_RELS,
            r#"Target="../comments1.xml""#,
            format!(r#"Target="{overlong}""#),
        ),
    ];
    for (index, (rels, from, to)) in cases.iter().enumerate() {
        let path = dir.path().join(format!("hostile{index}.xlsx"));
        let mut parts = entries(&std::fs::read(&relative).unwrap());
        let planted = match *rels {
            DATA_RELS => comments.clone(),
            _ => sheet.clone(),
        };
        parts.push(("x".to_string(), planted.into_bytes()));
        write_entries(&path, &parts);
        with_part_replaced(&path, rels, from, to);
        assert!(open_xlsx(&path).is_err(), "{rels}: {to}");
    }
}

// What saving over `path` leaves out once a cell of each of `sheets` changed.
fn left_out(path: &Path, reader: XlsxReader, sheets: &[SheetId]) -> Vec<Unsupported> {
    let mut book = open_xlsx_with(path, reader).unwrap().workbook;
    for sheet in sheets {
        book.set_input(*sheet, CellPos::parse_a1("D10").unwrap(), "5")
            .unwrap();
    }
    let snapshot = book.save_snapshot(path, SaveTarget::Document).unwrap();
    snapshot.dropped().to_vec()
}

// The fast reader's save of `path` with a cell of each of `sheets` changed, which must leave
// nothing out and keep the links of the sheet as the file had them.
fn saved_with_its_links(path: &Path, sheets: &[SheetId]) -> Vec<u8> {
    let rels = part(&std::fs::read(path).unwrap(), DATA_RELS).unwrap();
    assert!(rels.contains(r#"TargetMode="External""#), "{rels}");
    let mut book = opened_editable(path);
    for sheet in sheets {
        book.set_input(*sheet, CellPos::parse_a1("D10").unwrap(), "5")
            .unwrap();
    }
    let expected = cells(&book);
    let saved = save(&book, path);
    assert_eq!(part(&saved, DATA_RELS), Some(rels));
    assert_eq!(cells(&opened_editable(path)), expected);
    saved
}

fn assert_opens_telling(path: &Path, twin: &Path, unread: Unsupported) {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let opened = open_xlsx_with(path, reader).unwrap();
        assert_eq!(opened.fallback, None, "{reader:?}");
        assert!(opened.unsupported.contains(&unread), "{reader:?}");
        let whole = open_xlsx_with(twin, reader).unwrap().workbook;
        assert_eq!(cells(&opened.workbook), cells(&whole), "{reader:?}");
    }
}

const BOTH: [SheetId; 2] = [SheetId(0), SheetId(1)];

#[test]
fn an_external_comments_target_leaves_out_the_notes_and_opens_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let relative = relative_twin(dir.path());
    for (index, target) in ["../comments1.xml", "https://example.com/c.xml"]
        .iter()
        .enumerate()
    {
        let external = dir.path().join(format!("external{index}.xlsx"));
        std::fs::copy(&relative, &external).unwrap();
        with_part_replaced(
            &external,
            DATA_RELS,
            r#"Target="../comments1.xml""#,
            &format!(r#"Target="{target}" TargetMode="External""#),
        );
        assert_opens_telling(&external, &relative, Unsupported::Comments);
        let without_base = left_out(&external, XlsxReader::IronCalc, &BOTH);
        assert!(
            without_base.contains(&Unsupported::Comments),
            "{without_base:?}"
        );
        saved_with_its_links(&external, &BOTH);
    }
}

#[test]
fn an_external_comments_target_opens_a_file_that_holds_no_comments_part() {
    let dir = tempfile::tempdir().unwrap();
    let path = relative_twin(dir.path());
    with_part_replaced(
        &path,
        DATA_RELS,
        r#"Target="../comments1.xml""#,
        r#"Target="https://example.com/c.xml" TargetMode="External""#,
    );
    let mut parts = entries(&std::fs::read(&path).unwrap());
    parts.retain(|(name, _)| name != COMMENTS);
    write_entries(&path, &parts);
    saved_with_its_links(&path, &BOTH);
}

#[test]
fn an_external_table_target_leaves_out_the_table_and_opens_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let relative = dir.path().join("table.xlsx");
    let mut book = Source::new();
    let data = book.add_worksheet().set_name("Data").unwrap();
    data.write_number(1, 0, 3.0).unwrap();
    data.write_number(2, 0, 4.0).unwrap();
    data.add_table(0, 0, 2, 0, &Table::new().set_name("Sales"))
        .unwrap();
    let other = book.add_worksheet().set_name("Other").unwrap();
    other.write_number(0, 0, 7.0).unwrap();
    other
        .write_formula(6, 0, Formula::new("=SUM(Sales[Column1])").set_result("7"))
        .unwrap();
    book.save(&relative).unwrap();

    let external = dir.path().join("external.xlsx");
    std::fs::copy(&relative, &external).unwrap();
    with_part_replaced(
        &external,
        DATA_RELS,
        r#"Target="../tables/table1.xml""#,
        r#"Target="../tables/table1.xml" TargetMode="External""#,
    );
    assert_opens_telling(&external, &relative, Unsupported::Tables);
    // The table cannot be checked against the cells of its sheet, so writing them drops it.
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let dropped = left_out(&external, reader, &[SheetId(0)]);
        assert!(
            dropped.contains(&Unsupported::Tables),
            "{reader:?}: {dropped:?}"
        );
    }
    let saved = saved_with_its_links(&external, &[SheetId(1)]);
    let other = part(&saved, "xl/worksheets/sheet2.xml").unwrap();
    assert!(other.contains("SUM(Sales[Column1])"), "{other}");
}

fn renamed(path: &Path, from: &str, to: &str) {
    let mut parts = entries(&std::fs::read(path).unwrap());
    parts.iter_mut().find(|(entry, _)| entry == from).unwrap().0 = to.to_string();
    write_entries(path, &parts);
}

fn opened_twins(relative: &Path, spelled: &Path) {
    for reader in [XlsxReader::Fast, XlsxReader::IronCalc] {
        let twin = open_xlsx_with(relative, reader).unwrap();
        let opened = open_xlsx_with(spelled, reader).unwrap();
        assert_eq!(opened.fallback, None, "{reader:?}");
        assert_eq!(opened.unsupported, twin.unsupported, "{reader:?}");
        assert_eq!(cells(&opened.workbook), cells(&twin.workbook), "{reader:?}");
    }
}

// Before targets were resolved, `..//comments1.xml` opened the entry `xl//comments1.xml` as
// written; the resolved `xl/comments1.xml` must still find it, and a save keep its name.
#[test]
fn a_part_spelled_with_an_empty_segment_opens_and_saves_where_the_package_keeps_it() {
    let spelled_comments = "xl//comments1.xml";
    let dir = tempfile::tempdir().unwrap();
    let relative = relative_twin(dir.path());
    let spelled = dir.path().join("spelled.xlsx");
    std::fs::copy(&relative, &spelled).unwrap();
    renamed(&spelled, COMMENTS, spelled_comments);
    with_part_replaced(
        &spelled,
        DATA_RELS,
        r#"Target="../comments1.xml""#,
        r#"Target="..//comments1.xml""#,
    );
    let original = std::fs::read(&spelled).unwrap();
    opened_twins(&relative, &spelled);

    for (edit, name) in [(None, "unedited.xlsx"), (Some("5"), "edited.xlsx")] {
        let mut book = opened_editable(&spelled);
        if let Some(input) = edit {
            book.set_input(SheetId(0), CellPos::parse_a1("D10").unwrap(), input)
                .unwrap();
        }
        let expected = cells(&book);
        let target = dir.path().join(name);
        let saved = save(&book, &target);
        assert_eq!(
            part(&saved, spelled_comments),
            part(&original, spelled_comments),
            "{name}"
        );
        assert_eq!(part(&saved, COMMENTS), None, "{name}");
        let rels = part(&saved, DATA_RELS).unwrap();
        assert!(
            rels.contains(r#"Target="..//comments1.xml""#),
            "{name}: {rels}"
        );
        let reopened = open_xlsx(&target).unwrap();
        assert_eq!(reopened.fallback, None, "{name}");
        assert_eq!(cells(&reopened.workbook), expected, "{name}");
    }
}

#[test]
fn a_sheet_spelled_with_an_empty_segment_opens_and_saves_where_the_package_keeps_it() {
    let spelled_sheet = "xl//worksheets/sheet1.xml";
    let dir = tempfile::tempdir().unwrap();
    let relative = relative_twin(dir.path());
    let spelled = dir.path().join("spelled.xlsx");
    std::fs::copy(&relative, &spelled).unwrap();
    renamed(&spelled, "xl/worksheets/sheet1.xml", spelled_sheet);
    renamed(&spelled, DATA_RELS, "xl//worksheets/_rels/sheet1.xml.rels");
    with_part_replaced(
        &spelled,
        "xl/_rels/workbook.xml.rels",
        r#"Target="worksheets/sheet1.xml""#,
        r#"Target="/xl//worksheets/sheet1.xml""#,
    );
    let original = std::fs::read(&spelled).unwrap();
    opened_twins(&relative, &spelled);

    let mut book = opened_editable(&spelled);
    book.set_input(SheetId(0), CellPos::parse_a1("D10").unwrap(), "5")
        .unwrap();
    let expected = cells(&book);
    let target = dir.path().join("edited.xlsx");
    let saved = save(&book, &target);
    assert!(part(&saved, spelled_sheet).unwrap().contains("D10"));
    assert_eq!(part(&saved, "xl/worksheets/sheet1.xml"), None);
    assert_eq!(part(&saved, COMMENTS), part(&original, COMMENTS));
    let reopened = open_xlsx(&target).unwrap();
    assert_eq!(reopened.fallback, None);
    assert_eq!(cells(&reopened.workbook), expected);
}

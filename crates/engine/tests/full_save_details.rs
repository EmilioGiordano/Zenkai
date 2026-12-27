// A save that writes every part, as one into a file of another kind does, keeps the fonts of the
// theme and the properties of the document (#762).
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rust_xlsxwriter::DocProperties;
use zenkai_engine::{Engine, SaveTarget, Workbook, XlsxReader, open_xlsx_with, save_xlsx};
use zenkai_types::{CellPos, SheetId};

const THEME: &str = "xl/theme/theme1.xml";
const CORE: &str = "docProps/core.xml";
const CUSTOM: &str = "docProps/custom.xml";
const READERS: [XlsxReader; 2] = [XlsxReader::Fast, XlsxReader::IronCalc];
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

fn part(path: &Path, name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut entry = archive.by_name(name).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).unwrap();
    Some(text)
}

fn rewrite(path: &Path, change: impl Fn(&str, String) -> Option<String>) {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().to_string();
        let mut content = String::new();
        entry.read_to_string(&mut content).unwrap();
        let Some(content) = change(&name, content) else {
            continue;
        };
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(content.as_bytes()).unwrap();
    }
    drop(archive);
    std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

fn add_part(path: &Path, name: &str, text: &str) {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    let mut writer = zip::ZipWriter::new_append(file).unwrap();
    writer
        .start_file(name, zip::write::FileOptions::default())
        .unwrap();
    writer.write_all(text.as_bytes()).unwrap();
    writer.finish().unwrap();
}

fn file_with_details(dir: &Path) -> PathBuf {
    let path = dir.join("details.xlsx");
    let mut source = rust_xlsxwriter::Workbook::new();
    source.add_worksheet().write_number(0, 0, 1.0).unwrap();
    source.set_properties(
        &DocProperties::new()
            .set_title("Sales & <costs>")
            .set_subject("The year")
            .set_keywords("one, two")
            .set_comment("Two\nlines")
            .set_category("Reports")
            .set_status("Final")
            .set_custom_property("Client", "Acme & Sons")
            .set_custom_property("Number", 7),
    );
    source.save(&path).unwrap();
    path
}

fn open(path: &Path, reader: XlsxReader) -> Workbook {
    let opened = open_xlsx_with(path, reader).unwrap();
    assert_eq!(opened.fallback, None);
    opened.workbook
}

fn save(book: &Workbook, path: &Path) {
    save_xlsx(book.save_snapshot(path, SaveTarget::Document).unwrap()).unwrap();
}

// Another kind of file, so no part is copied.
fn saved_whole(book: &Workbook, dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    save(book, &path);
    assert!(
        part(&path, "xl/metadata.xml").is_some(),
        "parts were copied"
    );
    path
}

fn theme_fonts(path: &Path) -> Vec<(String, String)> {
    let theme = part(path, THEME).unwrap();
    let theme = roxmltree::Document::parse(&theme).unwrap();
    ["majorFont", "minorFont"]
        .iter()
        .flat_map(|group| {
            let group = theme
                .descendants()
                .find(|node| node.has_tag_name((DRAWING, *group)))
                .unwrap();
            group.children().filter(roxmltree::Node::is_element)
        })
        .map(|font| {
            let name = font
                .attribute("script")
                .unwrap_or(font.tag_name().name())
                .to_string();
            (name, font.attribute("typeface").unwrap().to_string())
        })
        .collect()
}

fn properties(path: &Path) -> Vec<Option<String>> {
    let core = part(path, CORE).unwrap();
    let core = roxmltree::Document::parse(&core).unwrap();
    [
        "title",
        "subject",
        "keywords",
        "description",
        "category",
        "contentStatus",
    ]
    .iter()
    .map(|name| {
        core.descendants()
            .find(|node| node.tag_name().name() == *name)
            .and_then(|node| node.text())
            .map(str::to_string)
    })
    .collect()
}

fn lists_custom_properties(path: &Path) -> bool {
    let relationships = part(path, "_rels/.rels").unwrap();
    let types = part(path, "[Content_Types].xml").unwrap();
    relationships.contains("relationships/custom-properties\"")
        && relationships.contains(CUSTOM)
        && types.contains("/docProps/custom.xml")
        && types.contains("officedocument.custom-properties+xml")
}

#[test]
fn a_whole_save_keeps_the_fonts_of_the_theme() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_details(dir.path());
    let fonts = theme_fonts(&source);
    assert!(fonts.contains(&("latin".to_string(), "Calibri".to_string())));
    for reader in READERS {
        let saved = saved_whole(&open(&source, reader), dir.path(), "whole.xlsm");
        assert_eq!(theme_fonts(&saved), fonts, "{reader:?}");
        std::fs::remove_file(saved).unwrap();
    }
}

#[test]
fn a_whole_save_keeps_the_properties_of_the_document() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_details(dir.path());
    let expected = properties(&source);
    assert!(expected.iter().all(Option::is_some), "{expected:?}");
    for reader in READERS {
        let saved = saved_whole(&open(&source, reader), dir.path(), "whole.xlsm");
        assert_eq!(properties(&saved), expected, "{reader:?}");
        std::fs::remove_file(saved).unwrap();
    }
}

#[test]
fn a_whole_save_keeps_the_custom_properties() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_details(dir.path());
    assert!(lists_custom_properties(&source));
    for reader in READERS {
        let saved = saved_whole(&open(&source, reader), dir.path(), "whole.xlsm");
        assert_eq!(part(&saved, CUSTOM), part(&source, CUSTOM), "{reader:?}");
        assert!(lists_custom_properties(&saved), "{reader:?}");
        std::fs::remove_file(saved).unwrap();
    }
}

// The file they came from may be gone, and the saved one is edited and written whole again.
#[test]
fn the_details_are_kept_without_the_first_file_and_through_a_second_save() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_details(dir.path());
    let (fonts, expected, custom) = (
        theme_fonts(&source),
        properties(&source),
        part(&source, CUSTOM),
    );
    let mut book = open(&source, XlsxReader::Fast);
    std::fs::remove_file(&source).unwrap();
    let first = saved_whole(&book, dir.path(), "first.xlsm");
    book.set_input(SheetId(0), CellPos::default(), "2").unwrap();
    save(&book, &first);
    let second = saved_whole(&open(&first, XlsxReader::Fast), dir.path(), "second.xlsx");
    for saved in [first, second] {
        assert_eq!(theme_fonts(&saved), fonts);
        assert_eq!(properties(&saved), expected);
        assert_eq!(part(&saved, CUSTOM), custom);
    }
}

#[test]
fn a_file_without_the_details_is_saved_without_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.xlsx");
    save(&Workbook::new_empty().unwrap(), &path);
    let saved = saved_whole(&open(&path, XlsxReader::Fast), dir.path(), "whole.xlsm");
    assert_eq!(theme_fonts(&saved), theme_fonts(&path));
    assert_eq!(properties(&saved), vec![None; 6]);
    assert_eq!(part(&saved, CUSTOM), None);
    assert!(!lists_custom_properties(&saved));
}

#[test]
fn the_details_pass_through_a_recovery_copy() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_details(dir.path());
    let copy = dir.path().join("recovery.tmp");
    let mut book = open(&source, XlsxReader::Fast);
    book.set_input(SheetId(0), CellPos::default(), "2").unwrap();
    std::fs::remove_file(&source).unwrap();
    save_xlsx(book.save_snapshot(&copy, SaveTarget::Copy).unwrap()).unwrap();
    let saved = saved_whole(&open(&copy, XlsxReader::Fast), dir.path(), "whole.xlsm");
    assert!(properties(&saved).iter().all(Option::is_some));
    assert!(lists_custom_properties(&saved));
}

// Not every program names the part as Excel does.
#[test]
fn the_properties_are_read_from_the_part_the_package_names() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_details(dir.path());
    let expected = properties(&source);
    let core = part(&source, CORE).unwrap();
    rewrite(&source, |name, text| {
        Some(match name {
            "_rels/.rels" => text.replace(CORE, "docProps/other.xml"),
            CORE => text.replace("Sales", "Old"),
            _ => text,
        })
    });
    add_part(&source, "docProps/other.xml", &core);
    let saved = saved_whole(&open(&source, XlsxReader::Fast), dir.path(), "whole.xlsm");
    assert_eq!(properties(&saved), expected);
}

#[test]
fn a_detail_that_cannot_be_read_is_left_out_and_the_others_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let new = dir.path().join("new.xlsx");
    save(&Workbook::new_empty().unwrap(), &new);
    let default_fonts = theme_fonts(&new);
    for (number, custom) in [
        "<!DOCTYPE Properties SYSTEM \"http://host/x\"><Properties/>",
        "<Properties>&unknown;</Properties>",
        "<styleSheet/>",
        "<q:Properties/>",
    ]
    .into_iter()
    .enumerate()
    {
        let source = file_with_details(dir.path());
        let expected = properties(&source);
        rewrite(&source, |name, text| {
            Some(match name {
                CUSTOM => custom.to_string(),
                THEME => text
                    .replace("<a:minorFont>", "<a:otherFont>")
                    .replace("</a:minorFont>", "</a:otherFont>"),
                _ => text,
            })
        });
        let book = open(&source, XlsxReader::Fast);
        let saved = saved_whole(&book, dir.path(), &format!("whole{number}.xlsm"));
        assert_eq!(part(&saved, CUSTOM), None, "{custom}");
        assert!(!lists_custom_properties(&saved), "{custom}");
        assert_eq!(theme_fonts(&saved), default_fonts, "{custom}");
        assert_eq!(properties(&saved), expected, "{custom}");
    }
}

#[test]
fn a_theme_name_with_marks_of_xml_gives_a_file_that_opens() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_details(dir.path());
    let fonts = theme_fonts(&source);
    rewrite(&source, |name, text| {
        Some(match name {
            THEME => text.replacen(
                "name=\"Office Theme\"",
                "name=\"R&amp;D &lt;a:fontScheme\"",
                1,
            ),
            _ => text,
        })
    });
    assert!(part(&source, THEME).unwrap().contains("R&amp;D"));
    let saved = saved_whole(&open(&source, XlsxReader::Fast), dir.path(), "whole.xlsm");
    assert_eq!(theme_fonts(&saved), fonts);
    open(&saved, XlsxReader::Fast);
}

// The fonts are written again from what was read, so nothing else of a file gets in.
#[test]
fn a_theme_with_other_content_in_its_fonts_gives_a_file_that_opens() {
    let dir = tempfile::tempdir().unwrap();
    let source = file_with_details(dir.path());
    rewrite(&source, |name, text| {
        Some(match name {
            THEME => text
                .replacen(
                    "<a:minorFont>",
                    "<a:minorFont xmlns:q=\"urn:q\"><q:other q:id=\"rId9\"/>",
                    1,
                )
                .replacen(
                    "typeface=\"Calibri\"",
                    "typeface=\"A &amp; &lt;B&quot;\"",
                    1,
                ),
            _ => text,
        })
    });
    let saved = saved_whole(&open(&source, XlsxReader::Fast), dir.path(), "whole.xlsm");
    assert!(!part(&saved, THEME).unwrap().contains("rId9"));
    assert!(theme_fonts(&saved).contains(&("latin".to_string(), "A & <B\"".to_string())));
    open(&saved, XlsxReader::Fast);
}

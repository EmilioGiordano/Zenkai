// Shared by the engine tests; each uses some of it.
#![allow(clippy::unwrap_used, dead_code)]

#[path = "../../../../test-support/pixel_png.rs"]
pub mod pixel_png;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::Path;

// What a saved file holds, without the time it was saved.
pub fn parts(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let bytes = std::fs::read(path).unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut content = Vec::new();
            entry.read_to_end(&mut content).unwrap();
            if entry.name() == "docProps/core.xml" {
                content = without_save_time(content);
            }
            (entry.name().to_string(), content)
        })
        .collect()
}

// Each save stamps the time it ran, and the two saves compared can fall on different seconds.
fn without_save_time(core: Vec<u8>) -> Vec<u8> {
    let text = String::from_utf8(core).unwrap();
    let start = text.find("<dcterms:modified").unwrap();
    let end = text.find("</dcterms:modified>").unwrap();
    format!("{}{}", &text[..start], &text[end..]).into_bytes()
}

// The `<xf>` elements of cellXfs as written, in order.
pub fn cell_xfs(styles: &str) -> Vec<String> {
    let document = roxmltree::Document::parse(styles).unwrap();
    let list = document
        .root_element()
        .children()
        .find(|node| node.has_tag_name("cellXfs"))
        .unwrap();
    list.children()
        .filter(roxmltree::Node::is_element)
        .map(|node| styles[node.range()].to_string())
        .collect()
}

// Every list's count attribute says how many items it holds.
pub fn assert_counts_match(styles: &str) {
    let document = roxmltree::Document::parse(styles).unwrap();
    for list in document.root_element().children().filter(|node| {
        ["numFmts", "fonts", "fills", "borders", "cellXfs"]
            .iter()
            .any(|name| node.has_tag_name(*name))
    }) {
        let items = list.children().filter(roxmltree::Node::is_element).count();
        let declared: usize = list.attribute("count").unwrap().parse().unwrap();
        assert_eq!(declared, items, "{}", list.tag_name().name());
    }
}

// Nothing in the header of a table names its column then, so the save leaves the table out.
pub fn lose_header(
    book: &mut zenkai_engine::Workbook,
    sheet: zenkai_types::SheetId,
    header: zenkai_types::CellPos,
) {
    use zenkai_engine::Engine;

    let beside = zenkai_types::CellPos::parse_a1("XFD9000").unwrap();
    book.set_input(sheet, beside, "=1/0").unwrap();
    let copied = book
        .copy(sheet, zenkai_types::Range::new(beside, beside))
        .unwrap();
    book.undo().unwrap();
    book.paste(sheet, header, &copied, false).unwrap();
}

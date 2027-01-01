// Shared by the engine tests; each uses some of it.
#![allow(clippy::unwrap_used, dead_code)]

#[path = "../../../../test-support/pixel_png.rs"]
pub mod pixel_png;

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

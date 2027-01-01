// What a saved file holds, part by part.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::Path;

use zenkai_types::CellPos;

use super::sheets::{Case, Kind};
use crate::save::{SaveTarget, save_xlsx};
use crate::workbook::{Engine, Workbook};

pub(super) const UNTOUCHED: &str = "xl/worksheets/sheet3.xml";

pub(super) type Parts = BTreeMap<String, String>;

pub(super) fn entries(bytes: &[u8]) -> Vec<(String, String)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|index| {
            let mut entry = archive.by_index(index).unwrap();
            let mut text = String::new();
            entry.read_to_string(&mut text).unwrap();
            (entry.name().to_string(), text)
        })
        .collect()
}

pub(super) fn parts(bytes: &[u8]) -> Parts {
    let mut parts: Parts = entries(bytes).into_iter().collect();
    let core = parts.get_mut("docProps/core.xml").unwrap();
    *core = without_save_time(core);
    parts
}

// Two saves compared can fall on different seconds.
fn without_save_time(core: &str) -> String {
    let start = core.find("<dcterms:modified").unwrap();
    let end = core.find("</dcterms:modified>").unwrap();
    format!("{}{}", &core[..start], &core[end..])
}

// The file as each way to save writes it: every part from the model, and only what changed, with
// the rest copied from the file the workbook was opened from. Only the second has the notes.
pub(super) struct Files {
    pub(super) whole: Parts,
    pub(super) patched: Parts,
}

impl Files {
    pub(super) fn of(book: &Workbook, dir: &Path) -> Files {
        let path = dir.join("saved.xlsx");
        save_xlsx(book.save_snapshot(&path, SaveTarget::Copy).unwrap()).unwrap();
        Files {
            whole: parts(&book.to_xlsx().unwrap()),
            patched: parts(&std::fs::read(&path).unwrap()),
        }
    }

    pub(super) fn difference(&self, other: &Files) -> Option<String> {
        part_difference(&self.whole, &other.whole)
            .or_else(|| part_difference(&self.patched, &other.patched))
    }
}

fn part_difference(one: &Parts, two: &Parts) -> Option<String> {
    one.keys()
        .chain(two.keys())
        .find(|name| one.get(*name) != two.get(*name))
        .map(|name| format!("{name}:\n{:?}\nand\n{:?}", one.get(name), two.get(name)))
}

fn elements<'a>(xml: &'a str, left_out: &[&str]) -> Vec<&'a str> {
    let document = roxmltree::Document::parse(xml).unwrap();
    let children = document.root_element().children();
    children
        .filter(|node| node.is_element() && !left_out.contains(&node.tag_name().name()))
        .map(|node| &xml[node.range()])
        .collect()
}

// What a sort leaves in place in the file: the sheet without its cells, its links, where it was
// being looked at, its filter, which remembers the sort, and its columns, which each way to save
// spells its own way; its tables, and the names of the workbook.
pub(super) fn beside_cells(parts: &Parts) -> Vec<&str> {
    let moved = [
        "sheetData",
        "hyperlinks",
        "dimension",
        "sheetViews",
        "autoFilter",
        "cols",
    ];
    let mut beside = elements(&parts["xl/worksheets/sheet1.xml"], &moved);
    let of_workbook = elements(&parts["xl/workbook.xml"], &["bookViews"]);
    beside.extend(of_workbook);
    let tables = parts
        .iter()
        .filter(|(name, _)| name.starts_with("xl/tables/"));
    beside.extend(tables.map(|(_, text)| text.as_str()));
    beside
}

fn texts_of(node: roxmltree::Node) -> String {
    node.descendants()
        .filter(roxmltree::Node::is_text)
        .filter_map(|text| text.text())
        .collect()
}

// Where the file has each note and link, by the label it was written with.
pub(super) fn carried(parts: &Parts) -> BTreeMap<(Kind, String), CellPos> {
    let mut found = BTreeMap::new();
    for (name, element, kind) in [
        ("xl/comments1.xml", "comment", Kind::Note),
        ("xl/worksheets/sheet1.xml", "hyperlink", Kind::Link),
    ] {
        let Some(xml) = parts.get(name) else {
            continue;
        };
        let document = roxmltree::Document::parse(xml).unwrap();
        for node in document
            .descendants()
            .filter(|node| node.tag_name().name() == element)
        {
            let text = match kind {
                Kind::Note => texts_of(node),
                Kind::Link => node.attribute("tooltip").unwrap().to_string(),
            };
            // A note starts with its author.
            let label = text.rsplit(['\n', ':']).next().unwrap().trim().to_string();
            let at = CellPos::parse_a1(node.attribute("ref").unwrap()).unwrap();
            assert_eq!(found.insert((kind, label), at), None);
        }
    }
    found
}

// The labels a file of `case` has, each on the cell that `landed` gives for its own.
pub(super) fn expected_carried(
    case: &Case,
    landed: impl Fn(CellPos) -> CellPos,
) -> BTreeMap<(Kind, String), CellPos> {
    case.carried()
        .map(|(kind, at)| ((kind, Case::label(at.row.get())), landed(at)))
        .collect()
}

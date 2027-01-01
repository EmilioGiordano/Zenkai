use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};

use ironcalc::import::{PartEntries, relationship_part_name};
use roxmltree::Node;

use crate::base::{CONTENT_TYPES_PART, MAIN_NAMESPACE, WORKBOOK_RELS_PART, main_child, spliced};
use crate::layout::{PartNames, names_in_order, part_names_of};
use crate::links::{MAX_RELATIONSHIPS_BYTES, relationships_part};
use crate::package::read_entry;
use crate::sheet_list::known_parts;
use crate::stream::{Budgets, CompressedMeter, read_part};
use crate::verify::check_xml;
use crate::{ReadError, WORKBOOK_PART, limits};

// The parts stay in memory as long as the workbook. A link holds the cells of the other
// workbook the formulas read, about 40 bytes each, so this is 1.6 million of them.
pub const MAX_EXTERNAL_LINK_BYTES: usize = 64 * 1024 * 1024;
// Real workbooks link to tens of others. Every link is up to two parts of the package, of which
// a file may have `limits::MAX_ENTRIES`.
pub const MAX_EXTERNAL_LINKS: usize = 1024;

pub(crate) const OFFICE_RELATIONSHIPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const PACKAGE_RELATIONSHIPS: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships";
pub(crate) const CONTENT_TYPES: &str =
    "http://schemas.openxmlformats.org/package/2006/content-types";
const LINK_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.externalLink+xml";

// A part of a link to another workbook and its relationships part, as a file holds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalLink {
    pub xml: Vec<u8>,
    // A link to a DDE source has none.
    pub relationships: Option<Vec<u8>>,
}

// What the workbook part lists: `[1]` in a formula is the first link.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalLinks {
    pub listed: usize,
    // By place in the list, None for one that cannot go into another file as it is. Empty when
    // there are more than `MAX_EXTERNAL_LINKS`.
    pub parts: Vec<Option<ExternalLink>>,
}

fn unreadable(error: impl ToString) -> ReadError {
    ReadError::Unreadable(error.to_string())
}

// Only relationships that point out of the package can go into another one.
fn all_external(relationships: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(relationships) else {
        return false;
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    roxmltree::Document::parse(text).is_ok_and(|document| {
        document
            .descendants()
            .filter(|node| node.has_tag_name("Relationship"))
            .all(|node| node.attribute("TargetMode") == Some("External"))
    })
}

pub(crate) struct Package<R> {
    archive: zip::ZipArchive<R>,
    entries: PartEntries,
    names: HashSet<String>,
    meter: CompressedMeter,
    budgets: Budgets,
    bytes_left: usize,
}

impl<R: Read + Seek> Package<R> {
    pub(crate) fn new(
        mut archive: zip::ZipArchive<R>,
        meter: CompressedMeter,
        bytes_left: usize,
    ) -> Result<Package<R>, ReadError> {
        limits::check_archive(&mut archive)?;
        let names = names_in_order(&mut archive)?;
        if part_names_of(&names) == PartNames::Duplicated {
            return Err(unreadable("the file holds a part twice"));
        }
        Ok(Package {
            archive,
            entries: PartEntries::default(),
            names: names.into_iter().collect(),
            meter,
            budgets: Budgets::production(),
            bytes_left,
        })
    }

    pub(crate) fn text(&mut self, part: &str) -> Result<String, ReadError> {
        let name = self.entries.entry_name(&mut self.archive, part)?;
        let entry = self.archive.by_name(&name).map_err(unreadable)?;
        let bytes = read_entry(entry, &self.meter, &self.budgets)?;
        String::from_utf8(bytes).map_err(unreadable)
    }

    // None for a part the package lacks. The declared size is spent before the part is read,
    // so a list naming a damaged part many times inflates no more than the budget.
    pub(crate) fn capped(&mut self, part: &str, cap: usize) -> Result<Option<Vec<u8>>, ReadError> {
        let name = self.entries.entry_name(&mut self.archive, part)?;
        if !self.names.contains(&name) {
            return Ok(None);
        }
        let entry = self.archive.by_name(&name).map_err(unreadable)?;
        let declared = usize::try_from(entry.size())
            .ok()
            .filter(|size| *size <= cap.min(self.bytes_left))
            .ok_or_else(|| unreadable(format!("{name} is too large to keep")))?;
        self.bytes_left -= declared;
        let bytes = read_part(
            entry.take(declared as u64 + 1),
            &self.meter,
            &name,
            &self.budgets,
        )?;
        if bytes.len() > declared {
            return Err(unreadable(format!("{name} is larger than it says")));
        }
        check_xml(bytes.as_slice())?;
        Ok(Some(bytes))
    }

    fn link(&mut self, part: &str) -> Result<ExternalLink, ReadError> {
        let xml = self
            .capped(part, MAX_EXTERNAL_LINK_BYTES)?
            .ok_or_else(|| unreadable(format!("{part} is missing")))?;
        let relationships = self.capped(&relationships_part(part), MAX_RELATIONSHIPS_BYTES)?;
        if relationships.as_deref().is_some_and(|r| !all_external(r)) {
            return Err(unreadable(format!("{part} points at parts of its package")));
        }
        Ok(ExternalLink { xml, relationships })
    }
}

pub fn external_links<R: Read + Seek>(source: R) -> Result<ExternalLinks, ReadError> {
    let meter = CompressedMeter::new();
    let archive = zip::ZipArchive::new(meter.wrap(source)).map_err(unreadable)?;
    let mut package = Package::new(archive, meter, MAX_EXTERNAL_LINK_BYTES)?;
    let workbook = package.text(WORKBOOK_PART)?;
    let workbook = roxmltree::Document::parse(&workbook).map_err(unreadable)?;
    let ids: Vec<Option<&str>> = main_child(&workbook, "externalReferences")?
        .iter()
        .flat_map(|list| list.children())
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "externalReference")))
        .map(|node| node.attribute((OFFICE_RELATIONSHIPS, "id")))
        .collect();
    if ids.len() > MAX_EXTERNAL_LINKS {
        tracing::warn!(
            listed = ids.len(),
            "too many links to other workbooks to put into another file"
        );
        return Ok(ExternalLinks {
            listed: ids.len(),
            parts: Vec::new(),
        });
    }
    let relationships = package.text(WORKBOOK_RELS_PART)?;
    let relationships = roxmltree::Document::parse(&relationships).map_err(unreadable)?;
    let mut by_id: HashMap<&str, Node<'_, '_>> = HashMap::new();
    for node in relationships
        .descendants()
        .filter(|node| node.has_tag_name("Relationship"))
    {
        if let Some(id) = node.attribute("Id") {
            by_id.entry(id).or_insert(node);
        }
    }
    let part_of = |id: Option<&str>| {
        id.and_then(|id| by_id.get(id))
            .and_then(|node| {
                relationship_part_name(
                    WORKBOOK_PART,
                    node.attribute("Target")?,
                    node.attribute("TargetMode"),
                )
            })
            .ok_or_else(|| unreadable("a link to another workbook names no part"))
    };
    let parts = ids
        .iter()
        .map(|id| match part_of(*id).and_then(|part| package.link(&part)) {
            Ok(link) => Some(link),
            Err(error) => {
                tracing::warn!(%error, "a link to another workbook cannot go into another file");
                None
            }
        })
        .collect();
    Ok(ExternalLinks {
        listed: ids.len(),
        parts,
    })
}

pub(crate) fn before_the_end(text: &str, added: String) -> Result<String, ReadError> {
    let document = roxmltree::Document::parse(text).map_err(unreadable)?;
    let root = document.root_element().range();
    // Nothing but the name follows `</` in the end tag that closes the range.
    let end = text[root.clone()]
        .rfind("</")
        .filter(|_| !text[root.clone()].ends_with("/>"))
        .map(|end| root.start + end)
        .ok_or_else(|| unreadable("a part of the package holds nothing"))?;
    Ok(format!("{}{added}{}", &text[..end], &text[end..]))
}

// The parts of a package that list what it holds.
#[derive(Clone, Debug)]
pub struct PackageLists {
    pub workbook: String,
    pub relationships: String,
    pub content_types: String,
}

impl PackageLists {
    pub const PARTS: [&str; 3] = [WORKBOOK_PART, WORKBOOK_RELS_PART, CONTENT_TYPES_PART];

    // In the order of `PARTS`.
    pub fn into_parts(self) -> [Vec<u8>; 3] {
        [self.workbook, self.relationships, self.content_types].map(String::into_bytes)
    }

    // Lists `links` after the ones the package has. Returns the parts to write with it, under
    // names that are not in `taken`.
    pub fn add_links(
        &mut self,
        links: Vec<ExternalLink>,
        taken: &[String],
    ) -> Result<Vec<(String, Vec<u8>)>, ReadError> {
        let taken = known_parts(
            taken,
            &roxmltree::Document::parse(&self.content_types).map_err(unreadable)?,
            &roxmltree::Document::parse(&self.relationships).map_err(unreadable)?,
        );
        let free_names = (1..)
            .map(|number| format!("xl/externalLinks/externalLink{number}.xml"))
            .filter(|name| {
                !taken.contains(&name.to_ascii_lowercase())
                    && !taken.contains(&relationships_part(name).to_ascii_lowercase())
            });
        let free_ids: Vec<String> = {
            let document = roxmltree::Document::parse(&self.relationships).map_err(unreadable)?;
            let ids: HashSet<&str> = document
                .descendants()
                .filter_map(|node| node.attribute("Id"))
                .collect();
            (1..)
                .map(|number| format!("rIdLink{number}"))
                .filter(|id| !ids.contains(id.as_str()))
                .take(links.len())
                .collect()
        };
        let (mut listed, mut relationships, mut types) =
            (String::new(), String::new(), String::new());
        let mut parts = Vec::new();
        for ((link, id), name) in links.into_iter().zip(free_ids).zip(free_names) {
            listed.push_str(&format!(
                r#"<externalReference xmlns="{MAIN_NAMESPACE}" xmlns:r="{OFFICE_RELATIONSHIPS}" r:id="{id}"/>"#
            ));
            relationships.push_str(&format!(
                r#"<Relationship xmlns="{PACKAGE_RELATIONSHIPS}" Id="{id}" Type="{OFFICE_RELATIONSHIPS}/externalLink" Target="/{name}"/>"#
            ));
            types.push_str(&format!(
                r#"<Override xmlns="{CONTENT_TYPES}" PartName="/{name}" ContentType="{LINK_CONTENT_TYPE}"/>"#
            ));
            if let Some(bytes) = link.relationships {
                parts.push((relationships_part(&name), bytes));
            }
            parts.push((name, link.xml));
        }
        self.workbook = with_references(&self.workbook, &listed)?;
        self.relationships = before_the_end(&self.relationships, relationships)?;
        self.content_types = before_the_end(&self.content_types, types)?;
        Ok(parts)
    }
}

// Formulas name a link by its place in the list, so the ones there stay first.
fn with_references(workbook: &str, added: &str) -> Result<String, ReadError> {
    let document = roxmltree::Document::parse(workbook).map_err(unreadable)?;
    let edit = match main_child(&document, "externalReferences")? {
        Some(list) => match list.last_child() {
            Some(last) => (last.range().end..last.range().end, added.to_string()),
            None => (list.range(), whole_list(added)),
        },
        None => {
            let before = match main_child(&document, "functionGroups")? {
                Some(groups) => Some(groups),
                None => main_child(&document, "sheets")?,
            };
            let at = before
                .ok_or_else(|| unreadable("the workbook part lists no sheets"))?
                .range()
                .end;
            (at..at, whole_list(added))
        }
    };
    String::from_utf8(spliced(workbook, vec![edit])).map_err(unreadable)
}

fn whole_list(references: &str) -> String {
    format!(r#"<externalReferences xmlns="{MAIN_NAMESPACE}">{references}</externalReferences>"#)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lists(workbook: &str) -> PackageLists {
        PackageLists {
            workbook: format!(r#"<x:workbook xmlns:x="{MAIN_NAMESPACE}">{workbook}</x:workbook>"#),
            relationships: format!(
                r#"<Relationships xmlns="{PACKAGE_RELATIONSHIPS}"><Relationship Id="rIdLink1"/></Relationships>"#
            ),
            content_types: format!(r#"<Types xmlns="{CONTENT_TYPES}"></Types>"#),
        }
    }

    fn link() -> ExternalLink {
        ExternalLink {
            xml: b"<externalLink/>".to_vec(),
            relationships: Some(b"<Relationships/>".to_vec()),
        }
    }

    #[test]
    fn what_is_added_goes_inside_the_root_whatever_follows_it() {
        let root = "<Types><Override/><!-- </Types> --></Types >";
        for after in ["", "\n<!-- </Types> -->", "<?x </Types>?>"] {
            let written = before_the_end(&format!("{root}{after}"), "<New/>".to_string()).unwrap();
            let expected = "<Types><Override/><!-- </Types> --><New/></Types >";
            assert_eq!(written, format!("{expected}{after}"));
        }
        for empty in ["<Types/>", "<Types/><!-- </Types> -->", ""] {
            assert!(before_the_end(empty, String::new()).is_err(), "{empty}");
        }
    }

    #[test]
    fn links_are_listed_after_the_ones_there_and_where_the_schema_puts_them() {
        for (workbook, before) in [
            ("<x:sheets/><x:definedNames/>", 1),
            ("<x:sheets/><x:functionGroups/><x:definedNames/>", 2),
        ] {
            let mut lists = lists(workbook);
            let taken = ["xl/externallinks/EXTERNALLINK1.xml".to_string()];
            let parts = lists.add_links(vec![link()], &taken).unwrap();
            let document = roxmltree::Document::parse(&lists.workbook).unwrap();
            let children: Vec<&str> = document
                .root_element()
                .children()
                .map(|node| node.tag_name().name())
                .collect();
            assert_eq!(children[before], "externalReferences");
            assert_eq!(children.last(), Some(&"definedNames"));
            assert_eq!(parts[1].0, "xl/externalLinks/externalLink2.xml");
            assert!(lists.relationships.contains(r#"Id="rIdLink2""#));
        }
        for listed in [
            "<x:sheets/><x:externalReferences/>",
            "<x:sheets/><x:externalReferences><x:externalReference/></x:externalReferences>",
        ] {
            let mut lists = lists(listed);
            lists.add_links(vec![link()], &[]).unwrap();
            let document = roxmltree::Document::parse(&lists.workbook).unwrap();
            let list = main_child(&document, "externalReferences")
                .unwrap()
                .unwrap();
            let last = list.last_element_child().unwrap();
            assert!(last.attribute((OFFICE_RELATIONSHIPS, "id")).is_some());
            assert!(last.has_tag_name((MAIN_NAMESPACE, "externalReference")));
        }
    }

    // The formulas with `[1]` would read the new link in place of the one that has its name.
    #[test]
    fn a_new_link_does_not_take_a_name_the_package_already_uses() {
        let added_to = |mut lists: PackageLists, taken: &[&str]| {
            let taken: Vec<String> = taken.iter().map(|name| name.to_string()).collect();
            let parts = lists.add_links(vec![link()], &taken).unwrap();
            parts[1].0.clone()
        };
        let first = "xl/externalLinks/externalLink1.xml";
        let second = "xl/externalLinks/externalLink2.xml";
        assert_eq!(added_to(lists("<x:sheets/>"), &[]), first);
        for held in [
            "xl\\externalLinks\\externalLink1.xml",
            "xl/x/../externalLinks/externalLink1.xml",
            "xl/externalLinks\\_rels/externalLink1.xml.rels",
        ] {
            assert_eq!(added_to(lists("<x:sheets/>"), &[held]), second, "{held}");
        }
        let mut named = lists("<x:sheets/>");
        named.relationships = named.relationships.replace(
            "</",
            r#"<Relationship Id="a" Target="externalLinks/externalLink1.xml"/></"#,
        );
        assert_eq!(added_to(named, &[]), second);
        let mut overridden = lists("<x:sheets/>");
        overridden.content_types = overridden
            .content_types
            .replace("</", &format!(r#"<Override PartName="/{first}"/></"#));
        assert_eq!(added_to(overridden, &[]), second);
    }

    #[test]
    fn a_link_nested_past_the_cap_is_not_kept_whatever_its_name() {
        let kept = |levels: usize| {
            let link = format!("{}{}", "<a>".repeat(levels), "</a>".repeat(levels));
            let workbook = format!(
                r#"<workbook xmlns="{MAIN_NAMESPACE}" xmlns:r="{OFFICE_RELATIONSHIPS}"><externalReferences><externalReference r:id="rId1"/></externalReferences></workbook>"#
            );
            let relationships = format!(
                r#"<Relationships xmlns="{PACKAGE_RELATIONSHIPS}"><Relationship Id="rId1" Target="other/link1.dat"/></Relationships>"#
            );
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let options = zip::write::FileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, body) in [
                (WORKBOOK_PART, workbook),
                (WORKBOOK_RELS_PART, relationships),
                ("xl/other/link1.dat", link),
            ] {
                writer.start_file(name, options).unwrap();
                std::io::Write::write_all(&mut writer, body.as_bytes()).unwrap();
            }
            let links = external_links(writer.finish().unwrap()).unwrap();
            assert_eq!(links.listed, 1);
            links.parts[0].is_some()
        };
        assert!(kept(crate::nesting::MAX_XML_DEPTH));
        assert!(!kept(crate::nesting::MAX_XML_DEPTH + 1));
    }

    #[test]
    fn a_link_that_points_into_its_package_does_not_leave_it() {
        let internal = br#"<Relationships><Relationship Target="a.xml"/></Relationships>"#;
        let external =
            br#"<Relationships><Relationship Target="a" TargetMode="External"/></Relationships>"#;
        assert!(!all_external(internal));
        assert!(all_external(external));
        assert!(!all_external(b"<Relationships>"));
    }
}

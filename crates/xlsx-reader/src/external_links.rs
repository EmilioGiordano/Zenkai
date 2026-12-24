use std::collections::HashSet;
use std::io::{Read, Seek};

use ironcalc::import::{PartEntries, relationship_part_name};

use crate::base::{CONTENT_TYPES_PART, MAIN_NAMESPACE, WORKBOOK_RELS_PART, main_child, spliced};
use crate::layout::{PartNames, names_in_order, part_names_of};
use crate::links::{MAX_RELATIONSHIPS_BYTES, relationships_part};
use crate::package::read_entry;
use crate::stream::{Budgets, CompressedMeter, read_part};
use crate::verify::check_xml;
use crate::{ReadError, WORKBOOK_PART, limits};

// The parts stay in memory as long as the workbook. A link holds the cells of the other
// workbook the formulas read, about 40 bytes each, so this is 1.6 million of them.
pub const MAX_EXTERNAL_LINK_BYTES: usize = 64 * 1024 * 1024;

const OFFICE_RELATIONSHIPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE_RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CONTENT_TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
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
    // None when one of them cannot go into another file as it is.
    pub parts: Option<Vec<ExternalLink>>,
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

struct Package<'a, R> {
    archive: &'a mut zip::ZipArchive<R>,
    entries: PartEntries,
    names: HashSet<String>,
    meter: CompressedMeter,
    budgets: Budgets,
    bytes_left: usize,
}

impl<R: Read + Seek> Package<'_, R> {
    fn text(&mut self, part: &str) -> Result<String, ReadError> {
        let name = self.entries.entry_name(self.archive, part)?;
        let entry = self.archive.by_name(&name).map_err(unreadable)?;
        let bytes = read_entry(entry, &self.meter, &self.budgets)?;
        String::from_utf8(bytes).map_err(unreadable)
    }

    // None for a part the package lacks.
    fn capped(&mut self, part: &str, cap: usize) -> Result<Option<Vec<u8>>, ReadError> {
        let name = self.entries.entry_name(self.archive, part)?;
        if !self.names.contains(&name) {
            return Ok(None);
        }
        let entry = self.archive.by_name(&name).map_err(unreadable)?;
        let cap = cap.min(self.bytes_left);
        // The declared size may lie; one byte past the cap is enough to refuse the part.
        let bytes = read_part(
            entry.take(cap as u64 + 1),
            &self.meter,
            &name,
            &self.budgets,
        )?;
        if bytes.len() > cap {
            return Err(unreadable(format!("{name} is too large to keep")));
        }
        self.bytes_left -= bytes.len();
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
    let mut archive = zip::ZipArchive::new(meter.wrap(source)).map_err(unreadable)?;
    limits::check_archive(&mut archive)?;
    let names = names_in_order(&mut archive)?;
    if part_names_of(&names) == PartNames::Duplicated {
        return Err(unreadable("the file holds a part twice"));
    }
    let mut package = Package {
        archive: &mut archive,
        entries: PartEntries::default(),
        names: names.into_iter().collect(),
        meter,
        budgets: Budgets::production(),
        bytes_left: MAX_EXTERNAL_LINK_BYTES,
    };
    let workbook = package.text(WORKBOOK_PART)?;
    let workbook = roxmltree::Document::parse(&workbook).map_err(unreadable)?;
    let ids: Vec<Option<&str>> = main_child(&workbook, "externalReferences")?
        .iter()
        .flat_map(|list| list.children())
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "externalReference")))
        .map(|node| node.attribute((OFFICE_RELATIONSHIPS, "id")))
        .collect();
    let relationships = package.text(WORKBOOK_RELS_PART)?;
    let relationships = roxmltree::Document::parse(&relationships).map_err(unreadable)?;
    let part_of = |id: Option<&str>| {
        relationships
            .descendants()
            .filter(|node| node.has_tag_name("Relationship"))
            .find(|node| node.attribute("Id").is_some() && node.attribute("Id") == id)
            .and_then(|node| {
                relationship_part_name(
                    WORKBOOK_PART,
                    node.attribute("Target")?,
                    node.attribute("TargetMode"),
                )
            })
            .ok_or_else(|| unreadable("a link to another workbook names no part"))
    };
    let parts: Result<Vec<ExternalLink>, ReadError> =
        ids.iter().map(|id| package.link(&part_of(*id)?)).collect();
    let parts = match parts {
        Ok(parts) => Some(parts),
        Err(error) => {
            tracing::warn!(%error, "the links to other workbooks cannot go into another file");
            None
        }
    };
    Ok(ExternalLinks {
        listed: ids.len(),
        parts,
    })
}

fn before_the_end(text: &str, added: String) -> Result<String, ReadError> {
    let end = text
        .rfind("</")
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

    // Lists `links` after the ones the package has. Returns the parts to write with it, under
    // names that are not in `taken`.
    pub fn add_links(
        &mut self,
        links: Vec<ExternalLink>,
        taken: &[String],
    ) -> Result<Vec<(String, Vec<u8>)>, ReadError> {
        let taken: HashSet<String> = taken.iter().map(|name| name.to_ascii_lowercase()).collect();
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

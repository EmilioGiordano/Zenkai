use crate::table_shift::CarriedTable;
use crate::table_xml_edit::escape_xml_text;

// Of a file in the strict variant of the format, whose relationships have other types.
pub(crate) const STRICT_NAMESPACES: &str = "http://purl.oclc.org/ooxml/";

// From a sheet to the part of one of its tables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TableLink {
    pub(crate) rel_id: String,
    pub(crate) part: String,
}

impl TableLink {
    pub(crate) fn to(table: &CarriedTable) -> TableLink {
        TableLink {
            rel_id: table.rel_id.clone(),
            part: table.part.clone(),
        }
    }
}

// The relationships part of a sheet that has nothing but tables.
pub(crate) fn table_relationships(links: &[TableLink]) -> String {
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for link in links {
        xml.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="/{}"/>"#,
            in_attribute(&link.rel_id),
            in_attribute(link.part.trim_start_matches('/')),
        ));
    }
    xml.push_str("</Relationships>");
    xml
}

fn in_attribute(text: &str) -> String {
    escape_xml_text(text).replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::{TableLink, table_relationships};

    #[test]
    fn every_table_is_linked_by_its_id() {
        let links = [
            ("rId1", "xl/tables/table1.xml"),
            ("a&b", "xl/tables/t\"2.xml"),
        ];
        let links = links.map(|(rel_id, part)| TableLink {
            rel_id: rel_id.to_string(),
            part: part.to_string(),
        });
        let xml = table_relationships(&links);
        let document = roxmltree::Document::parse(&xml).unwrap();
        let read: Vec<_> = document
            .root_element()
            .children()
            .map(|node| (node.attribute("Id"), node.attribute("Target")))
            .collect();
        assert_eq!(
            read,
            [
                (Some("rId1"), Some("/xl/tables/table1.xml")),
                (Some("a&b"), Some("/xl/tables/t\"2.xml")),
            ]
        );
    }
}

// The parts a save adds to a package without them: the shared strings of one that keeps its texts
// in the cells, and the styles.

use std::collections::HashSet;
use std::io;

use crate::base::{MAIN_NAMESPACE, WORKBOOK_PART, main_child};
use crate::external_links::{
    CONTENT_TYPES, OFFICE_RELATIONSHIPS, PACKAGE_RELATIONSHIPS, PackageLists, before_the_end,
};
use crate::links::resolve;
use crate::shared_strings::SHARED_STRINGS_PART;
use crate::splice::cannot_splice;
use crate::styles_part::STYLES_PART;

struct AddedPart {
    name: &'static str,
    // The last step of its relationship's type.
    kind: &'static str,
    content_type: &'static str,
    // What the id of its relationship starts with.
    id: &'static str,
}

const STRINGS: AddedPart = AddedPart {
    name: SHARED_STRINGS_PART,
    kind: "sharedStrings",
    content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml",
    id: "rIdStrings",
};

const STYLES: AddedPart = AddedPart {
    name: STYLES_PART,
    kind: "styles",
    content_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml",
    id: "rIdStyles",
};

// The whole part, with `items`, its <si> elements.
pub fn shared_strings_part(items: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<sst xmlns=\"{MAIN_NAMESPACE}\">{items}</sst>"
    )
}

impl AddedPart {
    fn is_named(&self, source: &str, name: &str) -> bool {
        resolve(source, name).is_some_and(|part| part.eq_ignore_ascii_case(self.name))
    }

    // The types may list a part the package does not hold.
    fn is_typed(&self, types: &roxmltree::Document) -> io::Result<bool> {
        let mut kinds = types
            .descendants()
            .filter(|node| {
                let part = node.attribute("PartName");
                part.is_some_and(|part| self.is_named("", part))
            })
            .map(|node| node.attribute("ContentType"));
        match (kinds.next(), kinds.next()) {
            (None, _) => Ok(false),
            (Some(Some(kind)), None) if kind == self.content_type => Ok(true),
            _ => Err(cannot_splice("a new part has the type of another one")),
        }
    }
}

fn free_id(relationships: &roxmltree::Document, prefix: &str) -> String {
    let taken: HashSet<&str> = relationships
        .descendants()
        .filter_map(|node| node.attribute("Id"))
        .collect();
    let mut number = 1;
    while taken.contains(format!("{prefix}{number}").as_str()) {
        number += 1;
    }
    format!("{prefix}{number}")
}

impl PackageLists {
    pub fn add_shared_strings(&mut self) -> io::Result<()> {
        self.add(&STRINGS)
    }

    pub fn add_styles(&mut self) -> io::Result<()> {
        self.add(&STYLES)
    }

    // For a package that neither holds the part nor has a relationship of its kind.
    fn add(&mut self, part: &AddedPart) -> io::Result<()> {
        let workbook = roxmltree::Document::parse(&self.workbook).map_err(cannot_splice)?;
        // The part and its relationship are of the transitional kind, as this workbook must be.
        main_child(&workbook, "sheets")
            .map_err(cannot_splice)?
            .ok_or_else(|| cannot_splice("the workbook part lists no sheets"))?;
        let relationships =
            roxmltree::Document::parse(&self.relationships).map_err(cannot_splice)?;
        let mut targets = relationships
            .descendants()
            .filter_map(|node| node.attribute("Target"));
        if targets.any(|target| part.is_named(WORKBOOK_PART, target)) {
            return Err(cannot_splice("a new part is related as another one"));
        }
        let id = free_id(&relationships, part.id);
        let AddedPart {
            name,
            kind,
            content_type,
            ..
        } = part;
        let types = roxmltree::Document::parse(&self.content_types).map_err(cannot_splice)?;
        if !part.is_typed(&types)? {
            let listed = format!(
                r#"<Override xmlns="{CONTENT_TYPES}" PartName="/{name}" ContentType="{content_type}"/>"#
            );
            self.content_types =
                before_the_end(&self.content_types, listed).map_err(cannot_splice)?;
        }
        let relationship = format!(
            r#"<Relationship xmlns="{PACKAGE_RELATIONSHIPS}" Id="{id}" Type="{OFFICE_RELATIONSHIPS}/{kind}" Target="/{name}"/>"#
        );
        self.relationships =
            before_the_end(&self.relationships, relationship).map_err(cannot_splice)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHEET: &str = r#"<Relationship Id="rIdStrings1" Target="worksheets/sheet1.xml"/>"#;

    fn typed(kind: &str) -> String {
        format!(r#"<Override PartName="/xl/SharedStrings.xml" ContentType="{kind}"/>"#)
    }

    fn lists(namespace: &str, relationships: &str, types: &str) -> PackageLists {
        PackageLists {
            workbook: format!(r#"<workbook xmlns="{namespace}"><sheets/></workbook>"#),
            relationships: format!(
                r#"<Relationships xmlns="{PACKAGE_RELATIONSHIPS}">{relationships}</Relationships>"#
            ),
            content_types: format!(r#"<Types xmlns="{CONTENT_TYPES}">{types}</Types>"#),
        }
    }

    #[test]
    fn strings_and_styles_are_listed_each_as_its_kind() {
        let mut added = lists(MAIN_NAMESPACE, SHEET, "");
        added.add_shared_strings().unwrap();
        added.add_styles().unwrap();
        for (part, kind) in [(&STRINGS, "sharedStrings"), (&STYLES, "styles")] {
            let relationship = format!(r#"/relationships/{kind}" Target="/{}""#, part.name);
            let listed = format!(
                r#"PartName="/{}" ContentType="{}""#,
                part.name, part.content_type
            );
            assert_eq!(added.relationships.matches(&relationship).count(), 1);
            assert_eq!(added.content_types.matches(&listed).count(), 1);
        }
    }

    #[test]
    fn the_part_is_listed_once_under_an_id_that_is_free() {
        for types in [String::new(), typed(STRINGS.content_type)] {
            let mut added = lists(MAIN_NAMESPACE, SHEET, &types);
            added.add_shared_strings().unwrap();
            for list in [&added.relationships, &added.content_types] {
                let document = roxmltree::Document::parse(list).unwrap();
                let listed = document.descendants().filter(|node| {
                    let part = node.attribute("Target").or(node.attribute("PartName"));
                    part.is_some_and(|part| STRINGS.is_named("", part))
                });
                assert_eq!(listed.count(), 1, "{list}");
            }
            assert!(added.relationships.contains(SHEET));
            assert!(added.relationships.contains(r#"Id="rIdStrings2""#));
        }
    }

    #[test]
    fn a_package_the_part_does_not_fit_in_is_refused() {
        let as_another_part = r#"<Relationship Id="rId4" Target="sharedStrings.xml"/>"#;
        let strict = "http://purl.oclc.org/ooxml/spreadsheetml/main";
        let of_another_type = typed("application/xml");
        for (namespace, relationships, types) in [
            (MAIN_NAMESPACE, as_another_part, ""),
            (MAIN_NAMESPACE, SHEET, of_another_type.as_str()),
            (strict, SHEET, ""),
        ] {
            let refused = lists(namespace, relationships, types).add_shared_strings();
            assert!(refused.is_err(), "{namespace} {relationships} {types}");
        }
    }
}

// The shared strings part a save adds to a package that keeps its texts in the cells.

use std::collections::HashSet;

use crate::ReadError;
use crate::base::{MAIN_NAMESPACE, WORKBOOK_PART};
use crate::external_links::{
    CONTENT_TYPES, OFFICE_RELATIONSHIPS, PACKAGE_RELATIONSHIPS, PackageLists, before_the_end,
    unreadable,
};
use crate::links::resolve;
use crate::shared_strings::SHARED_STRINGS_PART;

const STRINGS_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml";

// The whole part, with `items`, its <si> elements.
pub fn shared_strings_part(items: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<sst xmlns=\"{MAIN_NAMESPACE}\">{items}</sst>"
    )
}

fn names_the_part(source: &str, name: &str) -> bool {
    resolve(source, name).is_some_and(|part| part.eq_ignore_ascii_case(SHARED_STRINGS_PART))
}

// Whether the relationships list the part already, which a package may do without holding it.
fn is_related(relationships: &roxmltree::Document) -> Result<bool, ReadError> {
    let mut related = false;
    for node in relationships
        .descendants()
        .filter(|node| node.has_tag_name((PACKAGE_RELATIONSHIPS, "Relationship")))
    {
        let of_strings = node
            .attribute("Type")
            .is_some_and(|kind| kind.ends_with("/sharedStrings"));
        let internal = !node
            .attribute("TargetMode")
            .is_some_and(|mode| mode.eq_ignore_ascii_case("External"));
        let to_the_part = internal
            && node
                .attribute("Target")
                .is_some_and(|target| names_the_part(WORKBOOK_PART, target));
        if of_strings != to_the_part {
            return Err(unreadable("the shared strings are listed as another part"));
        }
        related |= of_strings;
    }
    Ok(related)
}

fn is_typed(types: &roxmltree::Document) -> Result<bool, ReadError> {
    let mut typed = false;
    for node in types
        .descendants()
        .filter(|node| node.has_tag_name((CONTENT_TYPES, "Override")))
        .filter(|node| {
            node.attribute("PartName")
                .is_some_and(|part| names_the_part("", part))
        })
    {
        if node.attribute("ContentType") != Some(STRINGS_CONTENT_TYPE) {
            return Err(unreadable("the shared strings are listed as another part"));
        }
        typed = true;
    }
    Ok(typed)
}

fn free_id(relationships: &roxmltree::Document) -> String {
    let taken: HashSet<&str> = relationships
        .descendants()
        .filter_map(|node| node.attribute("Id"))
        .collect();
    let mut number = 1;
    while taken.contains(format!("rIdStrings{number}").as_str()) {
        number += 1;
    }
    format!("rIdStrings{number}")
}

impl PackageLists {
    pub fn add_shared_strings(&mut self) -> Result<(), ReadError> {
        let relationship = {
            let document = roxmltree::Document::parse(&self.relationships).map_err(unreadable)?;
            match is_related(&document)? {
                true => None,
                false => Some(free_id(&document)),
            }
        };
        if let Some(id) = relationship {
            let relationship = format!(
                r#"<Relationship xmlns="{PACKAGE_RELATIONSHIPS}" Id="{id}" Type="{OFFICE_RELATIONSHIPS}/sharedStrings" Target="/{SHARED_STRINGS_PART}"/>"#
            );
            self.relationships = before_the_end(&self.relationships, relationship)?;
        }
        let typed = {
            let document = roxmltree::Document::parse(&self.content_types).map_err(unreadable)?;
            is_typed(&document)?
        };
        if !typed {
            let kind = format!(
                r#"<Override xmlns="{CONTENT_TYPES}" PartName="/{SHARED_STRINGS_PART}" ContentType="{STRINGS_CONTENT_TYPE}"/>"#
            );
            self.content_types = before_the_end(&self.content_types, kind)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relationship(id: &str, kind: &str, target: &str) -> String {
        format!(
            r#"<Relationship Id="{id}" Type="{OFFICE_RELATIONSHIPS}/{kind}" Target="{target}"/>"#
        )
    }

    fn typed(part: &str, kind: &str) -> String {
        format!(r#"<Override PartName="{part}" ContentType="{kind}"/>"#)
    }

    fn lists(relationships: &str, types: &str) -> PackageLists {
        PackageLists {
            workbook: String::new(),
            relationships: format!(
                r#"<Relationships xmlns="{PACKAGE_RELATIONSHIPS}">{relationships}</Relationships>"#
            ),
            content_types: format!(r#"<Types xmlns="{CONTENT_TYPES}">{types}</Types>"#),
        }
    }

    fn assert_listed_once(lists: &PackageLists) {
        let relationships = roxmltree::Document::parse(&lists.relationships).unwrap();
        assert!(is_related(&relationships).unwrap());
        let types = roxmltree::Document::parse(&lists.content_types).unwrap();
        assert!(is_typed(&types).unwrap());
        for list in [&lists.relationships, &lists.content_types] {
            assert_eq!(list.to_lowercase().matches("/sharedstrings.xml").count(), 1);
        }
    }

    #[test]
    fn the_part_is_listed_under_an_id_that_is_free() {
        let sheet = relationship("rIdStrings1", "worksheet", "worksheets/sheet1.xml");
        let mut added = lists(&sheet, "");
        added.add_shared_strings().unwrap();
        assert_listed_once(&added);
        assert!(added.relationships.contains(&sheet));
        assert!(added.relationships.contains(r#"Id="rIdStrings2""#));
    }

    #[test]
    fn a_part_the_lists_name_and_the_package_lacks_is_not_listed_twice() {
        let related = relationship("rId4", "sharedStrings", "/xl/SharedStrings.xml");
        let of_strings = typed("/xl/sharedStrings.xml", STRINGS_CONTENT_TYPE);
        for (relationships, types) in [
            (related.as_str(), of_strings.as_str()),
            (related.as_str(), ""),
            ("", of_strings.as_str()),
        ] {
            let mut added = lists(relationships, types);
            added.add_shared_strings().unwrap();
            assert_listed_once(&added);
        }
    }

    #[test]
    fn a_package_that_lists_other_shared_strings_is_not_changed() {
        let elsewhere = relationship("rId4", "sharedStrings", "texts.xml");
        let external = elsewhere.replace("/>", r#" TargetMode="External"/>"#);
        let of_another_kind = relationship("rId4", "worksheet", "sharedStrings.xml");
        let as_a_sheet = typed("/xl/sharedStrings.xml", "application/xml");
        for (relationships, types) in [
            (elsewhere.as_str(), ""),
            (external.as_str(), ""),
            (of_another_kind.as_str(), ""),
            ("", as_a_sheet.as_str()),
        ] {
            let added = lists(relationships, types).add_shared_strings();
            assert!(added.is_err(), "{relationships}{types}");
        }
    }
}

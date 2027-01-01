use std::collections::{HashMap, HashSet};
use std::io;

use crate::base::tag_prefix;
use crate::external_links::{CONTENT_TYPES, OFFICE_RELATIONSHIPS, PACKAGE_RELATIONSHIPS};
use crate::links::{normalized_part_name, relationships_part};
use crate::splice::cannot_splice;

const COMMENTS_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml";
const VML_CONTENT_TYPE: &str = "application/vnd.openxmlformats-officedocument.vmlDrawing";

pub fn allocate_note_parts(taken: &mut HashSet<String>) -> (String, String) {
    let mut n = 1usize;
    let comments = loop {
        let candidate = format!("xl/comments{n}.xml");
        let low = candidate.to_ascii_lowercase();
        let rels_low = relationships_part(&candidate).to_ascii_lowercase();
        if !taken.contains(&low) && !taken.contains(&rels_low) {
            taken.insert(low);
            taken.insert(rels_low);
            break candidate;
        }
        n += 1;
    };
    let mut m = 1usize;
    let drawing = loop {
        let candidate = format!("xl/drawings/vmlDrawing{m}.vml");
        let low = candidate.to_ascii_lowercase();
        let rels_low = relationships_part(&candidate).to_ascii_lowercase();
        if !taken.contains(&low) && !taken.contains(&rels_low) {
            taken.insert(low);
            taken.insert(rels_low);
            break candidate;
        }
        m += 1;
    };
    (comments, drawing)
}

fn target_from_sheet(sheet_part: &str, target_part: &str) -> String {
    let norm_sheet = normalized_part_name(sheet_part);
    let in_worksheets = norm_sheet
        .strip_prefix("xl/worksheets/")
        .is_some_and(|rest| !rest.contains('/'));
    if in_worksheets && let Some(rest) = target_part.strip_prefix("xl/") {
        return format!("../{rest}");
    }
    format!("/{target_part}")
}

fn insert_in_root(text: &str, root: roxmltree::Node<'_, '_>, added: &str) -> io::Result<String> {
    let range = root.range();
    let slice = &text[range.clone()];
    if slice.ends_with("/>") {
        let open_name = slice[1..]
            .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
            .next()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| cannot_splice("a package part has no root element name"))?;
        Ok(format!(
            "{}>{added}</{open_name}>{}",
            &text[..range.end - 2],
            &text[range.end..]
        ))
    } else {
        let end = slice
            .rfind("</")
            .map(|offset| range.start + offset)
            .ok_or_else(|| cannot_splice("a package part has no closing root tag"))?;
        Ok(format!("{}{added}{}", &text[..end], &text[end..]))
    }
}

fn next_free_id(taken: &mut HashSet<String>) -> String {
    let mut number = 1usize;
    loop {
        let candidate = format!("rId{number}");
        if taken.insert(candidate.clone()) {
            return candidate;
        }
        number += 1;
    }
}

pub fn sheet_rels_with_notes(
    existing: Option<&str>,
    sheet_part: &str,
    drawing_part: &str,
    comments_part: &str,
) -> io::Result<(String, String, String)> {
    let drawing_target = target_from_sheet(sheet_part, drawing_part);
    let comments_target = target_from_sheet(sheet_part, comments_part);
    let Some(existing) = existing else {
        let drawing_rel = "rId1".to_string();
        let comments_rel = "rId2".to_string();
        let xml = format!(
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                "\n",
                r#"<Relationships xmlns="{pkg}">"#,
                r#"<Relationship Id="{d_id}" Type="{office}/vmlDrawing" Target="{d_target}"/>"#,
                r#"<Relationship Id="{c_id}" Type="{office}/comments" Target="{c_target}"/>"#,
                r#"</Relationships>"#,
            ),
            pkg = PACKAGE_RELATIONSHIPS,
            office = OFFICE_RELATIONSHIPS,
            d_id = drawing_rel,
            d_target = drawing_target,
            c_id = comments_rel,
            c_target = comments_target,
        );
        return Ok((xml, drawing_rel, comments_rel));
    };

    let text = existing.strip_prefix('\u{feff}').unwrap_or(existing);
    let document = roxmltree::Document::parse(text).map_err(cannot_splice)?;
    let root = document.root_element();
    if root.tag_name().name() != "Relationships" {
        return Err(cannot_splice(
            "the sheet relationships part does not hold Relationships",
        ));
    }
    let mut taken: HashSet<String> = document
        .descendants()
        .filter(|node| node.is_element())
        .filter_map(|node| node.attribute("Id").map(str::to_string))
        .collect();
    let drawing_rel = next_free_id(&mut taken);
    let comments_rel = next_free_id(&mut taken);

    let (tag, xmlns) = match tag_prefix(&text[root.range()]) {
        Some(prefix) => (format!("{prefix}:Relationship"), String::new()),
        None if root.tag_name().namespace() == Some(PACKAGE_RELATIONSHIPS) => {
            ("Relationship".to_string(), String::new())
        }
        None => (
            "Relationship".to_string(),
            format!(r#" xmlns="{PACKAGE_RELATIONSHIPS}""#),
        ),
    };
    let added = format!(
        r#"<{tag}{xmlns} Id="{drawing_rel}" Type="{OFFICE_RELATIONSHIPS}/vmlDrawing" Target="{drawing_target}"/><{tag}{xmlns} Id="{comments_rel}" Type="{OFFICE_RELATIONSHIPS}/comments" Target="{comments_target}"/>"#
    );
    let xml = insert_in_root(text, root, &added)?;
    Ok((xml, drawing_rel, comments_rel))
}

pub fn content_types_with_notes(types_xml: &str, added: &[(String, String)]) -> io::Result<String> {
    if added.is_empty() {
        return Ok(types_xml.to_string());
    }
    let text = types_xml.strip_prefix('\u{feff}').unwrap_or(types_xml);
    let document = roxmltree::Document::parse(text).map_err(cannot_splice)?;
    let root = document.root_element();
    if root.tag_name().name() != "Types" {
        return Err(cannot_splice("the content types part does not hold Types"));
    }

    let prefix = tag_prefix(&text[root.range()]);
    let default_ns = prefix.is_none() && root.tag_name().namespace() == Some(CONTENT_TYPES);
    let tag = |local: &str| match prefix {
        Some(p) => format!("{p}:{local}"),
        None => local.to_string(),
    };
    let xmlns = match prefix.is_some() || default_ns {
        true => String::new(),
        false => format!(r#" xmlns="{CONTENT_TYPES}""#),
    };

    let mut vml_default: Option<Option<&str>> = None;
    let mut overrides: HashMap<String, Option<&str>> = HashMap::new();
    let mut first_override_start: Option<usize> = None;

    for node in root.children().filter(|node| node.is_element()) {
        match node.tag_name().name() {
            "Default" => {
                if node
                    .attribute("Extension")
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("vml"))
                {
                    vml_default = Some(node.attribute("ContentType"));
                }
            }
            "Override" => {
                if first_override_start.is_none() {
                    first_override_start = Some(node.range().start);
                }
                if let Some(part) = node.attribute("PartName") {
                    overrides.insert(
                        normalized_part_name(part.trim_start_matches('/')),
                        node.attribute("ContentType"),
                    );
                }
            }
            _ => {}
        }
    }

    let mut added_default = String::new();
    let vml_default_matches = match vml_default {
        None => {
            added_default.push_str(&format!(
                r#"<{}{} Extension="vml" ContentType="{VML_CONTENT_TYPE}"/>"#,
                tag("Default"),
                xmlns
            ));
            true
        }
        Some(Some(kind)) if kind == VML_CONTENT_TYPE => true,
        Some(_) => false,
    };

    let mut added_overrides = String::new();
    let mut inserted_overrides: HashSet<String> = HashSet::new();
    for (comments, drawing) in added {
        let comments_norm = normalized_part_name(comments);
        match overrides.get(&comments_norm) {
            None => {
                if inserted_overrides.insert(comments_norm) {
                    added_overrides.push_str(&format!(
                        r#"<{}{} PartName="/{comments}" ContentType="{COMMENTS_CONTENT_TYPE}"/>"#,
                        tag("Override"),
                        xmlns
                    ));
                }
            }
            Some(Some(kind)) if *kind == COMMENTS_CONTENT_TYPE => {}
            Some(_) => {
                return Err(cannot_splice(
                    "a new comments part already has another content type",
                ));
            }
        }
        if !vml_default_matches {
            let drawing_norm = normalized_part_name(drawing);
            match overrides.get(&drawing_norm) {
                None => {
                    if inserted_overrides.insert(drawing_norm) {
                        added_overrides.push_str(&format!(
                            r#"<{}{} PartName="/{drawing}" ContentType="{VML_CONTENT_TYPE}"/>"#,
                            tag("Override"),
                            xmlns
                        ));
                    }
                }
                Some(Some(kind)) if *kind == VML_CONTENT_TYPE => {}
                Some(_) => {
                    return Err(cannot_splice(
                        "a new vml drawing part already has another content type",
                    ));
                }
            }
        }
    }

    if added_default.is_empty() && added_overrides.is_empty() {
        return Ok(text.to_string());
    }

    match first_override_start {
        Some(at) if !added_default.is_empty() => {
            let with_overrides = match added_overrides.is_empty() {
                true => text.to_string(),
                false => insert_in_root(text, root, &added_overrides)?,
            };
            Ok(format!(
                "{}{added_default}{}",
                &with_overrides[..at],
                &with_overrides[at..]
            ))
        }
        _ => {
            let combined = format!("{added_default}{added_overrides}");
            insert_in_root(text, root, &combined)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_skips_taken_names_and_rels_case_insensitively() {
        let mut taken: HashSet<String> = [
            "xl/comments1.xml",
            "xl/_rels/comments2.xml.rels",
            "xl/drawings/vmldrawing1.vml",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        let (c1, d1) = allocate_note_parts(&mut taken);
        assert_eq!(c1, "xl/comments3.xml");
        assert_eq!(d1, "xl/drawings/vmlDrawing2.vml");
        let (c2, d2) = allocate_note_parts(&mut taken);
        assert_eq!(c2, "xl/comments4.xml");
        assert_eq!(d2, "xl/drawings/vmlDrawing3.vml");
    }

    #[test]
    fn sheet_rels_creates_new_and_appends_to_existing_and_self_closing() {
        let (created, d_id, c_id) = sheet_rels_with_notes(
            None,
            "xl/worksheets/sheet1.xml",
            "xl/drawings/vmlDrawing1.vml",
            "xl/comments1.xml",
        )
        .unwrap();
        assert_eq!(d_id, "rId1");
        assert_eq!(c_id, "rId2");
        assert!(created.contains(r#"Target="../drawings/vmlDrawing1.vml""#));
        assert!(created.contains(r#"Target="../comments1.xml""#));
        roxmltree::Document::parse(&created).unwrap();

        let self_closing = format!(r#"<Relationships xmlns="{PACKAGE_RELATIONSHIPS}"/>"#);
        let (expanded, d_id, c_id) = sheet_rels_with_notes(
            Some(&self_closing),
            "xl/worksheets/sheet2.xml",
            "xl/drawings/vmlDrawing2.vml",
            "xl/comments2.xml",
        )
        .unwrap();
        assert_eq!(d_id, "rId1");
        assert_eq!(c_id, "rId2");
        roxmltree::Document::parse(&expanded).unwrap();

        let existing = format!(
            r#"<Relationships xmlns="{PACKAGE_RELATIONSHIPS}"><Relationship Id="rId1" Type="{OFFICE_RELATIONSHIPS}/table" Target="../tables/table1.xml"/></Relationships>"#
        );
        let (appended, d_id, c_id) = sheet_rels_with_notes(
            Some(&existing),
            "xl/worksheets/sheet1.xml",
            "xl/drawings/vmlDrawing1.vml",
            "xl/comments1.xml",
        )
        .unwrap();
        assert_eq!(d_id, "rId2");
        assert_eq!(c_id, "rId3");
        roxmltree::Document::parse(&appended).unwrap();
    }

    #[test]
    fn content_types_adds_vml_default_once_and_comment_overrides() {
        let base = format!(
            r#"<Types xmlns="{CONTENT_TYPES}"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="w"/></Types>"#
        );
        let updated = content_types_with_notes(
            &base,
            &[
                (
                    "xl/comments1.xml".to_string(),
                    "xl/drawings/vmlDrawing1.vml".to_string(),
                ),
                (
                    "xl/comments2.xml".to_string(),
                    "xl/drawings/vmlDrawing2.vml".to_string(),
                ),
            ],
        )
        .unwrap();
        assert_eq!(updated.matches(r#"Extension="vml""#).count(), 1);
        assert_eq!(
            updated.matches(r#"PartName="/xl/comments1.xml""#).count(),
            1
        );
        assert_eq!(
            updated.matches(r#"PartName="/xl/comments2.xml""#).count(),
            1
        );
        roxmltree::Document::parse(&updated).unwrap();
    }

    #[test]
    fn content_types_falls_back_to_vml_override_when_default_differs() {
        let base = format!(
            r#"<Types xmlns="{CONTENT_TYPES}"><Default Extension="vml" ContentType="application/octet-stream"/></Types>"#
        );
        let updated = content_types_with_notes(
            &base,
            &[(
                "xl/comments1.xml".to_string(),
                "xl/drawings/vmlDrawing1.vml".to_string(),
            )],
        )
        .unwrap();
        assert!(updated.contains(r#"PartName="/xl/drawings/vmlDrawing1.vml""#));
        assert!(updated.contains(r#"PartName="/xl/comments1.xml""#));
        roxmltree::Document::parse(&updated).unwrap();
    }
}

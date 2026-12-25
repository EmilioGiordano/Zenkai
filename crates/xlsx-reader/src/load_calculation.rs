// Whether a workbook part asks Excel to calculate everything on opening.

use std::io;
use std::ops::Range;

use crate::base::{spliced, tag_prefix};
use crate::splice::{attributes, cannot_splice};

const ATTRIBUTE: &str = "fullCalcOnLoad";
// What CT_Workbook puts before `calcPr` from the sheets on.
const BEFORE_OPTIONS: [&str; 4] = [
    "sheets",
    "functionGroups",
    "externalReferences",
    "definedNames",
];

// The workbook part `text` asking for the calculation or not, with its other options as they are.
// An error means the part does not say with certainty where its options are.
pub fn with_full_calculation(text: &str, asked: bool) -> io::Result<String> {
    let document = roxmltree::Document::parse(text).map_err(cannot_splice)?;
    let root = document.root_element();
    let namespace = root.tag_name().namespace();
    let is_named = |node: &roxmltree::Node, name: &str| {
        node.has_tag_name(name) && node.tag_name().namespace() == namespace
    };
    let mut all_options = document
        .descendants()
        .filter(|node| is_named(node, "calcPr"));
    let options = all_options.next();
    let elsewhere = options.is_some_and(|node| node.parent_element() != Some(root));
    if elsewhere || all_options.next().is_some() {
        return Err(cannot_splice(
            "the workbook part holds calcPr where a save cannot tell which one counts",
        ));
    }
    let edit = match options {
        Some(options) => edited_tag(text, options.range().start, asked)?,
        None if asked => {
            let before = root
                .children()
                .filter(|node| BEFORE_OPTIONS.iter().any(|name| is_named(node, name)))
                .next_back()
                .ok_or_else(|| cannot_splice("the workbook part lists no sheets"))?;
            // A wrapper such as mc:AlternateContent may hold what goes before the options too.
            let wrapped = before.next_siblings().skip(1).any(|node| {
                node.descendants()
                    .any(|inner| BEFORE_OPTIONS.iter().any(|name| is_named(&inner, name)))
            });
            if wrapped {
                return Err(cannot_splice(
                    "the workbook part wraps what goes before its options",
                ));
            }
            let at = before.range().end;
            let element = match tag_prefix(&text[before.range()]) {
                Some(prefix) => format!("<{prefix}:calcPr {ATTRIBUTE}=\"1\"/>"),
                None => format!("<calcPr {ATTRIBUTE}=\"1\"/>"),
            };
            Some((at..at, element))
        }
        None => None,
    };
    String::from_utf8(spliced(text, edit.into_iter().collect())).map_err(cannot_splice)
}

// The edit of the start tag of `calcPr` at `start`, None when it already says so.
fn edited_tag(text: &str, start: usize, asked: bool) -> io::Result<Option<(Range<usize>, String)>> {
    let tag = &text[start..];
    let held = attributes(tag.as_bytes())?;
    let own = held
        .iter()
        .find(|held| tag[held.name.clone()] == *ATTRIBUTE);
    Ok(match (own, asked) {
        (Some(own), true) => {
            let value = start + own.value.start..start + own.value.end;
            Some((value, "1".to_string()))
        }
        (Some(own), false) => {
            let before = tag[..own.name.start].trim_end().len();
            // Its closing quote goes with it.
            Some((start + before..start + own.value.end + 1, String::new()))
        }
        (None, true) => {
            let name = tag
                .find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>'))
                .ok_or_else(|| cannot_splice("a tag without an end"))?;
            let after = held.last().map_or(name, |last| last.value.end + 1);
            let at = start + after;
            Some((at..at, format!(" {ATTRIBUTE}=\"1\"")))
        }
        (None, false) => None,
    })
}

#[cfg(test)]
mod tests {
    use super::with_full_calculation;
    use crate::splice::is_cannot_splice;

    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const STRICT: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";

    fn part(inner: &str) -> String {
        format!(r#"<workbook xmlns="{MAIN}">{inner}</workbook>"#)
    }

    #[test]
    fn the_other_options_stay_as_they_are() {
        for (without, with) in [
            ("<calcPr/>", r#"<calcPr fullCalcOnLoad="1"/>"#),
            (
                "<calcPr></calcPr>",
                r#"<calcPr fullCalcOnLoad="1"></calcPr>"#,
            ),
            (
                r#"<calcPr calcId="191029" iterate="1"/>"#,
                r#"<calcPr calcId="191029" iterate="1" fullCalcOnLoad="1"/>"#,
            ),
            (
                "<calcPr calcId='1>/' />",
                r#"<calcPr calcId='1>/' fullCalcOnLoad="1" />"#,
            ),
        ] {
            let without = part(&format!("<sheets/>{without}<extLst/>"));
            let with = part(&format!("<sheets/>{with}<extLst/>"));
            assert_eq!(with_full_calculation(&without, true).unwrap(), with);
            assert_eq!(with_full_calculation(&with, false).unwrap(), without);
            assert_eq!(with_full_calculation(&with, true).unwrap(), with);
            assert_eq!(with_full_calculation(&without, false).unwrap(), without);
        }
    }

    #[test]
    fn a_value_already_there_is_replaced_or_taken_out() {
        for value in ["0", "true", "yes", ""] {
            let held = format!("<sheets/><calcPr\n fullCalcOnLoad = '{value}' iterate='1'/>");
            assert_eq!(
                with_full_calculation(&part(&held), true).unwrap(),
                part("<sheets/><calcPr\n fullCalcOnLoad = '1' iterate='1'/>")
            );
            assert_eq!(
                with_full_calculation(&part(&held), false).unwrap(),
                part("<sheets/><calcPr iterate='1'/>")
            );
        }
    }

    #[test]
    fn options_a_part_lacks_go_where_the_schema_puts_them() {
        let options = r#"<calcPr fullCalcOnLoad="1"/>"#;
        for (before, after) in [
            ("<sheets/>", ""),
            ("<sheets/>", "<oleSize/><pivotCaches/>"),
            (
                "<sheets/><functionGroups/><externalReferences/>",
                "<extLst/>",
            ),
            (
                "<sheets/><definedNames><definedName/></definedNames>",
                "<extLst/>",
            ),
        ] {
            let text = part(&format!("{before}{after}"));
            let written = part(&format!("{before}{options}{after}"));
            assert_eq!(with_full_calculation(&text, true).unwrap(), written);
            assert_eq!(with_full_calculation(&text, false).unwrap(), text);
        }
        let prefixed = format!(r#"<x:workbook xmlns:x="{STRICT}"><x:sheets/></x:workbook>"#);
        assert_eq!(
            with_full_calculation(&prefixed, true).unwrap(),
            format!(
                r#"<x:workbook xmlns:x="{STRICT}"><x:sheets/><x:calcPr fullCalcOnLoad="1"/></x:workbook>"#
            )
        );
    }

    #[test]
    fn a_part_that_does_not_say_where_its_options_are_is_refused() {
        for inner in [
            "",
            "<sheets/><calcPr/><calcPr/>",
            r#"<sheets/><mc:A xmlns:mc="urn:mc"><calcPr/></mc:A>"#,
            r#"<sheets/><mc:A xmlns:mc="urn:mc"><definedNames/></mc:A>"#,
        ] {
            let error = with_full_calculation(&part(inner), true).unwrap_err();
            assert!(is_cannot_splice(&error), "{inner}: {error}");
        }
        assert!(with_full_calculation("<workbook><sheets>", true).is_err());
        // Another program's element of the same name is not the one.
        let foreign = part(r#"<sheets/><f:calcPr xmlns:f="urn:f"/>"#);
        let written = with_full_calculation(&foreign, true).unwrap();
        assert!(written.contains(r#"<sheets/><calcPr fullCalcOnLoad="1"/><f:calcPr"#));
    }
}

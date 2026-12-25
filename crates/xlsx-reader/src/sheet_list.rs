// The sheets the workbook part lists, and the summary of them in the document properties.

use std::collections::HashSet;
use std::io;
use std::ops::Range;

use crate::base::{MAIN_NAMESPACE, main_child, spliced};
use crate::splice::{attributes, cannot_splice, escaped};

// A sheet of the file, by its `sheetId`, that a save writes under another name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenamedSheet {
    pub sheet_id: u32,
    pub old: String,
    pub new: String,
}

// Where the value of the attribute `name`, written without a prefix, is in the text whose
// start tag starts at `at`.
fn attribute_value(text: &str, at: usize, name: &str) -> io::Result<Option<Range<usize>>> {
    let held = attributes(&text.as_bytes()[at..])?;
    let found = held
        .into_iter()
        .find(|held| text[at..][held.name.clone()] == *name);
    Ok(found.map(|held| at + held.value.start..at + held.value.end))
}

// Whether a reader takes the name as it is: some characters have no place in XML, and Excel
// reads `_x0041_` as the character it numbers.
fn is_plain(name: &str) -> bool {
    let numbers_a_character = name.as_bytes().windows(7).any(|bytes| {
        bytes.starts_with(b"_x")
            && bytes[6] == b'_'
            && bytes[2..6].iter().all(u8::is_ascii_hexdigit)
    });
    !numbers_a_character
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{FFFE}' | '\u{FFFF}'))
}

pub(crate) fn with_sheet_names(text: &str, renamed: &[RenamedSheet]) -> io::Result<String> {
    let document = roxmltree::Document::parse(text).map_err(cannot_splice)?;
    let sheets = main_child(&document, "sheets")
        .map_err(cannot_splice)?
        .ok_or_else(|| cannot_splice("the workbook part lists no sheets"))?;
    let listed: Vec<_> = sheets
        .children()
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "sheet")))
        .collect();
    let mut names: Vec<&str> = listed
        .iter()
        .map(|sheet| sheet.attribute("name").unwrap_or_default())
        .collect();
    let mut edits = Vec::with_capacity(renamed.len());
    for RenamedSheet { sheet_id, old, new } in renamed {
        let id = sheet_id.to_string();
        let mut with_id = (0..listed.len()).filter(|&at| {
            listed[at]
                .attribute("sheetId")
                .is_some_and(|held| held.trim() == id)
        });
        let (Some(at), None) = (with_id.next(), with_id.next()) else {
            return Err(cannot_splice("a renamed sheet is not listed once"));
        };
        let named_so = listed.iter().filter(|sheet| {
            sheet.attribute("name").map(str::to_uppercase) == Some(old.to_uppercase())
        });
        if listed[at].attribute("name") != Some(old) || named_so.count() != 1 || !is_plain(new) {
            return Err(cannot_splice("the names of the sheets are not certain"));
        }
        names[at] = new;
        let value = attribute_value(text, listed[at].range().start, "name")?
            .ok_or_else(|| cannot_splice("a sheet without a name"))?;
        edits.push((value, escaped(new)));
    }
    let distinct: HashSet<String> = names.iter().map(|name| name.to_uppercase()).collect();
    if distinct.len() != names.len() {
        return Err(cannot_splice("two sheets would have one name"));
    }
    String::from_utf8(spliced(text, edits)).map_err(cannot_splice)
}

// `text`, the extended properties, without the count and the names of the sheets, which say
// nothing the workbook does not. `None` when it holds neither.
pub(crate) fn without_sheet_titles(text: &str) -> Result<Option<Vec<u8>>, roxmltree::Error> {
    let document = roxmltree::Document::parse(text)?;
    let titles: Vec<(Range<usize>, String)> = document
        .root_element()
        .children()
        .filter(|node| matches!(node.tag_name().name(), "HeadingPairs" | "TitlesOfParts"))
        .map(|node| (node.range(), String::new()))
        .collect();
    Ok((!titles.is_empty()).then(|| spliced(text, titles)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::is_cannot_splice;

    fn workbook(sheets: &str) -> String {
        format!(
            r#"<x:workbook xmlns:x="{MAIN_NAMESPACE}"><x:sheets>{sheets}</x:sheets></x:workbook>"#
        )
    }

    fn rename(sheet_id: u32, old: &str, new: &str) -> RenamedSheet {
        RenamedSheet {
            sheet_id,
            old: old.to_string(),
            new: new.to_string(),
        }
    }

    const TWO: &str =
        r#"<x:sheet  sheetId="1" name = 'One' state="hidden"/><x:sheet name="Two" sheetId="7"/>"#;

    #[test]
    fn only_the_names_change() {
        let renamed = with_sheet_names(
            &workbook(TWO),
            &[rename(1, "One", "Two"), rename(7, "Two", "a'<&\"b")],
        );
        let expected = r#"<x:sheet  sheetId="1" name = 'Two' state="hidden"/><x:sheet name="a&apos;&lt;&amp;&quot;b" sheetId="7"/>"#;
        assert_eq!(renamed.unwrap(), workbook(expected));
    }

    #[test]
    fn a_list_that_is_not_certain_is_refused() {
        let twice = TWO.replace("sheetId=\"7\"", "sheetId=\"1\"");
        let same_name = TWO.replace("Two", "ONE");
        for (sheets, renamed) in [
            (TWO, rename(3, "One", "New")),
            (TWO, rename(1, "Other", "New")),
            (TWO, rename(1, "One", "two")),
            (TWO, rename(1, "One", "a\u{1}")),
            (TWO, rename(1, "One", "_x0041_")),
            (&twice, rename(1, "One", "New")),
            (&same_name, rename(1, "One", "New")),
        ] {
            let error = with_sheet_names(&workbook(sheets), &[renamed]).unwrap_err();
            assert!(is_cannot_splice(&error), "{error}");
        }
    }

    #[test]
    fn the_titles_of_the_sheets_go_and_the_rest_stays() {
        let kept = "<Properties xmlns:vt=\"v\"><Company>A</Company></Properties>";
        let titles = "<HeadingPairs><vt:vector/></HeadingPairs><TitlesOfParts/>";
        let text = kept.replace("<Company>", &format!("{titles}<Company>"));
        assert_eq!(
            without_sheet_titles(&text).unwrap(),
            Some(kept.as_bytes().to_vec())
        );
        assert_eq!(without_sheet_titles(kept).unwrap(), None);
    }
}

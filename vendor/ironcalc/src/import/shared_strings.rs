use std::{
    collections::{hash_map::RandomState, HashMap, HashSet},
    hash::BuildHasher,
    io::Read,
};

use roxmltree::Node;

use crate::error::XlsxError;

/// A text that a cell holds itself
pub(crate) struct InlineText {
    pub(crate) text: String,
    /// The XML it is written with, when it has fonts of its own
    pub(crate) fonts: Option<String>,
}

/// The shared strings while the sheets are read. A text that a cell holds itself becomes one.
pub(crate) struct SharedStrings {
    strings: Vec<String>,
    // The last string of each text, by the hash of the text. Most files have no such cell,
    // so it is built for the first one.
    last: Option<HashMap<u64, Vec<usize>>>,
    hasher: RandomState,
    // The string of each text with fonts of its own, by the XML it is written with.
    with_fonts: HashMap<String, usize>,
    // Those texts, in order.
    twins: Vec<String>,
}

impl SharedStrings {
    pub(crate) fn new(strings: Vec<String>) -> SharedStrings {
        SharedStrings {
            strings,
            last: None,
            hasher: RandomState::new(),
            with_fonts: HashMap::new(),
            twins: Vec::new(),
        }
    }

    /// The index of a string for the text. One with fonts of its own shares it only with those
    /// written alike, so that a caller that keeps the fonts does not give them to another text.
    pub(crate) fn index_of_inline(&mut self, inline: &InlineText) -> usize {
        let Some(fonts) = &inline.fonts else {
            return self.index_of(&inline.text);
        };
        if let Some(index) = self.with_fonts.get(fonts) {
            return *index;
        }
        last_strings(&mut self.last, &self.strings, &self.hasher);
        let index = self.strings.len();
        self.strings.push(inline.text.clone());
        self.with_fonts.insert(fonts.clone(), index);
        self.twins.push(inline.text.clone());
        index
    }

    /// The index of the last string equal to `text`, which is added when there is none
    pub(crate) fn index_of(&mut self, text: &str) -> usize {
        let last = last_strings(&mut self.last, &self.strings, &self.hasher);
        let indexes = last.entry(self.hasher.hash_one(text)).or_default();
        if let Some(place) = place_of(&self.strings, indexes, text) {
            return indexes[place];
        }
        let index = self.strings.len();
        indexes.push(index);
        self.strings.push(text.to_string());
        index
    }

    /// The last string equal to a text is the one a plain cell gets, here and in the model, so
    /// a plain one follows those with fonts
    pub(crate) fn into_strings(self) -> Vec<String> {
        let mut strings = self.strings;
        let mut twinned = HashSet::new();
        for text in self.twins {
            if twinned.insert(text.clone()) {
                strings.push(text);
            }
        }
        strings
    }
}

fn place_of(strings: &[String], indexes: &[usize], text: &str) -> Option<usize> {
    indexes
        .iter()
        .position(|index| strings.get(*index).is_some_and(|string| string == text))
}

fn last_strings<'l>(
    last: &'l mut Option<HashMap<u64, Vec<usize>>>,
    strings: &[String],
    hasher: &RandomState,
) -> &'l mut HashMap<u64, Vec<usize>> {
    last.get_or_insert_with(|| {
        let mut last: HashMap<u64, Vec<usize>> = HashMap::with_capacity(strings.len());
        for (index, string) in strings.iter().enumerate() {
            let indexes = last.entry(hasher.hash_one(string.as_str())).or_default();
            match place_of(strings, indexes, string) {
                Some(place) => indexes[place] = index,
                None => indexes.push(index),
            }
        }
        last
    })
}

/// Reads the list of shared strings in an Excel workbook
/// Note than in IronCalc we lose _internal_ styling of a string
/// See Section 18.4
pub(crate) fn read_shared_strings<R: Read + std::io::Seek>(
    archive: &mut zip::read::ZipArchive<R>,
    path: &str,
) -> Result<Vec<String>, XlsxError> {
    match archive.by_name(path) {
        Ok(mut file) => {
            let mut text = String::new();
            file.read_to_string(&mut text)?;
            read_shared_strings_from_string(&text)
        }
        Err(_e) => Ok(Vec::new()),
    }
}

/// Reads the list of shared strings from the XML of the part
pub fn read_shared_strings_from_string(text: &str) -> Result<Vec<String>, XlsxError> {
    let doc = roxmltree::Document::parse(text)?;
    let mut shared_strings = Vec::new();
    for node in doc.descendants().filter(|n| n.has_tag_name("si")) {
        let mut text = String::new();
        for inner in node.descendants().skip(1) {
            // The schema has no such thing, and every level would hold the text again.
            if inner.has_tag_name("si") {
                return Err(XlsxError::Xml(
                    "A shared string is inside another".to_string(),
                ));
            }
            if inner.has_tag_name("t") && !is_phonetic_run_text(inner) {
                text.push_str(&decode_xlsx_escapes(inner.text().unwrap_or("")));
            }
        }
        shared_strings.push(text);
    }
    Ok(shared_strings)
}

/// A phonetic run (`<rPh>`) holds the reading of the text above it (furigana), not part of
/// the text itself, so Excel leaves it out of the cell's value.
pub(crate) fn is_phonetic_run_text(node: Node) -> bool {
    node.ancestors().any(|n| n.has_tag_name("rPh"))
}

/// Decodes Excel's `_xXXXX_` escape sequences for characters that are invalid in XML 1.0.
/// For example, `_x0001_` → U+0001 (SOH).
pub(crate) fn decode_xlsx_escapes(s: &str) -> String {
    if !s.contains("_x") {
        return s.to_string();
    }

    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut result = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        // Look for _xHHHH_ pattern (7 bytes: '_', 'x', 4 hex digits, '_')
        if i + 6 < len && bytes[i] == b'_' && bytes[i + 1] == b'x' && bytes[i + 6] == b'_' {
            let hex = &s[i + 2..i + 6];

            if hex.chars().all(|c| c.is_ascii_hexdigit()) {
                if let Ok(code) = u32::from_str_radix(hex, 16) {
                    if let Some(c) = char::from_u32(code) {
                        result.push(c);
                        i += 7;
                        continue;
                    }
                }
            }
        }

        if let Some(c) = s[i..].chars().next() {
            result.push(c);
            i += c.len_utf8();
        } else {
            break;
        }
    }

    result
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn test_shared_strings() {
        let xml_string = r#"
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="3" uniqueCount="3">
    <si>
        <t>A string</t>
    </si>
    <si>
        <t>A second String</t>
    </si>
    <si>
        <r>
            <t>Hello</t>
        </r>
            <r>
            <rPr>
                <b/>
                <sz val="11"/>
                <color rgb="FFFF0000"/>
                <rFont val="Inter"/>
                <family val="2"/>
                <scheme val="minor"/>
            </rPr>
            <t xml:space="preserve"> World</t>
        </r>
    </si>
</sst>"#;
        let shared_strings = read_shared_strings_from_string(xml_string.trim()).unwrap();
        assert_eq!(
            shared_strings,
            [
                "A string".to_string(),
                "A second String".to_string(),
                "Hello World".to_string()
            ]
        );
    }

    #[test]
    fn test_an_item_inside_an_item_is_an_error() {
        for inner in ["<si/>", "<r><si><t>b</t></si></r>"] {
            let xml = format!("<sst><si><t>a</t>{inner}</si></sst>");
            let error = read_shared_strings_from_string(&xml).unwrap_err();
            assert!(error.to_string().contains("inside another"), "{error}");
        }
        let siblings = "<sst><si><t>a</t></si><si/><extLst><si><t>b</t></si></extLst></sst>";
        assert_eq!(
            read_shared_strings_from_string(siblings).unwrap(),
            ["a", "", "b"]
        );
    }

    #[test]
    fn test_phonetic_runs_are_not_part_of_the_text() {
        let xml_string = r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="2" uniqueCount="2"><si><t>東京</t><rPh sb="0" eb="2"><t>トウキョウ</t></rPh><phoneticPr fontId="1"/></si><si><r><t>大</t></r><r><t>阪</t></r><rPh sb="0" eb="1"><t>オオ</t></rPh><rPh sb="1" eb="2"><t>サカ</t></rPh></si></sst>"#;
        let shared_strings = read_shared_strings_from_string(xml_string).unwrap();
        assert_eq!(shared_strings, ["東京".to_string(), "大阪".to_string()]);
    }

    #[test]
    fn test_decode_xlsx_escapes_control_chars() {
        assert_eq!(decode_xlsx_escapes("_x0001_"), "\x01");
        assert_eq!(decode_xlsx_escapes("_x001F_"), "\x1F");
        assert_eq!(decode_xlsx_escapes("_x000B_"), "\x0B");
        assert_eq!(decode_xlsx_escapes("hello_x0001_world"), "hello\x01world");
    }

    #[test]
    fn test_decode_xlsx_escapes_literal_underscore() {
        // _x005F_ decodes to underscore; the rest is literal
        assert_eq!(decode_xlsx_escapes("_x005F_x0001_"), "_x0001_");
        assert_eq!(decode_xlsx_escapes("_x005F_x005F_"), "_x005F_");
    }

    #[test]
    fn test_decode_xlsx_escapes_non_patterns() {
        // Strings that look similar but are not valid _xHHHH_ patterns
        assert_eq!(decode_xlsx_escapes("_xGGGG_"), "_xGGGG_"); // non-hex digits
        assert_eq!(decode_xlsx_escapes("_x001"), "_x001"); // too short
        assert_eq!(decode_xlsx_escapes("_x00001_"), "_x00001_"); // 5 hex digits
        assert_eq!(decode_xlsx_escapes("plain text"), "plain text");
        assert_eq!(decode_xlsx_escapes("_hello"), "_hello");
    }

    #[test]
    fn test_decode_xlsx_escapes_nul() {
        assert_eq!(decode_xlsx_escapes("_x0000_"), "\x00");
    }
}

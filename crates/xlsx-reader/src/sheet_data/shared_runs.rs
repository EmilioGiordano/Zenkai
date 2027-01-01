use std::sync::Arc;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use super::runs::RunsXml;
use super::xml::resolve_reference;
use crate::text::{decode_xlsx_escapes, with_line_feeds};

const ITEM: &[u8] = b"si";

// The runs of the items of `xml` with fonts of their own, by the place of the item. `texts` are
// what the importer read from the same XML: fonts of an item it reads otherwise are not kept.
pub(crate) fn runs_of_items(xml: &str, texts: &[String]) -> Vec<(usize, Arc<str>)> {
    read_items(xml, texts).unwrap_or_default()
}

fn read_items(xml: &str, texts: &[String]) -> Option<Vec<(usize, Arc<str>)>> {
    let mut reader = Reader::from_str(xml);
    let mut runs = Vec::new();
    let mut place = 0;
    loop {
        match reader.read_event().ok()? {
            Event::Start(start) if start.local_name().as_ref() == ITEM => {
                let item = read_item(&mut reader, &start)?;
                let text = texts.get(place)?;
                if let Some(xml) = item.runs.filter(|_| item.has_fonts && item.text == *text) {
                    runs.push((place, Arc::from(xml)));
                }
                place += 1;
            }
            Event::Empty(start) if start.local_name().as_ref() == ITEM => place += 1,
            Event::Eof => return (place == texts.len()).then_some(runs),
            _ => {}
        }
    }
}

struct Item {
    text: String,
    has_fonts: bool,
    runs: Option<String>,
}

fn read_item(reader: &mut Reader<&[u8]>, item: &BytesStart<'_>) -> Option<Item> {
    let mut text = String::new();
    let mut has_fonts = false;
    let mut runs = Some(RunsXml::of(item));
    let mut depth = 0usize;
    loop {
        match reader.read_event().ok()? {
            Event::Start(start) => match start.local_name().as_ref() {
                b"t" => {
                    let piece = read_text(reader)?;
                    runs = runs.and_then(|runs| runs.text(&piece));
                    text.push_str(&piece);
                }
                // The reading of a text, which the model does not keep either.
                b"rPh" => {
                    reader.read_to_end(start.name()).ok()?;
                }
                name => {
                    has_fonts |= name == b"rPr";
                    runs = runs.and_then(|runs| runs.start(&start));
                    depth += 1;
                }
            },
            Event::Empty(start) => {
                has_fonts |= start.local_name().as_ref() == b"rPr";
                runs = runs.and_then(|runs| match start.local_name().as_ref() {
                    b"t" => runs.text(""),
                    b"rPh" => Some(runs),
                    _ => runs.empty(&start),
                });
            }
            Event::End(_) if depth == 0 => {
                return Some(Item {
                    text,
                    has_fonts,
                    runs: runs.and_then(RunsXml::finish),
                });
            }
            Event::End(end) => {
                runs = runs.and_then(|runs| runs.end(&end));
                depth -= 1;
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

fn read_text(reader: &mut Reader<&[u8]>) -> Option<String> {
    let mut text = String::new();
    loop {
        match reader.read_event().ok()? {
            Event::Text(piece) => {
                let piece = String::from_utf8(piece.to_vec()).ok()?;
                text.push_str(&with_line_feeds(piece.into()));
            }
            Event::GeneralRef(reference) => text.push(resolve_reference(&reference).ok()?),
            Event::End(_) => return Some(decode_xlsx_escapes(&text).into_owned()),
            Event::Start(inner) => {
                reader.read_to_end(inner.name()).ok()?;
            }
            Event::Eof => return None,
            // What is left out here makes the letters differ if the importer reads it.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use ironcalc::import::read_shared_strings_from_string;

    use super::*;

    fn runs(xml: &str) -> Vec<(usize, String)> {
        let texts = read_shared_strings_from_string(xml).unwrap();
        let runs = runs_of_items(xml, &texts).into_iter();
        runs.map(|(place, runs)| (place, runs.to_string()))
            .collect()
    }

    const BOLD: &str = "<r><t>a</t></r><r><rPr><b/></rPr><t>b</t></r>";

    #[test]
    fn the_items_with_fonts_are_kept_by_their_place() {
        let items = [
            "<si><t>plain</t></si>",
            "<si/>",
            "<!-- <si><t>hidden</t></si> -->",
            &format!("<si>{BOLD}</si>"),
            "<si><r><t>no fonts</t></r></si>",
            &format!("\r\n <si>\n  {BOLD}\n</si>"),
        ];
        let kept = [(2, BOLD.to_string()), (4, BOLD.to_string())];
        let xml = format!("<sst>{}</sst>", items.concat());
        assert_eq!(runs(&xml), kept);
        let prefixed = xml
            .replace('<', "<x:")
            .replace("<x:/", "</x:")
            .replace("<x:!", "<!");
        let prefixed = prefixed.replacen("<x:sst", "<x:sst xmlns:x=\"main\"", 1);
        assert_eq!(runs(&prefixed), kept);
    }

    #[test]
    fn the_letters_are_those_the_importer_reads() {
        let item = |text: &str| format!("<sst><si><r><rPr><i/></rPr><t>{text}</t></r></si></sst>");
        for (text, written) in [
            ("a &lt; b &amp; c", "a &lt; b &amp; c"),
            ("&#241;", "ñ"),
            ("a\r\nb", "a&#xA;b"),
            ("_x0041_", "A"),
        ] {
            let kept = format!("<r><rPr><i/></rPr><t>{written}</t></r>");
            assert_eq!(runs(&item(text)), [(0, kept)], "{text}");
        }
    }

    #[test]
    fn an_odd_item_does_not_take_the_fonts_of_the_others() {
        for odd in ["a<![CDATA[b]]>", "a<x>b</x>c", "a<!-- cut -->b", "a<?p?>b"] {
            let item = format!("<si><r><rPr><i/></rPr><t>{odd}</t></r></si>");
            let xml = format!("<sst>{item}<si>{BOLD}</si></sst>");
            assert_eq!(runs(&xml).last(), Some(&(1, BOLD.to_string())), "{odd}");
        }
    }

    #[test]
    fn the_reading_of_a_text_is_left_out_of_its_runs() {
        let reading = r#"<rPh sb="0" eb="1"><t>c</t></rPh><phoneticPr fontId="1"/>"#;
        let xml = format!("<sst><si>{BOLD}{reading}</si></sst>");
        assert_eq!(runs(&xml), [(0, BOLD.to_string())]);
    }

    #[test]
    fn no_fonts_are_kept_when_the_items_are_not_those_of_the_importer() {
        let xml = format!("<sst><si>{BOLD}</si><si>{BOLD}</si></sst>");
        let text = |text: &str| text.to_string();
        assert_eq!(runs_of_items(&xml, &[text("ab")]), []);
        let other = runs_of_items(&xml, &[text("other"), text("ab")]);
        assert_eq!(other, [(1, Arc::<str>::from(BOLD))]);
    }
}

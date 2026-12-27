// The runs of a text a cell holds itself, rewritten as the content of the <si> of a shared string.
// Runs of any other shape than Excel's are not kept: a part that holds them may not open again.

use ironcalc::export::get_shared_string_item_xml;
use quick_xml::events::{BytesEnd, BytesStart};

use super::xml::is_xml_char;

// Far past the fonts of a text of 32,767 characters that a person gave it.
const MAX_RUNS_BYTES: usize = 1024 * 1024;

const FONT_ELEMENTS: [&[u8]; 15] = [
    b"rFont",
    b"charset",
    b"family",
    b"b",
    b"i",
    b"strike",
    b"outline",
    b"shadow",
    b"condense",
    b"extend",
    b"color",
    b"sz",
    b"u",
    b"vertAlign",
    b"scheme",
];

#[derive(Clone, Copy)]
enum Place {
    Item,
    Run,
    Font,
    FontElement,
    AfterFont,
    AfterText,
}

// Every step gives None for a shape it does not take.
pub(super) struct RunsXml {
    // The one of the <is>, with its colon. The shared strings part has none.
    prefix: Vec<u8>,
    xml: String,
    place: Place,
}

impl RunsXml {
    pub(super) fn of(item: &BytesStart<'_>) -> RunsXml {
        let name = item.name();
        let name = name.as_ref();
        let local = item.local_name().as_ref().len();
        RunsXml {
            prefix: name[..name.len() - local].to_vec(),
            xml: String::new(),
            place: Place::Item,
        }
    }

    // What stands between the angle brackets, without the prefix.
    fn tag<'t>(&self, start: &'t BytesStart<'_>) -> Option<&'t str> {
        let tag = std::str::from_utf8(start.strip_prefix(self.prefix.as_slice())?).ok()?;
        let plain = start.name().as_ref().len()
            == self.prefix.len() + start.local_name().as_ref().len()
            && start
                .attributes()
                .all(|attribute| attribute.is_ok_and(|a| a.key.prefix().is_none()));
        (plain && tag.chars().all(is_xml_char)).then(|| tag.trim_end())
    }

    pub(super) fn start(mut self, start: &BytesStart<'_>) -> Option<RunsXml> {
        let tag = self.tag(start)?;
        self.place = match (self.place, start.local_name().as_ref()) {
            (Place::Item, b"r") => {
                self.xml.push_str("<r>");
                return Some(self.at(Place::Run));
            }
            (Place::Run, b"rPr") => Place::Font,
            (Place::Font, name) if FONT_ELEMENTS.contains(&name) => Place::FontElement,
            _ => return None,
        };
        self.xml.push_str(&format!("<{tag}>"));
        Some(self)
    }

    pub(super) fn empty(mut self, start: &BytesStart<'_>) -> Option<RunsXml> {
        let tag = self.tag(start)?;
        match (self.place, start.local_name().as_ref()) {
            (Place::Item, b"phoneticPr") => Some(self),
            (Place::Run, b"rPr") => Some(self.at(Place::AfterFont)),
            (Place::Font, name) if FONT_ELEMENTS.contains(&name) => {
                self.xml.push_str(&format!("<{tag}/>"));
                Some(self)
            }
            _ => None,
        }
    }

    // The whole <t> of a run.
    pub(super) fn text(mut self, text: &str) -> Option<RunsXml> {
        let (Place::Run | Place::AfterFont) = self.place else {
            return None;
        };
        if self.xml.len() + text.len() > MAX_RUNS_BYTES {
            return None;
        }
        let item = get_shared_string_item_xml(text);
        let written = item.strip_prefix("<si>")?.strip_suffix("</si>")?;
        self.xml.push_str(written);
        Some(self.at(Place::AfterText))
    }

    pub(super) fn end(mut self, end: &BytesEnd<'_>) -> Option<RunsXml> {
        let after = match self.place {
            Place::FontElement => Place::Font,
            Place::Font => Place::AfterFont,
            Place::AfterText => Place::Item,
            Place::Item | Place::Run | Place::AfterFont => return None,
        };
        let name = end.local_name();
        let name = std::str::from_utf8(name.as_ref()).ok()?;
        self.xml.push_str(&format!("</{name}>"));
        Some(self.at(after))
    }

    pub(super) fn finish(self) -> Option<String> {
        let whole = matches!(self.place, Place::Item) && !self.xml.is_empty();
        (whole && self.xml.len() <= MAX_RUNS_BYTES).then_some(self.xml)
    }

    fn at(self, place: Place) -> RunsXml {
        RunsXml { place, ..self }
    }
}

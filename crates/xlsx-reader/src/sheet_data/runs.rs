// The runs of a text a cell holds itself, written as the <si> of a shared string holds them, so
// that a save can put them in the shared strings part. Runs of any other shape than Excel's are
// not kept, and the text is then saved without them.

use ironcalc::export::get_shared_string_item_xml;
use quick_xml::events::{BytesEnd, BytesStart};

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

#[derive(Clone, Copy, Default)]
enum Place {
    #[default]
    Item,
    Run,
    Font,
    FontElement,
    AfterFont,
    AfterText,
}

// Every step gives None for a shape it does not take.
#[derive(Default)]
pub(super) struct RunsXml {
    xml: String,
    place: Place,
}

impl RunsXml {
    pub(super) fn start(mut self, start: &BytesStart<'_>) -> Option<RunsXml> {
        let tag = unprefixed(start)?;
        self.place = match (self.place, start.name().as_ref()) {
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
        let tag = unprefixed(start)?;
        match (self.place, start.name().as_ref()) {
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
        let name = end.name();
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

// What stands between the angle brackets, when no name in it has a prefix: the shared strings
// part may not declare it.
fn unprefixed<'a>(start: &'a BytesStart<'_>) -> Option<&'a str> {
    let plain = start.name().prefix().is_none()
        && start
            .attributes()
            .all(|attribute| attribute.is_ok_and(|a| a.key.prefix().is_none()));
    plain
        .then(|| std::str::from_utf8(start).ok())
        .flatten()
        .map(str::trim_end)
}

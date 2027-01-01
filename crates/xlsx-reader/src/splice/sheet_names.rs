// Copies a part of the package while the sheets it names get other names. Every other byte
// stays. A reference in a place this does not know, or one that cannot be read, is an error:
// the part would otherwise point at a sheet that is not there any more.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{self, Read};
use std::ops::Range;

use ironcalc::base::expressions::utils::quote_name;
use ironcalc::base::{
    ends_over_several_sheets, with_sheet_lost, with_sheets_renamed, with_sheets_renamed_among,
};
use quick_xml::events::{BytesDecl, BytesStart};

use super::{MAX_FORMULA_BYTES, Markup, Scanner, cannot_splice, scanner, skip_space, tag_name};
use crate::drawing_cells::declares_utf8;
use crate::limits::MAX_FORMULA_CHARS;
use crate::stream::CHUNK_BYTES;
use crate::text::with_line_feeds;

// The roots of parts that name no sheet, or only as text a rename leaves alone in Excel.
const ROOTS_WITHOUT_REFERENCES: [&[u8]; 12] = [
    b"sst",
    b"styleSheet",
    b"theme",
    b"comments",
    b"ThreadedComments",
    b"personList",
    b"externalLink",
    b"pivotCacheRecords",
    b"metadata",
    b"calcChain",
    b"Properties",
    b"coreProperties",
];
const FORMULA_ELEMENTS: [&[u8]; 8] = [
    b"f",
    b"sqref",
    b"formula",
    b"formula1",
    b"formula2",
    b"calculatedColumnFormula",
    b"totalsRowFormula",
    b"definedName",
];
const FORMULA_ATTRIBUTES: [&[u8]; 10] = [
    b"textlink",
    b"cellRange",
    b"linkedCell",
    b"listFillRange",
    b"fmlaLink",
    b"fmlaRange",
    b"fmlaTxbx",
    b"fmlaPict",
    b"fmlaGroup",
    b"formula",
];
// They hold a sheet's name as it is, without quotes.
const SHEET_NAME_ELEMENTS: [&[u8]; 3] = [b"worksheetSource", b"rangeSet", b"dataRef"];
const PROSE_ELEMENTS: [&[u8]; 14] = [
    b"t",
    b"v",
    b"text",
    b"author",
    b"lpstr",
    b"font",
    b"div",
    b"span",
    b"oddHeader",
    b"oddFooter",
    b"evenHeader",
    b"evenFooter",
    b"firstHeader",
    b"firstFooter",
];
const PROSE_ATTRIBUTES: [&[u8]; 14] = [
    b"descr",
    b"title",
    b"name",
    b"tooltip",
    b"display",
    b"displayName",
    b"prompt",
    b"promptTitle",
    b"error",
    b"errorTitle",
    b"alt",
    b"caption",
    b"uniqueName",
    b"v",
];

// What happens to a link or the source of a pivot table that leads to one of the sheets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Links {
    #[default]
    Follow,
    // Excel leaves those that lead to a deleted sheet as they are.
    Stay,
}

// What a formula has once written in the place of a sheet it names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Named {
    #[default]
    NewName,
    // `#REF!`, for the whole reference.
    Lost,
}

const LOST: &str = "#REF!";

// Where the sheets of the file are in it and now.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Moved {
    by_name: HashMap<String, (usize, usize)>,
    // By the name in upper case, which two sheets can share: the first has it.
    places: HashMap<String, (usize, usize)>,
    // The characters of the longest of those in upper case, as long as any other spelling.
    longest: usize,
}

impl Moved {
    fn new<'a>(in_file: impl IntoIterator<Item = (u32, &'a str)>, now: &[u32]) -> Moved {
        let places_now: HashMap<u32, usize> = now.iter().copied().zip(0..).collect();
        let mut by_name = HashMap::new();
        let mut places = HashMap::new();
        for (place, (id, name)) in in_file.into_iter().enumerate() {
            let Some(now) = places_now.get(&id) else {
                continue;
            };
            by_name.insert(name.to_string(), (place, *now));
            places.entry(name.to_uppercase()).or_insert((place, *now));
        }
        let lengths = places.keys().map(|name: &String| name.chars().count());
        Moved {
            longest: lengths.max().unwrap_or(0),
            by_name,
            places,
        }
    }

    // Whether `formula` reads several sheets whose first and last went past each other.
    fn passed_in(&self, formula: &str) -> bool {
        match ends_over_several_sheets(formula) {
            Some(ends) => ends.iter().any(|(first, last)| self.passed(first, last)),
            None => self.passed_in_unread(formula),
        }
    }

    // As the parser finds a sheet: the one spelled so, else the first in any case.
    fn place(&self, name: &str) -> Option<(usize, usize)> {
        let exact = self.by_name.get(name);
        exact
            .or_else(|| self.places.get(&name.to_uppercase()))
            .copied()
    }

    fn passed(&self, first: &str, last: &str) -> bool {
        let places = self.place(first).zip(self.place(last));
        places.is_some_and(|(first, last)| (first.0 < last.0) != (first.1 < last.1))
    }

    // In a text that cannot be read it is not known where the name before a colon starts, so each
    // place that leaves the name of a sheet there counts.
    fn passed_in_unread(&self, text: &str) -> bool {
        if !text.contains(':') {
            return false;
        }
        let text = text.replace("''", "'");
        let longest_last = self.longest * char::MAX.len_utf8() + "':'".len();
        let mut colon = None;
        for (at, c) in text.char_indices() {
            match (c, colon) {
                (':', _) => colon = Some(at),
                ('!', Some(colon)) if at - colon <= longest_last => {
                    let last = text[colon + 1..at].trim_matches('\'');
                    let before = text[..colon].trim_end_matches('\'');
                    let passed = self.place(last).is_some()
                        && before
                            .char_indices()
                            .rev()
                            .take(self.longest)
                            .any(|(start, _)| self.passed(&before[start..], last));
                    if passed {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }
}

// The references over several sheets to find.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum OverSeveral {
    #[default]
    NotAsked,
    Any,
    Passed(Moved),
}

// The sheets that get another name, all at once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SheetRenames {
    // By the old name in upper case, as Excel compares them.
    new_names: HashMap<String, String>,
    // The sheets of the file, in upper case, where they are known. Without them a reference over
    // several sheets is not told from a range that starts at a name.
    sheets: HashSet<String>,
    links: Links,
    named: Named,
    over_several: OverSeveral,
}

impl SheetRenames {
    pub fn new<'a>(renames: impl IntoIterator<Item = (&'a str, &'a str)>) -> SheetRenames {
        SheetRenames {
            new_names: renames
                .into_iter()
                .map(|(old, new)| (old.to_uppercase(), new.to_string()))
                .collect(),
            sheets: HashSet::new(),
            links: Links::Follow,
            named: Named::NewName,
            over_several: OverSeveral::NotAsked,
        }
    }

    // To find what reads several sheets whose first and last went past each other. `in_file` are
    // the sheets of the file with their names there, and `now` the order they have.
    pub fn moved<'a>(
        in_file: impl IntoIterator<Item = (u32, &'a str)>,
        now: &[u32],
    ) -> SheetRenames {
        SheetRenames {
            links: Links::Stay,
            over_several: OverSeveral::Passed(Moved::new(in_file, now)),
            ..SheetRenames::default()
        }
    }

    pub fn among<'a>(&self, sheets: impl IntoIterator<Item = &'a str>) -> SheetRenames {
        SheetRenames {
            sheets: sheets.into_iter().map(str::to_uppercase).collect(),
            ..self.clone()
        }
    }

    // To find what reads sheets that are deleted, which get a name no sheet can have.
    pub(crate) fn removed<'a>(names: impl IntoIterator<Item = &'a str>) -> SheetRenames {
        SheetRenames {
            links: Links::Stay,
            ..SheetRenames::new(names.into_iter().map(|name| (name, "?")))
        }
    }

    // To write a part without its references to sheets that are deleted, where Excel is known to
    // write `#REF!`: the ranges of a chart and the link of a text box.
    pub(crate) fn lost<'a>(names: impl IntoIterator<Item = &'a str>) -> SheetRenames {
        SheetRenames {
            named: Named::Lost,
            ..SheetRenames::removed(names)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.new_names.is_empty() && self.over_several == OverSeveral::NotAsked
    }

    pub(crate) fn new_name(&self, sheet: &str) -> Option<&str> {
        self.new_names
            .get(&sheet.to_uppercase())
            .map(String::as_str)
    }

    pub(crate) fn mentioned_in(&self, text: &str) -> bool {
        let text = text.replace("''", "'").to_uppercase();
        self.new_names.keys().any(|old| text.contains(old))
    }

    // `None` when `formula` names none of the sheets.
    fn in_formula(&self, formula: &str) -> io::Result<Option<String>> {
        let found = match &self.over_several {
            OverSeveral::NotAsked => None,
            OverSeveral::Any => Some(
                formula.contains(':')
                    && ends_over_several_sheets(formula).is_none_or(|ends| !ends.is_empty()),
            ),
            OverSeveral::Passed(moved) => Some(moved.passed_in(formula)),
        };
        if let Some(found) = found {
            return Ok(found.then(|| formula.to_string()));
        }
        let is_sheet = |name: &str| self.sheets.contains(&name.to_uppercase());
        match with_sheets_renamed_among(formula, |sheet| self.new_name(sheet), is_sheet) {
            Some(Cow::Owned(_)) if self.named == Named::Lost => self.lost_whole(formula).map(Some),
            Some(Cow::Owned(renamed)) if renamed.chars().nth(MAX_FORMULA_CHARS).is_some() => Err(
                cannot_splice("a formula is too long with the new name of a sheet"),
            ),
            Some(Cow::Owned(renamed)) => Ok(Some(renamed)),
            Some(Cow::Borrowed(_)) => Ok(None),
            None if self.mentioned_in(formula) => Err(cannot_splice(
                "a reference to a renamed sheet that cannot be read",
            )),
            None => Ok(None),
        }
    }

    // Only for a formula that is one reference: what Excel leaves of a longer one is not known.
    fn lost_whole(&self, formula: &str) -> io::Result<String> {
        let read = RefCell::new(None);
        with_sheets_renamed(formula, |sheet| {
            let new = self.new_name(sheet)?;
            *read.borrow_mut() = Some(sheet.to_string());
            Some(new)
        });
        let left = read
            .into_inner()
            .and_then(|sheet| with_sheet_lost(formula, &sheet));
        left.filter(|left| left == LOST)
            .ok_or_else(|| cannot_splice("a formula that reads more than cells of a deleted sheet"))
    }

    // The location inside this workbook a relationship points at, as `#'My%20sheet'!A1`.
    fn in_target(&self, target: &str) -> io::Result<Option<String>> {
        let Some(location) = target.strip_prefix('#') else {
            return Ok(None);
        };
        let decoded = percent_decoded(location).unwrap_or_else(|| location.to_string());
        let renamed = self.in_formula(&decoded)?;
        Ok(renamed.map(|location| format!("#{}", percent_encoded(&location))))
    }

    // The pivot table a chart shows, as `[Book.xlsx]Sheet!PivotTable1`. Excel does not quote
    // the sheet there, but others do; a name that starts to need quotes follows neither.
    fn in_pivot_source(&self, source: &str) -> io::Result<Option<String>> {
        let start = source.rfind(']').map_or(0, |at| at + 1);
        let Some(length) = source[start..].rfind('!') else {
            return Ok(None);
        };
        let written = &source[start..start + length];
        let quoted = written
            .strip_prefix('\'')
            .and_then(|name| name.strip_suffix('\''))
            .map(|name| name.replace("''", "'"));
        let Some(new) = self.new_name(quoted.as_deref().unwrap_or(written)) else {
            return Ok(None);
        };
        if self.named == Named::Lost {
            return Err(cannot_splice(
                "a chart shows a pivot table of a deleted sheet",
            ));
        }
        let sheet = match quoted {
            Some(_) => format!("'{}'", new.replace('\'', "''")),
            None if quote_name(new) == new || quote_name(written) != written => new.to_string(),
            None => {
                return Err(cannot_splice(
                    "the source of a pivot chart whose sheet starts to need quotes",
                ));
            }
        };
        Ok(Some(format!(
            "{}{sheet}{}",
            &source[..start],
            &source[start + length..]
        )))
    }
}

fn percent_decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let (byte, after) = match first {
            b'%' => {
                let digits = std::str::from_utf8(after.get(..2)?).ok()?;
                (u8::from_str_radix(digits, 16).ok()?, &after[2..])
            }
            _ => (first, after),
        };
        bytes.push(byte);
        rest = after;
    }
    String::from_utf8(bytes).ok()
}

fn percent_encoded(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for c in text.chars() {
        let special = matches!(
            c,
            ' ' | '%' | '#' | '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}'
        );
        if special || c.is_control() {
            for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                encoded.push_str(&format!("%{byte:02X}"));
            }
        } else {
            encoded.push(c);
        }
    }
    encoded
}

// `text` as a part holds it. A character reference of the part may stand for one XML has no
// place for.
fn written(text: &str) -> io::Result<String> {
    let has_no_place = |c: char| matches!(c, '\u{0}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}');
    match text.contains(has_no_place) {
        true => Err(cannot_splice(
            "a reference with a character XML cannot hold",
        )),
        false => Ok(escaped(text)),
    }
}

pub(crate) fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            '\t' => escaped.push_str("&#9;"),
            '\n' => escaped.push_str("&#10;"),
            '\r' => escaped.push_str("&#13;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

fn unescaped(raw: &[u8]) -> io::Result<Cow<'_, str>> {
    let text = std::str::from_utf8(raw).map_err(cannot_splice)?;
    quick_xml::escape::unescape(text).map_err(cannot_splice)
}

// An attribute turns its line ends into spaces instead, so this is only for an element.
fn unescaped_text(raw: &[u8]) -> io::Result<String> {
    let text = std::str::from_utf8(raw).map_err(cannot_splice)?;
    let text = with_line_feeds(text.into());
    let text = quick_xml::escape::unescape(&text).map_err(cannot_splice)?;
    Ok(text.into_owned())
}

// Of the markup a part starts with, which may be its XML declaration.
pub(crate) fn is_utf8_after(markup: &[u8]) -> bool {
    if !markup
        .strip_prefix(b"<?xml")
        .and_then(<[u8]>::first)
        .is_some_and(u8::is_ascii_whitespace)
    {
        return true;
    }
    let declaration = markup[2..].strip_suffix(b"?>").map(std::str::from_utf8);
    matches!(declaration, Some(Ok(text)) if declares_utf8(&BytesDecl::from_start(BytesStart::from_content(text, 3))))
}

fn local_name(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|byte| *byte == b':') {
        Some(at) => &name[at + 1..],
        None => name,
    }
}

fn prefix(name: &[u8]) -> &[u8] {
    &name[..name.len() - local_name(name).len()]
}

// A sheet is named before a `!`, which may be written as a character reference.
fn may_hold_reference(raw: &[u8]) -> bool {
    raw.contains(&b'!') || raw.windows(2).any(|pair| pair == b"&#")
}

pub(crate) struct Attribute {
    pub(crate) name: Range<usize>,
    pub(crate) value: Range<usize>,
}

// Of the start tag `tag` begins with.
pub(crate) fn attributes(tag: &[u8]) -> io::Result<Vec<Attribute>> {
    let broken = || cannot_splice("a tag whose attributes cannot be read");
    let mut found = Vec::new();
    let mut at = 1 + tag_name(tag).len();
    loop {
        at = skip_space(tag, at);
        if matches!(tag.get(at), None | Some(b'/' | b'>')) {
            return Ok(found);
        }
        let start = at;
        while tag
            .get(at)
            .is_some_and(|b| !b.is_ascii_whitespace() && !matches!(b, b'=' | b'/' | b'>'))
        {
            at += 1;
        }
        let name = start..at;
        at = skip_space(tag, at);
        if name.is_empty() || tag.get(at) != Some(&b'=') {
            return Err(broken());
        }
        at = skip_space(tag, at + 1);
        let quote = *tag
            .get(at)
            .filter(|b| matches!(b, b'"' | b'\''))
            .ok_or_else(broken)?;
        let start = at + 1;
        let rest = tag.get(start..).ok_or_else(broken)?;
        let length = rest.iter().position(|b| *b == quote).ok_or_else(broken)?;
        found.push(Attribute {
            name,
            value: start..start + length,
        });
        at = start + length + 1;
    }
}

// Whose the formulas of the rows of a part are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowFormulas {
    // The rows that name a renamed sheet are written again from the model.
    OfTheModel,
    OfThePart,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Text {
    Formula,
    PivotSource,
    Prose,
    Unknown,
}

// How far a step got through the text between two tags.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    // The next step goes on with it.
    Unfinished,
    ToTheMarkup,
    ToTheEnd,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Start,
    Prolog,
    Content,
    Rows,
    // Nothing left names a sheet.
    Rest,
    End,
}

pub(crate) struct Renamed<'r, R> {
    scan: Scanner<R>,
    renames: &'r SheetRenames,
    rows: RowFormulas,
    place: Place,
    text: Text,
    in_pivot_source: bool,
    in_label_cells: bool,
    // The prefix of the root, which tells its own elements from those of an extension.
    root_prefix: Vec<u8>,
    in_utf8: bool,
    // A comment or a processing instruction cuts the text being read in two.
    split: bool,
    has_text: bool,
    // Part of the text being read is written already, unchecked but for what may name a sheet.
    cut: bool,
    changed: bool,
    ready: Vec<u8>,
    read: usize,
}

impl<'r, R: Read> Renamed<'r, R> {
    pub(crate) fn new(part: R, renames: &'r SheetRenames, rows: RowFormulas) -> Self {
        Renamed {
            scan: scanner(part),
            renames,
            rows,
            place: Place::Start,
            text: Text::Unknown,
            in_pivot_source: false,
            in_label_cells: false,
            root_prefix: Vec::new(),
            in_utf8: true,
            split: false,
            has_text: false,
            cut: false,
            changed: false,
            ready: Vec::new(),
            read: 0,
        }
    }

    // Adds to `ready` at most a window, a tag or a reference, whatever the part holds.
    fn step(&mut self) -> io::Result<()> {
        match self.place {
            Place::Start => self.start(),
            Place::Rest => {
                let window = self.scan.input.available(1)?;
                let count = window.len();
                self.ready.extend_from_slice(window);
                self.scan.input.consume(count);
                if count == 0 {
                    self.place = Place::End;
                }
                Ok(())
            }
            Place::Prolog | Place::Content | Place::Rows => {
                let run = match (self.place, self.text) {
                    (Place::Content, Text::Formula | Text::PivotSource) => self.reference()?,
                    (Place::Content, Text::Unknown) => self.unknown_text()?,
                    _ => self.plain_text()?,
                };
                match run {
                    Run::Unfinished => Ok(()),
                    Run::ToTheMarkup => self.markup(),
                    Run::ToTheEnd => {
                        self.place = Place::End;
                        Ok(())
                    }
                }
            }
            Place::End => Ok(()),
        }
    }

    // A part that is not XML, such as a picture, is copied. The scan reads ASCII markup, so one
    // in UTF-16 or UTF-32 is refused.
    fn start(&mut self) -> io::Result<()> {
        let window = self.scan.input.available(CHUNK_BYTES)?;
        let marked = [&[0xFE, 0xFF][..], &[0xFF, 0xFE], &[0, 0, 0xFE, 0xFF]];
        if marked.iter().any(|mark| window.starts_with(mark)) {
            return Err(cannot_splice("a part in UTF-16 or UTF-32"));
        }
        let text = window.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(window);
        let is_blank = |byte: &u8| *byte == 0 || byte.is_ascii_whitespace();
        self.place = match text.iter().position(|byte| !is_blank(byte)) {
            Some(at) if text[at] == b'<' && text[..at].contains(&0) => {
                return Err(cannot_splice("a part in UTF-16 or UTF-32"));
            }
            Some(at) if text[at] == b'<' => Place::Prolog,
            // Markup may come after so much blank space.
            None if window.len() >= CHUNK_BYTES => {
                return Err(cannot_splice("a part that starts with only blank space"));
            }
            _ => Place::Rest,
        };
        Ok(())
    }

    fn plain_text(&mut self) -> io::Result<Run> {
        let window = self.scan.input.available(1)?;
        if window.is_empty() {
            return Ok(Run::ToTheEnd);
        }
        let found = window.iter().position(|b| *b == b'<');
        let count = found.unwrap_or(window.len());
        self.ready.extend_from_slice(&window[..count]);
        self.scan.input.consume(count);
        Ok(match found {
            Some(_) => Run::ToTheMarkup,
            None => Run::Unfinished,
        })
    }

    // The text of an element that holds a reference.
    fn reference(&mut self) -> io::Result<Run> {
        let mut raw = Vec::new();
        self.scan.text_into(&mut raw)?;
        let renamed = match (may_hold_reference(&raw), self.text) {
            (false, _) => None,
            (true, Text::PivotSource) => self.renames.in_pivot_source(&unescaped_text(&raw)?)?,
            (true, _) => self.renames.in_formula(&unescaped_text(&raw)?)?,
        };
        match renamed {
            Some(renamed) => {
                self.changed = true;
                self.ready.extend_from_slice(written(&renamed)?.as_bytes());
            }
            None => self.ready.append(&mut raw),
        }
        Ok(Run::ToTheMarkup)
    }

    fn unknown_text(&mut self) -> io::Result<Run> {
        let mut held = Vec::new();
        let run = loop {
            let window = self.scan.input.available(1)?;
            if window.is_empty() {
                break Run::ToTheEnd;
            }
            let found = window.iter().position(|b| *b == b'<');
            let count = found.unwrap_or(window.len());
            if !held.is_empty() && held.len() + count > MAX_FORMULA_BYTES {
                if may_hold_reference(&held) || held.ends_with(b"&") {
                    return Err(cannot_splice("a text too long to tell what it names"));
                }
                self.ready.append(&mut held);
                self.cut = true;
                return Ok(Run::Unfinished);
            }
            held.extend_from_slice(&window[..count]);
            self.scan.input.consume(count);
            if found.is_some() {
                break Run::ToTheMarkup;
            }
        };
        if std::mem::take(&mut self.cut) && may_hold_reference(&held) {
            return Err(cannot_splice("a text too long to tell what it names"));
        }
        if self.split && may_hold_reference(&held) {
            return Err(cannot_splice("a comment inside a reference"));
        }
        self.has_text |= held.iter().any(|byte| !byte.is_ascii_whitespace());
        self.check_unknown(&held)?;
        self.ready.append(&mut held);
        Ok(run)
    }

    fn check_unknown(&self, raw: &[u8]) -> io::Result<()> {
        if may_hold_reference(raw) && self.renames.in_formula(&unescaped(raw)?)?.is_some() {
            return Err(cannot_splice(
                "a renamed sheet is named where a save does not expect it",
            ));
        }
        Ok(())
    }

    fn markup(&mut self) -> io::Result<()> {
        let kind = self.scan.markup()?;
        if self.scan.tag.contains(&0) {
            return Err(cannot_splice("a tag that is not in UTF-8"));
        }
        if self.place == Place::Prolog {
            self.in_utf8 &= is_utf8_after(&self.scan.tag);
        }
        let name = local_name(tag_name(&self.scan.tag));
        if self.place == Place::Rows {
            if kind == Markup::End && name == b"sheetData" {
                self.place = Place::Content;
                self.text = Text::Unknown;
            }
            self.ready.extend_from_slice(&self.scan.tag);
            return Ok(());
        }
        let opens = matches!(kind, Markup::Start | Markup::Empty);
        if self.place == Place::Prolog && opens {
            self.place = match ROOTS_WITHOUT_REFERENCES.contains(&name) {
                true => Place::Rest,
                false => Place::Content,
            };
            self.root_prefix = prefix(tag_name(&self.scan.tag)).to_vec();
            if self.place == Place::Content && !self.in_utf8 {
                return Err(cannot_splice("a part in an encoding other than UTF-8"));
            }
            if self.place == Place::Rest {
                self.ready.extend_from_slice(&self.scan.tag);
                return Ok(());
            }
        }
        self.split = kind == Markup::Other && (self.split || self.has_text);
        self.has_text &= kind == Markup::Other;
        match kind {
            Markup::Other if matches!(self.text, Text::Formula | Text::PivotSource) => {
                return Err(cannot_splice("a comment inside a reference"));
            }
            Markup::Other => {}
            Markup::Empty => self.text = Text::Unknown,
            Markup::End => {
                self.text = Text::Unknown;
                self.in_pivot_source &= name != b"pivotSource";
                self.in_label_cells &= name != b"datalabelsRange";
            }
            Markup::Start => {
                self.in_pivot_source |= name == b"pivotSource";
                self.in_label_cells |= name == b"datalabelsRange";
                self.text = match name {
                    b"name" if self.in_pivot_source => Text::PivotSource,
                    _ if PROSE_ELEMENTS.contains(&name) => Text::Prose,
                    // A deleted sheet named there is an error, as in any place not expected.
                    _ if self.renames.named == Named::Lost
                        && name != b"sqref"
                        && !(name == b"f"
                            && (self.in_label_cells
                                || prefix(tag_name(&self.scan.tag)) == self.root_prefix)) =>
                    {
                        Text::Unknown
                    }
                    _ if FORMULA_ELEMENTS.contains(&name) || name.starts_with(b"Fmla") => {
                        Text::Formula
                    }
                    _ => Text::Unknown,
                };
                if name == b"sheetData" && self.rows == RowFormulas::OfTheModel {
                    self.place = Place::Rows;
                }
            }
        }
        if opens {
            self.tag()?;
        } else {
            self.ready.extend_from_slice(&self.scan.tag);
        }
        Ok(())
    }

    // Writes the start tag just read with the references its attributes hold.
    fn tag(&mut self) -> io::Result<()> {
        let tag = &self.scan.tag;
        let element = local_name(tag_name(tag));
        let holds_sheet_name = tag.windows(5).any(|bytes| bytes == b"sheet");
        if !may_hold_reference(tag) && !holds_sheet_name {
            self.ready.extend_from_slice(tag);
            return Ok(());
        }
        let attributes = attributes(tag)?;
        let linked = attributes
            .iter()
            .any(|held| local_name(&tag[held.name.clone()]) == b"id");
        let stays = linked || self.renames.links == Links::Stay;
        let mut copied = 0;
        for held in &attributes {
            let name = local_name(&tag[held.name.clone()]);
            let raw = &tag[held.value.clone()];
            let renamed = match name {
                b"sheet" if stays && SHEET_NAME_ELEMENTS.contains(&element) => None,
                b"sheet" => {
                    let new = self.renames.new_name(&unescaped(raw)?);
                    if new.is_some() && !SHEET_NAME_ELEMENTS.contains(&element) {
                        return Err(cannot_splice(
                            "a renamed sheet is named where a save does not expect it",
                        ));
                    }
                    new.map(str::to_string)
                }
                _ if !may_hold_reference(raw) => None,
                // With a relationship, it is a place in another file.
                b"location" if element == b"hyperlink" && stays => None,
                b"location" if element == b"hyperlink" => {
                    self.renames.in_formula(&unescaped(raw)?)?
                }
                b"Target" if element == b"Relationship" && stays => None,
                b"Target" if element == b"Relationship" => {
                    self.renames.in_target(&unescaped(raw)?)?
                }
                b"val" if element == b"cfvo" && self.renames.named == Named::NewName => {
                    self.renames.in_formula(&unescaped(raw)?)?
                }
                _ if FORMULA_ATTRIBUTES.contains(&name)
                    && (self.renames.named == Named::NewName || name == b"textlink") =>
                {
                    self.renames.in_formula(&unescaped(raw)?)?
                }
                _ if PROSE_ATTRIBUTES.contains(&name) => None,
                _ => {
                    self.check_unknown(raw)?;
                    None
                }
            };
            if let Some(renamed) = renamed {
                self.changed = true;
                self.ready.extend_from_slice(&tag[copied..held.value.start]);
                self.ready.extend_from_slice(written(&renamed)?.as_bytes());
                copied = held.value.end;
            }
        }
        self.ready.extend_from_slice(&tag[copied..]);
        Ok(())
    }
}

impl<R: Read> Read for Renamed<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.read == self.ready.len() {
            self.ready.clear();
            self.read = 0;
            while self.ready.len() < buf.len() && self.place != Place::End {
                self.step()?;
            }
        }
        let count = buf.len().min(self.ready.len() - self.read);
        buf[..count].copy_from_slice(&self.ready[self.read..self.read + count]);
        self.read += count;
        Ok(count)
    }
}

// Whether a worksheet, with its rows or without them, reads several sheets at once outside of
// them. One that cannot be read for sure counts: a save looks at it again.
pub fn reads_several_sheets(worksheet: &str) -> bool {
    if !may_hold_reference(worksheet.as_bytes()) {
        return false;
    }
    let any = SheetRenames {
        links: Links::Stay,
        over_several: OverSeveral::Any,
        ..SheetRenames::default()
    };
    names_renamed_sheet(worksheet.as_bytes(), &any, RowFormulas::OfTheModel).unwrap_or(true)
}

// Whether the part names a renamed sheet. True as soon as it is known, so what comes after the
// first name is only checked as it is copied.
pub(crate) fn names_renamed_sheet(
    part: impl Read,
    renames: &SheetRenames,
    rows: RowFormulas,
) -> io::Result<bool> {
    let mut renamed = Renamed::new(part, renames, rows);
    while !matches!(renamed.place, Place::Rest | Place::End) && !renamed.changed {
        renamed.ready.clear();
        renamed.step()?;
    }
    Ok(renamed.changed)
}

// `xml` with the sheets renamed, `None` when it names none of them.
pub fn with_sheets_renamed_in_xml(xml: &str, renames: &SheetRenames) -> io::Result<Option<String>> {
    let mut renamed = Renamed::new(xml.as_bytes(), renames, RowFormulas::OfThePart);
    let mut text = String::with_capacity(xml.len());
    renamed.read_to_string(&mut text)?;
    Ok(renamed.changed.then_some(text))
}

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::sync::Arc;

use ironcalc::base::expressions::utils::decode_formula_escapes;
use quick_xml::events::{BytesStart, Event};

use super::runs::RunsXml;
use super::{
    CHECKED_ELEMENTS, CellXml, FormulaXml, InlineText, Scanner, TextFonts, unreadable, unsupported,
};
use crate::ReadError;
use crate::limits;
use crate::text::{decode_xlsx_escapes, with_line_feeds};

impl<'a> Scanner<'a, '_> {
    pub(super) fn next(&mut self) -> Result<Event<'a>, ReadError> {
        self.reader.read_event().map_err(unreadable)
    }

    fn position(&self) -> Result<usize, ReadError> {
        usize::try_from(self.reader.buffer_position()).map_err(unreadable)
    }

    pub(super) fn check_name(&self, name: quick_xml::name::QName<'_>) -> Result<(), ReadError> {
        if !is_plain_name(name.local_name().as_ref()) {
            return Err(unsupported("an unusual XML name"));
        }
        match name.prefix() {
            None => Ok(()),
            Some(prefix) if prefix.as_ref() == b"xmlns" => {
                Err(unsupported("a namespace declared inside sheetData"))
            }
            Some(prefix) if prefix.as_ref() == b"xml" => Ok(()),
            Some(prefix) if self.prefixes.iter().any(|p| p == prefix.as_ref()) => Ok(()),
            Some(_) => Err(unreadable("an undeclared namespace prefix")),
        }
    }

    // Validates the element the way roxmltree would and returns the unprefixed attributes
    // asked for, which are the only ones IronCalc reads.
    pub(super) fn attributes<'e, const N: usize>(
        &self,
        start: &'e BytesStart<'_>,
        names: [&[u8]; N],
    ) -> Result<[Option<Cow<'e, str>>; N], ReadError> {
        self.check_name(start.name())?;
        if attributes_run_together(start.attributes_raw()) {
            return Err(unreadable("an attribute not preceded by white space"));
        }
        let mut found: [Option<Cow<'e, str>>; N] = std::array::from_fn(|_| None);
        for attribute in start.attributes().with_checks(true) {
            let attribute = attribute.map_err(unreadable)?;
            if attribute.key.as_ref() == b"xmlns" {
                return Err(unsupported("a namespace declared inside sheetData"));
            }
            self.check_name(attribute.key)?;
            let value = attribute.value.as_ref();
            if value
                .iter()
                .any(|b| matches!(b, b'&' | b'<' | b'\t' | b'\n'))
            {
                return Err(unsupported("an attribute value roxmltree would rewrite"));
            }
            if attribute.key.prefix().is_some() {
                continue;
            }
            if let Some(slot) = names.iter().position(|n| *n == attribute.key.as_ref()) {
                found[slot] = Some(match attribute.value {
                    Cow::Borrowed(bytes) => {
                        Cow::Borrowed(std::str::from_utf8(bytes).map_err(unreadable)?)
                    }
                    Cow::Owned(bytes) => Cow::Owned(String::from_utf8(bytes).map_err(unreadable)?),
                });
            }
        }
        Ok(found)
    }

    // For every element below a cell except its own <v>, <is> and <f>: a nested <f> would
    // escape the formula limits, since the preflight checks every <f> wherever it is.
    pub(super) fn check_element(&self, start: &BytesStart<'_>) -> Result<(), ReadError> {
        let checked = match start.local_name().as_ref() {
            b"v" | b"is" | b"t" => false,
            b"f" => true,
            name => CHECKED_ELEMENTS.contains(&name),
        };
        if checked {
            return Err(unsupported("a checked element inside sheetData"));
        }
        self.attributes(start, [])?;
        Ok(())
    }

    pub(super) fn check_text(text: &[u8]) -> Result<(), ReadError> {
        if text.windows(3).any(|w| w == b"]]>") {
            return Err(unreadable("']]>' in text"));
        }
        Ok(())
    }

    pub(super) fn is_blank(text: &[u8]) -> bool {
        text.iter()
            .all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
    }

    pub(super) fn cell_content(&mut self) -> Result<CellXml<'a>, ReadError> {
        let mut content = CellXml {
            values: 0,
            value: None,
            inline: None,
            formulas: 0,
            formula: None,
            has_data_table: false,
        };
        loop {
            match self.next()? {
                Event::Start(start) => match start.local_name().as_ref() {
                    b"v" => {
                        self.check_element(&start)?;
                        content.values += 1;
                        let text = self.text()?;
                        if content.values == 1 {
                            content.value = text;
                        }
                    }
                    b"f" => {
                        let formula = self.formula(&start, false)?;
                        content.formulas += 1;
                        content.has_data_table |= !formula.all_attributes.is_empty();
                        if content.formulas == 1 {
                            content.formula = Some(formula);
                        }
                    }
                    b"is" => {
                        self.check_element(&start)?;
                        let text = self.inline_string(&start)?;
                        if content.inline.is_none() {
                            content.inline = Some(text);
                        }
                    }
                    _ => {
                        self.check_element(&start)?;
                        self.skip()?;
                    }
                },
                Event::Empty(start) => match start.local_name().as_ref() {
                    b"v" => {
                        self.check_element(&start)?;
                        content.values += 1;
                    }
                    b"f" => {
                        let formula = self.formula(&start, true)?;
                        content.formulas += 1;
                        content.has_data_table |= !formula.all_attributes.is_empty();
                        if content.formulas == 1 {
                            content.formula = Some(formula);
                        }
                    }
                    b"is" => {
                        self.check_element(&start)?;
                        if content.inline.is_none() {
                            content.inline = Some(InlineText {
                                text: String::new(),
                                fonts: None,
                            });
                        }
                    }
                    _ => self.check_element(&start)?,
                },
                Event::Text(text) => Self::check_text(&text)?,
                Event::GeneralRef(reference) => {
                    resolve_reference(&reference)?;
                }
                Event::End(_) => return Ok(content),
                _ => return Err(unsupported("unusual content in a cell")),
            }
        }
    }

    pub(super) fn formula(
        &mut self,
        start: &BytesStart<'_>,
        empty: bool,
    ) -> Result<FormulaXml<'a>, ReadError> {
        let [t, reference, si, ca] = self.attributes(start, [b"t", b"ref", b"si", b"ca"])?;
        let text = if empty { None } else { self.text()? };
        limits::check_formula(
            text.as_deref().unwrap_or(""),
            reference.as_deref(),
            t.as_deref() == Some("shared"),
        )
        .map_err(ReadError::Unsafe)?;
        let all_attributes = if t.as_deref() == Some("dataTable") {
            names_and_values(start)?
        } else {
            Vec::new()
        };
        Ok(FormulaXml {
            kind: t.map(Cow::into_owned),
            reference: reference.map(Cow::into_owned),
            si: si.map(Cow::into_owned),
            calculate_always: ca.as_deref() == Some("1"),
            text: text.map(without_escapes),
            all_attributes,
        })
    }

    // The text of an element with no child elements, as roxmltree's `Node::text` returns it.
    pub(super) fn text(&mut self) -> Result<Option<Cow<'a, str>>, ReadError> {
        let mut text: Option<Cow<'a, str>> = None;
        loop {
            match self.next()? {
                Event::Text(piece) => {
                    Self::check_text(&piece)?;
                    let piece = match piece.into_inner() {
                        Cow::Borrowed(bytes) => {
                            Cow::Borrowed(std::str::from_utf8(bytes).map_err(unreadable)?)
                        }
                        Cow::Owned(bytes) => {
                            Cow::Owned(String::from_utf8(bytes).map_err(unreadable)?)
                        }
                    };
                    if piece.is_empty() {
                        continue;
                    }
                    let piece = with_line_feeds(piece);
                    text = Some(match text {
                        None => piece,
                        Some(before) => Cow::Owned(before.into_owned() + &piece),
                    });
                }
                Event::GeneralRef(reference) => {
                    let resolved = resolve_reference(&reference)?;
                    let mut joined = text.map(Cow::into_owned).unwrap_or_default();
                    joined.push(resolved);
                    text = Some(Cow::Owned(joined));
                }
                Event::End(_) => return Ok(text),
                _ => return Err(unsupported("markup inside a text element")),
            }
        }
    }

    // All <t> texts under <is>, joined as IronCalc joins them. A phonetic run, whose text
    // IronCalc leaves out, is a checked element and leaves the file to IronCalc first.
    pub(super) fn inline_string(&mut self, item: &BytesStart<'_>) -> Result<InlineText, ReadError> {
        let mut joined = String::new();
        let mut depth = 0usize;
        let mut has_fonts = false;
        let mut runs = Some(RunsXml::of(item));
        let content = self.position()?;
        loop {
            let read = self.position()?;
            match self.next()? {
                Event::Start(start) => {
                    self.check_element(&start)?;
                    if start.local_name().as_ref() == b"t" {
                        let text = self.text()?.unwrap_or_default();
                        let text = decode_xlsx_escapes(&text);
                        joined.push_str(&text);
                        runs = runs.and_then(|runs| runs.text(&text));
                    } else {
                        has_fonts |= start.local_name().as_ref() == b"rPr";
                        runs = runs.and_then(|runs| runs.start(&start));
                        depth += 1;
                    }
                }
                Event::Empty(start) => {
                    self.check_element(&start)?;
                    has_fonts |= start.local_name().as_ref() == b"rPr";
                    runs = runs.and_then(|runs| match start.local_name().as_ref() {
                        b"t" => runs.text(""),
                        _ => runs.empty(&start),
                    });
                }
                Event::Text(text) => Self::check_text(&text)?,
                Event::GeneralRef(reference) => {
                    resolve_reference(&reference)?;
                }
                Event::End(end) => {
                    if depth == 0 {
                        let source = self.rows.get(content..read).filter(|_| has_fonts);
                        let fonts = source.map(|source| TextFonts {
                            source: Arc::from(source),
                            runs: runs.and_then(RunsXml::finish).map(Arc::from),
                        });
                        return Ok(InlineText {
                            text: joined,
                            fonts,
                        });
                    }
                    runs = runs.and_then(|runs| runs.end(&end));
                    depth -= 1;
                }
                _ => return Err(unsupported("unusual content in an inline string")),
            }
        }
    }

    pub(super) fn skip(&mut self) -> Result<(), ReadError> {
        let mut depth = 0usize;
        loop {
            match self.next()? {
                Event::Start(start) => {
                    self.check_element(&start)?;
                    depth += 1;
                }
                Event::Empty(start) => self.check_element(&start)?,
                Event::Text(text) => Self::check_text(&text)?,
                Event::GeneralRef(reference) => {
                    resolve_reference(&reference)?;
                }
                Event::End(_) => {
                    if depth == 0 {
                        return Ok(());
                    }
                    depth -= 1;
                }
                _ => return Err(unsupported("unusual content in a cell")),
            }
        }
    }
}

// Every attribute in the order of the file, after `attributes` found them all valid.
fn names_and_values(start: &BytesStart<'_>) -> Result<Vec<(String, String)>, ReadError> {
    let text = |bytes: &[u8]| {
        std::str::from_utf8(bytes)
            .map(str::to_string)
            .map_err(unreadable)
    };
    start
        .attributes()
        .map(|attribute| {
            let attribute = attribute.map_err(unreadable)?;
            Ok((text(attribute.key.as_ref())?, text(&attribute.value)?))
        })
        .collect()
}

// quick-xml reads `r="1"s="2"` as two attributes; roxmltree, as XML requires, refuses an
// attribute that does not follow white space, so IronCalc refuses the whole file.
fn attributes_run_together(raw: &[u8]) -> bool {
    let mut quote = None;
    let mut value_ended = false;
    for &byte in raw {
        match quote {
            Some(open) if byte == open => {
                quote = None;
                value_ended = true;
            }
            Some(_) => {}
            None if value_ended && !matches!(byte, b' ' | b'\t' | b'\n' | b'\r') => return true,
            None => {
                value_ended = false;
                if matches!(byte, b'"' | b'\'') {
                    quote = Some(byte);
                }
            }
        }
    }
    false
}

pub(super) fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

fn without_escapes(formula: Cow<'_, str>) -> Cow<'_, str> {
    if !formula.contains("_x") {
        return formula;
    }
    Cow::Owned(decode_formula_escapes(&formula))
}

fn is_plain_name(name: &[u8]) -> bool {
    match name.split_first() {
        Some((first, rest)) => {
            (first.is_ascii_alphabetic() || *first == b'_')
                && rest
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        }
        None => false,
    }
}

pub(super) fn resolve_reference(
    reference: &quick_xml::events::BytesRef<'_>,
) -> Result<char, ReadError> {
    if reference.is_char_ref() {
        return match reference.resolve_char_ref() {
            Ok(Some(c)) if is_xml_char(c) => Ok(c),
            _ => Err(unreadable("an invalid character reference")),
        };
    }
    match reference.as_ref() {
        b"lt" => Ok('<'),
        b"gt" => Ok('>'),
        b"amp" => Ok('&'),
        b"apos" => Ok('\''),
        b"quot" => Ok('"'),
        _ => Err(unreadable("an unknown entity")),
    }
}

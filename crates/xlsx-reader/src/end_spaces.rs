// Excel trims the text of a <t> with white space at an end unless it says
// xml:space="preserve", which Zenkai 0.1.4 and other writers left out of shared strings.

use std::io::{self, Write};

const PRESERVE: &[u8] = b" xml:space=\"preserve\"";
const SPACE_ATTRIBUTE: &[u8] = b"xml:space";
const COMMENT: &[u8] = b"<!--";
const CHARACTER_DATA: &[u8] = b"<![CDATA[";

// Whether every <t> of a shared strings part with white space at an end says to keep it,
// and how many do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndSpaces {
    Marked,
    Unmarked(u64),
}

impl EndSpaces {
    // What marking the texts adds to the part.
    pub fn marking_bytes(self) -> u64 {
        match self {
            EndSpaces::Marked => 0,
            EndSpaces::Unmarked(texts) => texts * PRESERVE.len() as u64,
        }
    }
}

// Copies a shared strings part, chunk by chunk, adding the attribute to each <t> of an
// item that needs it and leaving every other byte as it was. Phonetic runs are left alone.
#[derive(Default)]
pub(crate) struct SpaceMarker {
    // Markup not yet closed, from its '<'.
    markup: Vec<u8>,
    quote: Option<u8>,
    // The start tag of a <t> still open, and what follows it up to its end tag. The three
    // buffers are reused from tag to tag: a part holds millions.
    open_tag: Vec<u8>,
    open_content: Vec<u8>,
    text_open: bool,
    in_item: bool,
    in_phonetic: bool,
    added: u64,
}

impl SpaceMarker {
    pub(crate) fn push(&mut self, chunk: &[u8], out: &mut impl Write) -> io::Result<()> {
        let mut rest = chunk;
        while !rest.is_empty() {
            if self.markup.is_empty() {
                let at = rest.iter().position(|&b| b == b'<').unwrap_or(rest.len());
                let (text, after) = rest.split_at(at);
                self.text(text, out)?;
                rest = after;
                if let Some(tag) = plain_tag(rest) {
                    self.markup.extend_from_slice(tag);
                    self.end_markup(out)?;
                    rest = &rest[tag.len()..];
                    continue;
                }
            }
            if let Some((&byte, after)) = rest.split_first() {
                self.markup.push(byte);
                rest = after;
                if self.closes(byte) {
                    self.end_markup(out)?;
                }
            }
        }
        Ok(())
    }

    // Writes what is still held and says whether any <t> took the attribute.
    pub(crate) fn finish(mut self, out: &mut impl Write) -> io::Result<EndSpaces> {
        self.give_up_open(out)?;
        out.write_all(&self.markup)?;
        Ok(match self.added {
            0 => EndSpaces::Marked,
            texts => EndSpaces::Unmarked(texts),
        })
    }

    fn closes(&mut self, byte: u8) -> bool {
        if self.markup.starts_with(COMMENT) {
            return self.markup.len() >= 7 && self.markup.ends_with(b"-->");
        }
        if self.markup.starts_with(CHARACTER_DATA) {
            return self.markup.ends_with(b"]]>");
        }
        if self.markup.starts_with(b"<?") {
            return self.markup.len() >= 4 && self.markup.ends_with(b"?>");
        }
        match (self.quote, byte) {
            (None, b'"' | b'\'') => self.quote = Some(byte),
            (Some(open), _) if open == byte => self.quote = None,
            (None, b'>') => return true,
            _ => {}
        }
        false
    }

    fn text(&mut self, bytes: &[u8], out: &mut impl Write) -> io::Result<()> {
        if self.text_open {
            self.open_content.extend_from_slice(bytes);
            return Ok(());
        }
        out.write_all(bytes)
    }

    fn give_up_open(&mut self, out: &mut impl Write) -> io::Result<()> {
        if std::mem::take(&mut self.text_open) {
            out.write_all(&self.open_tag)?;
            out.write_all(&self.open_content)?;
        }
        Ok(())
    }

    fn end_markup(&mut self, out: &mut impl Write) -> io::Result<()> {
        let mut markup = std::mem::take(&mut self.markup);
        self.markup_closed(&mut markup, out)?;
        markup.clear();
        self.markup = markup;
        Ok(())
    }

    // May keep `markup` as the open tag, leaving another buffer in its place.
    fn markup_closed(&mut self, markup: &mut Vec<u8>, out: &mut impl Write) -> io::Result<()> {
        if markup.starts_with(b"<!") || markup.starts_with(b"<?") {
            return self.text(markup, out);
        }
        if let Some(end_tag) = markup.strip_prefix(b"</") {
            match tag_name(end_tag) {
                b"t" if self.text_open => self.write_text_element(out)?,
                b"si" => self.in_item = false,
                b"rPh" => self.in_phonetic = false,
                _ => {}
            }
            return self.text(markup, out);
        }
        // A <t> holds no element; one that does is written as it is.
        self.give_up_open(out)?;
        let empty = markup.ends_with(b"/>");
        match tag_name(&markup[1..]) {
            b"si" => self.in_item = !empty,
            b"rPh" => self.in_phonetic = !empty,
            b"t" if self.in_item && !self.in_phonetic && !empty && !has_space(markup) => {
                std::mem::swap(&mut self.open_tag, markup);
                self.open_content.clear();
                self.text_open = true;
                return Ok(());
            }
            _ => {}
        }
        out.write_all(markup)
    }

    fn write_text_element(&mut self, out: &mut impl Write) -> io::Result<()> {
        self.text_open = false;
        if is_padded(&self.open_content) {
            self.added += 1;
            let (name, rest) = self.open_tag.split_at(2);
            out.write_all(name)?;
            out.write_all(PRESERVE)?;
            out.write_all(rest)?;
        } else {
            out.write_all(&self.open_tag)?;
        }
        out.write_all(&self.open_content)
    }
}

// The tag `rest` starts with, when it is whole and has no quote: nearly all of a part.
fn plain_tag(rest: &[u8]) -> Option<&[u8]> {
    if matches!(rest.get(1)?, b'!' | b'?') {
        return None;
    }
    let end = rest
        .iter()
        .position(|byte| matches!(byte, b'>' | b'"' | b'\''))?;
    (rest[end] == b'>').then(|| &rest[..=end])
}

fn tag_name(rest: &[u8]) -> &[u8] {
    let end = rest
        .iter()
        .position(|b| b.is_ascii_whitespace() || matches!(b, b'/' | b'>'))
        .unwrap_or(rest.len());
    &rest[..end]
}

fn has_space(tag: &[u8]) -> bool {
    tag.windows(SPACE_ATTRIBUTE.len())
        .any(|window| window == SPACE_ATTRIBUTE)
}

// Whether the text, as written, starts or ends with XML white space.
fn is_padded(content: &[u8]) -> bool {
    let is_space = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\n' | b'\r');
    let starts = content.first().is_some_and(is_space)
        || content.strip_prefix(b"&#").is_some_and(|reference| {
            let end = reference.iter().position(|&b| b == b';');
            end.is_some_and(|end| is_space_number(&reference[..end]))
        });
    let ends = content.last().is_some_and(is_space)
        || content.strip_suffix(b";").is_some_and(|content| {
            let start = content.windows(2).rposition(|w| w == b"&#");
            start.is_some_and(|start| is_space_number(&content[start + 2..]))
        });
    starts || ends
}

// The number of a character reference, decimal or after an 'x' hexadecimal.
fn is_space_number(number: &[u8]) -> bool {
    let (digits, radix) = match number.strip_prefix(b"x") {
        Some(hex) => (hex, 16),
        None => (number, 10),
    };
    std::str::from_utf8(digits)
        .ok()
        .and_then(|digits| u32::from_str_radix(digits, radix).ok())
        .is_some_and(|code| matches!(code, 0x9 | 0xA | 0xD | 0x20))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked(part: &str, chunk: usize) -> (String, EndSpaces) {
        let mut marker = SpaceMarker::default();
        let mut out = Vec::new();
        for piece in part.as_bytes().chunks(chunk) {
            marker.push(piece, &mut out).unwrap();
        }
        let found = marker.finish(&mut out).unwrap();
        (String::from_utf8(out).unwrap(), found)
    }

    #[test]
    fn only_the_padded_texts_of_items_take_the_attribute_whatever_the_chunks() {
        let part = concat!(
            r#"<?xml version="1.0"?><sst a="x>y"><!-- <si><t> a</t></si> -->"#,
            r#"<si><t> a</t></si><si><t>b </t></si><si><t>&#x9;c</t></si><si><t>d&#13;</t></si>"#,
            "<si><r><t>e </t></r><r><rPr><b/></rPr><t\n>\nf</t></r><rPh sb=\"0\" eb=\"1\"><t> g </t></rPh></si>",
            r#"<si><t xml:space="preserve"> h </t></si><si><t>i j</t></si><si><t/></si><t> k </t>"#,
            r#"<si><t>&amp;#32;</t></si><si><t>&#65;</t></si><si><t>  </t></si></sst>"#,
        );
        let expected = part
            .replace(
                "<si><t> a</t></si><si><t>b ",
                "<si><t xml:space=\"preserve\"> a</t></si><si><t xml:space=\"preserve\">b ",
            )
            .replace("<t>&#x9;c", "<t xml:space=\"preserve\">&#x9;c")
            .replace("<t>d&#13;", "<t xml:space=\"preserve\">d&#13;")
            .replace("<t>e ", "<t xml:space=\"preserve\">e ")
            .replace("<t\n>", "<t xml:space=\"preserve\"\n>")
            .replace("<si><t>  </t>", "<si><t xml:space=\"preserve\">  </t>");
        for chunk in 1..part.len() {
            let (out, found) = marked(part, chunk);
            assert_eq!(out, expected, "chunk {chunk}");
            // The seven texts that took it; the one in the comment is no element.
            assert_eq!(found, EndSpaces::Unmarked(7));
        }
    }

    #[test]
    fn a_part_with_nothing_to_mark_is_copied_as_it_is() {
        let part = r#"<sst><si><t>a b</t></si><si><t xml:space="preserve"> c</t></si></sst>"#;
        for chunk in 1..part.len() {
            assert_eq!(marked(part, chunk), (part.to_string(), EndSpaces::Marked));
        }
    }

    #[test]
    fn a_part_cut_short_keeps_every_byte() {
        let part = "<sst><si><t> a</t></si><si><t> b";
        for end in 0..part.len() {
            let (out, _) = marked(&part[..end], 3);
            assert_eq!(out.replace(" xml:space=\"preserve\"", ""), part[..end]);
        }
    }
}

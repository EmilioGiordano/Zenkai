use std::borrow::Cow;
use std::io::{self, Read, Write};

use crate::end_spaces::{EndSpaces, SpaceMarker};
use crate::layout::{ItemMark, StringScan, skipped_markup};
use crate::splice::{attribute_span, tag_name};
use crate::stream::{CHUNK_BYTES, Guard};

// IronCalc's importer reads the shared strings from this path whatever the
// relationships say.
pub const SHARED_STRINGS_PART: &str = "xl/sharedStrings.xml";

// The <sst> start tag must lie within this many bytes of the part's start, both when
// the part is checked on open and when a save rewrites it.
pub(crate) const SST_HEAD_BYTES: usize = 4096;

const ITEM_END: &str = "</si>";
// Those of `<si><t>text</t>`.
const PLAIN_ITEM_TAGS: usize = 3;

// Where the <sst ...> start tag of an open root lies, quotes honored.
pub(crate) fn sst_root(head: &[u8]) -> Option<(usize, usize)> {
    let mut at = 0;
    let start = loop {
        let rest = head.get(at..).filter(|rest| !rest.is_empty())?;
        if let Some((opening, end)) = skipped_markup(rest) {
            let inside = rest[opening..].windows(end.len()).position(|w| w == end)?;
            at += opening + inside + end.len();
        } else if rest.starts_with(b"<sst")
            && matches!(rest.get(4), Some(b'>' | b' ' | b'\t' | b'\n' | b'\r'))
        {
            break at;
        } else {
            at += 1;
        }
    };
    let mut quote = None;
    for (offset, &byte) in head[start..].iter().enumerate() {
        match (quote, byte) {
            (None, b'"' | b'\'') => quote = Some(byte),
            (Some(open), _) if open == byte => quote = None,
            (None, b'>') if head[start + offset - 1] == b'/' => return None,
            (None, b'>') => return Some((start, start + offset + 1)),
            _ => {}
        }
    }
    None
}

fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

// `tag` without attribute `name` and the space before it, its other bytes as they are.
fn without_attribute(tag: &[u8], name: &[u8]) -> Option<Vec<u8>> {
    let (value_start, value_end) = attribute_span(tag, name)?;
    let before = tag[..value_start - 1]
        .trim_ascii_end()
        .strip_suffix(b"=")?
        .trim_ascii_end()
        .strip_suffix(name)?
        .trim_ascii_end();
    Some([before, &tag[value_end + 1..]].concat())
}

// count and uniqueCount are optional and would be wrong once strings are appended.
fn without_counts(tag: &[u8]) -> Vec<u8> {
    [&b"count"[..], b"uniqueCount"]
        .into_iter()
        .fold(tag.to_vec(), |tag, name| {
            without_attribute(&tag, name).unwrap_or(tag)
        })
}

// What comes before the root, declared as UTF-8. The part is read as UTF-8 whatever it
// declares and the new texts are written in it, so another program must read it so too.
fn declared_as_utf8(prolog: &[u8]) -> Cow<'_, [u8]> {
    let mark = if prolog.starts_with(b"\xEF\xBB\xBF") {
        3
    } else {
        0
    };
    let declaration = &prolog[mark..];
    if tag_name(declaration) != b"?xml" {
        return Cow::Borrowed(prolog);
    }
    match attribute_span(declaration, b"encoding") {
        Some((start, end)) if !declaration[start..end].eq_ignore_ascii_case(b"UTF-8") => {
            Cow::Owned([&prolog[..mark + start], b"UTF-8", &declaration[end..]].concat())
        }
        _ => Cow::Borrowed(prolog),
    }
}

// What a copy of the part changes. Both hold whole <si> elements.
#[derive(Clone, Copy, Default)]
pub struct StringChanges<'a> {
    // By number, in order: what goes in the place of an item. One written as <si/> takes none.
    pub replaced: &'a [(usize, Cow<'static, str>)],
    pub appended: &'a [u8],
}

// The items a copy of the part replaced that held more than their letters, whole, by number.
pub type TakenItems = Vec<(usize, String)>;

// Writes the part on with its `changes`, `appended` after its last item, holding only what
// `scan` has not looked at yet.
struct Closing<'a> {
    scan: StringScan,
    held: Vec<u8>,
    // Where `held` starts in the part, and up to where the part is written or left out.
    held_from: u64,
    written: u64,
    changes: StringChanges<'a>,
    // How many items have started, and whether the last one is left out.
    items: usize,
    leaving_out: bool,
    left_out: Vec<u8>,
    taken: TakenItems,
    inserted: bool,
}

impl<'a> Closing<'a> {
    // `root` is the part up to the end of its root tag, which the caller writes itself.
    fn new(root: &[u8], changes: StringChanges<'a>) -> Self {
        let mut scan = StringScan::default();
        if !changes.replaced.is_empty() {
            scan.keep_item_marks();
        }
        scan.push(root);
        Closing {
            held_from: root.len() as u64,
            written: root.len() as u64,
            held: Vec::new(),
            scan,
            changes,
            items: 0,
            leaving_out: false,
            left_out: Vec::new(),
            taken: Vec::new(),
            inserted: false,
        }
    }

    fn push(&mut self, bytes: &[u8], out: &mut impl Write) -> io::Result<()> {
        self.scan.push(bytes);
        self.held.extend_from_slice(bytes);
        self.release(out)
    }

    fn release(&mut self, out: &mut impl Write) -> io::Result<()> {
        for mark in self.scan.take_item_marks() {
            let start = match mark {
                ItemMark::Start(at) => at,
                ItemMark::End(at) => {
                    if self.leaving_out {
                        self.write_until(at, out)?;
                        self.keep_left_out()?;
                        self.leaving_out = false;
                    }
                    continue;
                }
            };
            self.check_none_left_out()?;
            if let Some(((number, item), rest)) = self.changes.replaced.split_first()
                && *number == self.items
            {
                let content = item
                    .strip_suffix(ITEM_END)
                    .ok_or_else(|| invalid("no item"))?;
                self.write_until(start, out)?;
                out.write_all(content.as_bytes())?;
                self.changes.replaced = rest;
                self.leaving_out = true;
            }
            self.items += 1;
        }
        if !self.inserted
            && let Some(at) = self.scan.items_end_at()
        {
            self.check_none_left_out()?;
            self.write_until(at, out)?;
            out.write_all(self.changes.appended)?;
            self.inserted = true;
        }
        self.write_until(self.scan.scanned_bytes(), out)?;
        self.held
            .drain(..self.written.saturating_sub(self.held_from) as usize);
        self.held_from = self.written;
        Ok(())
    }

    fn keep_left_out(&mut self) -> io::Result<()> {
        let mut item = std::mem::take(&mut self.left_out);
        if item.iter().filter(|&&byte| byte == b'<').count() > PLAIN_ITEM_TAGS {
            item.extend_from_slice(ITEM_END.as_bytes());
            let number = self.items.saturating_sub(1);
            self.taken
                .push((number, String::from_utf8(item).map_err(invalid)?));
        }
        Ok(())
    }

    fn check_none_left_out(&self) -> io::Result<()> {
        match self.leaving_out {
            true => Err(invalid("a shared string to replace has no end tag")),
            false => Ok(()),
        }
    }

    fn write_until(&mut self, position: u64, out: &mut impl Write) -> io::Result<()> {
        let until = position.max(self.written);
        let place = |at: u64| at.saturating_sub(self.held_from) as usize;
        let bytes = &self.held[place(self.written)..place(until)];
        match self.leaving_out {
            true => self.left_out.extend_from_slice(bytes),
            false => out.write_all(bytes)?,
        }
        self.written = until;
        Ok(())
    }

    fn finish(mut self, expected: usize, out: &mut impl Write) -> io::Result<TakenItems> {
        self.scan.finish();
        self.release(out)?;
        if self.scan.appendable_items() != Some(expected) || !self.changes.replaced.is_empty() {
            return Err(invalid(
                "the shared strings part is not the one the file was read with",
            ));
        }
        Ok(self.taken)
    }
}

// What follows the root tag on its way out, marked first when the part needs it.
struct Items<'a> {
    marker: Option<SpaceMarker>,
    marked: Vec<u8>,
    closing: Closing<'a>,
}

impl Items<'_> {
    fn push(&mut self, bytes: &[u8], out: &mut impl Write) -> io::Result<()> {
        match &mut self.marker {
            Some(marker) => {
                self.marked.clear();
                marker.push(bytes, &mut self.marked)?;
                self.closing.push(&self.marked, out)
            }
            None => self.closing.push(bytes, out),
        }
    }

    fn finish(mut self, expected: usize, out: &mut impl Write) -> io::Result<TakenItems> {
        if let Some(marker) = self.marker.take() {
            self.marked.clear();
            marker.finish(&mut self.marked)?;
            self.closing.push(&self.marked, out)?;
        }
        self.closing.finish(expected, out)
    }
}

pub(crate) struct GuardRead<'g, 'b, R>(pub(crate) &'g mut Guard<'b, R>);

impl<R: Read> Read for GuardRead<'_, '_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read_chunk(buf).map_err(io::Error::other)
    }
}

// Copies the part with its `changes` when it still holds exactly `expected` items, the count the
// open checked. An unmarked part also has the attribute added to its texts that need it.
pub(crate) fn copy_changed<R: Read>(
    guard: &mut Guard<'_, R>,
    expected: usize,
    changes: StringChanges<'_>,
    spaces: EndSpaces,
    out: &mut impl Write,
) -> io::Result<TakenItems> {
    let mut reader = GuardRead(guard);
    let mut head = Vec::with_capacity(SST_HEAD_BYTES);
    (&mut reader)
        .take(SST_HEAD_BYTES as u64)
        .read_to_end(&mut head)?;
    let (start, end) =
        sst_root(&head).ok_or_else(|| invalid("the shared strings part has no <sst> root"))?;
    match changes.appended.is_empty() && changes.replaced.is_empty() {
        true => out.write_all(&head[..start])?,
        false => out.write_all(&declared_as_utf8(&head[..start]))?,
    }
    match changes.appended.is_empty() {
        true => out.write_all(&head[start..end])?,
        false => out.write_all(&without_counts(&head[start..end]))?,
    }
    let mut items = Items {
        marker: match spaces {
            EndSpaces::Unmarked(_) => Some(SpaceMarker::default()),
            EndSpaces::Marked => None,
        },
        marked: Vec::new(),
        closing: Closing::new(&head[..end], changes),
    };
    items.push(&head[end..], out)?;
    let mut chunk = vec![0u8; CHUNK_BYTES];
    loop {
        match reader.read(&mut chunk)? {
            0 => break,
            read => items.push(&chunk[..read], out)?,
        }
    }
    items.finish(expected, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_root_is_found_outside_quotes_and_comments() {
        let head = br#"<?xml version="1.0"?><sst xmlns="m" a="x>y" count="2"><si>"#;
        let (start, end) = sst_root(head).unwrap();
        assert_eq!(&head[start..end], br#"<sst xmlns="m" a="x>y" count="2">"#);
        let commented = br#"<?x <sst> ?><!-- <sst count="2"> --><sst a="1"><si>"#;
        let (start, end) = sst_root(commented).unwrap();
        assert_eq!(&commented[start..end], br#"<sst a="1">"#);
        assert_eq!(sst_root(b"<sst xmlns=\"m\"/>"), None);
        assert_eq!(sst_root(b"<sstx>"), None);
        assert_eq!(sst_root(b"<sst xmlns=\"m"), None);
    }

    #[test]
    fn the_counts_are_dropped_and_the_rest_kept() {
        let tag = br#"<sst xmlns="m" count="5" uniqueCount="2" xml:space='a'>"#;
        assert_eq!(without_counts(tag), br#"<sst xmlns="m" xml:space='a'>"#);
        let quoted = br#"<sst a='x"y' count = '5' xmlns="m">"#;
        assert_eq!(without_counts(quoted), br#"<sst a='x"y' xmlns="m">"#);
        assert_eq!(without_counts(b"<sst>"), b"<sst>");
    }

    #[test]
    fn a_part_that_takes_texts_is_declared_as_utf8() {
        let declared = |prolog: &str| {
            String::from_utf8(declared_as_utf8(prolog.as_bytes()).into_owned()).unwrap()
        };
        assert_eq!(
            declared("\u{feff}<?xml version='1.0' encoding='ISO-8859-1'?><!-- a -->"),
            "\u{feff}<?xml version='1.0' encoding='UTF-8'?><!-- a -->"
        );
        for kept in [
            "",
            "<!-- encoding='x' -->",
            "<?xml-stylesheet encoding='x'?>",
            "<?xml version='1.0'?>",
            "<?xml version='1.0' encoding='utf-8'?>",
        ] {
            assert_eq!(declared(kept), kept);
        }
    }

    const APPENDED: &str = "<si><t>new</t></si>";

    fn appended_to(part: &str, expected: usize, chunk: usize) -> io::Result<String> {
        let changes = StringChanges {
            replaced: &[],
            appended: APPENDED.as_bytes(),
        };
        changed(part, changes, expected, chunk).map(|(written, _)| written)
    }

    fn changed(
        part: &str,
        changes: StringChanges<'_>,
        expected: usize,
        chunk: usize,
    ) -> io::Result<(String, TakenItems)> {
        let part = part.as_bytes();
        let (_, end) = sst_root(part).ok_or_else(|| invalid("no root"))?;
        let mut out = part[..end].to_vec();
        let mut closing = Closing::new(&part[..end], changes);
        for piece in part[end..].chunks(chunk) {
            closing.push(piece, &mut out)?;
        }
        let taken = closing.finish(expected, &mut out)?;
        Ok((String::from_utf8(out).map_err(invalid)?, taken))
    }

    // Each part is split where the appended items belong.
    #[test]
    fn items_go_before_the_closing_tag_whatever_the_chunks() {
        let long = format!("</sst><!--{}-->", " ".repeat(100_000));
        let parts = [
            ("<sst><si><t>a b</t></si>", "</sst>"),
            ("<sst><si><t>a b</t></si>", "</sst  >\r\n"),
            ("<sst><!-- </sst --><si><t>a b</t></si>", "</sst>"),
            ("<sst><!-- </sst> --><si><t>a b</t></si>", "</sst>"),
            ("<sst><?x </sst ?><si><t>a b</t></si>", "</sst>"),
            ("<sst><!-- <si> --><si><t>a b</t></si>", "</sst>"),
            (
                "<sst><si><t>a b</t></si>",
                "</sst><!-- </sst> <si> --> <?x </sst> ?>\n",
            ),
            ("<!-- <sst> --><sst><si><t>a b</t></si>", "</sst>"),
            (
                "<sst><si><t>a b</t></si>",
                "<extLst><ext><n:a/></ext></extLst></sst>",
            ),
        ];
        for (before, after) in parts {
            let part = format!("{before}{after}");
            for chunk in 1..=part.len() {
                assert_eq!(
                    appended_to(&part, 1, chunk).unwrap(),
                    format!("{before}{APPENDED}{after}"),
                    "{part} by {chunk}"
                );
            }
        }
        let out = appended_to(&format!("<sst><si/>{long}"), 1, 4096).unwrap();
        assert_eq!(out, format!("<sst><si/>{APPENDED}{long}"));
    }

    #[test]
    fn items_are_replaced_by_number_whatever_the_chunks() {
        fn changes<'a>(replaced: &'a [(usize, Cow<'static, str>)]) -> StringChanges<'a> {
            StringChanges {
                replaced,
                appended: APPENDED.as_bytes(),
            }
        }
        let part = "<sst>\n<si><t>a</t></si>\n<si><r><t>b</t></r></si><!-- <si> --><si/><si a=\"x\"><t>d</t></si>\n<x/></sst>\n";
        let empty = |number: usize| (number, Cow::from("<si><t/></si>"));
        let cases = [
            (
                vec![empty(0), (3, Cow::from("<si><t>c</t></si>"))],
                "<sst>\n<si><t/></si>\n<si><r><t>b</t></r></si><!-- <si> --><si/><si><t>c</t></si>\n<x/><si><t>new</t></si></sst>\n",
                vec![],
            ),
            (
                vec![empty(1)],
                "<sst>\n<si><t>a</t></si>\n<si><t/></si><!-- <si> --><si/><si a=\"x\"><t>d</t></si>\n<x/><si><t>new</t></si></sst>\n",
                vec![(1, "<si><r><t>b</t></r></si>".to_string())],
            ),
        ];
        for chunk in 1..=part.len() {
            for (replaced, expected, expected_taken) in &cases {
                let (written, taken) = changed(part, changes(replaced), 4, chunk).unwrap();
                assert_eq!(written, *expected, "by {chunk}");
                assert_eq!(taken, *expected_taken, "by {chunk}");
            }
            // One that has no end tag, and one past the last.
            for refused in [empty(2), empty(4)] {
                assert!(changed(part, changes(&[refused]), 4, chunk).is_err());
            }
        }
    }

    #[test]
    fn a_part_without_a_closing_tag_last_takes_no_items() {
        for part in [
            "<sst><si/>",
            "<sst><si/></sst x>",
            "<sst><si/></sst><si/>",
            "<sst><si/></sst><!-- ",
            "<sst><si/><!-- </sst> -->",
        ] {
            for chunk in 1..=part.len() {
                assert!(appended_to(part, 1, chunk).is_err(), "{part} by {chunk}");
            }
        }
    }
}

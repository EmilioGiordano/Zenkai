use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::sync::Arc;

use ironcalc::import::{PartEntries, read_shared_strings_from_string};
use zip::result::ZipError;

use crate::ReadError;
use crate::nesting::NestingCheck;
use crate::shared_strings::SHARED_STRINGS_PART;
use crate::sheet_data::runs_of_items;
use crate::stream::{
    Budgets, CHUNK_BYTES, CompressedMeter, Guard, item_too_big, local_part, name_end,
};

// The tree of the part takes many times its bytes, so it is parsed this much at a time and
// only the texts are kept. A larger piece saves nothing: what precedes the items, parsed again
// with each one, is a few hundred bytes, and at most a sixteenth of it.
const PIECE_BYTES: u64 = 1024 * 1024;

// Writers put a declaration and a root tag with a few namespaces here.
const MAX_HEAD_BYTES: u64 = PIECE_BYTES / 16;

// Follows the bytes of a part and finds where the children of its root end, which are the
// places it can be cut. What lies between two of them, the root tag and what leads to it
// included, is parsed whole, so it is held to the limit of a part kept whole.
pub(crate) struct ItemEnds<'p> {
    part: &'p str,
    nesting: NestingCheck<'p>,
    item_cap: u64,
    read: u64,
    root_end: Option<u64>,
    last: u64,
}

impl<'p> ItemEnds<'p> {
    pub(crate) fn new(part: &'p str, item_cap: u64) -> ItemEnds<'p> {
        ItemEnds {
            part,
            nesting: NestingCheck::new(part),
            item_cap,
            read: 0,
            root_end: None,
            last: 0,
        }
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) -> Result<(), ReadError> {
        let mut start = 0;
        // Markup only ends at a '>', and a cut after one never splits a character.
        while let Some(length) = chunk[start..].iter().position(|byte| *byte == b'>') {
            let end = start + length + 1;
            self.nesting.push(&chunk[start..end])?;
            start = end;
            if self.nesting.between_items() {
                let position = self.read + end as u64;
                self.check_item(position)?;
                if self.root_end.is_none() {
                    self.check_head(position)?;
                    self.root_end = Some(position);
                }
                self.last = position;
            }
        }
        self.nesting.push(&chunk[start..])?;
        self.read += chunk.len() as u64;
        self.check_item(self.read)?;
        match self.root_end {
            Some(_) => Ok(()),
            None => self.check_head(self.read),
        }
    }

    fn check_head(&self, end: u64) -> Result<(), ReadError> {
        if end > MAX_HEAD_BYTES {
            return Err(ReadError::Unsafe(format!(
                "part {} holds more than {} KB before its first item",
                self.part,
                MAX_HEAD_BYTES / 1024
            )));
        }
        Ok(())
    }

    fn check_item(&self, end: u64) -> Result<(), ReadError> {
        if end - self.last > self.item_cap {
            return Err(item_too_big(self.part, self.item_cap));
        }
        Ok(())
    }
}

// The end tag of the root whose start tag ends `head`. An attribute holds no raw '<', so the
// last one opens it; where one does, no parser takes the part.
fn root_end_tag(head: &[u8]) -> Result<Vec<u8>, ReadError> {
    let name = head
        .iter()
        .rposition(|byte| *byte == b'<')
        .map(|at| &head[at + 1..])
        .and_then(|tag| name_end(tag).map(|end| &tag[..end]))
        .ok_or_else(|| ReadError::Unreadable("the shared strings have no root".to_string()))?;
    // The importer takes every <si> as an item, so a root of that name would be one more in
    // each piece.
    if local_part(name) == b"si" {
        return Err(ReadError::Unsupported(
            "the shared strings are inside an item".to_string(),
        ));
    }
    Ok([b"</", name, b">"].concat())
}

// A file is not refused for its fonts: past this, the rest are not kept.
const MAX_RUNS_BYTES: u64 = 64 * 1024 * 1024;
const BYTES_PER_RUNS: u64 = 64;

#[derive(Default)]
pub(crate) struct SharedTexts {
    pub(crate) strings: Vec<String>,
    // By number, the content of the <si> of those with fonts of their own.
    pub(crate) runs: BTreeMap<usize, Arc<str>>,
}

struct Texts<'a> {
    part: &'a str,
    budgets: &'a Budgets,
    read: SharedTexts,
    bytes: u64,
    runs_bytes: u64,
}

impl Texts<'_> {
    fn add(&mut self, xml: &[u8]) -> Result<(), ReadError> {
        self.budgets.check_tree(self.part, xml.len() as u64)?;
        let xml = std::str::from_utf8(xml).map_err(|e| ReadError::Unreadable(e.to_string()))?;
        let read = read_shared_strings_from_string(xml)
            .map_err(|e| ReadError::Unreadable(format!("{e:?}")))?;
        self.bytes += read.iter().map(|text| text.len() as u64).sum::<u64>();
        if xml.contains("rPr") {
            self.keep_runs(xml, &read);
        }
        self.read.strings.extend(read);
        self.budgets
            .check_strings(self.read.strings.len() as u64, self.bytes)
    }

    fn keep_runs(&mut self, xml: &str, texts: &[String]) {
        let first = self.read.strings.len();
        for (place, runs) in runs_of_items(xml, texts) {
            self.runs_bytes += runs.len() as u64 + BYTES_PER_RUNS;
            if self.runs_bytes > MAX_RUNS_BYTES {
                tracing::warn!("too many fonts inside the shared strings; the rest are not kept");
                return;
            }
            self.read.runs.insert(first + place, runs);
        }
    }
}

// The same strings the importer reads from the whole part, holding one piece of it at a time.
fn read_pieces<R: Read>(
    mut guard: Guard<'_, R>,
    part: &str,
    budgets: &Budgets,
    piece_bytes: u64,
) -> Result<SharedTexts, ReadError> {
    let mut ends = ItemEnds::new(part, budgets.whole_cap());
    let mut texts = Texts {
        part,
        budgets,
        read: SharedTexts::default(),
        bytes: 0,
        runs_bytes: 0,
    };
    // Everything up to the end of the root tag, then the items not parsed yet.
    let mut held: Vec<u8> = Vec::new();
    let mut parsed = 0u64;
    let mut chunk = vec![0u8; CHUNK_BYTES];
    loop {
        let read = guard.read_chunk(&mut chunk)?;
        if read == 0 {
            break;
        }
        ends.push(&chunk[..read])?;
        held.extend_from_slice(&chunk[..read]);
        let Some(head) = ends.root_end else {
            continue;
        };
        let whole = ends.last - parsed;
        if whole - head < piece_bytes {
            continue;
        }
        let head_bytes = head as usize;
        let end_tag = root_end_tag(&held[..head_bytes])?;
        let left = held.split_off(whole as usize);
        held.extend_from_slice(&end_tag);
        texts.add(&held)?;
        held.truncate(head_bytes);
        held.extend_from_slice(&left);
        parsed = ends.last - head;
    }
    texts.add(&held)?;
    Ok(texts.read)
}

// `name` is the entry holding `SHARED_STRINGS_PART`. The importer reads a file without one as
// having no strings.
pub(crate) fn shared_strings<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    meter: &CompressedMeter,
    budgets: &Budgets,
) -> Result<SharedTexts, ReadError> {
    let entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => return Ok(SharedTexts::default()),
        Err(error) => return Err(ReadError::Unreadable(error.to_string())),
    };
    let guard = budgets.stream_reread(entry, meter, name);
    read_pieces(guard, name, budgets, PIECE_BYTES)
}

// The shared strings IronCalc's importer cannot be left to read, because the part is past
// what it may hold as a tree. None leaves them to it.
pub(crate) fn strings_past_tree<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    meter: &CompressedMeter,
    budgets: &Budgets,
) -> Result<Option<Vec<String>>, ReadError> {
    let name = PartEntries::default().entry_name(archive, SHARED_STRINGS_PART)?;
    let mut inflated = 0u64;
    match archive.by_name(&name) {
        Ok(entry) => {
            let mut guard = budgets.stream_reread(entry, meter, &name);
            let mut chunk = vec![0u8; CHUNK_BYTES];
            loop {
                match guard.read_chunk(&mut chunk)? {
                    0 => break,
                    read => inflated += read as u64,
                }
            }
        }
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(ReadError::Unreadable(error.to_string())),
    }
    if inflated <= budgets.whole_cap() {
        budgets.check_tree(&name, inflated)?;
        return Ok(None);
    }
    shared_strings(archive, &name, meter, budgets).map(|texts| Some(texts.strings))
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use ironcalc::error::XlsxError;

    use super::*;
    use crate::limits::{self, CellBudget};

    const PART: &str = SHARED_STRINGS_PART;
    const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

    fn roomy(whole_cap: u64) -> Budgets {
        Budgets::with_whole_cap(CellBudget::max_cells_for_test(u64::MAX), whole_cap)
    }

    struct Drip<'a> {
        bytes: &'a [u8],
        step: usize,
    }

    impl Read for Drip<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let limit = self.step.min(buf.len());
            self.bytes.read(&mut buf[..limit])
        }
    }

    fn in_pieces(
        xml: &[u8],
        step: usize,
        piece_bytes: u64,
        budgets: &Budgets,
    ) -> Result<Vec<String>, ReadError> {
        let guard = budgets.stream(Drip { bytes: xml, step }, &CompressedMeter::new(), PART);
        read_pieces(guard, PART, budgets, piece_bytes).map(|texts| texts.strings)
    }

    // Both read the same strings, or both find the part damaged.
    fn assert_same(
        pieces: Result<Vec<String>, ReadError>,
        whole: &Result<Vec<String>, XlsxError>,
        case: &str,
    ) {
        match (pieces, whole) {
            (Ok(pieces), Ok(whole)) => assert_eq!(&pieces, whole, "{case}"),
            (Err(ReadError::Unreadable(_)), Err(_)) => {}
            (pieces, whole) => panic!("{case}: {pieces:?} in pieces and {whole:?} whole"),
        }
    }

    fn assert_reads_as_whole(xml: &str) {
        let whole = read_shared_strings_from_string(xml);
        let budgets = roomy(u64::MAX);
        for step in [1, 2, 3, 7, 64, xml.len().max(1)] {
            for piece_bytes in [1, 40, 1_000_000] {
                let pieces = in_pieces(xml.as_bytes(), step, piece_bytes, &budgets);
                assert_same(pieces, &whole, &format!("{xml} by {step} in {piece_bytes}"));
            }
        }
    }

    #[test]
    fn the_pieces_read_as_the_whole_part() {
        let items = [
            "<si><t>plain</t></si>",
            "<si><t xml:space=\"preserve\"> a &lt;b&gt; &#241; &amp;amp; </t></si>",
            "<si><r><rPr><b/><sz val=\"11\"/></rPr><t>rich </t></r><r><t>text</t></r></si>",
            "<si><t>東京</t><rPh sb=\"0\" eb=\"2\"><t>トウキョウ</t></rPh></si>",
            "<!-- <si><t>hidden</t></si> > -->",
            "<si><t><![CDATA[<si> > ]]></t></si>",
            "<?note <si> > ?>",
            "<si/>\r\n  <si></si>",
            " loose ñ > text ",
            "<si><t a='>'>_x000D_x_x0041_</t></si>",
            "<extLst><si><t>deep</t></si></extLst>",
        ];
        let items = items.concat();
        assert_reads_as_whole(&format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- x > --><sst xmlns=\"{NS}\" a='>' count=\"9\">{items}</sst><!-- end -->\n"
        ));
        let prefixed = items.replace("<si", "<x:si").replace("</si", "</x:si");
        assert_reads_as_whole(&format!(
            "\u{feff}<x:sst xmlns:x=\"{NS}\">{prefixed}</x:sst>"
        ));
    }

    #[test]
    fn the_fonts_are_kept_by_number_in_any_pieces() {
        let bold = "<r><t>a</t></r><r><rPr><b/></rPr><t>b</t></r>";
        let items = format!("<si><t>plain</t></si><si>{bold}</si>").repeat(3);
        let xml = format!("<sst xmlns=\"{NS}\">{items}</sst>");
        let budgets = roomy(u64::MAX);
        for step in [1, 7, xml.len()] {
            for piece_bytes in [1, 100, 1_000_000] {
                let bytes = xml.as_bytes();
                let guard = budgets.stream(Drip { bytes, step }, &CompressedMeter::new(), PART);
                let read = read_pieces(guard, PART, &budgets, piece_bytes).unwrap();
                assert_eq!(read.strings.len(), 6);
                let kept = [1, 3, 5].map(|number| (number, Arc::<str>::from(bold)));
                assert_eq!(
                    read.runs,
                    BTreeMap::from(kept),
                    "by {step} in {piece_bytes}"
                );
            }
        }
    }

    #[test]
    fn empty_and_damaged_parts_read_as_the_whole_part() {
        let item = "<si><t>a</t></si>";
        for xml in [
            "",
            "text",
            "<sst/>",
            "<sst></sst>",
            "<sst/><!-- after -->",
            &format!("<sst>{item}{item}"),
            &format!("<sst>{item}</sst>{item}"),
            &format!("<sst>{item}</sst><sst>{item}</sst>"),
            &format!("<sst>{item}</other>"),
            &format!("<sst>{item}<si><t>b</t>{item}</si>{item}</sst>"),
            &format!("<sst>{item}<si><t>b</si>{item}</sst>"),
            &format!("<sst>{item}</si>{item}</sst>"),
            &format!("<sst>{item}&nope;{item}</sst>"),
            &format!("<x:sst>{item}</x:sst>"),
            &format!("<!DOCTYPE sst><sst>{item}{item}</sst>"),
            &format!("<sst a=\"<b\">{item}{item}</sst>"),
        ] {
            assert_reads_as_whole(xml);
        }
    }

    #[test]
    fn a_root_that_is_an_item_is_left_to_the_importer() {
        let xml = b"<si><si><t>a</t></si><si><t>b</t></si></si>";
        let error = in_pieces(xml, 1, 1, &roomy(u64::MAX)).unwrap_err();
        assert!(matches!(error, ReadError::Unsupported(_)), "{error}");
    }

    #[test]
    fn bytes_that_are_not_utf8_are_unreadable() {
        let error =
            in_pieces(b"<sst><si><t>\xff</t></si></sst>", 64, 1, &roomy(u64::MAX)).unwrap_err();
        assert!(matches!(error, ReadError::Unreadable(_)), "{error}");
    }

    #[test]
    fn one_item_past_the_cap_is_refused_and_many_past_it_are_read() {
        let item = format!("<si><t>{}</t></si>", "a".repeat(100));
        let xml = format!("<sst>{}</sst>", item.repeat(50));
        let cap = item.len() as u64;
        for step in [1, 64, xml.len()] {
            let read = in_pieces(xml.as_bytes(), step, 1, &roomy(cap)).unwrap();
            assert_eq!(read.len(), 50, "by {step}");
            let error = in_pieces(xml.as_bytes(), step, 1, &roomy(cap - 1)).unwrap_err();
            assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
            assert!(error.to_string().contains("shorten it"), "{error}");
        }
        for (before, after) in [(150, 0), (0, 150)] {
            let xml = format!(
                "{}<sst>{item}</sst>{}",
                " ".repeat(before),
                " ".repeat(after)
            );
            let error = in_pieces(xml.as_bytes(), 64, 1, &roomy(cap)).unwrap_err();
            assert!(error.to_string().contains("shorten it"), "{error}");
        }
    }

    // The root tag is parsed again with every piece.
    #[test]
    fn what_comes_before_the_items_is_refused_past_its_cap() {
        const HEAD_BYTES: usize = 64 * 1024;
        let with_head = |bytes: usize| {
            let filler = "x".repeat(bytes - "<!---->".len() - "<sst>".len());
            format!("<!--{filler}--><sst><si><t>a</t></si></sst>")
        };
        for step in [1, 1_000, usize::MAX] {
            let read = |xml: &str| in_pieces(xml.as_bytes(), step, 1, &roomy(u64::MAX));
            assert_eq!(read(&with_head(HEAD_BYTES)).unwrap(), ["a"]);
            for xml in [with_head(HEAD_BYTES + 1), "<".repeat(HEAD_BYTES + 1)] {
                let error = read(&xml).unwrap_err();
                assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
                assert!(
                    error.to_string().contains("before its first item"),
                    "{error}"
                );
            }
        }
    }

    // Each empty item takes 5 bytes of the file and far more in memory.
    #[test]
    fn a_flood_of_empty_items_is_charged_to_the_memory_budget() {
        let xml = format!("<sst>{}</sst>", "<si/>".repeat(1_000));
        let per_string = limits::BYTES_PER_UNIQUE_STRING;
        let cells = |bytes: u64| CellBudget::max_cells_for_test(bytes / limits::BYTES_PER_CELL);
        let enough = Budgets::with_whole_cap(cells(1_001 * per_string), u64::MAX);
        assert_eq!(
            in_pieces(xml.as_bytes(), 64, 1, &enough).unwrap().len(),
            1_000
        );
        let short = Budgets::with_whole_cap(cells(900 * per_string), u64::MAX);
        let error = in_pieces(xml.as_bytes(), 64, 1, &short).unwrap_err();
        assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
        assert!(error.to_string().contains("needs about"), "{error}");
    }

    #[test]
    fn the_strings_are_charged_on_top_of_the_cells_already_read() {
        let xml = format!("<sst>{}</sst>", "<si/>".repeat(1_000));
        let per_string = limits::BYTES_PER_UNIQUE_STRING;
        let read_after = |strings: u64| {
            let cells = CellBudget::max_cells_for_test(1_600 * per_string / limits::BYTES_PER_CELL);
            let budgets = Budgets::with_whole_cap(cells, u64::MAX);
            budgets
                .check_usage(limits::Usage {
                    bytes: strings * per_string,
                    ..limits::Usage::default()
                })
                .unwrap();
            in_pieces(xml.as_bytes(), 64, 1, &budgets)
        };
        assert_eq!(read_after(500).unwrap().len(), 1_000);
        let error = read_after(700).unwrap_err();
        assert!(matches!(error, ReadError::Unsafe(_)), "{error}");
    }

    fn zipped(name: &str, xml: &str) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file(name, zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(xml.as_bytes()).unwrap();
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn only_strings_past_the_whole_cap_are_kept_from_the_importer() {
        let xml = "<sst><si><t>a</t></si><si><t>b</t></si></sst>";
        let read = |name: &str, whole_cap: u64| {
            let bytes = zipped(name, xml);
            let meter = CompressedMeter::new();
            let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes))).unwrap();
            strings_past_tree(&mut archive, &meter, &roomy(whole_cap)).unwrap()
        };
        let size = xml.len() as u64;
        assert_eq!(read(PART, size), None);
        let strings = vec!["a".to_string(), "b".to_string()];
        assert_eq!(read(PART, size - 1), Some(strings.clone()));
        assert_eq!(read("xl/SharedStrings.xml", size - 1), Some(strings));
        assert_eq!(read("xl/other.xml", size - 1), None);
    }

    proptest::proptest! {
        #[test]
        fn any_part_reads_the_same_in_pieces(
            tokens in proptest::collection::vec(0usize..14, 0..24),
            step in 1usize..40,
            piece_bytes in 1u64..80,
        ) {
            const TOKENS: [&str; 14] = [
                "<si>", "</si>", "<si/>", "<t>", "</t>", "text", " > ", "ñ", "&gt;",
                "<!-- <si> -->", "<![CDATA[</si>]]>", "<r>", "</r>", "</sst>",
            ];
            let body: String = tokens.iter().map(|token| TOKENS[*token]).collect();
            let xml = format!("<sst>{body}</sst>");
            let whole = read_shared_strings_from_string(&xml);
            let pieces = in_pieces(xml.as_bytes(), step, piece_bytes, &roomy(u64::MAX));
            assert_same(pieces, &whole, &xml);
        }
    }
}

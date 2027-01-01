use std::collections::{BTreeMap, HashSet};
use std::io::{self, Read, Seek};
use std::sync::Arc;

use crate::ReadError;
use crate::base::NamesPlace;
use crate::end_spaces::{EndSpaces, SpaceMarker};
use crate::links::{LinkOwners, SheetLinks};
use crate::package::{Package, TextUsers};
use crate::shared_strings::{SST_HEAD_BYTES, sst_root};
use crate::stream::{Budgets, CHUNK_BYTES, CompressedMeter};
use crate::styles_part::StyleCounts;

// Where the parts of an opened file live, for a save that copies the parts it does
// not change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageLayout {
    pub worksheets: Vec<String>,
    pub shared_strings: SharedStrings,
    pub styles: StyleCounts,
    pub part_names: PartNames,
    pub names_place: NamesPlace,
    // By position, as `worksheets`.
    pub sheet_links: Vec<SheetLinks>,
    pub link_owners: LinkOwners,
    // By position, the model's number of each formula the part writes as a shared one.
    pub shared_formulas: Vec<Vec<i32>>,
    // By the model's number of the string, the content of the <si> that holds it with its fonts.
    pub text_runs: BTreeMap<usize, Arc<str>>,
    // By position, whether the part holds a value Excel refuses the file for.
    pub refused_values: Vec<bool>,
}

// A zip may hold two entries of one name. Readers look a name up and get one of them, so
// a save that rewrites the other would leave the read one stale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartNames {
    Unique,
    Duplicated,
}

// Part names are compared without case, as the package format does.
pub(crate) fn part_names_of(names: &[String]) -> PartNames {
    let mut seen = HashSet::with_capacity(names.len());
    match names
        .iter()
        .all(|name| seen.insert(name.to_ascii_lowercase()))
    {
        true => PartNames::Unique,
        false => PartNames::Duplicated,
    }
}

pub(crate) fn names_in_order<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
) -> Result<Vec<String>, ReadError> {
    (0..archive.len())
        .map(|index| {
            archive
                .by_index_raw(index)
                .map(|entry| entry.name().to_string())
                .map_err(|e| ReadError::Unreadable(e.to_string()))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedStrings {
    Absent,
    // The part holds exactly the strings the model starts with, in the same order,
    // under an unprefixed <sst> that new <si> elements can be appended to.
    Aligned {
        items: usize,
        bytes: u64,
        spaces: EndSpaces,
        users: TextUsers,
    },
    Unaligned,
}

// `name` is the entry holding `SHARED_STRINGS_PART`, which the importer reads whatever the
// relationships say, under whatever spelling the archive keeps it.
pub(crate) fn shared_strings_layout<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    meter: &CompressedMeter,
    budgets: &Budgets,
    package: &Package,
    imported: usize,
) -> Result<SharedStrings, ReadError> {
    let exists = archive.by_name(name).is_ok();
    match package.shared_strings.as_deref() {
        None if !exists => return Ok(SharedStrings::Absent),
        Some(named) if exists && named == name => {}
        _ => return Ok(SharedStrings::Unaligned),
    }
    let entry = archive
        .by_name(name)
        .map_err(|e| ReadError::Unreadable(e.to_string()))?;
    let mut guard = budgets.stream_reread(entry, meter, name);
    let mut scan = StringScan::default();
    let mut marker = SpaceMarker::default();
    let unreadable = |e: io::Error| ReadError::Unreadable(e.to_string());
    let mut bytes = 0;
    let mut chunk = [0u8; CHUNK_BYTES];
    loop {
        match guard.read_chunk(&mut chunk)? {
            0 => break,
            read => {
                bytes += read as u64;
                scan.push(&chunk[..read]);
                marker
                    .push(&chunk[..read], &mut io::sink())
                    .map_err(unreadable)?;
            }
        }
    }
    let spaces = marker.finish(&mut io::sink()).map_err(unreadable)?;
    Ok(match scan.appendable_items() {
        Some(items) if items == imported => SharedStrings::Aligned {
            items,
            bytes,
            spaces,
            users: package.text_users,
        },
        _ => SharedStrings::Unaligned,
    })
}

// Counts <si> start tags and finds the closing </sst> across chunk boundaries, skipping
// comments and instructions. Text holds no '<', so every other match is a tag, except inside
// CDATA, whose presence alone makes the part unaligned. The head is kept to find the root.
#[derive(Default)]
pub(crate) struct StringScan {
    carry: Vec<u8>,
    // Where `carry` starts in the part.
    offset: u64,
    // Positions before this one belong to markup already matched.
    resume_at: u64,
    // The end of the comment or instruction being skipped.
    skipping: Option<&'static [u8]>,
    items: usize,
    unprefixed_root: bool,
    character_data: bool,
    head: Vec<u8>,
    root_end: RootEnd,
    closing_at: u64,
    // Where the extension list of the root starts, which the format wants after every item.
    extensions_at: Option<u64>,
    item_after_extensions: bool,
    // Where the items start and end, only while a copy asks for it.
    item_marks: Option<Vec<ItemMark>>,
}

#[derive(Clone, Copy)]
pub(crate) enum ItemMark {
    Start(u64),
    // Where the end tag starts; <si/> has none.
    End(u64),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum RootEnd {
    #[default]
    Unseen,
    InTag,
    Closed,
    // Something other than white space, comments and instructions came after it.
    Followed,
}

// The length of the opening and the closing of a comment or instruction starting `rest`.
pub(crate) fn skipped_markup(rest: &[u8]) -> Option<(usize, &'static [u8])> {
    if rest.starts_with(b"<!--") {
        Some((4, b"-->"))
    } else if rest.starts_with(b"<?") {
        Some((2, b"?>"))
    } else {
        None
    }
}

const LONGEST_PATTERN: usize = 9;

impl StringScan {
    // The number of items, when a save can append to the part: an unprefixed open root
    // near the start, no character data, no item in or after the extension list, and </sst>
    // last but for comments and instructions.
    pub(crate) fn appendable_items(mut self) -> Option<usize> {
        self.finish();
        let closed = sst_root(&self.head).is_some()
            && self.root_end == RootEnd::Closed
            && self.skipping.is_none();
        let in_order = !self.character_data && !self.item_after_extensions;
        (self.unprefixed_root && in_order && closed).then_some(self.items)
    }

    // Where the items end, once what follows them is seen: the extension list or the closing tag.
    pub(crate) fn items_end_at(&self) -> Option<u64> {
        let closing = (self.root_end != RootEnd::Unseen).then_some(self.closing_at);
        self.extensions_at.or(closing)
    }

    pub(crate) fn keep_item_marks(&mut self) {
        self.item_marks = Some(Vec::new());
    }

    // Those found since the last call.
    pub(crate) fn take_item_marks(&mut self) -> Vec<ItemMark> {
        self.item_marks
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    // How much of the part has been looked at; the rest waits for more bytes.
    pub(crate) fn scanned_bytes(&self) -> u64 {
        self.offset
    }

    pub(crate) fn push(&mut self, chunk: &[u8]) {
        let wanted = SST_HEAD_BYTES
            .saturating_sub(self.head.len())
            .min(chunk.len());
        self.head.extend_from_slice(&chunk[..wanted]);
        self.scan(chunk);
    }

    fn scan(&mut self, chunk: &[u8]) {
        let mut window = std::mem::take(&mut self.carry);
        window.extend_from_slice(chunk);
        let scanned = window.len().saturating_sub(LONGEST_PATTERN);
        let mut at = 0;
        while at < scanned {
            // Up to the closing tag only markup matters, and most of a part is text.
            if self.skipping.is_none() && self.root_end == RootEnd::Unseen {
                match window[at..scanned].iter().position(|&byte| byte == b'<') {
                    Some(text) => at += text,
                    None => break,
                }
            }
            let position = self.offset + at as u64;
            if position >= self.resume_at {
                self.step(&window[at..], position);
            }
            at += 1;
        }
        self.offset += scanned as u64;
        self.carry = window[scanned..].to_vec();
    }

    fn step(&mut self, rest: &[u8], position: u64) {
        if let Some(end) = self.skipping {
            if rest.starts_with(end) {
                self.skipping = None;
                self.resume_at = position + end.len() as u64;
            }
            return;
        }
        if let Some((opening, end)) = skipped_markup(rest) {
            self.skipping = Some(end);
            self.resume_at = position + opening as u64;
            if self.root_end == RootEnd::InTag {
                self.root_end = RootEnd::Followed;
            }
            return;
        }
        let delimited = |name: &[u8]| {
            rest.starts_with(name)
                && matches!(
                    rest.get(name.len()),
                    Some(b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r')
                )
        };
        let space = rest.first().is_some_and(u8::is_ascii_whitespace);
        match self.root_end {
            RootEnd::Unseen if rest.starts_with(b"<") => {
                if delimited(b"<si") {
                    self.item_after_extensions |= self.extensions_at.is_some();
                    self.items += 1;
                    self.mark(ItemMark::Start(position));
                } else if delimited(b"</si") {
                    self.item_after_extensions |= self.extensions_at.is_some();
                    self.mark(ItemMark::End(position));
                } else if delimited(b"<extLst") {
                    self.extensions_at.get_or_insert(position);
                } else if delimited(b"<sst") {
                    self.unprefixed_root = true;
                } else if delimited(b"</sst") {
                    self.root_end = RootEnd::InTag;
                    self.closing_at = position;
                    self.resume_at = position + 5;
                } else if rest.starts_with(b"<![CDATA[") {
                    self.character_data = true;
                }
            }
            RootEnd::InTag if rest.starts_with(b">") => self.root_end = RootEnd::Closed,
            RootEnd::InTag | RootEnd::Closed if !space => self.root_end = RootEnd::Followed,
            _ => {}
        }
    }

    fn mark(&mut self, mark: ItemMark) {
        if let Some(marks) = &mut self.item_marks {
            marks.push(mark);
        }
    }

    // Flushes the held tail; the padding is no tag, so it adds no match.
    pub(crate) fn finish(&mut self) {
        self.scan(&[b' '; LONGEST_PATTERN]);
    }
}

#[cfg(test)]
mod tests {
    use super::{PartNames, StringScan, part_names_of};

    #[test]
    fn a_name_twice_is_seen_whatever_its_case() {
        let names = |list: &[&str]| list.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(
            part_names_of(&names(&["a.xml", "b.xml"])),
            PartNames::Unique
        );
        assert_eq!(
            part_names_of(&names(&["xl/a.xml", "b.xml", "XL/A.xml"])),
            PartNames::Duplicated
        );
    }

    fn scanned(xml: &str, chunk: usize) -> StringScan {
        let mut scan = StringScan::default();
        for piece in xml.as_bytes().chunks(chunk) {
            scan.push(piece);
        }
        scan.finish();
        scan
    }

    #[test]
    fn counts_items_split_across_chunks() {
        let xml = r#"<sst xmlns="m"><si><t>a</t></si><si><r><t>b</t></r></si><si/></sst>"#;
        for chunk in 1..xml.len() {
            let scan = scanned(xml, chunk);
            assert_eq!(scan.items, 3, "chunk {chunk}");
            assert!(scan.unprefixed_root);
            assert!(!scan.character_data);
        }
    }

    #[test]
    fn a_part_with_an_item_in_or_after_its_extension_list_takes_no_more() {
        let items = |xml: &str| scanned(xml, 5).appendable_items();
        assert_eq!(
            items("<sst><si><t>a</t></si><extLst><ext/></extLst></sst>"),
            Some(1)
        );
        assert_eq!(items("<sst><si><t>a</t></si><extLst/></sst>"), Some(1));
        for xml in [
            "<sst><extLst/><si><t>a</t></si></sst>",
            "<sst><extLst><ext><si/></ext></extLst></sst>",
            "<sst><si><t>a</t><extLst/></si></sst>",
        ] {
            assert_eq!(items(xml), None, "{xml}");
        }
    }

    #[test]
    fn a_prefixed_root_or_character_data_is_seen() {
        let prefixed = scanned(r#"<x:sst xmlns:x="m"><x:si><x:t>a</x:t></x:si></x:sst>"#, 4);
        assert!(!prefixed.unprefixed_root);
        assert_eq!(prefixed.items, 0);
        let cdata = scanned(r#"<sst><si><t><![CDATA[<si>]]></t></si></sst>"#, 5);
        assert!(cdata.character_data);
    }

    #[test]
    fn the_closing_tag_is_seen_past_trailing_white_space() {
        let xml = "<sst><si><t>a</t></si></sst  >
  
";
        for chunk in 1..xml.len() {
            let scan = scanned(xml, chunk);
            assert!(scan.head.starts_with(b"<sst>"));
            assert_eq!(scan.appendable_items(), Some(1), "chunk {chunk}");
        }
        let followed = scanned("<sst><si/></sst><si/>", 3);
        assert_eq!(followed.appendable_items(), None);
    }
}

#[cfg(test)]
mod read_tests {
    use std::io::Cursor;

    use ironcalc::base::Model;

    use super::{EndSpaces, SharedStrings, TextUsers};
    use crate::styles_part::StylesShape;

    fn saved(model: &Model) -> Vec<u8> {
        ironcalc::export::save_xlsx_to_writer(model, Cursor::new(Vec::new()))
            .unwrap()
            .into_inner()
    }

    #[test]
    fn an_opened_file_reports_its_parts_and_aligned_strings() {
        let mut model = Model::new_empty("b", "en", "UTC", "en").unwrap();
        model.set_user_input(0, 1, 1, "one".to_string()).unwrap();
        model.set_user_input(0, 2, 1, "two".to_string()).unwrap();
        model.new_sheet();
        model.evaluate();
        let file = saved(&model);
        let mut archive = zip::ZipArchive::new(Cursor::new(&file)).unwrap();
        let bytes = archive.by_name("xl/sharedStrings.xml").unwrap().size();
        let opened = crate::read_xlsx(&file, "b", "en", "UTC", &|_, _| Ok(())).unwrap();
        assert_eq!(
            opened.layout.worksheets,
            ["xl/worksheets/sheet1.xml", "xl/worksheets/sheet2.xml"]
        );
        assert_eq!(
            opened.layout.shared_strings,
            SharedStrings::Aligned {
                items: 2,
                bytes,
                spaces: EndSpaces::Marked,
                users: TextUsers::Worksheets,
            }
        );
        let nothing = crate::SheetLinks::Known(Default::default());
        assert_eq!(opened.layout.sheet_links, [nothing.clone(), nothing]);
        let styles = &opened.book.styles;
        assert_eq!(opened.layout.styles.cell_xfs, styles.cell_xfs.len());
        assert_eq!(opened.layout.styles.dxfs, styles.dxfs.len());
        assert_eq!(opened.layout.styles.fonts, styles.fonts.len());
        assert_eq!(opened.layout.styles.shape, StylesShape::Appendable);
    }
}

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, BufReader, Seek, Write};
use std::ops::Range;
use std::path::Path;

use ironcalc::import::relationship_part_name;

use crate::ReadError;
use crate::layout::{PartNames, StringScan, names_in_order, part_names_of};
use crate::limits;
use crate::package::{read_entry, read_package};
use crate::shared_strings::{GuardRead, SHARED_STRINGS_PART, copy_appended};
use crate::splice::{ReachingAnchor, RowSpan, splice_rows};
use crate::stream::{Budgets, CHUNK_BYTES, CompressedMeter, Counted};
use crate::styles_part::{STYLES_PART, StyleAppendix, StyleCounts, appended, style_counts};

pub(crate) const CONTENT_TYPES_PART: &str = "[Content_Types].xml";
pub(crate) const WORKBOOK_RELS_PART: &str = "xl/_rels/workbook.xml.rels";
pub const WORKBOOK_PART: &str = "xl/workbook.xml";
// The hidden, sheet-scoped name in which Excel keeps the range of a sheet's AutoFilter.
const FILTER_DATABASE: &str = "_xlnm._FilterDatabase";
const MAIN_NAMESPACE: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

// The file on disk a save copies its unchanged parts from, read under the same caps as
// an open.
pub struct BasePackage {
    archive: zip::ZipArchive<Counted<BufReader<File>>>,
    meter: CompressedMeter,
    budgets: Budgets,
}

pub struct BaseFacts {
    pub worksheets: Vec<String>,
    pub styles: StyleCounts,
}

// The calculation chain lists formula cells and goes stale once a sheet is rewritten;
// Excel rebuilds it when it is missing. A save leaves out `dropped` and writes `rewritten`
// in place of the parts of the same name.
pub struct CalcChain {
    pub dropped: Vec<String>,
    pub rewritten: Vec<(String, Vec<u8>)>,
}

fn unreadable(error: impl ToString) -> ReadError {
    ReadError::Unreadable(error.to_string())
}

// `text` with each range replaced by its text; the ranges never overlap.
fn spliced(text: &str, mut edits: Vec<(Range<usize>, String)>) -> Vec<u8> {
    edits.sort_by_key(|(range, _)| range.start);
    let mut kept = Vec::with_capacity(text.len());
    let mut from = 0;
    for (range, replacement) in edits {
        kept.extend_from_slice(&text.as_bytes()[from..range.start]);
        kept.extend_from_slice(replacement.as_bytes());
        from = range.end;
    }
    kept.extend_from_slice(&text.as_bytes()[from..]);
    kept
}

// The archive name, in lowercase, of the part a relationship in `rels_part` names: a
// relative target starts from the folder of the part those relationships belong to.
fn related_part(rels_part: &str, target: &str) -> String {
    let mut segments: Vec<&str> = match target.starts_with('/') {
        true => Vec::new(),
        false => rels_part
            .rsplit_once("_rels/")
            .map_or("", |(folder, _)| folder)
            .split('/')
            .filter(|segment| !segment.is_empty())
            .collect(),
    };
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            name => segments.push(name),
        }
    }
    segments.join("/").to_ascii_lowercase()
}

fn without_ranges(text: &str, ranges: Vec<Range<usize>>) -> Vec<u8> {
    spliced(
        text,
        ranges
            .into_iter()
            .map(|range| (range, String::new()))
            .collect(),
    )
}

// The prefix of an element's name in its start tag, `x` in `<x:workbook ...>`.
fn tag_prefix(start_tag: &str) -> Option<&str> {
    let name = start_tag
        .trim_start_matches('<')
        .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .next()?;
    name.split_once(':').map(|(prefix, _)| prefix)
}

// The one element of the main namespace named `name`, whatever prefix it is bound to, as a
// child of `root`. One elsewhere, or a second, leaves no way to tell which a reader takes.
fn main_child<'a, 'input>(
    document: &'a roxmltree::Document<'input>,
    name: &str,
) -> Result<Option<roxmltree::Node<'a, 'input>>, ReadError> {
    let root = document.root_element();
    let mut found = document
        .descendants()
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, name)));
    let first = found.next();
    if found.next().is_some() || first.is_some_and(|node| node.parent_element() != Some(root)) {
        return Err(unreadable(format!(
            "the workbook part holds {name} where a save cannot tell which one counts"
        )));
    }
    Ok(first)
}

// The workbook part with the `_xlnm._FilterDatabase` names scoped to the sheets at the
// positions `replaced` taken out and `names`, whole <definedName> elements of the main
// namespace written without a prefix, put in. Only elements of the main namespace count; a
// part that does not parse, or where the names' place is not certain, is refused.
fn with_filter_names(text: &str, replaced: &[usize], names: &str) -> Result<Vec<u8>, ReadError> {
    let document = roxmltree::Document::parse(text).map_err(unreadable)?;
    let root = document.root_element();
    if !root.has_tag_name((MAIN_NAMESPACE, "workbook")) {
        return Err(unreadable(
            "the workbook part is not a SpreadsheetML workbook",
        ));
    }
    let defined = main_child(&document, "definedNames")?;
    let sheets = main_child(&document, "sheets")?
        .ok_or_else(|| unreadable("the workbook part lists no sheets"))?;
    // The prefix an element's name carries is bound to its own namespace there and inside it.
    let container = defined.unwrap_or(root);
    let qualified = |name: &str| match tag_prefix(&text[container.range()]) {
        Some(prefix) => format!("{prefix}:{name}"),
        None => name.to_string(),
    };
    let names = names
        .replace("<definedName ", &format!("<{} ", qualified("definedName")))
        .replace(
            "</definedName>",
            &format!("</{}>", qualified("definedName")),
        );
    let mut edits: Vec<(Range<usize>, String)> = defined
        .iter()
        .flat_map(|node| node.children())
        .filter(|node| {
            node.has_tag_name((MAIN_NAMESPACE, "definedName"))
                && node
                    .attribute("name")
                    .is_some_and(|name| name.eq_ignore_ascii_case(FILTER_DATABASE))
                && node
                    .attribute("localSheetId")
                    .and_then(|id| id.trim().parse::<usize>().ok())
                    .is_some_and(|id| replaced.contains(&id))
        })
        .map(|node| (node.range(), String::new()))
        .collect();
    if names.is_empty() {
        return Ok(spliced(text, edits));
    }
    let list = |inner: &str| {
        let element = qualified("definedNames");
        format!("<{element}>{inner}</{element}>")
    };
    match defined {
        // Its own end tag closes the range, so the last `</` is it even when a comment or a
        // CDATA section inside holds another; a self-closing element has none.
        Some(node) => match text[node.range()].rfind("</") {
            Some(end) => {
                let at = node.range().start + end;
                edits.push((at..at, names));
            }
            None => edits.push((node.range(), list(&names))),
        },
        // CT_Workbook puts definedNames right after these, which follow sheets; elements of
        // other namespaces are not part of that order and are stepped over, but one that
        // wraps these (mc:AlternateContent) stands for them.
        None => {
            let stepped: Vec<_> =
                std::iter::successors(sheets.next_sibling(), |node| node.next_sibling())
                    .take_while(|node| {
                        !node.is_element()
                            || node.tag_name().namespace() != Some(MAIN_NAMESPACE)
                            || follows_sheets(node)
                    })
                    .filter(follows_sheets)
                    .collect();
            if stepped.iter().any(precedes_other_names) {
                return Err(unreadable(
                    "the workbook part wraps elements on both sides of where a save puts definedNames",
                ));
            }
            let at = stepped.last().unwrap_or(&sheets).range().end;
            edits.push((at..at, list(&names)));
        }
    }
    Ok(spliced(text, edits))
}

fn follows_sheets(node: &roxmltree::Node) -> bool {
    fn is_listed(node: &roxmltree::Node) -> bool {
        ["functionGroups", "externalReferences"]
            .iter()
            .any(|name| node.has_tag_name((MAIN_NAMESPACE, *name)))
    }
    if node.is_element() && node.tag_name().namespace() != Some(MAIN_NAMESPACE) {
        node.descendants().any(|inner| is_listed(&inner))
    } else {
        is_listed(node)
    }
}

// A foreign wrapper that holds an element CT_Workbook puts after definedNames as well as one
// it puts before them has no side to take.
fn precedes_other_names(node: &roxmltree::Node) -> bool {
    node.is_element()
        && node.tag_name().namespace() != Some(MAIN_NAMESPACE)
        && node.descendants().any(|inner| {
            [
                "calcPr",
                "oleSize",
                "customWorkbookViews",
                "pivotCaches",
                "smartTagPr",
                "smartTagTypes",
                "webPublishing",
                "fileRecoveryPr",
                "webPublishObjects",
                "extLst",
            ]
            .iter()
            .any(|name| inner.has_tag_name((MAIN_NAMESPACE, *name)))
        })
}

impl BasePackage {
    pub fn open(path: &Path) -> Result<BasePackage, ReadError> {
        let meter = CompressedMeter::new();
        let file = File::open(path).map_err(unreadable)?;
        let mut archive =
            zip::ZipArchive::new(meter.wrap(BufReader::new(file))).map_err(unreadable)?;
        limits::check_archive(&mut archive)?;
        if part_names_of(&names_in_order(&mut archive)?) == PartNames::Duplicated {
            return Err(unreadable("the file holds a part twice"));
        }
        Ok(BasePackage {
            archive,
            meter,
            budgets: Budgets::production(),
        })
    }

    // In archive order, which a save keeps.
    pub fn part_names(&mut self) -> Result<Vec<String>, ReadError> {
        names_in_order(&mut self.archive)
    }

    pub fn copy_raw<W: Write + Seek>(
        &mut self,
        index: usize,
        zip: &mut zip::ZipWriter<W>,
    ) -> io::Result<()> {
        let entry = self.archive.by_index_raw(index).map_err(io::Error::other)?;
        zip.raw_copy_file(entry).map_err(io::Error::other)
    }

    fn read_text(&mut self, name: &str) -> Result<String, ReadError> {
        let entry = self.archive.by_name(name).map_err(unreadable)?;
        String::from_utf8(read_entry(entry, &self.meter, &self.budgets)?).map_err(unreadable)
    }

    // A part a calcChain relationship names is left out only when nothing else needs it: a
    // hostile file can point that relationship at its shared strings or a worksheet.
    pub fn calc_chain(&mut self) -> Result<Option<CalcChain>, ReadError> {
        let rels_text = self.read_text(WORKBOOK_RELS_PART)?;
        let rels = roxmltree::Document::parse(&rels_text).map_err(unreadable)?;
        let (chains, others): (Vec<_>, Vec<_>) = rels
            .descendants()
            .filter(|node| node.has_tag_name("Relationship"))
            .partition(|node| {
                node.attribute("Type")
                    .is_some_and(|kind| kind.ends_with("/calcChain"))
            });
        if chains.is_empty() {
            return Ok(None);
        }
        let mut needed: HashSet<String> = [
            CONTENT_TYPES_PART,
            WORKBOOK_PART,
            SHARED_STRINGS_PART,
            STYLES_PART,
        ]
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
        needed.extend(
            others
                .iter()
                .filter_map(|node| node.attribute("Target"))
                .map(|target| related_part(WORKBOOK_RELS_PART, target)),
        );
        // A chain whose target names no part leaves nothing to drop beyond its relationship.
        let mut parts: Vec<String> = chains
            .iter()
            .filter_map(|node| {
                relationship_part_name(
                    WORKBOOK_PART,
                    node.attribute("Target")?,
                    node.attribute("TargetMode"),
                )
            })
            .filter(|part| {
                let part = part.to_ascii_lowercase();
                !part.ends_with(".rels") && !needed.contains(&part)
            })
            .collect();
        if !parts.is_empty() {
            match self.named_by_other_relationships()? {
                Some(named) => parts.retain(|part| !named.contains(&part.to_ascii_lowercase())),
                None => parts.clear(),
            }
        }
        let workbook_rels = without_ranges(&rels_text, chains.iter().map(|n| n.range()).collect());
        let types_text = self.read_text(CONTENT_TYPES_PART)?;
        let types = roxmltree::Document::parse(&types_text).map_err(unreadable)?;
        let overrides = types
            .descendants()
            .filter(|node| {
                node.has_tag_name("Override")
                    && node.attribute("PartName").is_some_and(|name| {
                        let name = name.trim_start_matches('/');
                        parts.iter().any(|part| part.eq_ignore_ascii_case(name))
                    })
            })
            .map(|node| node.range())
            .collect();
        Ok(Some(CalcChain {
            rewritten: vec![
                (
                    CONTENT_TYPES_PART.to_string(),
                    without_ranges(&types_text, overrides),
                ),
                (WORKBOOK_RELS_PART.to_string(), workbook_rels),
            ],
            dropped: parts,
        }))
    }

    // The parts, in lowercase, that the relationships of every part but the workbook name;
    // None when one of them is not UTF-8 XML, so what it names cannot be known.
    fn named_by_other_relationships(&mut self) -> Result<Option<HashSet<String>>, ReadError> {
        let mut named = HashSet::new();
        for name in self.part_names()? {
            let lowercase = name.to_ascii_lowercase();
            if !lowercase.ends_with(".rels") || lowercase == WORKBOOK_RELS_PART {
                continue;
            }
            let entry = self.archive.by_name(&name).map_err(unreadable)?;
            let bytes = read_entry(entry, &self.meter, &self.budgets)?;
            let Some(document) = std::str::from_utf8(&bytes)
                .ok()
                .and_then(|text| roxmltree::Document::parse(text).ok())
            else {
                tracing::warn!(part = %name, "a relationships part does not parse; the calculation chain is kept");
                return Ok(None);
            };
            named.extend(
                document
                    .descendants()
                    .filter(|node| node.has_tag_name("Relationship"))
                    .filter_map(|node| node.attribute("Target"))
                    .map(|target| related_part(&lowercase, target)),
            );
        }
        Ok(Some(named))
    }

    // The workbook part with the filter names of the sheets at the positions `replaced`
    // replaced by `names`, so a save follows a moved filter and copies the rest of the part.
    pub fn workbook_with_filter_names(
        &mut self,
        replaced: &[usize],
        names: &str,
    ) -> Result<Vec<u8>, ReadError> {
        let text = self.read_text(WORKBOOK_PART)?;
        with_filter_names(&text, replaced, names)
    }

    // The shared strings part with `appended`, whole <si> elements, before </sst>. The
    // open checked the part can take them (`SharedStrings::Aligned`).
    pub fn copy_shared_strings(
        &mut self,
        expected: usize,
        appended: &[u8],
        out: &mut impl Write,
    ) -> io::Result<()> {
        let entry = self
            .archive
            .by_name(SHARED_STRINGS_PART)
            .map_err(io::Error::other)?;
        let mut guard = self.budgets.stream(entry, &self.meter, SHARED_STRINGS_PART);
        copy_appended(&mut guard, expected, appended, out)
    }

    // The styles part with the elements of `appendix` added to the lists they belong to.
    // `expected` is what the part held when it was read; a part that changed since, or
    // cannot take the elements, is refused.
    pub fn copy_styles(
        &mut self,
        expected: StyleCounts,
        appendix: &StyleAppendix,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let text = self.read_text(STYLES_PART).map_err(io::Error::other)?;
        out.write_all(appended(&text, expected, appendix)?.as_bytes())
    }

    // The worksheet `part` with the rows of `spans` replaced by what `write_span` writes and
    // every other row copied byte for byte. An error means the part cannot be spliced
    // safely and has to be written whole.
    pub fn splice_rows<W: Write>(
        &mut self,
        part: &str,
        dimension: &str,
        spans: &[RowSpan],
        out: &mut W,
        write_span: impl FnMut(&RowSpan, &[ReachingAnchor], &mut W) -> io::Result<()>,
    ) -> io::Result<()> {
        let entry = self.archive.by_name(part).map_err(io::Error::other)?;
        let mut guard = self.budgets.stream_worksheet(entry, &self.meter, part);
        splice_rows(GuardRead(&mut guard), out, dimension, spans, write_span)
    }

    // What a save relies on when it writes sheets into this file, read again because a
    // file can change on disk and keep its length and modification time.
    pub fn facts(&mut self) -> Result<BaseFacts, ReadError> {
        let package = read_package(&mut self.archive, &self.meter, &self.budgets)?;
        Ok(BaseFacts {
            worksheets: package
                .worksheets
                .into_iter()
                .map(|part| part.path)
                .collect(),
            styles: style_counts(&mut self.archive, &self.meter, &self.budgets)?,
        })
    }

    // The items of the shared strings part, when a save could append to it.
    pub fn shared_string_count(&mut self) -> Result<Option<usize>, ReadError> {
        let entry = self
            .archive
            .by_name(SHARED_STRINGS_PART)
            .map_err(unreadable)?;
        let mut guard = self.budgets.stream(entry, &self.meter, SHARED_STRINGS_PART);
        let mut scan = StringScan::default();
        let mut chunk = vec![0u8; CHUNK_BYTES];
        loop {
            match guard.read_chunk(&mut chunk)? {
                0 => break,
                read => scan.push(&chunk[..read]),
            }
        }
        Ok(scan.appendable_items())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read, Write};

    use super::*;

    const RELS: &str = r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="x/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId9" Type="x/calcChain" Target="calcChain.xml"/></Relationships>"#;
    const TYPES: &str = r#"<Types xmlns="t"><Default Extension="xml" ContentType="a"/><Override PartName="/xl/calcChain.xml" ContentType="c"/><Override PartName="/xl/workbook.xml" ContentType="w"/></Types>"#;

    fn package(dir: &Path, entries: &[(&str, &[u8])]) -> BasePackage {
        let path = dir.join("base.xlsx");
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in entries {
            writer
                .start_file(*name, zip::write::FileOptions::default())
                .unwrap();
            writer.write_all(body).unwrap();
        }
        std::fs::write(&path, writer.finish().unwrap().into_inner()).unwrap();
        BasePackage::open(&path).unwrap()
    }

    #[test]
    fn the_calc_chain_is_cut_out_of_the_package_parts() {
        let dir = tempfile::tempdir().unwrap();
        let mut base = package(
            dir.path(),
            &[
                (CONTENT_TYPES_PART, TYPES.as_bytes()),
                (WORKBOOK_RELS_PART, RELS.as_bytes()),
            ],
        );
        let chain = base.calc_chain().unwrap().unwrap();
        assert_eq!(chain.dropped, ["xl/calcChain.xml"]);
        assert_eq!(
            String::from_utf8(chain.rewritten[1].1.clone()).unwrap(),
            r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="x/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#
        );
        assert_eq!(
            String::from_utf8(chain.rewritten[0].1.clone()).unwrap(),
            r#"<Types xmlns="t"><Default Extension="xml" ContentType="a"/><Override PartName="/xl/workbook.xml" ContentType="w"/></Types>"#
        );
        assert_eq!(
            base.part_names().unwrap(),
            [CONTENT_TYPES_PART, WORKBOOK_RELS_PART]
        );
    }

    // A hostile file can point its calcChain relationship at any part.
    #[test]
    fn a_chain_naming_a_part_something_else_needs_loses_only_its_relationship() {
        let sheet_rels = r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="x/comments" Target="../comments1.xml"/></Relationships>"#;
        for target in [
            "sharedStrings.xml",
            "/XL/Styles.xml",
            "worksheets/sheet1.xml",
            "comments1.xml",
            "/[Content_Types].xml",
            "_rels/workbook.xml.rels",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let rels = RELS.replace("calcChain.xml", target);
            let types = TYPES.replace(
                "/xl/calcChain.xml",
                &format!(
                    "/{}",
                    relationship_part_name(WORKBOOK_PART, target, None).unwrap()
                ),
            );
            let mut base = package(
                dir.path(),
                &[
                    (CONTENT_TYPES_PART, types.as_bytes()),
                    (WORKBOOK_RELS_PART, rels.as_bytes()),
                    ("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels.as_bytes()),
                ],
            );
            let chain = base.calc_chain().unwrap().unwrap();
            assert!(chain.dropped.is_empty(), "{target}: {:?}", chain.dropped);
            assert_eq!(chain.rewritten[0].1, types.as_bytes(), "{target}");
            assert!(
                !String::from_utf8(chain.rewritten[1].1.clone())
                    .unwrap()
                    .contains("calcChain"),
                "{target}"
            );
        }
    }

    #[test]
    fn a_relationships_part_that_does_not_parse_keeps_the_chain() {
        let dir = tempfile::tempdir().unwrap();
        let mut base = package(
            dir.path(),
            &[
                (CONTENT_TYPES_PART, TYPES.as_bytes()),
                (WORKBOOK_RELS_PART, RELS.as_bytes()),
                ("xl/worksheets/_rels/sheet1.xml.rels", b"<Relationships"),
            ],
        );
        let chain = base.calc_chain().unwrap().unwrap();
        assert!(chain.dropped.is_empty());
        assert_eq!(chain.rewritten[0].1, TYPES.as_bytes());
    }

    #[test]
    fn a_relationship_target_resolves_from_the_folder_of_its_part() {
        let sheet = "xl/worksheets/_rels/sheet1.xml.rels";
        assert_eq!(related_part(sheet, "../comments1.xml"), "xl/comments1.xml");
        assert_eq!(related_part(sheet, "./a/../B.xml"), "xl/worksheets/b.xml");
        assert_eq!(related_part(sheet, "/xl/calcChain.xml"), "xl/calcchain.xml");
        assert_eq!(related_part(sheet, "../../../../x.xml"), "x.xml");
        assert_eq!(
            related_part("_rels/.rels", "xl/workbook.xml"),
            "xl/workbook.xml"
        );
        assert_eq!(
            related_part(WORKBOOK_RELS_PART, "sharedStrings.xml"),
            "xl/sharedstrings.xml"
        );
    }

    #[test]
    fn a_package_without_a_calc_chain_has_nothing_to_cut() {
        let dir = tempfile::tempdir().unwrap();
        let rels = r#"<Relationships xmlns="r"/>"#;
        let mut base = package(dir.path(), &[(WORKBOOK_RELS_PART, rels.as_bytes())]);
        assert!(base.calc_chain().unwrap().is_none());
    }

    #[test]
    fn strings_are_appended_and_parts_copied_raw() {
        let dir = tempfile::tempdir().unwrap();
        let sst = br#"<?xml version="1.0"?><sst xmlns="m" count="1" uniqueCount="1"><si><t>a</t></si></sst>"#;
        let mut base = package(dir.path(), &[(SHARED_STRINGS_PART, sst), ("x.bin", b"raw")]);
        let mut out = Vec::new();
        base.copy_shared_strings(1, b"<si><t>b</t></si>", &mut out)
            .unwrap();
        assert_eq!(base.shared_string_count().unwrap(), Some(1));
        assert!(base.copy_shared_strings(2, b"", &mut Vec::new()).is_err());
        assert_eq!(
            String::from_utf8(out).unwrap(),
            r#"<?xml version="1.0"?><sst xmlns="m"><si><t>a</t></si><si><t>b</t></si></sst>"#
        );
        let mut copy = zip::ZipWriter::new(Cursor::new(Vec::new()));
        base.copy_raw(1, &mut copy).unwrap();
        let mut copied = zip::ZipArchive::new(copy.finish().unwrap()).unwrap();
        let mut body = String::new();
        copied
            .by_name("x.bin")
            .unwrap()
            .read_to_string(&mut body)
            .unwrap();
        assert_eq!(body, "raw");
    }
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const NAME_0: &str = r#"<definedName name="_xlnm._FilterDatabase" localSheetId="0" hidden="1">A!$A$2:$B$7</definedName>"#;

    fn filter_names(workbook: &str, replaced: &[usize], names: &str) -> String {
        String::from_utf8(with_filter_names(workbook, replaced, names).unwrap()).unwrap()
    }

    #[test]
    fn the_filter_names_of_the_replaced_sheets_are_swapped_and_the_rest_kept() {
        let workbook = format!(
            concat!(
                r#"<workbook xmlns="{}"><sheets><sheet name="A"/><sheet name="B"/></sheets>"#,
                r#"<definedNames><definedName name="_xlnm._FilterDatabase" localSheetId="0" "#,
                r#"hidden="1">A!$A$1:$B$6</definedName><definedName name="Total">A!$C$1</definedName>"#,
                r#"<definedName name="_XLNM._FilterDatabase" localSheetId=" 1 ">B!$A$1</definedName>"#,
                r#"</definedNames><calcPr/></workbook>"#
            ),
            MAIN
        );
        assert_eq!(
            filter_names(&workbook, &[0, 1], NAME_0),
            format!(
                concat!(
                    r#"<workbook xmlns="{}"><sheets><sheet name="A"/><sheet name="B"/></sheets>"#,
                    r#"<definedNames><definedName name="Total">A!$C$1</definedName>{}"#,
                    r#"</definedNames><calcPr/></workbook>"#
                ),
                MAIN, NAME_0
            )
        );
        assert_eq!(filter_names(&workbook, &[2], ""), workbook);
    }

    #[test]
    fn filter_names_get_a_list_where_the_workbook_has_none_and_take_its_prefix() {
        let bare = format!(r#"<workbook xmlns="{MAIN}"><sheets/><calcPr/></workbook>"#);
        assert_eq!(
            filter_names(&bare, &[0], NAME_0),
            format!(
                r#"<workbook xmlns="{MAIN}"><sheets/><definedNames>{NAME_0}</definedNames><calcPr/></workbook>"#
            )
        );
        let closed = format!(r#"<workbook xmlns="{MAIN}"><sheets/><definedNames/></workbook>"#);
        assert_eq!(
            filter_names(&closed, &[0], NAME_0),
            format!(
                r#"<workbook xmlns="{MAIN}"><sheets/><definedNames>{NAME_0}</definedNames></workbook>"#
            )
        );
        let prefixed = format!(r#"<x:workbook xmlns:x="{MAIN}"><x:sheets/></x:workbook>"#);
        let written = filter_names(&prefixed, &[0], NAME_0);
        assert!(
            written.contains(r#"<x:definedNames><x:definedName name="_xlnm._FilterDatabase""#),
            "{written}"
        );
        assert!(
            written.ends_with("</x:definedName></x:definedNames></x:workbook>"),
            "{written}"
        );
        assert!(roxmltree::Document::parse(&written).is_ok());
        assert!(with_filter_names("<workbook><definedNames>", &[0], NAME_0).is_err());
        let no_sheets = format!(r#"<workbook xmlns="{MAIN}"/>"#);
        assert!(with_filter_names(&no_sheets, &[0], NAME_0).is_err());
    }

    #[test]
    fn only_main_namespace_elements_count_and_an_uncertain_place_is_refused() {
        let foreign_list = format!(
            concat!(
                r#"<workbook xmlns="{}" xmlns:foo="urn:x"><sheets><sheet name="A"/></sheets>"#,
                r#"<foo:definedNames><definedName name="_xlnm._FilterDatabase" localSheetId="0">"#,
                r#"A!$A$1</definedName></foo:definedNames>"#,
                r#"<definedNames><definedName name="Keep">A!$C$1</definedName></definedNames>"#,
                r#"</workbook>"#
            ),
            MAIN
        );
        assert_eq!(
            filter_names(&foreign_list, &[0], NAME_0),
            foreign_list.replace(
                "A!$C$1</definedName>",
                &format!("A!$C$1</definedName>{NAME_0}")
            )
        );

        let prefixed_name = NAME_0
            .replace("<definedName ", "<x:definedName ")
            .replace("</definedName>", "</x:definedName>");
        let prefixed = format!(
            concat!(
                r#"<x:workbook xmlns="urn:other" xmlns:x="{}"><x:sheets/><definedNames/>"#,
                r#"<x:definedNames><x:definedName name="_xlnm._FilterDatabase" localSheetId="0">"#,
                r#"A!$A$1</x:definedName></x:definedNames></x:workbook>"#
            ),
            MAIN
        );
        assert_eq!(
            filter_names(&prefixed, &[0], NAME_0),
            format!(
                r#"<x:workbook xmlns="urn:other" xmlns:x="{MAIN}"><x:sheets/><definedNames/><x:definedNames>{prefixed_name}</x:definedNames></x:workbook>"#
            )
        );
        let prefixed_without = format!(
            r#"<x:workbook xmlns="urn:other" xmlns:x="{MAIN}"><x:sheets/><definedNames/></x:workbook>"#
        );
        assert_eq!(
            filter_names(&prefixed_without, &[0], NAME_0),
            format!(
                r#"<x:workbook xmlns="urn:other" xmlns:x="{MAIN}"><x:sheets/><x:definedNames>{prefixed_name}</x:definedNames><definedNames/></x:workbook>"#
            )
        );

        let foreign_sheets = format!(
            r#"<workbook xmlns="{MAIN}" xmlns:foo="urn:x"><sheets/><functionGroups/><foo:sheets/><calcPr/></workbook>"#
        );
        assert_eq!(
            filter_names(&foreign_sheets, &[0], NAME_0),
            format!(
                r#"<workbook xmlns="{MAIN}" xmlns:foo="urn:x"><sheets/><functionGroups/><definedNames>{NAME_0}</definedNames><foo:sheets/><calcPr/></workbook>"#
            )
        );

        let foreign_before_references = format!(
            r#"<workbook xmlns="{MAIN}" xmlns:foo="urn:x"><sheets/><foo:sheets/><externalReferences/></workbook>"#
        );
        assert_eq!(
            filter_names(&foreign_before_references, &[0], NAME_0),
            format!(
                r#"<workbook xmlns="{MAIN}" xmlns:foo="urn:x"><sheets/><foo:sheets/><externalReferences/><definedNames>{NAME_0}</definedNames></workbook>"#
            )
        );

        let wrapped_references = format!(
            r#"<workbook xmlns="{MAIN}" xmlns:mc="urn:mc"><sheets/><mc:AlternateContent><mc:Choice><externalReferences/></mc:Choice></mc:AlternateContent><calcPr/></workbook>"#
        );
        assert_eq!(
            filter_names(&wrapped_references, &[0], NAME_0),
            format!(
                r#"<workbook xmlns="{MAIN}" xmlns:mc="urn:mc"><sheets/><mc:AlternateContent><mc:Choice><externalReferences/></mc:Choice></mc:AlternateContent><definedNames>{NAME_0}</definedNames><calcPr/></workbook>"#
            )
        );
        let wrapper_without_references = format!(
            r#"<workbook xmlns="{MAIN}" xmlns:mc="urn:mc"><sheets/><mc:AlternateContent><mc:Choice><calcPr/></mc:Choice></mc:AlternateContent><calcPr/></workbook>"#
        );
        assert_eq!(
            filter_names(&wrapper_without_references, &[0], NAME_0),
            format!(
                r#"<workbook xmlns="{MAIN}" xmlns:mc="urn:mc"><sheets/><definedNames>{NAME_0}</definedNames><mc:AlternateContent><mc:Choice><calcPr/></mc:Choice></mc:AlternateContent><calcPr/></workbook>"#
            )
        );

        // With nothing to insert the part is copied as it is, so only a real insertion is refused.
        let wrapper_on_both_sides = format!(
            r#"<workbook xmlns="{MAIN}" xmlns:mc="urn:mc"><sheets/><mc:AlternateContent><mc:Choice><externalReferences/><calcPr/></mc:Choice></mc:AlternateContent></workbook>"#
        );
        assert!(with_filter_names(&wrapper_on_both_sides, &[0], NAME_0).is_err());
        assert_eq!(
            filter_names(&wrapper_on_both_sides, &[0], ""),
            wrapper_on_both_sides
        );

        for refused in [
            format!(r#"<workbook xmlns="{MAIN}" xmlns:foo="urn:x"><foo:sheets/></workbook>"#),
            format!(
                r#"<workbook xmlns="{MAIN}"><sheets/><definedNames/><definedNames/></workbook>"#
            ),
            format!(
                r#"<workbook xmlns="{MAIN}" xmlns:mc="urn:mc"><sheets/><mc:AlternateContent><definedNames/></mc:AlternateContent></workbook>"#
            ),
            r#"<workbook xmlns="urn:other"><sheets/></workbook>"#.to_string(),
        ] {
            assert!(
                with_filter_names(&refused, &[0], NAME_0).is_err(),
                "{refused}"
            );
            assert!(with_filter_names(&refused, &[0], "").is_err(), "{refused}");
        }
    }

    #[test]
    fn the_new_name_goes_before_the_real_end_tag_whatever_the_list_holds() {
        for inside in [
            "<!-- </definedNames> -->",
            "<?pi </definedNames> ?>",
            "<![CDATA[ </definedNames> ]]>",
            "<!-- </definedNames> --> <![CDATA[</definedNames>]]> ",
        ] {
            let workbook = format!(
                r#"<workbook xmlns="{MAIN}"><sheets/><definedNames><definedName name="Keep">A!$C$1</definedName>{inside}</definedNames></workbook>"#
            );
            let written = filter_names(&workbook, &[0], NAME_0);
            assert_eq!(
                written,
                format!(
                    r#"<workbook xmlns="{MAIN}"><sheets/><definedNames><definedName name="Keep">A!$C$1</definedName>{inside}{NAME_0}</definedNames></workbook>"#
                )
            );
            let document = roxmltree::Document::parse(&written).unwrap();
            assert!(document.descendants().any(|node| {
                node.has_tag_name((MAIN, "definedName"))
                    && node.attribute("name") == Some(FILTER_DATABASE)
            }));
        }
    }

    #[test]
    fn the_package_gives_its_workbook_part_with_the_filter_names() {
        let dir = tempfile::tempdir().unwrap();
        let workbook = format!(r#"<workbook xmlns="{MAIN}"><sheets/></workbook>"#);
        let mut base = package(dir.path(), &[(WORKBOOK_PART, workbook.as_bytes())]);
        let written = base.workbook_with_filter_names(&[0], NAME_0).unwrap();
        assert!(String::from_utf8(written).unwrap().contains(NAME_0));
    }
}

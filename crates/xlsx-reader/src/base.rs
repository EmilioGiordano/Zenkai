use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, Write};
use std::ops::Range;
use std::path::Path;

use ironcalc::import::{PartEntries, relationship_part_name};

use crate::ReadError;
use crate::end_spaces::EndSpaces;
use crate::layout::{PartNames, StringScan, names_in_order, part_names_of};
use crate::limits;
use crate::links::MAX_RELATIONSHIPS_BYTES;
use crate::moved_links::MovedLinks;
use crate::package::{OtherSheet, read_entry, read_package};
use crate::shared_strings::{
    GuardRead, SHARED_STRINGS_PART, StringChanges, TakenItems, copy_changed,
};
use crate::sheet_list::{
    RenamedSheet, check_names_follow, check_workbook_follows, with_sheet_names,
    without_sheet_titles,
};
use crate::splice::{
    ReachingAnchor, Renamed, RowFormulas, RowSpan, SheetRenames, ViewEdit, cannot_splice,
    check_views, copy_other_sheet_with_views, copy_with_views, is_cannot_splice,
    names_renamed_sheet, splice_rows, tab_by_window,
};
use crate::stream::{Budgets, CHUNK_BYTES, CompressedMeter, Counted, read_part, read_part_to_peek};
use crate::styles_part::{
    STYLES_PART, StyleAppendix, StyleCounts, appended, style_counts, styles_text,
};

pub const CONTENT_TYPES_PART: &str = "[Content_Types].xml";
pub(crate) const WORKBOOK_RELS_PART: &str = "xl/_rels/workbook.xml.rels";
pub const WORKBOOK_PART: &str = "xl/workbook.xml";
// The hidden, sheet-scoped name in which Excel keeps the range of a sheet's AutoFilter.
pub const FILTER_DATABASE: &str = "_xlnm._FilterDatabase";
pub(crate) const MAIN_NAMESPACE: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

// The file on disk a save copies its unchanged parts from, read under the same caps as
// an open.
pub struct BasePackage {
    archive: zip::ZipArchive<Counted<BufReader<File>>>,
    meter: CompressedMeter,
    budgets: Budgets,
    entries: PartEntries,
    renamed: Vec<RenamedSheet>,
    pub(crate) renames: SheetRenames,
    // What `names_renamed_sheet` and `copy_renamed` may still expand.
    scan_left: u64,
}

// Each part is looked at and then copied, and what a file an open takes expands to fits
// MAX_TOTAL_BYTES.
const MAX_SCANNED_BYTES: u64 = 2 * limits::MAX_TOTAL_BYTES;

// A chart or dialog sheet holds little more than its views and page setup, and a macro sheet the
// few formulas written by hand. The tab of a longer one is not changed.
const MAX_OTHER_SHEET_BYTES: u64 = 4 * 1024 * 1024;

// Past `left` the part is not copied, and the save writes the whole file from the model.
struct Capped<'l, R> {
    inner: R,
    left: &'l mut u64,
}

impl<R: Read> Read for Capped<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        *self.left = self.left.checked_sub(read as u64).ok_or_else(|| {
            cannot_splice("the parts expand past what a save looks through for the sheets")
        })?;
        Ok(read)
    }
}

pub struct BaseFacts {
    pub worksheets: Vec<String>,
    pub other_sheets: Vec<OtherSheet>,
    // Chart sheets included, which are no worksheets.
    pub listed_sheets: usize,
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
pub(crate) fn spliced(text: &str, mut edits: Vec<(Range<usize>, String)>) -> Vec<u8> {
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

// Excel writes a calculation chain's root element within its first hundred bytes; a part
// whose root is not found this far in is not one.
const ROOT_PEEK_BYTES: u64 = 4096;
// The importer reads these by name, whatever relationship names them.
const DOCUMENT_PROPERTIES_PARTS: [&str; 2] = ["docProps/core.xml", "docProps/app.xml"];

const DUBLIN_CORE_TERMS: &str = "http://purl.org/dc/terms/";

// The part, in lowercase, a relationship of `source` names; None when it names none.
fn named_part(source: &str, relationship: &roxmltree::Node) -> Option<String> {
    relationship_part_name(
        source,
        relationship.attribute("Target")?,
        relationship.attribute("TargetMode"),
    )
    .map(|part| part.to_ascii_lowercase())
}

// The part, in lowercase, an entry name stands for once empty, `.` and `..` segments are
// applied, as a reader that resolves it would; None for one that climbs above the root.
fn entry_part(name: &str) -> Option<String> {
    relationship_part_name("", &format!("/{}", name.replace('\\', "/")), None)
        .map(|part| part.to_ascii_lowercase())
}

// The part, in lowercase, whose relationships `rels_part` holds: `xl/_rels/workbook.xml.rels`
// belongs to `xl/workbook.xml`, `_rels/.rels` to the package root.
fn relationships_source(rels_part: &str) -> String {
    let rels_part = rels_part.to_ascii_lowercase();
    match rels_part.rsplit_once("_rels/") {
        Some((folder, file)) => format!("{folder}{}", file.strip_suffix(".rels").unwrap_or(file)),
        None => rels_part,
    }
}

// A part that cannot be read is not known to be a calculation chain.
pub(crate) fn peeks_calc_chain<R: Read>(
    entry: R,
    meter: &CompressedMeter,
    part: &str,
    budgets: &Budgets,
) -> bool {
    match read_part_to_peek(entry.take(ROOT_PEEK_BYTES), meter, part, budgets) {
        Ok(bytes) => starts_calc_chain(&bytes),
        Err(error) => {
            tracing::warn!(part, %error, "a part cannot be read to tell whether it is a calculation chain");
            false
        }
    }
}

// Whether the bytes start, after the declaration and any comments, with a calcChain element.
fn starts_calc_chain(bytes: &[u8]) -> bool {
    let mut reader =
        quick_xml::Reader::from_reader(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes));
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(
                quick_xml::events::Event::Start(element) | quick_xml::events::Event::Empty(element),
            ) => {
                return element.local_name().as_ref() == b"calcChain";
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => return false,
            Ok(_) => buf.clear(),
        }
    }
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
pub(crate) fn tag_prefix(start_tag: &str) -> Option<&str> {
    let name = start_tag
        .trim_start_matches('<')
        .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .next()?;
    name.split_once(':').map(|(prefix, _)| prefix)
}

// The one element of the main namespace named `name`, whatever prefix it is bound to, as a
// child of `root`. One elsewhere, or a second, leaves no way to tell which a reader takes.
pub(crate) fn main_child<'a, 'input>(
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

// A defined name a save points somewhere else, found in the file by the name, the `sheetId`
// of the sheet it is local to and how many names like it come before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameFormula {
    pub name: String,
    pub sheet_id: Option<u32>,
    pub repeat: usize,
    // The formula, escaped as the text of its element.
    pub xml: String,
}

// Whether a save can give the names of a workbook part other formulas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamesPlace {
    Found,
    // Some name or sheet is where only the importer looks, as inside mc:AlternateContent.
    Uncertain,
}

pub(crate) fn names_place(document: &roxmltree::Document) -> NamesPlace {
    let all_listed = |list: &str, item: &str| {
        let listed = main_child(document, list).map(|list| {
            list.map_or(0, |list| {
                list.children()
                    .filter(|node| node.has_tag_name((MAIN_NAMESPACE, item)))
                    .count()
            })
        });
        // The importer takes an element of the name wherever it is.
        let read = document
            .descendants()
            .filter(|node| node.has_tag_name(item));
        listed.is_ok_and(|listed| listed == read.count())
    };
    match all_listed("sheets", "sheet") && all_listed("definedNames", "definedName") {
        true => NamesPlace::Found,
        false => NamesPlace::Uncertain,
    }
}

// `element` with `text` as all it holds. It is found by its tags: a CDATA section next to
// text makes nodes that do not say where they end.
fn with_text(element: &str, text: &str) -> Option<String> {
    let mut quote = None;
    let (open, _) = element.char_indices().find(|(_, c)| match quote {
        Some(opened) => {
            if opened == *c {
                quote = None;
            }
            false
        }
        None => {
            if matches!(c, '"' | '\'') {
                quote = Some(*c);
            }
            *c == '>'
        }
    })?;
    if let Some(start) = element[..open].strip_suffix('/') {
        let name = start[1..].split(|c: char| c.is_ascii_whitespace()).next()?;
        return Some(format!("{start}>{text}</{name}>"));
    }
    let close = element.rfind("</")?;
    Some(format!("{}{text}{}", &element[..=open], &element[close..]))
}

// The workbook part with the text of the names in `formulas` replaced and the rest of each
// element kept. A name the part does not hold refuses the whole.
fn with_name_formulas(text: &str, formulas: &[NameFormula]) -> Result<Vec<u8>, ReadError> {
    let document = roxmltree::Document::parse(text).map_err(unreadable)?;
    let sheets = main_child(&document, "sheets")?
        .ok_or_else(|| unreadable("the workbook part lists no sheets"))?;
    let sheet_ids: Vec<Option<u32>> = sheets
        .children()
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "sheet")))
        .map(|node| node.attribute("sheetId")?.trim().parse().ok())
        .collect();
    let mut wanted: HashMap<(&str, Option<u32>, usize), &str> = formulas
        .iter()
        .map(|name| {
            (
                (name.name.as_str(), name.sheet_id, name.repeat),
                name.xml.as_str(),
            )
        })
        .collect();
    let mut seen: HashMap<(&str, Option<u32>), usize> = HashMap::new();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let defined = main_child(&document, "definedNames")?;
    for node in defined
        .iter()
        .flat_map(|node| node.children())
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "definedName")))
    {
        let Some(name) = node.attribute("name") else {
            continue;
        };
        let sheet_id = match node.attribute("localSheetId") {
            None => None,
            Some(local) => {
                let sheet = local
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .and_then(|local| sheet_ids.get(local).copied().flatten());
                match sheet {
                    Some(id) => Some(id),
                    None => continue,
                }
            }
        };
        let repeat = seen.entry((name, sheet_id)).or_insert(0);
        let formula = wanted.remove(&(name, sheet_id, *repeat));
        *repeat += 1;
        let Some(formula) = formula else {
            continue;
        };
        let element = with_text(&text[node.range()], formula)
            .ok_or_else(|| unreadable("a defined name of the workbook part has no tags"))?;
        edits.push((node.range(), element));
    }
    // A save that writes everything leaves out the names of sheets it does not write, and a
    // filter that was removed took the name of its range along.
    let missing = wanted.keys().any(|(name, sheet_id, _)| {
        !name.eq_ignore_ascii_case(FILTER_DATABASE)
            && (sheet_id.is_none() || sheet_ids.contains(sheet_id))
    });
    if missing {
        return Err(unreadable(
            "the workbook part does not hold a name the workbook was read with",
        ));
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

// What the user keeps in the package for other programs, and pages and drawings of the web, whose
// markup the scan does not read.
fn holds_no_references(part: &str) -> bool {
    let part = part.trim_start_matches('/').to_ascii_lowercase();
    part.starts_with("customxml/")
        || [".svg", ".htm", ".html", ".mht"]
            .iter()
            .any(|extension| part.ends_with(extension))
}

// Of the parts that are no worksheets. What a pivot table keeps of its source names one sheet and
// can be long, and pictures hold no text.
pub fn may_read_several_sheets(part: &str) -> bool {
    let lower = part.trim_start_matches('/').to_ascii_lowercase();
    !holds_no_references(part)
        && !["xl/pivotcache/", "xl/pivottables/", "xl/media/"]
            .iter()
            .any(|folder| lower.starts_with(folder))
}

// Hands `write` the worksheet `part` naming the sheets as `renames` says.
fn with_renames<T>(
    mut part: impl Read,
    renames: &SheetRenames,
    rows: RowFormulas,
    write: impl FnOnce(&mut dyn Read) -> io::Result<T>,
) -> io::Result<T> {
    match renames.is_empty() {
        true => write(&mut part),
        false => write(&mut Renamed::new(part, renames, rows)),
    }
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
            entries: PartEntries::default(),
            renamed: Vec::new(),
            renames: SheetRenames::default(),
            scan_left: MAX_SCANNED_BYTES,
        })
    }

    // The worksheets, the workbook part and `copy_renamed` are written with these names from
    // now on.
    pub fn rename_sheets(&mut self, renamed: Vec<RenamedSheet>) {
        let names = renamed.iter().map(|sheet| (&*sheet.old, &*sheet.new));
        self.renames = SheetRenames::new(names);
        self.renamed = renamed;
    }

    // Whether `copy_renamed` writes the part otherwise than it is. An error `is_cannot_splice`
    // tells means the part may name a renamed sheet where no save can follow it.
    pub fn names_renamed_sheet(&mut self, part: &str, rows: RowFormulas) -> io::Result<bool> {
        let renames = std::mem::take(&mut self.renames);
        let named = self.names_any_sheet_of(&renames, part, rows);
        self.renames = renames;
        named
    }

    pub fn names_any_sheet_of(
        &mut self,
        renames: &SheetRenames,
        part: &str,
        rows: RowFormulas,
    ) -> io::Result<bool> {
        if renames.is_empty() || holds_no_references(part) {
            return Ok(false);
        }
        let entry = self.archive.by_name(part).map_err(io::Error::other)?;
        let mut guard = self.budgets.scan(entry, &self.meter, part);
        let part = Capped {
            inner: GuardRead(&mut guard),
            left: &mut self.scan_left,
        };
        names_renamed_sheet(part, renames, rows)
    }

    // The whole part, an error `is_cannot_splice` tells when it is longer than `limit`.
    pub(crate) fn read_up_to(&mut self, part: &str, limit: usize) -> io::Result<Vec<u8>> {
        let entry = self.archive.by_name(part).map_err(io::Error::other)?;
        let mut guard = self.budgets.scan(entry, &self.meter, part);
        let part = Capped {
            inner: GuardRead(&mut guard),
            left: &mut self.scan_left,
        };
        let mut read = Vec::new();
        part.take(limit as u64 + 1).read_to_end(&mut read)?;
        match read.len() > limit {
            true => Err(cannot_splice("a part too long to write again")),
            false => Ok(read),
        }
    }

    pub fn copy_renamed(
        &mut self,
        part: &str,
        rows: RowFormulas,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let entry = self.archive.by_name(part).map_err(io::Error::other)?;
        let mut guard = self.budgets.scan(entry, &self.meter, part);
        let part = Capped {
            inner: GuardRead(&mut guard),
            left: &mut self.scan_left,
        };
        let mut renamed = Renamed::new(part, &self.renames, rows);
        io::copy(&mut renamed, out)?;
        Ok(())
    }

    // As the archive declares it, which nothing may trust as a limit.
    pub fn declared_bytes(&mut self, part: &str) -> io::Result<u64> {
        let entry = self.archive.by_name(part).map_err(io::Error::other)?;
        Ok(entry.size())
    }

    // For a part a save writes otherwise: what cannot follow a renamed sheet in the file cannot in
    // what the save writes of it either.
    pub fn check_renamed(&mut self, part: &str, rows: RowFormulas) -> io::Result<()> {
        if self.renames.is_empty() || holds_no_references(part) {
            return Ok(());
        }
        self.copy_renamed(part, rows, &mut io::sink())
    }

    // Once `rewritten` holds the names as the model has them, which it leaves as they were when it
    // does not find their sheet.
    pub fn check_renamed_names(&mut self, rewritten: &HashMap<String, Vec<u8>>) -> io::Result<()> {
        if self.renames.is_empty() {
            return Ok(());
        }
        let (_, in_file) = self
            .text_of(WORKBOOK_PART, &HashMap::new())
            .map_err(io::Error::other)?;
        let (_, written) = self
            .text_of(WORKBOOK_PART, rewritten)
            .map_err(io::Error::other)?;
        check_names_follow(&in_file, &written, &self.renames)
    }

    // The workbook part of `rewritten`, or the one of the file, listing the sheets under their
    // new names. The formulas of the defined names are the caller's; here they only have to be
    // ones a save can follow.
    pub fn workbook_with_renamed_sheets(
        &mut self,
        rewritten: &HashMap<String, Vec<u8>>,
    ) -> io::Result<(String, Vec<u8>)> {
        let (_, in_file) = self
            .text_of(WORKBOOK_PART, &HashMap::new())
            .map_err(io::Error::other)?;
        check_workbook_follows(&in_file, &self.renames)?;
        let (name, text) = self
            .text_of(WORKBOOK_PART, rewritten)
            .map_err(io::Error::other)?;
        Ok((name, with_sheet_names(&text, &self.renamed)?.into_bytes()))
    }

    // The extended properties without the names of the sheets. None when they hold none.
    pub fn properties_without_sheet_titles(
        &mut self,
    ) -> Result<Option<(String, Vec<u8>)>, ReadError> {
        let name = self.entry_name(DOCUMENT_PROPERTIES_PARTS[1])?;
        if !self.part_names()?.contains(&name) {
            return Ok(None);
        }
        let text = self.read_text(&name)?;
        let text = without_sheet_titles(text.strip_prefix('\u{feff}').unwrap_or(&text));
        Ok(text.map_err(unreadable)?.map(|text| (name, text)))
    }

    // Whether the workbook names a folder of its own to read its relative links from.
    pub fn has_link_base(&mut self) -> Result<bool, ReadError> {
        let name = self.entry_name(DOCUMENT_PROPERTIES_PARTS[1])?;
        if !self.part_names()?.contains(&name) {
            return Ok(false);
        }
        let text = self.read_text(&name)?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let document = roxmltree::Document::parse(text).map_err(unreadable)?;
        let base = document
            .root_element()
            .children()
            .find(|node| node.tag_name().name() == "HyperlinkBase");
        Ok(base
            .and_then(|node| node.text())
            .is_some_and(|text| !text.trim().is_empty()))
    }

    // The relationships part `rels_part` of `rewritten`, or the one of the file, with its links
    // to files moved. None when none changes.
    pub fn relationships_with_moved_links(
        &mut self,
        rels_part: &str,
        links: &MovedLinks,
        rewritten: &HashMap<String, Vec<u8>>,
    ) -> Result<Option<(String, Vec<u8>)>, ReadError> {
        let (name, text) = self.text_of(rels_part, rewritten)?;
        let moved = links.relationships(&text).map_err(unreadable)?;
        Ok(moved.map(|bytes| (name, bytes)))
    }

    // The entry holding `part`, under whatever spelling the package keeps it.
    pub fn entry_name(&mut self, part: &str) -> Result<String, ReadError> {
        self.entries
            .entry_name(&mut self.archive, part)
            .map_err(ReadError::from)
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

    // The part under its fixed name in the package, as `rewritten` holds it or as it is.
    pub fn text_of(
        &mut self,
        part: &str,
        rewritten: &HashMap<String, Vec<u8>>,
    ) -> Result<(String, String), ReadError> {
        let name = self.entry_name(part)?;
        let text = match rewritten.get(&name) {
            Some(bytes) => String::from_utf8(bytes.clone()).map_err(unreadable)?,
            None => self.read_text(&name)?,
        };
        let text = text
            .strip_prefix('\u{feff}')
            .map_or(text.clone(), str::to_string);
        Ok((name, text))
    }

    // The core properties without the dates that say nothing, which Excel refuses the file
    // for. None when it holds no such date.
    pub fn core_without_empty_dates(&mut self) -> Result<Option<(String, Vec<u8>)>, ReadError> {
        let name = self.entry_name(DOCUMENT_PROPERTIES_PARTS[0])?;
        if !self.part_names()?.contains(&name) {
            return Ok(None);
        }
        let text = self.read_text(&name)?;
        let document = roxmltree::Document::parse(&text).map_err(unreadable)?;
        let empty: Vec<Range<usize>> = document
            .descendants()
            .filter(|node| {
                node.tag_name().namespace() == Some(DUBLIN_CORE_TERMS)
                    && ["created", "modified"].contains(&node.tag_name().name())
                    && node.text().is_none_or(|text| text.trim().is_empty())
            })
            .map(|node| node.range())
            .collect();
        if empty.is_empty() {
            return Ok(None);
        }
        Ok(Some((name, without_ranges(&text, empty))))
    }

    // A part a calcChain relationship names is left out only when it is a calculation chain
    // and nothing else needs it: a hostile file can point that relationship at any part.
    pub fn calc_chain(&mut self) -> Result<Option<CalcChain>, ReadError> {
        let rels_name = self.entry_name(WORKBOOK_RELS_PART)?;
        let rels_text = self.read_text(&rels_name)?;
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
        let targets: HashSet<String> = chains
            .iter()
            .filter_map(|node| named_part(WORKBOOK_PART, node))
            .collect();
        let mut needed: HashSet<String> = [
            CONTENT_TYPES_PART,
            WORKBOOK_PART,
            SHARED_STRINGS_PART,
            STYLES_PART,
        ]
        .into_iter()
        .chain(DOCUMENT_PROPERTIES_PARTS)
        .map(str::to_ascii_lowercase)
        .collect();
        needed.extend(
            others
                .iter()
                .filter_map(|node| named_part(WORKBOOK_PART, node)),
        );
        let candidates: Vec<(String, String)> = self
            .part_names()?
            .into_iter()
            .filter_map(|name| Some((entry_part(&name)?, name)))
            .filter(|(part, _)| {
                targets.contains(part) && !needed.contains(part) && !part.ends_with(".rels")
            })
            .collect();
        let mut dropped = Vec::new();
        let mut dropped_parts = HashSet::new();
        let named = match candidates.is_empty() {
            true => None,
            false => self.named_by_other_relationships(&rels_name)?,
        };
        for (part, name) in named.map_or(Vec::new(), |named| {
            candidates
                .into_iter()
                .filter(|(part, _)| !named.contains(part))
                .collect()
        }) {
            if self.is_calc_chain(&name)? {
                dropped.push(name);
                dropped_parts.insert(part);
            }
        }
        let workbook_rels = without_ranges(&rels_text, chains.iter().map(|n| n.range()).collect());
        let types_name = self.entry_name(CONTENT_TYPES_PART)?;
        let types_text = self.read_text(&types_name)?;
        let types = roxmltree::Document::parse(&types_text).map_err(unreadable)?;
        let overrides = types
            .descendants()
            .filter(|node| {
                node.has_tag_name("Override")
                    && node
                        .attribute("PartName")
                        .and_then(entry_part)
                        .is_some_and(|part| dropped_parts.contains(&part))
            })
            .map(|node| node.range())
            .collect();
        Ok(Some(CalcChain {
            rewritten: vec![
                (types_name, without_ranges(&types_text, overrides)),
                (rels_name, workbook_rels),
            ],
            dropped,
        }))
    }

    // The parts, in lowercase, the relationships of every part but the workbook, kept in the
    // entry `workbook_rels`, name. None when one of them is past the cap or cannot be read,
    // so what it names is not known; every chain part is then kept.
    fn named_by_other_relationships(
        &mut self,
        workbook_rels: &str,
    ) -> Result<Option<HashSet<String>>, ReadError> {
        let mut named = HashSet::new();
        for name in self.part_names()? {
            if !name.to_ascii_lowercase().ends_with(".rels") || name == workbook_rels {
                continue;
            }
            let entry = self.archive.by_name(&name).map_err(unreadable)?;
            if entry.size() > MAX_RELATIONSHIPS_BYTES as u64 {
                return Ok(None);
            }
            // The declared size may lie; one byte past the cap is enough to refuse the part.
            let capped = entry.take(MAX_RELATIONSHIPS_BYTES as u64 + 1);
            let bytes = match read_part(capped, &self.meter, &name, &self.budgets) {
                Ok(bytes) if bytes.len() <= MAX_RELATIONSHIPS_BYTES => bytes,
                Ok(_) => return Ok(None),
                Err(error) => {
                    tracing::warn!(part = %name, %error, "a relationships part cannot be read; the calculation chain is kept");
                    return Ok(None);
                }
            };
            let Some(document) = std::str::from_utf8(&bytes)
                .ok()
                .map(|text| text.strip_prefix('\u{feff}').unwrap_or(text))
                .and_then(|text| roxmltree::Document::parse(text).ok())
            else {
                tracing::warn!(part = %name, "a relationships part does not parse; the calculation chain is kept");
                return Ok(None);
            };
            let source = relationships_source(&name);
            named.extend(
                document
                    .descendants()
                    .filter(|node| node.has_tag_name("Relationship"))
                    .filter_map(|node| named_part(&source, &node)),
            );
        }
        Ok(Some(named))
    }

    fn is_calc_chain(&mut self, name: &str) -> Result<bool, ReadError> {
        let Ok(entry) = self.archive.by_name(name) else {
            return Ok(false);
        };
        Ok(peeks_calc_chain(entry, &self.meter, name, &self.budgets))
    }

    // The workbook part, of `rewritten` or of the file, with `formulas` as the ones of their names and, given `filters`, the
    // filter names of the sheets at its positions replaced by its elements, so a save follows
    // moved names and filters and copies the rest of the part.
    pub fn workbook_with_names(
        &mut self,
        formulas: &[NameFormula],
        filters: Option<(&[usize], &str)>,
        rewritten: &HashMap<String, Vec<u8>>,
    ) -> Result<Vec<u8>, ReadError> {
        let (_, mut text) = self.text_of(WORKBOOK_PART, rewritten)?;
        if !formulas.is_empty() {
            text = String::from_utf8(with_name_formulas(&text, formulas)?).map_err(unreadable)?;
        }
        match filters {
            Some((replaced, names)) => with_filter_names(&text, replaced, names),
            None => Ok(text.into_bytes()),
        }
    }

    pub fn relationships_keeping_ids(
        &mut self,
        rels_part: &str,
        keep_ids: &[String],
    ) -> Result<Vec<u8>, ReadError> {
        let text = self.read_text(rels_part)?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let document = roxmltree::Document::parse(text).map_err(unreadable)?;
        let mut matched = std::collections::HashSet::with_capacity(keep_ids.len());
        let mut removed = Vec::new();
        for node in document
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
        {
            if let Some(id) = node.attribute("Id")
                && keep_ids.iter().any(|wanted| wanted == id)
            {
                if !matched.insert(id) {
                    return Err(unreadable(
                        "a kept relationship appears twice in the sheet relationships part",
                    ));
                }
            } else {
                removed.push(node.range());
            }
        }
        if matched.len() != keep_ids.len() {
            return Err(unreadable(
                "a kept relationship is missing from the sheet relationships part",
            ));
        }
        Ok(without_ranges(text, removed))
    }

    // The shared strings part with its `changes`. The open checked the part can take them
    // (`SharedStrings::Aligned`). Nothing appended keeps the counts; `EndSpaces::Unmarked`
    // marks the texts Excel would trim.
    pub fn copy_shared_strings(
        &mut self,
        expected: usize,
        changes: StringChanges<'_>,
        spaces: EndSpaces,
        out: &mut impl Write,
    ) -> io::Result<TakenItems> {
        let name = self
            .entry_name(SHARED_STRINGS_PART)
            .map_err(io::Error::other)?;
        let entry = self.archive.by_name(&name).map_err(io::Error::other)?;
        let mut guard = self.budgets.stream(entry, &self.meter, &name);
        copy_changed(&mut guard, expected, changes, spaces, out)
    }

    // The styles part with the elements of `appendix` added to the lists they belong to, or the
    // one to add to a file without it.
    // `expected` is what the part held when it was read; a part that changed since, or
    // cannot take the elements, is refused.
    pub fn copy_styles(
        &mut self,
        expected: StyleCounts,
        appendix: &StyleAppendix,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let name = self.entry_name(STYLES_PART).map_err(io::Error::other)?;
        let text = styles_text(&mut self.archive, &name, &self.meter, &self.budgets)
            .map_err(io::Error::other)?;
        out.write_all(appended(&text, expected, appendix)?.as_bytes())
    }

    // The worksheet `part` as it is, with only its views changed.
    pub fn copy_with_views<W: Write>(
        &mut self,
        part: &str,
        views: &ViewEdit,
        out: &mut W,
    ) -> io::Result<()> {
        let entry = self.archive.by_name(part).map_err(io::Error::other)?;
        let mut guard = self.budgets.stream_worksheet(entry, &self.meter, part);
        with_renames(
            GuardRead(&mut guard),
            &self.renames,
            RowFormulas::OfTheModel,
            |part| copy_with_views(part, views, out),
        )
    }

    // `part`, a sheet the model does not hold, as it is, with only its views changed.
    pub fn copy_other_sheet_with_views<W: Write>(
        &mut self,
        part: &str,
        views: &ViewEdit,
        out: &mut W,
    ) -> io::Result<()> {
        let entry = self.archive.by_name(part).map_err(io::Error::other)?;
        let mut guard = self.budgets.stream(entry, &self.meter, part);
        let mut left = MAX_OTHER_SHEET_BYTES;
        let part = Capped {
            inner: GuardRead(&mut guard),
            left: &mut left,
        };
        with_renames(part, &self.renames, RowFormulas::OfThePart, |part| {
            copy_other_sheet_with_views(part, views, out)
        })
    }

    // The windows a sheet of any kind has a view for, by their places, and whether its tab is
    // selected there.
    pub fn tab_by_window(&mut self, part: &str) -> io::Result<BTreeMap<usize, bool>> {
        let entry = self.archive.by_name(part).map_err(io::Error::other)?;
        let mut guard = self.budgets.stream_worksheet(entry, &self.meter, part);
        tab_by_window(GuardRead(&mut guard))
    }

    // An error means `copy_with_views` cannot write the part.
    pub fn check_views(&mut self, part: &str, views: &ViewEdit) -> io::Result<()> {
        let entry = self.archive.by_name(part).map_err(io::Error::other)?;
        let mut guard = self.budgets.stream_worksheet(entry, &self.meter, part);
        with_renames(
            GuardRead(&mut guard),
            &self.renames,
            RowFormulas::OfTheModel,
            |part| check_views(part, views),
        )
    }

    // The worksheet `part` with its views changed, when that is given, and the rows of `spans` replaced
    // by what `write_span` writes and every other row copied byte for byte. An error means the part cannot be spliced
    // safely and has to be written whole.
    pub fn splice_rows<W: Write>(
        &mut self,
        part: &str,
        dimension: &str,
        views: Option<&ViewEdit>,
        spans: &[RowSpan],
        out: &mut W,
        write_span: impl FnMut(&RowSpan, &[ReachingAnchor], &mut W) -> io::Result<()>,
    ) -> io::Result<()> {
        let entry = self.archive.by_name(part).map_err(io::Error::other)?;
        let mut guard = self.budgets.stream_worksheet(entry, &self.meter, part);
        let spliced = with_renames(
            GuardRead(&mut guard),
            &self.renames,
            RowFormulas::OfTheModel,
            |part| splice_rows(part, out, dimension, views, spans, write_span),
        );
        // The checksum is compared at the end of the part, so what a damaged one holds is no
        // reason to refuse the copy until the rest was read.
        if spliced.as_ref().is_err_and(is_cannot_splice) {
            io::copy(&mut GuardRead(&mut guard), &mut io::sink())?;
        }
        spliced
    }

    // What a save relies on when it writes sheets into this file, read again because a
    // file can change on disk and keep its length and modification time.
    pub fn facts(&mut self) -> Result<BaseFacts, ReadError> {
        let package = read_package(&mut self.archive, &self.meter, &self.budgets)?;
        let styles_name = self.entry_name(STYLES_PART)?;
        Ok(BaseFacts {
            listed_sheets: package.sheet_names.len(),
            worksheets: package
                .worksheets
                .into_iter()
                .map(|part| part.path)
                .collect(),
            other_sheets: package.other_sheets,
            styles: style_counts(&mut self.archive, &styles_name, &self.meter, &self.budgets)?,
        })
    }

    // The items of the shared strings part, when a save could append to it.
    pub fn shared_string_count(&mut self) -> Result<Option<usize>, ReadError> {
        let name = self.entry_name(SHARED_STRINGS_PART)?;
        let entry = self.archive.by_name(&name).map_err(unreadable)?;
        let mut guard = self.budgets.stream(entry, &self.meter, &name);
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

    pub fn all_known_parts(
        &mut self,
        names: &[String],
        rewritten: &HashMap<String, Vec<u8>>,
    ) -> Result<HashSet<String>, ReadError> {
        let mut known: HashSet<String> = names
            .iter()
            .chain(rewritten.keys())
            .filter_map(|name| entry_part(name))
            .collect();
        let (_, types_text) = self.text_of(CONTENT_TYPES_PART, rewritten)?;
        let types = roxmltree::Document::parse(&types_text).map_err(unreadable)?;
        known.extend(
            types
                .descendants()
                .filter(|node| node.has_tag_name("Override"))
                .filter_map(|node| node.attribute("PartName").and_then(entry_part)),
        );
        let rels_names: Vec<String> = rewritten
            .keys()
            .chain(names.iter())
            .filter(|name| name.to_ascii_lowercase().ends_with(".rels"))
            .cloned()
            .collect();
        let mut seen_rels = HashSet::new();
        for rels_name in rels_names {
            if !seen_rels.insert(rels_name.to_ascii_lowercase()) {
                continue;
            }
            let text = match rewritten.get(&rels_name) {
                Some(bytes) => String::from_utf8(bytes.clone()).map_err(unreadable)?,
                None => {
                    let entry = self.archive.by_name(&rels_name).map_err(unreadable)?;
                    if entry.size() > MAX_RELATIONSHIPS_BYTES as u64 {
                        return Err(unreadable(format!("{rels_name} is too large to read")));
                    }
                    let capped = entry.take(MAX_RELATIONSHIPS_BYTES as u64 + 1);
                    let bytes = read_part(capped, &self.meter, &rels_name, &self.budgets)?;
                    if bytes.len() > MAX_RELATIONSHIPS_BYTES {
                        return Err(unreadable(format!("{rels_name} is too large to read")));
                    }
                    String::from_utf8(bytes).map_err(unreadable)?
                }
            };
            let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
            let document = roxmltree::Document::parse(text).map_err(unreadable)?;
            let source = relationships_source(&rels_name);
            known.extend(
                document
                    .descendants()
                    .filter(|node| node.has_tag_name("Relationship"))
                    .filter_map(|node| named_part(&source, &node)),
            );
        }
        Ok(known)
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

    const CHAIN: &[u8] =
        br#"<?xml version="1.0"?><!-- c --><calcChain xmlns="m"><c r="A1" i="1"/></calcChain>"#;
    const CHAIN_PART: &str = "xl/calcChain.xml";

    #[test]
    fn the_calc_chain_is_cut_out_of_the_package_parts() {
        let dir = tempfile::tempdir().unwrap();
        let mut base = package(
            dir.path(),
            &[
                (CONTENT_TYPES_PART, TYPES.as_bytes()),
                (WORKBOOK_RELS_PART, RELS.as_bytes()),
                (CHAIN_PART, CHAIN),
            ],
        );
        let chain = base.calc_chain().unwrap().unwrap();
        assert_eq!(chain.dropped, [CHAIN_PART]);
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
            [CONTENT_TYPES_PART, WORKBOOK_RELS_PART, CHAIN_PART]
        );
    }

    // What the chain relationship names, and the entry that holds it, with a calculation
    // chain's bytes unless the package already holds the part.
    fn chain_package(
        dir: &Path,
        target: &str,
        entry: &str,
        extra: &[(&str, &[u8])],
    ) -> BasePackage {
        let rels = RELS.replace("calcChain.xml", target);
        let types = TYPES.replace("/xl/calcChain.xml", &format!("/{entry}"));
        let mut entries: Vec<(&str, &[u8])> = vec![
            (CONTENT_TYPES_PART, types.as_bytes()),
            (WORKBOOK_RELS_PART, rels.as_bytes()),
        ];
        if !entries
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(entry))
        {
            entries.push((entry, CHAIN));
        }
        entries.extend_from_slice(extra);
        package(dir, &entries)
    }

    fn only_the_relationship_goes(base: &mut BasePackage, entry: &str, case: &str) {
        let chain = base.calc_chain().unwrap().unwrap();
        assert!(chain.dropped.is_empty(), "{case}: {:?}", chain.dropped);
        assert!(
            String::from_utf8(chain.rewritten[0].1.clone())
                .unwrap()
                .contains(&format!(r#"<Override PartName="/{entry}""#)),
            "{case}"
        );
        assert!(
            !String::from_utf8(chain.rewritten[1].1.clone())
                .unwrap()
                .contains("calcChain"),
            "{case}"
        );
    }

    // A hostile file can point its calcChain relationship at any part, even one holding a
    // calculation chain's bytes.
    #[test]
    fn a_chain_naming_a_part_something_else_needs_loses_only_its_relationship() {
        let sheet_rels: &[u8] = br#"<Relationships xmlns="r"><Relationship Id="rId1" Type="x/comments" Target="../comments1.xml"/><Relationship Id="rId2" Type="x/table" Target="/xl/tables/table1.xml"/></Relationships>"#;
        for (target, entry) in [
            ("sharedStrings.xml", "xl/sharedStrings.xml"),
            ("/XL/Styles.xml", "xl/styles.xml"),
            ("worksheets/sheet1.xml", "xl/worksheets/sheet1.xml"),
            ("comments1.xml", "xl/comments1.xml"),
            ("a/../comments1.xml", "xl/a/../comments1.xml"),
            ("/xl//tables/table1.xml", "xl//tables/table1.xml"),
            ("../docProps/core.xml", "docProps/core.xml"),
            ("/docProps/app.xml", "docProps/./app.xml"),
            ("/[Content_Types].xml", "[Content_Types].xml"),
            ("_rels/workbook.xml.rels", "xl/_rels/workbook.xml.rels"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut base = chain_package(
                dir.path(),
                target,
                entry,
                &[("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels)],
            );
            only_the_relationship_goes(&mut base, entry, target);
        }
    }

    #[test]
    fn a_part_that_is_not_a_calc_chain_is_kept() {
        for body in [
            &br#"<extra xmlns="m"/>"#[..],
            br#"<calcChainX/>"#,
            b"",
            b"\xff\xfe<",
            &[b' '; ROOT_PEEK_BYTES as usize + 16],
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut base = package(
                dir.path(),
                &[
                    (
                        CONTENT_TYPES_PART,
                        TYPES.replace("calcChain", "extra").as_bytes(),
                    ),
                    (
                        WORKBOOK_RELS_PART,
                        RELS.replace("calcChain.xml", "extra.xml").as_bytes(),
                    ),
                    ("xl/extra.xml", body),
                ],
            );
            only_the_relationship_goes(&mut base, "xl/extra.xml", &String::from_utf8_lossy(body));
        }
    }

    #[test]
    fn a_relationships_part_past_the_cap_or_unreadable_keeps_the_chain() {
        let oversized = vec![b' '; MAX_RELATIONSHIPS_BYTES + 1];
        for rels in [&b"<Relationships"[..], b"\xff\xfe", &oversized] {
            let dir = tempfile::tempdir().unwrap();
            let mut base = chain_package(
                dir.path(),
                "calcChain.xml",
                CHAIN_PART,
                &[("xl/worksheets/_rels/sheet1.xml.rels", rels)],
            );
            only_the_relationship_goes(&mut base, CHAIN_PART, &rels.len().to_string());
        }
    }

    #[test]
    fn entry_names_and_relationships_resolve_as_a_reader_resolves_them() {
        assert_eq!(
            entry_part("xl/a/../Comments1.xml").unwrap(),
            "xl/comments1.xml"
        );
        assert_eq!(
            entry_part("xl//./tables\\table1.xml").unwrap(),
            "xl/tables/table1.xml"
        );
        assert_eq!(entry_part("../x.xml"), None);
        assert_eq!(
            relationships_source("xl/worksheets/_rels/sheet1.xml.rels"),
            "xl/worksheets/sheet1.xml"
        );
        assert_eq!(relationships_source("_rels/.rels"), "");
        assert_eq!(
            relationships_source("XL/_RELS/Workbook.xml.rels"),
            "xl/workbook.xml"
        );
        assert!(starts_calc_chain(CHAIN));
        assert!(starts_calc_chain(
            b"\xEF\xBB\xBF<x:calcChain xmlns:x=\"m\"/>"
        ));
        assert!(!starts_calc_chain(b"<sst/><calcChain/>"));
        assert!(!starts_calc_chain(b"<calcCh"));
    }

    // The chain leaves under the entry name the package keeps, and its content type under
    // whatever spelling names the same part.
    #[test]
    fn a_calc_chain_spelled_another_way_is_cut_with_its_content_type() {
        let dir = tempfile::tempdir().unwrap();
        let mut base = package(
            dir.path(),
            &[
                (CONTENT_TYPES_PART, TYPES.as_bytes()),
                (WORKBOOK_RELS_PART, RELS.as_bytes()),
                ("xl//calcChain.xml", b"<calcChain/>"),
            ],
        );
        let chain = base.calc_chain().unwrap().unwrap();
        assert_eq!(chain.dropped, ["xl//calcChain.xml"]);
        assert_eq!(
            String::from_utf8(chain.rewritten[0].1.clone()).unwrap(),
            r#"<Types xmlns="t"><Default Extension="xml" ContentType="a"/><Override PartName="/xl/workbook.xml" ContentType="w"/></Types>"#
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
        let changes = StringChanges {
            replaced: &[],
            appended: b"<si><t>b</t></si>",
        };
        base.copy_shared_strings(1, changes, EndSpaces::Marked, &mut out)
            .unwrap();
        assert_eq!(base.shared_string_count().unwrap(), Some(1));
        assert!(
            base.copy_shared_strings(
                2,
                StringChanges::default(),
                EndSpaces::Marked,
                &mut Vec::new()
            )
            .is_err()
        );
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

    fn name_formula(name: &str, sheet_id: Option<u32>, repeat: usize) -> NameFormula {
        NameFormula {
            name: name.to_string(),
            sheet_id,
            repeat,
            xml: "A!$B$9&amp;1".to_string(),
        }
    }

    // The sheet ids are not the positions, as after a sheet was deleted in Excel.
    #[test]
    fn only_the_text_of_the_names_given_changes() {
        let part = |local: &str, global: &str| {
            format!(
                r#"<x:workbook xmlns:x="{MAIN}"><x:sheets><x:sheet name="A" sheetId="7"/><x:sheet name="B" sheetId="2"/></x:sheets><x:definedNames><x:definedName name="N" localSheetId="0">A!$A$1</x:definedName><x:definedName name="N" localSheetId="1" hidden="1" comment="c">{local}</x:definedName><x:definedName name="N">{global}</x:definedName></x:definedNames></x:workbook>"#
            )
        };
        let before = part("B!$A$1&amp;2", "A!$C$1");
        let replaced = |formulas: &[NameFormula]| {
            String::from_utf8(with_name_formulas(&before, formulas).unwrap()).unwrap()
        };
        assert_eq!(
            replaced(&[name_formula("N", Some(2), 0)]),
            part("A!$B$9&amp;1", "A!$C$1")
        );
        assert_eq!(
            replaced(&[name_formula("N", None, 0)]),
            part("B!$A$1&amp;2", "A!$B$9&amp;1")
        );
        // The name of a sheet the part does not list was left out of it.
        assert_eq!(replaced(&[name_formula("N", Some(9), 0)]), before);
        assert_eq!(
            replaced(&[name_formula(FILTER_DATABASE, Some(7), 0)]),
            before
        );
        for missing in [
            name_formula("M", None, 0),
            name_formula("N", None, 1),
            name_formula("M", Some(7), 0),
        ] {
            assert!(with_name_formulas(&before, &[missing]).is_err());
        }
    }

    #[test]
    fn the_formula_takes_the_place_of_all_a_name_holds() {
        let name = |element: &str| {
            format!(
                r#"<workbook xmlns="{MAIN}"><sheets><sheet name="A" sheetId="1"/></sheets><definedNames>{element}</definedNames></workbook>"#
            )
        };
        for (before, after) in [
            (
                r#"<definedName name="N">A!<![CDATA[$A$1]]>:$B$2</definedName>"#,
                r#"<definedName name="N">A!$B$9&amp;1</definedName>"#,
            ),
            (
                r#"<definedName name="N" comment="a > b"><![CDATA[A!$A$1</definedName>]]><!-- x --></definedName >"#,
                r#"<definedName name="N" comment="a > b">A!$B$9&amp;1</definedName >"#,
            ),
            (
                r#"<definedName comment='>"' name="N" />"#,
                r#"<definedName comment='>"' name="N" >A!$B$9&amp;1</definedName>"#,
            ),
            (
                r#"<definedName name="N"></definedName>"#,
                r#"<definedName name="N">A!$B$9&amp;1</definedName>"#,
            ),
        ] {
            let written = with_name_formulas(&name(before), &[name_formula("N", None, 0)]);
            assert_eq!(String::from_utf8(written.unwrap()).unwrap(), name(after));
        }
    }

    #[test]
    fn names_a_save_cannot_point_elsewhere_are_told_apart() {
        let place = |names: &str| {
            let part = format!(
                r#"<workbook xmlns="{MAIN}" xmlns:mc="mc"><sheets><sheet name="A" sheetId="1"/></sheets>{names}</workbook>"#
            );
            names_place(&roxmltree::Document::parse(&part).unwrap())
        };
        let names = r#"<definedNames><definedName name="N">A!$A$1</definedName></definedNames>"#;
        assert_eq!(place(""), NamesPlace::Found);
        assert_eq!(place(names), NamesPlace::Found);
        assert_eq!(
            place(&format!("<mc:Choice>{names}</mc:Choice>")),
            NamesPlace::Uncertain
        );
        assert_eq!(
            place(&format!("{names}<mc:Choice>{names}</mc:Choice>")),
            NamesPlace::Uncertain
        );
    }

    #[test]
    fn a_part_counts_once_as_another_sheet_and_never_when_it_is_a_worksheet() {
        let dir = tempfile::tempdir().unwrap();
        let kinds = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let sheets: String = (1..=5)
            .map(|id| format!(r#"<sheet name="S{id}" sheetId="{id}" r:id="rId{id}"/>"#))
            .collect();
        let workbook = format!(
            r#"<workbook xmlns="{MAIN}" xmlns:r="{kinds}"><sheets>{sheets}</sheets></workbook>"#
        );
        let targets = [
            ("chartsheet", "worksheets/sheet1.xml"),
            ("worksheet", "worksheets/sheet1.xml"),
            ("chartsheet", "chartsheets/sheet1.xml"),
            ("dialogsheet", "chartsheets/sheet1.xml"),
            ("xlMacrosheet", "macrosheets/sheet1.xml"),
        ];
        let relationships: String = targets
            .iter()
            .zip(1..)
            .map(|((kind, target), id)| {
                format!(r#"<Relationship Id="rId{id}" Type="{kinds}/{kind}" Target="{target}"/>"#)
            })
            .collect();
        let relationships = format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{relationships}</Relationships>"#
        );
        let styles = format!(r#"<styleSheet xmlns="{MAIN}"/>"#);
        let mut base = package(
            dir.path(),
            &[
                (WORKBOOK_PART, workbook.as_bytes()),
                (WORKBOOK_RELS_PART, relationships.as_bytes()),
                (STYLES_PART, styles.as_bytes()),
                ("xl/worksheets/sheet1.xml", b"<worksheet/>"),
                ("xl/chartsheets/sheet1.xml", b"<chartsheet/>"),
                ("xl/macrosheets/sheet1.xml", b"<macrosheet/>"),
            ],
        );
        let facts = base.facts().unwrap();
        assert_eq!(facts.worksheets, ["xl/worksheets/sheet1.xml"]);
        let found = facts.other_sheets.iter();
        let found: Vec<_> = found
            .map(|sheet| (sheet.sheet_id, sheet.part.as_str()))
            .collect();
        let (chart, macros) = ("xl/chartsheets/sheet1.xml", "xl/macrosheets/sheet1.xml");
        assert_eq!(found, [(3, chart), (5, macros)]);
    }

    #[test]
    fn a_chart_sheet_larger_than_any_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let sheet = |filler: usize| {
            let filler = " ".repeat(filler);
            format!(
                r#"<chartsheet xmlns="{MAIN}"><sheetViews><sheetView workbookViewId="0"/></sheetViews>{filler}</chartsheet>"#
            )
        };
        let room = MAX_OTHER_SHEET_BYTES as usize - sheet(0).len();
        let part = "xl/chartsheets/sheet1.xml";
        for (filler, fits) in [(room, true), (room + 1, false)] {
            let mut base = package(dir.path(), &[(part, sheet(filler).as_bytes())]);
            let copied =
                base.copy_other_sheet_with_views(part, &ViewEdit::default(), &mut io::sink());
            assert_eq!(copied.is_ok(), fits);
            assert!(copied.is_ok() || is_cannot_splice(&copied.unwrap_err()));
        }
    }

    #[test]
    fn what_a_rename_looks_through_is_charged_to_one_total() {
        const _: () = assert!(MAX_SCANNED_BYTES == 16 * 1024 * 1024 * 1024);
        let dir = tempfile::tempdir().unwrap();
        let words: String = (0..100_000).map(|number| format!("{number} ")).collect();
        let prose = format!("<a><t>{words}</t></a>");
        let chart = format!("<a><t>{words}</t><f>Data!A1</f></a>");
        let parts = [
            ("xl/a.xml", prose.as_bytes()),
            ("xl/b.xml", chart.as_bytes()),
        ];
        let whole = chart.len() as u64;
        for left in [whole, whole - 1] {
            let mut base = package(dir.path(), &parts);
            base.rename_sheets(vec![RenamedSheet {
                sheet_id: 1,
                old: "Data".to_string(),
                new: "New".to_string(),
            }]);
            let rows = RowFormulas::OfThePart;
            assert!(!base.names_renamed_sheet("xl/a.xml", rows).unwrap());
            assert_eq!(base.scan_left, MAX_SCANNED_BYTES - prose.len() as u64);
            assert!(base.names_renamed_sheet("xl/b.xml", rows).unwrap());
            base.scan_left = left;
            let mut copy = Vec::new();
            let copied = base.copy_renamed("xl/b.xml", rows, &mut copy);
            if left == whole {
                copied.unwrap();
                assert_eq!(copy, chart.replace("Data", "New").as_bytes());
            } else {
                assert!(is_cannot_splice(&copied.unwrap_err()));
            }
        }
    }

    #[test]
    fn a_part_is_read_whole_up_to_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let chart: &[u8] = b"<a>chart</a>";
        let mut base = package(dir.path(), &[("xl/a.xml", chart)]);
        assert_eq!(base.read_up_to("xl/a.xml", chart.len()).unwrap(), chart);
        let refused = base.read_up_to("xl/a.xml", chart.len() - 1);
        assert!(is_cannot_splice(&refused.unwrap_err()));
    }

    #[test]
    fn the_package_gives_its_workbook_part_with_the_filter_names() {
        let dir = tempfile::tempdir().unwrap();
        let workbook = format!(r#"<workbook xmlns="{MAIN}"><sheets/></workbook>"#);
        let mut base = package(dir.path(), &[(WORKBOOK_PART, workbook.as_bytes())]);
        let written = base
            .workbook_with_names(&[], Some((&[0], NAME_0)), &HashMap::new())
            .unwrap();
        assert!(String::from_utf8(written).unwrap().contains(NAME_0));
    }

    #[test]
    fn relationships_keeping_ids_drops_only_unlisted_entries_and_checks_presence() {
        let dir = tempfile::tempdir().unwrap();
        let sheet_rels = "xl/worksheets/_rels/sheet1.xml.rels";
        let xml = r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="x/table" Target="../tables/table1.xml"/><Relationship Id="rId2" Type="x/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
        let mut base = package(dir.path(), &[(sheet_rels, xml.as_bytes())]);
        let kept = base
            .relationships_keeping_ids(sheet_rels, &["rId1".to_string()])
            .unwrap();
        assert_eq!(
            String::from_utf8(kept).unwrap(),
            r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="x/table" Target="../tables/table1.xml"/></Relationships>"#
        );
        assert!(
            base.relationships_keeping_ids(sheet_rels, &["rId9".to_string()])
                .is_err()
        );
    }
}

use std::collections::HashMap;
use std::io::{Cursor, Read, Seek, Write};
use std::num::NonZeroU64;

use ironcalc::base::expressions::parser::DefinedNameS;
use ironcalc::base::expressions::utils::decode_formula_escapes;
use ironcalc::import::{PartEntries, RichErrors, relationship_part_name, relationships_part};

use crate::ReadError;
use crate::base::{NamesPlace, WORKBOOK_PART, WORKBOOK_RELS_PART, names_place};
use crate::limits::describe_bytes;
use crate::shapes::SheetNames;
use crate::skipped_part;
use crate::stream::{Budgets, CompressedMeter, read_part, read_part_to_peek};
use crate::styles_part::STYLES_PART;

// Excel writes about 150 bytes per sheet in workbook.xml and 200 in its rels, so the
// 20,000 entries the archive allows fit in 4 MB; 8 MB leaves room for defined names and
// keeps each DOM near 128 MB at the importer's sixteen times.
pub(crate) const PEEK_CAP_BYTES: u64 = 8 * 1024 * 1024;

// Excel's limit, which it never writes past. Every error a formula caches holds its sheet's
// name, so a longer one would multiply by the cells before the budget could charge them.
const MAX_SHEET_NAME_CHARS: usize = 31;

// The worksheets the importer loads, with how many sheets load each: by archive entry, which
// the cells are charged by, and by the part each relationship resolves to, which the sheet's
// own relationships follow from. Two spellings of one entry are one entry and two parts.
// Beside them, every theme part the workbook relationships name, any of which the importer
// may take.
#[derive(Default)]
pub(crate) struct ImporterSheets {
    pub(crate) by_entry: HashMap<String, NonZeroU64>,
    pub(crate) by_part: HashMap<String, NonZeroU64>,
    pub(crate) themes: Vec<String>,
}

impl ImporterSheets {
    fn add(&mut self, entry: String, part: &str) {
        let one_more = |loads: &mut NonZeroU64| *loads = loads.saturating_add(1);
        for (loads, name) in [
            (&mut self.by_entry, entry),
            (&mut self.by_part, part.to_string()),
        ] {
            loads
                .entry(name)
                .and_modify(one_more)
                .or_insert(NonZeroU64::MIN);
        }
    }
}

pub(crate) struct WorksheetPart {
    pub(crate) name: String,
    pub(crate) path: String,
}

// Which sheets can name a shared string. The model has no macro or dialog sheets, so it does
// not know which strings theirs are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextUsers {
    Worksheets,
    OtherSheetsToo,
}

// A chart sheet, a macro sheet or a dialog sheet, which the model does not hold.
pub struct OtherSheet {
    pub sheet_id: u32,
    pub part: String,
}

// What sheet parsing needs from workbook.xml, built the way IronCalc's importer builds it:
// every <sheet> (chart sheets included) names a formula target, and defined names carry
// their raw formulas, scoped by sheet position.
pub(crate) struct Package {
    pub(crate) sheet_names: Vec<String>,
    pub(crate) hidden: Vec<bool>,
    pub(crate) defined_names: Vec<DefinedNameS>,
    pub(crate) names_place: NamesPlace,
    pub(crate) worksheets: Vec<WorksheetPart>,
    pub(crate) other_sheets: Vec<OtherSheet>,
    pub(crate) shared_strings: Option<String>,
    pub(crate) text_users: TextUsers,
    pub(crate) importer_sheets: ImporterSheets,
    // Only an open reads them, after the rest.
    pub(crate) rich_errors: Option<RichErrors>,
}

impl Package {
    // Without its theme part the importer takes the default theme, and without a sheet's
    // relationships it drops the comments and tables, both with no error.
    pub(crate) fn check_no_part_is_skipped(&self) -> Result<(), ReadError> {
        let sheets = self.worksheets.iter().map(|sheet| &sheet.path);
        match self
            .importer_sheets
            .themes
            .iter()
            .chain(sheets)
            .find(|part| skipped_part(part))
        {
            Some(part) => Err(ReadError::Unsupported(format!(
                "{part} is in a folder this reader skips"
            ))),
            None => Ok(()),
        }
    }

    pub(crate) fn names_of(&self, position: usize) -> SheetNames<'_> {
        SheetNames {
            sheet: &self.worksheets[position].name,
            sheets: &self.sheet_names,
            defined_names: &self.defined_names,
            rich_errors: self.rich_errors.as_ref(),
        }
    }
}

struct SheetEntry {
    name: String,
    sheet_id: u32,
    rel_id: String,
    hidden: bool,
}

fn unreadable(error: impl ToString) -> ReadError {
    ReadError::Unreadable(error.to_string())
}

fn check_sheet_name(name: &str) -> Result<(), ReadError> {
    if name.chars().nth(MAX_SHEET_NAME_CHARS).is_some() {
        return Err(unreadable(format!(
            "a sheet name is longer than {MAX_SHEET_NAME_CHARS} characters"
        )));
    }
    Ok(())
}

pub(crate) fn read_entry(
    entry: zip::read::ZipFile<'_>,
    meter: &CompressedMeter,
    budgets: &Budgets,
) -> Result<Vec<u8>, ReadError> {
    let name = entry.name().to_string();
    read_part(entry, meter, &name, budgets)
}

fn read_text<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    meter: &CompressedMeter,
    budgets: &Budgets,
) -> Result<String, ReadError> {
    let entry = archive.by_name(name).map_err(unreadable)?;
    String::from_utf8(read_entry(entry, meter, budgets)?).map_err(unreadable)
}

pub(crate) fn read_package<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    meter: &CompressedMeter,
    budgets: &Budgets,
) -> Result<Package, ReadError> {
    let mut entries = PartEntries::default();
    let workbook_name = entries.entry_name(archive, WORKBOOK_PART)?;
    let workbook = read_text(archive, &workbook_name, meter, budgets)?;
    let workbook = roxmltree::Document::parse(&workbook).map_err(unreadable)?;
    let names_place = names_place(&workbook);
    let mut sheets = Vec::new();
    for node in workbook.descendants().filter(|n| n.has_tag_name("sheet")) {
        let attribute = |name| {
            node.attribute(name)
                .ok_or_else(|| unreadable("a sheet misses an attribute"))
        };
        let name = attribute("name")?;
        check_sheet_name(name)?;
        sheets.push(SheetEntry {
            name: name.to_string(),
            hidden: matches!(node.attribute("state"), Some("hidden" | "veryHidden")),
            sheet_id: attribute("sheetId")?.parse::<u32>().map_err(unreadable)?,
            rel_id: node
                .attribute((
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                    "id",
                ))
                .ok_or_else(|| unreadable("a sheet misses its relationship"))?
                .to_string(),
        });
    }
    let mut first_position: HashMap<u32, usize> = HashMap::new();
    for (position, sheet) in sheets.iter().enumerate() {
        first_position.entry(sheet.sheet_id).or_insert(position);
    }
    let mut defined_names = Vec::new();
    for node in workbook
        .descendants()
        .filter(|n| n.has_tag_name("definedName"))
    {
        let name = node
            .attribute("name")
            .ok_or_else(|| unreadable("a defined name has no name"))?;
        let scope = match node.attribute("localSheetId") {
            Some(local) => {
                let index = local.parse::<usize>().map_err(unreadable)?;
                let sheet_id = sheets
                    .get(index)
                    .ok_or_else(|| unreadable("a defined name points past the last sheet"))?
                    .sheet_id;
                first_position
                    .get(&sheet_id)
                    .and_then(|position| u32::try_from(*position).ok())
            }
            None => None,
        };
        defined_names.push((
            name.to_string(),
            scope,
            // A comment inside the element splits its text in several nodes.
            decode_formula_escapes(
                node.children()
                    .filter(|child| child.is_text())
                    .filter_map(|text| text.text())
                    .collect::<String>()
                    .trim_end(),
            ),
        ));
    }

    let rels_name = entries.entry_name(archive, &relationships_part(WORKBOOK_PART))?;
    let rels = read_text(archive, &rels_name, meter, budgets)?;
    let rels = roxmltree::Document::parse(&rels).map_err(unreadable)?;
    let mut targets = HashMap::new();
    for node in rels
        .descendants()
        .filter(|n| n.has_tag_name("Relationship"))
    {
        let attribute = |name| {
            node.attribute(name)
                .ok_or_else(|| unreadable("a relationship misses an attribute"))
        };
        // Resolved by the importer's own function, so both read the same part.
        let part = relationship_part_name(
            WORKBOOK_PART,
            attribute("Target")?,
            node.attribute("TargetMode"),
        );
        targets.insert(attribute("Id")?, (attribute("Type")?, part));
    }
    // Named by the entry the archive holds, as written, so the parts read, replaced and
    // saved are the package's own.
    let mut entry_of = |part: &Option<String>| -> Result<String, ReadError> {
        let part = part
            .as_deref()
            .ok_or_else(|| unreadable("a relationship does not name a part of the package"))?;
        entries.entry_name(archive, part).map_err(ReadError::from)
    };
    let mut worksheets: Vec<WorksheetPart> = Vec::new();
    let mut other_sheets = Vec::new();
    let mut other_parts = std::collections::HashSet::new();
    let mut importer_sheets = ImporterSheets {
        themes: theme_parts(targets.values()),
        ..ImporterSheets::default()
    };
    let mut seen_paths = std::collections::HashSet::new();
    let mut text_users = TextUsers::Worksheets;
    for sheet in &sheets {
        let (kind, part) = targets
            .get(sheet.rel_id.as_str())
            .ok_or_else(|| unreadable("a sheet has no relationship"))?;
        if !kind.ends_with("worksheet") {
            if !kind.ends_with("chartsheet") {
                text_users = TextUsers::OtherSheetsToo;
            }
            match entry_of(part) {
                Ok(part) if other_parts.insert(part.clone()) => other_sheets.push(OtherSheet {
                    sheet_id: sheet.sheet_id,
                    part,
                }),
                Ok(_) => {}
                Err(error) => tracing::debug!(%error, "a sheet that is not read has no part"),
            }
            continue;
        }
        let path = entry_of(part)?;
        if !seen_paths.insert(path.clone()) {
            return Err(ReadError::Unsupported("two sheets share one part".into()));
        }
        if let Some(part) = part {
            importer_sheets.add(path.clone(), part);
        }
        worksheets.push(WorksheetPart {
            name: sheet.name.clone(),
            path,
        });
    }
    // A save writes the cells of a worksheet, which a copy with other marks must not take the place of.
    other_sheets.retain(|sheet: &OtherSheet| !seen_paths.contains(&sheet.part));
    let shared_strings = targets
        .values()
        .find(|(kind, _)| kind.ends_with("/sharedStrings"))
        .map(|(_, part)| entry_of(part))
        .transpose()?;
    Ok(Package {
        hidden: sheets.iter().map(|s| s.hidden).collect(),
        sheet_names: sheets.into_iter().map(|s| s.name).collect(),
        defined_names,
        names_place,
        worksheets,
        other_sheets,
        shared_strings,
        text_users,
        importer_sheets,
        rich_errors: None,
    })
}

// The parts of the theme relationships among the workbook's, given as kind and part.
fn theme_parts<'a>(targets: impl Iterator<Item = &'a (&'a str, Option<String>)>) -> Vec<String> {
    targets
        .filter(|(kind, _)| kind.ends_with("/theme"))
        .filter_map(|(_, part)| part.clone())
        .collect()
}

// The parts IronCalc's importer loads as worksheets, with how many sheets load each,
// found the way it finds them but tolerating what `read_package` refuses (two sheets on
// one part, a missing attribute on a sheet the importer would reject anyway), except a
// sheet name past Excel's limit.
// Counting a part too many is safe; missing one lets its cells in uncharged. The two
// files are only peeked at: the walk reads and charges them afterwards. A file past the
// cap is refused, since the sheets it names, and how often, could not be known; a file
// that is missing or does not parse gives None, as the importer fails on it too.
pub(crate) fn importer_worksheet_paths<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    entries: &mut PartEntries,
    meter: &CompressedMeter,
    budgets: &Budgets,
) -> Result<Option<ImporterSheets>, ReadError> {
    // The workbook's DOM is gone before the rels' is built, so the two never coexist.
    let sheet_ids: Vec<String> = {
        let workbook_name = entries.entry_name(archive, WORKBOOK_PART)?;
        let Some(workbook) = peek_part(archive, &workbook_name, meter, budgets, PEEK_CAP_BYTES)?
        else {
            return Ok(None);
        };
        let Ok(workbook) = roxmltree::Document::parse(&workbook) else {
            return Ok(None);
        };
        let sheets = || workbook.descendants().filter(|n| n.has_tag_name("sheet"));
        for name in sheets().filter_map(|node| node.attribute("name")) {
            check_sheet_name(name)?;
        }
        sheets()
            .filter_map(|node| {
                node.attribute((
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                    "id",
                ))
                .map(str::to_string)
            })
            .collect()
    };
    let rels_name = entries.entry_name(archive, &relationships_part(WORKBOOK_PART))?;
    let Some(rels) = peek_part(archive, &rels_name, meter, budgets, PEEK_CAP_BYTES)? else {
        return Ok(None);
    };
    let Ok(rels) = roxmltree::Document::parse(&rels) else {
        return Ok(None);
    };
    let mut targets = HashMap::new();
    for node in rels
        .descendants()
        .filter(|n| n.has_tag_name("Relationship"))
    {
        if let (Some(id), Some(kind), Some(target)) = (
            node.attribute("Id"),
            node.attribute("Type"),
            node.attribute("Target"),
        ) {
            let part = relationship_part_name(WORKBOOK_PART, target, node.attribute("TargetMode"));
            // The importer keeps the last relationship of a repeated Id.
            targets.insert(id, (kind, part));
        }
    }
    // A target naming no part fails the importer, so it loads nothing to count.
    let mut sheets = ImporterSheets {
        themes: theme_parts(targets.values()),
        ..ImporterSheets::default()
    };
    for id in &sheet_ids {
        if let Some((kind, Some(part))) = targets.get(id.as_str())
            && kind.ends_with("worksheet")
        {
            sheets.add(entries.entry_name(archive, part)?, part);
        }
    }
    Ok(Some(sheets))
}

fn peek_part<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    meter: &CompressedMeter,
    budgets: &Budgets,
    cap: u64,
) -> Result<Option<String>, ReadError> {
    let Ok(entry) = archive.by_name(name) else {
        return Ok(None);
    };
    let bytes = match read_part_to_peek(entry.take(cap.saturating_add(1)), meter, name, budgets) {
        Ok(bytes) => bytes,
        Err(ReadError::Unsafe(reason)) => return Err(ReadError::Unsafe(reason)),
        Err(_) => return Ok(None),
    };
    if bytes.len() as u64 > cap {
        return Err(ReadError::Unsafe(format!(
            "{name} is larger than the {} a workbook index may take",
            describe_bytes(cap)
        )));
    }
    Ok(String::from_utf8(bytes).ok())
}

// The parts the importer reads by name besides the shared strings, which it may be given.
const IMPORTER_PARTS: [&str; 5] = [
    WORKBOOK_PART,
    WORKBOOK_RELS_PART,
    STYLES_PART,
    "docProps/app.xml",
    "docProps/core.xml",
];

// The parts besides the worksheets and the shared strings the importer parses, with how many
// times: those it reads by name and each theme once, and a sheet's relationships part, with
// each comments and table part they name, once for every load of the sheet. Every reader
// checks what it leaves to the importer by this list. A relationship can name a part in a folder the walk would
// skip, so these are found here and never skipped. Targets are resolved and found as the
// importer finds them. A relationships part that is missing or does not parse, and a target
// naming no part, are passed over, as the importer fails on them. A relationships part past
// `rels_cap` is refused.
pub(crate) fn importer_part_loads<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    entries: &mut PartEntries,
    meter: &CompressedMeter,
    budgets: &Budgets,
    sheets: &ImporterSheets,
    rels_cap: u64,
) -> Result<HashMap<String, NonZeroU64>, ReadError> {
    let mut loads: HashMap<String, u64> = HashMap::new();
    let by_name = IMPORTER_PARTS.into_iter();
    for part in by_name.chain(sheets.themes.iter().map(String::as_str)) {
        let count = loads.entry(entries.entry_name(archive, part)?).or_default();
        *count = count.saturating_add(1);
    }
    for (sheet, sheet_loads) in &sheets.by_part {
        let rels_name = entries.entry_name(archive, &relationships_part(sheet))?;
        let Some(rels) = peek_part(archive, &rels_name, meter, budgets, rels_cap)? else {
            continue;
        };
        budgets.check_tree(&rels_name, rels.len() as u64)?;
        let count = loads.entry(rels_name).or_default();
        *count = count.saturating_add(sheet_loads.get());
        let Ok(rels) = roxmltree::Document::parse(&rels) else {
            continue;
        };
        for node in rels
            .descendants()
            .filter(|n| n.has_tag_name("Relationship"))
        {
            let (Some(kind), Some(target)) = (node.attribute("Type"), node.attribute("Target"))
            else {
                continue;
            };
            if !kind.ends_with("comments") && !kind.ends_with("table") {
                continue;
            }
            let Some(part) = relationship_part_name(sheet, target, node.attribute("TargetMode"))
            else {
                continue;
            };
            let count = loads
                .entry(entries.entry_name(archive, &part)?)
                .or_default();
            *count = count.saturating_add(sheet_loads.get());
        }
    }
    Ok(loads
        .into_iter()
        .filter_map(|(path, count)| NonZeroU64::new(count).map(|count| (path, count)))
        .collect())
}

// The archive IronCalc's own importer reads for everything but the cells: every entry is
// copied untouched except the worksheets, whose <sheetData> is emptied, and the parts
// the model never uses, which stay out.
pub(crate) fn stub_archive<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    replaced: &HashMap<String, Vec<u8>>,
) -> Result<Vec<u8>, ReadError> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut names = std::collections::HashSet::new();
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(unreadable)?;
        let name = entry.name().to_string();
        if !names.insert(name.clone()) {
            return Err(ReadError::Unsupported(format!("{name} appears twice")));
        }
        match replaced.get(&name) {
            Some(bytes) => {
                drop(entry);
                writer.start_file(name, stored).map_err(unreadable)?;
                writer.write_all(bytes).map_err(unreadable)?;
            }
            // Parts the model never uses stay out of the stub: IronCalc's import
            // never reads them, so copying them only costs memory.
            None if skipped_part(&name) => {}
            None => writer.raw_copy_file(entry).map_err(unreadable)?,
        }
    }
    Ok(writer.finish().map_err(unreadable)?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zipped(names: &[&str]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::FileOptions::default();
        for name in names {
            writer.start_file(*name, options).unwrap();
            writer.write_all(b"placeholder").unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn listed(bytes: &[u8]) -> Vec<String> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..archive.len())
            .map(|index| archive.by_index(index).unwrap().name().to_string())
            .collect()
    }

    fn package_archive(sheets: usize, shared_part: bool) -> Vec<u8> {
        let mut workbook = String::from(
            "<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>",
        );
        let mut rels = String::from(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
        );
        for id in 1..=sheets {
            workbook.push_str(&format!(
                "<sheet name=\"S{id}\" sheetId=\"{id}\" r:id=\"rId{id}\"/>"
            ));
            let target = if shared_part { 1 } else { id };
            rels.push_str(&format!(
                "<Relationship Id=\"rId{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{target}.xml\"/>"
            ));
        }
        workbook.push_str("</sheets><definedNames>");
        for id in 0..sheets {
            workbook.push_str(&format!(
                "<definedName name=\"N{id}\" localSheetId=\"{id}\">S1!$A$1</definedName>"
            ));
        }
        workbook.push_str("</definedNames></workbook>");
        rels.push_str("</Relationships>");
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::FileOptions::default();
        for (name, body) in [
            ("xl/workbook.xml", workbook),
            ("xl/_rels/workbook.xml.rels", rels),
        ] {
            writer.start_file(name, options).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn package_of(bytes: &[u8]) -> Result<Package, ReadError> {
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes))).unwrap();
        read_package(&mut archive, &meter, &Budgets::production())
    }

    #[test]
    fn a_workbook_with_many_sheets_is_read_in_linear_time() {
        let bytes = package_archive(20_000, false);
        let started = std::time::Instant::now();
        let package = package_of(&bytes).unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!(package.worksheets.len(), 20_000);
        assert_eq!(package.defined_names.len(), 20_000);
        assert_eq!(package.defined_names[19_999].1, Some(19_999));
    }

    #[test]
    fn two_sheets_sharing_one_part_are_still_refused() {
        let error = package_of(&package_archive(3, true)).err().unwrap();
        assert!(matches!(error, ReadError::Unsupported(_)), "{error}");
    }

    #[test]
    fn skipped_parts_stay_out_of_the_stub() {
        let bytes = zipped(&[
            "xl/workbook.xml",
            "xl/drawings/drawing1.xml",
            "xl/worksheets/sheet1.xml",
        ]);
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
        let mut replaced = HashMap::new();
        replaced.insert(
            "xl/worksheets/sheet1.xml".to_string(),
            b"<worksheet/>".to_vec(),
        );
        let stub = stub_archive(&mut archive, &replaced).unwrap();
        let names = listed(&stub);
        assert!(names.contains(&"xl/workbook.xml".to_string()));
        assert!(names.contains(&"xl/worksheets/sheet1.xml".to_string()));
        assert!(
            !names.iter().any(|name| name.contains("drawing")),
            "{names:?}"
        );
    }
}

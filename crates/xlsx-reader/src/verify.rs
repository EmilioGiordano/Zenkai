use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek};
use std::path::Path;

use ironcalc::import::PartEntries;
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::ReadError;
use crate::base::peeks_calc_chain;
use crate::layout::{PartNames, names_in_order, part_names_of};
use crate::limits;
use crate::links::resolve;
use crate::package::read_package;
use crate::shared_strings::SHARED_STRINGS_PART;
use crate::sheet_removal::leads_to;
use crate::skipped_part;
use crate::stream::{Budgets, CHUNK_BYTES, CompressedMeter, Counted, read_part_to_peek};
use crate::written_limits::{OpenLimits, WrittenPart};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    // Copied from the base file without inflating it.
    Copied,
    Generated(PartDigest),
    // A part of the base file only a deleted sheet led to; the file has no entry for it.
    LeftOut,
    // The relationships of a sheet written again without what points into them; the file has
    // no entry for them.
    RelationshipsDropped,
}

// What the writer saw of a generated part: its XML, which it checked as it went, and the
// compressed bytes it handed to the file, with where they start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartDigest {
    pub compression: zip::CompressionMethod,
    pub crc32: u32,
    pub size: u64,
    pub data_start: u64,
    pub compressed_size: u64,
    pub compressed_crc32: u32,
}

fn unreadable(error: impl ToString) -> ReadError {
    ReadError::Unreadable(error.to_string())
}

fn open(
    path: &Path,
    meter: &CompressedMeter,
) -> Result<zip::ZipArchive<Counted<BufReader<File>>>, ReadError> {
    let file = File::open(path).map_err(unreadable)?;
    zip::ZipArchive::new(meter.wrap(BufReader::new(file))).map_err(unreadable)
}

// Proves a file just written reads back without building a model: the archive holds
// exactly the planned parts in order, every copied part is byte for byte the base
// file's, and every generated part's compressed bytes, checksum and sizes on disk are
// the ones its writer recorded and inflate to the XML it checked, within the limits an
// open refuses a file for. The memory an open may take is not one of them: it depends on
// the machine, and here it would keep work this one already holds from being saved. The
// workbook and its relationships parse, so the sheets resolve.
pub fn check_written(
    written: &Path,
    base: Option<&Path>,
    parts: &[(String, Written)],
) -> Result<(), ReadError> {
    check_written_within(written, base, parts, &Budgets::production())
}

fn check_written_within(
    written: &Path,
    base: Option<&Path>,
    parts: &[(String, Written)],
    budgets: &Budgets,
) -> Result<(), ReadError> {
    limits::check_file_size(std::fs::metadata(written).map_err(unreadable)?.len())?;
    let meter = CompressedMeter::new();
    let mut archive = open(written, &meter)?;
    limits::check_archive(&mut archive)?;
    let names = names_in_order(&mut archive)?;
    if part_names_of(&names) == PartNames::Duplicated {
        return Err(unreadable("the written file holds a part twice"));
    }
    let named = |wanted: Written| -> HashSet<&str> {
        parts
            .iter()
            .filter(|(_, kind)| *kind == wanted)
            .map(|(name, _)| name.as_str())
            .collect()
    };
    let deleted = named(Written::LeftOut);
    let dropped_relationships = named(Written::RelationshipsDropped);
    let parts: Vec<_> = parts
        .iter()
        .filter(|(_, kind)| matches!(kind, Written::Copied | Written::Generated(_)))
        .collect();
    if !names.iter().eq(parts.iter().map(|(name, _)| name)) {
        return Err(unreadable(
            "the written file holds other parts than planned",
        ));
    }
    let package = tracing::debug_span!("verify_package")
        .in_scope(|| read_package(&mut archive, &meter, budgets))?;
    let strings_name = PartEntries::default().entry_name(&mut archive, SHARED_STRINGS_PART)?;
    if let Some(missing) = package
        .worksheets
        .iter()
        .find(|sheet| !names.contains(&sheet.path))
    {
        return Err(unreadable(format!("{} is missing", missing.path)));
    }
    check_unreferenced(&deleted, &names, &mut archive, &meter, budgets)?;
    let base_meter = CompressedMeter::new();
    let mut base = match base {
        Some(path) => {
            let mut archive = open(path, &base_meter)?;
            let mut indexes = HashMap::new();
            for index in 0..archive.len() {
                let name = archive
                    .by_index_raw(index)
                    .map_err(unreadable)?
                    .name()
                    .to_string();
                indexes.insert(name, index);
            }
            Some((archive, indexes))
        }
        None => None,
    };
    // A save leaves out of its base only what goes with a deleted sheet, a calculation chain and
    // the relationships it dropped from a sheet it wrote again; any other part the base holds
    // and the file lacks is lost.
    if let Some((archive, indexes)) = base.as_mut() {
        let written: HashSet<&str> = names.iter().map(String::as_str).collect();
        let mut left_out: Vec<(&str, usize)> = indexes
            .iter()
            .filter(|(name, _)| {
                !written.contains(name.as_str())
                    && !deleted.contains(name.as_str())
                    && !dropped_relationships.contains(name.as_str())
            })
            .map(|(name, &index)| (name.as_str(), index))
            .collect();
        left_out.sort_unstable();
        for (name, index) in left_out {
            let entry = archive.by_index(index).map_err(unreadable)?;
            if !peeks_calc_chain(entry, &base_meter, name, budgets) {
                return Err(unreadable(format!("{name} is missing")));
            }
        }
    }
    for (index, (name, kind)) in parts.iter().enumerate() {
        match kind {
            Written::Copied => {
                let _span = tracing::debug_span!("verify_part", kind = "copied").entered();
                let (base, indexes) = base
                    .as_mut()
                    .ok_or_else(|| unreadable("a copied part has no base file"))?;
                let at = *indexes
                    .get(name)
                    .ok_or_else(|| unreadable(format!("{name} is not in the base file")))?;
                same_raw_entry(&mut archive, index, base, at)
                    .map_err(|e| unreadable(format!("{name}: {e}")))?;
                if !skipped_part(name) {
                    let size = archive.by_index_raw(index).map_err(unreadable)?.size();
                    budgets.admit_to_total(size)?;
                }
            }
            Written::Generated(digest) => {
                let _span =
                    tracing::debug_span!("verify_part", kind = "generated", part = %name).entered();
                let kind = if package.worksheets.iter().any(|sheet| &sheet.path == name) {
                    WrittenPart::Worksheet
                } else if *name == strings_name {
                    WrittenPart::SharedStrings
                } else {
                    WrittenPart::Other
                };
                let mut open_limits = OpenLimits::admit(name, kind, digest.size, budgets)?;
                as_recorded(&mut archive, index, digest, &mut open_limits)
                    .map_err(|e| unreadable(format!("{name}: {e}")))?;
                open_limits.finish(name, budgets)?;
            }
            Written::LeftOut | Written::RelationshipsDropped => {}
        }
    }
    Ok(())
}

fn as_recorded<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    index: usize,
    digest: &PartDigest,
    open_limits: &mut OpenLimits<'_>,
) -> Result<(), String> {
    let mut entry = archive.by_index_raw(index).map_err(|e| e.to_string())?;
    let on_disk = (
        entry.compression(),
        entry.crc32(),
        entry.size(),
        entry.data_start(),
        entry.compressed_size(),
    );
    let recorded = (
        digest.compression,
        digest.crc32,
        digest.size,
        digest.data_start,
        digest.compressed_size,
    );
    if on_disk != recorded {
        return Err("its zip entry is not the one written".to_string());
    }
    let mut hasher = crc32fast::Hasher::new();
    let mut read = 0u64;
    let mut chunk = vec![0u8; CHUNK_BYTES];
    loop {
        let bytes = entry.read(&mut chunk).map_err(|e| e.to_string())?;
        if bytes == 0 {
            break;
        }
        hasher.update(&chunk[..bytes]);
        read += bytes as u64;
    }
    if read != digest.compressed_size || hasher.finalize() != digest.compressed_crc32 {
        return Err("its bytes on disk are not the ones written".to_string());
    }
    drop(entry);
    let _span = tracing::debug_span!("verify_inflate").entered();
    let entry = archive.by_index(index).map_err(|e| e.to_string())?;
    inflates_to(entry, digest, open_limits)
        .map_err(|e| format!("it does not inflate to the XML written: {e}"))
}

// Nothing in the file may point at a part it was written without.
fn check_unreferenced<R: Read + Seek>(
    left_out: &HashSet<&str>,
    names: &[String],
    archive: &mut zip::ZipArchive<R>,
    meter: &CompressedMeter,
    budgets: &Budgets,
) -> Result<(), ReadError> {
    if left_out.is_empty() {
        return Ok(());
    }
    let left_out: HashSet<String> = left_out
        .iter()
        .filter_map(|name| resolve("", name))
        .collect();
    for name in names {
        let Some(part) = resolve("", name).filter(|part| part.ends_with(".rels")) else {
            continue;
        };
        let entry = archive.by_name(name).map_err(unreadable)?;
        let text = String::from_utf8(read_part_to_peek(entry, meter, name, budgets)?)
            .map_err(unreadable)?;
        if let Some(target) = leads_to(&part, &text, &left_out).map_err(unreadable)? {
            return Err(unreadable(format!("{target} is missing")));
        }
    }
    Ok(())
}

// The encoder is not trusted: the compressed bytes must inflate to exactly the XML the
// writer was fed and checked.
fn inflates_to(
    mut entry: impl Read,
    digest: &PartDigest,
    open_limits: &mut OpenLimits<'_>,
) -> Result<(), String> {
    let mut hasher = crc32fast::Hasher::new();
    let mut inflated = 0u64;
    let mut chunk = vec![0u8; CHUNK_BYTES];
    loop {
        let bytes = entry.read(&mut chunk).map_err(|e| e.to_string())?;
        if bytes == 0 {
            break;
        }
        hasher.update(&chunk[..bytes]);
        inflated += bytes as u64;
        if inflated > digest.size {
            return Err("it is longer".to_string());
        }
        open_limits.push(&chunk[..bytes]);
    }
    if inflated != digest.size || hasher.finalize() != digest.crc32 {
        return Err("its checksum or length differs".to_string());
    }
    Ok(())
}

fn same_raw_entry<A: Read + Seek, B: Read + Seek>(
    written: &mut zip::ZipArchive<A>,
    index: usize,
    base: &mut zip::ZipArchive<B>,
    base_index: usize,
) -> Result<(), String> {
    let mut written = written.by_index_raw(index).map_err(|e| e.to_string())?;
    let mut base = base.by_index_raw(base_index).map_err(|e| e.to_string())?;
    let header = |entry: &zip::read::ZipFile<'_>| {
        (
            entry.crc32(),
            entry.compressed_size(),
            entry.size(),
            entry.compression(),
        )
    };
    if header(&written) != header(&base) {
        return Err("differs from the base file".to_string());
    }
    let mut left = vec![0u8; CHUNK_BYTES];
    let mut right = vec![0u8; CHUNK_BYTES];
    loop {
        let read = written.read(&mut left).map_err(|e| e.to_string())?;
        if read == 0 {
            return Ok(());
        }
        base.read_exact(&mut right[..read])
            .map_err(|e| e.to_string())?;
        if left[..read] != right[..read] {
            return Err("differs from the base file".to_string());
        }
    }
}

pub fn check_xml<R: BufRead>(source: R) -> Result<(), ReadError> {
    let mut reader = Reader::from_reader(source);
    reader.config_mut().check_end_names = true;
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut roots = 0usize;
    loop {
        match reader.read_event_into(&mut buf).map_err(unreadable)? {
            Event::Start(_) => {
                if depth == 0 {
                    roots += 1;
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Empty(_) if depth == 0 => roots += 1,
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    match (depth, roots) {
        (0, 1) => Ok(()),
        _ => Err(unreadable("the XML is not one closed element")),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use super::*;
    use crate::parallel::ReadPlan;

    const WORKBOOK: &[u8] = b"<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"S\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>";
    const RELS: &[u8] = b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>";
    const SHEET: &[u8] = b"<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData></worksheet>";

    const SOUND: [(&str, &[u8]); 3] = [
        ("xl/workbook.xml", WORKBOOK),
        ("xl/_rels/workbook.xml.rels", RELS),
        ("xl/worksheets/sheet1.xml", SHEET),
    ];

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in entries {
            writer
                .start_file(*name, zip::write::FileOptions::default())
                .unwrap();
            writer.write_all(body).unwrap();
        }
        std::fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
    }

    // What a writer would have recorded for each part of a file still as it wrote it.
    fn recorded(path: &Path, copied: &[&str]) -> Vec<(String, Written)> {
        let mut archive = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
        (0..archive.len())
            .map(|index| {
                let mut entry = archive.by_index_raw(index).unwrap();
                let name = entry.name().to_string();
                if copied.contains(&name.as_str()) {
                    return (name, Written::Copied);
                }
                let mut raw = Vec::new();
                entry.read_to_end(&mut raw).unwrap();
                let digest = PartDigest {
                    compression: entry.compression(),
                    crc32: entry.crc32(),
                    size: entry.size(),
                    data_start: entry.data_start(),
                    compressed_size: entry.compressed_size(),
                    compressed_crc32: crc32fast::hash(&raw),
                };
                (name, Written::Generated(digest))
            })
            .collect()
    }

    fn sound(dir: &Path) -> (std::path::PathBuf, Vec<(String, Written)>) {
        let path = dir.join("ok.xlsx");
        write_zip(&path, &SOUND);
        let parts = recorded(&path, &[]);
        (path, parts)
    }

    #[test]
    fn a_sound_file_passes() {
        let dir = tempfile::tempdir().unwrap();
        let (path, parts) = sound(dir.path());
        check_written(&path, None, &parts).unwrap();
    }

    #[test]
    fn a_part_left_out_with_a_deleted_sheet_is_not_missing_unless_something_leads_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut parts) = sound(dir.path());
        let base = dir.path().join("base.xlsx");
        let chart: (&str, &[u8]) = ("xl/charts/chart1.xml", b"<chart/>");
        write_zip(&base, &[SOUND[0], SOUND[1], SOUND[2], chart]);
        assert!(check_written(&path, Some(&base), &parts).is_err());
        parts.push((chart.0.to_string(), Written::LeftOut));
        check_written(&path, Some(&base), &parts).unwrap();

        let rels = b"<Relationships><Relationship Id=\"a\" Target=\"../Charts/chart1.xml\"/></Relationships>";
        let leads: (&str, &[u8]) = ("xl/worksheets/_rels/sheet1.xml.rels", rels);
        write_zip(&path, &[SOUND[0], SOUND[1], SOUND[2], leads]);
        let mut parts = recorded(&path, &[]);
        parts.push((chart.0.to_string(), Written::LeftOut));
        let error = check_written(&path, Some(&base), &parts).unwrap_err();
        assert!(
            error.to_string().contains("chart1.xml is missing"),
            "{error}"
        );
    }

    #[test]
    fn malformed_xml_fails() {
        check_xml(SHEET).unwrap();
        let cut = &SHEET[..SHEET.len() - 20];
        for malformed in [cut, b"<a><b></a>", b"<a/><b/>", b"text", b""] {
            assert!(check_xml(malformed).is_err());
        }
    }

    #[test]
    fn a_truncated_file_fails() {
        let dir = tempfile::tempdir().unwrap();
        let (path, parts) = sound(dir.path());
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() - 30]).unwrap();
        assert!(check_written(&path, None, &parts).is_err());
    }

    #[test]
    fn a_flipped_byte_fails_the_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let (path, parts) = sound(dir.path());
        let Written::Generated(sheet) = parts[2].1 else {
            panic!("the sheet was generated");
        };
        let mut bytes = std::fs::read(&path).unwrap();
        let last = usize::try_from(sheet.data_start + sheet.compressed_size - 1).unwrap();
        bytes[last] ^= 0x80;
        std::fs::write(&path, &bytes).unwrap();
        let error = check_written(&path, None, &parts).unwrap_err();
        assert!(
            error.to_string().contains("not the ones written"),
            "{error}"
        );
    }

    // Stands for an encoder bug: the compressed bytes on disk are the ones written and
    // inflate cleanly, to XML other than the one the writer was fed.
    #[test]
    fn compressed_bytes_of_other_xml_fail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.xlsx");
        let other = String::from_utf8(SHEET.to_vec())
            .unwrap()
            .replace("<v>1</v>", "<v>2</v>");
        write_zip(&path, &[SOUND[0], SOUND[1], (SOUND[2].0, other.as_bytes())]);
        let mut parts = recorded(&path, &[]);
        let fed = crc32fast::hash(SHEET);
        let Written::Generated(sheet) = &mut parts[2].1 else {
            panic!("the sheet was generated");
        };
        sheet.crc32 = fed;
        let mut bytes = std::fs::read(&path).unwrap();
        let (local, central) = {
            let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
            let entry = archive.by_name(SOUND[2].0).unwrap();
            (entry.header_start(), entry.central_header_start())
        };
        for at in [local + 14, central + 16] {
            let at = usize::try_from(at).unwrap();
            bytes[at..at + 4].copy_from_slice(&fed.to_le_bytes());
        }
        std::fs::write(&path, &bytes).unwrap();
        let error = check_written(&path, None, &parts).unwrap_err();
        assert!(
            error.to_string().contains("inflate to the XML written"),
            "{error}"
        );
    }

    #[test]
    fn a_header_other_than_recorded_fails() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut parts) = sound(dir.path());
        let Written::Generated(sheet) = &mut parts[2].1 else {
            panic!("the sheet was generated");
        };
        sheet.size += 1;
        let error = check_written(&path, None, &parts).unwrap_err();
        assert!(error.to_string().contains("not the one written"), "{error}");
    }

    #[test]
    fn a_part_past_the_per_part_cap_fails() {
        let dir = tempfile::tempdir().unwrap();
        let (path, mut parts) = sound(dir.path());
        let Written::Generated(rels) = &mut parts[1].1 else {
            panic!("the relationships were generated");
        };
        rels.size = limits::MAX_ENTRY_BYTES + 1;
        let error = check_written(&path, None, &parts).unwrap_err();
        assert!(error.to_string().contains("per-part limit"), "{error}");
    }

    fn strings_of(count: usize, item: &str) -> String {
        format!(
            "<sst xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">{}</sst>",
            item.repeat(count)
        )
    }

    // The invariant a save rests on, with the caps lowered: whatever passes here opens.
    #[test]
    fn what_passes_is_read_back_and_what_would_not_open_fails() {
        const CAP: u64 = 1_000;
        const STYLES: &str = "<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><fonts count=\"1\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"1\"><fill><patternFill patternType=\"none\"/></fill></fills><borders count=\"1\"><border/></borders><cellXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellXfs>PAD</styleSheet>";
        let styles = |pad: usize| STYLES.replace("PAD", &" ".repeat(pad));
        let sheet = |rows: usize, tail: usize| {
            let rows: String = (1..=rows)
                .map(|row| format!("<row r=\"{row}\"><c r=\"A{row}\" t=\"s\"><v>0</v></c></row>"))
                .collect();
            let text = String::from_utf8(SHEET.to_vec()).unwrap();
            let (head, _) = text.split_once("<row").unwrap();
            format!("{head}{rows}</sheetData>{}</worksheet>", " ".repeat(tail))
        };
        let text = "<si><t>a text</t></si>";
        let long = format!("<si><t>{}</t></si>", "a".repeat(1_000));
        let cases = [
            ("small", styles(0), strings_of(1, text), sheet(1, 0), true),
            ("texts", styles(0), strings_of(200, text), sheet(1, 0), true),
            ("rows", styles(0), strings_of(1, text), sheet(100, 0), true),
            (
                "one text",
                styles(0),
                strings_of(1, &long),
                sheet(1, 0),
                false,
            ),
            (
                "tail",
                styles(0),
                strings_of(1, text),
                sheet(100, 1_000),
                false,
            ),
            (
                "styles",
                styles(1_000),
                strings_of(1, text),
                sheet(1, 0),
                false,
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("case.xlsx");
        for (case, styles, strings, sheet, opens) in cases {
            let entries = [
                SOUND[0],
                SOUND[1],
                (SOUND[2].0, sheet.as_bytes()),
                ("xl/styles.xml", styles.as_bytes()),
                ("xl/sharedStrings.xml", strings.as_bytes()),
            ];
            write_zip(&path, &entries);
            let budgets = Budgets::with_whole_cap(limits::CellBudget::production(), CAP);
            let checked = check_written_within(&path, None, &recorded(&path, &[]), &budgets);
            assert_eq!(checked.is_ok(), opens, "{case}: {checked:?}");
            let bytes = std::fs::read(&path).unwrap();
            let plan = ReadPlan {
                whole_cap: CAP,
                ..ReadPlan::with_threads(0)
            };
            let read = crate::read_xlsx_planned(&bytes, &plan, "b", "en", "UTC", &|_, _| Ok(()));
            assert_eq!(
                read.is_ok(),
                opens,
                "{case}: {:?}",
                read.err().map(|e| e.to_string())
            );
            if let Err(error) = checked {
                let error = error.to_string();
                assert!(
                    error.contains("kept whole") || error.contains("shorten it"),
                    "{case}: {error}"
                );
            }
        }
    }

    #[test]
    fn a_file_larger_than_an_open_takes_fails() {
        let dir = tempfile::tempdir().unwrap();
        let (path, parts) = sound(dir.path());
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(limits::MAX_FILE_BYTES + 1).unwrap();
        drop(file);
        let error = check_written(&path, None, &parts).unwrap_err();
        assert!(
            error.to_string().contains("larger than the 512 MB"),
            "{error}"
        );
    }

    #[test]
    fn a_part_written_twice_fails() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("twice.xlsx");
        let mut entries = SOUND.to_vec();
        entries.push(("xl/worksheets/sheet1.xml", SHEET));
        write_zip(&path, &entries);
        let parts = recorded(&path, &[]);
        let error = check_written(&path, None, &parts).unwrap_err();
        assert!(error.to_string().contains("twice"), "{error}");
    }

    #[test]
    fn copied_parts_must_match_the_base() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base.xlsx");
        let mut entries = SOUND.to_vec();
        entries.push(("xl/media/a.bin", b"original"));
        write_zip(&base, &entries);
        let same = dir.path().join("same.xlsx");
        write_zip(&same, &entries);
        let parts = recorded(&same, &["xl/media/a.bin"]);
        check_written(&same, Some(&base), &parts).unwrap();
        let other = dir.path().join("other.xlsx");
        entries[3] = ("xl/media/a.bin", b"replaced");
        write_zip(&other, &entries);
        assert!(check_written(&other, Some(&base), &parts).is_err());
        assert!(check_written(&same, None, &parts).is_err());
    }

    #[test]
    fn a_part_every_read_needs_that_the_base_holds_must_be_written() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base.xlsx");
        let strings: &[u8] =
            b"<sst xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"/>";
        let mut entries = SOUND.to_vec();
        entries.push(("xl/sharedStrings.xml", strings));
        write_zip(&base, &entries);
        let kept = dir.path().join("kept.xlsx");
        write_zip(&kept, &entries);
        check_written(&kept, Some(&base), &recorded(&kept, &[])).unwrap();
        let lost = dir.path().join("lost.xlsx");
        write_zip(&lost, &SOUND);
        let error = check_written(&lost, Some(&base), &recorded(&lost, &[])).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("xl/sharedStrings.xml is missing"),
            "{error}"
        );
        check_written(&lost, None, &recorded(&lost, &[])).unwrap();
    }

    #[test]
    fn only_a_calc_chain_or_the_relationships_a_save_dropped_may_be_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("base.xlsx");
        let chain: &[u8] =
            b"<?xml version=\"1.0\"?><calcChain xmlns=\"m\"><c r=\"A1\"/></calcChain>";
        let sheet_rels: &[u8] = b"<Relationships xmlns=\"r\"/>";
        let mut entries = SOUND.to_vec();
        entries.push(("xl/calcChain.xml", chain));
        entries.push(("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels));
        entries.push(("xl/media/a.bin", b"kept"));
        write_zip(&base, &entries);
        let rewritten = dir.path().join("rewritten.xlsx");
        let mut kept = SOUND.to_vec();
        kept.push(("xl/media/a.bin", b"kept"));
        write_zip(&rewritten, &kept);
        for copied in [&[] as &[&str], &["xl/worksheets/sheet1.xml"]] {
            let parts = recorded(&rewritten, copied);
            let error = check_written(&rewritten, Some(&base), &parts).unwrap_err();
            assert!(
                error.to_string().contains("sheet1.xml.rels is missing"),
                "{error}"
            );
        }
        let dropped = || {
            let rels = "xl/worksheets/_rels/sheet1.xml.rels".to_string();
            (rels, Written::RelationshipsDropped)
        };
        let mut parts = recorded(&rewritten, &[]);
        parts.push(dropped());
        check_written(&rewritten, Some(&base), &parts).unwrap();
        let lost = dir.path().join("lost.xlsx");
        write_zip(&lost, &SOUND);
        let mut parts = recorded(&lost, &[]);
        parts.push(dropped());
        let error = check_written(&lost, Some(&base), &parts).unwrap_err();
        assert!(error.to_string().contains("a.bin is missing"), "{error}");
        entries.push(("xl/worksheets/_rels/sheet2.xml.rels", sheet_rels));
        write_zip(&base, &entries);
        let mut parts = recorded(&rewritten, &[]);
        parts.push(dropped());
        let error = check_written(&rewritten, Some(&base), &parts).unwrap_err();
        assert!(
            error.to_string().contains("sheet2.xml.rels is missing"),
            "{error}"
        );
    }
}

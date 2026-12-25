//! Resolves relationship targets to the ZIP entry names of package parts.

use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Seek};

use crate::error::XlsxError;

/// Relationship targets longer than this are not followed. Part names in real
/// packages are well under a hundred bytes, and Windows paths stop at 260; the
/// cap bounds the work a hostile target can cause.
pub const MAX_TARGET_BYTES: usize = 2048;

/// The ZIP entry name of the part that a relationship of the part `source`
/// points at, resolved as Excel does: an absolute target (`/xl/comments1.xml`)
/// from the package root, a relative one (`../comments1.xml`) from the folder
/// of `source`, with empty, `.` and `..` segments applied to both.
///
/// Returns `None` for an external target, an empty or overlong one, and one
/// whose `..` segments climb above the package root, which is never clamped
/// to the root.
pub fn relationship_part_name(
    source: &str,
    target: &str,
    target_mode: Option<&str>,
) -> Option<String> {
    if is_external(target_mode) || target.is_empty() || target.len() > MAX_TARGET_BYTES {
        return None;
    }
    let (folder, path) = match target.strip_prefix('/') {
        Some(absolute) => ("", absolute),
        None => (
            source.rsplit_once('/').map_or("", |(folder, _)| folder),
            target,
        ),
    };
    let mut segments: Vec<&str> = Vec::new();
    for segment in folder.split('/').chain(path.split('/')) {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    if segments.is_empty() {
        return None;
    }
    Some(segments.join("/"))
}

/// Whether a relationship points outside the package, by its `TargetMode`.
pub(crate) fn is_external(target_mode: Option<&str>) -> bool {
    target_mode.is_some_and(|mode| mode.eq_ignore_ascii_case("External"))
}

/// The relationships part of `part`, beside it in a `_rels` folder.
pub fn relationships_part(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((folder, file)) => format!("{folder}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

/// Two or more entries spell the part, none of them by its exact name, so which one holds
/// it cannot be told.
#[derive(Debug)]
pub struct AmbiguousPart(pub String);

impl fmt::Display for AmbiguousPart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "more than one entry spells the part {}", self.0)
    }
}

impl std::error::Error for AmbiguousPart {}

impl From<AmbiguousPart> for XlsxError {
    fn from(error: AmbiguousPart) -> Self {
        XlsxError::Workbook(error.to_string())
    }
}

/// Finds the entry of one archive that holds a resolved part. Part names
/// compare without ASCII case, and a writer may spell an entry with empty,
/// `.` or `..` segments (`xl//comments1.xml`) that the resolved name drops.
#[derive(Default)]
pub struct PartEntries {
    // Built on the first part the archive lacks by its exact name: one entry
    // name per spelling, no larger than the names the archive already holds.
    // A spelling two entries share names neither, as readers disagree on
    // which one they take, and is an error rather than a missing part.
    by_spelling: Option<HashMap<String, Option<String>>>,
}

impl PartEntries {
    /// The name of the entry holding `part`: the entry of that exact name,
    /// else the only entry spelling it another way, else `part` itself, so
    /// that opening it reports the part missing. Several entries spelling it
    /// another way are an error.
    pub fn entry_name<R: Read + Seek>(
        &mut self,
        archive: &mut zip::ZipArchive<R>,
        part: &str,
    ) -> Result<String, AmbiguousPart> {
        if archive.by_name(part).is_ok() {
            return Ok(part.to_string());
        }
        let by_spelling = self
            .by_spelling
            .get_or_insert_with(|| spellings(archive.file_names()));
        match spelling(part).and_then(|key| by_spelling.get(&key)) {
            Some(Some(entry)) => Ok(entry.clone()),
            Some(None) => Err(AmbiguousPart(part.to_string())),
            None => Ok(part.to_string()),
        }
    }
}

// Entry names that climb above the root or pass `MAX_TARGET_BYTES` have no
// spelling, so no resolved part ever falls back to them.
fn spelling(name: &str) -> Option<String> {
    relationship_part_name("", name, None).map(|part| part.to_ascii_lowercase())
}

fn spellings<'a>(names: impl Iterator<Item = &'a str>) -> HashMap<String, Option<String>> {
    let mut by_spelling = HashMap::new();
    for name in names {
        if let Some(key) = spelling(name) {
            by_spelling
                .entry(key)
                .and_modify(|entry| *entry = None)
                .or_insert_with(|| Some(name.to_string()));
        }
    }
    by_spelling
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use super::{relationship_part_name, relationships_part, PartEntries, MAX_TARGET_BYTES};
    use crate::error::XlsxError;

    const SHEET: &str = "xl/worksheets/sheet1.xml";

    fn resolved(source: &str, target: &str) -> Option<String> {
        relationship_part_name(source, target, None)
    }

    #[test]
    fn relative_targets_resolve_from_the_source_folder() {
        assert_eq!(
            resolved(SHEET, "../comments1.xml").as_deref(),
            Some("xl/comments1.xml")
        );
        assert_eq!(
            resolved(SHEET, "./../drawings/./drawing1.xml").as_deref(),
            Some("xl/drawings/drawing1.xml")
        );
        assert_eq!(
            resolved("xl/workbook.xml", "worksheets/sheet1.xml").as_deref(),
            Some(SHEET)
        );
        assert_eq!(
            resolved("", "xl/workbook.xml").as_deref(),
            Some("xl/workbook.xml")
        );
    }

    #[test]
    fn absolute_targets_resolve_from_the_package_root() {
        assert_eq!(
            resolved(SHEET, "/xl/comments/comment1.xml").as_deref(),
            Some("xl/comments/comment1.xml")
        );
        assert_eq!(
            resolved(SHEET, "/xl/./tables/../tables/table1.xml").as_deref(),
            Some("xl/tables/table1.xml")
        );
    }

    #[test]
    fn targets_above_the_package_root_name_nothing() {
        assert_eq!(resolved(SHEET, "../../../x"), None);
        assert_eq!(resolved("xl/workbook.xml", "../../x"), None);
        assert_eq!(resolved(SHEET, "/../x"), None);
        assert_eq!(resolved(SHEET, "../.."), None);
        assert_eq!(resolved(SHEET, "/"), None);
        assert_eq!(resolved(SHEET, ""), None);
    }

    #[test]
    fn external_and_overlong_targets_name_nothing() {
        for mode in ["External", "external"] {
            assert_eq!(
                relationship_part_name(SHEET, "../comments1.xml", Some(mode)),
                None
            );
        }
        assert_eq!(
            relationship_part_name(SHEET, "../comments1.xml", Some("Internal")).as_deref(),
            Some("xl/comments1.xml")
        );
        let longest = format!("/{}", "a".repeat(MAX_TARGET_BYTES - 1));
        assert_eq!(
            resolved(SHEET, &longest).map(|name| name.len()),
            Some(MAX_TARGET_BYTES - 1)
        );
        assert_eq!(resolved(SHEET, &format!("{longest}a")), None);
    }

    #[test]
    fn source_folders_are_read_like_targets() {
        assert_eq!(
            resolved("xl//worksheets/sheet1.xml", "../comments1.xml").as_deref(),
            Some("xl/comments1.xml")
        );
        assert_eq!(
            resolved("xl/./worksheets/sheet1.xml", "../../x.xml").as_deref(),
            Some("x.xml")
        );
        assert_eq!(resolved("../worksheets/sheet1.xml", "x.xml"), None);
    }

    #[test]
    fn relationships_parts_sit_in_a_rels_folder_beside_their_part() {
        assert_eq!(
            relationships_part("xl/worksheets/sheet1.xml"),
            "xl/worksheets/_rels/sheet1.xml.rels"
        );
        assert_eq!(
            relationships_part("workbook.xml"),
            "_rels/workbook.xml.rels"
        );
    }

    fn archive_of(names: &[&str]) -> zip::ZipArchive<Cursor<Vec<u8>>> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in names {
            writer
                .start_file(*name, zip::write::FileOptions::default())
                .unwrap();
            writer.write_all(b"part").unwrap();
        }
        zip::ZipArchive::new(writer.finish().unwrap()).unwrap()
    }

    #[test]
    fn a_part_is_found_by_its_exact_name_first() {
        let mut archive = archive_of(&["xl//comments1.xml", "xl/comments1.xml"]);
        let mut entries = PartEntries::default();
        assert_eq!(
            entries
                .entry_name(&mut archive, "xl/comments1.xml")
                .unwrap(),
            "xl/comments1.xml"
        );
        assert_eq!(
            entries
                .entry_name(&mut archive, "xl//comments1.xml")
                .unwrap(),
            "xl//comments1.xml"
        );
    }

    #[test]
    fn a_part_is_found_under_another_spelling() {
        let mut archive = archive_of(&[
            "xl//comments1.xml",
            "xl/./Tables/../tables/Table1.XML",
            "xl/worksheets/sheet1.xml",
        ]);
        let mut entries = PartEntries::default();
        for (part, entry) in [
            ("xl/comments1.xml", "xl//comments1.xml"),
            ("xl/tables/table1.xml", "xl/./Tables/../tables/Table1.XML"),
            ("xl/Worksheets/Sheet1.xml", "xl/worksheets/sheet1.xml"),
        ] {
            assert_eq!(
                entries.entry_name(&mut archive, part).unwrap(),
                entry,
                "{part}"
            );
        }
    }

    #[test]
    fn a_spelling_two_entries_share_is_an_error_and_one_above_the_root_names_no_entry() {
        let mut archive = archive_of(&[
            "xl//comments1.xml",
            "XL/comments1.xml",
            "../x.xml",
            "xl/../../y.xml",
        ]);
        let mut entries = PartEntries::default();
        let error: XlsxError = entries
            .entry_name(&mut archive, "xl/comments1.xml")
            .unwrap_err()
            .into();
        assert!(error.to_string().contains("xl/comments1.xml"), "{error}");
        for part in ["x.xml", "y.xml"] {
            assert_eq!(entries.entry_name(&mut archive, part).unwrap(), part);
        }
    }

    #[test]
    fn entry_names_past_the_target_cap_have_no_other_spelling() {
        let at_cap = format!("x//{}", "a".repeat(MAX_TARGET_BYTES - 3));
        let past_cap = format!("y//{}", "a".repeat(MAX_TARGET_BYTES - 2));
        assert_eq!(at_cap.len(), MAX_TARGET_BYTES);
        let mut archive = archive_of(&[&at_cap, &past_cap]);
        let mut entries = PartEntries::default();
        let part = format!("x/{}", "a".repeat(MAX_TARGET_BYTES - 3));
        assert_eq!(entries.entry_name(&mut archive, &part).unwrap(), at_cap);
        let part = format!("y/{}", "a".repeat(MAX_TARGET_BYTES - 2));
        assert_eq!(entries.entry_name(&mut archive, &part).unwrap(), part);
        assert_eq!(
            entries.entry_name(&mut archive, &past_cap).unwrap(),
            past_cap
        );
    }
}

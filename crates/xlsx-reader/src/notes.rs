// The parts a sheet's notes live in, read whole so a sort or a row or column move can write
// them again with the notes on their new cells. What else the relationships point at is told
// beside them, as inserted and deleted rows leave it wrong. A part that cannot be read here
// leaves the sheet without them.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};
use std::sync::Arc;

use crate::ReadError;
use crate::base::WORKBOOK_PART;
use crate::layout::names_in_order;
use crate::links::{
    MAX_RELATIONSHIPS_BYTES, SheetLink, SheetLinks, normalized_part_name, relationships_part,
    resolve,
};
use crate::stream::{Budgets, CompressedMeter, read_part_to_peek};

// Excel writes about a kilobyte of VML per note, so some 8,000 notes on a sheet. A larger
// part leaves its sheet's notes to be dropped by a move.
pub const MAX_NOTE_PART_BYTES: usize = 8 * 1024 * 1024;
// Four sheets at the cap above. Every byte this reader inflates is charged to it, kept or
// not and relationships included, so a file of many failing parts cannot inflate more; what
// the notes of all sheets keep in memory while the workbook is open stays bounded too.
pub const MAX_WORKBOOK_NOTE_BYTES: usize = 4 * MAX_NOTE_PART_BYTES;
const THREADED_COMMENTS: &str =
    "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotePart {
    // As `normalized_part_name` spells it, which is how a save finds it again.
    pub name: String,
    pub text: String,
}

// What the sheet's relationships point at besides its notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BesideNotes {
    // Tables, which a move shifts on its own, and printer settings, which name no cell.
    AtMostTables,
    // Links, drawings or anything else.
    Others,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VmlDrawing {
    // Of the relationship to it, which the sheet's legacyDrawing or legacyDrawingHF names.
    pub id: String,
    pub part: NotePart,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteParts {
    pub comments: NotePart,
    // One shows the notes and the other the pictures of the page header; only the sheet part
    // tells which.
    pub drawing: VmlDrawing,
    pub other_drawing: Option<VmlDrawing>,
    pub threaded: Option<NotePart>,
    // The names of who wrote the threaded comments, by person id in lowercase; empty when the
    // workbook's persons part cannot tell them.
    pub persons: Arc<HashMap<String, String>>,
    // The ids of the relationships to the parts above, which a save keeps when it leaves out
    // those of a table.
    pub note_ids: Vec<String>,
    // The ids of the table relationships beside the notes, which the sheet's tableParts
    // must list for a move to shift them.
    pub table_ids: Vec<String>,
    pub beside: BesideNotes,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SheetNotes {
    Absent,
    // The sheet has notes, or its relationships cannot tell, and they cannot be moved.
    Unread,
    Read(Box<NoteParts>),
}

// One relationship of a worksheet, with the part it points at inside the package; None for
// an external target or one that does not resolve.
struct Relationship {
    kind: String,
    id: Option<String>,
    part: Option<String>,
}

// None when the part cannot be read as relationships.
fn parsed_relationships(bytes: &[u8], source: &str) -> Option<Vec<Relationship>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let document = roxmltree::Document::parse(text).ok()?;
    let found = document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
        .map(|node| {
            let external = node
                .attribute("TargetMode")
                .is_some_and(|mode| mode.eq_ignore_ascii_case("External"));
            Relationship {
                kind: node
                    .attribute("Type")
                    .and_then(|kind| kind.rsplit('/').next())
                    .unwrap_or_default()
                    .to_string(),
                id: node.attribute("Id").map(str::to_string),
                part: match external {
                    true => None,
                    false => node
                        .attribute("Target")
                        .and_then(|target| resolve(source, target)),
                },
            }
        })
        .collect();
    Some(found)
}

fn point_at_notes(found: &[Relationship]) -> bool {
    found
        .iter()
        .any(|relationship| matches!(relationship.kind.as_str(), "comments" | "threadedComment"))
}

struct Targets {
    comments: String,
    // The id of the relationship and the part.
    drawing: (String, String),
    other_drawing: Option<(String, String)>,
    threaded: Option<String>,
    note_ids: Vec<String>,
    table_ids: Vec<String>,
    beside: BesideNotes,
}

// The note parts a sheet's relationships point at; None when they are not one comments part,
// one or two VML drawings and at most one threaded comments part. A save picks the relationships to
// keep by their ids, so each must have one of its own.
fn note_targets(found: &[Relationship]) -> Option<Targets> {
    let mut comments = Vec::new();
    let mut drawings = Vec::new();
    let mut threaded = Vec::new();
    let mut note_ids = Vec::new();
    let mut table_ids = Vec::new();
    let mut beside = BesideNotes::AtMostTables;
    let mut ids = HashSet::new();
    for relationship in found {
        let part = relationship.part.clone();
        let id = relationship.id.clone()?;
        if !ids.insert(id.clone()) {
            return None;
        }
        match relationship.kind.as_str() {
            "comments" => {
                comments.push(part?);
                note_ids.push(id);
            }
            "vmlDrawing" => {
                drawings.push((id.clone(), part?));
                note_ids.push(id);
            }
            "threadedComment" => {
                threaded.push(part?);
                note_ids.push(id);
            }
            "table" if part.is_some() => table_ids.push(id),
            "printerSettings" => {}
            _ => beside = BesideNotes::Others,
        }
    }
    if comments.len() != 1 || drawings.len() > 2 || threaded.len() > 1 {
        return None;
    }
    let drawing = drawings.pop()?;
    let other_drawing = drawings.pop();
    if other_drawing.is_some() {
        beside = BesideNotes::Others;
    }
    Some(Targets {
        comments: comments.pop()?,
        drawing,
        other_drawing,
        threaded: threaded.pop(),
        note_ids,
        table_ids,
        beside,
    })
}

struct Reader<'a, R> {
    archive: &'a mut zip::ZipArchive<R>,
    meter: &'a CompressedMeter,
    budgets: &'a Budgets,
    // Entry positions by normalized name; None for a name stored more than once.
    names: HashMap<String, Option<usize>>,
    left: usize,
}

impl<R: Read + Seek> Reader<'_, R> {
    // None when the part is missing, stored twice, past the caps, not UTF-8 or nested too
    // deep to parse; only a cancel stops the open. The read is a peek, charged to `left`
    // alone: the open's own budgets charge these parts when it reads them, and a note part
    // that fails here must never fail the open.
    fn text(&mut self, name: &str, cap: usize) -> Result<Option<String>, ReadError> {
        let cap = cap.min(self.left);
        let Some(&Some(index)) = self.names.get(name) else {
            return Ok(None);
        };
        let entry = match self.archive.by_index(index) {
            Ok(entry) if entry.size() <= cap as u64 => entry,
            _ => return Ok(None),
        };
        let part = entry.name().to_string();
        let limit = cap as u64 + 1;
        let mut taken = entry.take(limit);
        let read = read_part_to_peek(&mut taken, self.meter, &part, self.budgets);
        let inflated = usize::try_from(limit - taken.limit()).unwrap_or(usize::MAX);
        self.left = self.left.saturating_sub(inflated);
        let bytes = match read {
            Ok(bytes) if bytes.len() <= cap => bytes,
            Ok(_) => return Ok(None),
            Err(_) if self.budgets.cancelled() => return Err(ReadError::Cancelled),
            Err(error) => {
                tracing::debug!(%error, part, "a note part that cannot be read keeps no notes");
                return Ok(None);
            }
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return Ok(None);
        };
        let text = match text.strip_prefix('\u{feff}') {
            Some(rest) => rest.to_string(),
            None => text,
        };
        Ok(Some(text))
    }

    // A sheet without a relationships part points at nothing; None when it has one that
    // cannot be read.
    fn relationships(&mut self, sheet: &str) -> Result<Option<Vec<Relationship>>, ReadError> {
        let name = normalized_part_name(&relationships_part(sheet));
        if !self.names.contains_key(&name) {
            return Ok(Some(Vec::new()));
        }
        Ok(self
            .text(&name, MAX_RELATIONSHIPS_BYTES)?
            .and_then(|text| parsed_relationships(text.as_bytes(), sheet)))
    }

    fn part(&mut self, name: String) -> Result<Option<NotePart>, ReadError> {
        let Some(text) = self.text(&name, MAX_NOTE_PART_BYTES)? else {
            return Ok(None);
        };
        Ok(Some(NotePart { name, text }))
    }

    fn drawing(&mut self, (id, name): (String, String)) -> Result<Option<VmlDrawing>, ReadError> {
        Ok(self.part(name)?.map(|part| VmlDrawing { id, part }))
    }

    fn sheet(&mut self, targets: Targets) -> Result<Option<NoteParts>, ReadError> {
        let Some(comments) = self.part(targets.comments)? else {
            return Ok(None);
        };
        let Some(drawing) = self.drawing(targets.drawing)? else {
            return Ok(None);
        };
        let other_drawing = match targets.other_drawing {
            Some(other) => match self.drawing(other)? {
                Some(other) => Some(other),
                None => return Ok(None),
            },
            None => None,
        };
        let threaded = match targets.threaded {
            Some(name) => match self.part(name)? {
                Some(part) => Some(part),
                None => return Ok(None),
            },
            None => None,
        };
        Ok(Some(NoteParts {
            comments,
            drawing,
            other_drawing,
            threaded,
            persons: Arc::default(),
            note_ids: targets.note_ids,
            table_ids: targets.table_ids,
            beside: targets.beside,
        }))
    }

    // Read after every sheet's notes, so it never takes the budget they need.
    fn persons(&mut self) -> Result<HashMap<String, String>, ReadError> {
        let Some(found) = self.relationships(WORKBOOK_PART)? else {
            return Ok(HashMap::new());
        };
        let mut parts = found
            .into_iter()
            .filter(|relationship| relationship.kind == "person")
            .map(|relationship| relationship.part);
        let (Some(Some(name)), None) = (parts.next(), parts.next()) else {
            return Ok(HashMap::new());
        };
        let Some(text) = self.text(&name, MAX_NOTE_PART_BYTES)? else {
            return Ok(HashMap::new());
        };
        Ok(persons_in(&text))
    }
}

fn persons_in(text: &str) -> HashMap<String, String> {
    let mut persons = HashMap::new();
    let Ok(document) = roxmltree::Document::parse(text) else {
        return persons;
    };
    let root = document.root_element();
    if !root.has_tag_name((THREADED_COMMENTS, "personList")) {
        return persons;
    }
    for person in root
        .children()
        .filter(|node| node.has_tag_name((THREADED_COMMENTS, "person")))
    {
        if let (Some(id), Some(name)) = (person.attribute("id"), person.attribute("displayName")) {
            persons
                .entry(id.to_ascii_lowercase())
                .or_insert_with(|| name.to_string());
        }
    }
    persons
}

// Whether nothing a sheet points at, through its own parts or theirs, is wrong once its rows
// move but notes and tables. The VML of a note counts as a drawing.
fn at_most_tables(links: &SheetLinks) -> bool {
    match links {
        SheetLinks::Known(links) => links.iter().all(|link| {
            matches!(
                link,
                SheetLink::Comments
                    | SheetLink::Drawing
                    | SheetLink::PrinterSettings
                    | SheetLink::Table
            )
        }),
        SheetLinks::Unknown => false,
    }
}

// By position, as `worksheets`. A note part any other relationship of any sheet points at
// too is left unread, as a rewrite for one sheet would change what the other points at; so
// are all of them when a sheet's relationships cannot be read to tell.
pub(crate) fn sheet_notes<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    meter: &CompressedMeter,
    budgets: &Budgets,
    worksheets: &[String],
    links: &[SheetLinks],
) -> Result<Vec<SheetNotes>, ReadError> {
    let may_have_notes = |links: &SheetLinks| match links {
        SheetLinks::Known(links) => links.contains(&SheetLink::Comments),
        SheetLinks::Unknown => true,
    };
    if !links.iter().any(may_have_notes) {
        return Ok(vec![SheetNotes::Absent; worksheets.len()]);
    }
    let mut names: HashMap<String, Option<usize>> = HashMap::new();
    for (index, name) in names_in_order(archive)?.into_iter().enumerate() {
        names
            .entry(normalized_part_name(&name))
            .and_modify(|stored| *stored = None)
            .or_insert(Some(index));
    }
    let mut reader = Reader {
        archive,
        meter,
        budgets,
        names,
        left: MAX_WORKBOOK_NOTE_BYTES,
    };
    let mut every = Vec::with_capacity(worksheets.len());
    for sheet in worksheets {
        every.push(reader.relationships(sheet)?);
    }
    let all_known = every.iter().all(Option::is_some);
    let mut claims: HashMap<&str, usize> = HashMap::new();
    for part in every
        .iter()
        .flatten()
        .flatten()
        .filter_map(|r| r.part.as_deref())
    {
        *claims.entry(part).or_default() += 1;
    }
    let alone = |targets: &Targets| {
        [&targets.comments, &targets.drawing.1]
            .into_iter()
            .chain(targets.other_drawing.as_ref().map(|(_, part)| part))
            .chain(&targets.threaded)
            .all(|part| claims.get(part.as_str()) == Some(&1))
    };
    let mut all = Vec::with_capacity(worksheets.len());
    for (found, links) in every.iter().zip(links) {
        let Some(found) = found else {
            all.push(SheetNotes::Unread);
            continue;
        };
        if !point_at_notes(found) {
            // A relationships part under a name this reader does not resolve is known to `links`.
            let known = matches!(links, SheetLinks::Known(_)) && may_have_notes(links);
            all.push(if known {
                SheetNotes::Unread
            } else {
                SheetNotes::Absent
            });
            continue;
        }
        let read = match note_targets(found).filter(|targets| all_known && alone(targets)) {
            Some(targets) => reader.sheet(targets)?,
            None => None,
        };
        all.push(match read {
            Some(mut parts) => {
                if !at_most_tables(links) {
                    parts.beside = BesideNotes::Others;
                }
                SheetNotes::Read(Box::new(parts))
            }
            None => SheetNotes::Unread,
        });
    }
    let threaded =
        |notes: &SheetNotes| matches!(notes, SheetNotes::Read(parts) if parts.threaded.is_some());
    if all.iter().any(threaded) {
        let persons = Arc::new(reader.persons()?);
        for notes in &mut all {
            if let SheetNotes::Read(parts) = notes
                && parts.threaded.is_some()
            {
                parts.persons = Arc::clone(&persons);
            }
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io::{Cursor, Write};

    use super::*;
    use crate::limits::{CellBudget, Usage};

    const SHEET: &str = "xl/worksheets/sheet1.xml";
    const SHEET_RELS: &str = "xl/worksheets/_rels/sheet1.xml.rels";
    const COMMENTS: &str = "xl/comments1.xml";
    const DRAWING: &str = "xl/drawings/vmlDrawing1.vml";
    const THREADED: &str = "xl/threadedComments/threadedComment1.xml";

    fn relationship(id: u32, kind: &str, target: &str) -> String {
        format!(
            r#"<Relationship Id="rId{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/>"#
        )
    }

    fn rels(body: &str) -> String {
        format!(
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{body}</Relationships>"#
        )
    }

    fn noted() -> String {
        format!(
            "{}{}",
            relationship(1, "vmlDrawing", "../drawings/vmlDrawing1.vml"),
            relationship(2, "comments", "../comments1.xml")
        )
    }

    // Stored, so a part of blanks is not taken for a compression bomb.
    fn zipped(entries: &[(&str, String)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, body) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn read(notes: SheetNotes) -> Option<NoteParts> {
        match notes {
            SheetNotes::Read(parts) => Some(*parts),
            SheetNotes::Absent | SheetNotes::Unread => None,
        }
    }

    fn notes_of(entries: &[(&str, String)], links: &[SheetLink]) -> Option<NoteParts> {
        read(sheet_notes_of(entries, links))
    }

    fn sheet_notes_of(entries: &[(&str, String)], links: &[SheetLink]) -> SheetNotes {
        let bytes = zipped(entries);
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes))).unwrap();
        let links = SheetLinks::Known(links.iter().copied().collect::<BTreeSet<_>>());
        sheet_notes(
            &mut archive,
            &meter,
            &Budgets::production(),
            &[SHEET.to_string()],
            &[links],
        )
        .unwrap()
        .remove(0)
    }

    fn entries(sheet_rels: String) -> Vec<(&'static str, String)> {
        vec![
            (SHEET, String::new()),
            (SHEET_RELS, sheet_rels),
            (COMMENTS, "<comments/>".to_string()),
            (DRAWING, "<xml/>".to_string()),
            (THREADED, "<ThreadedComments/>".to_string()),
        ]
    }

    const NOTES: [SheetLink; 2] = [SheetLink::Comments, SheetLink::Drawing];

    #[test]
    fn a_sheet_holding_only_notes_has_its_parts_read() {
        let parts = notes_of(&entries(rels(&noted())), &NOTES).unwrap();
        assert_eq!(parts.comments.name, COMMENTS);
        assert_eq!(parts.comments.text, "<comments/>");
        assert_eq!(parts.drawing.part.name, DRAWING.to_ascii_lowercase());
        assert_eq!(parts.drawing.id, "rId1");
        assert_eq!(parts.other_drawing, None);
        assert_eq!(parts.threaded, None);

        let threaded = format!(
            "{}{}",
            noted(),
            relationship(
                3,
                "threadedComment",
                "../threadedComments/threadedComment1.xml"
            )
        );
        let parts = notes_of(&entries(rels(&threaded)), &NOTES).unwrap();
        assert_eq!(
            parts.threaded.map(|part| part.text),
            Some("<ThreadedComments/>".to_string())
        );
        assert_eq!(parts.note_ids, ["rId1", "rId2", "rId3"]);
    }

    #[test]
    fn notes_beside_tables_are_read() {
        let with_table = format!(
            "{}{}",
            noted(),
            relationship(3, "table", "../tables/table1.xml")
        );
        let mut links = NOTES.to_vec();
        links.push(SheetLink::Table);
        let parts = notes_of(&entries(rels(&with_table)), &links).unwrap();
        assert_eq!(parts.drawing.id, "rId1");
        assert_eq!(parts.note_ids, ["rId1", "rId2"]);
        assert_eq!(parts.table_ids, ["rId3"]);
        assert_eq!(parts.beside, BesideNotes::AtMostTables);
    }

    #[test]
    fn notes_beside_a_relationship_without_an_id_of_its_own_are_not_read() {
        let mut links = NOTES.to_vec();
        links.push(SheetLink::Table);
        let table = relationship(2, "table", "../tables/table1.xml");
        let repeated = format!("{}{table}", noted());
        assert_eq!(notes_of(&entries(rels(&repeated)), &links), None);
        let without = noted().replace(r#" Id="rId2""#, "");
        assert_eq!(notes_of(&entries(rels(&without)), &NOTES), None);
    }

    #[test]
    fn notes_beside_anything_else_are_read_and_say_so() {
        let link = concat!(
            r#"<Relationship Id="rId3" Target="https://example.com/a" TargetMode="External" "#,
            r#"Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink"/>"#
        );
        for (other, beside) in [
            (
                relationship(3, "chart", "../charts/chart1.xml"),
                BesideNotes::Others,
            ),
            (link.to_string(), BesideNotes::Others),
            (
                relationship(
                    3,
                    "printerSettings",
                    "../printerSettings/printerSettings1.bin",
                ),
                BesideNotes::AtMostTables,
            ),
        ] {
            let with_other = format!("{}{other}", noted());
            let parts = notes_of(&entries(rels(&with_other)), &NOTES).unwrap();
            assert_eq!(parts.beside, beside, "{other}");
            assert_eq!(parts.note_ids, ["rId1", "rId2"]);
        }
        // An image only the drawing of the notes points at.
        let mut with_image = NOTES.to_vec();
        with_image.push(SheetLink::Image);
        let parts = notes_of(&entries(rels(&noted())), &with_image).unwrap();
        assert_eq!(parts.beside, BesideNotes::Others);
    }

    #[test]
    fn two_drawings_are_read_for_the_sheet_to_tell_apart_and_three_are_not() {
        let drawing = |id: u32| {
            let target = format!("../drawings/vmlDrawing{id}.vml");
            relationship(id, "vmlDrawing", &target)
        };
        let two = format!("{}{}", noted(), drawing(3));
        let missing = sheet_notes_of(&entries(rels(&two)), &NOTES);
        assert_eq!(missing, SheetNotes::Unread);
        let mut stored = entries(rels(&two));
        stored.push(("xl/drawings/vmlDrawing3.vml", "<xml>3</xml>".to_string()));
        let parts = notes_of(&stored, &NOTES).unwrap();
        let mut texts = vec![(parts.drawing.id, parts.drawing.part.text)];
        texts.extend(parts.other_drawing.map(|other| (other.id, other.part.text)));
        texts.sort();
        assert_eq!(
            texts,
            [
                ("rId1".to_string(), "<xml/>".to_string()),
                ("rId3".to_string(), "<xml>3</xml>".to_string())
            ]
        );
        assert_eq!(parts.beside, BesideNotes::Others);
        stored[1].1 = rels(&format!("{two}{}", drawing(4)));
        stored.push(("xl/drawings/vmlDrawing4.vml", "<xml/>".to_string()));
        assert_eq!(sheet_notes_of(&stored, &NOTES), SheetNotes::Unread);
    }

    #[test]
    fn a_sheet_with_notes_that_cannot_be_read_is_told_from_one_without() {
        let outside = noted().replace("../comments1.xml", "http://example.com/comments");
        let outside = outside.replace("Id=\"rId2\"", "Id=\"rId2\" TargetMode=\"External\"");
        let read = sheet_notes_of(&entries(rels(&outside)), &NOTES);
        assert_eq!(read, SheetNotes::Unread);
        let image = relationship(1, "image", "../media/image1.png");
        let read = sheet_notes_of(&entries(rels(&image)), &[SheetLink::Image]);
        assert_eq!(read, SheetNotes::Absent);
        let mut elsewhere = entries(rels(&noted()));
        elsewhere[1].0 = "xl/worksheets/../worksheets/_rels/sheet1.xml.rels";
        assert_eq!(sheet_notes_of(&elsewhere, &NOTES), SheetNotes::Unread);
    }

    #[test]
    fn a_missing_or_unreadable_part_leaves_the_notes_unread() {
        let mut missing = entries(rels(&noted()));
        missing.retain(|(name, _)| *name != DRAWING);
        assert_eq!(notes_of(&missing, &NOTES), None);
        let mut deep = entries(rels(&noted()));
        deep[3].1 = "<a>".repeat(crate::nesting::MAX_XML_DEPTH + 1);
        assert_eq!(notes_of(&deep, &NOTES), None);
        let mut latin = entries(rels(&noted()));
        latin[2].1 = String::from_utf8_lossy(b"<comments>\xE9</comments>").into_owned();
        assert!(notes_of(&latin, &NOTES).is_some());
        assert_eq!(
            notes_of(&entries("<Relationships".to_string()), &NOTES),
            None
        );
    }

    #[test]
    fn a_note_part_nested_past_the_cap_is_not_read_whatever_its_name() {
        let cap = crate::nesting::MAX_XML_DEPTH;
        for renamed in [COMMENTS, DRAWING, THREADED] {
            for (levels, read) in [(cap, true), (cap + 1, false)] {
                let threaded = relationship(
                    3,
                    "threadedComment",
                    "../threadedComments/threadedComment1.xml",
                );
                let target = |part: &str| part.replacen("xl/", "../", 1);
                let sheet_rels = rels(&format!("{}{threaded}", noted()))
                    .replace(&target(renamed), &target("xl/other/part1.dat"));
                let mut parts = entries(sheet_rels);
                let part = parts.iter_mut().find(|(name, _)| *name == renamed).unwrap();
                *part = (
                    "xl/other/part1.dat",
                    format!("{}{}", "<a>".repeat(levels), "</a>".repeat(levels)),
                );
                let found = notes_of(&parts, &NOTES);
                assert_eq!(found.is_some(), read, "{renamed} {levels}");
            }
        }
    }

    #[test]
    fn a_part_past_the_cap_leaves_the_notes_unread() {
        let mut large = entries(rels(&noted()));
        large[3].1 = format!("<xml>{}</xml>", " ".repeat(MAX_NOTE_PART_BYTES));
        assert_eq!(notes_of(&large, &NOTES), None);
        let mut at_cap = entries(rels(&noted()));
        at_cap[3].1 = format!("<xml>{}</xml>", " ".repeat(MAX_NOTE_PART_BYTES - 11));
        assert!(notes_of(&at_cap, &NOTES).is_some());
    }

    fn notes_of_two(second_rels: &str, second_links: &[SheetLink]) -> Vec<SheetNotes> {
        let second = "xl/worksheets/sheet2.xml";
        let mut both = entries(rels(&noted()));
        both.push((second, String::new()));
        both.push((
            "xl/worksheets/_rels/sheet2.xml.rels",
            second_rels.to_string(),
        ));
        let bytes = zipped(&both);
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(bytes))).unwrap();
        let known = |links: &[SheetLink]| SheetLinks::Known(links.iter().copied().collect());
        sheet_notes(
            &mut archive,
            &meter,
            &Budgets::production(),
            &[SHEET.to_string(), second.to_string()],
            &[known(&NOTES), known(second_links)],
        )
        .unwrap()
    }

    #[test]
    fn a_part_another_sheet_points_at_too_is_left_alone() {
        assert_eq!(
            notes_of_two(&rels(&noted()), &NOTES),
            [SheetNotes::Unread, SheetNotes::Unread]
        );
        let image_and_comments = format!(
            "{}{}",
            relationship(1, "image", "../media/image1.png"),
            relationship(2, "image", "../comments1.xml")
        );
        let notes = notes_of_two(&rels(&image_and_comments), &[SheetLink::Image]);
        assert_eq!(notes, [SheetNotes::Unread, SheetNotes::Absent]);
        let own_table = rels(&relationship(1, "table", "../tables/table1.xml"));
        let notes = notes_of_two(&own_table, &[SheetLink::Table]);
        assert!(matches!(notes[0], SheetNotes::Read(_)));
        assert_eq!(notes[1], SheetNotes::Absent);
    }

    #[test]
    fn relationships_of_another_sheet_that_cannot_be_read_leave_every_note_alone() {
        assert_eq!(
            notes_of_two("<Relationships", &[SheetLink::Table]),
            [SheetNotes::Unread, SheetNotes::Unread]
        );
    }

    // Sheets `1..=count`, each pointing at notes of its own.
    fn sheets_with_notes(count: usize) -> Vec<(String, String)> {
        let mut all = Vec::new();
        for n in 1..=count {
            let own = format!(
                "{}{}",
                relationship(1, "vmlDrawing", &format!("../drawings/vmlDrawing{n}.vml")),
                relationship(2, "comments", &format!("../comments{n}.xml"))
            );
            all.push((format!("xl/worksheets/sheet{n}.xml"), String::new()));
            all.push((format!("xl/worksheets/_rels/sheet{n}.xml.rels"), rels(&own)));
            all.push((format!("xl/comments{n}.xml"), "<comments/>".to_string()));
            all.push((
                format!("xl/drawings/vmlDrawing{n}.vml"),
                "<xml/>".to_string(),
            ));
        }
        all
    }

    fn notes_of_sheets(
        entries: &[(String, String)],
        count: usize,
        budgets: &Budgets,
    ) -> Vec<Option<NoteParts>> {
        let borrowed: Vec<(&str, String)> = entries
            .iter()
            .map(|(name, body)| (name.as_str(), body.clone()))
            .collect();
        let meter = CompressedMeter::new();
        let mut archive = zip::ZipArchive::new(meter.wrap(Cursor::new(zipped(&borrowed)))).unwrap();
        let sheets: Vec<String> = (1..=count)
            .map(|n| format!("xl/worksheets/sheet{n}.xml"))
            .collect();
        let links = vec![SheetLinks::Known(NOTES.into_iter().collect()); count];
        sheet_notes(&mut archive, &meter, budgets, &sheets, &links)
            .unwrap()
            .into_iter()
            .map(read)
            .collect()
    }

    // A part nested too deep only at its end, so it is read whole before it fails.
    fn deep_at_the_end(bytes: usize) -> String {
        let deep = "<a>".repeat(300);
        format!("{}{deep}", "x".repeat(bytes - deep.len()))
    }

    #[test]
    fn parts_read_and_thrown_away_still_spend_the_workbook_budget() {
        let mut entries = sheets_with_notes(5);
        let relationships: usize = entries
            .iter()
            .filter(|(name, _)| name.ends_with(".rels"))
            .map(|(_, body)| body.len())
            .sum();
        let last = MAX_WORKBOOK_NOTE_BYTES - relationships - 3 * MAX_NOTE_PART_BYTES;
        for (n, bytes) in [(1, MAX_NOTE_PART_BYTES), (2, MAX_NOTE_PART_BYTES)]
            .into_iter()
            .chain([(3, MAX_NOTE_PART_BYTES), (4, last)])
        {
            let name = format!("xl/comments{n}.xml");
            let slot = entries
                .iter_mut()
                .find(|(entry, _)| *entry == name)
                .unwrap();
            slot.1 = deep_at_the_end(bytes);
        }
        let read = notes_of_sheets(&entries, 5, &Budgets::production());
        assert_eq!(read, vec![None; 5]);
        let read = notes_of_sheets(&sheets_with_notes(5), 5, &Budgets::production());
        assert!(read.iter().all(Option::is_some));
    }

    #[test]
    fn reading_notes_charges_nothing_to_the_open_budgets() {
        let mut entries = sheets_with_notes(1);
        entries[2].1 = format!("<comments>{}</comments>", " ".repeat(10_000));
        let budgets = Budgets::with_cells(CellBudget::max_cells_for_test(1));
        let read = notes_of_sheets(&entries, 1, &budgets);
        assert!(read[0].is_some());
        budgets.check_usage(Usage::default()).unwrap();
    }

    const WORKBOOK_RELS: &str = "xl/_rels/workbook.xml.rels";
    const PERSONS: &str = "xl/persons/person.xml";

    fn threaded_sheet_rels() -> String {
        rels(&format!(
            "{}{}",
            noted(),
            relationship(
                3,
                "threadedComment",
                "../threadedComments/threadedComment1.xml"
            )
        ))
    }

    fn person_rel(target: &str) -> String {
        rels(&format!(
            r#"<Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2017/10/relationships/person" Target="{target}"/>"#
        ))
    }

    fn person_xml(body: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><personList xmlns="{THREADED_COMMENTS}">{body}</personList>"#
        )
    }

    #[test]
    fn persons_are_read_for_threaded_sheets_with_lowercase_ids_and_shared() {
        let body = person_xml(concat!(
            r#"<person displayName="Ann" id="{AA-BB}" userId="u1" providerId="None"/>"#,
            r#"<person displayName="Bob" id="{cc-dd}" userId="u2" providerId="None"/>"#,
        ));
        let mut stored = entries(threaded_sheet_rels());
        stored.push((WORKBOOK_RELS, person_rel("persons/person.xml")));
        stored.push((PERSONS, body.clone()));
        let parts = notes_of(&stored, &NOTES).unwrap();
        assert_eq!(
            parts.persons.get("{aa-bb}").map(String::as_str),
            Some("Ann")
        );
        assert_eq!(
            parts.persons.get("{cc-dd}").map(String::as_str),
            Some("Bob")
        );

        // Plain sheets never read the persons part.
        let mut plain = entries(rels(&noted()));
        plain.push((WORKBOOK_RELS, person_rel("persons/person.xml")));
        plain.push((PERSONS, body.clone()));
        let plain_parts = notes_of(&plain, &NOTES).unwrap();
        assert!(plain_parts.persons.is_empty());

        // Two threaded sheets share one read of the persons part.
        let mut two = sheets_with_notes(2);
        for n in 1..=2 {
            let rels_name = format!("xl/worksheets/_rels/sheet{n}.xml.rels");
            let slot = two.iter_mut().find(|(name, _)| *name == rels_name).unwrap();
            let extra = relationship(
                3,
                "threadedComment",
                &format!("../threadedComments/threadedComment{n}.xml"),
            );
            slot.1 = slot
                .1
                .replace("</Relationships>", &format!("{extra}</Relationships>"));
            two.push((
                format!("xl/threadedComments/threadedComment{n}.xml"),
                "<ThreadedComments/>".to_string(),
            ));
        }
        two.push((WORKBOOK_RELS.to_string(), person_rel("persons/person.xml")));
        two.push((PERSONS.to_string(), body));
        let read = notes_of_sheets(&two, 2, &Budgets::production());
        let first = read[0].as_ref().unwrap();
        let second = read[1].as_ref().unwrap();
        assert!(Arc::ptr_eq(&first.persons, &second.persons));
        assert_eq!(
            first.persons.get("{aa-bb}").map(String::as_str),
            Some("Ann")
        );
    }

    #[test]
    fn missing_malformed_or_oversized_persons_keep_the_notes_readable() {
        // Missing workbook rels.
        let parts = notes_of(&entries(threaded_sheet_rels()), &NOTES).unwrap();
        assert!(parts.persons.is_empty());

        // Missing persons part.
        let mut missing = entries(threaded_sheet_rels());
        missing.push((WORKBOOK_RELS, person_rel("persons/person.xml")));
        let parts = notes_of(&missing, &NOTES).unwrap();
        assert!(parts.persons.is_empty());

        // Malformed XML, wrong root, deep nesting.
        for bad in [
            "<personList".to_string(),
            "<wrongRoot/>".to_string(),
            format!(
                "{}{}",
                "<a>".repeat(crate::nesting::MAX_XML_DEPTH + 1),
                "</a>".repeat(crate::nesting::MAX_XML_DEPTH + 1)
            ),
        ] {
            let mut stored = entries(threaded_sheet_rels());
            stored.push((WORKBOOK_RELS, person_rel("persons/person.xml")));
            stored.push((PERSONS, bad.clone()));
            let parts = notes_of(&stored, &NOTES).unwrap();
            assert!(parts.persons.is_empty(), "{bad}");
        }

        // Over MAX_NOTE_PART_BYTES leaves notes read with unknown persons; at cap reads.
        let mut over = entries(threaded_sheet_rels());
        over.push((WORKBOOK_RELS, person_rel("persons/person.xml")));
        over.push((
            PERSONS,
            person_xml(&format!(
                r#"<person displayName="Ann" id="{{AA}}"/>{}"#,
                " ".repeat(MAX_NOTE_PART_BYTES)
            )),
        ));
        let parts = notes_of(&over, &NOTES).unwrap();
        assert!(parts.persons.is_empty());

        let head = person_xml(r#"<person displayName="Ann" id="{AA}"/>"#);
        let padding = MAX_NOTE_PART_BYTES - head.len();
        let at_cap_xml = head.replace(
            "</personList>",
            &format!("{}</personList>", " ".repeat(padding)),
        );
        assert_eq!(at_cap_xml.len(), MAX_NOTE_PART_BYTES);
        let mut at_cap = entries(threaded_sheet_rels());
        at_cap.push((WORKBOOK_RELS, person_rel("persons/person.xml")));
        at_cap.push((PERSONS, at_cap_xml));
        let parts = notes_of(&at_cap, &NOTES).unwrap();
        assert_eq!(parts.persons.get("{aa}").map(String::as_str), Some("Ann"));
    }

    #[test]
    fn persons_part_matches_different_path_spellings_and_case() {
        let body = person_xml(r#"<person displayName="Ann" id="{AA}"/>"#);
        for (rels_path, target, entry_path) in [
            (
                "XL/_RELS/Workbook.xml.rels",
                "/xl/Persons/Person.XML",
                "XL/PERSONS/person.xml",
            ),
            (
                WORKBOOK_RELS,
                r"persons\.\person.xml",
                "xl/persons/PERSON.XML",
            ),
            (
                WORKBOOK_RELS,
                "../xl/persons/person.xml",
                "/xl/persons/person.xml",
            ),
        ] {
            let mut stored = entries(threaded_sheet_rels());
            stored.push((rels_path, person_rel(target)));
            stored.push((entry_path, body.clone()));
            let parts = notes_of(&stored, &NOTES).unwrap();
            assert_eq!(
                parts.persons.get("{aa}").map(String::as_str),
                Some("Ann"),
                "{rels_path} -> {target} ({entry_path})"
            );
        }
    }
}

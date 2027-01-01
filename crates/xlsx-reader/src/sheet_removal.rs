// Takes sheets out of a package: their entries in the lists, the names that belong to them and
// the parts nothing else points at.

use std::collections::{HashMap, HashSet};
use std::io;
use std::ops::Range;

use ironcalc::base::types::SheetState;

use crate::base::{
    BasePackage, CONTENT_TYPES_PART, MAIN_NAMESPACE, WORKBOOK_PART, WORKBOOK_RELS_PART, main_child,
};
use crate::external_links::OFFICE_RELATIONSHIPS;
use crate::links::{
    MAX_DRAWING_BYTES, MAX_RELATIONSHIPS_BYTES, MAX_WORKBOOK_DRAWING_BYTES, resolve,
};
use crate::lost_references::without_lost_references;
use crate::shared_strings::SHARED_STRINGS_PART;
use crate::sheet_list::{
    SheetStates, attribute_edit, by_place, check_names_follow, check_workbook_follows, edited,
    parsed,
};
use crate::splice::{
    RowFormulas, SheetRenames, cannot_splice, is_cannot_splice, names_renamed_sheet,
};
use crate::styles_part::STYLES_PART;

// A sheet of the file, by its `sheetId`, that the workbook does not have any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedSheet {
    pub sheet_id: u32,
    pub name: String,
    pub part: String,
}

#[derive(Debug)]
pub enum Removal {
    Done {
        // The lists of the package without the sheets, and the charts and drawings that read them.
        rewritten: Vec<(String, Vec<u8>)>,
        // The entries that go with them.
        dropped: Vec<String>,
    },
    // These worksheets read one of them outside their rows, so only the model can write them.
    ReadBy(Vec<String>),
}

// What tells a sheet by its number, or a table of it, where this does not look.
const UNFOLLOWED_RELATIONSHIPS: [&str; 5] = [
    "slicercache",
    "timelinecache",
    "revisionheaders",
    "volatiledependencies",
    "powerpivotdata",
];

struct Relationship<T> {
    id: String,
    target: Option<T>,
    range: Range<usize>,
}

// The relationships in `text`, of the part `source`, to a part of the package, each with what
// `known` makes of that part. Their paths are not kept: a file can repeat a long one millions of
// times.
fn relationships<T>(
    source: &str,
    text: &str,
    known: impl Fn(&str) -> Option<T>,
) -> io::Result<Vec<Relationship<T>>> {
    if text.len() > MAX_RELATIONSHIPS_BYTES {
        return Err(cannot_splice("too many relationships"));
    }
    let document = parsed(text)?;
    let mut found = Vec::new();
    for node in document
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
    {
        let kind = node
            .attribute("Type")
            .unwrap_or_default()
            .to_ascii_lowercase();
        if UNFOLLOWED_RELATIONSHIPS
            .iter()
            .any(|unfollowed| kind.contains(unfollowed))
        {
            return Err(cannot_splice(
                "the package has a part that tells a sheet by its number",
            ));
        }
        let mode = node.attribute("TargetMode");
        if mode.is_some_and(|mode| mode.eq_ignore_ascii_case("External")) {
            continue;
        }
        let target = node.attribute("Target").unwrap_or_default();
        // A place in the workbook, not a part.
        if target.starts_with('#') {
            continue;
        }
        let part = resolve(source, target)
            .ok_or_else(|| cannot_splice("a relationship that cannot be resolved"))?;
        found.push(Relationship {
            id: node.attribute("Id").unwrap_or_default().to_string(),
            target: known(&part),
            range: node.range(),
        });
    }
    Ok(found)
}

// The part whose relationships `rels_part`, as `resolve` spells it, holds; empty for the package.
fn source_of(rels_part: &str) -> io::Result<String> {
    let source = rels_part.rsplit_once('/').and_then(|(folder, file)| {
        let folder = match folder {
            "_rels" => "",
            folder => folder
                .strip_suffix("_rels")
                .filter(|of| of.ends_with('/'))?,
        };
        Some(format!("{folder}{}", file.strip_suffix(".rels")?))
    });
    source.ok_or_else(|| cannot_splice("relationships of no part"))
}

// One of `parts` that the relationships in `text`, the part `rels_part`, lead to.
pub(crate) fn leads_to(
    rels_part: &str,
    text: &str,
    parts: &HashSet<String>,
) -> io::Result<Option<String>> {
    let known = |part: &str| parts.get(part).cloned();
    let found = relationships(&source_of(rels_part)?, text, known)?;
    Ok(found
        .into_iter()
        .find_map(|relationship| relationship.target))
}

// The entries of the package, and the place of each by the part it holds.
struct Entries {
    names: Vec<String>,
    by_part: HashMap<String, usize>,
}

impl Entries {
    fn new(names: Vec<String>) -> io::Result<Entries> {
        let mut by_part = HashMap::with_capacity(names.len());
        for (at, name) in names.iter().enumerate() {
            if name.ends_with(['/', '\\']) {
                continue;
            }
            let part = resolve("", name)
                .ok_or_else(|| cannot_splice("an entry that is no part of the package"))?;
            // The checks of a part before it is parsed go by the name of its entry.
            if part.ends_with(".rels") && !name.to_ascii_lowercase().ends_with(".rels") {
                return Err(cannot_splice("relationships under an odd name"));
            }
            if by_part.insert(part, at).is_some() {
                return Err(cannot_splice("two entries for one part"));
            }
        }
        Ok(Entries { names, by_part })
    }

    fn at(&self, name: &str) -> Option<usize> {
        self.by_part.get(&resolve("", name)?).copied()
    }
}

// What a save needs whatever leads to it: a file can point a relationship of the sheet at any part.
fn is_needed(part: &str) -> bool {
    let fixed = [
        CONTENT_TYPES_PART,
        WORKBOOK_PART,
        SHARED_STRINGS_PART,
        STYLES_PART,
    ];
    part.ends_with(".rels")
        || part.starts_with("docprops/")
        || fixed.iter().any(|fixed| part.eq_ignore_ascii_case(fixed))
}

fn without(text: &str, ranges: impl Iterator<Item = Range<usize>>) -> io::Result<String> {
    edited(text, ranges.map(|range| (range, String::new())).collect())
}

// The sheet a window opens on, by the place of the one it opened on: the same or, as in Excel, the
// next visible one, or else the one before. `left` tells which of the sheets left are visible.
fn opened_after(place_now: &[Option<usize>], left: &[bool]) -> Vec<usize> {
    let visible = |place: Option<usize>| place.filter(|&at| left[at]);
    let mut opened = place_now.to_vec();
    let mut near = None;
    for (opened, &place) in opened.iter_mut().zip(place_now).rev() {
        near = visible(place).or(near);
        *opened = opened.or(near);
    }
    near = None;
    for (opened, &place) in opened.iter_mut().zip(place_now) {
        near = visible(place).or(near);
        *opened = opened.or(near);
    }
    let first = |opened: Option<usize>| opened.unwrap_or(0);
    opened.into_iter().map(first).collect()
}

// The workbook part without the sheets of `ids`, and the relationships that led to them. `states`
// are the sheets hidden or shown since, which the part does not tell yet.
fn without_listed(
    text: &str,
    ids: &HashSet<u32>,
    states: &SheetStates,
) -> io::Result<(String, HashSet<String>)> {
    let document = parsed(text)?;
    let sheets = main_child(&document, "sheets")
        .map_err(cannot_splice)?
        .ok_or_else(|| cannot_splice("the workbook part lists no sheets"))?;
    let listed: Vec<_> = sheets
        .children()
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "sheet")))
        .collect();
    let mut left = Vec::new();
    let mut place_now = Vec::with_capacity(listed.len());
    let mut led_by = HashSet::new();
    let mut kept_by = HashSet::new();
    let mut edits = Vec::new();
    for sheet in &listed {
        let id = sheet
            .attribute("sheetId")
            .map(|id| id.trim().parse::<u32>());
        let Some(Ok(id)) = id else {
            return Err(cannot_splice("a sheet without a number"));
        };
        let relationship = sheet
            .attribute((OFFICE_RELATIONSHIPS, "id"))
            .ok_or_else(|| cannot_splice("a sheet without a relationship"))?;
        if !ids.contains(&id) {
            kept_by.insert(relationship.to_string());
            place_now.push(Some(left.len()));
            // One hidden since still counts: `SheetStates::written_in` then opens the window on the
            // sheet selected now.
            let shown = |(changed, state): &(u32, SheetState)| {
                *changed == id && *state == SheetState::Visible
            };
            left.push(
                matches!(sheet.attribute("state"), None | Some("visible"))
                    || states.changed.iter().any(shown),
            );
            continue;
        }
        place_now.push(None);
        led_by.insert(relationship.to_string());
        edits.push((sheet.range(), String::new()));
    }
    if edits.len() != ids.len()
        || led_by.len() != ids.len()
        || left.is_empty()
        || !led_by.is_disjoint(&kept_by)
    {
        return Err(cannot_splice("a deleted sheet is not listed once"));
    }
    let numbered = document
        .descendants()
        .filter_map(|node| node.attribute("activeSheetId"));
    for id in numbered {
        if id.trim().parse::<u32>().is_ok_and(|id| ids.contains(&id)) {
            return Err(cannot_splice("a view of the workbook opens on it"));
        }
    }
    let mut left_before = Vec::with_capacity(place_now.len());
    let mut count = 0;
    for place in &place_now {
        left_before.push(count);
        count += usize::from(place.is_some());
    }
    // Past the end is as the place of a deleted sheet: the last visible one opens.
    place_now.push(None);
    let opened_after = opened_after(&place_now, &left);
    let names = main_child(&document, "definedNames").map_err(cannot_splice)?;
    let mut names_left = 0;
    for (node, attribute) in by_place(&document)? {
        let start = node.range().start;
        let place = node
            .attribute(attribute)
            .map(|place| place.trim().parse::<usize>());
        if attribute == "localSheetId" {
            match place {
                None => names_left += 1,
                Some(Ok(place)) => match place_now[..listed.len()].get(place) {
                    Some(Some(place)) => {
                        names_left += 1;
                        edits.push(attribute_edit(text, start, attribute, &place.to_string())?);
                    }
                    Some(None) => edits.push((node.range(), String::new())),
                    None => return Err(cannot_splice("a name of a sheet that is not listed")),
                },
                Some(Err(_)) => return Err(cannot_splice("a name of a sheet without a place")),
            }
            continue;
        }
        let place = place.unwrap_or(Ok(0)).unwrap_or(usize::MAX);
        let active = opened_after.get(place).or(opened_after.last());
        let active = active.copied().unwrap_or(0);
        edits.push(attribute_edit(text, start, attribute, &active.to_string())?);
        if let Some(Ok(first)) = node
            .attribute("firstSheet")
            .map(|first| first.trim().parse::<usize>())
        {
            let before = left_before.get(first).copied().unwrap_or(left.len());
            let first = before.min(left.len() - 1);
            edits.push(attribute_edit(
                text,
                start,
                "firstSheet",
                &first.to_string(),
            )?);
        }
    }
    if let Some(names) = names.filter(|_| names_left == 0) {
        edits.retain(|(range, _)| {
            !(names.range().start <= range.start && range.end <= names.range().end)
        });
        edits.push((names.range(), String::new()));
    }
    Ok((edited(text, edits)?, led_by))
}

impl BasePackage {
    // Takes `removed` out of the lists, as `rewritten` holds them or as they are. A part that
    // reads one of them may be there too, as it is written without it. An error
    // `is_cannot_splice` tells means what the sheets leave behind is not certain, or that a part
    // that stays reads one of them where `#REF!` cannot take its place. The model writes the rows
    // of `worksheets`, and all of `written_whole`.
    pub fn without_sheets(
        &mut self,
        removed: &[RemovedSheet],
        states: &SheetStates,
        worksheets: &HashSet<&str>,
        written_whole: &HashSet<&str>,
        rewritten: &HashMap<String, Vec<u8>>,
    ) -> io::Result<Removal> {
        let ids: HashSet<u32> = removed.iter().map(|sheet| sheet.sheet_id).collect();
        let gone = SheetRenames::removed(removed.iter().map(|sheet| &*sheet.name));
        let in_file = HashMap::new();
        let (_, workbook) = self
            .text_of(WORKBOOK_PART, &in_file)
            .map_err(io::Error::other)?;
        check_workbook_follows(&workbook, &gone)?;

        let (workbook_name, workbook) = self
            .text_of(WORKBOOK_PART, rewritten)
            .map_err(io::Error::other)?;
        let (workbook, led_by) = without_listed(&workbook, &ids, states)?;
        let (relationships_name, lists) = self
            .text_of(WORKBOOK_RELS_PART, rewritten)
            .map_err(io::Error::other)?;
        let entries = Entries::new(self.part_names().map_err(io::Error::other)?)?;
        let workbook_at = entries
            .at(WORKBOOK_PART)
            .ok_or_else(|| cannot_splice("the workbook part is not certain"))?;
        let known = |part: &str| entries.by_part.get(part).copied();
        let (led, others): (Vec<_>, Vec<_>) = relationships(WORKBOOK_PART, &lists, known)?
            .into_iter()
            .partition(|relationship| led_by.contains(&relationship.id));
        let parts: HashSet<Option<usize>> = led.iter().map(|led| led.target).collect();
        let expected: HashSet<Option<usize>> = removed
            .iter()
            .map(|sheet| entries.at(&sheet.part))
            .collect();
        if led.len() != removed.len() || expected != parts {
            return Err(cannot_splice("the part of a deleted sheet is not certain"));
        }
        let parts: HashSet<usize> = parts
            .into_iter()
            .collect::<Option<_>>()
            .ok_or_else(|| cannot_splice("the part of a deleted sheet is missing"))?;
        let lists = without(&lists, led.into_iter().map(|led| led.range))?;

        let mut package = Links::default();
        let targets = others.into_iter().filter_map(|to| to.target).collect();
        package.points_at.insert(workbook_at, targets);
        // The entries that hold the relationships of a part, with that part.
        let mut held_by: HashMap<usize, usize> = HashMap::new();
        for (part, &at) in entries
            .by_part
            .iter()
            .filter(|(part, _)| part.ends_with(".rels"))
        {
            let source = source_of(part)?;
            if source == WORKBOOK_PART {
                continue;
            }
            let (_, text) = self
                .text_of(&entries.names[at], &in_file)
                .map_err(io::Error::other)?;
            let targets = relationships(&source, &text, known)?;
            let targets = targets.into_iter().filter_map(|to| to.target);
            match known(&source) {
                Some(source) => {
                    held_by.insert(at, source);
                    package.points_at.insert(source, targets.collect());
                }
                None => package.from_no_entry.extend(targets),
            }
        }
        let left_alone = package.left_alone(&parts, workbook_at)?;
        let goes = |at: usize| {
            left_alone.contains(&at)
                || held_by
                    .get(&at)
                    .is_some_and(|source| left_alone.contains(source))
        };
        if entries
            .by_part
            .iter()
            .any(|(part, at)| left_alone.contains(at) && is_needed(part))
        {
            return Err(cannot_splice(
                "a deleted sheet leads to a part the file needs",
            ));
        }
        let name_of = |(at, name): (usize, &String)| (goes(at), name.clone());
        let (dropped, stay): (Vec<_>, Vec<_>) = entries
            .names
            .iter()
            .enumerate()
            .map(name_of)
            .partition(|(goes, _)| *goes);
        let names = |parts: Vec<(bool, String)>| parts.into_iter().map(|(_, name)| name);
        let (dropped, stay) = (names(dropped).collect(), names(stay));

        let lost = SheetRenames::lost(removed.iter().map(|sheet| &*sheet.name));
        let mut left_without = Vec::new();
        let mut bytes_left = MAX_WORKBOOK_DRAWING_BYTES;
        let mut read_by = Vec::new();
        for name in stay {
            if name == workbook_name || written_whole.contains(name.as_str()) {
                continue;
            }
            if !worksheets.contains(name.as_str()) {
                let in_file = self.names_any_sheet_of(&gone, &name, RowFormulas::OfThePart);
                let reads = match (rewritten.get(&name), in_file) {
                    (None, in_file) => in_file?,
                    (Some(_), Ok(false)) => false,
                    (Some(_), Err(error)) if !is_cannot_splice(&error) => return Err(error),
                    (Some(part), Ok(true) | Err(_)) => {
                        names_renamed_sheet(part.as_slice(), &gone, RowFormulas::OfThePart)?
                    }
                };
                if reads {
                    if rewritten.contains_key(&name) {
                        return Err(cannot_splice("a part reads a deleted sheet"));
                    }
                    let part = self.read_up_to(&name, bytes_left.min(MAX_DRAWING_BYTES))?;
                    bytes_left -= part.len();
                    let part = without_lost_references(&part, &lost, &self.renames)?;
                    left_without.push((name, part));
                }
                continue;
            }
            match self.names_any_sheet_of(&gone, &name, RowFormulas::OfTheModel) {
                Ok(false) => {}
                Err(error) if !is_cannot_splice(&error) => return Err(error),
                Ok(true) | Err(_) => read_by.push(name),
            }
        }
        if !read_by.is_empty() {
            return Ok(Removal::ReadBy(read_by));
        }

        let (types_name, types) = self
            .text_of(CONTENT_TYPES_PART, rewritten)
            .map_err(io::Error::other)?;
        let document = parsed(&types)?;
        let overrides = document
            .descendants()
            .filter(|node| {
                node.attribute("PartName")
                    .and_then(|name| entries.at(name))
                    .is_some_and(goes)
            })
            .map(|node| node.range());
        let types = without(&types, overrides)?;
        left_without.extend([
            (workbook_name, workbook.into_bytes()),
            (relationships_name, lists.into_bytes()),
            (types_name, types.into_bytes()),
        ]);
        Ok(Removal::Done {
            rewritten: left_without,
            dropped,
        })
    }

    // Once `rewritten` holds the names as the model has them: none may still read a sheet of
    // `removed`.
    pub fn check_names_without_sheets(
        &mut self,
        removed: &[RemovedSheet],
        rewritten: &HashMap<String, Vec<u8>>,
    ) -> io::Result<()> {
        let gone = SheetRenames::removed(removed.iter().map(|sheet| &*sheet.name));
        let (_, in_file) = self
            .text_of(WORKBOOK_PART, &HashMap::new())
            .map_err(io::Error::other)?;
        let (_, written) = self
            .text_of(WORKBOOK_PART, rewritten)
            .map_err(io::Error::other)?;
        check_names_follow(&in_file, &written, &gone)
    }
}

// What the relationships of each entry lead to, by its place in the package.
#[derive(Default)]
struct Links {
    points_at: HashMap<usize, HashSet<usize>>,
    // Of the package itself and of parts it does not hold.
    from_no_entry: HashSet<usize>,
}

impl Links {
    // The parts `pending` leads to, with them.
    fn reached(&self, mut pending: Vec<usize>) -> HashSet<usize> {
        let mut reached = HashSet::new();
        while let Some(part) = pending.pop() {
            if reached.insert(part) {
                pending.extend(self.points_at.get(&part).into_iter().flatten());
            }
        }
        reached
    }

    // The parts `removed` leads to that no other part does, and `removed`.
    fn left_alone(&self, removed: &HashSet<usize>, workbook: usize) -> io::Result<HashSet<usize>> {
        let mut alone = self.reached(removed.iter().copied().collect());
        let from_others = self
            .points_at
            .iter()
            .filter(|(source, _)| !alone.contains(*source))
            .flat_map(|(_, targets)| targets)
            .chain(&self.from_no_entry);
        let shared = self.reached(from_others.copied().collect());
        // A link may lead from the sheet back to the workbook, which then is not among the others.
        let listed = self.reached(vec![workbook]);
        if removed
            .iter()
            .any(|part| shared.contains(part) || listed.contains(part))
        {
            return Err(cannot_splice("another part points at a deleted sheet"));
        }
        alone.retain(|part| !shared.contains(part) && !listed.contains(part));
        Ok(alone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workbook(views: &str, sheets: &str, names: &str) -> String {
        format!(
            r#"<workbook xmlns="{MAIN_NAMESPACE}" xmlns:r="{OFFICE_RELATIONSHIPS}"><bookViews>{views}</bookViews><sheets>{sheets}</sheets>{names}</workbook>"#
        )
    }

    const THREE: [&str; 3] = [
        r#"<sheet name="One" sheetId="1" r:id="a"/>"#,
        r#"<sheet name="Two" sheetId="7" state="hidden" r:id="b"/>"#,
        r#"<sheet name="Three" sheetId="3" r:id="c"/>"#,
    ];

    fn unchanged() -> SheetStates {
        SheetStates::default()
    }

    #[test]
    fn what_tells_a_sheet_by_its_place_follows() {
        let names = |of_two: &str, place: usize| {
            format!(
                r#"<definedNames><definedName name="N">Two!$A$1</definedName>{of_two}<definedName name="M" localSheetId="{place}">1</definedName></definedNames>"#
            )
        };
        let of_two = r#"<definedName name="M" localSheetId="1">2</definedName>"#;
        let before = workbook(
            r#"<workbookView firstSheet="2" activeTab="1"/><workbookView activeTab="2"/><workbookView/>"#,
            &THREE.concat(),
            &names(of_two, 2),
        );
        let (after, led_by) = without_listed(&before, &HashSet::from([7]), &unchanged()).unwrap();
        let expected = workbook(
            r#"<workbookView firstSheet="1" activeTab="1"/><workbookView activeTab="1"/><workbookView activeTab="0"/>"#,
            &[THREE[0], THREE[2]].concat(),
            &names("", 1),
        );
        assert_eq!(after, expected);
        assert_eq!(led_by, HashSet::from(["b".to_string()]));
    }

    #[test]
    fn a_window_opens_on_a_visible_sheet_next_to_the_deleted_one() {
        let hidden_last = [THREE[0], THREE[2], THREE[1]];
        for (sheets, active, deleted, expected) in [
            (THREE, 0, 1, 1),
            (THREE, 2, 3, 0),
            (THREE, 9, 3, 0),
            (hidden_last, 9, 1, 0),
        ] {
            let view = |active: usize| format!(r#"<workbookView activeTab="{active}"/>"#);
            let before = workbook(&view(active), &sheets.concat(), "");
            let (after, _) =
                without_listed(&before, &HashSet::from([deleted]), &unchanged()).unwrap();
            assert!(
                after.contains(&view(expected)),
                "{active} {deleted}: {after}"
            );
        }
    }

    #[test]
    fn the_last_name_takes_the_list_with_it() {
        let names = r#"<definedNames><definedName name="M" localSheetId="0">2</definedName></definedNames>"#;
        let before = workbook("", &THREE.concat(), names);
        let (after, _) = without_listed(&before, &HashSet::from([1]), &unchanged()).unwrap();
        assert_eq!(after, workbook("", &[THREE[1], THREE[2]].concat(), ""));
    }

    #[test]
    fn a_list_that_is_not_certain_is_refused() {
        let foreign = r#"<f:x xmlns:f="urn:f" localSheetId="1"/>"#;
        let view =
            r#"<customWorkbookViews><customWorkbookView activeSheetId="7"/></customWorkbookViews>"#;
        let far = r#"<definedNames><definedName name="M" localSheetId="5">2</definedName></definedNames>"#;
        for (sheets, more, ids) in [
            (THREE.concat(), "", vec![8]),
            (THREE.concat(), "", vec![1, 3, 7]),
            (THREE.concat(), foreign, vec![7]),
            (THREE.concat(), view, vec![7]),
            (THREE.concat(), far, vec![7]),
            (THREE.concat().replace(r#" r:id="b""#, ""), "", vec![7]),
            // The sheet that stays would lose its part.
            (THREE.concat().replace(r#""b""#, r#""a""#), "", vec![7]),
        ] {
            let text = workbook("", &sheets, more);
            let error =
                without_listed(&text, &ids.into_iter().collect(), &unchanged()).unwrap_err();
            assert!(is_cannot_splice(&error), "{error}");
        }
    }

    #[test]
    fn only_the_parts_nothing_else_points_at_go() {
        const PARTS: [&str; 10] = [
            "workbook", "one", "two", "drawing", "chart", "image", "pivot", "cache", "records",
            "other",
        ];
        let at = |name: &str| PARTS.iter().position(|part| *part == name).unwrap();
        let of = |names: &[&str]| names.iter().map(|name| at(name)).collect::<HashSet<_>>();
        let points_at = [
            ("workbook", of(&["two", "cache"])),
            ("one", of(&["drawing", "pivot", "two"])),
            ("drawing", of(&["chart", "image"])),
            ("pivot", of(&["cache"])),
            ("cache", of(&["records"])),
            ("two", of(&["other"])),
            ("other", of(&["image"])),
        ];
        let mut links = Links {
            points_at: points_at.map(|(from, to)| (at(from), to)).into(),
            from_no_entry: HashSet::new(),
        };
        let workbook = at("workbook");
        let gone = links.left_alone(&of(&["one"]), workbook).unwrap();
        assert_eq!(gone, of(&["one", "drawing", "chart", "pivot"]));
        let error = links.left_alone(&of(&["two"]), workbook).unwrap_err();
        assert!(is_cannot_splice(&error), "{error}");

        links.from_no_entry = of(&["chart"]);
        let gone = links.left_alone(&of(&["one"]), workbook).unwrap();
        assert_eq!(gone, of(&["one", "drawing", "pivot"]));
    }

    #[test]
    fn a_part_that_tells_a_sheet_by_its_number_is_refused() {
        let text = r#"<Relationships><Relationship Id="a" Type="http://schemas.microsoft.com/office/2007/relationships/slicerCache" Target="slicerCaches/slicerCache1.xml"/></Relationships>"#;
        let error = relationships(WORKBOOK_PART, text, |_| Some(()))
            .err()
            .unwrap();
        assert!(is_cannot_splice(&error), "{error}");
    }

    #[test]
    fn relationships_past_the_cap_are_refused() {
        let text = " ".repeat(MAX_RELATIONSHIPS_BYTES + 1);
        let error = relationships("a", &text, |_| Some(())).err().unwrap();
        assert!(is_cannot_splice(&error), "{error}");
    }

    #[test]
    fn two_entries_of_one_part_and_relationships_no_check_saw_are_refused() {
        let entries = |names: &[&str]| Entries::new(names.iter().map(|n| n.to_string()).collect());
        let sheet = "xl/worksheets/_rels/sheet1.xml.rels";
        let sound = entries(&["xl/", "xl/worksheets/Sheet1.xml", sheet]).unwrap();
        assert_eq!(sound.at("/xl/worksheets/sheet1.xml"), Some(1));
        for odd in [
            "xl/worksheets/./_rels/sheet1.xml.rels",
            "xl/worksheets/_rels/SHEET1.xml.rels",
            "xl/worksheets/_rels/z%2Erels",
            "xl/worksheets/_rels/z.rels#x",
        ] {
            let error = entries(&[sheet, odd]).err().unwrap();
            assert!(is_cannot_splice(&error), "{odd}: {error}");
        }
    }

    #[test]
    fn relationships_belong_to_the_part_their_name_tells() {
        assert_eq!(source_of("_rels/.rels").unwrap(), "");
        let sheet = "xl/worksheets/_rels/sheet1.xml.rels";
        assert_eq!(source_of(sheet).unwrap(), "xl/worksheets/sheet1.xml");
        for odd in ["a.rels", "xl/a_rels/b.rels", "xl/sheet1.xml.rels"] {
            assert!(is_cannot_splice(&source_of(odd).unwrap_err()), "{odd}");
        }
    }

    // A save of `sheet2` deleted, whose relationships are `of_two`.
    fn removal(of_two: &str) -> io::Result<Removal> {
        removal_beside("<chart/>", of_two, &HashMap::new())
    }

    // The same with `chart` for the chart part, and `rewritten` for what the save writes.
    fn removal_beside(
        chart: &str,
        of_two: &str,
        rewritten: &HashMap<String, Vec<u8>>,
    ) -> io::Result<Removal> {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let link = |id: &str, to: &str| format!(r#"<Relationship Id="{id}" Target="{to}"/>"#);
        let list = |links: &str| format!("<Relationships>{links}</Relationships>");
        let listed = list(&format!(
            "{}{}",
            link("a", "worksheets/sheet1.xml"),
            link("b", "worksheets/sheet2.xml")
        ));
        let sheet = format!(r#"<worksheet xmlns="{MAIN_NAMESPACE}"><sheetData/></worksheet>"#);
        let entries = [
            (CONTENT_TYPES_PART, "<Types/>".to_string()),
            ("_rels/.rels", list(&link("a", "xl/workbook.xml"))),
            (WORKBOOK_PART, workbook("", &THREE[..2].concat(), "")),
            (WORKBOOK_RELS_PART, listed),
            (STYLES_PART, "<styleSheet/>".to_string()),
            ("docProps/custom.xml", "<Properties/>".to_string()),
            ("xl/worksheets/sheet1.xml", sheet.clone()),
            ("xl/worksheets/_rels/sheet1.xml.rels", list("")),
            ("xl/worksheets/sheet2.xml", sheet),
            (
                "xl/worksheets/_rels/sheet2.xml.rels",
                list(&link("a", of_two)),
            ),
            ("xl/charts/chart1.xml", chart.to_string()),
        ];
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for (name, text) in entries {
            zip.start_file(name, zip::write::FileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let removed = RemovedSheet {
            sheet_id: 7,
            name: "Two".to_string(),
            part: "xl/worksheets/sheet2.xml".to_string(),
        };
        let worksheets = HashSet::from(["xl/worksheets/sheet1.xml"]);
        BasePackage::open(&path).unwrap().without_sheets(
            &[removed],
            &unchanged(),
            &worksheets,
            &HashSet::new(),
            rewritten,
        )
    }

    #[test]
    fn a_part_that_reads_a_deleted_sheet_stays_only_as_it_is_written_without_it() {
        let chart = |formula: &str| format!("<chart><f>{formula}</f></chart>");
        let written = |formula: &str| {
            HashMap::from([(
                "xl/charts/chart1.xml".to_string(),
                chart(formula).into_bytes(),
            )])
        };
        let to_no_part = "../charts/none.xml";
        let removal = |in_file: &str, rewritten: HashMap<String, Vec<u8>>| {
            removal_beside(&chart(in_file), to_no_part, &rewritten)
        };
        assert!(removal("One!A1", HashMap::new()).is_ok());
        assert!(removal("Two!A1", written("#REF!")).is_ok());
        assert!(removal("One:Two!A1", written("SUM(One!A1)")).is_ok());
        for refused in [
            removal("Two!A1", HashMap::new()),
            removal("Two!A1", written("Two!A1+1")),
            removal("Two!A1", written("One:Two!A1")),
            removal("One:Two!A1", HashMap::new()),
            removal("One:Two!A1", written("One:Two!A1")),
        ] {
            assert!(is_cannot_splice(&refused.unwrap_err()));
        }
    }

    #[test]
    fn a_sheet_takes_its_chart_but_never_a_part_the_file_needs() {
        let Removal::Done { mut dropped, .. } = removal("../charts/chart1.xml").unwrap() else {
            panic!("no sheet reads the deleted one");
        };
        dropped.sort();
        let expected = [
            "xl/charts/chart1.xml",
            "xl/worksheets/_rels/sheet2.xml.rels",
            "xl/worksheets/sheet2.xml",
        ];
        assert_eq!(dropped, expected);
        for needed in [
            "/[Content_Types].xml",
            "/_rels/.rels",
            "/xl/_rels/workbook.xml.rels",
            "_rels/sheet1.xml.rels",
            "/xl/styles.xml",
            "/docProps/custom.xml",
        ] {
            let error = removal(needed).unwrap_err();
            assert!(is_cannot_splice(&error), "{needed}: {error}");
        }
    }
}

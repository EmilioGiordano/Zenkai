// Takes sheets out of a package: their entries in the lists, the names that belong to them and
// the parts nothing else points at.

use std::collections::{HashMap, HashSet};
use std::io;
use std::ops::Range;

use crate::base::{
    BasePackage, CONTENT_TYPES_PART, MAIN_NAMESPACE, WORKBOOK_PART, WORKBOOK_RELS_PART, main_child,
    relationships_source,
};
use crate::external_links::OFFICE_RELATIONSHIPS;
use crate::links::resolve;
use crate::sheet_list::{
    attribute_edit, by_place, check_names_follow, check_workbook_follows, edited, parsed,
};
use crate::splice::{RowFormulas, SheetRenames, cannot_splice};

// A sheet of the file, by its `sheetId`, that the workbook does not have any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedSheet {
    pub sheet_id: u32,
    pub name: String,
    pub part: String,
}

#[derive(Debug, Default)]
pub struct Removal {
    // The lists of the package without the sheets.
    pub rewritten: Vec<(String, Vec<u8>)>,
    // The entries that go with them.
    pub dropped: Vec<String>,
}

// What tells a sheet by its number, or a table of it, where this does not look.
const UNFOLLOWED_RELATIONSHIPS: [&str; 5] = [
    "slicercache",
    "timelinecache",
    "revisionheaders",
    "volatiledependencies",
    "powerpivotdata",
];

struct Relationship {
    id: String,
    target: String,
    range: Range<usize>,
}

// The parts of the package the relationships in `text`, of the part `source`, point at.
fn relationships(source: &str, text: &str) -> io::Result<Vec<Relationship>> {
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
        found.push(Relationship {
            id: node.attribute("Id").unwrap_or_default().to_string(),
            target: resolve(source, target)
                .ok_or_else(|| cannot_splice("a relationship that cannot be resolved"))?,
            range: node.range(),
        });
    }
    Ok(found)
}

fn without(text: &str, ranges: impl Iterator<Item = Range<usize>>) -> io::Result<String> {
    edited(text, ranges.map(|range| (range, String::new())).collect())
}

// The workbook part without the sheets of `ids`, and the relationships that led to them.
fn without_listed(text: &str, ids: &HashSet<u32>) -> io::Result<(String, Vec<String>)> {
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
    let mut led_by = Vec::new();
    let mut edits = Vec::new();
    for sheet in &listed {
        let id = sheet
            .attribute("sheetId")
            .map(|id| id.trim().parse::<u32>());
        let Some(Ok(id)) = id else {
            return Err(cannot_splice("a sheet without a number"));
        };
        if !ids.contains(&id) {
            place_now.push(Some(left.len()));
            left.push(matches!(sheet.attribute("state"), None | Some("visible")));
            continue;
        }
        place_now.push(None);
        let relationship = sheet
            .attribute((OFFICE_RELATIONSHIPS, "id"))
            .ok_or_else(|| cannot_splice("a deleted sheet without a relationship"))?;
        led_by.push(relationship.to_string());
        edits.push((sheet.range(), String::new()));
    }
    if led_by.len() != ids.len() || left.is_empty() {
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
                Some(Ok(place)) => match place_now.get(place) {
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
        let active = match place_now.get(place) {
            Some(Some(place)) => *place,
            // As in Excel, the next sheet, or else the one before.
            _ => {
                let next = place_now.iter().skip(place).flatten().copied();
                let before = place_now.iter().take(place).rev().flatten().copied();
                next.chain(before).find(|&at| left[at]).unwrap_or(0)
            }
        };
        edits.push(attribute_edit(text, start, attribute, &active.to_string())?);
        if let Some(Ok(first)) = node
            .attribute("firstSheet")
            .map(|first| first.trim().parse::<usize>())
        {
            let before = place_now.iter().take(first).flatten().count();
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
    // Takes `removed` out of the lists, as `rewritten` holds them or as they are. An error
    // `is_cannot_splice` tells means what the sheets leave behind is not certain, or that a part
    // that stays reads one of them. `worksheets` are the parts whose rows the model writes.
    pub fn without_sheets(
        &mut self,
        removed: &[RemovedSheet],
        worksheets: &HashSet<&str>,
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
        let (workbook, led_by) = without_listed(&workbook, &ids)?;
        let (relationships_name, lists) = self
            .text_of(WORKBOOK_RELS_PART, rewritten)
            .map_err(io::Error::other)?;
        let of_the_workbook = relationships(WORKBOOK_PART, &lists)?;
        let (led, others): (Vec<_>, Vec<_>) = of_the_workbook
            .into_iter()
            .partition(|relationship| led_by.contains(&relationship.id));
        let parts: HashSet<String> = led.iter().map(|led| led.target.clone()).collect();
        let expected: Option<HashSet<String>> = removed
            .iter()
            .map(|sheet| resolve("", &sheet.part))
            .collect();
        if led.len() != removed.len() || expected.as_ref() != Some(&parts) {
            return Err(cannot_splice("the part of a deleted sheet is not certain"));
        }
        let lists = without(&lists, led.into_iter().map(|led| led.range))?;

        let entries = self.part_names().map_err(io::Error::other)?;
        let mut points_at: HashMap<String, Vec<String>> = HashMap::new();
        for name in &entries {
            let source = match resolve("", name) {
                Some(part) if part.ends_with(".rels") => relationships_source(&part),
                _ => continue,
            };
            if source == WORKBOOK_PART {
                continue;
            }
            let (_, text) = self.text_of(name, &in_file).map_err(io::Error::other)?;
            let targets = relationships(&source, &text)?;
            points_at.insert(source, targets.into_iter().map(|to| to.target).collect());
        }
        points_at.insert(
            WORKBOOK_PART.to_string(),
            others.into_iter().map(|to| to.target).collect(),
        );
        let left_alone = left_alone(&parts, &points_at)?;
        let goes = |name: &str| {
            resolve("", name).is_some_and(|part| {
                left_alone.contains(&part)
                    || (part.ends_with(".rels")
                        && left_alone.contains(&relationships_source(&part)))
            })
        };
        let (dropped, stay): (Vec<String>, Vec<String>) =
            entries.into_iter().partition(|name| goes(name));

        for name in stay.iter().filter(|name| **name != workbook_name) {
            let rows = match worksheets.contains(name.as_str()) {
                true => RowFormulas::OfTheModel,
                false => RowFormulas::OfThePart,
            };
            if self.names_any_sheet_of(&gone, name, rows)? {
                return Err(cannot_splice("a part reads a deleted sheet"));
            }
        }

        let (types_name, types) = self
            .text_of(CONTENT_TYPES_PART, rewritten)
            .map_err(io::Error::other)?;
        let document = parsed(&types)?;
        let overrides = document
            .descendants()
            .filter(|node| node.attribute("PartName").is_some_and(goes))
            .map(|node| node.range());
        let types = without(&types, overrides)?;
        Ok(Removal {
            rewritten: vec![
                (workbook_name, workbook.into_bytes()),
                (relationships_name, lists.into_bytes()),
                (types_name, types.into_bytes()),
            ],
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

// The parts `pending` leads to, with them.
fn reached<'a>(
    mut pending: Vec<&'a String>,
    points_at: &'a HashMap<String, Vec<String>>,
) -> HashSet<String> {
    let mut reached = HashSet::new();
    while let Some(part) = pending.pop() {
        if reached.insert(part.clone()) {
            pending.extend(points_at.get(part).into_iter().flatten());
        }
    }
    reached
}

// The parts `removed` leads to that no other part does, and `removed`.
fn left_alone(
    removed: &HashSet<String>,
    points_at: &HashMap<String, Vec<String>>,
) -> io::Result<HashSet<String>> {
    let mut alone = reached(removed.iter().collect(), points_at);
    let from_others = points_at
        .iter()
        .filter(|(source, _)| !alone.contains(*source))
        .flat_map(|(_, targets)| targets);
    let shared = reached(from_others.collect(), points_at);
    // A link may lead from the sheet back to the workbook, which then is not among the others.
    let workbook = WORKBOOK_PART.to_string();
    let listed = reached(vec![&workbook], points_at);
    if removed
        .iter()
        .any(|part| shared.contains(part) || listed.contains(part))
    {
        return Err(cannot_splice("another part points at a deleted sheet"));
    }
    alone.retain(|part| !shared.contains(part) && !listed.contains(part));
    Ok(alone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::is_cannot_splice;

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
        let (after, led_by) = without_listed(&before, &HashSet::from([7])).unwrap();
        let expected = workbook(
            r#"<workbookView firstSheet="1" activeTab="1"/><workbookView activeTab="1"/><workbookView activeTab="0"/>"#,
            &[THREE[0], THREE[2]].concat(),
            &names("", 1),
        );
        assert_eq!(after, expected);
        assert_eq!(led_by, ["b"]);
    }

    #[test]
    fn a_window_opens_on_a_visible_sheet_next_to_the_deleted_one() {
        for (active, deleted, expected) in [(0, 1, 1), (2, 3, 0), (9, 3, 0)] {
            let view = |active: usize| format!(r#"<workbookView activeTab="{active}"/>"#);
            let before = workbook(&view(active), &THREE.concat(), "");
            let (after, _) = without_listed(&before, &HashSet::from([deleted])).unwrap();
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
        let (after, _) = without_listed(&before, &HashSet::from([1])).unwrap();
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
        ] {
            let text = workbook("", &sheets, more);
            let error = without_listed(&text, &ids.into_iter().collect()).unwrap_err();
            assert!(is_cannot_splice(&error), "{error}");
        }
    }

    #[test]
    fn only_the_parts_nothing_else_points_at_go() {
        let part = |name: &str| name.to_string();
        let points_at = HashMap::from([
            (part(WORKBOOK_PART), vec![part("two"), part("cache")]),
            (
                part("one"),
                vec![part("drawing"), part("pivot"), part("two")],
            ),
            (part("drawing"), vec![part("chart"), part("image")]),
            (part("pivot"), vec![part("cache")]),
            (part("cache"), vec![part("records")]),
            (part("two"), vec![part("other")]),
            (part("other"), vec![part("image")]),
        ]);
        let gone = left_alone(&HashSet::from([part("one")]), &points_at).unwrap();
        let expected = ["one", "drawing", "chart", "pivot"].map(part);
        assert_eq!(gone, HashSet::from(expected));

        let error = left_alone(&HashSet::from([part("two")]), &points_at).unwrap_err();
        assert!(is_cannot_splice(&error), "{error}");
    }

    #[test]
    fn a_part_that_tells_a_sheet_by_its_number_is_refused() {
        let text = r#"<Relationships><Relationship Id="a" Type="http://schemas.microsoft.com/office/2007/relationships/slicerCache" Target="slicerCaches/slicerCache1.xml"/></Relationships>"#;
        let error = relationships(WORKBOOK_PART, text).err().unwrap();
        assert!(is_cannot_splice(&error), "{error}");
    }
}

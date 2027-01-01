// The sheets the workbook part lists, and the summary of them in the document properties.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::ops::Range;

use ironcalc::base::types::SheetState;
use ironcalc::base::with_sheets_renamed_among;

use crate::base::{MAIN_NAMESPACE, WORKBOOK_PART, main_child, spliced, tag_prefix};
use crate::external_links::{
    CONTENT_TYPES, OFFICE_RELATIONSHIPS, PACKAGE_RELATIONSHIPS, PackageLists, before_the_end,
};
use crate::links::{relationships_part, resolve};
use crate::splice::{
    SheetRenames, attributes, cannot_splice, escaped, is_utf8_after, with_sheets_renamed_in_xml,
};

// A sheet of the file, by its `sheetId`, that a save writes under another name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenamedSheet {
    pub sheet_id: u32,
    pub old: String,
    pub new: String,
}

// A visible worksheet a save puts after the ones of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddedSheet {
    pub sheet_id: u32,
    pub name: String,
    pub part: String,
}

// The sheets that were hidden or shown, by their `sheetId`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SheetStates {
    pub changed: Vec<(u32, SheetState)>,
    // The sheet a window opens on instead of a hidden one.
    pub instead: Option<u32>,
}

const WORKSHEET_CONTENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";

// `text` with each range replaced by its text, once they are known to be apart.
pub(crate) fn edited(text: &str, mut edits: Vec<(Range<usize>, String)>) -> io::Result<String> {
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    if edits.windows(2).any(|pair| pair[1].0.start < pair[0].0.end) {
        return Err(cannot_splice("the places to write in a part overlap"));
    }
    String::from_utf8(spliced(text, edits)).map_err(cannot_splice)
}

// The names written go in as UTF-8.
pub(crate) fn parsed(text: &str) -> io::Result<roxmltree::Document<'_>> {
    let start = text.trim_start_matches('\u{feff}');
    let declaration = start.find("?>").map_or("", |end| &start[..end + 2]);
    if !is_utf8_after(declaration.as_bytes()) {
        return Err(cannot_splice("a part in an encoding other than UTF-8"));
    }
    roxmltree::Document::parse(text).map_err(cannot_splice)
}

// Where the value of the attribute `name`, written without a prefix, is in the text whose
// start tag starts at `at`.
fn attribute_value(text: &str, at: usize, name: &str) -> io::Result<Option<Range<usize>>> {
    let held = attributes(&text.as_bytes()[at..])?;
    let found = held
        .into_iter()
        .find(|held| text[at..][held.name.clone()] == *name);
    Ok(found.map(|held| at + held.value.start..at + held.value.end))
}

// Whether a reader takes the name as it is: some characters have no place in XML, and Excel
// reads `_x0041_` as the character it numbers.
fn is_plain(name: &str) -> bool {
    let numbers_a_character = name.as_bytes().windows(7).any(|bytes| {
        bytes.starts_with(b"_x")
            && bytes[6] == b'_'
            && bytes[2..6].iter().all(u8::is_ascii_hexdigit)
    });
    !numbers_a_character
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{FFFE}' | '\u{FFFF}'))
}

pub(crate) fn with_sheet_names(text: &str, renamed: &[RenamedSheet]) -> io::Result<String> {
    let document = parsed(text)?;
    let sheets = main_child(&document, "sheets")
        .map_err(cannot_splice)?
        .ok_or_else(|| cannot_splice("the workbook part lists no sheets"))?;
    let listed: Vec<_> = sheets
        .children()
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "sheet")))
        .collect();
    let mut names: Vec<&str> = listed
        .iter()
        .map(|sheet| sheet.attribute("name").unwrap_or_default())
        .collect();
    let mut edits = Vec::with_capacity(renamed.len());
    for RenamedSheet { sheet_id, old, new } in renamed {
        let id = sheet_id.to_string();
        let mut with_id = (0..listed.len()).filter(|&at| {
            listed[at]
                .attribute("sheetId")
                .is_some_and(|held| held.trim() == id)
        });
        let (Some(at), None) = (with_id.next(), with_id.next()) else {
            return Err(cannot_splice("a renamed sheet is not listed once"));
        };
        let named_so = listed.iter().filter(|sheet| {
            sheet.attribute("name").map(str::to_uppercase) == Some(old.to_uppercase())
        });
        if listed[at].attribute("name") != Some(old) || named_so.count() != 1 || !is_plain(new) {
            return Err(cannot_splice("the names of the sheets are not certain"));
        }
        names[at] = new;
        let value = attribute_value(text, listed[at].range().start, "name")?
            .ok_or_else(|| cannot_splice("a sheet without a name"))?;
        edits.push((value, escaped(new)));
    }
    let distinct: HashSet<String> = names.iter().map(|name| name.to_uppercase()).collect();
    if distinct.len() != names.len() {
        return Err(cannot_splice("two sheets would have one name"));
    }
    edited(text, edits)
}

// The model writes the defined names, so a renamed or a deleted sheet may be named in them, where a save can
// read it, and nowhere else.
pub(crate) fn check_workbook_follows(text: &str, renames: &SheetRenames) -> io::Result<()> {
    let document = parsed(text)?;
    let sheets = main_child(&document, "sheets").map_err(cannot_splice)?;
    let listed = sheets.into_iter().flat_map(|sheets| sheets.children());
    let renames = &renames.among(listed.filter_map(|sheet| sheet.attribute("name")));
    with_sheets_renamed_in_xml(text, renames)?;
    let names = main_child(&document, "definedNames").map_err(cannot_splice)?;
    let without_names = names.map(|names| (names.range(), String::new()));
    let rest = edited(text, without_names.into_iter().collect())?;
    match with_sheets_renamed_in_xml(&rest, renames)? {
        Some(_) => Err(cannot_splice(
            "the workbook part names a renamed sheet outside its defined names",
        )),
        None => Ok(()),
    }
}

// The sheets each defined name reads, in order, by the name and the sheet it belongs to.
type SheetsRead = HashMap<(String, Option<String>), Vec<String>>;

fn sheets_read_by_names(
    document: &roxmltree::Document<'_>,
    renames: &SheetRenames,
) -> io::Result<SheetsRead> {
    let children = |list: &str, element: &'static str| {
        let list = main_child(document, list).map_err(cannot_splice)?;
        let nodes = list.into_iter().flat_map(|list| list.children());
        Ok::<Vec<_>, io::Error>(
            nodes
                .filter(|node| node.has_tag_name((MAIN_NAMESPACE, element)))
                .collect(),
        )
    };
    let sheets = children("sheets", "sheet")?;
    let mut read = HashMap::new();
    for name in children("definedNames", "definedName")? {
        let text: String = name
            .descendants()
            .filter(roxmltree::Node::is_text)
            .filter_map(|node| node.text())
            .collect();
        let named = RefCell::new(Vec::new());
        let note = |sheet: &str| {
            named.borrow_mut().push(sheet.to_string());
            None
        };
        let certain = with_sheets_renamed_among(&text, note, |_| true);
        if certain.is_none() && renames.mentioned_in(&text) {
            return Err(cannot_splice(
                "a defined name that reads a renamed sheet and cannot be read",
            ));
        }
        let owner = name
            .attribute("localSheetId")
            .and_then(|place| sheets.get(place.trim().parse::<usize>().ok()?))
            .and_then(|sheet| sheet.attribute("sheetId"))
            .map(str::to_string);
        let key = name.attribute("name").unwrap_or_default().to_lowercase();
        read.insert((key, owner), named.into_inner());
    }
    Ok(read)
}

// Refuses `written`, a workbook part with its names as the model has them, when one still reads a
// sheet by the name it had `in_file`.
pub(crate) fn check_names_follow(
    in_file: &str,
    written: &str,
    renames: &SheetRenames,
) -> io::Result<()> {
    let (in_file, written) = (parsed(in_file)?, parsed(written)?);
    let before = sheets_read_by_names(&in_file, renames)?;
    let listed: HashSet<String> = main_child(&written, "sheets")
        .map_err(cannot_splice)?
        .into_iter()
        .flat_map(|sheets| sheets.children())
        .filter_map(|sheet| Some(sheet.attribute("name")?.to_uppercase()))
        .collect();
    for (name, sheets) in sheets_read_by_names(&written, renames)? {
        let before = before
            .get(&name)
            .filter(|before| before.len() == sheets.len());
        for (at, sheet) in sheets.iter().enumerate() {
            let sheet = sheet.to_uppercase();
            let Some(new) = renames.new_name(&sheet) else {
                continue;
            };
            // Another sheet may have the old name now, so only the place tells that one apart.
            let stayed = before.is_some_and(|before| before[at].to_uppercase() == sheet)
                && new.to_uppercase() != sheet;
            if stayed || !listed.contains(&sheet) {
                return Err(cannot_splice(
                    "a defined name did not follow a renamed sheet",
                ));
            }
        }
    }
    Ok(())
}

impl PackageLists {
    // Lists `added` after the sheets the workbook has. `taken` holds the parts of the package.
    pub fn add_sheets(&mut self, added: &[AddedSheet], taken: &[String]) -> io::Result<()> {
        let types = parsed(&self.content_types)?;
        let taken = known_parts(taken, &types, &parsed(&self.relationships)?);
        let is_taken = |part: &str| taken.contains(&part.to_ascii_lowercase());
        if added
            .iter()
            .any(|sheet| is_taken(&sheet.part) || is_taken(&relationships_part(&sheet.part)))
        {
            return Err(cannot_splice("the package has the part of a new sheet"));
        }
        let ids = self.free_ids(added.len())?;
        self.workbook = with_sheets_added(&self.workbook, added, &ids)?;
        let relationships = added.iter().zip(&ids).map(|(sheet, id)| {
            format!(
                r#"<Relationship xmlns="{PACKAGE_RELATIONSHIPS}" Id="{id}" Type="{OFFICE_RELATIONSHIPS}/worksheet" Target="/{}"/>"#,
                sheet.part
            )
        });
        self.relationships =
            before_the_end(&self.relationships, relationships.collect()).map_err(cannot_splice)?;
        let types = added.iter().map(|sheet| {
            format!(
                r#"<Override xmlns="{CONTENT_TYPES}" PartName="/{}" ContentType="{WORKSHEET_CONTENT_TYPE}"/>"#,
                sheet.part
            )
        });
        self.content_types =
            before_the_end(&self.content_types, types.collect()).map_err(cannot_splice)?;
        Ok(())
    }

    fn free_ids(&self, count: usize) -> io::Result<Vec<String>> {
        let document = parsed(&self.relationships)?;
        let held: HashSet<&str> = document
            .descendants()
            .filter_map(|node| node.attribute("Id"))
            .collect();
        let free = (1..)
            .map(|number| format!("rIdSheet{number}"))
            .filter(|id| !held.contains(id.as_str()));
        Ok(free.take(count).collect())
    }
}

// `held`, the parts of the package, and the ones its lists name, which it may lack. In lower
// case and spelled as a reader resolves them.
pub(crate) fn known_parts(
    held: &[String],
    types: &roxmltree::Document,
    relationships: &roxmltree::Document,
) -> HashSet<String> {
    let overridden = types
        .descendants()
        .filter_map(|node| node.attribute("PartName"));
    let targets = relationships.descendants().filter_map(|node| {
        let mode = node.attribute("TargetMode");
        let is_external = mode.is_some_and(|mode| mode.eq_ignore_ascii_case("External"));
        node.attribute("Target").filter(|_| !is_external)
    });
    held.iter()
        .map(String::as_str)
        .chain(overridden)
        .filter_map(|name| resolve("", name))
        .chain(targets.filter_map(|target| resolve(WORKBOOK_PART, target)))
        .collect()
}

fn with_sheets_added(text: &str, added: &[AddedSheet], ids: &[String]) -> io::Result<String> {
    let document = parsed(text)?;
    let sheets = main_child(&document, "sheets")
        .map_err(cannot_splice)?
        .ok_or_else(|| cannot_splice("the workbook part lists no sheets"))?;
    let listed: Vec<_> = sheets
        .children()
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "sheet")))
        .collect();
    let last = listed
        .last()
        .ok_or_else(|| cannot_splice("the workbook part lists no sheets"))?;
    let mut held_ids: HashSet<Option<u32>> = listed
        .iter()
        .map(|sheet| sheet.attribute("sheetId")?.trim().parse().ok())
        .collect();
    let mut names: HashSet<String> = listed
        .iter()
        .filter_map(|sheet| sheet.attribute("name"))
        .map(str::to_uppercase)
        .collect();
    let element = match tag_prefix(&text[last.range()]) {
        Some(prefix) => format!("{prefix}:sheet"),
        None => "sheet".to_string(),
    };
    let mut written = String::new();
    for (sheet, id) in added.iter().zip(ids) {
        // A chart sheet, which the model does not hold, may have the number or the name.
        if !held_ids.insert(Some(sheet.sheet_id))
            || !names.insert(sheet.name.to_uppercase())
            || !is_plain(&sheet.name)
        {
            return Err(cannot_splice("the names of the sheets are not certain"));
        }
        written.push_str(&format!(
            r#"<{element} xmlns:r="{OFFICE_RELATIONSHIPS}" name="{}" sheetId="{}" r:id="{id}"/>"#,
            escaped(&sheet.name),
            sheet.sheet_id
        ));
    }
    let at = last.range().end;
    edited(text, vec![(at..at, written)])
}

// Where an attribute goes that the element whose start tag is at `start` does not have.
fn after_the_name(text: &str, start: usize) -> io::Result<usize> {
    text[start..]
        .find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>'))
        .map(|end| start + end)
        .ok_or_else(|| cannot_splice("an element without an end"))
}

pub(crate) fn attribute_edit(
    text: &str,
    start: usize,
    name: &str,
    value: &str,
) -> io::Result<(Range<usize>, String)> {
    if let Some(held) = attribute_value(text, start, name)? {
        return Ok((held, value.to_string()));
    }
    let at = after_the_name(text, start)?;
    Ok((at..at, format!(r#" {name}="{value}""#)))
}

fn windows<'a, 'input>(
    document: &'a roxmltree::Document<'input>,
) -> io::Result<Vec<roxmltree::Node<'a, 'input>>> {
    let list = main_child(document, "bookViews").map_err(cannot_splice)?;
    let nodes = list.into_iter().flat_map(|list| list.children());
    Ok(nodes
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "workbookView")))
        .collect())
}

fn active_place(window: &roxmltree::Node<'_, '_>) -> Option<usize> {
    let place = window.attribute("activeTab").unwrap_or("0");
    place.trim().parse().ok()
}

// Far past the windows anyone opens on a workbook. Every sheet has a view for each of them.
const MAX_WINDOWS: usize = 256;

// The `sheetId` of the sheet each window opens on in `text`, the workbook part, the first one
// when it lists no windows. It may be the one of a chart sheet. `None` when the part does not tell.
// Windows past `MAX_WINDOWS` are left out.
pub fn active_sheets(text: &str) -> io::Result<Vec<Option<u32>>> {
    let document = parsed(text)?;
    let windows = windows(&document)?;
    let mut places: Vec<_> = windows.iter().take(MAX_WINDOWS).map(active_place).collect();
    if places.is_empty() {
        places.push(Some(0));
    }
    let sheets = main_child(&document, "sheets").map_err(cannot_splice)?;
    let listed: Vec<Option<u32>> = sheets
        .into_iter()
        .flat_map(|sheets| sheets.children())
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "sheet")))
        .map(|sheet| sheet.attribute("sheetId")?.trim().parse().ok())
        .collect();
    let active = places
        .into_iter()
        .map(|place| listed.get(place?).copied().flatten());
    Ok(active.collect())
}

// `text`, the workbook part, with its first window opening on the sheet `id`.
pub fn with_first_window_on(text: &str, id: u32) -> io::Result<String> {
    let document = parsed(text)?;
    let windows = windows(&document)?;
    let window = windows
        .first()
        .ok_or_else(|| cannot_splice("the workbook part lists no windows"))?;
    let sheets = main_child(&document, "sheets").map_err(cannot_splice)?;
    let listed = sheets
        .into_iter()
        .flat_map(|sheets| sheets.children())
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "sheet")));
    let mut places = listed.enumerate().filter(|(_, sheet)| {
        let held = sheet
            .attribute("sheetId")
            .map(|held| held.trim().parse::<u32>());
        held == Some(Ok(id))
    });
    let (Some((place, _)), None) = (places.next(), places.next()) else {
        return Err(cannot_splice("the sheet in front is not listed once"));
    };
    let start = window.range().start;
    let edit = attribute_edit(text, start, "activeTab", &place.to_string())?;
    edited(text, vec![edit])
}

impl SheetStates {
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty()
    }

    // `text`, the workbook part, with them. Excel cannot show a hidden sheet, so every window
    // that has one active gets the one of `instead`.
    pub fn written_in(&self, text: &str) -> io::Result<String> {
        let document = parsed(text)?;
        let sheets = main_child(&document, "sheets")
            .map_err(cannot_splice)?
            .ok_or_else(|| cannot_splice("the workbook part lists no sheets"))?;
        let listed: Vec<_> = sheets
            .children()
            .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "sheet")))
            .collect();
        let place_of = |id: u32| {
            let id = id.to_string();
            let mut with_id = (0..listed.len()).filter(|&at| {
                let held = listed[at].attribute("sheetId");
                held.is_some_and(|held| held.trim() == id)
            });
            match (with_id.next(), with_id.next()) {
                (Some(at), None) => Ok(at),
                _ => Err(cannot_splice("a hidden or shown sheet is not listed once")),
            }
        };
        let mut edits = Vec::with_capacity(self.changed.len());
        let mut visible: Vec<bool> = listed
            .iter()
            .map(|sheet| matches!(sheet.attribute("state"), None | Some("visible")))
            .collect();
        for (id, state) in &self.changed {
            let at = place_of(*id)?;
            visible[at] = *state == SheetState::Visible;
            let start = listed[at].range().start;
            edits.push(attribute_edit(text, start, "state", &state.to_string())?);
        }
        let windows = windows(&document)?;
        if windows.is_empty() && visible.first() != Some(&true) {
            return Err(cannot_splice("the workbook part names no active sheet"));
        }
        let instead = self.instead.map(place_of).transpose()?;
        for window in windows {
            if active_place(&window).and_then(|at| visible.get(at)) == Some(&true) {
                continue;
            }
            let Some(active) = instead.filter(|&at| visible[at]) else {
                return Err(cannot_splice("which sheet is active is not certain"));
            };
            let start = window.range().start;
            edits.push(attribute_edit(
                text,
                start,
                "activeTab",
                &active.to_string(),
            )?);
        }
        edited(text, edits)
    }
}

type ByPlace<'a, 'input> = Vec<(roxmltree::Node<'a, 'input>, &'static str)>;

// The names and the windows of the workbook part, which tell a sheet by its place in the list, and
// the attribute that does.
pub(crate) fn by_place<'a, 'input>(
    document: &'a roxmltree::Document<'input>,
) -> io::Result<ByPlace<'a, 'input>> {
    let mut placed = Vec::new();
    for (list, element, attribute) in [
        ("definedNames", "definedName", "localSheetId"),
        ("bookViews", "workbookView", "activeTab"),
    ] {
        let list = main_child(document, list).map_err(cannot_splice)?;
        let elements = list.into_iter().flat_map(|list| list.children());
        placed.extend(
            elements
                .filter(|node| node.has_tag_name((MAIN_NAMESPACE, element)))
                .map(|node| (node, attribute)),
        );
    }
    // Any other that tells a sheet by its place, such as one a foreign element wraps, would stay
    // as it was.
    let found = document.descendants().filter(|node| {
        ["definedName", "workbookView"].contains(&node.tag_name().name())
            || node.has_attribute("localSheetId")
            || node.has_attribute("activeTab")
    });
    if found.count() != placed.len() {
        return Err(cannot_splice("the order of the sheets is not certain"));
    }
    Ok(placed)
}

// `text`, the workbook part, listing its sheets by the ids of `order`, with what tells a sheet by
// its place in the list following it.
pub fn with_sheets_in_order(text: &str, order: &[u32]) -> io::Result<String> {
    let document = parsed(text)?;
    let sheets = main_child(&document, "sheets")
        .map_err(cannot_splice)?
        .ok_or_else(|| cannot_splice("the workbook part lists no sheets"))?;
    let listed: Vec<_> = sheets
        .children()
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "sheet")))
        .collect();
    let mut places = HashMap::with_capacity(order.len());
    for (place, id) in order.iter().enumerate() {
        places.insert(*id, place);
    }
    // A chart sheet, which the model does not hold, has no certain place among the others.
    let uncertain = || cannot_splice("the order of the sheets is not certain");
    let mut moved_to = Vec::with_capacity(listed.len());
    for sheet in &listed {
        let id = sheet.attribute("sheetId").map(|id| id.trim().parse());
        let Some(Ok(id)) = id else {
            return Err(uncertain());
        };
        moved_to.push(places.remove(&id).ok_or_else(uncertain)?);
    }
    if !places.is_empty() || listed.len() != order.len() {
        return Err(uncertain());
    }
    let mut edits: Vec<(Range<usize>, String)> = listed
        .iter()
        .zip(&moved_to)
        .map(|(sheet, &to)| (listed[to].range(), text[sheet.range()].to_string()))
        .collect();
    let place_after = |place: &str| {
        let place = place.trim().parse::<usize>().ok();
        let place = place.and_then(|place| moved_to.get(place));
        place.copied().ok_or_else(uncertain)
    };
    for (node, attribute) in by_place(&document)? {
        let start = node.range().start;
        match (attribute_value(text, start, attribute)?, attribute) {
            (Some(value), _) => {
                let place = place_after(node.attribute(attribute).unwrap_or_default())?;
                edits.push((value, place.to_string()));
            }
            // The first sheet is active when the view names none.
            (None, "activeTab") => {
                let at = after_the_name(text, start)?;
                edits.push((at..at, format!(r#" activeTab="{}""#, place_after("0")?)));
            }
            (None, _) => {}
        }
    }
    edited(text, edits)
}

// `text`, the extended properties, without the count and the names of the sheets, which say
// nothing the workbook does not. `None` when it holds neither.
pub(crate) fn without_sheet_titles(text: &str) -> Result<Option<Vec<u8>>, roxmltree::Error> {
    let document = roxmltree::Document::parse(text)?;
    let titles: Vec<(Range<usize>, String)> = document
        .root_element()
        .children()
        .filter(|node| matches!(node.tag_name().name(), "HeadingPairs" | "TitlesOfParts"))
        .map(|node| (node.range(), String::new()))
        .collect();
    Ok((!titles.is_empty()).then(|| spliced(text, titles)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::is_cannot_splice;

    fn workbook(sheets: &str) -> String {
        format!(
            r#"<x:workbook xmlns:x="{MAIN_NAMESPACE}"><x:sheets>{sheets}</x:sheets></x:workbook>"#
        )
    }

    fn rename(sheet_id: u32, old: &str, new: &str) -> RenamedSheet {
        RenamedSheet {
            sheet_id,
            old: old.to_string(),
            new: new.to_string(),
        }
    }

    fn states(changed: &[(u32, SheetState)], instead: Option<u32>) -> SheetStates {
        SheetStates {
            changed: changed.to_vec(),
            instead,
        }
    }

    const TWO: &str =
        r#"<x:sheet  sheetId="1" name = 'One' state="hidden"/><x:sheet name="Two" sheetId="7"/>"#;

    #[test]
    fn only_the_names_change() {
        let renamed = with_sheet_names(
            &workbook(TWO),
            &[rename(1, "One", "Two"), rename(7, "Two", "a'<&\"b")],
        );
        let expected = r#"<x:sheet  sheetId="1" name = 'Two' state="hidden"/><x:sheet name="a&apos;&lt;&amp;&quot;b" sheetId="7"/>"#;
        assert_eq!(renamed.unwrap(), workbook(expected));
    }

    #[test]
    fn a_list_that_is_not_certain_is_refused() {
        let twice = TWO.replace("sheetId=\"7\"", "sheetId=\"1\"");
        let same_name = TWO.replace("Two", "ONE");
        for (sheets, renamed) in [
            (TWO, rename(3, "One", "New")),
            (TWO, rename(1, "Other", "New")),
            (TWO, rename(1, "One", "two")),
            (TWO, rename(1, "One", "a\u{1}")),
            (TWO, rename(1, "One", "_x0041_")),
            (&twice, rename(1, "One", "New")),
            (&same_name, rename(1, "One", "New")),
        ] {
            let error = with_sheet_names(&workbook(sheets), &[renamed]).unwrap_err();
            assert!(is_cannot_splice(&error), "{error}");
        }
    }

    fn with_views(views: &str, sheets: &str) -> String {
        format!(
            r#"<workbook xmlns="{MAIN_NAMESPACE}"><bookViews>{views}</bookViews><sheets>{sheets}</sheets></workbook>"#
        )
    }

    #[test]
    fn a_sheet_is_hidden_and_shown_in_the_list() {
        let before = r#"<sheet name="One" sheetId="1" state="hidden"/><sheet name="Two" sheetId="7"/><sheet name="Three" sheetId="3"/>"#;
        let after = r#"<sheet name="One" sheetId="1" state="visible"/><sheet state="veryHidden" name="Two" sheetId="7"/><sheet name="Three" sheetId="3"/>"#;
        let view = r#"<workbookView activeTab="2"/>"#;
        let changed = [(1, SheetState::Visible), (7, SheetState::VeryHidden)];
        let written = states(&changed, None).written_in(&with_views(view, before));
        assert_eq!(written.unwrap(), with_views(view, after));
    }

    #[test]
    fn a_window_whose_sheet_is_hidden_gets_the_active_one() {
        let sheets = r#"<sheet name="One" sheetId="1"/><sheet name="Two" sheetId="7"/>"#;
        let hidden =
            r#"<sheet state="hidden" name="One" sheetId="1"/><sheet name="Two" sheetId="7"/>"#;
        let hide = states(&[(1, SheetState::Hidden)], Some(7));
        for (before, after) in [
            ("<workbookView/>", r#"<workbookView activeTab="1"/>"#),
            (
                r#"<workbookView activeTab="0"/><workbookView activeTab="1"/>"#,
                r#"<workbookView activeTab="1"/><workbookView activeTab="1"/>"#,
            ),
            (
                r#"<workbookView activeTab="1"/><workbookView activeTab="0"/>"#,
                r#"<workbookView activeTab="1"/><workbookView activeTab="1"/>"#,
            ),
            (
                r#"<workbookView activeTab="9"/>"#,
                r#"<workbookView activeTab="1"/>"#,
            ),
        ] {
            let written = hide.written_in(&with_views(before, sheets)).unwrap();
            assert_eq!(written, with_views(after, hidden));
            let active = active_sheets(&written).unwrap();
            assert!(active.iter().all(|sheet| *sheet == Some(7)), "{active:?}");
        }
    }

    #[test]
    fn the_active_sheets_are_the_ones_the_windows_name() {
        let sheets = r#"<sheet name="One" sheetId="1"/><sheet name="Two" sheetId="7"/>"#;
        for (view, active) in [
            ("", vec![Some(1)]),
            ("<workbookView/>", vec![Some(1)]),
            (
                r#"<workbookView activeTab="1"/><workbookView/>"#,
                vec![Some(7), Some(1)],
            ),
            (r#"<workbookView activeTab="2"/>"#, vec![None]),
            (r#"<workbookView activeTab="x"/>"#, vec![None]),
        ] {
            let found = active_sheets(&with_views(view, sheets));
            assert_eq!(found.unwrap(), active, "{view}");
        }
        let many = "<workbookView/>".repeat(MAX_WINDOWS + 1);
        let found = active_sheets(&with_views(&many, sheets)).unwrap();
        assert_eq!(found, vec![Some(1); MAX_WINDOWS]);
    }

    #[test]
    fn a_hidden_sheet_whose_place_is_not_certain_is_refused() {
        let sheets = r#"<sheet name="One" sheetId="1"/><sheet name="Two" sheetId="7"/>"#;
        let twice = sheets.replace('7', "1");
        let first = "<workbookView/>";
        for (view, sheets, states) in [
            (first, sheets, states(&[(1, SheetState::Hidden)], None)),
            (first, sheets, states(&[(1, SheetState::Hidden)], Some(1))),
            (first, sheets, states(&[(3, SheetState::Hidden)], None)),
            ("", sheets, states(&[(1, SheetState::Hidden)], Some(7))),
            (first, &twice, states(&[(1, SheetState::Hidden)], Some(1))),
        ] {
            let error = states.written_in(&with_views(view, sheets)).unwrap_err();
            assert!(is_cannot_splice(&error), "{error}");
        }
    }

    fn lists() -> PackageLists {
        PackageLists {
            workbook: workbook(TWO),
            relationships: format!(
                r#"<Relationships xmlns="{PACKAGE_RELATIONSHIPS}"><Relationship Id="rIdSheet1"/></Relationships>"#
            ),
            content_types: format!(r#"<Types xmlns="{CONTENT_TYPES}"></Types>"#),
        }
    }

    fn added(sheet_id: u32, name: &str) -> AddedSheet {
        AddedSheet {
            sheet_id,
            name: name.to_string(),
            part: "xl/worksheets/sheet3.xml".to_string(),
        }
    }

    #[test]
    fn a_new_sheet_is_listed_last_in_every_part() {
        let mut lists = lists();
        let taken = ["xl/worksheets/sheet1.xml".to_string()];
        lists.add_sheets(&[added(8, "R&D")], &taken).unwrap();
        let document = roxmltree::Document::parse(&lists.workbook).unwrap();
        let sheet = main_child(&document, "sheets")
            .unwrap()
            .and_then(|sheets| sheets.last_child())
            .unwrap();
        assert!(sheet.has_tag_name((MAIN_NAMESPACE, "sheet")));
        assert_eq!(sheet.attribute("name"), Some("R&D"));
        assert_eq!(sheet.attribute("sheetId"), Some("8"));
        assert_eq!(
            sheet.attribute((OFFICE_RELATIONSHIPS, "id")),
            Some("rIdSheet2")
        );
        assert!(lists.relationships.contains(r#"Id="rIdSheet2""#));
        assert!(
            lists
                .content_types
                .contains(r#"PartName="/xl/worksheets/sheet3.xml""#)
        );
    }

    #[test]
    fn a_new_part_the_package_already_names_is_refused() {
        let refused = |lists: &mut PackageLists, taken: &[String]| {
            let error = lists.add_sheets(&[added(8, "New")], taken).unwrap_err();
            assert!(is_cannot_splice(&error), "{error}");
        };
        for held in [
            "xl\\worksheets\\Sheet3.xml",
            "/xl/worksheets/sheet3.xml",
            "xl//./worksheets/sheet3.xml",
            "xl/x/../worksheets/sheet3.xml",
            "xl/worksheets\\_rels/sheet3.xml.rels",
        ] {
            refused(&mut lists(), &[held.to_string()]);
        }
        for name in ["/xl/worksheets/sheet3.xml", "xl/worksheets/SHEET3.xml"] {
            let mut lists = lists();
            lists.content_types = lists
                .content_types
                .replace("</", &format!(r#"<Override PartName="{name}"/></"#));
            refused(&mut lists, &[]);
        }
        for target in ["worksheets/sheet3.xml", "/xl/x/../worksheets/Sheet3.xml"] {
            let mut lists = lists();
            lists.relationships = lists.relationships.replace(
                "</",
                &format!(r#"<Relationship Id="a" Target="{target}"/></"#),
            );
            refused(&mut lists, &[]);
        }
        lists().add_sheets(&[added(8, "New")], &[]).unwrap();
    }

    #[test]
    fn a_workbook_part_in_another_encoding_is_refused() {
        let declared = |sheets: &str| {
            let part = workbook(sheets);
            format!(r#"<?xml version="1.0" encoding="windows-1252"?>{part}"#)
        };
        let mut added_to = lists();
        added_to.workbook = declared(TWO);
        for error in [
            with_sheet_names(&declared(TWO), &[rename(1, "One", "Año")]).unwrap_err(),
            with_sheets_in_order(&declared(TWO), &[7, 1]).unwrap_err(),
            added_to.add_sheets(&[added(8, "Año")], &[]).unwrap_err(),
        ] {
            assert!(is_cannot_splice(&error), "{error}");
        }
    }

    #[test]
    fn a_new_sheet_that_meets_what_the_package_has_is_refused() {
        let rels = "xl/worksheets/_rels/SHEET3.xml.rels".to_string();
        for (sheet, taken) in [
            (added(7, "New"), None),
            (added(8, "two"), None),
            (added(8, "_x0041_"), None),
            (
                added(8, "New"),
                Some("xl/worksheets/Sheet3.xml".to_string()),
            ),
            (added(8, "New"), Some(rels)),
        ] {
            let taken: Vec<String> = taken.into_iter().collect();
            let error = lists().add_sheets(&[sheet], &taken).unwrap_err();
            assert!(is_cannot_splice(&error), "{error}");
        }
    }

    fn listing(sheets: &str, first_view: &str, view: usize, names: [usize; 2]) -> String {
        let [one, two] = names;
        format!(
            r#"<workbook xmlns="{MAIN_NAMESPACE}"><bookViews><workbookView{first_view}/><workbookView activeTab="{view}"/></bookViews><sheets>{sheets}</sheets><definedNames><definedName name="N" localSheetId="{one}">1</definedName><definedName name="M" localSheetId = '{two}'>1</definedName><definedName name="O">1</definedName></definedNames></workbook>"#
        )
    }

    const A: &str = r#"<sheet name="A" sheetId="1"/>"#;
    const B: &str = r#"<sheet name="B" sheetId="7"></sheet>"#;
    const C: &str = r#"<sheet name="C" sheetId="3" state="hidden"/>"#;

    #[test]
    fn what_tells_a_sheet_by_its_place_follows_it() {
        let before = listing(&format!("{A} {B}{C}"), "", 2, [0, 1]);
        let after = with_sheets_in_order(&before, &[7, 3, 1]).unwrap();
        let expected = listing(&format!("{B} {C}{A}"), r#" activeTab="2""#, 1, [2, 0]);
        assert_eq!(after, expected);
    }

    #[test]
    fn an_order_that_is_not_certain_is_refused() {
        let sheets = format!("{A}{B}{C}");
        let twice = format!("{A}{A}{C}");
        for (text, order) in [
            (listing(&sheets, "", 0, [0, 1]), vec![7, 1]),
            (listing(&sheets, "", 0, [0, 1]), vec![7, 1, 4]),
            (listing(&sheets, "", 0, [0, 1]), vec![7, 1, 3, 4]),
            (listing(&twice, "", 0, [0, 1]), vec![3, 1, 7]),
            (listing(&sheets, "", 3, [0, 1]), vec![7, 1, 3]),
            (listing(&sheets, "", 0, [0, 9]), vec![7, 1, 3]),
        ] {
            let error = with_sheets_in_order(&text, &order).unwrap_err();
            assert!(is_cannot_splice(&error), "{error}");
        }
    }

    #[test]
    fn a_place_told_where_a_save_does_not_expect_it_is_refused() {
        let nested = r#"<sheet name="A" sheetId="1"><workbookView activeTab="0"/></sheet>"#;
        let named = r#"<sheet name="A" sheetId="1"><definedName localSheetId="0"/></sheet>"#;
        let foreign = r#"<x:sheet xmlns:x="x" localSheetId="0"/>"#;
        for sheets in [
            format!("{nested}{B}{C}"),
            format!("{named}{B}{C}"),
            format!("{A}{B}{C}{foreign}"),
        ] {
            let text = listing(&sheets, "", 0, [0, 1]);
            let error = with_sheets_in_order(&text, &[7, 1, 3]).unwrap_err();
            assert!(is_cannot_splice(&error), "{error}");
        }
    }

    // `names` with the sheets One and Two listed as `sheets`.
    fn named(sheets: [&str; 2], names: &str) -> String {
        let [first, second] = sheets;
        format!(
            r#"<workbook xmlns="{MAIN_NAMESPACE}"><sheets><sheet name="{first}" sheetId="1"/><sheet name="{second}" sheetId="2"/></sheets><definedNames>{names}</definedNames></workbook>"#
        )
    }

    fn name(formula: &str) -> String {
        format!(r#"<definedName name="N">{formula}</definedName>"#)
    }

    #[test]
    fn a_name_that_keeps_the_old_name_of_a_sheet_is_refused() {
        let renames = SheetRenames::new([("One", "New")]);
        let before = named(["One", "Two"], &name("one!$A$1,Two!$A$1"));
        let check = |formula: &str| {
            let written = named(["New", "Two"], &name(formula));
            check_names_follow(&before, &written, &renames)
        };
        check("New!$A$1,Two!$A$1").unwrap();
        check("Two!$A$1").unwrap();
        check("SUM(New:Two!$A$1)").unwrap();
        for stale in ["one!$A$1,Two!$A$1", "New!$A$1+One!$B$2", "One:Two!$A$1"] {
            assert!(is_cannot_splice(&check(stale).unwrap_err()), "{stale}");
        }
    }

    #[test]
    fn a_name_of_sheets_that_swap_is_told_by_what_it_read() {
        let renames = SheetRenames::new([("One", "Two"), ("Two", "One")]);
        let local = |formulas: [&str; 2]| {
            let [first, second] = formulas;
            format!(
                r#"<definedName name="M" localSheetId="0">{first}</definedName><definedName name="M" localSheetId="1">{second}</definedName>"#
            )
        };
        let before = named(["One", "Two"], &local(["One!$A$1", "two!$A$1"]));
        let check = |formulas| {
            let written = named(["Two", "One"], &local(formulas));
            check_names_follow(&before, &written, &renames)
        };
        check(["Two!$A$1", "One!$A$1"]).unwrap();
        let error = check(["Two!$A$1", "two!$A$1"]).unwrap_err();
        assert!(is_cannot_splice(&error));

        let case_only = SheetRenames::new([("One", "ONE")]);
        let before = named(["One", "Two"], &name("One!$A$1"));
        let written = named(["ONE", "Two"], &name("ONE!$A$1"));
        check_names_follow(&before, &written, &case_only).unwrap();
    }

    #[test]
    fn a_renamed_sheet_named_outside_the_defined_names_is_refused() {
        let renames = SheetRenames::new([("One", "New")]);
        let text = named(["One", "Two"], &name("One!$A$1"));
        check_workbook_follows(&text, &renames).unwrap();
        let several = named(["One", "Two"], &name("SUM(One:Two!$A$1)"));
        check_workbook_follows(&several, &renames).unwrap();
        let of_a_name = named(["One", "Two"], &name("SUM(total:One!$A$1)"));
        let error = check_workbook_follows(&of_a_name, &renames).unwrap_err();
        assert!(is_cannot_splice(&error), "{error}");
        let elsewhere = text.replace("</workbook>", "<x><f>One!$A$1</f></x></workbook>");
        let error = check_workbook_follows(&elsewhere, &renames).unwrap_err();
        assert!(is_cannot_splice(&error), "{error}");
    }

    #[test]
    fn edits_that_overlap_are_refused() {
        let edit = |range: Range<usize>| (range, "x".to_string());
        assert_eq!(edited("abcd", vec![edit(2..3), edit(0..2)]).unwrap(), "xxd");
        assert_eq!(
            edited("abcd", vec![edit(2..3), edit(2..2)]).unwrap(),
            "abxxd"
        );
        for overlapping in [vec![edit(0..3), edit(1..2)], vec![edit(0..2), edit(1..3)]] {
            assert!(is_cannot_splice(&edited("abcd", overlapping).unwrap_err()));
        }
    }

    #[test]
    fn the_titles_of_the_sheets_go_and_the_rest_stays() {
        let kept = "<Properties xmlns:vt=\"v\"><Company>A</Company></Properties>";
        let titles = "<HeadingPairs><vt:vector/></HeadingPairs><TitlesOfParts/>";
        let text = kept.replace("<Company>", &format!("{titles}<Company>"));
        assert_eq!(
            without_sheet_titles(&text).unwrap(),
            Some(kept.as_bytes().to_vec())
        );
        assert_eq!(without_sheet_titles(kept).unwrap(), None);
    }
}

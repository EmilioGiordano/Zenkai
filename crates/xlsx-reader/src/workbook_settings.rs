use std::collections::HashSet;

use roxmltree::{Attribute, Document, Node};

use crate::ReadError;
use crate::base::{MAIN_NAMESPACE, tag_prefix};
use crate::splice::escaped;

const COMPATIBILITY: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
// They stay in memory as long as the workbook. Excel writes about 2 KB of them.
const MAX_SETTINGS_BYTES: usize = 64 * 1024;

type IsValid = fn(&str) -> bool;

// Excel refuses a file with a value outside the schema, so each is checked. The ones of the
// schema that are not here are the engine's to write, or point at a sheet: `date1904`,
// `activeTab` and `firstSheet`.
const SHARING: [(&str, IsValid); 7] = [
    ("readOnlyRecommended", is_flag),
    ("userName", is_text),
    ("reservationPassword", is_short_hex),
    ("algorithmName", is_text),
    ("hashValue", is_base64),
    ("saltValue", is_base64),
    ("spinCount", is_count),
];
const FUNCTION_GROUPS: [(&str, IsValid); 1] = [("builtInGroupCount", is_count)];
const FUNCTION_GROUP: [(&str, IsValid); 1] = [("name", |_| true)];
const PROPERTIES: [(&str, IsValid); 17] = [
    ("showObjects", |value| {
        matches!(value, "all" | "placeholders" | "none")
    }),
    ("showBorderUnselectedTables", is_flag),
    ("filterPrivacy", is_flag),
    ("promptedSolutions", is_flag),
    ("showInkAnnotation", is_flag),
    ("backupFile", is_flag),
    ("saveExternalLinkValues", is_flag),
    ("updateLinks", |value| {
        matches!(value, "userSet" | "never" | "always")
    }),
    ("codeName", is_text),
    ("hidePivotFieldList", is_flag),
    ("showPivotChartFilter", is_flag),
    ("allowRefreshQuery", is_flag),
    ("publishItems", is_flag),
    ("checkCompatibility", is_flag),
    ("autoCompressPictures", is_flag),
    ("refreshAllConnections", is_flag),
    ("defaultThemeVersion", is_count),
];
const VIEW: [(&str, IsValid); 11] = [
    ("visibility", |value| {
        matches!(value, "visible" | "hidden" | "veryHidden")
    }),
    ("minimized", is_flag),
    ("showHorizontalScroll", is_flag),
    ("showVerticalScroll", is_flag),
    ("showSheetTabs", is_flag),
    ("xWindow", is_position),
    ("yWindow", is_position),
    ("windowWidth", is_count),
    ("windowHeight", is_count),
    ("tabRatio", |value| {
        value.parse::<u32>().is_ok_and(|ratio| ratio <= 1000)
    }),
    ("autoFilterDateGrouping", is_flag),
];

// What the name of an attribute holds, or how it ends, that says which part or cells it is about.
const POINTING_NAMES: [&str; 4] = ["sheet", "table", "connection", "range"];
const POINTING_ENDS: [&str; 3] = ["id", "index", "ref"];
// Elements about parts and names that hold no such attribute.
const POINTING_ELEMENTS: [&str; 2] = ["dataModel", "definedNames"];
// What the extensions of a workbook list is reported by the parts they point at.
const REPORTED_BY_PARTS: [&str; 5] = [
    "slicerCaches",
    "timelineCacheRefs",
    "pivotCaches",
    "pivotTableReferences",
    "dataModel",
];

// What the workbook part of a file holds that the engine has no place for and that means the
// same in another file, as the text a save puts in the part the engine writes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WorkbookSettings {
    // Of the root, for the prefixes the others use.
    namespaces: String,
    sharing: String,
    properties: String,
    view: String,
    // A name says by its place here in which group its function is.
    function_groups: String,
    calculation: String,
    recovery: String,
    extensions: String,
}

// Whether a save that writes every part loses an extension that no other kind of content tells
// of, or what keeps others from writing the file.
pub fn loses_workbook_settings(workbook: &Document<'_>) -> bool {
    read(workbook).1 == Outcome::SomeLost
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    AllKept,
    SomeLost,
}

struct Room(usize);

impl Room {
    fn fits(&self, length: usize) -> bool {
        length <= self.0
    }

    fn takes(&mut self, text: &str) -> bool {
        let fits = self.fits(text.len());
        if fits {
            self.0 -= text.len();
        }
        fits
    }
}

// A prefix and its namespace.
type Declared<'a> = (&'a str, &'a str);

fn is_flag(value: &str) -> bool {
    matches!(value, "0" | "1" | "false" | "true")
}

fn is_text(value: &str) -> bool {
    !value.is_empty()
}

fn is_count(value: &str) -> bool {
    value.parse::<u32>().is_ok()
}

fn is_position(value: &str) -> bool {
    value.parse::<i32>().is_ok()
}

fn is_short_hex(value: &str) -> bool {
    value.len() == 4 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_base64(value: &str) -> bool {
    let digits = value.trim_end_matches('=');
    !digits.is_empty()
        && value.len().is_multiple_of(4)
        && value.len() - digits.len() <= 2
        && digits
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
}

impl WorkbookSettings {
    pub(crate) fn of(workbook: &Document<'_>) -> WorkbookSettings {
        read(workbook).0
    }

    // `workbook` is the part as the engine writes it. Each element goes where the schema has it.
    pub(crate) fn put_into(&self, workbook: &mut String) -> Result<(), ReadError> {
        const PROPERTIES_TAG: &str = "<workbookPr";
        const VIEWS_TAG: &str = "<bookViews>";
        if !self.properties.is_empty() && !workbook.contains(PROPERTIES_TAG) {
            add_before(workbook, VIEWS_TAG, "<workbookPr/>")?;
        }
        let first = match workbook.contains(PROPERTIES_TAG) {
            true => PROPERTIES_TAG,
            false => VIEWS_TAG,
        };
        add_before(workbook, first, &self.sharing)?;
        add_after(workbook, PROPERTIES_TAG, &self.properties)?;
        add_after(workbook, "<workbookView", &self.view)?;
        add_before(workbook, "<definedNames>", &self.function_groups)?;
        add_after(workbook, "<calcPr", &self.calculation)?;
        add_before(workbook, "</workbook>", &self.recovery)?;
        add_before(workbook, "</workbook>", &self.extensions)?;
        add_after(workbook, "<workbook", &self.namespaces)
    }
}

fn place_of(text: &str, tag: &str) -> Result<usize, ReadError> {
    text.find(tag)
        .ok_or_else(|| ReadError::Unreadable(format!("the workbook part misses {tag}")))
}

fn add_before(text: &mut String, tag: &str, added: &str) -> Result<(), ReadError> {
    if !added.is_empty() {
        let place = place_of(text, tag)?;
        text.insert_str(place, added);
    }
    Ok(())
}

fn add_after(text: &mut String, tag: &str, added: &str) -> Result<(), ReadError> {
    if !added.is_empty() {
        let place = place_of(text, tag)? + tag.len();
        text.insert_str(place, added);
    }
    Ok(())
}

fn read(workbook: &Document<'_>) -> (WorkbookSettings, Outcome) {
    let root = workbook.root_element();
    if !root.has_tag_name((MAIN_NAMESPACE, "workbook")) {
        return (WorkbookSettings::default(), Outcome::AllKept);
    }
    let mut room = Room(MAX_SETTINGS_BYTES);
    let (namespaces, skippable) = skippable_namespaces(root, &mut room);
    let sharing = child(root, "fileSharing");
    let written_sharing = sharing.and_then(|node| whole_sharing(node, &mut room));
    let loses_sharing = written_sharing.is_none() && sharing.is_some_and(restricts_writing);
    let function_groups = child(root, "functionGroups")
        .and_then(|node| whole_function_groups(node, &mut room))
        .unwrap_or_default();
    let mut of_element = |node: Option<Node<'_, '_>>, known: &[(&str, IsValid)]| {
        node.map(|node| attributes(node, known, &skippable, &mut room))
            .unwrap_or_default()
    };
    let properties = of_element(child(root, "workbookPr"), &PROPERTIES);
    let first_view = child(root, "bookViews").and_then(|views| child(views, "workbookView"));
    let view = of_element(first_view, &VIEW);
    // The engine keeps what the schema gives to this one.
    let calculation = of_element(child(root, "calcPr"), &[]);
    let (extensions, of_extensions) = extensions(root, &skippable, &mut room);
    let settings = WorkbookSettings {
        namespaces,
        sharing: written_sharing.unwrap_or_default(),
        properties,
        view,
        function_groups,
        calculation,
        recovery: recovery(root),
        extensions,
    };
    let outcome = match loses_sharing {
        true => Outcome::SomeLost,
        false => of_extensions,
    };
    (settings, outcome)
}

// All of it or nothing: a part of a password would lock the file with no way to open it.
fn whole_sharing(sharing: Node<'_, '_>, room: &mut Room) -> Option<String> {
    let text = format!("{}/>", whole_start(sharing, &SHARING, room)?);
    room.takes(&text).then_some(text)
}

// All of it or nothing: without one of them the places of the others would change.
fn whole_function_groups(groups: Node<'_, '_>, room: &mut Room) -> Option<String> {
    let mut text = format!("{}>", whole_start(groups, &FUNCTION_GROUPS, room)?);
    for group in groups.children().filter(Node::is_element) {
        if !group.has_tag_name((MAIN_NAMESPACE, "functionGroup")) {
            return None;
        }
        text.push_str(&whole_start(group, &FUNCTION_GROUP, room)?);
        text.push_str("/>");
        if !room.fits(text.len()) {
            return None;
        }
    }
    text.push_str("</functionGroups>");
    room.takes(&text).then_some(text)
}

// The start of its tag, up to the end of its attributes, when all of them can be written.
fn whole_start(node: Node<'_, '_>, known: &[(&str, IsValid)], room: &Room) -> Option<String> {
    let attributes = node.attributes();
    let length: usize = attributes
        .clone()
        .map(|held| held.name().len() + held.value().len())
        .sum();
    let is_valid = attributes
        .clone()
        .all(|attribute| is_known(known, &attribute));
    if !is_valid || !room.fits(length) {
        return None;
    }
    let held: String = attributes
        .map(|attribute| written_attribute(attribute.name(), &attribute))
        .collect();
    Some(format!("<{}{held}", node.tag_name().name()))
}

fn restricts_writing(sharing: Node<'_, '_>) -> bool {
    matches!(sharing.attribute("readOnlyRecommended"), Some("1" | "true"))
        || ["reservationPassword", "hashValue"]
            .iter()
            .any(|name| sharing.attribute(*name).is_some_and(is_text))
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|child| child.has_tag_name((MAIN_NAMESPACE, name)))
}

// Its other attributes say how the last session of Excel ended.
fn recovery(root: Node<'_, '_>) -> String {
    let is_off = root
        .children()
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "fileRecoveryPr")))
        .any(|node| matches!(node.attribute("autoRecover"), Some("0" | "false")));
    match is_off {
        true => r#"<fileRecoveryPr autoRecover="0"/>"#.to_string(),
        false => String::new(),
    }
}

fn declaration((prefix, namespace): Declared<'_>) -> String {
    format!(" xmlns:{prefix}=\"{}\"", escaped(namespace))
}

// The namespaces the root lets a reader skip: Excel takes an attribute it does not know only from
// one of these. With the text that declares them so.
fn skippable_namespaces<'a>(root: Node<'a, '_>, room: &mut Room) -> (String, Vec<Declared<'a>>) {
    let listed = root.attribute((COMPATIBILITY, "Ignorable"));
    let mut found: Vec<Declared<'a>> = Vec::new();
    let mut declarations = String::new();
    for prefix in listed.unwrap_or_default().split_ascii_whitespace() {
        let is_taken = ["mc", "r", "xml"].contains(&prefix)
            || found.iter().any(|(earlier, _)| *earlier == prefix);
        if is_taken {
            continue;
        }
        let Some(namespace) = root.lookup_namespace_uri(Some(prefix)) else {
            continue;
        };
        if !room.fits(namespace.len()) {
            break;
        }
        let written = declaration((prefix, namespace));
        if !room.takes(&written) {
            break;
        }
        declarations.push_str(&written);
        found.push((prefix, namespace));
    }
    if found.is_empty() {
        return (String::new(), found);
    }
    let prefixes: Vec<&str> = found.iter().map(|(prefix, _)| *prefix).collect();
    let text = format!(
        " xmlns:mc=\"{COMPATIBILITY}\" mc:Ignorable=\"{}\"{declarations}",
        prefixes.join(" ")
    );
    (text, found)
}

fn is_known(known: &[(&str, IsValid)], attribute: &Attribute<'_, '_>) -> bool {
    attribute.namespace().is_none()
        && known
            .iter()
            .any(|(name, is_valid)| *name == attribute.name() && is_valid(attribute.value()))
}

fn written_attribute(name: &str, attribute: &Attribute<'_, '_>) -> String {
    format!(" {name}=\"{}\"", escaped(attribute.value()))
}

fn attributes(
    node: Node<'_, '_>,
    known: &[(&str, IsValid)],
    skippable: &[Declared<'_>],
    room: &mut Room,
) -> String {
    let mut text = String::new();
    for attribute in node.attributes() {
        if !room.fits(attribute.name().len() + attribute.value().len()) {
            continue;
        }
        let prefix = skippable
            .iter()
            .find(|(_, namespace)| attribute.namespace() == Some(*namespace))
            .map(|(prefix, _)| prefix);
        let name = match prefix {
            None if is_known(known, &attribute) => attribute.name().to_string(),
            Some(prefix) if !is_revision(&attribute) && !points(&attribute) => {
                format!("{prefix}:{}", attribute.name())
            }
            _ => continue,
        };
        let written = written_attribute(&name, &attribute);
        if room.takes(&written) {
            text.push_str(&written);
        }
    }
    text
}

// Those of Excel that tell one saved state of a file from another.
fn is_revision(attribute: &Attribute<'_, '_>) -> bool {
    attribute
        .namespace()
        .is_some_and(|namespace| namespace.contains("/revision"))
}

fn points(attribute: &Attribute<'_, '_>) -> bool {
    let name = attribute.name().to_ascii_lowercase();
    attribute
        .namespace()
        .is_some_and(|namespace| namespace.ends_with("/relationships"))
        || POINTING_NAMES.iter().any(|held| name.contains(held))
        || POINTING_ENDS.iter().any(|end| name.ends_with(end))
        || attribute.value().contains('!')
}

// The extensions of Excel hold settings in attributes, and texts only for formulas and ranges.
fn points_elsewhere(node: Node<'_, '_>) -> bool {
    let is_written = |text: &str| !text.trim().is_empty();
    (node.is_text() && node.text().is_some_and(is_written))
        || POINTING_ELEMENTS.contains(&node.tag_name().name())
        || node.attributes().any(|attribute| points(&attribute))
}

fn extensions(
    root: Node<'_, '_>,
    skippable: &[Declared<'_>],
    room: &mut Room,
) -> (String, Outcome) {
    let mut kept = String::new();
    let mut outcome = Outcome::AllKept;
    let list = child(root, "extLst").into_iter();
    for extension in list
        .flat_map(|list| list.children())
        .filter(|node| node.has_tag_name((MAIN_NAMESPACE, "ext")))
    {
        if is_bound_to_its_file(extension) {
            let mut elements = extension.children().filter(Node::is_element);
            if elements.any(|node| !REPORTED_BY_PARTS.contains(&node.tag_name().name())) {
                outcome = Outcome::SomeLost;
            }
            continue;
        }
        let written = room
            .fits(extension.range().len())
            .then(|| written_extension(extension, skippable))
            .filter(|text| room.takes(text));
        // The ones after it are not even written out, as there may be many.
        let Some(text) = written else {
            outcome = Outcome::SomeLost;
            break;
        };
        kept.push_str(&text);
    }
    match kept.is_empty() {
        true => (kept, outcome),
        false => (format!("<extLst>{kept}</extLst>"), outcome),
    }
}

// Whether it would say something else, or nothing, in another file.
fn is_bound_to_its_file(extension: Node<'_, '_>) -> bool {
    let text = extension.document().input_text();
    // A name without a prefix is of the main namespace in the part the engine writes.
    let is_main = extension.default_namespace() == Some(MAIN_NAMESPACE);
    let is_bound = |node: Node<'_, '_>| {
        let is_unnamed = node.is_element() && tag_prefix(&text[node.range()]).is_none();
        let takes_outer = node.default_namespace() == extension.default_namespace();
        points_elsewhere(node) || (is_unnamed && takes_outer && !is_main)
    };
    let has_uri_alone = extension.attributes().len() == 1 && extension.has_attribute("uri");
    !has_uri_alone || extension.descendants().skip(1).any(is_bound)
}

fn ends_a_name(c: char) -> bool {
    c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '-' | '.' | '_')
}

fn written_extension(extension: Node<'_, '_>, skippable: &[Declared<'_>]) -> String {
    let text = extension.document().input_text();
    let uri = extension.attribute("uri").unwrap_or_default();
    let elements: String = extension
        .children()
        .filter(Node::is_element)
        .map(|node| &text[node.range()])
        .collect();
    // An open refuses an element with too many attributes around it, so only the prefixes the
    // text uses are declared: in a name, or in a list as the one of mc:Ignorable.
    let words: HashSet<&str> = elements.split(ends_a_name).collect();
    let namespaces: String = extension
        .namespaces()
        .filter_map(|namespace| Some((namespace.name()?, namespace.uri())))
        .filter(|declared| {
            declared.0 != "xml" && !skippable.contains(declared) && words.contains(declared.0)
        })
        .map(declaration)
        .collect();
    format!("<ext uri=\"{}\"{namespaces}>{elements}</ext>", escaped(uri))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::external_links::OFFICE_RELATIONSHIPS;

    const WRITTEN: &str = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><bookViews><workbookView activeTab="0"/></bookViews><sheets/><calcPr/></workbook>"#;

    // What a whole save writes after `calcPr` for a file whose workbook part is `source`.
    fn written_after_names(source: &str) -> String {
        let source = Document::parse(source).unwrap();
        let mut workbook = WRITTEN.to_string();
        WorkbookSettings::of(&source)
            .put_into(&mut workbook)
            .unwrap();
        Document::parse(&workbook).unwrap();
        let after = workbook.split_once("<calcPr/>").unwrap().1;
        after.strip_suffix("</workbook>").unwrap().to_string()
    }

    #[test]
    fn an_extension_takes_along_the_prefixes_declared_outside_it() {
        let source = format!(
            r#"<x:workbook xmlns:x="{MAIN_NAMESPACE}" xmlns:n="urn:n&amp;m"><x:extLst><x:ext uri="1"><n:on a="1"/></x:ext></x:extLst></x:workbook>"#
        );
        assert_eq!(
            written_after_names(&source),
            r#"<extLst><ext uri="1" xmlns:n="urn:n&amp;m"><n:on a="1"/></ext></extLst>"#
        );
    }

    #[test]
    fn a_prefix_that_an_extension_does_not_use_is_not_declared_again() {
        let unused: String = (0..200)
            .map(|n| format!(r#" xmlns:unused{n}="urn:{n}""#))
            .collect();
        let source = format!(
            r#"<workbook xmlns="{MAIN_NAMESPACE}" xmlns:mc="{COMPATIBILITY}" xmlns:r="{OFFICE_RELATIONSHIPS}" xmlns:n="urn:n"{unused}><extLst><ext uri="1"><n:order a="1"/></ext></extLst></workbook>"#
        );
        assert_eq!(
            written_after_names(&source),
            r#"<extLst><ext uri="1" xmlns:n="urn:n"><n:order a="1"/></ext></extLst>"#
        );
    }

    #[test]
    fn an_element_whose_namespace_would_change_is_left_out_and_told() {
        let source = format!(
            r#"<x:workbook xmlns:x="{MAIN_NAMESPACE}"><x:extLst><x:ext uri="1"><on/></x:ext></x:extLst></x:workbook>"#
        );
        assert_eq!(written_after_names(&source), "");
        assert!(loses_workbook_settings(&Document::parse(&source).unwrap()));
    }

    #[test]
    fn an_element_that_declares_its_own_namespace_is_kept_in_a_file_with_prefixes() {
        let source = format!(
            r#"<x:workbook xmlns:x="{MAIN_NAMESPACE}"><x:extLst><x:ext uri="1"><on xmlns="urn:n"><off/></on></x:ext></x:extLst></x:workbook>"#
        );
        let written = written_after_names(&source);
        assert!(
            written.contains(r#"<on xmlns="urn:n"><off/></on>"#),
            "{written}"
        );
    }

    #[test]
    fn what_is_reported_by_the_parts_it_points_at_is_not_told_again() {
        for (inside, is_told) in [
            (
                r#"<n:slicerCaches><n:cache r:id="rId1"/></n:slicerCaches>"#,
                false,
            ),
            (r#"<n:caches><n:cache r:id="rId1"/></n:caches>"#, true),
            (r#"<n:cache on="1"/>"#, false),
            ("", false),
        ] {
            let source = format!(
                r#"<workbook xmlns="{MAIN_NAMESPACE}" xmlns:r="{OFFICE_RELATIONSHIPS}" xmlns:n="urn:n"><extLst><ext uri="1">{inside}</ext></extLst></workbook>"#
            );
            let source = Document::parse(&source).unwrap();
            assert_eq!(loses_workbook_settings(&source), is_told, "{inside}");
        }
    }

    #[test]
    fn the_limit_counts_everything_kept() {
        let source = |length: usize| {
            format!(
                r#"<workbook xmlns="{MAIN_NAMESPACE}"><extLst><ext uri="1"><n xmlns="urn:n" on="{}"/></ext></extLst></workbook>"#,
                "1".repeat(length)
            )
        };
        let around = r#"<ext uri="1"><n xmlns="urn:n" on=""/></ext>"#.len();
        for (length, is_lost) in [
            (MAX_SETTINGS_BYTES - around, false),
            (MAX_SETTINGS_BYTES - around + 1, true),
        ] {
            let source = source(length);
            let parsed = Document::parse(&source).unwrap();
            assert_eq!(loses_workbook_settings(&parsed), is_lost, "{length}");
            assert_eq!(written_after_names(&source).is_empty(), is_lost);
        }
    }

    #[test]
    fn a_password_without_room_for_all_of_it_is_left_out_and_told() {
        let source = |name: &str| {
            format!(
                r#"<workbook xmlns="{MAIN_NAMESPACE}"><fileSharing userName="{name}" algorithmName="SHA-512" hashValue="aGFzaA==" saltValue="c2FsdA==" spinCount="100000"/></workbook>"#
            )
        };
        for (length, is_lost) in [(10, false), (MAX_SETTINGS_BYTES - 50, true)] {
            let source = source(&"a".repeat(length));
            let parsed = Document::parse(&source).unwrap();
            assert_eq!(WorkbookSettings::of(&parsed).sharing.is_empty(), is_lost);
            assert_eq!(loses_workbook_settings(&parsed), is_lost);
        }
    }

    #[test]
    fn the_groups_of_functions_are_kept_whole_or_not_at_all() {
        let groups = |inside: &str| {
            let source = format!(
                r#"<x:workbook xmlns:x="{MAIN_NAMESPACE}"><x:functionGroups>{inside}</x:functionGroups></x:workbook>"#
            );
            WorkbookSettings::of(&Document::parse(&source).unwrap()).function_groups
        };
        assert_eq!(
            groups(r#"<x:functionGroup name="Mine"/><x:functionGroup/>"#),
            r#"<functionGroups><functionGroup name="Mine"/><functionGroup/></functionGroups>"#
        );
        for inside in [
            r#"<x:functionGroup name="Mine"/><x:functionGroup other="1"/>"#.to_string(),
            "<x:functionGroup/><x:other/>".to_string(),
            "<x:functionGroup/>".repeat(MAX_SETTINGS_BYTES / 16),
        ] {
            assert_eq!(groups(&inside), "");
        }
    }

    #[test]
    fn a_value_in_base64_is_told_from_another_text() {
        for (value, expected) in [
            ("aGFzaA==", true),
            ("YWJj", true),
            ("YWJ", false),
            ("====", false),
            ("", false),
            ("no hash!", false),
        ] {
            assert_eq!(is_base64(value), expected, "{value}");
        }
    }
}

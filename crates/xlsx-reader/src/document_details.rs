use std::io::{Read, Seek};

use ironcalc::import::relationship_part_name;
use roxmltree::{Document, Node};

use crate::base::{CONTENT_TYPES_PART, WORKBOOK_RELS_PART};
use crate::external_links::{Package, before_the_end};
use crate::splice::escaped;
use crate::stream::CompressedMeter;
use crate::workbook_settings::WorkbookSettings;
use crate::{ReadError, WORKBOOK_PART};

const PACKAGE_RELS_PART: &str = "_rels/.rels";
const CORE_PART: &str = "docProps/core.xml";
const CUSTOM_PROPERTIES: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties";
const THEME_PART: &str = "xl/theme/theme1.xml";
const CUSTOM_PART: &str = "docProps/custom.xml";
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
// The parts stay in memory as long as the workbook. Real ones take some kilobytes.
const MAX_DETAILS_BYTES: usize = 4 * 1024 * 1024;
const MAX_KEPT_BYTES: usize = 1024 * 1024;

// The properties Excel shows for a file that a workbook of the engine has no place for.
const PROPERTIES: [&str; 6] = [
    "dc:title",
    "dc:subject",
    "cp:keywords",
    "dc:description",
    "cp:category",
    "cp:contentStatus",
];

// What a file says of itself, for a save that copies none of its parts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentDetails {
    // The whole <a:fontScheme> element.
    fonts: Option<String>,
    // By place in `PROPERTIES`, escaped.
    properties: [Option<String>; PROPERTIES.len()],
    custom: Option<String>,
    settings: WorkbookSettings,
}

fn unreadable(error: impl ToString) -> ReadError {
    ReadError::Unreadable(error.to_string())
}

pub fn document_details<R: Read + Seek>(source: R) -> Result<DocumentDetails, ReadError> {
    let meter = CompressedMeter::new();
    let archive = zip::ZipArchive::new(meter.wrap(source)).map_err(unreadable)?;
    let mut package = Package::new(archive, meter, MAX_DETAILS_BYTES)?;
    Ok(DocumentDetails {
        fonts: kept("the fonts of the theme", fonts(&mut package)),
        properties: kept("the properties", properties(&mut package)).unwrap_or_default(),
        custom: kept("the custom properties", custom(&mut package)),
        settings: kept("the settings of the workbook", settings(&mut package)).unwrap_or_default(),
    })
}

// A file without one of them still opens and saves.
fn kept<T>(what: &str, read: Result<Option<T>, ReadError>) -> Option<T> {
    read.unwrap_or_else(|error| {
        tracing::warn!(%error, "{what} cannot go into another file");
        None
    })
}

fn part_text<R: Read + Seek>(
    package: &mut Package<R>,
    part: &str,
) -> Result<Option<String>, ReadError> {
    let bytes = package.capped(part, MAX_KEPT_BYTES)?;
    bytes
        .map(|bytes| String::from_utf8(bytes).map_err(unreadable))
        .transpose()
}

fn related_part(
    relationships: &str,
    source: &str,
    kind: &str,
) -> Result<Option<String>, ReadError> {
    let relationships = Document::parse(relationships).map_err(unreadable)?;
    Ok(relationships
        .descendants()
        .filter(|node| node.has_tag_name("Relationship"))
        .find(|node| node.attribute("Type").is_some_and(|t| t.ends_with(kind)))
        .and_then(|node| {
            let mode = node.attribute("TargetMode");
            relationship_part_name(source, node.attribute("Target")?, mode)
        }))
}

fn package_part<R: Read + Seek>(
    package: &mut Package<R>,
    kind: &str,
) -> Result<Option<String>, ReadError> {
    let Some(relationships) = part_text(package, PACKAGE_RELS_PART)? else {
        return Ok(None);
    };
    match related_part(&relationships, "", kind)? {
        Some(part) => part_text(package, &part),
        None => Ok(None),
    }
}

fn fonts<R: Read + Seek>(package: &mut Package<R>) -> Result<Option<String>, ReadError> {
    let Some(relationships) = part_text(package, WORKBOOK_RELS_PART)? else {
        return Ok(None);
    };
    let Some(part) = related_part(&relationships, WORKBOOK_PART, "/theme")? else {
        return Ok(None);
    };
    let Some(theme) = part_text(package, &part)? else {
        return Ok(None);
    };
    let theme = Document::parse(&theme).map_err(unreadable)?;
    theme
        .descendants()
        .find(|node| node.has_tag_name((DRAWING, "fontScheme")))
        .map(font_scheme)
        .transpose()
}

// Written again from its names: the text of the file may lean on what is outside the element.
fn font_scheme(scheme: Node<'_, '_>) -> Result<String, ReadError> {
    let mut xml = String::from("<a:fontScheme");
    add_attributes(&mut xml, scheme, &["name"], &[])?;
    xml.push('>');
    for group in ["majorFont", "minorFont"] {
        let fonts = child(scheme, group)?;
        xml.push_str(&format!("<a:{group}>"));
        for name in ["latin", "ea", "cs"] {
            xml.push_str(&format!("<a:{name}"));
            let hints = ["panose", "pitchFamily", "charset"];
            add_attributes(&mut xml, child(fonts, name)?, &["typeface"], &hints)?;
            xml.push_str("/>");
        }
        for font in fonts
            .children()
            .filter(|node| node.has_tag_name((DRAWING, "font")))
        {
            xml.push_str("<a:font");
            add_attributes(&mut xml, font, &["script", "typeface"], &[])?;
            xml.push_str("/>");
        }
        xml.push_str(&format!("</a:{group}>"));
    }
    xml.push_str("</a:fontScheme>");
    Ok(xml)
}

fn add_attributes(
    xml: &mut String,
    node: Node<'_, '_>,
    required: &[&str],
    optional: &[&str],
) -> Result<(), ReadError> {
    for name in required {
        if node.attribute(*name).is_none() {
            return Err(unreadable(format!("a font misses its {name}")));
        }
    }
    for name in required.iter().chain(optional) {
        if let Some(value) = node.attribute(*name) {
            xml.push_str(&format!(" {name}=\"{}\"", escaped(value)));
        }
    }
    Ok(())
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Result<Node<'a, 'input>, ReadError> {
    node.children()
        .find(|child| child.has_tag_name((DRAWING, name)))
        .ok_or_else(|| unreadable(format!("the fonts miss their {name}")))
}

fn properties<R: Read + Seek>(
    package: &mut Package<R>,
) -> Result<Option<[Option<String>; PROPERTIES.len()]>, ReadError> {
    let Some(core) = package_part(package, "/core-properties")? else {
        return Ok(None);
    };
    let core = Document::parse(&core).map_err(unreadable)?;
    Ok(Some(PROPERTIES.map(|property| {
        let name = property.split_once(':').map_or(property, |(_, name)| name);
        core.root_element()
            .children()
            .find(|node| node.tag_name().name() == name)
            .and_then(|node| node.text())
            .map(escaped)
    })))
}

fn custom<R: Read + Seek>(package: &mut Package<R>) -> Result<Option<String>, ReadError> {
    let Some(custom) = package_part(package, "/custom-properties")? else {
        return Ok(None);
    };
    // The part is copied as it is, so it must be one Excel can read.
    let is_custom = Document::parse(&custom)
        .map_err(unreadable)?
        .root_element()
        .has_tag_name((CUSTOM_PROPERTIES, "Properties"));
    match is_custom {
        true => Ok(Some(custom)),
        false => Err(unreadable("the part holds something else")),
    }
}

fn settings<R: Read + Seek>(
    package: &mut Package<R>,
) -> Result<Option<WorkbookSettings>, ReadError> {
    let workbook = package.text(WORKBOOK_PART)?;
    let workbook = Document::parse(&workbook).map_err(unreadable)?;
    Ok(Some(WorkbookSettings::of(&workbook)))
}

impl DocumentDetails {
    // `parts` are those the engine writes for a new package.
    pub fn put_into(&self, parts: &mut Vec<(String, String)>) -> Result<(), ReadError> {
        if let Some(fonts) = &self.fonts {
            let theme = text_of(parts, THEME_PART)?;
            *theme = replaced(theme, "<a:fontScheme", "</a:fontScheme>", fonts)?;
        }
        for (property, value) in PROPERTIES.iter().zip(&self.properties) {
            if let Some(value) = value {
                let core = text_of(parts, CORE_PART)?;
                let (start, end) = (format!("<{property}>"), format!("</{property}>"));
                let written = format!("{start}{value}{end}");
                *core = replaced(core, &start, &end, &written)?;
            }
        }
        self.settings.put_into(text_of(parts, WORKBOOK_PART)?)?;
        let Some(custom) = &self.custom else {
            return Ok(());
        };
        let relationships = text_of(parts, PACKAGE_RELS_PART)?;
        *relationships = before_the_end(
            relationships,
            format!(
                "<Relationship Id=\"rIdCustomProperties\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties\" Target=\"{CUSTOM_PART}\"/>"
            ),
        )?;
        let types = text_of(parts, CONTENT_TYPES_PART)?;
        *types = before_the_end(
            types,
            format!(
                "<Override PartName=\"/{CUSTOM_PART}\" ContentType=\"application/vnd.openxmlformats-officedocument.custom-properties+xml\"/>"
            ),
        )?;
        parts.push((CUSTOM_PART.to_string(), custom.clone()));
        Ok(())
    }
}

fn text_of<'p>(parts: &'p mut [(String, String)], part: &str) -> Result<&'p mut String, ReadError> {
    parts
        .iter_mut()
        .find(|(name, _)| name == part)
        .map(|(_, text)| text)
        .ok_or_else(|| unreadable(format!("{part} is missing")))
}

fn replaced(text: &str, start: &str, end: &str, by: &str) -> Result<String, ReadError> {
    let from = text.find(start);
    let to = from.and_then(|from| Some(from + text[from..].find(end)? + end.len()));
    let (Some(from), Some(to)) = (from, to) else {
        return Err(unreadable(format!("{start} is missing")));
    };
    Ok(format!("{}{by}{}", &text[..from], &text[to..]))
}

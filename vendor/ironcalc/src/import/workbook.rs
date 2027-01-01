use std::io::Read;

use ironcalc_base::expressions::utils::decode_formula_escapes;
use ironcalc_base::types::{
    CalculationMode, CalculationSettings, CompatibilityVersion, DateSystem, DefinedName,
    ReferenceStyle, SheetState,
};
use roxmltree::Node;

use crate::error::XlsxError;

use super::{
    util::get_attribute,
    worksheets::{Sheet, WorkbookXML},
};

pub(super) fn load_workbook<R: Read + std::io::Seek>(
    archive: &mut zip::read::ZipArchive<R>,
    path: &str,
) -> Result<WorkbookXML, XlsxError> {
    let mut file = archive.by_name(path)?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let doc = roxmltree::Document::parse(&text)?;
    let date_system = load_date_system(&doc)?;
    let mut defined_names = Vec::new();
    let mut sheets = Vec::new();
    // Get the sheets
    let sheet_nodes: Vec<Node> = doc
        .descendants()
        .filter(|n| n.has_tag_name("sheet"))
        .collect();
    for sheet in sheet_nodes {
        let name = get_attribute(&sheet, "name")?.to_string();
        let sheet_id = get_attribute(&sheet, "sheetId")?.to_string();
        let sheet_id = sheet_id.parse::<u32>()?;
        let id = get_attribute(
            &sheet,
            (
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                "id",
            ),
        )?
        .to_string();
        let state = match sheet.attribute("state") {
            Some("visible") | None => SheetState::Visible,
            Some("hidden") => SheetState::Hidden,
            Some("veryHidden") => SheetState::VeryHidden,
            Some(state) => return Err(XlsxError::Xml(format!("Unknown sheet state: {state}"))),
        };
        sheets.push(Sheet {
            name,
            sheet_id,
            id,
            state,
        });
    }
    // Get the defined names
    let name_nodes: Vec<Node> = doc
        .descendants()
        .filter(|n| n.has_tag_name("definedName"))
        .collect();
    for node in name_nodes {
        let name = get_attribute(&node, "name")?.to_string();
        // A comment inside the element splits its text in several nodes.
        let formula = node
            .children()
            .filter(Node::is_text)
            .filter_map(|text| text.text())
            .collect::<String>();
        // A range is only known as one when nothing follows it.
        let formula = decode_formula_escapes(formula.trim_end());
        // NOTE: In Excel the `localSheetId` is just the index of the worksheet and unrelated to the sheetId
        let sheet_id = match node.attribute("localSheetId") {
            Some(s) => {
                let index = s.parse::<usize>()?;
                let sheet = sheets.get(index).ok_or_else(|| {
                    XlsxError::Workbook(format!(
                        "The defined name {name} is scoped to sheet {index}, past the last sheet"
                    ))
                })?;
                Some(sheet.sheet_id)
            }
            None => None,
        };
        defined_names.push(DefinedName {
            name,
            formula,
            sheet_id,
            attributes: load_name_attributes(&node),
        })
    }
    // A window that names no tab has the first one in front.
    let active_tab = doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("bookViews"))
        .flat_map(|views| views.children())
        .find(|n| n.has_tag_name("workbookView"))
        .and_then(|view| {
            let place = view.attribute("activeTab").unwrap_or("0");
            place.trim().parse().ok()
        });
    // read the relationships file
    Ok(WorkbookXML {
        worksheets: sheets,
        active_tab,
        defined_names,
        date_system,
        calculation: load_calculation(&doc),
        compatibility_version: load_compatibility_version(&doc),
    })
}

// Reading a value it does not know as the 1900 system would shift every date by 1462 days,
// so such a workbook is refused instead.
fn load_date_system(doc: &roxmltree::Document) -> Result<DateSystem, XlsxError> {
    let date1904 = doc
        .root_element()
        .children()
        .find(|node| node.has_tag_name("workbookPr"))
        .and_then(|node| node.attribute("date1904"));
    match date1904 {
        None | Some("0") | Some("false") => Ok(DateSystem::Date1900),
        Some("1") | Some("true") => Ok(DateSystem::Date1904),
        Some(value) => Err(XlsxError::Xml(format!("Unknown date1904 value: {value}"))),
    }
}

const COMPATIBILITY_VERSION: &str =
    "http://schemas.microsoft.com/office/spreadsheetml/2024/workbookCompatibilityVersion";

// A later version is taken to count as the second does.
fn load_compatibility_version(doc: &roxmltree::Document) -> CompatibilityVersion {
    let version = doc
        .root_element()
        .children()
        .filter(|node| node.has_tag_name("extLst"))
        .flat_map(|list| list.children())
        .flat_map(|extension| extension.children())
        .find(|node| node.has_tag_name((COMPATIBILITY_VERSION, "version")))
        .and_then(|node| node.attribute("setVersion")?.trim().parse::<u32>().ok());
    match version {
        Some(2..) => CompatibilityVersion::Version2,
        _ => CompatibilityVersion::Version1,
    }
}

type IsValid = fn(&str) -> bool;

// Of a `<definedName>` in the schema, besides its name and its sheet. Those about macros are not
// exported, but a caller that copies the part of the file has to know that it holds them.
const NAME_ATTRIBUTES: [(&str, IsValid); 13] = [
    ("comment", is_text),
    ("customMenu", is_text),
    ("description", is_text),
    ("help", is_text),
    ("statusBar", is_text),
    ("hidden", is_flag),
    ("function", is_flag),
    ("vbProcedure", is_flag),
    ("xlm", is_flag),
    ("functionGroupId", is_count),
    ("shortcutKey", is_text),
    ("publishToServer", is_flag),
    ("workbookParameter", is_flag),
];

fn is_text(_: &str) -> bool {
    true
}

fn is_flag(value: &str) -> bool {
    matches!(value.trim(), "0" | "1" | "false" | "true")
}

fn is_count(value: &str) -> bool {
    value.trim().parse::<u32>().is_ok()
}

// Excel refuses a file with one outside the schema, so those are not kept.
fn load_name_attributes(node: &Node) -> Vec<(String, String)> {
    node.attributes()
        .filter(|attribute| attribute.namespace().is_none())
        .filter(|attribute| {
            NAME_ATTRIBUTES
                .iter()
                .any(|(name, is_valid)| *name == attribute.name() && is_valid(attribute.value()))
        })
        .map(|attribute| (attribute.name().to_string(), attribute.value().to_string()))
        .collect()
}

// A value outside the schema, or past what Excel takes, reads as the default. `calcId` and
// `calcCompleted` are not read: they are about the values Excel last calculated, and the ones
// an export writes are IronCalc's.
fn load_calculation(doc: &roxmltree::Document) -> CalculationSettings {
    let defaults = CalculationSettings::default();
    let root = doc.root_element();
    let Some(node) = root.children().find(|node| {
        node.has_tag_name("calcPr") && node.tag_name().namespace() == root.tag_name().namespace()
    }) else {
        return defaults;
    };
    let flag = |name: &str, default: bool| match node.attribute(name).map(str::trim) {
        Some("1") | Some("true") => true,
        Some("0") | Some("false") => false,
        _ => default,
    };
    let count = |name: &str, most: u32| {
        let count = node.attribute(name)?.trim().parse::<u32>().ok()?;
        (1..=most).contains(&count).then_some(count)
    };
    CalculationSettings {
        mode: match node.attribute("calcMode") {
            Some("manual") => CalculationMode::Manual,
            Some("autoNoTable") => CalculationMode::AutomaticExceptTables,
            _ => defaults.mode,
        },
        full_calculation_on_load: flag("fullCalcOnLoad", defaults.full_calculation_on_load),
        reference_style: match node.attribute("refMode") {
            Some("R1C1") => ReferenceStyle::R1C1,
            _ => defaults.reference_style,
        },
        iterate: flag("iterate", defaults.iterate),
        iterate_count: count("iterateCount", CalculationSettings::MAX_ITERATIONS)
            .unwrap_or(defaults.iterate_count),
        iterate_delta: node
            .attribute("iterateDelta")
            .and_then(|delta| delta.trim().parse::<f64>().ok())
            .filter(|delta| delta.is_finite() && *delta >= 0.0)
            .map(f64::abs)
            .unwrap_or(defaults.iterate_delta),
        full_precision: flag("fullPrecision", defaults.full_precision),
        calculate_on_save: flag("calcOnSave", defaults.calculate_on_save),
        concurrent: flag("concurrentCalc", defaults.concurrent),
        concurrent_threads: count("concurrentManualCount", CalculationSettings::MAX_THREADS),
        force_full_calculation: flag("forceFullCalc", defaults.force_full_calculation),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use ironcalc_base::types::{CompatibilityVersion, DateSystem};

    use super::{load_workbook, COMPATIBILITY_VERSION};

    fn archive_with_workbook(workbook: &str) -> zip::ZipArchive<Cursor<Vec<u8>>> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file("xl/workbook.xml", zip::write::FileOptions::default())
            .unwrap();
        writer.write_all(workbook.as_bytes()).unwrap();
        zip::ZipArchive::new(writer.finish().unwrap()).unwrap()
    }

    #[test]
    fn a_defined_name_scoped_past_the_last_sheet_is_an_error_not_a_panic() {
        let workbook = "<workbook xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"A\" sheetId=\"1\" r:id=\"rId1\"/></sheets><definedNames><definedName name=\"N\" localSheetId=\"1\">A!$A$1</definedName></definedNames></workbook>";
        assert!(load_workbook(&mut archive_with_workbook(workbook), "xl/workbook.xml").is_err());
        let inside = workbook.replace("localSheetId=\"1\"", "localSheetId=\"0\"");
        assert!(load_workbook(&mut archive_with_workbook(&inside), "xl/workbook.xml").is_ok());
    }

    #[test]
    fn the_extension_of_excel_sets_the_compatibility_version() {
        let version = |inside: &str| {
            let workbook = format!("<workbook><sheets/><extLst><ext xmlns:v=\"{COMPATIBILITY_VERSION}\" uri=\"{{D14903EA-33C4-47F7-8F05-3474C54BE107}}\">{inside}</ext></extLst></workbook>");
            load_workbook(&mut archive_with_workbook(&workbook), "xl/workbook.xml")
                .unwrap()
                .compatibility_version
        };
        for first in [
            "",
            "<v:version/>",
            "<v:version setVersion=\"1\"/>",
            "<v:version setVersion=\"0\"/>",
            "<v:version setVersion=\"two\"/>",
            "<v:version setVersion=\"99999999999\"/>",
            "<version setVersion=\"2\"/>",
        ] {
            assert_eq!(version(first), CompatibilityVersion::Version1, "{first}");
        }
        for second in ["2", "3"] {
            let inside = format!("<v:version warnBelowVersion=\"2\" setVersion=\"{second}\"/>");
            assert_eq!(version(&inside), CompatibilityVersion::Version2);
        }
    }

    #[test]
    fn an_attribute_of_a_name_outside_the_schema_is_not_kept() {
        let workbook = "<workbook><definedNames><definedName name=\"N\" xmlns:m=\"urn:m\" m:help=\"h\" hidden=\"yes\" xlm=\"true\" functionGroupId=\"-1\" unknown=\"1\" comment=\"\">1</definedName></definedNames></workbook>";
        let read = load_workbook(&mut archive_with_workbook(workbook), "xl/workbook.xml").unwrap();
        let kept: Vec<(&str, &str)> = read.defined_names[0]
            .attributes
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        assert_eq!(kept, [("xlm", "true"), ("comment", "")]);
    }

    #[test]
    fn workbook_pr_date1904_sets_the_date_system() {
        let workbook = |properties: &str| {
            format!("<workbook xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">{properties}<sheets><sheet name=\"A\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>")
        };
        let date_system = |properties: &str| {
            load_workbook(
                &mut archive_with_workbook(&workbook(properties)),
                "xl/workbook.xml",
            )
            .map(|read| read.date_system)
        };
        assert_eq!(date_system("").unwrap(), DateSystem::Date1900);
        assert_eq!(
            date_system("<workbookPr defaultThemeVersion=\"166925\"/>").unwrap(),
            DateSystem::Date1900
        );
        for off in ["0", "false"] {
            let properties = format!("<workbookPr date1904=\"{off}\"/>");
            assert_eq!(date_system(&properties).unwrap(), DateSystem::Date1900);
        }
        for on in ["1", "true"] {
            let properties = format!("<workbookPr date1904=\"{on}\"/>");
            assert_eq!(date_system(&properties).unwrap(), DateSystem::Date1904);
        }
        assert!(date_system("<workbookPr date1904=\"yes\"/>").is_err());
    }
}

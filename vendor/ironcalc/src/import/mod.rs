mod auto_filter;
mod conditional_formatting;
mod data_tables;
mod metadata;
mod part_names;
mod rich_errors;
mod rule_formats;
pub(crate) mod shared_strings;
mod styles;
mod tables;
mod theme;
mod util;
mod workbook;
mod worksheets;

use std::{
    collections::HashMap,
    fs,
    io::{BufReader, Cursor, Read},
};

use roxmltree::Node;

use ironcalc_base::{
    expressions::{
        parser::{new_parser_english, stringify::to_english_string},
        types::CellReferenceRC,
    },
    types::{Metadata, Workbook, WorkbookSettings, WorkbookView},
    Model,
};

use crate::error::XlsxError;

use shared_strings::{read_shared_strings, SharedStrings};

pub use shared_strings::read_shared_strings_from_string;

pub use auto_filter::is_auto_filter_damaged;
pub use data_tables::{has_whole_data_table, keeps_data_table_value};
pub use part_names::{
    relationship_part_name, relationships_part, AmbiguousPart, PartEntries, MAX_TARGET_BYTES,
};

pub use rich_errors::{stored_error, ErrorOf, RichErrors};

use metadata::load_metadata;
use rule_formats::RuleFormats;
pub use styles::DEFAULT_STYLES;
use styles::{load_styles, read_styles, LoadedStyles};
use util::get_attribute;
use workbook::load_workbook;
use worksheets::{load_sheets, LoadedSheets, Relationship};

/// A workbook read from a file, and what the read left out of it.
pub struct LoadedWorkbook {
    pub workbook: Workbook,
    /// The positions of the sheets that hold conditional formatting rules past the most a
    /// workbook is read with, which were left out.
    pub sheets_with_rules_cut: Vec<usize>,
    /// Whether a column has a style past `cellXfs`, which was read as the default one.
    pub unknown_column_style: bool,
}

fn load_relationships<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    path: &str,
) -> Result<HashMap<String, Relationship>, XlsxError> {
    let mut file = archive.by_name(path)?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let doc = roxmltree::Document::parse(&text)?;
    let nodes: Vec<Node> = doc
        .descendants()
        .filter(|n| n.has_tag_name("Relationship"))
        .collect();
    let mut rels = HashMap::new();
    for node in nodes {
        rels.insert(
            get_attribute(&node, "Id")?.to_string(),
            Relationship {
                rel_type: get_attribute(&node, "Type")?.to_string(),
                target: get_attribute(&node, "Target")?.to_string(),
                target_mode: node.attribute("TargetMode").map(str::to_string),
            },
        );
    }
    Ok(rels)
}

fn resolve_theme_path(rels: &HashMap<String, Relationship>) -> Option<String> {
    rels.values()
        .find(|r| r.rel_type.ends_with("/theme"))?
        .part_name()
}

// FIXME: This is a bit of a HACK. We basically re-parse all the defined names assuming the context is `A1`
// and there is no tables or defined names.
fn reparse_formula_hack(formula: &str, worksheets: &[String]) -> Result<String, XlsxError> {
    let defined_names = Vec::new();
    let tables = HashMap::new();
    let mut parser = new_parser_english(worksheets.to_owned(), defined_names, tables);
    let cell_reference = CellReferenceRC {
        sheet: worksheets[0].clone(),
        column: 1,
        row: 1,
    };
    let t = parser.parse(formula, &cell_reference);

    Ok(to_english_string(&t, &cell_reference))
}

// A part bigger than the budget can never finish parsing: a worksheet DOM
// holds about sixteen times its bytes, so refuse before inflating anything.
// Declared sizes can lie, so this only backstops the raw importer; the
// streaming reader measures the bytes really read.
fn oversized_part<R: Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    path: &str,
    factor: u64,
    budget_bytes: u64,
) -> Result<(), XlsxError> {
    use ironcalc_base::open_budget;
    let size = match archive.by_name(path) {
        Ok(entry) => entry.size(),
        // A part the archive lacks is reported by the loader that needs it.
        Err(_) => return Ok(()),
    };
    if size.saturating_mul(factor) > budget_bytes {
        return Err(XlsxError::Workbook(open_budget::refusal_for_part(
            path,
            size,
            factor,
            budget_bytes,
        )));
    }
    Ok(())
}

// A workbook that names a styles part has one, here or under another name; reading it with the
// default styles would lose its formats.
fn lacks_styles<R: Read + std::io::Seek>(
    archive: &zip::ZipArchive<R>,
    path: &str,
    rels: &HashMap<String, Relationship>,
) -> bool {
    !archive.file_names().any(|name| name == path)
        && !rels.values().any(|rel| rel.rel_type.ends_with("/styles"))
}

fn load_xlsx_from_reader<R: Read + std::io::Seek>(
    name: String,
    reader: R,
    shared_strings: Option<Vec<String>>,
    rich_errors: Option<&RichErrors>,
    locale: &str,
    tz: &str,
) -> Result<LoadedWorkbook, XlsxError> {
    let mut archive = zip::ZipArchive::new(reader)?;
    let mut entries = PartEntries::default();

    // Parts read by a fixed name are found under whatever spelling the archive keeps them.
    let shared_strings_path = entries.entry_name(&mut archive, "xl/sharedStrings.xml")?;
    let workbook_path = entries.entry_name(&mut archive, "xl/workbook.xml")?;
    let rels_path = entries.entry_name(&mut archive, "xl/_rels/workbook.xml.rels")?;
    let styles_path = entries.entry_name(&mut archive, "xl/styles.xml")?;
    let app_path = entries.entry_name(&mut archive, "docProps/app.xml")?;
    let core_path = entries.entry_name(&mut archive, "docProps/core.xml")?;

    let budget = ironcalc_base::open_budget::production_budget_bytes();
    let shared_strings = match shared_strings {
        Some(shared_strings) => shared_strings,
        None => {
            oversized_part(
                &mut archive,
                &shared_strings_path,
                ironcalc_base::open_budget::SST_BYTES_PER_XML_BYTE,
                budget,
            )?;
            read_shared_strings(&mut archive, &shared_strings_path)?
        }
    };
    let mut shared_strings = SharedStrings::new(shared_strings);
    let mut workbook = load_workbook(&mut archive, &workbook_path)?;
    let rels = load_relationships(&mut archive, &rels_path)?;
    let theme_path = resolve_theme_path(&rels)
        .map(|part| entries.entry_name(&mut archive, &part))
        .transpose()?;
    let theme = theme::load(&mut archive, theme_path.as_deref());
    let mut tables = HashMap::new();
    // Styles must be loaded before the worksheets: conditional-formatting rules
    // stored in x14 `extLst` extensions carry inline `<x14:dxf>` formats that we
    // append to `styles.dxfs`, referencing them back by index from the rule.
    let LoadedStyles {
        mut styles,
        formats_as_written,
    } = if lacks_styles(&archive, &styles_path, &rels) {
        read_styles(DEFAULT_STYLES, &theme)?
    } else {
        load_styles(&mut archive, &styles_path, &theme)?
    };
    for sheet in &workbook.worksheets {
        let rel = rels.get(&sheet.id).ok_or_else(|| {
            XlsxError::Workbook(format!("sheet {} has no relationship", sheet.name))
        })?;
        if !rel.rel_type.ends_with("worksheet") {
            continue;
        }
        // Same resolution as load_sheets below.
        let path = rel.entry_name(&mut archive, &mut entries)?;
        oversized_part(
            &mut archive,
            &path,
            ironcalc_base::open_budget::DOM_BYTES_PER_XML_BYTE,
            budget,
        )?;
    }
    let LoadedSheets {
        worksheets,
        selected: selected_sheet,
        rules_cut: sheets_with_rules_cut,
        unknown_column_style,
    } = load_sheets(
        &mut archive,
        &mut entries,
        &rels,
        &workbook,
        &mut tables,
        &mut shared_strings,
        &theme,
        &mut RuleFormats::new(&mut styles.dxfs, formats_as_written),
        styles.cell_xfs.len(),
        rich_errors,
    )?;
    // reparse formulas in defined names, since they may refer to sheets and tables that have been loaded
    let worksheet_names = worksheets
        .iter()
        .map(|s| s.name.clone())
        .collect::<Vec<_>>();
    for dn in &mut workbook.defined_names {
        dn.formula = reparse_formula_hack(&dn.formula, &worksheet_names)?;
    }
    // The export writes a filtered sheet's `_xlnm._FilterDatabase` from its AutoFilter, so
    // the name follows the filter as it changes.
    let filtered_sheets: Vec<u32> = worksheets
        .iter()
        .filter(|sheet| sheet.auto_filter.is_some())
        .map(|sheet| sheet.sheet_id)
        .collect();
    workbook.defined_names.retain(|dn| {
        !(crate::export::auto_filter::is_filter_database(&dn.name)
            && dn.sheet_id.is_some_and(|id| filtered_sheets.contains(&id)))
    });
    let metadata = match load_metadata(&mut archive, &app_path, &core_path) {
        Ok(metadata) => metadata,
        Err(_) => {
            // In case there is no metadata, add some
            Metadata {
                application: "Unknown application".to_string(),
                app_version: "".to_string(),
                creator: "".to_string(),
                last_modified_by: "".to_string(),
                created: "".to_string(),
                last_modified: "".to_string(),
            }
        }
    };
    let mut views = HashMap::new();
    views.insert(
        0,
        WorkbookView {
            sheet: selected_sheet,
            window_width: 800,
            window_height: 600,
        },
    );
    let workbook = Workbook {
        shared_strings: shared_strings.into_strings(),
        defined_names: workbook.defined_names,
        worksheets,
        styles,
        name,
        settings: WorkbookSettings {
            tz: tz.to_string(),
            locale: locale.to_string(),
            date_system: workbook.date_system,
            calculation: workbook.calculation,
            compatibility_version: workbook.compatibility_version,
        },
        metadata,
        tables,
        views,
        theme,
    };
    Ok(LoadedWorkbook {
        workbook,
        sheets_with_rules_cut,
        unknown_column_style,
    })
}

// Imports a file from disk into an internal representation
fn load_from_excel(file_name: &str, locale: &str, tz: &str) -> Result<Workbook, XlsxError> {
    let file_path = std::path::Path::new(file_name);
    let file = fs::File::open(file_path)?;
    let reader = BufReader::new(file);
    let name = file_path
        .file_stem()
        .ok_or_else(|| XlsxError::IO("Could not extract workbook name".to_string()))?
        .to_string_lossy()
        .to_string();
    load_xlsx_from_reader(name, reader, None, None, locale, tz).map(|loaded| loaded.workbook)
}

/// Loads a [Workbook] from the bytes of an xlsx file.
/// This is useful, for instance, when bytes are transferred over the network
pub fn load_from_xlsx_bytes(
    bytes: &[u8],
    name: &str,
    locale: &str,
    tz: &str,
) -> Result<Workbook, XlsxError> {
    load_from_xlsx_bytes_reporting(bytes, None, None, name, locale, tz)
        .map(|loaded| loaded.workbook)
}

/// Loads a workbook as [load_from_xlsx_bytes] does, or as [load_from_xlsx_bytes_with_strings]
/// when given the shared strings, and tells what the read left out. `rich_errors` are those the
/// caller read from the file's rich values.
pub fn load_from_xlsx_bytes_reporting(
    bytes: &[u8],
    shared_strings: Option<Vec<String>>,
    rich_errors: Option<&RichErrors>,
    name: &str,
    locale: &str,
    tz: &str,
) -> Result<LoadedWorkbook, XlsxError> {
    let reader = BufReader::new(Cursor::new(bytes));
    load_xlsx_from_reader(
        name.to_string(),
        reader,
        shared_strings,
        rich_errors,
        locale,
        tz,
    )
}

/// Loads a [Workbook] from the bytes of an xlsx file whose shared strings the caller has
/// already read, for instance piece by piece because the part is too large to parse at once.
/// The part itself is not read.
pub fn load_from_xlsx_bytes_with_strings(
    bytes: &[u8],
    shared_strings: Vec<String>,
    name: &str,
    locale: &str,
    tz: &str,
) -> Result<Workbook, XlsxError> {
    load_from_xlsx_bytes_reporting(bytes, Some(shared_strings), None, name, locale, tz)
        .map(|loaded| loaded.workbook)
}

/// Loads a [Model] from an xlsx file
pub fn load_from_xlsx<'a>(
    file_name: &str,
    locale: &str,
    tz: &str,
    language: &'a str,
) -> Result<Model<'a>, XlsxError> {
    let workbook = load_from_excel(file_name, locale, tz)?;
    Model::from_workbook(workbook, language).map_err(XlsxError::Workbook)
}

/// Loads a [Model] from an `ic` file (a file in the IronCalc internal representation)
pub fn load_from_icalc<'a>(file_name: &str, language_id: &'a str) -> Result<Model<'a>, XlsxError> {
    let contents = fs::read(file_name)
        .map_err(|e| XlsxError::IO(format!("Could not extract workbook name: {e}")))?;
    let workbook: Workbook = bitcode::decode(&contents)
        .map_err(|e| XlsxError::IO(format!("Failed to decode file: {e}")))?;
    Model::from_workbook(workbook, language_id).map_err(XlsxError::Workbook)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zipped(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in entries {
            writer
                .start_file(*name, zip::write::FileOptions::default())
                .unwrap();
            writer.write_all(body).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn archived(bytes: &[u8]) -> zip::ZipArchive<Cursor<&[u8]>> {
        zip::ZipArchive::new(Cursor::new(bytes)).unwrap()
    }

    #[test]
    fn given_shared_strings_take_the_place_of_the_part() {
        let mut model = Model::new_empty("b", "en", "UTC", "en").unwrap();
        model.set_user_input(0, 1, 1, "read".to_string()).unwrap();
        let bytes = crate::export::save_xlsx_to_writer(&model, Cursor::new(Vec::new()))
            .unwrap()
            .into_inner();
        let read = load_from_xlsx_bytes(&bytes, "b", "en", "UTC").unwrap();
        assert_eq!(read.shared_strings, ["read"]);
        let given = vec!["given".to_string()];
        let read = load_from_xlsx_bytes_with_strings(&bytes, given, "b", "en", "UTC").unwrap();
        assert_eq!(read.shared_strings, ["given"]);
        let model = Model::from_workbook(read, "en").unwrap();
        assert_eq!(
            model.get_formatted_cell_value(0, 1, 1),
            Ok("given".to_string())
        );
    }

    #[test]
    fn a_text_in_a_cell_takes_the_number_of_the_last_string_equal_to_it() {
        let model = Model::new_empty("b", "en", "UTC", "en").unwrap();
        let bytes = crate::export::save_xlsx_to_writer(&model, Cursor::new(Vec::new()))
            .unwrap()
            .into_inner();
        let sheet = concat!(
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
            r#"<sheetData><row r="1">"#,
            r#"<c r="A1" t="inlineStr"><is><t>a</t></is></c>"#,
            r#"<c r="B1" t="inlineStr"><is><t>new</t></is></c>"#,
            r#"<c r="C1" t="str"><v>new</v></c>"#,
            r#"<c r="D1" t="str"><v>b</v></c>"#,
            r#"<c r="E1" t="str"><v>last</v></c>"#,
            r#"<c r="F1" t="inlineStr"><is><t>last</t></is></c>"#,
            // One with a font of its own is apart from the plain ones, and a plain one follows it.
            r#"<c r="G1" t="inlineStr"><is><r><rPr><b/></rPr><t>b</t></r></is></c>"#,
            r#"<c r="H1" t="inlineStr"><is><t>b</t></is></c>"#,
            r#"<c r="I1" t="inlineStr"><is><r><rPr><b/></rPr><t>bold</t></r></is></c>"#,
            r#"<c r="J1" t="inlineStr"><is><t>bold</t></is></c>"#,
            r#"<c r="K1" t="inlineStr"><is><r><rPr><b/></rPr><t>b</t></r></is></c>"#,
            r#"<c r="L1" t="inlineStr"><is><r><rPr><i/></rPr><t>b</t></r></is></c>"#,
            r#"</row></sheetData></worksheet>"#
        );
        let mut archive = archived(&bytes);
        let mut entries = Vec::new();
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            let mut body = Vec::new();
            entry.read_to_end(&mut body).unwrap();
            if entry.name() == "xl/worksheets/sheet1.xml" {
                body = sheet.as_bytes().to_vec();
            }
            entries.push((entry.name().to_string(), body));
        }
        let entries: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(name, body)| (name.as_str(), body.as_slice()))
            .collect();
        let given = ["a", "b", "a"].map(str::to_string).to_vec();
        let read =
            load_from_xlsx_bytes_with_strings(&zipped(&entries), given, "b", "en", "UTC").unwrap();
        assert_eq!(
            read.shared_strings,
            ["a", "b", "a", "new", "last", "b", "bold", "bold", "b", "b", "bold"]
        );
        let numbers: Vec<i32> = read.worksheets[0]
            .sheet_data
            .iter()
            .map(|(_, _, cell)| match cell {
                ironcalc_base::types::Cell::SharedString { si, .. } => *si,
                other => panic!("{other:?} is not a shared string"),
            })
            .collect();
        assert_eq!(numbers, [2, 3, 3, 1, 4, 4, 5, 1, 6, 7, 5, 8]);
    }

    #[test]
    fn a_part_sixteen_times_past_the_budget_is_refused() {
        let bytes = zipped(&[("xl/worksheets/sheet1.xml", &[0u8; 1000])]);
        let error = oversized_part(
            &mut archived(&bytes),
            "xl/worksheets/sheet1.xml",
            16,
            16 * 999,
        )
        .unwrap_err();
        assert!(error.to_string().contains("needs about"), "{error}");
        oversized_part(
            &mut archived(&bytes),
            "xl/worksheets/sheet1.xml",
            16,
            16 * 1000,
        )
        .unwrap();
        oversized_part(&mut archived(&bytes), "xl/missing.xml", 16, 0).unwrap();
    }
}

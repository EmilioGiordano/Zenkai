use std::borrow::Cow;
use std::collections::BTreeSet;

use ironcalc::base::tell_stack_size;
use zenkai_xlsx_reader::{loses_workbook_settings, start_tag_names};

use crate::data_validations::text_of;
use crate::error::EngineError;
use crate::extended_rules;
use crate::file::Unsupported;
use crate::sheet_elements::XML;
use crate::sheet_settings::{check_without_cells, split_at_cell_data};
use crate::xlsx_read::engine_error;

// Engine parsing and evaluation recurse on the formula tree; a dedicated stack
// this large keeps any formula within MAX_FORMULA_CHARS far from overflowing.
pub const ENGINE_STACK_BYTES: usize = 256 * 1024 * 1024;

fn reject(reason: String) -> EngineError {
    EngineError::Unsafe(reason)
}

// The part is parsed only for these: formulas are checked against the limits, and where an
// extension rule sits decides what it holds.
const PARSED_ELEMENTS: &[&str] = &[
    "f",
    "cfvo",
    "formula",
    "formula1",
    "formula2",
    "definedName",
    "conditionalFormattings",
];

// What a sheet's extension lists can hold that is read, or reported by its own name.
const KNOWN_EXTENSIONS: &[&str] = &[
    "conditionalFormattings",
    "dataValidations",
    "id",
    "slicerList",
    "sparklineGroups",
    "timelineRefs",
];

// Every XML part is checked, wherever it lives: the engine follows relationship
// targets to any path and also parses formulas outside worksheets (defined names,
// conditional-format rules, validations). Parts that are not XML are left to the engine.
pub fn check_part(bytes: &[u8]) -> Result<Vec<Unsupported>, EngineError> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Ok(Vec::new());
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let names: BTreeSet<&str> = start_tag_names(text.as_bytes())
        .filter_map(|name| std::str::from_utf8(name).ok())
        .collect();
    // Judged on the sheet without its cells, so a part whose cell data does not parse still
    // reports its filter.
    let mut found = match root_start_tag(text) {
        Some("worksheet") => kinds_outside_cells(text, &names)?,
        _ => Vec::new(),
    };
    let holds_settings = root_start_tag(text) == Some("workbook")
        && (names.contains("ext") || names.contains("fileSharing"));
    // Shared strings with phonetic runs, or a sheet without formulas, are judged by their tag
    // names alone, so a large part is never built into a tree for them.
    if !names.iter().any(|name| PARSED_ELEMENTS.contains(name)) {
        let protected = names.contains("workbookProtection") && is_workbook_locked(text);
        let loses_settings = holds_settings
            && roxmltree::Document::parse(text)
                .is_ok_and(|workbook| loses_workbook_settings(&workbook));
        let kinds: BTreeSet<Unsupported> = names
            .into_iter()
            .filter_map(element_kind)
            .chain(found)
            .chain(protected.then_some(Unsupported::WorkbookProtection))
            .chain(loses_settings.then_some(Unsupported::UnknownExtensions))
            .collect();
        return Ok(kinds.into_iter().collect());
    }
    // The engine reads parts with this same roxmltree, so a part it cannot parse can
    // never feed it a formula; rejecting here would only refuse valid files (VML).
    let document = match roxmltree::Document::parse(text) {
        Ok(document) => document,
        Err(error) => {
            tracing::debug!(%error, "skipping a part that is not well-formed XML");
            return Ok(found);
        }
    };
    if holds_settings && loses_workbook_settings(&document) {
        found.push(Unsupported::UnknownExtensions);
    }
    let data_bar_ids = extended_rules::data_bar_ids(&document);
    for node in document.descendants().filter(roxmltree::Node::is_element) {
        let name = node.tag_name().name();
        if matches!(
            name,
            "f" | "formula" | "formula1" | "formula2" | "definedName"
        ) {
            check_formula(&node)?;
        }
        // Whatever its type, what is no number is read as a formula.
        if name == "cfvo"
            && let Some(formula) = node.attribute("val")
        {
            zenkai_xlsx_reader::limits::check_formula(formula, None, false).map_err(reject)?;
        }
        let dropped_rule = name == "cfRule" && extended_rules::is_dropped(node, &data_bar_ids);
        let placed = dropped_rule.then_some(Unsupported::ExtendedConditionalFormats);
        let protection = (name == "workbookProtection" && locks_anything(node))
            .then_some(Unsupported::WorkbookProtection);
        if let Some(kind) = element_kind(name).or(placed).or(protection)
            && !found.contains(&kind)
        {
            found.push(kind);
        }
    }
    Ok(found)
}

// Local name of the first element start tag, skipping XML prolog declarations and comments.
fn root_start_tag(mut rest: &str) -> Option<&str> {
    loop {
        let start = rest.find('<')?;
        rest = &rest[start + 1..];
        if let Some(after) = rest.strip_prefix("!--") {
            let end = after.find("-->")?;
            rest = &after[end + 3..];
        } else if let Some(after) = rest.strip_prefix('?') {
            let end = after.find("?>")?;
            rest = &after[end + 2..];
        } else if let Some(after) = rest.strip_prefix('!') {
            let end = after.find('>')?;
            rest = &after[end + 1..];
        } else if rest.starts_with('/') {
            return None;
        } else {
            let end = rest
                .find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/' | '<'))
                .unwrap_or(rest.len());
            let name = &rest[..end];
            return name.rsplit(':').next().filter(|local| !local.is_empty());
        }
    }
}

// Of a sheet without its cells, which may be most of the part: whether its <autoFilter> holds
// something the reader drops, judged as the reader judges it, and whether it holds extensions
// or attributes of other namespaces that a save writing the sheet again leaves out.
fn kinds_outside_cells(
    sheet: &str,
    names: &BTreeSet<&str>,
) -> Result<Vec<Unsupported>, EngineError> {
    let (head, data, tail) = split_at_cell_data(sheet);
    let filtered = names.contains("autoFilter");
    // The tags around the cells stay: the fast reader hands a sheet over with nothing between them.
    let cells = match data.is_empty() {
        true => sheet.len()..sheet.len(),
        false => {
            let start = sheet[head.len()..]
                .find('>')
                .map_or(sheet.len(), |end| head.len() + end + 1);
            start..start + data.len()
        }
    };
    let (before, after) = (&sheet[..cells.start], &sheet[cells.end..]);
    let extended = names.contains("ext")
        || declares_other_namespace(before)
        || declares_other_namespace(after);
    if !filtered && !extended {
        return Ok(Vec::new());
    }
    let outside = if data.is_empty() {
        Cow::Borrowed(sheet)
    } else {
        check_without_cells(head, tail).map_err(engine_error)?;
        Cow::Owned(format!("{before}{after}"))
    };
    let Ok(document) = roxmltree::Document::parse(&outside) else {
        return Ok(Vec::new());
    };
    let sheet = document.root_element();
    if sheet.tag_name().name() != "worksheet" {
        return Ok(Vec::new());
    }
    let damaged = filtered && ironcalc::import::is_auto_filter_damaged(sheet);
    let unknown = extended && holds_unknown_extensions(sheet);
    Ok([
        damaged.then_some(Unsupported::DamagedFilter),
        unknown.then_some(Unsupported::UnknownExtensions),
    ]
    .into_iter()
    .flatten()
    .collect())
}

fn holds_unknown_extensions(sheet: roxmltree::Node<'_, '_>) -> bool {
    has_unknown_attribute(sheet)
        || sheet
            .children()
            .filter(roxmltree::Node::is_element)
            .any(|child| match child.tag_name().name() {
                "autoFilter" => filter_loses_attributes(child),
                _ => child
                    .descendants()
                    .any(|node| is_unknown_extension(node) || has_unknown_attribute(node)),
            })
}

// The model keeps the rules and the extension lists of a filter as they are; of these four it
// keeps only the attributes of no namespace.
fn filter_loses_attributes(filter: roxmltree::Node<'_, '_>) -> bool {
    let parts = filter.children();
    let conditions = filter.children().flat_map(|part| part.children());
    has_unknown_attribute(filter)
        || parts.chain(conditions).any(|node| {
            matches!(
                node.tag_name().name(),
                "filterColumn" | "sortState" | "sortCondition"
            ) && has_unknown_attribute(node)
        })
}

// By text alone, so that a sheet as Excel writes most of them is not parsed for this.
fn declares_other_namespace(text: &str) -> bool {
    text.split("xmlns:").skip(1).any(|declaration| {
        declaration
            .split(['"', '\''])
            .nth(1)
            .is_none_or(|namespace| !loses_nothing(namespace))
    })
}

fn is_unknown_extension(node: roxmltree::Node<'_, '_>) -> bool {
    node.tag_name().name() == "ext"
        && node
            .children()
            .any(|n| n.is_element() && !KNOWN_EXTENSIONS.contains(&n.tag_name().name()))
}

fn has_unknown_attribute(node: roxmltree::Node<'_, '_>) -> bool {
    node.attributes()
        .filter_map(|attribute| attribute.namespace())
        .any(|namespace| !loses_nothing(namespace))
}

// Excel writes attributes of these in nearly every sheet: revision ids, text metrics and the
// list of prefixes an older reader may skip. Relationships are reported by what they point at.
fn loses_nothing(namespace: &str) -> bool {
    const EXCEL: &str = "http://schemas.microsoft.com/office/spreadsheetml/";
    // The start alone is read, as every attribute of a sheet can be of one long namespace.
    let of_excel = namespace.strip_prefix(EXCEL).unwrap_or_default();
    let after_year = of_excel.get("2014".len()..).unwrap_or_default();
    namespace == XML
        || namespace == "http://schemas.openxmlformats.org/markup-compatibility/2006"
        || namespace.ends_with("/relationships")
        || of_excel == "2009/9/ac"
        || after_year.starts_with("/revision")
}

// Only a workbook part is built into a tree for its protection; any other part naming one,
// or a workbook that does not parse, cannot show its locks are off and is judged by the name.
fn is_workbook_locked(text: &str) -> bool {
    if root_start_tag(text) != Some("workbook") {
        return true;
    }
    match roxmltree::Document::parse(text) {
        Ok(document) => document
            .descendants()
            .any(|node| node.tag_name().name() == "workbookProtection" && locks_anything(node)),
        Err(_) => true,
    }
}

// An empty <workbookProtection/>, which openpyxl writes in every workbook, locks nothing, and
// neither does a lock set to false, as in Excel; every other attribute is a lock or a password.
fn locks_anything(protection: roxmltree::Node<'_, '_>) -> bool {
    protection
        .attributes()
        .any(|attribute| match attribute.name() {
            "lockStructure" | "lockWindows" | "lockRevision" => {
                !matches!(attribute.value().trim(), "0" | "false")
            }
            _ => !attribute.value().trim().is_empty(),
        })
}

// What an element of this name holds, wherever in a part it is found.
pub(crate) fn element_kind(name: &str) -> Option<Unsupported> {
    match name {
        "hyperlinks" => Some(Unsupported::Hyperlinks),
        "dataValidations" => Some(Unsupported::DataValidation),
        "sheetProtection" => Some(Unsupported::SheetProtection),
        "sparklineGroups" => Some(Unsupported::Sparklines),
        "slicerList" | "timelineRefs" => Some(Unsupported::Slicers),
        "customSheetViews" | "customWorkbookViews" => Some(Unsupported::CustomViews),
        "scenarios" => Some(Unsupported::Scenarios),
        "cellWatches" => Some(Unsupported::CellWatches),
        "controls" => Some(Unsupported::FormControls),
        "oleObjects" => Some(Unsupported::EmbeddedObjects),
        "customProperties" | "dataConsolidate" | "smartTags" | "webPublishItems" => {
            Some(Unsupported::OtherSheetContent)
        }
        "rPh" => Some(Unsupported::Phonetic),
        _ => None,
    }
}

fn check_formula(node: &roxmltree::Node<'_, '_>) -> Result<(), EngineError> {
    zenkai_xlsx_reader::limits::check_formula(
        &text_of(*node),
        node.attribute("ref"),
        node.attribute("t") == Some("shared"),
    )
    .map_err(reject)
}

pub fn run_with_engine_stack<T: Send>(
    job: impl FnOnce() -> Result<T, EngineError> + Send,
) -> Result<T, EngineError> {
    std::thread::scope(|scope| {
        let handle = std::thread::Builder::new()
            .name("zenkai-engine".to_string())
            .stack_size(ENGINE_STACK_BYTES)
            .spawn_scoped(scope, || {
                tell_stack_size(ENGINE_STACK_BYTES);
                job()
            })
            .map_err(|e| {
                EngineError::Rejected(format!("could not start the engine thread: {e}"))
            })?;
        handle.join().unwrap_or_else(|_| {
            Err(EngineError::InvalidFile(
                "the engine stopped on this workbook; the file may be damaged".to_string(),
            ))
        })
    })
}

#[cfg(test)]
mod tests {
    use zenkai_xlsx_reader::has_checked_element;

    use super::*;

    fn sheet(cell: &str) -> String {
        format!(
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1">{cell}</row></sheetData></worksheet>"#
        )
    }

    #[test]
    fn rejects_deep_nesting_in_any_spelling() {
        let deep = sheet(&format!(
            "<c r=\"A1\"><f>{}1{}</f></c>",
            "(".repeat(300),
            ")".repeat(300)
        ));
        assert!(check_part(deep.as_bytes()).is_err());
        let encoded = sheet(&format!("<c r=\"A1\"><f>{}1</f></c>", "&#40;".repeat(300)));
        assert!(check_part(encoded.as_bytes()).is_err());
        let prefixed = format!(
            r#"<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:sheetData><x:row r="1"><x:c r="A1"><x:f>{}1</x:f></x:c></x:row></x:sheetData></x:worksheet>"#,
            "(".repeat(300)
        );
        assert!(check_part(prefixed.as_bytes()).is_err());
        let fine = sheet(&format!(
            "<c r=\"A1\"><f>{}1{}</f></c>",
            "(".repeat(64),
            ")".repeat(64)
        ));
        assert!(check_part(fine.as_bytes()).is_ok());
    }

    #[test]
    fn braces_count_in_the_nesting_and_an_array_keeps_its_value() {
        let nested = |depth: usize| {
            let formula = format!("{}1{}", "{".repeat(depth), "}".repeat(depth));
            check_part(sheet(&format!("<c r=\"A1\"><f>{formula}</f></c>")).as_bytes())
        };
        let deepest = zenkai_xlsx_reader::limits::MAX_FORMULA_DEPTH;
        assert!(nested(deepest).is_ok());
        assert!(nested(deepest + 1).is_err());
        assert_eq!(shown("=SUM((({1,2;3,4})))".to_string()), "10");
    }

    #[test]
    fn a_formula_split_in_parts_is_checked_whole() {
        // Each half is within the limits, and both together are past them.
        let deep = ["(".repeat(200), format!("{}1", "(".repeat(200))];
        let long = ["1+".repeat(2_500), format!("{}1", "1+".repeat(2_500))];
        for [first, second] in [deep, long] {
            for split in [
                format!("{first}<!-- x -->{second}"),
                format!("<!-- x -->{first}{second}"),
                format!("{first}<![CDATA[{second}]]>"),
                format!("{first}<?x y?>{second}"),
            ] {
                let formula = sheet(&format!("<c r=\"A1\"><f>{split}</f></c>"));
                let name = format!(
                    r#"<workbook><definedNames><definedName name="Foo">{split}</definedName></definedNames></workbook>"#
                );
                for part in [formula, name] {
                    let refused = check_part(part.as_bytes());
                    assert!(
                        matches!(refused, Err(EngineError::Unsafe(_))),
                        "{part:.300}"
                    );
                }
            }
        }
        let fine = sheet("<c r=\"A1\"><f>1+<!-- x -->1</f></c>");
        assert!(check_part(fine.as_bytes()).is_ok());
    }

    #[test]
    fn rejects_long_operator_chains_and_huge_areas() {
        let long = sheet(&format!("<c r=\"A1\"><f>{}1</f></c>", "1+".repeat(5_000)));
        assert!(check_part(long.as_bytes()).is_err());
        let huge = sheet("<c r=\"A1\"><f\n t='array' ref='A1:XFD1048576'>1</f></c>");
        assert!(check_part(huge.as_bytes()).is_err());
        let small = sheet(r#"<c r="A1"><f t="shared" ref="A1:A100" si="0">B1*2</f></c>"#);
        assert!(check_part(small.as_bytes()).is_ok());
        let whole_column =
            sheet(r#"<c r="A1"><f t="shared" ref="A1:A1048576" si="0">B1*2</f></c>"#);
        assert!(check_part(whole_column.as_bytes()).is_ok());
    }

    #[test]
    fn a_filter_the_reader_drops_part_of_is_found_with_formulas_or_without() {
        let filtered = |filter: &str, cell: &str| {
            let xml = format!(
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1">{cell}</row></sheetData>{filter}</worksheet>"#
            );
            check_part(xml.as_bytes()).unwrap()
        };
        let formula = r#"<c r="A1"><f>1+1</f></c>"#;
        // A formula sends the part to the full parse, which this unclosed <v> fails.
        let unparsable = r#"<c r="A1"><f>1+1</f></c><v>"#;
        for cell in ["", formula, unparsable] {
            assert!(filtered(r#"<autoFilter ref="A1:B2"/>"#, cell).is_empty());
            for damaged in [
                r#"<autoFilter ref="A0:B2"/>"#,
                "<autoFilter/>",
                r#"<autoFilter ref="A1:B2"><filterColumn colId="7"/></autoFilter>"#,
            ] {
                // A lookalike end tag in a comment must not hide the filter after the cells.
                for after in ["", "<!-- </sheetData> -->"] {
                    assert_eq!(
                        filtered(format!("{damaged}{after}").as_str(), cell),
                        [Unsupported::DamagedFilter],
                        "{damaged}{after}"
                    );
                }
            }
        }
        let table = r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" ref="A1:B2"><autoFilter/></table>"#;
        assert!(check_part(table.as_bytes()).unwrap().is_empty());
        let prefixed = concat!(
            r#"<?xml version="1.0"?><!-- <table/> -->"#,
            r#"<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
            r#"<x:sheetData/><x:autoFilter/></x:worksheet>"#
        );
        assert_eq!(
            check_part(prefixed.as_bytes()).unwrap(),
            [Unsupported::DamagedFilter]
        );
    }

    #[test]
    fn a_filter_is_judged_on_a_sheet_without_cells_only_once_its_nesting_is_checked() {
        let sheet = |levels: usize| {
            let inner = levels - 1;
            format!(
                r#"<worksheet><sheetData><row r="1"/></sheetData><autoFilter ref="A1:B2"/>{}{}</worksheet>"#,
                "<a>".repeat(inner),
                "</a>".repeat(inner)
            )
        };
        assert!(check_part(sheet(256).as_bytes()).is_ok());
        let error = check_part(sheet(257).as_bytes()).unwrap_err();
        assert!(matches!(&error, EngineError::Unsafe(_)), "{error}");
        assert!(error.to_string().contains("nests"), "{error}");
    }

    #[test]
    fn root_start_tag_skips_prolog_and_strips_prefix() {
        assert_eq!(root_start_tag("<worksheet/>"), Some("worksheet"));
        assert_eq!(
            root_start_tag(r#"<?xml version="1.0"?><!-- <worksheet/> --><table ref="A1"/>"#),
            Some("table")
        );
        assert_eq!(
            root_start_tag(r#"<?xml version="1.0"?><x:worksheet xmlns:x="urn:x"/>"#),
            Some("worksheet")
        );
        assert_eq!(root_start_tag("</worksheet>"), None);
        assert_eq!(root_start_tag("<!-- unclosed"), None);
    }

    #[test]
    fn checks_defined_names_and_skips_binary_parts() {
        let workbook = format!(
            r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><definedNames><definedName name="Foo">{}1</definedName></definedNames></workbook>"#,
            "1+".repeat(5_000)
        );
        assert!(check_part(workbook.as_bytes()).is_err());
        assert!(check_part(&[0x89, b'P', b'N', b'G', 0xFF, 0x00]).is_ok());
    }

    #[test]
    fn prefilter_finds_formula_tags_in_any_spelling() {
        assert!(has_checked_element(b"<c><f>1</f></c>"));
        assert!(has_checked_element(b"<x:c><x:f t='array'>1</x:f></x:c>"));
        assert!(has_checked_element(
            b"<f
 t=\"shared\">1</f>"
        ));
        assert!(has_checked_element(
            b"<definedNames><definedName name=\"a\">1</definedName>"
        ));
        assert!(has_checked_element("<ñ:f>1</ñ:f>".as_bytes()));
        assert!(has_checked_element(b"<x:cfvo type='formula' val='1'/>"));
        assert!(has_checked_element(b"<f>1</f"));
        assert!(!has_checked_element(
            b"<row r=\"1\"><c r=\"A1\"><v>12</v></c><font/><fill/></row>"
        ));
    }

    #[test]
    fn a_byte_order_mark_does_not_skip_the_check() {
        let deep = format!(
            "\u{feff}{}",
            sheet(&format!("<c r=\"A1\"><f>{}1</f></c>", "(".repeat(300)))
        );
        assert!(check_part(deep.as_bytes()).is_err());
    }

    // The model keeps a filter and every rule in it, so a filter is nothing to warn about.
    #[test]
    fn reports_hyperlinks_and_validation_but_not_filters() {
        let xml = r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/><sheetProtection sheet="1"/><autoFilter ref="A1:B2"><filterColumn colId="0"><customFilters><customFilter val="1"/></customFilters></filterColumn></autoFilter><dataValidations count="0"/><hyperlinks/></worksheet>"#;
        let mut found = check_part(xml.as_bytes()).unwrap();
        found.sort();
        assert_eq!(
            found,
            [
                Unsupported::Hyperlinks,
                Unsupported::DataValidation,
                Unsupported::SheetProtection
            ]
        );
    }

    #[test]
    fn only_the_namespaces_excel_writes_in_every_sheet_lose_nothing() {
        let of_excel =
            |rest: &str| format!("http://schemas.microsoft.com/office/spreadsheetml/{rest}");
        for known in [
            "2009/9/ac",
            "2014/revision",
            "2015/revision2",
            "2016/revision10",
        ] {
            assert!(loses_nothing(&of_excel(known)), "{known}");
        }
        for unknown in ["", "2009/9/main", "2014", "20/revision", "ñññ/revision"] {
            assert!(!loses_nothing(&of_excel(unknown)), "{unknown}");
        }
    }

    fn kinds(xml: &str) -> Vec<Unsupported> {
        let mut found = check_part(xml.as_bytes()).unwrap();
        found.sort();
        found
    }

    #[test]
    fn reports_sheet_content_a_save_cannot_write() {
        let xml = concat!(
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" "#,
            r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
            r#"<sheetData/><scenarios><scenario name="High" count="1">"#,
            r#"<inputCells r="A1" val="2"/></scenario></scenarios>"#,
            r#"<customSheetViews><customSheetView guid="{00000000-0000-0000-0000-000000000001}"/>"#,
            r#"</customSheetViews><phoneticPr fontId="0"/><pageMargins left="0.7" right="0.7" "#,
            r#"top="0.75" bottom="0.75" header="0.3" footer="0.3"/><pageSetup r:id="rId1"/>"#,
            r#"<cellWatches><cellWatch r="A1"/></cellWatches><extLst>"#,
            r#"<ext uri="{05C60535-1F16-4fd2-B633-F4F36F0B64E0}" "#,
            r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
            r#"<x14:sparklineGroups/></ext>"#,
            r#"<ext uri="{3A4CF648-6AED-40f4-86FF-DC5316D8AED3}" "#,
            r#"xmlns:x15="http://schemas.microsoft.com/office/spreadsheetml/2010/11/main">"#,
            r#"<x15:slicerList/></ext></extLst></worksheet>"#
        );
        assert_eq!(
            kinds(xml),
            [
                Unsupported::Sparklines,
                Unsupported::Slicers,
                Unsupported::CustomViews,
                Unsupported::Scenarios,
                Unsupported::CellWatches
            ]
        );
    }

    #[test]
    fn unknown_extensions_and_attributes_of_a_sheet_are_reported_with_formulas_or_without() {
        let sheet = |root: &str, cell: &str, after: &str| {
            kinds(&format!(
                r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" {root}><sheetData><row r="1">{cell}</row></sheetData>{after}</worksheet>"#
            ))
        };
        let web = r#"<extLst><ext uri="{F7C9EE02-42E1-4005-9D12-6889AFFD525C}"><w:webExtensions xmlns:w="urn:w"/></ext></extLst>"#;
        let ignored = concat!(
            r#"<ignoredErrors><ignoredError xmlns:n="urn:n" sqref="A1" n:misleadingFormat="1"/>"#,
            "</ignoredErrors>"
        );
        let unknown = [
            ("", web),
            ("", ignored),
            (r#"xmlns:n="urn:n" n:note="1""#, ""),
            ("xmlns:n='urn:n' n:note='1'", ""),
            (
                "",
                r#"<sortState ref="A1:A2"><extLst><ext><n:a xmlns:n="urn:n"/></ext></extLst></sortState>"#,
            ),
            (
                r#"xmlns:n="urn:n""#,
                r#"<autoFilter ref="A1:B2"><filterColumn colId="0" n:note="1"/></autoFilter>"#,
            ),
            (
                r#"xmlns:n="urn:n""#,
                r#"<autoFilter ref="A1:B2"><sortState ref="A2:B2"><sortCondition ref="A2" n:note="1"/></sortState></autoFilter>"#,
            ),
        ];
        let excel = concat!(
            r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" "#,
            r#"mc:Ignorable="x14ac xr" "#,
            r#"xmlns:x14ac="http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac" "#,
            r#"xmlns:xr="http://schemas.microsoft.com/office/spreadsheetml/2014/revision" "#,
            r#"xmlns:xr3="http://schemas.microsoft.com/office/spreadsheetml/2016/revision3" "#,
            r#"xr:uid="{00000000-0001-0000-0000-000000000000}""#
        );
        let known = [
            (excel, r#"<sheetFormatPr x14ac:dyDescent="0.25"/>"#),
            (r#"xmlns:n="urn:n""#, ""),
            ("", r#"<extLst><ext uri="{0}"/></extLst>"#),
            (
                r#"xmlns:n="urn:n""#,
                concat!(
                    r#"<autoFilter ref="A1:B2"><filterColumn colId="0"><customFilters>"#,
                    r#"<customFilter val="1" n:on="1"/></customFilters><extLst><ext><n:a n:on="1"/></ext>"#,
                    r#"</extLst></filterColumn><sortState ref="A2:B2"><extLst><ext><n:a/></ext></extLst>"#,
                    r#"</sortState><extLst><ext><n:a/></ext></extLst></autoFilter>"#
                ),
            ),
            (
                "",
                r#"<conditionalFormatting><cfRule><extLst><ext uri="{0}"><n:id xmlns:n="urn:n">1</n:id></ext></extLst></cfRule></conditionalFormatting>"#,
            ),
        ];
        for cell in ["", r#"<c r="A1"><f>1+1</f></c>"#] {
            for (root, after) in unknown {
                let found = sheet(root, cell, after);
                assert_eq!(found, [Unsupported::UnknownExtensions], "{root}{after}");
            }
            for (root, after) in known {
                assert!(sheet(root, cell, after).is_empty(), "{root}{after}");
            }
        }
        let styles = format!(r#"<styleSheet>{web}</styleSheet>"#);
        assert!(kinds(&styles).is_empty());
    }

    #[test]
    fn reports_workbook_protection_and_custom_views() {
        let xml = concat!(
            r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
            r#"<workbookProtection lockStructure="1"/><sheets/><customWorkbookViews>"#,
            r#"<customWorkbookView name="v" guid="{00000000-0000-0000-0000-000000000001}" "#,
            r#"windowWidth="100" windowHeight="100" activeSheetId="1"/></customWorkbookViews>"#,
            r#"</workbook>"#
        );
        assert_eq!(
            kinds(xml),
            [Unsupported::CustomViews, Unsupported::WorkbookProtection]
        );
    }

    #[test]
    fn workbook_protection_is_reported_only_when_it_locks_something() {
        let hash_only = concat!(
            r#"<workbookProtection workbookAlgorithmName="SHA-512" "#,
            r#"workbookHashValue="aGFzaA==" workbookSaltValue="c2FsdA==" "#,
            r#"workbookSpinCount="100000"/>"#
        );
        let cases = [
            ("<workbookProtection/>", false),
            (
                r#"<workbookProtection lockStructure="0" lockWindows="false" lockRevision="0"/>"#,
                false,
            ),
            (r#"<workbookProtection lockStructure="1"/>"#, true),
            (r#"<workbookProtection lockWindows="true"/>"#, true),
            (r#"<workbookProtection revisionsPassword="CC1A"/>"#, true),
            (hash_only, true),
        ];
        // A defined name sends the part to the full parse; without one it is judged unparsed.
        let defined = r#"<definedNames><definedName name="Rate">0.2</definedName></definedNames>"#;
        for (protection, locks) in cases {
            for names in ["", defined] {
                let xml = format!(
                    r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">{protection}<sheets/>{names}</workbook>"#
                );
                let expected: &[Unsupported] = if locks {
                    &[Unsupported::WorkbookProtection]
                } else {
                    &[]
                };
                assert_eq!(kinds(&xml), expected, "{xml}");
            }
        }
    }

    #[test]
    fn a_protection_that_cannot_be_read_is_reported() {
        let unclosed = "<workbook><workbookProtection/><sheets>";
        assert_eq!(kinds(unclosed), [Unsupported::WorkbookProtection]);
        let elsewhere = "<worksheet><sheetData/><workbookProtection/></worksheet>";
        assert_eq!(kinds(elsewhere), [Unsupported::WorkbookProtection]);
        let commented =
            "<workbook><!-- <workbookProtection lockStructure=\"1\"/> --><sheets/></workbook>";
        assert!(kinds(commented).is_empty());
    }

    // A phonetic run holds the furigana of a text, which IronCalc reads past and a save that
    // writes the strings again loses; the phonetic settings alone show nothing.
    #[test]
    fn phonetic_runs_are_reported_wherever_they_are() {
        let strings = r#"<sst><si><t>x</t><rPh sb="0" eb="1"><t>y</t></rPh></si></sst>"#;
        assert_eq!(kinds(strings), [Unsupported::Phonetic]);
        let inline = sheet(
            r#"<c r="A1" t="inlineStr"><is><t>x</t><rPh sb="0" eb="1"><t>y</t></rPh></is></c>"#,
        );
        assert_eq!(kinds(&inline), [Unsupported::Phonetic]);
        let settings = r#"<worksheet><sheetData/><phoneticPr fontId="0"/></worksheet>"#;
        assert!(kinds(settings).is_empty());
    }

    // Without a formula to check, the part is never parsed, so even a damaged one is judged.
    #[test]
    fn a_part_without_formulas_is_judged_by_its_tag_names() {
        assert_eq!(
            kinds(r#"<sst><si><t>x</t><rPh sb="0" eb="1"><t>y</t>"#),
            [Unsupported::Phonetic]
        );
        assert!(kinds("<sst><si><t>plain</t></si></sst>").is_empty());
    }

    const EXTENDED_RULE: &str = concat!(
        r#"<worksheet><sheetData/><extLst><ext uri="{78C0D931-6437-407d-A8EE-F0AAD7539E65}" "#,
        r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main" "#,
        r#"xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">"#,
        r#"<x14:conditionalFormattings><x14:conditionalFormatting>"#,
        r#"<x14:cfRule type="TYPE" priority="1" id="{00000000-0000-0000-0000-000000000001}">"#,
        r#"<xm:f>Other!$A$1</xm:f></x14:cfRule><xm:sqref>A1:A3</xm:sqref>"#,
        r#"</x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst></worksheet>"#
    );

    // IronCalc reads an expression from the extension list and writes it back; the rest of
    // what it reads there is in `extended_rules`.
    #[test]
    fn reports_extended_rules_ironcalc_does_not_read() {
        assert_eq!(
            kinds(&EXTENDED_RULE.replace("TYPE", "cellIs")),
            [Unsupported::ExtendedConditionalFormats]
        );
        assert!(kinds(&EXTENDED_RULE.replace("TYPE", "expression")).is_empty());
        let plain = sheet("").replace(
            "</worksheet>",
            concat!(
                r#"<conditionalFormatting sqref="A1"><cfRule type="cellIs" operator="greaterThan">"#,
                r#"<formula>1</formula></cfRule></conditionalFormatting></worksheet>"#
            ),
        );
        assert!(kinds(&plain).is_empty());
    }

    #[test]
    fn engine_stack_survives_the_longest_allowed_chain() {
        let longest = zenkai_xlsx_reader::limits::MAX_FORMULA_CHARS;
        let deepest = zenkai_xlsx_reader::limits::MAX_FORMULA_DEPTH;
        assert_eq!(
            shown(format!("={}1", "1+".repeat((longest - 2) / 2))),
            "4096"
        );
        assert_eq!(shown(format!("={}1", "-".repeat(longest - 2))), "1");
        let nested = format!("{}1{}", "--(".repeat(deepest), ")".repeat(deepest));
        assert_eq!(shown(format!("={nested}")), "1");
        assert_eq!(shown(format!("=0{}", "%".repeat(longest - 2))), "0");
    }

    // As deep as the characters of a formula let brackets go, past what a file may hold.
    #[test]
    #[ignore = "run on its own by the test below"]
    fn a_formula_of_brackets_alone() {
        let room = zenkai_xlsx_reader::limits::MAX_FORMULA_CHARS - 2;
        let closed = format!("={}1{}", "(".repeat(room / 2), ")".repeat(room / 2));
        let unclosed = format!("={}1", "(".repeat(room));
        for (formula, shown) in [(closed, Some("1")), (unclosed, None)] {
            let text = run_with_engine_stack(move || {
                let mut book = crate::Workbook::new_empty()?;
                book.model
                    .set_user_input(0, 1, 1, &formula)
                    .map_err(EngineError::Rejected)?;
                let (sheet, cell) = (zenkai_types::SheetId(0), zenkai_types::CellPos::default());
                Ok(crate::Engine::cell(&book, sheet, cell).text)
            });
            if let Some(shown) = shown {
                assert_eq!(text.unwrap(), shown);
            }
        }
    }

    #[test]
    fn engine_stack_survives_the_longest_formula_of_brackets() {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "preflight::tests::a_formula_of_brackets_alone",
                "--exact",
                "--ignored",
            ])
            .output()
            .unwrap();
        let told = String::from_utf8_lossy(&child.stdout);
        assert_eq!(child.status.code(), Some(0), "{told}");
        assert!(told.contains("1 passed"), "{told}");
    }

    fn shown(formula: String) -> String {
        let result = run_with_engine_stack(move || {
            let mut book = crate::Workbook::new_empty()?;
            crate::Engine::set_input(
                &mut book,
                zenkai_types::SheetId(0),
                zenkai_types::CellPos::default(),
                &formula,
            )?;
            Ok(crate::Engine::cell(
                &book,
                zenkai_types::SheetId(0),
                zenkai_types::CellPos::default(),
            )
            .text)
        });
        result.unwrap()
    }

    #[test]
    fn engine_thread_panic_becomes_an_error() {
        let result: Result<(), EngineError> = run_with_engine_stack(|| panic!("simulated"));
        let message = result.unwrap_err().to_string();
        assert!(message.contains("damaged"), "{message}");
    }
}

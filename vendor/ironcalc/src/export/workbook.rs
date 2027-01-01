#![allow(clippy::unwrap_used)]

//! A workbook is composed of workbook-level properties and a collection of 1 or more sheets.
//! The workbook part and corresponding properties comprise data
//! used to set application and workbook-level operational state. The workbook also serves to bind all the sheets
//! and child elements into an organized single file. The workbook XML attributes and elements include information
//! about what application last saved the file, where and how the windows of the workbook were positioned, and
//! an enumeration of the worksheets in the workbook.
//! This is the XML for the smallest possible (blank) workbook:
//!
//! ```xml
//! <workbook>
//!   <sheets>
//!     <sheet name="Sheet1" sheetId="1" r:id="rId1"/>
//!   </sheets>
//! </workbook>
//! ```
//!
//! Note that this workbook has a single sheet, named Sheet1. An Id for the sheet is required, and a relationship Id
//! pointing to the location of the sheet definition is also required.
//!
//!
//!
//! The most important objet of this part is a collection of all the sheets and all the defined names
//! of the workbook.
//!
//! It also may hold state properties like the selected tab

//! # bookViews
//!

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};

use ironcalc_base::expressions::parser::{
    new_parser_english, stringify::to_excel_string, structured_reference::forget_tables_in_name,
};
use ironcalc_base::expressions::types::CellReferenceRC;
use ironcalc_base::types::{
    CalculationMode, CalculationSettings, DateSystem, DefinedName, ReferenceStyle, SheetState,
    Table, Workbook,
};
use ironcalc_base::{with_sheet_lost, with_sheets_renamed};

use super::auto_filter::{get_filter_database_xml, is_filter_database};
use super::escape::{escape_text_of_file, escape_xml};
use super::number_text::NumberText;
use super::xml_constants::XML_DECLARATION;
use super::LoadCalculation;

// Which macro a name is. An export writes no macros, so the name goes as a plain one.
const MACRO_ATTRIBUTES: [&str; 5] = [
    "function",
    "vbProcedure",
    "xlm",
    "functionGroupId",
    "shortcutKey",
];

/// The text of the `<definedName>` element of each of `names`, escaped. Formulas are stored in
/// IronCalc's internal English form (`LAMBDA(x,x+1)`); Excel expects future-function and
/// lambda-parameter prefixes (`_xlfn.LAMBDA(_xlpm.x,_xlpm.x+1)`), so they are parsed and
/// re-stringified. A structured reference to a table `keeps_table` refuses is written as the
/// range it reads. A sheet the workbook lacks stays, as the file the names go into may have it.
pub fn get_defined_name_formulas(
    workbook: &Workbook,
    names: &[&DefinedName],
    keeps_table: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    defined_name_formulas(
        workbook,
        &workbook.tables,
        names,
        keeps_table,
        MissingSheets::Kept,
    )
}

// What is written of a name that reads a sheet the workbook lacks.
#[derive(Clone, Copy)]
enum MissingSheets {
    // The file the names go into may list it, as a macro sheet.
    Kept,
    // `#REF!`, as of a deleted sheet.
    Lost,
}

// Each once and in upper case, as `present` holds them. Those of other workbooks are not read.
fn missing_sheets_in(formula: &str, present: &HashSet<String>) -> BTreeSet<String> {
    let missing = RefCell::new(BTreeSet::new());
    with_sheets_renamed(formula, |sheet| {
        let sheet = sheet.to_uppercase();
        if !present.contains(&sheet) {
            missing.borrow_mut().insert(sheet);
        }
        None
    });
    missing.into_inner()
}

fn without_missing_sheets(formula: &str, present: &HashSet<String>) -> String {
    missing_sheets_in(formula, present)
        .iter()
        .fold(formula.to_string(), |left, sheet| {
            with_sheet_lost(&left, sheet).unwrap_or(left)
        })
}

// `tables` may cover other cells than those of the workbook, once a row or column edit moved them.
fn defined_name_formulas(
    workbook: &Workbook,
    tables: &HashMap<String, Table>,
    names: &[&DefinedName],
    keeps_table: &dyn Fn(&str) -> bool,
    missing_sheets: MissingSheets,
) -> Vec<String> {
    if names.is_empty() {
        return Vec::new();
    }
    let worksheet_names: Vec<String> = workbook.worksheets.iter().map(|s| s.name.clone()).collect();
    let mut parser = new_parser_english(
        worksheet_names.clone(),
        workbook.get_defined_names_with_scope(),
        tables.clone(),
    );
    let parse_context = CellReferenceRC {
        sheet: workbook
            .worksheets
            .first()
            .map(|ws| ws.name.clone())
            .unwrap_or_else(|| "Sheet1".to_string()),
        row: 1,
        column: 1,
    };
    let present: HashSet<String> = worksheet_names
        .iter()
        .map(|name| name.to_uppercase())
        .collect();
    names
        .iter()
        .map(|name| {
            // A formula that fails to parse stringifies back to itself unchanged.
            let formula_body = name.formula.strip_prefix('=').unwrap_or(&name.formula);
            let formula_body = match missing_sheets {
                MissingSheets::Kept => Cow::Borrowed(formula_body),
                MissingSheets::Lost => Cow::Owned(without_missing_sheets(formula_body, &present)),
            };
            let mut node = parser.parse(&formula_body, &parse_context);
            forget_tables_in_name(&mut node, &worksheet_names, keeps_table);
            escape_xml(&to_excel_string(&node, &parse_context)).to_string()
        })
        .collect()
}

// Only what differs from the defaults of the schema is written, as Excel does, in the order
// of its attributes.
fn get_calculation_xml(settings: &CalculationSettings, load: LoadCalculation) -> String {
    let defaults = CalculationSettings::default();
    let flag = |name: &'static str, value: bool, default: bool| {
        (value != default).then(|| (name, u8::from(value).to_string()))
    };
    let mode = match settings.mode {
        CalculationMode::Automatic => None,
        CalculationMode::AutomaticExceptTables => Some("autoNoTable"),
        CalculationMode::Manual => Some("manual"),
    };
    let reference_style = match settings.reference_style {
        ReferenceStyle::A1 => None,
        ReferenceStyle::R1C1 => Some("R1C1"),
    };
    let count = settings.iterate_count;
    let delta = settings.iterate_delta;
    let attributes: String = [
        mode.map(|mode| ("calcMode", mode.to_string())),
        flag(
            "fullCalcOnLoad",
            settings.full_calculation_on_load || load == LoadCalculation::Full,
            defaults.full_calculation_on_load,
        ),
        reference_style.map(|style| ("refMode", style.to_string())),
        flag("iterate", settings.iterate, defaults.iterate),
        (count != defaults.iterate_count).then(|| ("iterateCount", count.to_string())),
        (delta != defaults.iterate_delta).then(|| ("iterateDelta", NumberText(delta).to_string())),
        flag(
            "fullPrecision",
            settings.full_precision,
            defaults.full_precision,
        ),
        flag(
            "calcOnSave",
            settings.calculate_on_save,
            defaults.calculate_on_save,
        ),
        flag("concurrentCalc", settings.concurrent, defaults.concurrent),
        settings
            .concurrent_threads
            .map(|threads| ("concurrentManualCount", threads.to_string())),
        flag(
            "forceFullCalc",
            settings.force_full_calculation,
            defaults.force_full_calculation,
        ),
    ]
    .into_iter()
    .flatten()
    .map(|(name, value)| format!(" {name}=\"{value}\""))
    .collect();
    format!("<calcPr{attributes}/>")
}

pub(crate) fn get_workbook_xml(
    workbook: &Workbook,
    tables: &HashMap<String, Table>,
    selected_sheet: u32,
    load: LoadCalculation,
    keeps_table: &dyn Fn(&str) -> bool,
) -> String {
    // sheets
    // <sheet name="Sheet1" sheetId="1" r:id="rId1"/>
    let mut sheets_str: Vec<String> = vec![];
    let mut sheet_id_to_sheet_index: HashMap<u32, u32> = HashMap::new();
    for (sheet_index, worksheet) in workbook.worksheets.iter().enumerate() {
        let name = &worksheet.name;
        let name = escape_xml(name);
        let sheet_id = worksheet.sheet_id;
        let state_str = match &worksheet.state {
            SheetState::Visible => "",
            SheetState::Hidden => " state=\"hidden\"",
            SheetState::VeryHidden => " state=\"veryHidden\"",
        };

        sheets_str.push(format!(
            "<sheet name=\"{name}\" sheetId=\"{sheet_id}\" r:id=\"rId{}\"{state_str}/>",
            sheet_index + 1
        ));
        sheet_id_to_sheet_index.insert(sheet_id, sheet_index as u32);
    }

    // defined names
    // <definedName localSheetId="4" name="answer">shared!$G$5</definedName>
    // <definedName name="numbers">Sheet1!$A$16:$A$18</definedName>
    let mut written_names: Vec<&DefinedName> = vec![];
    let mut name_attributes: Vec<String> = vec![];
    let filtered_sheets: Vec<u32> = workbook
        .worksheets
        .iter()
        .filter(|sheet| sheet.auto_filter.is_some())
        .map(|sheet| sheet.sheet_id)
        .collect();
    for defined_name in &workbook.defined_names {
        // Written from the sheet's AutoFilter below.
        if is_filter_database(&defined_name.name)
            && defined_name
                .sheet_id
                .is_some_and(|id| filtered_sheets.contains(&id))
        {
            continue;
        }
        let name = &defined_name.name;
        let name = escape_xml(name);
        let local_sheet_id = if let Some(sheet_id) = defined_name.sheet_id {
            // In Excel the localSheetId is actually the index of the sheet. A name of a sheet
            // that is not written, as the chart sheets of a file, has none and is left out.
            let Some(excel_local_sheet_id) = sheet_id_to_sheet_index.get(&sheet_id) else {
                continue;
            };
            format!(" localSheetId=\"{excel_local_sheet_id}\"")
        } else {
            "".to_string()
        };
        let others: String = defined_name
            .attributes
            .iter()
            .filter(|(name, _)| !MACRO_ATTRIBUTES.contains(&name.as_str()))
            .map(|(name, value)| format!(" {name}=\"{}\"", escape_text_of_file(value)))
            .collect();
        name_attributes.push(format!("name=\"{name}\"{local_sheet_id}{others}"));
        written_names.push(defined_name);
    }
    // A name reads the range a table gave it, unless the part of the table goes with this one.
    let formulas = defined_name_formulas(
        workbook,
        tables,
        &written_names,
        keeps_table,
        MissingSheets::Lost,
    );
    let mut defined_names_str: Vec<String> = name_attributes
        .iter()
        .zip(formulas)
        .map(|(attributes, formula)| format!("<definedName {attributes}>{formula}</definedName>"))
        .collect();

    defined_names_str.push(get_filter_database_xml(&workbook.worksheets));
    let sheets = sheets_str.join("");
    let defined_names = defined_names_str.join("");
    let workbook_pr = match workbook.settings.date_system {
        DateSystem::Date1900 => "",
        DateSystem::Date1904 => "<workbookPr date1904=\"1\"/>",
    };
    let calculation = get_calculation_xml(&workbook.settings.calculation, load);
    format!("{XML_DECLARATION}\n\
    <workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
    {workbook_pr}<bookViews>
    <workbookView activeTab=\"{selected_sheet}\"/>\
    </bookViews>
      <sheets>\
        {sheets}\
      </sheets>\
      <definedNames>\
        {defined_names}\
      </definedNames>\
      {calculation}\
    </workbook>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_sheet_read_many_times_is_taken_out_once() {
        let present = HashSet::from(["SHEET1".to_string()]);
        let formula = "SUM(Macro1!$A$1,MACRO1!$B$1,Sheet1!$A$1,Macro1!$C$1,'My Macros'!$A$1)";
        let missing = missing_sheets_in(formula, &present);
        assert_eq!(
            missing.into_iter().collect::<Vec<_>>(),
            ["MACRO1", "MY MACROS"]
        );
        assert_eq!(
            without_missing_sheets(formula, &present),
            "SUM(#REF!,#REF!,Sheet1!$A$1,#REF!,#REF!)"
        );
    }
}

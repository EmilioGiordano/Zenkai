use ironcalc_base::types::{CachedValue, Cell, FormulaValue, StoredKind, Workbook};

use super::{
    escape::{escape_xml, space_attribute},
    xml_constants::XML_DECLARATION,
};

/// The `<si>` element of one shared string, as the shared strings part holds it.
pub fn get_shared_string_item_xml(text: &str) -> String {
    let space = space_attribute(text);
    format!("<si><t{space}>{}</t></si>", escape_xml(text))
}

// The place of the text a cell is written with, when it is written as a shared string.
fn shared_string_of(cell: &Cell) -> Option<usize> {
    let value = match cell {
        Cell::SharedString { si, .. } => return usize::try_from(*si).ok(),
        Cell::CellFormula { v, .. } => v,
        Cell::ArrayFormula(formula) => &formula.v,
        _ => return None,
    };
    let error = match value {
        FormulaValue::Error(error) => error.as_ref(),
        FormulaValue::Cached(cached) | FormulaValue::Circular(cached) => match &**cached {
            CachedValue::Error(error) => error,
            _ => return None,
        },
        _ => return None,
    };
    let stored = error.stored.as_ref()?;
    match stored.kind {
        StoredKind::SharedString => stored.text.trim().parse().ok(),
        StoredKind::Error | StoredKind::Date => None,
    }
}

/// Whether some cell is written with each shared string, by its place in the list.
pub fn shared_strings_in_use(workbook: &Workbook) -> Vec<bool> {
    let mut in_use = vec![false; workbook.shared_strings.len()];
    for worksheet in &workbook.worksheets {
        for (_, _, cell) in worksheet.sheet_data.iter() {
            if let Some(used) = shared_string_of(cell).and_then(|si| in_use.get_mut(si)) {
                *used = true;
            }
        }
    }
    in_use
}

pub(crate) fn get_shared_strings_xml(model: &Workbook) -> String {
    let mut shared_strings: Vec<String> = vec![];
    let count = &model.shared_strings.len();
    let unique_count = &model.shared_strings.len();
    // The cells name the strings by their place, so one no cell uses leaves an empty item.
    for (shared_string, used) in model
        .shared_strings
        .iter()
        .zip(shared_strings_in_use(model))
    {
        shared_strings.push(get_shared_string_item_xml(match used {
            true => shared_string,
            false => "",
        }));
    }
    format!("{}\n\
      <sst xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" count=\"{count}\" uniqueCount=\"{unique_count}\">\
        {}\
      </sst>", XML_DECLARATION, shared_strings.join(""))
}

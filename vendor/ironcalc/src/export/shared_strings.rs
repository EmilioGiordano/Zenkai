use ironcalc_base::types::{Cell, Workbook};

use super::{
    escape::{escape_xml, space_attribute},
    xml_constants::XML_DECLARATION,
};

/// The `<si>` element of one shared string, as the shared strings part holds it.
pub fn get_shared_string_item_xml(text: &str) -> String {
    let space = space_attribute(text);
    format!("<si><t{space}>{}</t></si>", escape_xml(text))
}

/// Whether each shared string is the text of some cell, by its place in the list.
pub fn shared_strings_in_use(workbook: &Workbook) -> Vec<bool> {
    let mut in_use = vec![false; workbook.shared_strings.len()];
    for worksheet in &workbook.worksheets {
        for (_, _, cell) in worksheet.sheet_data.iter() {
            let Cell::SharedString { si, .. } = cell else {
                continue;
            };
            if let Some(used) = usize::try_from(*si).ok().and_then(|si| in_use.get_mut(si)) {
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

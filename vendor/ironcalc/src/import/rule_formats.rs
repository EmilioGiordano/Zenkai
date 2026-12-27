//! The formats the conditional rules of a workbook point at.

use std::collections::HashMap;

use ironcalc_base::types::Dxf;

use crate::export::dxfs_styles::get_dxf_xml;

/// The formats of the styles part that hold exactly what a save would write for them, by that
/// text. Another one may hold what the model does not read, such as a gradient, so a rule that
/// has a format of its own must not take it.
pub(super) type FormatsAsWritten = HashMap<String, u32>;

pub(super) struct RuleFormats<'a> {
    dxfs: &'a mut Vec<Dxf>,
    /// How many the file lists: the ones after them are of rules that hold their own.
    listed: usize,
    as_written: FormatsAsWritten,
}

impl<'a> RuleFormats<'a> {
    pub(super) fn new(dxfs: &'a mut Vec<Dxf>, as_written: FormatsAsWritten) -> RuleFormats<'a> {
        RuleFormats {
            listed: dxfs.len(),
            dxfs,
            as_written,
        }
    }

    pub(super) fn is_listed(&self, id: u32) -> bool {
        (id as usize) < self.listed
    }

    /// The index of a format that the list of the file does not give to the rule. It is the one
    /// already there when there is one, or each save would add it again.
    pub(super) fn id_of(&mut self, dxf: Dxf) -> u32 {
        let written = get_dxf_xml(&dxf);
        if let Some(&id) = self.as_written.get(&written) {
            if self.dxfs.get(id as usize) == Some(&dxf) {
                return id;
            }
        }
        let id = self.dxfs.len() as u32;
        self.dxfs.push(dxf);
        self.as_written.insert(written, id);
        id
    }
}

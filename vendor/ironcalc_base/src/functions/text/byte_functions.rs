// FINDB, LEFTB, LENB, MIDB, REPLACEB, RIGHTB, SEARCHB
//
// IronCalc does not implement DBCS (Double Byte Character Set) locales.
// For non-DBCS locales all *B functions but LENB behave identically to their non-B
// counterparts, so we simply delegate.

use crate::{
    calc_result::CalcResult,
    expressions::{parser::Node, types::CellReferenceIndex},
    model::Model,
    text_limit::text_length,
};

impl<'a> Model<'a> {
    pub(crate) fn fn_findb(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.fn_find(args, cell)
    }

    pub(crate) fn fn_leftb(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.fn_left(args, cell)
    }

    pub(crate) fn fn_lenb(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        // Deliberate: in Excel an emoji counts as two here in both versions.
        self.lengths(args, cell, text_length)
    }

    pub(crate) fn fn_midb(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.fn_mid(args, cell)
    }

    pub(crate) fn fn_replaceb(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.fn_replace(args, cell)
    }

    pub(crate) fn fn_rightb(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.fn_right(args, cell)
    }

    pub(crate) fn fn_searchb(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.fn_search(args, cell)
    }
}

use std::{collections::HashMap, sync::Arc};

use crate::{
    expressions::parser::{
        static_analysis::{cut_range_names, may_give_several_cells},
        Node,
    },
    model::Model,
};

/// The plain formulas over a name that points at a range, or holds a formula that may give one, as
/// they are evaluated: with an `@` before the name. A formula typed while the name pointed at one
/// cell holds none, and as in Excel it shows none until the file is opened again, but it does take
/// one cell of the range.
#[derive(Default)]
pub(crate) struct NameCuts {
    has_range_names: bool,
    // By sheet and formula index; None for a formula that means the same without an `@`.
    cuts: HashMap<(u32, i32), Option<Arc<Node>>>,
}

impl Model<'_> {
    // Names change only before a full evaluation, but an index may hold another formula at each.
    pub(crate) fn start_name_cuts(&mut self) {
        self.name_cuts = NameCuts {
            has_range_names: self
                .workbook
                .defined_names
                .iter()
                .any(|name| may_give_several_cells(&name.formula)),
            cuts: HashMap::new(),
        };
    }

    pub(crate) fn forget_name_cuts(&mut self) {
        self.name_cuts.cuts.clear();
    }

    pub(crate) fn name_cut(&mut self, sheet: u32, formula: i32, node: &Node) -> Option<Arc<Node>> {
        if !self.name_cuts.has_range_names {
            return None;
        }
        self.name_cuts
            .cuts
            .entry((sheet, formula))
            .or_insert_with(|| cut_range_names(node).map(Arc::new))
            .clone()
    }
}

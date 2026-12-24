use ironcalc_base::{
    expressions::parser::{
        structured_reference::{any_node, has_structured_reference},
        Node,
    },
    may_keep_stored_value, Function,
};

/// Whether a reference of the formula names a sheet, its own included. Excel refuses a file that
/// shares such a formula.
pub fn names_a_sheet(formula: &Node) -> bool {
    any_node(formula, &|node| match node {
        Node::ReferenceKind {
            sheet_name,
            structured,
            ..
        }
        | Node::RangeKind {
            sheet_name,
            structured,
            ..
        }
        | Node::WrongRangeKind {
            sheet_name,
            structured,
            ..
        } => sheet_name.is_some() && structured.is_none(),
        Node::WrongReferenceKind { sheet_name, .. } => sheet_name.is_some(),
        _ => false,
    })
}

/// Whether the formula holds what a shared formula cannot: a reference that names a sheet, a
/// range between two expressions, an array constant or a LAMBDA ([MS-XLSB] 2.5.98.98 and
/// [MS-XLS] 2.5.198.118, SharedParsedFormula, list them; the xlsx schema does not).
fn excel_never_shares(formula: &Node) -> bool {
    names_a_sheet(formula)
        || any_node(formula, &|node| match node {
            Node::FunctionKind { kind, .. } => *kind == Function::Lambda,
            Node::OpRangeKind { .. }
            | Node::ArrayKind(_)
            | Node::LambdaDefKind { .. }
            | Node::LambdaCallKind { .. } => true,
            _ => false,
        })
}

/// Whether each cell writes the formula in full. Besides what Excel never shares: raw text that
/// did not parse, which does not shift with the row; names of tables, as Excel writes them; and
/// unknown functions, which may be of an add-in, bound names and `A1#`, none seen shared in a
/// file of Excel.
pub(super) fn written_in_full(formula: &Node) -> bool {
    excel_never_shares(formula)
        || has_structured_reference(formula)
        || may_keep_stored_value(formula)
        || any_node(formula, &|node| {
            matches!(
                node,
                Node::TableNameKind(_)
                    | Node::NamedVariableKind { .. }
                    | Node::SpillRangeOperator { .. }
            )
        })
}

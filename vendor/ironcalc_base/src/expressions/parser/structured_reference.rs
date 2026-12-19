use super::Node;
use crate::expressions::token::{TableReference, TableSpecifier};

/// A structured reference as a formula wrote it, such as `Sales[[#Data],[Qty]]`. The parser
/// keeps it on the reference or range it resolves to.
#[derive(PartialEq, Clone, Debug)]
pub struct StructuredReference {
    pub table_name: String,
    pub specifier: Option<TableSpecifier>,
    pub table_reference: Option<TableReference>,
}

/// Forgets the structured references to the tables `keeps` refuses, so they are written as
/// the ranges they read: a file without the table cannot hold them. The walk keeps its own
/// stack, as formulas can nest deeply.
pub fn forget_structured_references(node: &mut Node, keeps: &dyn Fn(&str) -> bool) {
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        match node {
            Node::ReferenceKind { structured, .. } | Node::RangeKind { structured, .. } => {
                if structured
                    .as_ref()
                    .is_some_and(|reference| !keeps(&reference.table_name))
                {
                    *structured = None;
                }
            }
            Node::OpRangeKind { left, right }
            | Node::OpConcatenateKind { left, right }
            | Node::OpSumKind { left, right, .. }
            | Node::OpProductKind { left, right, .. }
            | Node::OpPowerKind { left, right }
            | Node::CompareKind { left, right, .. } => {
                pending.push(left);
                pending.push(right);
            }
            Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
                pending.extend(args.iter_mut());
            }
            Node::LambdaCallKind { lambda, args } => {
                pending.push(lambda);
                pending.extend(args.iter_mut());
            }
            Node::LambdaDefKind { body: child, .. }
            | Node::ImplicitIntersection { child, .. }
            | Node::SpillRangeOperator { child }
            | Node::UnaryKind { right: child, .. } => pending.push(child),
            Node::BooleanKind(_)
            | Node::NumberKind(_)
            | Node::StringKind(_)
            | Node::WrongReferenceKind { .. }
            | Node::WrongRangeKind { .. }
            | Node::ArrayKind(_)
            | Node::DefinedNameKind(_)
            | Node::TableNameKind(_)
            | Node::NamedVariableKind { .. }
            | Node::ErrorKind(_)
            | Node::ParseErrorKind { .. }
            | Node::EmptyArgKind => {}
        }
    }
}

/// Whether the formula holds a structured reference it writes as such.
pub fn has_structured_reference(node: &Node) -> bool {
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        match node {
            Node::ReferenceKind { structured, .. } | Node::RangeKind { structured, .. } => {
                if structured.is_some() {
                    return true;
                }
            }
            Node::OpRangeKind { left, right }
            | Node::OpConcatenateKind { left, right }
            | Node::OpSumKind { left, right, .. }
            | Node::OpProductKind { left, right, .. }
            | Node::OpPowerKind { left, right }
            | Node::CompareKind { left, right, .. } => {
                pending.push(left);
                pending.push(right);
            }
            Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
                pending.extend(args);
            }
            Node::LambdaCallKind { lambda, args } => {
                pending.push(lambda);
                pending.extend(args);
            }
            Node::LambdaDefKind { body: child, .. }
            | Node::ImplicitIntersection { child, .. }
            | Node::SpillRangeOperator { child }
            | Node::UnaryKind { right: child, .. } => pending.push(child),
            Node::BooleanKind(_)
            | Node::NumberKind(_)
            | Node::StringKind(_)
            | Node::WrongReferenceKind { .. }
            | Node::WrongRangeKind { .. }
            | Node::ArrayKind(_)
            | Node::DefinedNameKind(_)
            | Node::TableNameKind(_)
            | Node::NamedVariableKind { .. }
            | Node::ErrorKind(_)
            | Node::ParseErrorKind { .. }
            | Node::EmptyArgKind => {}
        }
    }
    false
}

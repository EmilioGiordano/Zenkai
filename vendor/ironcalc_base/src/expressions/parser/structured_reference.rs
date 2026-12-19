use super::Node;
use crate::expressions::token::{Error, TableReference, TableSpecifier};

/// A structured reference as a formula wrote it, such as `Sales[[#Data],[Qty]]`. The parser
/// keeps it on the reference or range it resolves to.
#[derive(PartialEq, Clone, Debug)]
pub struct StructuredReference {
    pub table_name: String,
    pub specifier: Option<TableSpecifier>,
    pub table_reference: Option<TableReference>,
}

impl StructuredReference {
    /// The text as Excel writes it in a file, which reads back the same: `Sales[Qty]`,
    /// `Sales[#Totals]` or `Sales[[#This Row],[Jan]:[Dec]]`.
    pub fn to_formula_text(&self) -> String {
        let table = &self.table_name;
        let bracketed = |column: &str| format!("[{}]", escape_column(column));
        match (&self.specifier, &self.table_reference) {
            // `Sales[]` reads back as the bare table name, so the same rows are named.
            (None, None) => format!("{table}[#Data]"),
            (Some(specifier), None) => format!("{table}[{}]", specifier_text(specifier)),
            // Excel writes a lone column in one pair of brackets unless its name starts or
            // ends with a space.
            (None, Some(TableReference::ColumnReference(column))) if column.trim() == column => {
                format!("{table}[{}]", escape_column(column))
            }
            (specifier, Some(reference)) => {
                let columns = match reference {
                    TableReference::ColumnReference(column) => bracketed(column),
                    TableReference::RangeReference((first, last)) => {
                        format!("{}:{}", bracketed(first), bracketed(last))
                    }
                };
                match specifier {
                    Some(specifier) => {
                        format!("{table}[[{}],{columns}]", specifier_text(specifier))
                    }
                    None => format!("{table}[{columns}]"),
                }
            }
        }
    }
}

fn specifier_text(specifier: &TableSpecifier) -> &'static str {
    match specifier {
        TableSpecifier::All => "#All",
        TableSpecifier::Data => "#Data",
        TableSpecifier::Headers => "#Headers",
        TableSpecifier::ThisRow => "#This Row",
        TableSpecifier::Totals => "#Totals",
    }
}

// Inside a column name `'` escapes the characters a structured reference uses itself.
fn escape_column(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for character in name.chars() {
        if matches!(character, '[' | ']' | '#' | '\'') {
            escaped.push('\'');
        }
        escaped.push(character);
    }
    escaped
}

/// Forgets the structured references to the tables `keeps` refuses, so they are written as
/// the ranges they read: a file without the table cannot hold them. The walk keeps its own
/// stack, as formulas can nest deeply.
pub fn forget_structured_references(node: &mut Node, keeps: &dyn Fn(&str) -> bool) {
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        if let Node::WrongRangeKind {
            structured: Some(reference),
            ..
        } = &*node
        {
            // Without its table the text is gone and only the error is left.
            if !keeps(&reference.table_name) {
                *node = Node::ErrorKind(Error::REF);
            }
            continue;
        }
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

/// The same structured reference as a node that evaluates to #REF! and keeps its text, for
/// one that names rows its table lacks.
pub fn without_cells(node: Node) -> Node {
    match node {
        Node::ReferenceKind {
            sheet_name,
            absolute_row,
            absolute_column,
            row,
            column,
            structured,
            ..
        } => Node::WrongRangeKind {
            sheet_name,
            absolute_row1: absolute_row,
            absolute_column1: absolute_column,
            row1: row,
            column1: column,
            absolute_row2: absolute_row,
            absolute_column2: absolute_column,
            row2: row,
            column2: column,
            structured,
        },
        Node::RangeKind {
            sheet_name,
            absolute_row1,
            absolute_column1,
            row1,
            column1,
            absolute_row2,
            absolute_column2,
            row2,
            column2,
            structured,
            ..
        } => Node::WrongRangeKind {
            sheet_name,
            absolute_row1,
            absolute_column1,
            row1,
            column1,
            absolute_row2,
            absolute_column2,
            row2,
            column2,
            structured,
        },
        other => other,
    }
}

/// Whether the formula holds a structured reference it writes as such.
pub fn has_structured_reference(node: &Node) -> bool {
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        match node {
            Node::ReferenceKind { structured, .. }
            | Node::RangeKind { structured, .. }
            | Node::WrongRangeKind { structured, .. } => {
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

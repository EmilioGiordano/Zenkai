use std::collections::HashMap;

use bitcode::{Decode, Encode};

use super::Node;
use crate::expressions::token::{Error, TableReference, TableSpecifier};
use crate::types::TableColumn;

/// A structured reference as a formula wrote it, such as `Sales[[#Data],[Qty]]`. The parser
/// keeps it on the reference or range it resolves to.
#[derive(PartialEq, Clone, Debug)]
pub struct StructuredReference {
    pub table_name: String,
    pub specifier: Option<TableSpecifier>,
    pub table_reference: Option<TableReference>,
    /// Whether the table's name alone, as Excel shows `Sales[]`, reads back as this reference.
    pub reads_alone: bool,
}

impl StructuredReference {
    /// The text as Excel writes it in a file, which reads back the same: `Sales[Qty]`,
    /// `Sales[#Totals]` or `Sales[[#This Row],[Jan]:[Dec]]`.
    pub fn to_formula_text(&self) -> String {
        let table = &self.table_name;
        let bracketed = |column: &str| format!("[{}]", escape_column(column));
        match (&self.specifier, &self.table_reference) {
            // Excel saves a bare table name with empty brackets and shows it without them.
            (None, None) => format!("{table}[]"),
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

/// The tables a row or column edit carries along, each to the range it covers after the
/// edit. Structured references to them keep their text through the edit, as in Excel.
#[derive(Clone, Debug, Default, PartialEq, Eq, Encode, Decode)]
pub struct TableMoves {
    // By table name in lowercase, as table names are matched without case.
    pub(crate) references: HashMap<String, String>,
    // The columns after the edit of each table whose own columns it inserts or deletes.
    pub(crate) columns: HashMap<String, Vec<String>>,
    // The first and last column of each run the same command deletes in a later edit.
    pub(crate) deleted_later: Vec<(i32, i32)>,
}

impl TableMoves {
    /// Records that the edit carries the table `name` to `reference`, such as `B2:D9`.
    pub fn insert(&mut self, name: &str, reference: String) {
        self.references.insert(name.to_lowercase(), reference);
    }

    /// Records that the edit inserts or deletes columns inside the table `name`, which has
    /// `columns` after it.
    pub fn set_columns(&mut self, name: &str, columns: Vec<String>) {
        self.columns.insert(name.to_lowercase(), columns);
    }

    /// Records that a later edit of the same command deletes `count` columns from `first`, to
    /// the left of those this edit deletes. This edit may write a reference to a table as a
    /// range, which no longer tells that it named one of them.
    pub fn delete_later(&mut self, first: i32, count: i32) {
        self.deleted_later.push((first, first + count - 1));
    }

    pub(crate) fn deletes_later(&self, column: i32) -> bool {
        self.deleted_later
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&column))
    }

    pub fn is_empty(&self) -> bool {
        self.references.is_empty() && self.deleted_later.is_empty()
    }

    pub(crate) fn columns(&self, name: &str) -> Option<&Vec<String>> {
        self.columns.get(&name.to_lowercase())
    }

    /// The range the table `name` covers after the edit, if the edit carries it.
    pub fn reference(&self, name: &str) -> Option<&String> {
        self.references.get(&name.to_lowercase())
    }
}

/// The columns `names`, each as `known` holds it. One it does not hold is a new column.
pub fn columns_named(known: &[TableColumn], names: &[String]) -> Vec<TableColumn> {
    let known: HashMap<&str, &TableColumn> = known
        .iter()
        .map(|column| (column.name.as_str(), column))
        .collect();
    let new = |name: &String| TableColumn {
        name: name.clone(),
        ..TableColumn::default()
    };
    names
        .iter()
        .map(|name| {
            known
                .get(name.as_str())
                .map_or_else(|| new(name), |column| (*column).clone())
        })
        .collect()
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
pub(crate) fn escape_column(name: &str) -> String {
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
/// the ranges they read: a file without the table cannot hold them.
pub fn forget_structured_references(node: &mut Node, keeps: &dyn Fn(&str) -> bool) {
    change_leaves(node, &mut |leaf| match leaf {
        // Without its table the text is gone and only the error is left.
        Node::WrongRangeKind {
            structured: Some(reference),
            ..
        } if !keeps(&reference.table_name) => *leaf = Node::ErrorKind(Error::REF),
        Node::ReferenceKind { structured, .. } | Node::RangeKind { structured, .. } => {
            if structured
                .as_ref()
                .is_some_and(|reference| !keeps(&reference.table_name))
            {
                *structured = None;
            }
        }
        _ => {}
    });
}

/// Gives a leaf that names no sheet the one it reads: outside of a cell there is none to take.
pub(crate) fn name_sheet_of(leaf: &mut Node, sheets: &[String]) {
    let (Node::ReferenceKind {
        sheet_name,
        sheet_index,
        ..
    }
    | Node::RangeKind {
        sheet_name,
        sheet_index,
        ..
    }) = leaf
    else {
        return;
    };
    if sheet_name.is_none() {
        *sheet_name = sheets.get(*sheet_index as usize).cloned();
    }
}

/// As [`forget_structured_references`] for the formula of a defined name, where a range tells
/// its sheet. `sheets` are the names of those of the workbook.
pub fn forget_tables_in_name(node: &mut Node, sheets: &[String], keeps: &dyn Fn(&str) -> bool) {
    change_leaves(node, &mut |leaf| {
        if names_table(leaf, &|table| !keeps(table)) {
            name_sheet_of(leaf, sheets);
        }
    });
    forget_structured_references(node, keeps);
}

// Calls `change` on every node that holds no other. The walk keeps its own stack, as
// formulas can nest deeply.
pub(crate) fn change_leaves(node: &mut Node, change: &mut dyn FnMut(&mut Node)) {
    change_leaves_and_calls(node, change, &mut |_| {});
}

/// As [`change_leaves`], and calls `change_name` on the name of every function that is a variable
/// or a defined name.
pub(crate) fn change_leaves_and_calls(
    node: &mut Node,
    change: &mut dyn FnMut(&mut Node),
    change_name: &mut dyn FnMut(&mut String),
) {
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        if let Node::NamedFunctionKind { name, .. } = node {
            change_name(name);
        }
        if let Some(leaf) = push_children_mut(node, &mut |child| pending.push(child)) {
            change(leaf);
        }
    }
}

/// Gives `push` the nodes right inside of `node`, or returns it when it holds no other.
pub(crate) fn push_children_mut<'n>(
    node: &'n mut Node,
    push: &mut dyn FnMut(&'n mut Node),
) -> Option<&'n mut Node> {
    match node {
        Node::OpRangeKind { left, right }
        | Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => {
            push(left);
            push(right);
        }
        Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
            args.iter_mut().for_each(push);
        }
        Node::LambdaCallKind { lambda, args } => {
            push(lambda);
            args.iter_mut().for_each(push);
        }
        Node::LambdaDefKind { body: child, .. }
        | Node::ImplicitIntersection { child, .. }
        | Node::SpillRangeOperator { child }
        | Node::ParenthesesKind { child }
        | Node::UnaryKind { right: child, .. } => push(child),
        Node::ReferenceKind { .. }
        | Node::RangeKind { .. }
        | Node::BooleanKind(_)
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
        | Node::EmptyArgKind => return Some(node),
    }
    None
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
    any_node(node, &|node| match node {
        Node::ReferenceKind { structured, .. }
        | Node::RangeKind { structured, .. }
        | Node::WrongRangeKind { structured, .. } => structured.is_some(),
        _ => false,
    })
}

/// Whether the formula holds a structured reference to a table `names` accepts.
pub fn names_table(node: &Node, names: &dyn Fn(&str) -> bool) -> bool {
    any_node(node, &|node| match node {
        Node::ReferenceKind { structured, .. }
        | Node::RangeKind { structured, .. }
        | Node::WrongRangeKind { structured, .. } => structured
            .as_ref()
            .is_some_and(|reference| names(&reference.table_name)),
        _ => false,
    })
}

/// Whether reading the formula again may give another result once the tables `changed`
/// accepts are defined anew: it names one of them, or did not parse, as it may name one
/// the parser did not know. With `sheets_gone`, a `#REF!` counts too, as it may be a
/// table whose sheet was deleted.
pub fn may_read_tables(node: &Node, changed: &dyn Fn(&str) -> bool, sheets_gone: bool) -> bool {
    any_node(node, &|node| match node {
        Node::ReferenceKind { structured, .. }
        | Node::RangeKind { structured, .. }
        | Node::WrongRangeKind { structured, .. } => structured
            .as_ref()
            .is_some_and(|reference| changed(&reference.table_name)),
        Node::TableNameKind(name) | Node::NamedVariableKind { name, .. } => changed(name),
        Node::ErrorKind(Error::REF) => sheets_gone,
        Node::ParseErrorKind { .. } => true,
        _ => false,
    })
}

/// Whether `found` holds for the node or any node inside it. The walk keeps its own stack,
/// as formulas can nest deeply.
pub fn any_node(node: &Node, found: &dyn Fn(&Node) -> bool) -> bool {
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        if found(node) {
            return true;
        }
        push_children(node, &mut |child| pending.push(child));
    }
    false
}

/// Gives `push` the nodes right inside of `node`.
pub(crate) fn push_children<'n>(node: &'n Node, push: &mut dyn FnMut(&'n Node)) {
    match node {
        Node::OpRangeKind { left, right }
        | Node::OpConcatenateKind { left, right }
        | Node::OpSumKind { left, right, .. }
        | Node::OpProductKind { left, right, .. }
        | Node::OpPowerKind { left, right }
        | Node::CompareKind { left, right, .. } => {
            push(left);
            push(right);
        }
        Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
            args.iter().for_each(push);
        }
        Node::LambdaCallKind { lambda, args } => {
            push(lambda);
            args.iter().for_each(push);
        }
        Node::LambdaDefKind { body: child, .. }
        | Node::ImplicitIntersection { child, .. }
        | Node::SpillRangeOperator { child }
        | Node::ParenthesesKind { child }
        | Node::UnaryKind { right: child, .. } => push(child),
        Node::ReferenceKind { .. }
        | Node::RangeKind { .. }
        | Node::BooleanKind(_)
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

#![forbid(unsafe_code)]

use std::ops::{Deref, DerefMut};

use super::Node;
use crate::stack_room::{is_short, with_room};

/// A node right inside of another. Every level of a formula goes through one, so copying,
/// comparing and dropping a formula of any depth fits on the stack of any thread.
#[derive(Debug)]
pub struct Child(Box<Node>);

impl Child {
    pub fn new(node: Node) -> Child {
        Child(Box::new(node))
    }

    pub fn into_node(mut self) -> Node {
        self.take_node()
    }

    fn take_node(&mut self) -> Node {
        std::mem::replace(&mut *self.0, Node::EmptyArgKind)
    }
}

impl Deref for Child {
    type Target = Node;

    fn deref(&self) -> &Node {
        &self.0
    }
}

impl DerefMut for Child {
    fn deref_mut(&mut self) -> &mut Node {
        &mut self.0
    }
}

impl AsRef<Node> for Child {
    fn as_ref(&self) -> &Node {
        &self.0
    }
}

impl AsMut<Node> for Child {
    fn as_mut(&mut self) -> &mut Node {
        &mut self.0
    }
}

impl Clone for Child {
    fn clone(&self) -> Child {
        with_room(|| Child(self.0.clone()))
    }
}

impl PartialEq for Child {
    fn eq(&self, other: &Child) -> bool {
        with_room(|| self.0 == other.0)
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if is_short() && !matches!(*self.0, Node::EmptyArgKind) {
            take_apart(self.take_node());
        }
    }
}

// Without a thread: a workbook that is closed may hold many such formulas.
fn take_apart(node: Node) {
    let mut pending = vec![node];
    while let Some(mut node) = pending.pop() {
        let mut take = |child: &mut Child| pending.push(child.take_node());
        match &mut node {
            Node::OpRangeKind { left, right }
            | Node::OpConcatenateKind { left, right }
            | Node::OpSumKind { left, right, .. }
            | Node::OpProductKind { left, right, .. }
            | Node::OpPowerKind { left, right }
            | Node::CompareKind { left, right, .. } => {
                take(left);
                take(right);
            }
            Node::LambdaDefKind { body: child, .. }
            | Node::ImplicitIntersection { child, .. }
            | Node::SpillRangeOperator { child }
            | Node::ParenthesesKind { child }
            | Node::UnaryKind { right: child, .. } => take(child),
            Node::LambdaCallKind { lambda, args } => {
                take(lambda);
                pending.append(args);
            }
            Node::FunctionKind { args, .. } | Node::NamedFunctionKind { args, .. } => {
                pending.append(args);
            }
            Node::ReferenceKind { .. }
            | Node::RangeKind { .. }
            | Node::WrongReferenceKind { .. }
            | Node::WrongRangeKind { .. }
            | Node::BooleanKind(_)
            | Node::NumberKind(_)
            | Node::StringKind(_)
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

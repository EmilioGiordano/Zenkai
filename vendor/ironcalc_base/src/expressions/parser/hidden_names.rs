//! A variable of a LET or a parameter of a LAMBDA hides the defined name called like it, as in
//! Excel. Only a file tells them apart, by a prefix that the text of a formula does not keep.

use super::{structured_reference::change_leaves_and_calls, Node};

/// Makes variables of the names the arguments of a LET read after the pair that binds each.
pub(super) fn hide_names_in_let(args: &mut [Node]) {
    if args.len().is_multiple_of(2) {
        return;
    }
    let body = args.len() - 1;
    for variable in (0..body).step_by(2) {
        if let Node::DefinedNameKind((name, ..)) = &args[variable] {
            let name = name.clone();
            hide_name(&mut args[variable], &name);
            for later in &mut args[variable + 2..] {
                hide_name(later, &name);
            }
        }
    }
}

/// Makes variables, written as `variable`, of the uses of the defined name called like it, and
/// writes the calls to it the same way, as a variable is told by its exact name.
pub(super) fn hide_name(node: &mut Node, variable: &str) {
    let lower = variable.to_lowercase();
    change_leaves_and_calls(
        node,
        &mut |leaf| {
            if matches!(leaf, Node::DefinedNameKind((name, ..)) if name.to_lowercase() == lower) {
                *leaf = Node::NamedVariableKind {
                    name: variable.to_string(),
                    id: None,
                };
            }
        },
        &mut |called| {
            if called.to_lowercase() == lower {
                *called = variable.to_string();
            }
        },
    );
}

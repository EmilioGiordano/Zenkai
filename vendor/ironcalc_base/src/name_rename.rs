//! The formulas that read a defined name follow its rename, and undoing it gives them back as they
//! were: the text after it does not tell which of them read the name before.

use bitcode::{Decode, Encode};

use crate::{
    expressions::{
        lexer::LexerMode,
        parser::{
            stringify::{rename_defined_name_in_node, to_rc_format},
            structured_reference::{any_node, push_children},
            Node,
        },
        types::CellReferenceRC,
    },
    functions::Function,
    language::get_default_language,
    line_edit::LostName,
    locale::get_default_locale,
    model::Model,
};

/// The texts a rename wrote again, as they were.
#[derive(Clone, Default, Encode, Decode)]
pub(crate) struct RenamedTexts {
    pub(crate) names: Vec<LostName>,
    pub(crate) formulas: Vec<RenamedFormula>,
}

/// A shared formula of a sheet, by its place there.
#[derive(Clone, Encode, Decode)]
pub(crate) struct RenamedFormula {
    pub(crate) sheet: u32,
    pub(crate) place: u32,
    pub(crate) text: String,
}

fn is_same(name: &str, other: &str) -> bool {
    name.to_lowercase() == other.to_lowercase()
}

// Whether a use of the name is where a variable called `new_name` would hide it.
fn hides_renamed(root: &Node, name: &str, scope: Option<u32>, new_name: &str) -> bool {
    let mut pending = vec![(root, false)];
    while let Some((node, is_hidden)) = pending.pop() {
        match node {
            Node::DefinedNameKind((read, of, _)) => {
                if is_hidden && *of == scope && is_same(read, name) {
                    return true;
                }
            }
            Node::LambdaDefKind { parameters, body } => {
                let hides = parameters
                    .iter()
                    .any(|bound| is_same(&bound.name, new_name));
                pending.push((body.as_ref(), is_hidden || hides));
            }
            Node::FunctionKind {
                kind: Function::Let,
                args,
            } => {
                let mut is_hidden = is_hidden;
                for pair in args.chunks(2) {
                    pending.extend(pair.iter().map(|arg| (arg, is_hidden)));
                    if let [Node::NamedVariableKind { name: bound, .. }, _] = pair {
                        is_hidden |= is_same(bound, new_name);
                    }
                }
            }
            _ => push_children(node, &mut |child| pending.push((child, is_hidden))),
        }
    }
    false
}

impl Model<'_> {
    /// Refuses a rename after which a LET or LAMBDA would read a variable of its own for the name,
    /// another value. A formula no cell holds any more does not count.
    pub(crate) fn check_no_variable_hides(
        &mut self,
        name: &str,
        scope: Option<u32>,
        new_name: &str,
    ) -> Result<(), String> {
        let in_cells = self
            .parsed_formulas
            .iter()
            .zip(&self.workbook.worksheets)
            .any(|(parsed, worksheet)| {
                (0..).zip(parsed.iter()).any(|(place, (node, _))| {
                    hides_renamed(node, name, scope, new_name)
                        && worksheet
                            .sheet_data
                            .iter()
                            .any(|(_, _, cell)| cell.get_formula() == Some(place))
                })
            });
        let names = self.workbook.get_defined_names_with_scope();
        let is_hidden = in_cells
            || names.iter().any(|(_, reader, formula)| {
                let node = self.parse_name_formula(formula, *reader);
                hides_renamed(&node, name, scope, new_name)
            });
        if is_hidden {
            return Err("Name: A formula that reads it has a variable with that name".to_string());
        }
        Ok(())
    }

    /// Writes a name by its new one in the formulas of the cells, and returns those as they were.
    pub(crate) fn rename_in_cells(
        &mut self,
        name: &str,
        scope: Option<u32>,
        new_name: &str,
    ) -> Vec<RenamedFormula> {
        let (locale, language) = (self.locale, self.language);
        self.parser.set_locale(get_default_locale());
        self.parser.set_language(get_default_language());
        self.parser.set_lexer_mode(LexerMode::R1C1);
        let mut renamed = Vec::new();
        for (sheet, worksheet) in (0..).zip(&mut self.workbook.worksheets) {
            let context = CellReferenceRC {
                sheet: worksheet.get_name(),
                row: 1,
                column: 1,
            };
            for (place, stored) in (0..).zip(&mut worksheet.shared_formulas) {
                let mut node = self.parser.parse(stored, &context);
                let reads_it = any_node(&node, &|node| {
                    matches!(node, Node::DefinedNameKind((read, of, _))
                        if *of == scope && is_same(read, name))
                });
                if reads_it {
                    rename_defined_name_in_node(&mut node, name, scope, new_name);
                    let text = std::mem::replace(stored, to_rc_format(&node));
                    renamed.push(RenamedFormula { sheet, place, text });
                }
            }
        }
        self.parser.set_lexer_mode(LexerMode::A1);
        self.parser.set_locale(locale);
        self.parser.set_language(language);
        renamed
    }

    pub(crate) fn undo_rename(&mut self, renamed: &RenamedTexts) -> Result<(), String> {
        for formula in &renamed.formulas {
            let stored = usize::try_from(formula.place)
                .ok()
                .and_then(|place| {
                    let worksheet = self.workbook.worksheets.get_mut(formula.sheet as usize)?;
                    worksheet.shared_formulas.get_mut(place)
                })
                .ok_or_else(|| "Unknown formula in an undo step".to_string())?;
            stored.clone_from(&formula.text);
        }
        self.put_names_back(&renamed.names)
    }
}

//! The formulas that read a defined name follow its rename, and undoing it gives them back as they
//! were: the text after it does not tell which of them read the name before.

use bitcode::{Decode, Encode};

use crate::{
    expressions::{
        lexer::LexerMode,
        parser::{
            is_known_function,
            stringify::to_rc_format,
            structured_reference::{push_children, push_children_mut},
            NamedVariable, Node,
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

/// A name and the one it takes, for the formulas of one sheet or name.
pub(crate) struct Renamed<'n> {
    name: &'n str,
    scope: Option<u32>,
    new_name: &'n str,
    // A call does not tell the scope of what it calls: whether it is this name depends on the
    // names of the sheet.
    is_called: bool,
    // Whether a call may also reach another name called like it.
    is_unclear: bool,
}

struct NameUse {
    is_call: bool,
    // Whether it is where a variable called as the new name would hide it.
    is_hidden: bool,
}

fn binds(parameters: &[NamedVariable], name: &str) -> bool {
    parameters.iter().any(|bound| is_same(&bound.name, name))
}

impl Renamed<'_> {
    fn is_read_by(&self, name: &str, scope: Option<u32>) -> bool {
        scope == self.scope && is_same(name, self.name)
    }

    // Whether `found` holds for a use of the name. A call to a variable called like it is none.
    fn any_use(&self, root: &Node, found: &dyn Fn(NameUse) -> bool) -> bool {
        let mut pending = vec![(root, self.is_called, false)];
        while let Some((node, is_called, is_hidden)) = pending.pop() {
            let is_call = match node {
                Node::DefinedNameKind((read, of, _)) if self.is_read_by(read, *of) => Some(false),
                Node::NamedFunctionKind { name, .. } if is_called && is_same(name, self.name) => {
                    Some(true)
                }
                _ => None,
            };
            if is_call.is_some_and(|is_call| found(NameUse { is_call, is_hidden })) {
                return true;
            }
            match node {
                Node::LambdaDefKind { parameters, body } => pending.push((
                    body.as_ref(),
                    is_called && !binds(parameters, self.name),
                    is_hidden || binds(parameters, self.new_name),
                )),
                Node::FunctionKind {
                    kind: Function::Let,
                    args,
                } => {
                    let (mut is_called, mut is_hidden) = (is_called, is_hidden);
                    for pair in args.chunks(2) {
                        pending.extend(pair.iter().map(|arg| (arg, is_called, is_hidden)));
                        if let [Node::NamedVariableKind { name: bound, .. }, _] = pair {
                            is_called &= !is_same(bound, self.name);
                            is_hidden |= is_same(bound, self.new_name);
                        }
                    }
                }
                _ => push_children(node, &mut |child| {
                    pending.push((child, is_called, is_hidden));
                }),
            }
        }
        false
    }

    /// Writes the uses of the name by the new one. Returns whether there was any.
    pub(crate) fn rename_in(&self, root: &mut Node) -> bool {
        if !self.any_use(root, &|_| true) {
            return false;
        }
        let mut pending = vec![(root, self.is_called)];
        while let Some((node, is_called)) = pending.pop() {
            match node {
                Node::DefinedNameKind((read, of, _)) => {
                    if self.is_read_by(read, *of) {
                        *read = self.new_name.to_string();
                    }
                }
                Node::LambdaDefKind { parameters, body } => {
                    let is_called = is_called && !binds(parameters, self.name);
                    pending.push((body.as_mut(), is_called));
                }
                Node::FunctionKind {
                    kind: Function::Let,
                    args,
                } => {
                    let mut is_called = is_called;
                    for pair in args.chunks_mut(2) {
                        let hides = matches!(
                            &*pair,
                            [Node::NamedVariableKind { name, .. }, _] if is_same(name, self.name)
                        );
                        pending.extend(pair.iter_mut().map(|arg| (arg, is_called)));
                        is_called &= !hides;
                    }
                }
                _ => {
                    if let Node::NamedFunctionKind { name, .. } = node {
                        if is_called && is_same(name, self.name) {
                            *name = self.new_name.to_string();
                        }
                    }
                    push_children_mut(node, &mut |child| pending.push((child, is_called)));
                }
            }
        }
        true
    }
}

impl Model<'_> {
    /// The rename as the formulas of `reader` see it, the sheet they are in or that of a name.
    pub(crate) fn renamed_for<'n>(
        &self,
        reader: Option<u32>,
        name: &'n str,
        scope: Option<u32>,
        new_name: &'n str,
    ) -> Renamed<'n> {
        // As the evaluation does, a call takes the name of its sheet before that of the workbook.
        let is_called = scope == reader
            || scope.is_none()
                && !self
                    .parsed_defined_names
                    .contains_key(&(reader, name.to_lowercase()));
        Renamed {
            name,
            scope,
            new_name,
            is_called,
            is_unclear: false,
        }
    }

    /// As [`Model::renamed_for`], for the formula of a name. A LAMBDA of the workbook takes the
    /// names of the sheet of each cell that uses it, so a call there may reach any called so.
    pub(crate) fn renamed_for_name<'n>(
        &self,
        node: &Node,
        reader: Option<u32>,
        name: &'n str,
        scope: Option<u32>,
        new_name: &'n str,
    ) -> Renamed<'n> {
        let renamed = self.renamed_for(reader, name, scope, new_name);
        if reader.is_some() || !matches!(node, Node::LambdaDefKind { .. }) {
            return renamed;
        }
        let lower = name.to_lowercase();
        Renamed {
            is_called: true,
            is_unclear: self
                .parsed_defined_names
                .keys()
                .any(|(of, other)| *of != scope && *other == lower),
            ..renamed
        }
    }

    /// Refuses a rename after which a LET or LAMBDA would read a variable of its own for the name,
    /// or a call would be one to a function or to another name: another value. A formula no cell
    /// holds any more does not count. `formula` is the one the name gets.
    pub(crate) fn check_reads_the_same(
        &mut self,
        name: &str,
        scope: Option<u32>,
        new_name: &str,
        formula: &str,
    ) -> Result<(), String> {
        let is_function = is_known_function(self.language, new_name)
            || is_known_function(get_default_language(), new_name);
        let changes = |found: NameUse| found.is_hidden || found.is_call && is_function;
        let in_cells = (0..)
            .zip(self.parsed_formulas.iter().zip(&self.workbook.worksheets))
            .any(|(sheet, (parsed, worksheet))| {
                let renamed = self.renamed_for(Some(sheet), name, scope, new_name);
                (0..).zip(parsed.iter()).any(|(place, (node, _))| {
                    renamed.any_use(node, &changes)
                        && worksheet
                            .sheet_data
                            .iter()
                            .any(|(_, _, cell)| cell.get_formula() == Some(place))
                })
            });
        let mut names = self.workbook.get_defined_names_with_scope();
        for (listed, of, held) in &mut names {
            if *of == scope && is_same(listed, name) {
                *held = formula.to_string();
            }
        }
        let is_changed = in_cells
            || names.iter().any(|(_, reader, formula)| {
                let node = self.parse_name_formula(formula, *reader);
                let renamed = self.renamed_for_name(&node, *reader, name, scope, new_name);
                renamed.any_use(&node, &|found| {
                    renamed.is_unclear && found.is_call || changes(found)
                })
            });
        if is_changed {
            return Err("Name: A formula that reads it would read something else".to_string());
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
        let readers: Vec<Renamed> = (0..)
            .zip(&self.workbook.worksheets)
            .map(|(sheet, _)| self.renamed_for(Some(sheet), name, scope, new_name))
            .collect();
        self.parser.set_locale(get_default_locale());
        self.parser.set_language(get_default_language());
        self.parser.set_lexer_mode(LexerMode::R1C1);
        let mut renamed = Vec::new();
        for ((sheet, reader), worksheet) in (0..).zip(&readers).zip(&mut self.workbook.worksheets) {
            let context = CellReferenceRC {
                sheet: worksheet.get_name(),
                row: 1,
                column: 1,
            };
            for (place, stored) in (0..).zip(&mut worksheet.shared_formulas) {
                let mut node = self.parser.parse(stored, &context);
                if reader.rename_in(&mut node) {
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

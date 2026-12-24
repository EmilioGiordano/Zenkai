//! The names that read tables. As the formulas of the cells do, they name a table while there is
//! one, and are written as the cells they read once it goes.

use std::collections::{BTreeSet, HashMap};

use crate::{
    expressions::parser::{
        displace::{displace_tables, CellMove},
        structured_reference::{
            any_node, forget_tables_in_name, may_read_tables, names_table, TableMoves,
        },
        Node,
    },
    line_edit::{LineEdit, LostName},
    model::{Model, ParsedDefinedName},
    name_formulas::with_text_of,
    types::DefinedName,
};

// The tables a formula that does not parse may name: the word before each bracket.
fn words_before_brackets(formula: &str) -> impl Iterator<Item = &str> {
    let is_in_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '\\');
    formula.match_indices('[').filter_map(move |(at, _)| {
        let word = formula[..at].rsplit(|c: char| !is_in_word(c)).next()?;
        (!word.is_empty()).then_some(word)
    })
}

fn structured_tables(node: &Node) -> BTreeSet<String> {
    let found = std::cell::RefCell::new(BTreeSet::new());
    names_table(node, &|table| {
        found.borrow_mut().insert(table.to_string());
        false
    });
    found.into_inner()
}

impl Model<'_> {
    fn scope_of(&self, name: &DefinedName) -> Option<u32> {
        name.sheet_id
            .and_then(|id| self.get_sheet_index_by_sheet_id(id))
    }

    fn parsed_names(&self) -> Vec<(u32, &DefinedName, &ParsedDefinedName)> {
        (0u32..)
            .zip(&self.workbook.defined_names)
            .filter_map(|(place, name)| {
                let key = (self.scope_of(name), name.name.to_lowercase());
                Some((place, name, self.parsed_defined_names.get(&key)?))
            })
            .collect()
    }

    // The names that read tables the parser knows, each with those tables.
    fn names_and_tables(&self) -> Vec<(LostName, BTreeSet<String>)> {
        if self.parser.tables().is_empty() {
            return Vec::new();
        }
        let known: HashMap<String, &String> = self
            .parser
            .tables()
            .keys()
            .map(|table| (table.to_lowercase(), table))
            .collect();
        self.parsed_names()
            .into_iter()
            .map(|(place, name, parsed)| {
                let tables = match parsed {
                    ParsedDefinedName::Formula(formula) => structured_tables(formula.node()),
                    ParsedDefinedName::LambdaDefinition(lambda) => structured_tables(&lambda.body),
                    ParsedDefinedName::InvalidDefinedNameFormula => {
                        words_before_brackets(&name.formula)
                            .filter_map(|word| known.get(&word.to_lowercase()))
                            .map(|table| (*table).clone())
                            .collect()
                    }
                    _ => BTreeSet::new(),
                };
                (place, name, tables)
            })
            .filter(|(_, _, tables)| !tables.is_empty())
            .map(|(place, name, tables)| (LostName::new(place, name), tables))
            .collect()
    }

    /// The tables the defined names read, which a file that holds the names as they are needs.
    pub fn tables_in_names(&self) -> BTreeSet<String> {
        self.names_and_tables()
            .into_iter()
            .flat_map(|(_, tables)| tables)
            .collect()
    }

    /// The names that read a table `names` accepts.
    pub(crate) fn names_of_tables(&self, names: &dyn Fn(&str) -> bool) -> Vec<LostName> {
        self.names_and_tables()
            .into_iter()
            .filter(|(_, tables)| tables.iter().any(|table| names(table)))
            .map(|(name, _)| name)
            .collect()
    }

    /// Whether a name may read other cells once the tables `changed` accepts, now those of
    /// the parser, are defined anew, as [`may_read_tables`] tells of a formula. The names
    /// themselves are not parsed again yet.
    pub(crate) fn names_may_read_tables(
        &self,
        changed: &dyn Fn(&str) -> bool,
        sheets_gone: bool,
    ) -> bool {
        self.parsed_names()
            .iter()
            .any(|(_, name, parsed)| match parsed {
                ParsedDefinedName::Formula(formula) => {
                    may_read_tables(formula.node(), changed, sheets_gone)
                }
                ParsedDefinedName::LambdaDefinition(lambda) => {
                    may_read_tables(&lambda.body, changed, sheets_gone)
                }
                ParsedDefinedName::InvalidDefinedNameFormula => {
                    words_before_brackets(&name.formula).any(changed)
                }
                ParsedDefinedName::MissingReference => sheets_gone,
                _ => false,
            })
    }

    /// Adds to `formulas`, as [`Model::set_parser_tables`] returns them, those that use a name.
    pub(crate) fn add_formulas_using_names(&self, formulas: &mut Vec<(u32, Vec<i32>)>) {
        for (sheet, parsed) in (0u32..).zip(&self.parsed_formulas) {
            let using: Vec<i32> = (0i32..)
                .zip(parsed.iter())
                .filter(|(_, (node, _))| {
                    any_node(node, &|node| {
                        matches!(
                            node,
                            Node::DefinedNameKind(_) | Node::NamedFunctionKind { id: None, .. }
                        )
                    })
                })
                .map(|(index, _)| index)
                .collect();
            if using.is_empty() {
                continue;
            }
            match formulas.iter_mut().find(|(other, _)| *other == sheet) {
                Some((_, indices)) => {
                    indices.extend(using);
                    indices.sort_unstable();
                    indices.dedup();
                }
                None => formulas.push((sheet, using)),
            }
        }
    }

    // Writes the name as `change` leaves its formula, when it tells that it changed it.
    fn change_name(&mut self, place: u32, change: &dyn Fn(&mut Node) -> bool) -> bool {
        let Some(name) = self.workbook.defined_names.get(place as usize).cloned() else {
            return false;
        };
        let scope = self.scope_of(&name);
        let mut node = self.parse_name_formula(&name.formula, scope);
        if !change(&mut node) {
            return false;
        }
        let context = self.defined_name_context();
        self.workbook.defined_names[place as usize].formula =
            with_text_of(&name.formula, &node, &context);
        true
    }

    /// Writes the names that read a table `keeps` refuses as the cells it covers now.
    pub(crate) fn write_ranges_in_names(&mut self, keeps: &dyn Fn(&str) -> bool) {
        let sheets = self.workbook.get_worksheet_names();
        let mut changed = false;
        for name in self.names_of_tables(&|table| !keeps(table)) {
            changed |= self.change_name(name.place, &|node| {
                let before = node.clone();
                forget_tables_in_name(node, &sheets, keeps);
                *node != before
            });
        }
        if changed {
            self.reload_names();
        }
    }

    /// Writes the references of `names` to tables the edit does not carry as the cells they
    /// read after it, and returns the names that changed. The rest of their text has moved.
    pub(crate) fn displace_tables_in_names(
        &mut self,
        names: Vec<LostName>,
        edit: &LineEdit,
        tables: Option<&TableMoves>,
    ) -> Vec<LostName> {
        let sheets = self.workbook.get_worksheet_names();
        // A name reads the same from every cell, so none of its own moves.
        let anywhere = CellMove {
            edit,
            tables,
            from: (1, 1),
            to: (1, 1),
        };
        names
            .into_iter()
            .filter(|name| {
                self.change_name(name.place, &|node| {
                    displace_tables(node, &anywhere, &sheets)
                })
            })
            .collect()
    }
}

use std::collections::{BTreeSet, HashMap};

use crate::{
    expressions::parser::Node,
    functions::Function,
    language::get_default_language,
    model::{Model, ParsedDefinedName},
    types::FormulaValue,
};

pub(crate) enum UnknownFunctionOpen {
    Freeze,
    Preserve,
}

enum Step<'n> {
    Visit(&'n Node),
    PushBound(&'n str),
    PopBound(usize),
}

fn is_defined_lambda(
    name: &str,
    sheet: u32,
    parsed_defined_names: &HashMap<(Option<u32>, String), ParsedDefinedName>,
) -> bool {
    let lower = name.to_lowercase();
    matches!(
        parsed_defined_names
            .get(&(Some(sheet), lower.clone()))
            .or_else(|| parsed_defined_names.get(&(None, lower))),
        Some(ParsedDefinedName::LambdaDefinition(..))
    )
}

fn normalize_unknown_name(name: &str) -> String {
    let upper = name.to_uppercase();
    upper
        .strip_prefix("_XLFN._XLWS.")
        .or_else(|| upper.strip_prefix("_XLFN."))
        .or_else(|| upper.strip_prefix("_XLL."))
        .unwrap_or(&upper)
        .to_string()
}

fn unknown_functions_in_node(
    root: &Node,
    sheet: u32,
    parsed_defined_names: &HashMap<(Option<u32>, String), ParsedDefinedName>,
) -> Vec<String> {
    let mut found = Vec::new();
    let mut bound: Vec<&str> = Vec::new();
    let mut stack = vec![Step::Visit(root)];
    while let Some(step) = stack.pop() {
        match step {
            Step::PushBound(name) => bound.push(name),
            Step::PopBound(depth) => bound.truncate(depth),
            Step::Visit(node) => match node {
                Node::NamedFunctionKind { name, args, id } => {
                    let is_bound = id.is_some() || bound.iter().any(|b| *b == name.as_str());
                    if !is_bound && !is_defined_lambda(name, sheet, parsed_defined_names) {
                        found.push(normalize_unknown_name(name));
                    }
                    for arg in args.iter().rev() {
                        stack.push(Step::Visit(arg));
                    }
                }
                // Recognized, but the stub only ever gives #N/IMPL!, so the file's value is kept.
                Node::FunctionKind { kind, args } if kind.is_stub() => {
                    found.push(kind.to_localized_name(get_default_language()));
                    for arg in args.iter().rev() {
                        stack.push(Step::Visit(arg));
                    }
                }
                Node::FunctionKind {
                    kind: Function::Let,
                    args,
                } if args.len() >= 3 && args.len() % 2 == 1 => {
                    let depth = bound.len();
                    let pair_count = (args.len() - 1) / 2;
                    stack.push(Step::PopBound(depth));
                    stack.push(Step::Visit(&args[2 * pair_count]));
                    for i in (0..pair_count).rev() {
                        stack.push(Step::Visit(&args[2 * i + 1]));
                        if let Node::NamedVariableKind { name, .. } = &args[2 * i] {
                            stack.push(Step::PushBound(name.as_str()));
                        }
                    }
                }
                Node::FunctionKind {
                    kind: Function::Lambda,
                    args,
                } if !args.is_empty() => {
                    let depth = bound.len();
                    let last = args.len() - 1;
                    stack.push(Step::PopBound(depth));
                    stack.push(Step::Visit(&args[last]));
                    for param in args[..last].iter().rev() {
                        if let Node::NamedVariableKind { name, .. } = param {
                            let clean = name
                                .strip_prefix("_xlop.")
                                .or_else(|| name.strip_prefix("_xlpm."))
                                .unwrap_or(name.as_str());
                            stack.push(Step::PushBound(clean));
                        }
                    }
                }
                Node::FunctionKind { args, .. } => {
                    for arg in args.iter().rev() {
                        stack.push(Step::Visit(arg));
                    }
                }
                Node::LambdaDefKind { parameters, body } => {
                    let depth = bound.len();
                    stack.push(Step::PopBound(depth));
                    stack.push(Step::Visit(body));
                    for param in parameters.iter().rev() {
                        stack.push(Step::PushBound(param.name.as_str()));
                    }
                }
                Node::LambdaCallKind { lambda, args } => {
                    for arg in args.iter().rev() {
                        stack.push(Step::Visit(arg));
                    }
                    stack.push(Step::Visit(lambda));
                }
                Node::OpRangeKind { left, right }
                | Node::OpConcatenateKind { left, right }
                | Node::OpSumKind { left, right, .. }
                | Node::OpProductKind { left, right, .. }
                | Node::OpPowerKind { left, right }
                | Node::CompareKind { left, right, .. } => {
                    stack.push(Step::Visit(right));
                    stack.push(Step::Visit(left));
                }
                Node::UnaryKind { right: child, .. }
                | Node::ImplicitIntersection { child, .. }
                | Node::SpillRangeOperator { child } => {
                    stack.push(Step::Visit(child));
                }
                Node::BooleanKind(_)
                | Node::NumberKind(_)
                | Node::StringKind(_)
                | Node::ReferenceKind { .. }
                | Node::RangeKind { .. }
                | Node::WrongReferenceKind { .. }
                | Node::WrongRangeKind { .. }
                | Node::ArrayKind(_)
                | Node::DefinedNameKind(_)
                | Node::TableNameKind(_)
                | Node::NamedVariableKind { .. }
                | Node::ErrorKind(_)
                | Node::ParseErrorKind { .. }
                | Node::EmptyArgKind => {}
            },
        }
    }
    found
}

impl Model<'_> {
    pub(crate) fn apply_unknown_function_cells(&mut self, open: UnknownFunctionOpen) {
        let mut reported = BTreeSet::new();
        for (sheet_index, (worksheet, parsed)) in self
            .workbook
            .worksheets
            .iter_mut()
            .zip(&self.parsed_formulas)
            .enumerate()
        {
            if parsed.is_empty() {
                continue;
            }
            let per_formula: Vec<Vec<String>> = parsed
                .iter()
                .map(|(node, _)| {
                    unknown_functions_in_node(node, sheet_index as u32, &self.parsed_defined_names)
                })
                .collect();
            if per_formula.iter().all(Vec::is_empty) {
                continue;
            }
            for (_, _, cell) in worksheet.sheet_data.iter_mut() {
                let Some(formula_index) = cell.get_formula() else {
                    continue;
                };
                let Some(names) = usize::try_from(formula_index)
                    .ok()
                    .and_then(|idx| per_formula.get(idx))
                else {
                    continue;
                };
                if names.is_empty() {
                    continue;
                }
                let kept = match open {
                    UnknownFunctionOpen::Freeze => {
                        cell.formula_value_mut().is_some_and(FormulaValue::freeze)
                    }
                    UnknownFunctionOpen::Preserve => cell.is_cached_value(),
                };
                if kept {
                    reported.extend(names.iter().cloned());
                }
            }
        }
        self.unknown_functions = reported.into_iter().collect();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use crate::{
        cell::CellValue,
        expressions::token::Error,
        types::{Cell, CellType, FormulaValue},
        Model, UserModel,
    };

    fn workbook_with_unknown_functions() -> crate::types::Workbook {
        let mut seed = Model::new_empty("unknown", "en", "UTC", "en").unwrap();
        seed.set_user_input(0, 1, 1, "10".to_string()).unwrap();
        seed.set_user_input(0, 1, 2, "=_xlfn.COPILOT(\"x\",A1)".to_string())
            .unwrap();
        seed.set_user_input(0, 1, 3, "=BDP(\"IBM US Equity\",\"PX_LAST\")".to_string())
            .unwrap();
        seed.set_user_input(0, 1, 4, "=CIQ(\"IBM\",\"IQ_REV\")".to_string())
            .unwrap();
        seed.set_user_input(0, 1, 5, "=MYFLAG(A1)".to_string())
            .unwrap();
        seed.set_user_input(0, 1, 6, "=C1*2".to_string()).unwrap();
        seed.set_user_input(0, 1, 7, "=UNCACHED_FN(1)".to_string())
            .unwrap();
        seed.set_user_input(0, 2, 1, "=LET(f,LAMBDA(x,x+1),f(5))".to_string())
            .unwrap();
        seed.new_defined_name("MyDouble", None, "=LAMBDA(x,x*2)")
            .unwrap();
        seed.set_user_input(0, 2, 2, "=MyDouble(6)".to_string())
            .unwrap();

        let mut book = seed.workbook;
        let sheet = &mut book.worksheets[0];
        let set_cached =
            |sheet: &mut crate::types::Worksheet, row: i32, col: i32, value: FormulaValue| {
                let cell = sheet.sheet_data.get_mut(row, col).unwrap();
                *cell.formula_value_mut().unwrap() = value;
            };
        set_cached(sheet, 1, 2, FormulaValue::Text("Summary".to_string()));
        set_cached(sheet, 1, 3, FormulaValue::Number(185.5));
        set_cached(
            sheet,
            1,
            4,
            FormulaValue::error(Error::NA, "Sheet1!D1".to_string(), "#N/A".to_string()),
        );
        set_cached(sheet, 1, 5, FormulaValue::Boolean(true));
        set_cached(sheet, 1, 7, FormulaValue::Unevaluated);
        book
    }

    #[test]
    fn unknown_functions_keep_cached_values_across_recalculations() {
        let mut model = Model::from_workbook(workbook_with_unknown_functions(), "en").unwrap();
        assert_eq!(
            model.unknown_functions(),
            &["BDP", "CIQ", "COPILOT", "MYFLAG"]
        );
        model.evaluate_opened().unwrap();

        assert_eq!(
            model.get_cell_value_by_index(0, 1, 2).unwrap(),
            CellValue::String("Summary".to_string())
        );
        assert_eq!(model.get_cell_type(0, 1, 2).unwrap(), CellType::Text);
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 3).unwrap(),
            CellValue::Number(185.5)
        );
        assert_eq!(model.get_cell_type(0, 1, 3).unwrap(), CellType::Number);
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 4).unwrap(),
            CellValue::String("#N/A".to_string())
        );
        assert_eq!(model.get_cell_type(0, 1, 4).unwrap(), CellType::ErrorValue);
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 5).unwrap(),
            CellValue::Boolean(true)
        );
        assert_eq!(
            model.get_cell_type(0, 1, 5).unwrap(),
            CellType::LogicalValue
        );
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 6).unwrap(),
            CellValue::Number(371.0)
        );
        // Uncached unknown function still evaluates to #NAME?.
        assert_eq!(model.get_formatted_cell_value(0, 1, 7).unwrap(), "#NAME?");
        // LET-bound and defined-name LAMBDAs evaluate normally.
        assert_eq!(
            model.get_cell_value_by_index(0, 2, 1).unwrap(),
            CellValue::Number(6.0)
        );
        assert_eq!(
            model.get_cell_value_by_index(0, 2, 2).unwrap(),
            CellValue::Number(12.0)
        );

        // Editing a precedent and re-evaluating in full never overwrites the kept values.
        model.set_user_input(0, 1, 1, "99".to_string()).unwrap();
        model.evaluate();
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 2).unwrap(),
            CellValue::String("Summary".to_string())
        );
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 3).unwrap(),
            CellValue::Number(185.5)
        );
        assert_eq!(
            model.get_cell_value_by_index(0, 1, 6).unwrap(),
            CellValue::Number(371.0)
        );
    }

    #[test]
    fn editing_and_undoing_restores_cached_value_and_not_recalculable_state() {
        let mut model = Model::from_workbook(workbook_with_unknown_functions(), "en").unwrap();
        model.evaluate_opened().unwrap();
        let mut user = UserModel::from_model(model);

        // Replacing the BDP cell replaces its value and updates dependents.
        user.set_user_input(0, 1, 3, "5").unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 1, 3).unwrap(), "5");
        assert_eq!(user.get_formatted_cell_value(0, 1, 6).unwrap(), "10");

        // Undoing brings back both the kept cached value and the not-recalculable state.
        user.undo().unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 1, 3).unwrap(), "185.5");
        assert_eq!(user.get_formatted_cell_value(0, 1, 6).unwrap(), "371");
        assert!(user
            .get_model()
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(1, 3)
            .is_some_and(Cell::is_cached_value));

        // A later edit and full evaluation still keep the restored cached value.
        user.set_user_input(0, 1, 1, "42").unwrap();
        user.evaluate();
        assert_eq!(user.get_formatted_cell_value(0, 1, 3).unwrap(), "185.5");
        assert_eq!(user.get_formatted_cell_value(0, 1, 6).unwrap(), "371");

        // Entering a new formula with an unknown function evaluates to #NAME? as before.
        user.set_user_input(0, 3, 1, "=BDP(\"AAPL\",\"PX_LAST\")")
            .unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 3, 1).unwrap(), "#NAME?");
    }

    #[test]
    fn moving_cells_keeps_cached_value_and_not_recalculable_state() {
        let mut model = Model::from_workbook(workbook_with_unknown_functions(), "en").unwrap();
        model.evaluate_opened().unwrap();

        model.insert_rows(0, 1, 1).unwrap();
        model.evaluate();

        assert_eq!(
            model.get_cell_value_by_index(0, 2, 3).unwrap(),
            CellValue::Number(185.5)
        );
        assert!(model
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(2, 3)
            .is_some_and(Cell::is_cached_value));
        assert_eq!(
            model.get_cell_value_by_index(0, 2, 6).unwrap(),
            CellValue::Number(371.0)
        );
    }

    #[test]
    fn restoring_with_history_keeps_cached_cells_without_freezing_new_unknowns() {
        let mut model = Model::from_workbook(workbook_with_unknown_functions(), "en").unwrap();
        model.evaluate_opened().unwrap();
        let mut user = UserModel::from_model(model);
        user.set_user_input(0, 3, 1, "=NEWFN(1)").unwrap();
        assert_eq!(user.get_formatted_cell_value(0, 3, 1).unwrap(), "#NAME?");

        let bytes = user.to_bytes_with_history().unwrap();
        let restored = UserModel::from_bytes_with_history(&bytes, "en").unwrap();

        assert_eq!(
            restored.unknown_functions(),
            &["BDP", "CIQ", "COPILOT", "MYFLAG"]
        );
        assert!(restored
            .get_model()
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(1, 3)
            .is_some_and(Cell::is_cached_value));
        assert!(!restored
            .get_model()
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(3, 1)
            .is_some_and(Cell::is_cached_value));
        assert_eq!(restored.get_formatted_cell_value(0, 1, 3).unwrap(), "185.5");
        assert_eq!(
            restored.get_formatted_cell_value(0, 3, 1).unwrap(),
            "#NAME?"
        );
    }

    // A workbook whose cells hold the formulas with the cached values a file would give them.
    fn book_with_cached(
        names: &[(&str, &str)],
        cells: &[(i32, i32, &str, FormulaValue)],
    ) -> crate::types::Workbook {
        let mut seed = Model::new_empty("cached", "en", "UTC", "en").unwrap();
        seed.set_user_input(0, 10, 1, "4".to_string()).unwrap();
        for (name, formula) in names {
            seed.new_defined_name(name, None, formula).unwrap();
        }
        for (row, column, formula, _) in cells {
            seed.set_user_input(0, *row, *column, formula.to_string())
                .unwrap();
        }
        let mut book = seed.workbook;
        for (row, column, _, value) in cells {
            let cell = book.worksheets[0]
                .sheet_data
                .get_mut(*row, *column)
                .unwrap();
            *cell.formula_value_mut().unwrap() = value.clone();
        }
        book
    }

    fn is_cached(model: &Model, row: i32, column: i32) -> bool {
        model
            .workbook
            .worksheet(0)
            .unwrap()
            .cell(row, column)
            .is_some_and(Cell::is_cached_value)
    }

    #[test]
    fn forecast_ets_stubs_and_xll_add_in_calls_keep_their_cached_values() {
        let book = book_with_cached(
            &[],
            &[
                (
                    1,
                    1,
                    "=FORECAST.ETS(A10,A10:A12,A10:A12)",
                    FormulaValue::Number(7.5),
                ),
                (
                    2,
                    1,
                    "=_xll.BDP(\"IBM\",\"PX_LAST\")",
                    FormulaValue::Number(185.5),
                ),
            ],
        );
        let mut model = Model::from_workbook(book, "en").unwrap();
        assert_eq!(model.unknown_functions(), &["BDP", "FORECAST.ETS"]);
        model.evaluate_opened().unwrap();
        assert!(is_cached(&model, 1, 1));
        assert_eq!(model.get_formatted_cell_value(0, 1, 1).unwrap(), "7.5");
        assert!(is_cached(&model, 2, 1));
        assert_eq!(model.get_formatted_cell_value(0, 2, 1).unwrap(), "185.5");
    }
}

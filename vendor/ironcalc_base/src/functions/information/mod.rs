mod isomitted;

use crate::{
    arithmetic::{BYTES_PER_ELEMENT, MAX_TEXT_ARRAY_BYTES},
    calc_result::CalcResult,
    cast::calc_result_to_array_node,
    expressions::{
        parser::{ArrayNode, Node},
        token::Error,
        types::CellReferenceIndex,
        utils::number_to_column,
    },
    functions::{lift::ElementError, lookup_and_reference::array_node_to_calc_result},
    get_all_timezones,
    model::{Model, ParsedDefinedName},
    types::Cell,
};

#[cfg(not(target_arch = "wasm32"))]
fn get_system() -> String {
    std::env::consts::OS.to_string()
}

#[cfg(target_arch = "wasm32")]
fn get_system() -> String {
    "browser".to_string()
}

fn error_type(error: &Error) -> f64 {
    match error {
        Error::NULL => 1.0,
        Error::DIV => 2.0,
        Error::VALUE => 3.0,
        Error::REF => 4.0,
        Error::NAME => 5.0,
        Error::NUM => 6.0,
        Error::NA => 7.0,
        Error::SPILL => 9.0,
        Error::CALC => 14.0,
        // IronCalc specific
        Error::ERROR => 101.0,
        Error::NIMPL => 102.0,
        Error::CIRC => 104.0,
        // Missing from Excel
        // #GETTING_DATA => 8
        // #CONNECT => 10
        // #BLOCKED => 11
        // #UNKNOWN => 12
        // #FIELD => 13
        // #EXTERNAL => 19
    }
}

impl<'a> Model<'a> {
    // One answer per value: an error is a value here, never the result.
    fn is_kind(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        test: fn(Option<&ArrayNode>) -> bool,
    ) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let value = self.evaluate_node_in_context(&args[0], cell);
        self.is_value_of_kind(value, cell, test)
    }

    fn is_error_of_kind(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        test: fn(Option<&ArrayNode>) -> bool,
    ) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let value = self.take_refusal(cell, |model| model.evaluate_node_in_context(&args[0], cell));
        self.is_value_of_kind(value, cell, test)
    }

    fn is_value_of_kind(
        &mut self,
        value: CalcResult,
        cell: CellReferenceIndex,
        test: fn(Option<&ArrayNode>) -> bool,
    ) -> CalcResult {
        match value {
            // Deliberate: for Excel a missing argument, as in ISBLANK(IF(TRUE,)), is blank.
            CalcResult::EmptyArg => return CalcResult::Boolean(test(Some(&ArrayNode::Empty))),
            // A LAMBDA is of no kind at all.
            CalcResult::Lambda(_) => return CalcResult::Boolean(test(None)),
            _ => {}
        }
        self.lift_values(vec![value], cell, |_, elements| {
            Ok(ArrayNode::Boolean(test(Some(elements[0]))))
        })
    }

    fn is_parity(&mut self, args: &[Node], cell: CellReferenceIndex, remainder: i64) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let value = match self.evaluate_node_in_context(&args[0], cell) {
            // Deliberate: Excel refuses a range here, though it takes the array of +A1:A3.
            CalcResult::Range { left, right } if left != right => {
                return CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "Expecting one value or an array".to_string(),
                );
            }
            value => value,
        };
        self.lift_values(vec![value], cell, |model, elements| {
            if matches!(elements[0], ArrayNode::Boolean(_)) {
                return Err(ElementError::new(Error::VALUE, "Expecting number"));
            }
            let value = model.element_to_number(elements[0])?.abs().trunc() as i64;
            Ok(ArrayNode::Boolean(value % 2 == remainder))
        })
    }

    // N and T are the functions Excel gives only the first cell of a range.
    pub(crate) fn first_cell_or_value(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match self.evaluate_node_in_context(node, cell) {
            CalcResult::Range { left, .. } => self.evaluate_cell(left),
            value => value,
        }
    }

    pub(crate) fn fn_isnumber(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.is_kind(args, cell, |value| {
            matches!(value, Some(ArrayNode::Number(_)))
        })
    }
    pub(crate) fn fn_istext(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.is_kind(args, cell, |value| {
            matches!(value, Some(ArrayNode::String(_)))
        })
    }
    pub(crate) fn fn_isnontext(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.is_kind(args, cell, |value| {
            !matches!(value, Some(ArrayNode::String(_)))
        })
    }
    pub(crate) fn fn_islogical(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.is_kind(args, cell, |value| {
            matches!(value, Some(ArrayNode::Boolean(_)))
        })
    }
    pub(crate) fn fn_isblank(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.is_kind(args, cell, |value| matches!(value, Some(ArrayNode::Empty)))
    }
    pub(crate) fn fn_iserror(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.is_error_of_kind(args, cell, |value| {
            matches!(value, Some(ArrayNode::Error(_)))
        })
    }
    pub(crate) fn fn_iserr(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.is_error_of_kind(
            args,
            cell,
            |value| matches!(value, Some(ArrayNode::Error(error)) if *error != Error::NA),
        )
    }
    pub(crate) fn fn_isna(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.is_kind(args, cell, |value| {
            matches!(value, Some(ArrayNode::Error(Error::NA)))
        })
    }

    // Returns true if it is a reference or evaluates to a reference
    // But DOES NOT evaluate
    pub(crate) fn fn_isref(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        match args[0].without_parentheses() {
            Node::ReferenceKind { .. } | Node::RangeKind { .. } | Node::OpRangeKind { .. } => {
                CalcResult::Boolean(true)
            }
            Node::FunctionKind { kind, args: _ } => CalcResult::Boolean(kind.returns_reference()),
            name @ Node::DefinedNameKind(_) => CalcResult::Boolean(matches!(
                self.evaluate_reference_operand(name, cell),
                CalcResult::Range { .. }
            )),
            Node::ImplicitIntersection { child, .. } => CalcResult::Boolean(matches!(
                self.intersected(child, cell, Self::evaluate_argument),
                CalcResult::Range { .. }
            )),
            _ => CalcResult::Boolean(false),
        }
    }

    pub(crate) fn fn_isodd(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.is_parity(args, cell, 1)
    }

    pub(crate) fn fn_iseven(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.is_parity(args, cell, 0)
    }

    // The reference a function such as IF or a variable of LET gives too, which `evaluate_reference_operand` reads as the
    // value of its cell.
    pub(crate) fn reference_or_value(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        match node.without_parentheses() {
            node @ (Node::FunctionKind { .. } | Node::NamedVariableKind { .. }) => {
                self.evaluate_argument(node, cell)
            }
            node => self.evaluate_reference_operand(node, cell),
        }
    }

    // ISFORMULA arg needs to be a reference or something that evaluates to a reference
    pub(crate) fn fn_isformula(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let operand = self.reference_or_value(&args[0], cell);
        if operand.is_error() {
            return operand;
        }
        if let CalcResult::Range { left, right } = operand {
            if left.sheet != right.sheet {
                return CalcResult::Error {
                    error: Error::ERROR,
                    origin: cell,
                    message: "3D ranges not supported".to_string(),
                };
            }
            let Ok(worksheet) = self.workbook.worksheet(left.sheet) else {
                return CalcResult::Boolean(false);
            };
            let is_formula =
                |row, column| worksheet.cell(row, column).is_some_and(Cell::has_formula);
            if left == right {
                return CalcResult::Boolean(is_formula(left.row, left.column));
            }
            let cells =
                i64::from(right.row - left.row + 1) * i64::from(right.column - left.column + 1);
            if cells > (MAX_TEXT_ARRAY_BYTES / BYTES_PER_ELEMENT) as i64 {
                return CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    format!("Range larger than {MAX_TEXT_ARRAY_BYTES} bytes as an array"),
                );
            }
            CalcResult::Array(
                (left.row..=right.row)
                    .map(|row| {
                        (left.column..=right.column)
                            .map(|column| ArrayNode::Boolean(is_formula(row, column)))
                            .collect()
                    })
                    .collect(),
            )
        } else {
            CalcResult::Error {
                error: Error::VALUE,
                origin: cell,
                message: "Argument must be a reference".to_string(),
            }
        }
    }

    pub(crate) fn fn_errortype(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let value = self.take_refusal(cell, |model| model.evaluate_node_in_context(&args[0], cell));
        self.lift_values(vec![value], cell, |_, elements| match elements[0] {
            ArrayNode::Error(error) => Ok(ArrayNode::Number(error_type(error))),
            _ => Err(ElementError::new(Error::NA, "Not an error")),
        })
    }

    // Excel believes for some reason that TYPE(A1:A7) is an array formula
    // Although we evaluate the same as Excel we cannot, ATM import this from excel
    pub(crate) fn fn_type(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let value = match self.evaluate_node_in_context(&args[0], cell) {
            CalcResult::Range { left, right } if left == right => self.evaluate_cell(left),
            value => value,
        };
        match value {
            CalcResult::String(_) => CalcResult::Number(2.0),
            CalcResult::Number(_) => CalcResult::Number(1.0),
            CalcResult::Boolean(_) => CalcResult::Number(4.0),
            CalcResult::Error { .. } => CalcResult::Number(16.0),
            CalcResult::Range { .. } | CalcResult::Array(_) => CalcResult::Number(64.0),
            CalcResult::EmptyCell => CalcResult::Number(1.0),
            CalcResult::EmptyArg => {
                // This cannot happen
                CalcResult::Number(1.0)
            }
            CalcResult::Lambda(_) => CalcResult::Error {
                error: Error::NIMPL,
                origin: cell,
                message: "Lambdas not supported yet".to_string(),
            },
        }
    }

    pub(crate) fn fn_sheet(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let arg_count = args.len();
        if arg_count > 1 {
            return CalcResult::new_args_number_error(cell);
        }
        if arg_count == 0 {
            // Sheets are 0-indexed`
            return CalcResult::Number(cell.sheet as f64 + 1.0);
        }
        // The arg could be a table
        match without_implicit_intersection(&args[0]) {
            Node::TableNameKind(name) => {
                // Now let's see if it is a table
                for (table_name, table) in &self.workbook.tables {
                    if table_name == name {
                        if let Some(sheet_index) = self.get_sheet_index_by_name(&table.sheet_name) {
                            return CalcResult::Number(sheet_index as f64 + 1.0);
                        } else {
                            break;
                        }
                    }
                }
            }
            Node::NamedVariableKind { name, id: _ } => {
                return CalcResult::Error {
                    error: Error::NAME,
                    origin: cell,
                    message: format!("Name not found: {name}"),
                }
            }
            arg => match self.reference_or_value(arg, cell) {
                CalcResult::Range { left, .. } => {
                    return CalcResult::Number(left.sheet as f64 + 1.0);
                }
                CalcResult::Array(_) | CalcResult::Lambda(_) => {}
                value => {
                    let sheet_name = match self.cast_to_string(value, cell) {
                        Ok(s) => s,
                        Err(e) => return e,
                    };
                    if let Some(sheet_index) = self.get_sheet_index_by_name(&sheet_name) {
                        return CalcResult::Number(sheet_index as f64 + 1.0);
                    }
                }
            },
        }
        CalcResult::Error {
            error: Error::NA,
            origin: cell,
            message: "Invalid name".to_string(),
        }
    }

    pub(crate) fn fn_n(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        // As in Excel, N of a range reads its first cell and N of an array every element.
        let value = self.first_cell_or_value(&args[0], cell);
        self.lift_values(vec![value], cell, |_, elements| match elements[0] {
            ArrayNode::Number(number) => Ok(ArrayNode::Number(*number)),
            ArrayNode::Boolean(true) => Ok(ArrayNode::Number(1.0)),
            ArrayNode::Error(error) => Err(error.clone().into()),
            ArrayNode::Boolean(false) | ArrayNode::String(_) | ArrayNode::Empty => {
                Ok(ArrayNode::Number(0.0))
            }
        })
    }

    pub(crate) fn fn_sheets(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let arg_count = args.len();
        if arg_count > 1 {
            return CalcResult::new_args_number_error(cell);
        }
        if arg_count == 0 {
            let sheet_count = self.workbook.worksheets.len() as f64;
            return CalcResult::Number(sheet_count);
        }
        let reference = without_implicit_intersection(&args[0]);
        match reference {
            Node::DefinedNameKind((name, scope, _)) if !self.is_name_formula(name, *scope) => {
                if let Some(parsed) = self
                    .parsed_defined_names
                    .get(&(*scope, name.to_lowercase()))
                {
                    return match parsed {
                        ParsedDefinedName::CellReference(_) => CalcResult::Number(1.0),
                        ParsedDefinedName::RangeReference(range) => CalcResult::Number(
                            range.left.sheet.abs_diff(range.right.sheet) as f64 + 1.0,
                        ),
                        ParsedDefinedName::MissingReference
                        | ParsedDefinedName::InvalidDefinedNameFormula
                        | ParsedDefinedName::Formula(_)
                        | ParsedDefinedName::LambdaDefinition(..) => CalcResult::Error {
                            error: Error::REF,
                            origin: cell,
                            message: "Invalid reference".to_string(),
                        },
                    };
                }
            }
            Node::TableNameKind(name) if self.workbook.tables.contains_key(name) => {
                return CalcResult::Number(1.0);
            }
            _ => {}
        }
        match self.evaluate_reference_operand(reference, cell) {
            CalcResult::Range { left, right } => {
                CalcResult::Number(left.sheet.abs_diff(right.sheet) as f64 + 1.0)
            }
            error @ CalcResult::Error { .. } => error,
            _ => CalcResult::Error {
                error: Error::REF,
                origin: cell,
                message: "Invalid reference".to_string(),
            },
        }
    }

    /// CELL(info_type, [reference])
    /// NB: In Excel "info_type" is localized. Here it is always in English.
    pub(crate) fn fn_cell(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let arg_count = args.len();
        if arg_count == 0 || arg_count > 2 {
            return CalcResult::new_args_number_error(cell);
        }
        let reference = if arg_count == 2 {
            match self.evaluate_reference_operand(&args[1], cell) {
                CalcResult::Range { left, right: _ } => {
                    // we just take the left cell of the range
                    left
                }
                _ => {
                    return CalcResult::Error {
                        error: Error::VALUE,
                        origin: cell,
                        message: "Argument must be a reference".to_string(),
                    }
                }
            }
        } else {
            CellReferenceIndex {
                sheet: cell.sheet,
                row: cell.row,
                column: cell.column,
            }
        };
        let info_type = match self.get_string(&args[0], cell) {
            Ok(s) => s.to_uppercase(),
            Err(e) => return e,
        };
        match info_type.as_str() {
            "ADDRESS" => {
                if reference.sheet != cell.sheet {
                    return CalcResult::Error {
                        error: Error::NIMPL,
                        origin: cell,
                        message: "References to other sheets not implemented".to_string(),
                    };
                }
                let column = match number_to_column(reference.column) {
                    Some(c) => c,
                    None => {
                        return CalcResult::Error {
                            error: Error::VALUE,
                            origin: cell,
                            message: "Invalid column".to_string(),
                        }
                    }
                };
                let address = format!("${}${}", column, reference.row);
                CalcResult::String(address)
            }
            "COL" => CalcResult::Number(reference.column as f64),
            "COLOR" | "FORMAT" | "PARENTHESES" | "PROTECT" | "WIDTH" => CalcResult::Error {
                error: Error::VALUE,
                origin: cell,
                message: "info_type not implemented".to_string(),
            },
            "PREFIX" => {
                if !matches!(self.evaluate_cell(reference), CalcResult::String(_)) {
                    return CalcResult::String(String::new());
                }
                let style = match self.get_style_for_cell(
                    reference.sheet,
                    reference.row,
                    reference.column,
                ) {
                    Ok(style) => style,
                    Err(message) => {
                        return CalcResult::Error {
                            error: Error::VALUE,
                            origin: cell,
                            message,
                        }
                    }
                };
                let horizontal = style
                    .alignment
                    .map(|a| a.horizontal)
                    .unwrap_or(crate::types::HorizontalAlignment::General);
                let prefix = match horizontal {
                    crate::types::HorizontalAlignment::Left
                    | crate::types::HorizontalAlignment::General => "'",
                    crate::types::HorizontalAlignment::Right => "\"",
                    crate::types::HorizontalAlignment::Center => "^",
                    crate::types::HorizontalAlignment::Fill => "\\",
                    _ => "",
                };
                CalcResult::String(prefix.to_string())
            }
            "CONTENTS" => self.evaluate_cell(reference),
            "FILENAME" => {
                let workbook_name = &self.workbook.name;
                let worksheet_name = match self.workbook.worksheet(reference.sheet) {
                    Ok(ws) => &ws.name,
                    Err(_) => {
                        return CalcResult::Error {
                            error: Error::VALUE,
                            origin: cell,
                            message: "Invalid sheet".to_string(),
                        }
                    }
                };
                CalcResult::String(format!("[{}.xlsx]{}", workbook_name, worksheet_name))
            }
            "ROW" => CalcResult::Number(reference.row as f64),
            "TYPE" => {
                let cell_type = match self.evaluate_cell(reference) {
                    CalcResult::EmptyCell => "b",
                    CalcResult::String(_) => "l",
                    CalcResult::Number(_) => "v",
                    CalcResult::Boolean(_) => "v",
                    CalcResult::Error { .. } => "v",
                    CalcResult::Range { .. } => "v",
                    CalcResult::EmptyArg => "v",
                    CalcResult::Array(_) | CalcResult::Lambda(_) => "v",
                };
                CalcResult::String(cell_type.to_string())
            }
            _ => CalcResult::Error {
                error: Error::VALUE,
                origin: cell,
                message: "Invalid info_type".to_string(),
            },
        }
    }

    /// INFO(text_type)
    /// NB: In Excel "text_type" is localized. Here it is always in English.
    pub(crate) fn fn_info(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() != 1 {
            return CalcResult::new_args_number_error(cell);
        }
        let type_text = match self.evaluate_node_in_context(&args[0], cell) {
            CalcResult::Range { left, right } if left == right => self.evaluate_cell(left),
            type_text => type_text,
        };
        if type_text.is_range_or_array() {
            return self.lift_values(vec![type_text], cell, |model, types| {
                let type_text = array_node_to_calc_result(types[0], cell);
                Ok(calc_result_to_array_node(model.info(type_text, cell)))
            });
        }
        if matches!(&type_text, CalcResult::String(text) if text.eq_ignore_ascii_case("TIMEZONES"))
        {
            let mut tzs = get_all_timezones();
            tzs.sort();
            let list: Vec<Vec<ArrayNode>> = tzs
                .into_iter()
                .map(|name| vec![ArrayNode::String(name.to_string())])
                .collect();
            return CalcResult::Array(list);
        }
        self.info(type_text, cell)
    }

    // The types that give one value, all but the list of timezones.
    fn info(&mut self, type_text: CalcResult, cell: CellReferenceIndex) -> CalcResult {
        let type_text = match self.cast_to_string(type_text, cell) {
            Ok(s) => s.to_uppercase(),
            Err(e) => return e,
        };
        // We take the release version from the git tag at build time. (v0.7.1-202-g847240b0 for example)
        // See build.rs
        let release = env!("GIT_VERSION");
        match type_text.as_str() {
            "DIRECTORY" | "ORIGIN" | "OSVERSION" => CalcResult::Error {
                error: Error::NIMPL,
                origin: cell,
                message: "type_text not implemented".to_string(),
            },

            // For now we just show the count of sheets in the current workbook
            "NUMFILE" => CalcResult::Number(self.workbook.worksheets.len() as f64),

            // At the moment we always do automatic recalc
            "RECALC" => CalcResult::String("Automatic".to_string()),
            "RELEASE" => CalcResult::String(release.to_string()),
            "SYSTEM" => CalcResult::String(get_system()),
            "TIMEZONE" => CalcResult::String(self.get_timezone()),
            _ => CalcResult::Error {
                error: Error::VALUE,
                origin: cell,
                message: "Invalid type_text".to_string(),
            },
        }
    }
}

// SHEET and SHEETS resolve a name, a table or INDEX by the node itself, so a typed `@`
// must not hide which one it is.
fn without_implicit_intersection(node: &Node) -> &Node {
    match node.without_parentheses() {
        Node::ImplicitIntersection { child, .. } => child.without_parentheses(),
        node => node,
    }
}

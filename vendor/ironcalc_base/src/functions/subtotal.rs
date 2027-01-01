use std::ops::RangeInclusive;

use crate::{
    calc_result::CalcResult,
    expressions::{parser::Node, token::Error, types::CellReferenceIndex},
    functions::Function,
    model::Model,
    types::{AutoFilter, Worksheet},
};

/// SUBTOTAL 101 to 111 leave out every hidden row. 1 to 11 count the rows hidden by hand, but
/// as in Excel only while no filter of the sheet is applied: then they leave out every hidden
/// row of the sheet, also those outside the range of the filter.
/// A filter is not dynamic: the rows it hides stay so when their values change.
/// SUBTOTAL also skips the cells holding another SUBTOTAL.
#[derive(PartialEq)]
enum SubTotalMode {
    Full,
    SkipHidden,
}

impl<'a> Model<'a> {
    // Whether a filter of the sheet, its own or that of a table, has criteria, even if they hide
    // no row.
    fn is_filtering(&self, worksheet: &Worksheet) -> bool {
        // Row and column edits move the tables of the parser, not those of the workbook.
        worksheet
            .auto_filter
            .as_ref()
            .is_some_and(AutoFilter::has_criteria)
            || self
                .parser
                .tables()
                .values()
                .any(|table| table.has_filters && table.sheet_name == worksheet.name)
    }

    // The rows of `rows` a SUBTOTAL counts, as runs in order, so a formula over a large filter
    // does not look up every row the filter hides.
    fn subtotal_rows(
        &self,
        sheet_index: u32,
        rows: RangeInclusive<i32>,
        mode: &SubTotalMode,
    ) -> Result<Vec<RangeInclusive<i32>>, String> {
        let worksheet = self.workbook.worksheet(sheet_index)?;
        if *mode == SubTotalMode::Full && !self.is_filtering(worksheet) {
            return Ok(vec![rows]);
        }
        let (mut next, last) = rows.into_inner();
        let mut runs = Vec::new();
        for entry in worksheet.row_entries_in_force(next, last) {
            if !entry.hidden {
                continue;
            }
            if next < entry.r {
                runs.push(next..=entry.r - 1);
            }
            next = entry.r + 1;
        }
        if next <= last {
            runs.push(next..=last);
        }
        Ok(runs)
    }

    // FIXME(TD): This is too much
    fn cell_is_subtotal(&self, sheet_index: u32, row: i32, column: i32) -> bool {
        let cell = match self.workbook.worksheets[sheet_index as usize]
            .sheet_data
            .get(row, column)
        {
            Some(c) => c,
            None => return false,
        };

        match cell.get_formula() {
            Some(f) => {
                let node = &self.parsed_formulas[sheet_index as usize][f as usize].0;
                matches!(
                    node.without_parentheses(),
                    Node::FunctionKind {
                        kind: Function::Subtotal,
                        args: _
                    }
                )
            }
            None => false,
        }
    }

    // SUBTOTAL takes references only. A typed `@` is what lets another value reach it, and its
    // error is that of the formula, also in the counts, which pass over the errors of cells.
    fn subtotal_operand(
        &mut self,
        arg: &Node,
        cell: CellReferenceIndex,
    ) -> Result<CalcResult, CalcResult> {
        let Node::ImplicitIntersection { child, .. } = arg.without_parentheses() else {
            return Ok(self.evaluate_reference_operand(arg, cell));
        };
        match self.intersected(child, cell, Self::evaluate_argument) {
            only @ CalcResult::Range { .. } => Ok(only),
            error @ CalcResult::Error { .. } => Err(error),
            _ => Err(CalcResult::new_error(
                Error::VALUE,
                cell,
                "Expected a reference".to_string(),
            )),
        }
    }

    fn subtotal_get_values(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> Result<Vec<f64>, CalcResult> {
        let mut result: Vec<f64> = Vec::new();
        let held = self.live_bytes;
        for arg in args {
            self.live_bytes = held + size_of_val(result.as_slice());
            match arg.without_parentheses() {
                Node::FunctionKind {
                    kind: Function::Subtotal,
                    args: _,
                } => {
                    // skip
                }
                _ => {
                    match self.subtotal_operand(arg, cell)? {
                        CalcResult::String(_) | CalcResult::Boolean(_) => {
                            // Skip
                        }
                        CalcResult::Number(f) => result.push(f),
                        error @ CalcResult::Error { .. } => {
                            return Err(error);
                        }
                        CalcResult::Range { left, right } => {
                            if left.sheet != right.sheet {
                                return Err(CalcResult::new_error(
                                    Error::VALUE,
                                    cell,
                                    "Ranges are in different sheets".to_string(),
                                ));
                            }
                            let right = self.used_end(left, right);
                            let row1 = left.row;
                            let row2 = right.row;
                            let column1 = left.column;
                            let column2 = right.column;

                            let rows = self.subtotal_rows(left.sheet, row1..=row2, &mode).map_err(
                                |message| CalcResult::new_error(Error::ERROR, cell, message),
                            )?;
                            for row in rows.into_iter().flatten() {
                                for column in column1..=column2 {
                                    if self.cell_is_subtotal(left.sheet, row, column) {
                                        continue;
                                    }
                                    match self.evaluate_cell(CellReferenceIndex {
                                        sheet: left.sheet,
                                        row,
                                        column,
                                    }) {
                                        CalcResult::Number(value) => {
                                            result.push(value);
                                        }
                                        error @ CalcResult::Error { .. } => return Err(error),
                                        _ => {
                                            // We ignore booleans and strings
                                        }
                                    }
                                }
                            }
                        }
                        CalcResult::EmptyCell | CalcResult::EmptyArg => result.push(0.0),
                        CalcResult::Array(_) | CalcResult::Lambda(_) => {
                            return Err(CalcResult::Error {
                                error: Error::NIMPL,
                                origin: cell,
                                message: "Arrays not supported yet".to_string(),
                            })
                        }
                    }
                }
            }
        }
        Ok(result)
    }

    pub(crate) fn fn_subtotal(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() < 2 {
            return CalcResult::new_args_number_error(cell);
        }
        let function = self.evaluate_node_in_context(&args[0], cell);
        self.per_criteria(vec![function], cell, |model, functions, _| {
            model.subtotal(&functions[0], &args[1..], cell)
        })
    }

    fn subtotal(
        &mut self,
        function: &CalcResult,
        args: &[Node],
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let value = match self.cast_to_number(function.clone(), cell) {
            Ok(f) => f.trunc() as i32,
            Err(s) => return s,
        };
        match value {
            1 => self.subtotal_average(args, cell, SubTotalMode::Full),
            2 => self.subtotal_count(args, cell, SubTotalMode::Full),
            3 => self.subtotal_counta(args, cell, SubTotalMode::Full),
            4 => self.subtotal_max(args, cell, SubTotalMode::Full),
            5 => self.subtotal_min(args, cell, SubTotalMode::Full),
            6 => self.subtotal_product(args, cell, SubTotalMode::Full),
            7 => self.subtotal_stdevs(args, cell, SubTotalMode::Full),
            8 => self.subtotal_stdevp(args, cell, SubTotalMode::Full),
            9 => self.subtotal_sum(args, cell, SubTotalMode::Full),
            10 => self.subtotal_vars(args, cell, SubTotalMode::Full),
            11 => self.subtotal_varp(args, cell, SubTotalMode::Full),
            101 => self.subtotal_average(args, cell, SubTotalMode::SkipHidden),
            102 => self.subtotal_count(args, cell, SubTotalMode::SkipHidden),
            103 => self.subtotal_counta(args, cell, SubTotalMode::SkipHidden),
            104 => self.subtotal_max(args, cell, SubTotalMode::SkipHidden),
            105 => self.subtotal_min(args, cell, SubTotalMode::SkipHidden),
            106 => self.subtotal_product(args, cell, SubTotalMode::SkipHidden),
            107 => self.subtotal_stdevs(args, cell, SubTotalMode::SkipHidden),
            108 => self.subtotal_stdevp(args, cell, SubTotalMode::SkipHidden),
            109 => self.subtotal_sum(args, cell, SubTotalMode::SkipHidden),
            110 => self.subtotal_vars(args, cell, SubTotalMode::SkipHidden),
            111 => self.subtotal_varp(args, cell, SubTotalMode::SkipHidden),
            _ => CalcResult::new_error(
                Error::VALUE,
                cell,
                format!("Invalid value for SUBTOTAL: {value}"),
            ),
        }
    }

    fn subtotal_vars(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut result = 0.0;
        let l = values.len();
        for value in &values {
            result += value;
        }
        if l < 2 {
            return CalcResult::Error {
                error: Error::DIV,
                origin: cell,
                message: "Division by 0!".to_string(),
            };
        }
        // average
        let average = result / (l as f64);
        let mut result = 0.0;
        for value in &values {
            result += (value - average).powi(2) / (l as f64 - 1.0)
        }

        CalcResult::Number(result)
    }

    fn subtotal_varp(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut result = 0.0;
        let l = values.len();
        for value in &values {
            result += value;
        }
        if l == 0 {
            return CalcResult::Error {
                error: Error::DIV,
                origin: cell,
                message: "Division by 0!".to_string(),
            };
        }
        // average
        let average = result / (l as f64);
        let mut result = 0.0;
        for value in &values {
            result += (value - average).powi(2) / (l as f64)
        }
        CalcResult::Number(result)
    }

    fn subtotal_stdevs(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut result = 0.0;
        let l = values.len();
        for value in &values {
            result += value;
        }
        if l < 2 {
            return CalcResult::Error {
                error: Error::DIV,
                origin: cell,
                message: "Division by 0!".to_string(),
            };
        }
        // average
        let average = result / (l as f64);
        let mut result = 0.0;
        for value in &values {
            result += (value - average).powi(2) / (l as f64 - 1.0)
        }

        CalcResult::Number(result.sqrt())
    }

    fn subtotal_stdevp(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut result = 0.0;
        let l = values.len();
        for value in &values {
            result += value;
        }
        if l == 0 {
            return CalcResult::Error {
                error: Error::DIV,
                origin: cell,
                message: "Division by 0!".to_string(),
            };
        }
        // average
        let average = result / (l as f64);
        let mut result = 0.0;
        for value in &values {
            result += (value - average).powi(2) / (l as f64)
        }
        CalcResult::Number(result.sqrt())
    }

    fn subtotal_counta(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let mut counta = 0;
        let held = self.live_bytes;
        for arg in args {
            self.live_bytes = held;
            match arg.without_parentheses() {
                Node::FunctionKind {
                    kind: Function::Subtotal,
                    args: _,
                } => {
                    // skip
                }
                _ => {
                    let operand = match self.subtotal_operand(arg, cell) {
                        Ok(operand) => operand,
                        Err(error) => return error,
                    };
                    match operand {
                        CalcResult::EmptyCell | CalcResult::EmptyArg => {
                            // skip
                        }
                        CalcResult::Range { left, right } => {
                            if left.sheet != right.sheet {
                                return CalcResult::new_error(
                                    Error::VALUE,
                                    cell,
                                    "Ranges are in different sheets".to_string(),
                                );
                            }
                            let right = self.used_end(left, right);
                            let row1 = left.row;
                            let row2 = right.row;
                            let column1 = left.column;
                            let column2 = right.column;

                            let rows = match self.subtotal_rows(left.sheet, row1..=row2, &mode) {
                                Ok(rows) => rows,
                                Err(message) => {
                                    return CalcResult::new_error(Error::ERROR, cell, message);
                                }
                            };
                            for row in rows.into_iter().flatten() {
                                for column in column1..=column2 {
                                    if self.cell_is_subtotal(left.sheet, row, column) {
                                        continue;
                                    }
                                    match self.evaluate_cell(CellReferenceIndex {
                                        sheet: left.sheet,
                                        row,
                                        column,
                                    }) {
                                        CalcResult::EmptyCell | CalcResult::EmptyArg => {
                                            // skip
                                        }
                                        _ => counta += 1,
                                    }
                                }
                            }
                        }
                        CalcResult::String(_)
                        | CalcResult::Number(_)
                        | CalcResult::Boolean(_)
                        | CalcResult::Error { .. } => counta += 1,
                        CalcResult::Array(_) | CalcResult::Lambda(_) => {
                            return CalcResult::Error {
                                error: Error::NIMPL,
                                origin: cell,
                                message: "Arrays not supported yet".to_string(),
                            }
                        }
                    }
                }
            }
        }
        CalcResult::Number(counta as f64)
    }

    fn subtotal_count(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let mut count = 0;
        let held = self.live_bytes;
        for arg in args {
            self.live_bytes = held;
            match arg.without_parentheses() {
                Node::FunctionKind {
                    kind: Function::Subtotal,
                    args: _,
                } => {
                    // skip
                }
                _ => {
                    let operand = match self.subtotal_operand(arg, cell) {
                        Ok(operand) => operand,
                        Err(error) => return error,
                    };
                    match operand {
                        CalcResult::Range { left, right } => {
                            if left.sheet != right.sheet {
                                return CalcResult::new_error(
                                    Error::VALUE,
                                    cell,
                                    "Ranges are in different sheets".to_string(),
                                );
                            }
                            let right = self.used_end(left, right);
                            let row1 = left.row;
                            let row2 = right.row;
                            let column1 = left.column;
                            let column2 = right.column;

                            let rows = match self.subtotal_rows(left.sheet, row1..=row2, &mode) {
                                Ok(rows) => rows,
                                Err(message) => {
                                    return CalcResult::new_error(Error::ERROR, cell, message);
                                }
                            };
                            for row in rows.into_iter().flatten() {
                                for column in column1..=column2 {
                                    if self.cell_is_subtotal(left.sheet, row, column) {
                                        continue;
                                    }
                                    if let CalcResult::Number(_) =
                                        self.evaluate_cell(CellReferenceIndex {
                                            sheet: left.sheet,
                                            row,
                                            column,
                                        })
                                    {
                                        count += 1;
                                    }
                                }
                            }
                        }
                        // This hasn't been tested
                        CalcResult::Number(_) => count += 1,
                        // Excel takes no array here; the other totals refuse it the same way.
                        CalcResult::Array(_) | CalcResult::Lambda(_) => {
                            return CalcResult::Error {
                                error: Error::NIMPL,
                                origin: cell,
                                message: "Arrays not supported yet".to_string(),
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        CalcResult::Number(count as f64)
    }

    fn subtotal_average(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut result = 0.0;
        let l = values.len();
        for value in values {
            result += value;
        }
        if l == 0 {
            return CalcResult::Error {
                error: Error::DIV,
                origin: cell,
                message: "Division by 0!".to_string(),
            };
        }
        CalcResult::Number(result / (l as f64))
    }

    fn subtotal_sum(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut result = 0.0;
        for value in values {
            result += value;
        }
        CalcResult::Number(result)
    }

    fn subtotal_product(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut result = 1.0;
        for value in values {
            result *= value;
        }
        CalcResult::Number(result)
    }

    fn subtotal_max(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut result = f64::NAN;
        for value in values {
            result = value.max(result);
        }
        if result.is_nan() {
            return CalcResult::Number(0.0);
        }
        CalcResult::Number(result)
    }

    fn subtotal_min(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> CalcResult {
        let values = match self.subtotal_get_values(args, cell, mode) {
            Ok(s) => s,
            Err(s) => return s,
        };
        let mut result = f64::NAN;
        for value in values {
            result = value.min(result);
        }
        if result.is_nan() {
            return CalcResult::Number(0.0);
        }
        CalcResult::Number(result)
    }
}

use std::ops::RangeInclusive;

use crate::{
    auto_filter::ListedRows,
    calc_result::CalcResult,
    expressions::{
        parser::{parse_range, Node},
        token::Error,
        types::CellReferenceIndex,
    },
    functions::Function,
    model::Model,
};

/// Excel has a complicated way of filtering + hidden rows
/// As a first a approximation a table can either have filtered rows or hidden rows, but not both.
/// Internally hey both will be marked as hidden rows. Hidden rows
/// The behaviour is the same for SUBTOTAL(100s,) => ignore those
/// But changes for the SUBTOTAL(1-11, ) those ignore filtered but take hidden into account.
/// In Excel filters are non-dynamic. Once you apply filters in a table (say value in column 1 should > 20) they
/// stay that way, even if you change the value of the values in the table after the fact.
/// If you try to hide rows in a table with filtered rows they will behave as if filtered
/// // Also subtotals ignore subtotals
///
#[derive(PartialEq)]
enum SubTotalMode {
    Full,
    SkipHidden,
}

#[cfg(test)]
thread_local! {
    // The ranges of tables parsed in this thread.
    pub(crate) static TABLE_RANGES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'a> Model<'a> {
    // The rows of each table of `sheet_name` over `column` and whether it has filters. The first
    // that holds a row decides for it: by name, as a file can give tables that overlap and the
    // parser keeps them in no order.
    fn tables_over_column(
        &self,
        sheet_name: &str,
        column: i32,
    ) -> Vec<(RangeInclusive<i32>, bool)> {
        // Row and column edits move the tables of the parser, not those of the workbook.
        let mut tables: Vec<(&String, RangeInclusive<i32>, bool)> = self
            .parser
            .tables()
            .iter()
            .filter(|(_, table)| table.sheet_name == sheet_name)
            .filter_map(|(name, table)| {
                #[cfg(test)]
                TABLE_RANGES_READ.with(|read| read.set(read.get() + 1));
                let (column1, row1, column2, row2) = parse_range(&table.reference).ok()?;
                (column1..=column2).contains(&column).then_some((
                    name,
                    row1..=row2,
                    table.has_filters,
                ))
            })
            .collect();
        tables.sort_unstable_by_key(|(name, _, _)| *name);
        tables
            .into_iter()
            .map(|(_, rows, has_filters)| (rows, has_filters))
            .collect()
    }

    // The rows of `rows` a SUBTOTAL counts for a range starting at `column`, as runs in order,
    // so a formula over a large filter does not look up every row the filter hides.
    fn subtotal_rows(
        &self,
        sheet_index: u32,
        rows: RangeInclusive<i32>,
        column: i32,
        mode: &SubTotalMode,
    ) -> Result<Vec<RangeInclusive<i32>>, String> {
        let worksheet = self.workbook.worksheet(sheet_index)?;
        let (mut next, last) = rows.into_inner();
        // Only the filtered rows inside the range, so a formula over a few rows costs no more
        // on a sheet with a large filter.
        let mut filtered =
            ListedRows::of(worksheet.auto_filter.as_ref().map_or(&[][..], |filter| {
                let rows = &filter.filtered_rows;
                let start = rows.partition_point(|row| *row < next);
                let end = rows.partition_point(|row| *row <= last);
                &rows[start..end.max(start)]
            }));
        let mut tables = None;
        let mut in_filtered_table = |row: i32| {
            tables
                .get_or_insert_with(|| self.tables_over_column(&worksheet.name, column))
                .iter()
                .find(|(rows, _)| rows.contains(&row))
                .is_some_and(|(_, has_filters)| *has_filters)
        };
        let mut runs = Vec::new();
        for entry in worksheet.row_entries_in_force(next, last) {
            if !entry.hidden {
                continue;
            }
            // A filter hides whole rows, so they are filtered out in every column. Any other
            // hidden row counts as filtered inside a table with filters.
            let left_out = *mode == SubTotalMode::SkipHidden
                || filtered.contains(entry.r)
                || in_filtered_table(entry.r);
            if !left_out {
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

    fn subtotal_get_values(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        mode: SubTotalMode,
    ) -> Result<Vec<f64>, CalcResult> {
        let mut result: Vec<f64> = Vec::new();
        for arg in args {
            match arg.without_parentheses() {
                Node::FunctionKind {
                    kind: Function::Subtotal,
                    args: _,
                } => {
                    // skip
                }
                _ => {
                    match self.evaluate_reference_operand(arg, cell) {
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

                            let rows = self
                                .subtotal_rows(left.sheet, row1..=row2, column1, &mode)
                                .map_err(|message| {
                                    CalcResult::new_error(Error::ERROR, cell, message)
                                })?;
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
        for arg in args {
            match arg.without_parentheses() {
                Node::FunctionKind {
                    kind: Function::Subtotal,
                    args: _,
                } => {
                    // skip
                }
                _ => {
                    match self.evaluate_reference_operand(arg, cell) {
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

                            let rows =
                                match self.subtotal_rows(left.sheet, row1..=row2, column1, &mode) {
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
        for arg in args {
            match arg.without_parentheses() {
                Node::FunctionKind {
                    kind: Function::Subtotal,
                    args: _,
                } => {
                    // skip
                }
                _ => {
                    match self.evaluate_reference_operand(arg, cell) {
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

                            let rows =
                                match self.subtotal_rows(left.sheet, row1..=row2, column1, &mode) {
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

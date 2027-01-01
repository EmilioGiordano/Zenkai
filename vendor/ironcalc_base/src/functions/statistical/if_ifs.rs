use std::borrow::Cow;

use crate::constants::{LAST_COLUMN, LAST_ROW};
use crate::criteria_ranges::AreaValues;
use crate::criteria_totals::TotalKey;
use crate::exact_sum::ExactSum;
use crate::expressions::types::CellReferenceIndex;
use crate::functions::util::{build_criteria, Criterion};
use crate::implicit_intersection::implicit_intersection;
use crate::{
    calc_result::{CalcResult, Range},
    expressions::parser::Node,
    expressions::token::Error,
    model::Model,
};

// Totals are kept only for ranges of one shape, which those of SUMIF have once the range to add
// takes that of the criteria range.
fn same_shape<'r>(mut ranges: impl Iterator<Item = &'r Range>) -> bool {
    let shape = |range: &Range| {
        (
            range.right.row - range.left.row,
            range.right.column - range.left.column,
        )
    };
    match ranges.next() {
        Some(first) => ranges.all(|range| shape(range) == shape(first)),
        None => false,
    }
}

// SUMIF and AVERAGEIF read as many cells as they need; the functions with several criteria
// refuse ranges of different sizes.
#[derive(Clone, Copy, PartialEq)]
enum Sizes {
    Any,
    MustMatch,
}

fn ranges_do_not_fit(cell: CellReferenceIndex) -> CalcResult {
    CalcResult::new_error(
        Error::VALUE,
        cell,
        "Ranges are of different sizes".to_string(),
    )
}

// What COUNTIFS reads, the same for every one of its criteria.
struct CountAreas {
    values: Vec<AreaValues>,
    same_shape: bool,
    height: i32,
    width: i32,
    // The empty cells of an open range past the used area, counted without reading them.
    cells_past_used_area: f64,
}

// What SUMIFS and the functions like it read, the same for every one of their criteria.
struct IfsAreas {
    sums: AreaValues,
    values: Vec<AreaValues>,
    same_shape: bool,
}

impl<'a> Model<'a> {
    pub(crate) fn fn_countif(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() == 2 {
            let arguments = vec![args[0].clone(), args[1].clone()];
            self.fn_countifs(&arguments, cell)
        } else {
            CalcResult::new_args_number_error(cell)
        }
    }

    /// AVERAGEIF(criteria_range, criteria, [average_range])
    /// if average_rage is missing then criteria_range will be used
    pub(crate) fn fn_averageif(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if args.len() == 2 {
            let arguments = vec![args[0].clone(), args[0].clone(), args[1].clone()];
            self.ifs_with_sizes(&arguments, cell, Sizes::Any, Self::average_matching)
        } else if args.len() == 3 {
            let arguments = vec![args[2].clone(), args[0].clone(), args[1].clone()];
            self.ifs_with_sizes(&arguments, cell, Sizes::Any, Self::average_matching)
        } else {
            CalcResult::new_args_number_error(cell)
        }
    }

    // FIXME: This function shares a lot of code with apply_ifs. Can we merge them?
    pub(crate) fn fn_countifs(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        let args_count = args.len();
        if args_count < 2 || !args_count.is_multiple_of(2) {
            return CalcResult::new_args_number_error(cell);
        }

        let case_count = args_count / 2;
        let mut criteria = Vec::new();
        let mut ranges = Vec::new();
        for case_index in 0..case_count {
            let criterion = self.evaluate_node_in_context(&args[case_index * 2 + 1], cell);
            criteria.push(criterion);
            match self.criteria_area(&args[case_index * 2], cell) {
                Ok(range) => ranges.push(range),
                Err(error) => return error,
            }
        }
        let areas = match self.count_areas(&ranges, cell) {
            Ok(areas) => areas,
            Err(error) => return error,
        };
        self.per_criteria(criteria, cell, |model, criteria, keep| {
            if !areas.same_shape {
                return ranges_do_not_fit(cell);
            }
            CalcResult::Number(model.count_matching(&areas, criteria, keep, cell))
        })
    }

    fn count_areas(
        &mut self,
        ranges: &[Range],
        cell: CellReferenceIndex,
    ) -> Result<CountAreas, CalcResult> {
        let first_range = &ranges[0];
        let left_row = first_range.left.row;
        let left_column = first_range.left.column;
        let right_row = first_range.right.row;
        let right_column = first_range.right.column;

        let sheet = first_range.left.sheet;
        let invalid_sheet = |_: String| {
            CalcResult::new_error(
                Error::ERROR,
                cell,
                format!("Invalid worksheet index: '{sheet}'"),
            )
        };
        let worksheet = self.workbook.worksheet(sheet).map_err(invalid_sheet)?;
        let open_row = left_row == 1 && right_row == LAST_ROW;
        let open_column = left_column == 1 && right_column == LAST_COLUMN;
        // The used area takes a pass over the sheet, and only open ranges need it.
        let max_column = if open_column {
            worksheet.dimension().max_column
        } else {
            right_column
        };
        let max_row = if open_row {
            self.last_used_row(sheet).map_err(invalid_sheet)?
        } else {
            right_row
        };
        // Past the used area of an open range every cell is empty: counted once below.
        let last_row = if open_row { max_row } else { right_row };
        let last_column = if open_column {
            max_column
        } else {
            right_column
        };
        let height = (last_row - left_row + 1).max(0);
        let width = (last_column - left_column + 1).max(0);
        let mut cells_past_used_area = 0.0;
        if open_column && right_column > max_column {
            cells_past_used_area += f64::from(LAST_COLUMN - max_column) * f64::from(height);
        }
        if open_row && right_row > max_row {
            // In f64: a whole sheet holds more cells than an i32 counts.
            cells_past_used_area +=
                f64::from(LAST_ROW - max_row) * f64::from(right_column - left_column + 1);
        }
        let values: Vec<AreaValues> = ranges
            .iter()
            .map(|range| {
                self.area_values(
                    range.left.sheet,
                    range.left.row,
                    range.left.column,
                    height,
                    width,
                )
            })
            .collect();
        Ok(CountAreas {
            values,
            same_shape: same_shape(ranges.iter()),
            height,
            width,
            cells_past_used_area,
        })
    }

    fn count_matching(
        &mut self,
        areas: &CountAreas,
        criteria: &[CalcResult],
        keep: bool,
        cell: CellReferenceIndex,
    ) -> f64 {
        let CountAreas {
            values,
            height,
            width,
            ..
        } = areas;
        let fn_criteria: Vec<Criterion<'_>> = criteria
            .iter()
            .map(|criterion| {
                build_criteria(criterion, self.locale, self.workbook.settings.date_system)
            })
            .collect();
        let key = if keep && areas.same_shape {
            TotalKey::new(values, criteria, None)
        } else {
            None
        };
        let kept = key
            .as_ref()
            .and_then(|key| self.kept_total(key, values, None, cell));
        let mut total = match kept {
            Some(count) => count,
            None => {
                let misses = self.criteria_ranges.misses;
                let mut count = 0.0;
                match self.criterion_cells(&values[0], &criteria[0]) {
                    Some((index, keys)) => {
                        for &(row_offset, column_offset) in index.cells(&keys).iter() {
                            if self.criteria_hold(values, &fn_criteria, row_offset, column_offset) {
                                count += 1.0;
                            }
                        }
                    }
                    None => {
                        for row_offset in 0..*height {
                            for column_offset in 0..*width {
                                if self.criteria_hold(
                                    values,
                                    &fn_criteria,
                                    row_offset,
                                    column_offset,
                                ) {
                                    count += 1.0;
                                }
                            }
                        }
                    }
                }
                if let Some(key) = key {
                    let mut sum = ExactSum::default();
                    sum.add(count);
                    self.keep_total(key, values, None, sum, misses, cell);
                }
                count
            }
        };
        let empty_matches = fn_criteria
            .iter()
            .all(|fn_criterion| fn_criterion(&CalcResult::EmptyCell));
        if empty_matches {
            total += areas.cells_past_used_area;
        }
        total
    }

    // The range an argument gives, one cell as a range of one cell. A value is refused.
    fn criteria_area(
        &mut self,
        node: &Node,
        cell: CellReferenceIndex,
    ) -> Result<Range, CalcResult> {
        let node = node.without_parentheses();
        let (node, takes_one_cell) = match node {
            Node::ImplicitIntersection { child, .. } => (child.as_ref(), true),
            node => (node, false),
        };
        let range = match self.evaluate_argument(node, cell) {
            CalcResult::Range { left, right } if left.sheet == right.sheet => Range { left, right },
            CalcResult::Range { .. } => {
                return Err(CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "Ranges are in different sheets".to_string(),
                ))
            }
            error @ CalcResult::Error { .. } => return Err(error),
            _ => {
                return Err(CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    "Expected a range".to_string(),
                ))
            }
        };
        if !takes_one_cell {
            return Ok(range);
        }
        match implicit_intersection(&cell, &range) {
            Some(only) => Ok(Range {
                left: only,
                right: only,
            }),
            None => Err(CalcResult::new_error(
                Error::VALUE,
                cell,
                "No cell of the range is in line with the formula".to_string(),
            )),
        }
    }

    // The sum range, the criteria ranges and the criteria of SUMIFS and the functions
    // like it.
    fn ifs_arguments(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
    ) -> Result<(Range, Vec<Range>, Vec<CalcResult>), CalcResult> {
        let args_count = args.len();
        if args_count < 3 || args_count.is_multiple_of(2) {
            return Err(CalcResult::new_args_number_error(cell));
        }
        let sum_range = self.criteria_area(&args[0], cell)?;
        let case_count = (args_count - 1) / 2;
        let mut criteria = Vec::new();
        let mut ranges = Vec::new();
        for case_index in 1..=case_count {
            let criterion = self.evaluate_node_in_context(&args[case_index * 2], cell);
            // NB: criterion might be an error. That's ok
            criteria.push(criterion);
            ranges.push(self.criteria_area(&args[case_index * 2 - 1], cell)?);
        }
        Ok((sum_range, ranges, criteria))
    }

    // One result of `total` per criterion, over areas that are found once.
    fn ifs_per_criteria(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        total: fn(&mut Self, &IfsAreas, &[CalcResult], bool, CellReferenceIndex) -> CalcResult,
    ) -> CalcResult {
        self.ifs_with_sizes(args, cell, Sizes::MustMatch, total)
    }

    fn ifs_with_sizes(
        &mut self,
        args: &[Node],
        cell: CellReferenceIndex,
        sizes: Sizes,
        total: fn(&mut Self, &IfsAreas, &[CalcResult], bool, CellReferenceIndex) -> CalcResult,
    ) -> CalcResult {
        let (sum_range, ranges, criteria) = match self.ifs_arguments(args, cell) {
            Ok(arguments) => arguments,
            Err(error) => return error,
        };
        let areas = match self.ifs_areas(&sum_range, &ranges, sizes, cell) {
            Ok(areas) => areas,
            Err(error) => return error,
        };
        self.per_criteria(criteria, cell, |model, criteria, keep| {
            if sizes == Sizes::MustMatch && !areas.same_shape {
                return ranges_do_not_fit(cell);
            }
            total(model, &areas, criteria, keep, cell)
        })
    }

    pub(crate) fn sum_if(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.ifs_with_sizes(args, cell, Sizes::Any, Self::sum_matching)
    }

    pub(crate) fn sum_ifs(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.ifs_per_criteria(args, cell, Self::sum_matching)
    }

    // From the kept total when there is one.
    fn sum_matching(
        &mut self,
        areas: &IfsAreas,
        criteria: &[CalcResult],
        keep: bool,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let key = if keep && areas.same_shape {
            TotalKey::new(&areas.values, criteria, Some(&areas.sums))
        } else {
            None
        };
        if let Some(total) = key
            .as_ref()
            .and_then(|key| self.kept_total(key, &areas.values, Some(&areas.sums), cell))
        {
            return CalcResult::Number(total);
        }
        let misses = self.criteria_ranges.misses;
        let mut total = ExactSum::default();
        if let Err(error) = self.scan_matching(areas, criteria, |value| total.add(value)) {
            return error;
        }
        let value = total.value();
        if let Some(key) = key {
            self.keep_total(key, &areas.values, Some(&areas.sums), total, misses, cell);
        }
        CalcResult::Number(value)
    }

    // Applies `apply` to every numeric cell of the sum area whose parallel cell in each
    // criteria area meets its criterion.
    fn scan_matching(
        &mut self,
        areas: &IfsAreas,
        criteria: &[CalcResult],
        apply: impl FnMut(f64),
    ) -> Result<(), CalcResult> {
        let fn_criteria: Vec<Criterion<'_>> = criteria
            .iter()
            .map(|criterion| {
                build_criteria(criterion, self.locale, self.workbook.settings.date_system)
            })
            .collect();
        self.scan_ifs(&areas.sums, &areas.values, criteria, &fn_criteria, apply)
    }

    // SUMIF adds as many cells as its criteria range has, from the first of the range to add:
    // `SUMIF(A1:A3,2,B1)` reads B1:B3, as in Excel.
    pub(crate) fn in_shape_of(&mut self, sum_range: &Range, criteria_range: &Range) -> Range {
        let left = sum_range.left;
        let rows = criteria_range.right.row - criteria_range.left.row;
        let columns = criteria_range.right.column - criteria_range.left.column;
        let mut right = CellReferenceIndex {
            sheet: left.sheet,
            row: left.row.saturating_add(rows).min(LAST_ROW),
            column: left.column.saturating_add(columns).min(LAST_COLUMN),
        };
        // Nothing to add past the used area, which a spill may still enlarge.
        if right.row == LAST_ROW || right.column == LAST_COLUMN {
            self.spill_reads.record(left, right);
            if let Ok(worksheet) = self.workbook.worksheet(left.sheet) {
                let used = worksheet.dimension();
                right.row = right.row.min(used.max_row).max(left.row);
                right.column = right.column.min(used.max_column).max(left.column);
            }
        }
        Range { left, right }
    }

    // The sum area and the criteria areas, all in the shape of the range to add.
    fn ifs_areas(
        &mut self,
        sum_range: &Range,
        ranges: &[Range],
        sizes: Sizes,
        cell: CellReferenceIndex,
    ) -> Result<IfsAreas, CalcResult> {
        let mut same_shape = same_shape(std::iter::once(sum_range).chain(ranges));
        let resized;
        let sum_range = match ranges.first() {
            Some(criteria_range) if sizes == Sizes::Any && !same_shape => {
                resized = self.in_shape_of(sum_range, criteria_range);
                // Also when it is cut to the used area: the rest of the criteria is not read.
                same_shape = true;
                &resized
            }
            _ => sum_range,
        };
        let left_row = sum_range.left.row;
        let left_column = sum_range.left.column;
        let mut right_row = sum_range.right.row;
        let mut right_column = sum_range.right.column;

        if left_row == 1 && right_row == LAST_ROW {
            right_row = match self.last_used_row(sum_range.left.sheet) {
                Ok(row) => row,
                Err(_) => {
                    return Err(CalcResult::new_error(
                        Error::ERROR,
                        cell,
                        format!("Invalid worksheet index: '{}'", sum_range.left.sheet),
                    ));
                }
            };
        }
        if left_column == 1 && right_column == LAST_COLUMN {
            right_column = match self.workbook.worksheet(sum_range.left.sheet) {
                Ok(s) => s.dimension().max_column,
                Err(_) => {
                    return Err(CalcResult::new_error(
                        Error::ERROR,
                        cell,
                        format!("Invalid worksheet index: '{}'", sum_range.left.sheet),
                    ));
                }
            };
        }

        let height = right_row - left_row + 1;
        let width = right_column - left_column + 1;
        let sums = self.area_values(sum_range.left.sheet, left_row, left_column, height, width);
        let values: Vec<AreaValues> = ranges
            .iter()
            .map(|range| {
                self.area_values(
                    range.left.sheet,
                    range.left.row,
                    range.left.column,
                    height,
                    width,
                )
            })
            .collect();
        Ok(IfsAreas {
            sums,
            values,
            same_shape,
        })
    }

    // Whether the cells at an offset of the criteria areas meet their criteria, read in
    // order up to the first that does not.
    fn criteria_hold(
        &mut self,
        values: &[AreaValues],
        fn_criteria: &[Criterion<'_>],
        row_offset: i32,
        column_offset: i32,
    ) -> bool {
        values
            .iter()
            .zip(fn_criteria)
            .all(|(values, fn_criterion)| {
                fn_criterion(&self.area_value(values, row_offset, column_offset))
            })
    }

    fn apply_sum<F>(
        &mut self,
        sums: &AreaValues,
        row_offset: i32,
        column_offset: i32,
        apply: &mut F,
    ) -> Result<(), CalcResult>
    where
        F: FnMut(f64),
    {
        match self.area_value(sums, row_offset, column_offset) {
            Cow::Borrowed(CalcResult::Number(n)) => apply(*n),
            Cow::Owned(CalcResult::Number(n)) => apply(n),
            v if v.is_error() => return Err(v.into_owned()),
            _ => {}
        }
        Ok(())
    }

    // When an index tells the cells the first criterion can match, only those are visited:
    // a full read fails every other cell on that criterion before reading anything else.
    fn scan_ifs<F>(
        &mut self,
        sums: &AreaValues,
        values: &[AreaValues],
        criteria: &[CalcResult],
        fn_criteria: &[Criterion<'_>],
        mut apply: F,
    ) -> Result<(), CalcResult>
    where
        F: FnMut(f64),
    {
        let (_, _, _, height, width) = sums.area;
        let indexed = match (values.first(), criteria.first()) {
            (Some(first), Some(criterion)) => self.criterion_cells(first, criterion),
            _ => None,
        };
        match indexed {
            Some((index, keys)) => {
                for &(row_offset, column_offset) in index.cells(&keys).iter() {
                    if self.criteria_hold(values, fn_criteria, row_offset, column_offset) {
                        self.apply_sum(sums, row_offset, column_offset, &mut apply)?;
                    }
                }
            }
            None => {
                for row_offset in 0..height {
                    for column_offset in 0..width {
                        if self.criteria_hold(values, fn_criteria, row_offset, column_offset) {
                            self.apply_sum(sums, row_offset, column_offset, &mut apply)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn fn_averageifs(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.ifs_per_criteria(args, cell, Self::average_matching)
    }

    fn average_matching(
        &mut self,
        areas: &IfsAreas,
        criteria: &[CalcResult],
        _keep: bool,
        cell: CellReferenceIndex,
    ) -> CalcResult {
        let mut total = 0.0;
        let mut count = 0.0;

        let average = |value: f64| {
            total += value;
            count += 1.0;
        };
        if let Err(e) = self.scan_matching(areas, criteria, average) {
            return e;
        }

        if count == 0.0 {
            return CalcResult::Error {
                error: Error::DIV,
                origin: cell,
                message: "division by 0".to_string(),
            };
        }
        CalcResult::Number(total / count)
    }

    pub(crate) fn fn_minifs(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.ifs_per_criteria(args, cell, Self::min_matching)
    }

    fn min_matching(
        &mut self,
        areas: &IfsAreas,
        criteria: &[CalcResult],
        _keep: bool,
        _cell: CellReferenceIndex,
    ) -> CalcResult {
        let mut min = f64::INFINITY;
        let apply_min = |value: f64| min = value.min(min);
        if let Err(e) = self.scan_matching(areas, criteria, apply_min) {
            return e;
        }

        if min.is_infinite() {
            min = 0.0;
        }
        CalcResult::Number(min)
    }

    pub(crate) fn fn_maxifs(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        self.ifs_per_criteria(args, cell, Self::max_matching)
    }

    fn max_matching(
        &mut self,
        areas: &IfsAreas,
        criteria: &[CalcResult],
        _keep: bool,
        _cell: CellReferenceIndex,
    ) -> CalcResult {
        let mut max = -f64::INFINITY;
        let apply_max = |value: f64| max = value.max(max);
        if let Err(e) = self.scan_matching(areas, criteria, apply_max) {
            return e;
        }

        if max.is_infinite() {
            max = 0.0;
        }
        CalcResult::Number(max)
    }
}

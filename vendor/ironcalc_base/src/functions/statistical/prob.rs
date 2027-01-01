use crate::array_room::reference_size;
use crate::expressions::types::CellReferenceIndex;
use crate::{
    calc_result::CalcResult, expressions::parser::Node, expressions::token::Error, model::Model,
};

/// The numbers of an argument, each with its position among all its cells.
struct PlacedNumbers {
    numbers: Vec<(u64, f64)>,
    size: u64,
}

impl PlacedNumbers {
    /// The numbers in the same position of both arguments.
    fn pairs(&self, other: &PlacedNumbers) -> Vec<(f64, f64)> {
        let mut others = other.numbers.iter().peekable();
        let mut pairs = Vec::new();
        for (position, number) in &self.numbers {
            while others.next_if(|(other, _)| other < position).is_some() {}
            if let Some((_, other)) = others.next_if(|(other, _)| other == position) {
                pairs.push((*number, *other));
            }
        }
        pairs
    }
}

impl<'a> Model<'a> {
    // PROB(x_range, prob_range, lower_limit, [upper_limit])
    // Returns the probability that values in x_range fall between lower_limit and upper_limit.
    pub(crate) fn fn_prob(&mut self, args: &[Node], cell: CellReferenceIndex) -> CalcResult {
        if !(3..=4).contains(&args.len()) {
            return CalcResult::new_args_number_error(cell);
        }

        let x_vals = match self.placed_numbers(&args[0], cell) {
            Ok(v) => v,
            Err(e) => return e,
        };

        let prob_vals = match self.placed_numbers(&args[1], cell) {
            Ok(v) => v,
            Err(e) => return e,
        };

        if x_vals.size != prob_vals.size {
            return CalcResult::new_error(
                Error::NA,
                cell,
                "PROB: x_range and prob_range must have the same size".to_string(),
            );
        }

        // Excel leaves out a pair with a blank or a text on either side.
        let pairs = x_vals.pairs(&prob_vals);
        if pairs.is_empty() {
            return CalcResult::new_error(Error::DIV, cell, "PROB: empty ranges".to_string());
        }

        // Validate probabilities: each in (0, 1] (sum must = 1)
        let prob_sum: f64 = pairs.iter().map(|(_, p)| p).sum();
        for &(_, p) in &pairs {
            if !(0.0..=1.0).contains(&p) {
                return CalcResult::new_error(
                    Error::NUM,
                    cell,
                    "PROB: all probabilities must be between 0 and 1".to_string(),
                );
            }
        }
        // Allow a small tolerance for floating-point imprecision
        if (prob_sum - 1.0).abs() > 1e-14 {
            return CalcResult::new_error(
                Error::NUM,
                cell,
                "PROB: probabilities must sum to 1".to_string(),
            );
        }

        let lower = match self.get_number(&args[2], cell) {
            Ok(v) => v,
            Err(e) => return e,
        };

        let upper = if args.len() == 4 {
            match self.get_number(&args[3], cell) {
                Ok(v) => v,
                Err(e) => return e,
            }
        } else {
            lower
        };

        if lower > upper {
            return CalcResult::Number(0.0);
        }

        let result = pairs
            .iter()
            .filter(|(x, _)| *x >= lower && *x <= upper)
            .map(|(_, p)| p)
            .sum();

        CalcResult::Number(result)
    }

    fn placed_numbers(
        &mut self,
        arg: &Node,
        cell: CellReferenceIndex,
    ) -> Result<PlacedNumbers, CalcResult> {
        match self.evaluate_node_in_context(arg, cell) {
            CalcResult::Range { left, right } => {
                let (rows, columns) = reference_size(left, right);
                let columns = columns as u64;
                let mut numbers = Vec::new();
                self.visit_numbers(left, right, cell, |reference, number| {
                    let row = (reference.row - left.row) as u64;
                    let column = (reference.column - left.column) as u64;
                    numbers.push((row * columns + column, number));
                })?;
                self.room_for::<(u64, f64)>(1, numbers.len(), cell)?;
                Ok(PlacedNumbers {
                    numbers,
                    size: rows as u64 * columns,
                })
            }
            CalcResult::Array(array) => match self.values_from_array(array) {
                Ok(values) => Ok(PlacedNumbers {
                    size: values.len() as u64,
                    numbers: (0..)
                        .zip(values)
                        .filter_map(|(position, value)| Some((position, value?)))
                        .collect(),
                }),
                Err(error) => Err(CalcResult::new_error(
                    Error::VALUE,
                    cell,
                    format!("{error:?}"),
                )),
            },
            CalcResult::Number(number) => Ok(PlacedNumbers {
                numbers: vec![(0, number)],
                size: 1,
            }),
            error @ CalcResult::Error { .. } => Err(error),
            _ => Err(CalcResult::new_error(
                Error::VALUE,
                cell,
                "Expected numeric range".to_string(),
            )),
        }
    }

    pub(crate) fn collect_numeric_flat(
        &mut self,
        arg: &Node,
        cell: CellReferenceIndex,
    ) -> Result<Vec<f64>, CalcResult> {
        let placed = self.placed_numbers(arg, cell)?;
        Ok(placed
            .numbers
            .into_iter()
            .map(|(_, number)| number)
            .collect())
    }
}

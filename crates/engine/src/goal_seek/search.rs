use crate::error::EngineError;

pub const MAX_ITERATIONS: u32 = 100;
// Excel's Maximum change: an absolute distance from the target, never relative to it.
pub const TOLERANCE: f64 = 0.001;
// A trial value past this means the search ran away, not that it is close.
const RUNAWAY: f64 = 1e100;
// Inside a bracket every third step is a bisection, so the bracket at least halves that often.
const SECANT_STEPS_IN_A_ROW: u32 = 2;
// A secant step never reaches farther than this many times the distance of the step before.
const LONGEST_JUMP: f64 = 100.0;
const FIRST_STEP_RATIO: f64 = 0.01;
const FIRST_STEP_FLOOR: f64 = 0.001;

#[derive(Clone, Copy, Debug)]
struct Point {
    input: f64,
    // The Set cell's value minus the target.
    miss: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Landing {
    pub(crate) input: f64,
    pub(crate) found: bool,
    pub(crate) iterations: u32,
}

struct Run {
    start: f64,
    step: f64,
    best: Point,
    last: Point,
    previous: Option<Point>,
    // The latest points that fell below and above the target. Once both exist a root lies
    // between them.
    below: Option<Point>,
    above: Option<Point>,
    secant_steps: u32,
    // A trial value the Set cell could not turn into a number (text or an error).
    rejected: Option<f64>,
    widenings: u32,
}

impl Run {
    fn new(start: f64, first: Point) -> Run {
        let mut run = Run {
            start,
            step: (start.abs() * FIRST_STEP_RATIO).max(FIRST_STEP_FLOOR),
            best: first,
            last: first,
            previous: None,
            below: None,
            above: None,
            secant_steps: 0,
            rejected: None,
            widenings: 0,
        };
        run.remember_side(first);
        run
    }

    fn remember_side(&mut self, point: Point) {
        if point.miss < 0.0 {
            self.below = Some(point);
        } else {
            self.above = Some(point);
        }
    }

    fn accept(&mut self, point: Point) {
        self.rejected = None;
        if point.miss.abs() < self.best.miss.abs() {
            self.best = point;
        }
        self.remember_side(point);
        self.previous = Some(self.last);
        self.last = point;
    }

    fn next_input(&mut self) -> Option<f64> {
        let candidate = if let Some(rejected) = self.rejected {
            (rejected + self.best.input) / 2.0
        } else if let (Some(below), Some(above)) = (self.below, self.above) {
            self.inside(below.input, above.input)
        } else {
            self.outside()
        };
        let moves = candidate != self.last.input && candidate != self.best.input;
        (candidate.is_finite() && candidate.abs() <= RUNAWAY && moves).then_some(candidate)
    }

    fn secant(&self) -> Option<f64> {
        let previous = self.previous?;
        let slope = (self.last.miss - previous.miss) / (self.last.input - previous.input);
        if slope.is_finite() && slope != 0.0 {
            Some(self.last.input - self.last.miss / slope)
        } else {
            None
        }
    }

    fn inside(&mut self, one: f64, other: f64) -> f64 {
        let (low, high) = (one.min(other), one.max(other));
        let middle = low + (high - low) / 2.0;
        if self.secant_steps >= SECANT_STEPS_IN_A_ROW {
            self.secant_steps = 0;
            return middle;
        }
        match self.secant() {
            Some(input) if input > low && input < high => {
                self.secant_steps += 1;
                input
            }
            _ => {
                self.secant_steps = 0;
                middle
            }
        }
    }

    fn outside(&mut self) -> f64 {
        let (Some(previous), Some(input)) = (self.previous, self.secant()) else {
            return self.widen();
        };
        let reach = LONGEST_JUMP * (self.last.input - previous.input).abs();
        input.clamp(self.last.input - reach, self.last.input + reach)
    }

    // Steps out from the starting value, on one side and then the other, doubling after each
    // pair, for a value or a slope the secant cannot use.
    fn widen(&mut self) -> f64 {
        self.widenings += 1;
        let size =
            self.step * 2f64.powi(i32::try_from((self.widenings - 1) / 2).unwrap_or(i32::MAX));
        let side = if self.widenings % 2 == 1 { 1.0 } else { -1.0 };
        self.start + side * size
    }
}

// Looks for the input that brings `value_at` to `target`: a secant search that falls back
// to bisection once the target lies between two trial values. `value_at` gives `None` for a
// result that is not a number. Stops within `TOLERANCE` of the target, after
// `MAX_ITERATIONS` trial values, or when no new trial value is left to try.
pub(crate) fn search(
    start: f64,
    target: f64,
    mut value_at: impl FnMut(f64) -> Result<Option<f64>, EngineError>,
    cancelled: impl Fn() -> bool,
) -> Result<Landing, EngineError> {
    let Some(value) = value_at(start)? else {
        return Ok(Landing {
            input: start,
            found: false,
            iterations: 0,
        });
    };
    let mut run = Run::new(
        start,
        Point {
            input: start,
            miss: value - target,
        },
    );
    let mut iterations = 0;
    while run.best.miss.abs() > TOLERANCE && iterations < MAX_ITERATIONS {
        if cancelled() {
            return Err(EngineError::Cancelled);
        }
        let Some(input) = run.next_input() else {
            break;
        };
        iterations += 1;
        match value_at(input)? {
            Some(value) => run.accept(Point {
                input,
                miss: value - target,
            }),
            None => run.rejected = Some(input),
        }
    }
    Ok(Landing {
        input: run.best.input,
        found: run.best.miss.abs() <= TOLERANCE,
        iterations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solve(
        start: f64,
        target: f64,
        function: impl Fn(f64) -> Option<f64>,
    ) -> (Landing, Vec<f64>) {
        let mut tried = Vec::new();
        let landing = search(
            start,
            target,
            |input| {
                tried.push(input);
                Ok(function(input))
            },
            || false,
        )
        .unwrap();
        (landing, tried)
    }

    fn payment(rate: f64) -> f64 {
        let monthly = rate / 12.0;
        -20_000.0 * monthly / (1.0 - (1.0 + monthly).powi(-60))
    }

    #[test]
    fn a_start_already_on_target_tries_nothing() {
        let (landing, tried) = solve(3.0, 11.0, |x| Some(3.0 * x + 2.0));
        assert_eq!(
            landing,
            Landing {
                input: 3.0,
                found: true,
                iterations: 0
            }
        );
        assert_eq!(tried, [3.0]);
    }

    #[test]
    fn a_line_is_solved_in_a_few_secant_steps() {
        let (landing, _) = solve(0.0, 11.0, |x| Some(3.0 * x + 2.0));
        assert!(landing.found);
        assert!(landing.iterations <= 3, "{landing:?}");
        assert!((landing.input - 3.0).abs() < 1e-6);
    }

    #[test]
    fn the_loan_payment_rate_matches_excel_within_its_tolerance() {
        let (landing, _) = solve(0.06, -400.0, |rate| Some(payment(rate)));
        assert!(landing.found);
        assert!((payment(landing.input) + 400.0).abs() <= TOLERANCE);
        assert!((landing.input - 0.0742).abs() < 0.001, "{landing:?}");
        assert!(
            (landing.input - 0.074_200_957_9).abs() < 2e-6,
            "{landing:?}"
        );
    }

    #[test]
    fn a_curve_with_a_root_is_found_from_either_side() {
        for start in [1.0, 5.0, -3.0, 0.0] {
            let (landing, _) = solve(start, 2.0, |x| Some(x * x * x - x));
            assert!(landing.found, "start {start}: {landing:?}");
            let input = landing.input;
            assert!((input * input * input - input - 2.0).abs() <= TOLERANCE);
        }
    }

    #[test]
    fn a_flat_stretch_is_stepped_out_of() {
        let (landing, _) = solve(0.0, 1.0, |x| Some(if x < 5.0 { 0.0 } else { x - 4.0 }));
        assert!(landing.found, "{landing:?}");
    }

    #[test]
    fn a_jump_across_the_target_ends_within_the_limit_without_a_solution() {
        let (landing, _) = solve(0.5, 0.5, |x| Some(if x < 0.3 { 0.0 } else { 1.0 }));
        assert!(!landing.found);
        assert!(landing.iterations <= MAX_ITERATIONS);
    }

    #[test]
    fn a_triple_root_is_found_from_far_away() {
        let (landing, _) = solve(10.0, 0.0, |x| Some((x - 0.37).powi(3) * 1e6));
        assert!(landing.found, "{landing:?}");
    }

    #[test]
    fn a_target_the_formula_never_reaches_stops_at_the_limit_on_the_closest_input() {
        let (landing, tried) = solve(3.0, -1.0, |x| Some(x * x + 1.0));
        assert!(!landing.found);
        assert!(landing.iterations <= MAX_ITERATIONS);
        assert!(tried.len() as u32 <= MAX_ITERATIONS + 1);
        assert!(landing.input.abs() < 3.0, "{landing:?}");
    }

    #[test]
    fn a_result_that_is_not_a_number_at_the_start_ends_at_once() {
        let (landing, tried) = solve(1.0, 5.0, |_| None);
        assert_eq!(
            landing,
            Landing {
                input: 1.0,
                found: false,
                iterations: 0
            }
        );
        assert_eq!(tried, [1.0]);
    }

    #[test]
    fn a_trial_value_the_formula_cannot_take_is_retreated_from() {
        let (landing, _) = solve(1.0, 30.0, |x| (x > 0.0).then(|| x.sqrt() * 10.0));
        assert!(landing.found, "{landing:?}");
        assert!((landing.input - 9.0).abs() < 1e-3);
    }

    #[test]
    fn a_runaway_search_stops_instead_of_writing_absurd_values() {
        let (landing, tried) = solve(1.0, 1e300, Some);
        assert!(!landing.found);
        assert!(tried.iter().all(|input| input.abs() <= RUNAWAY));
    }

    #[test]
    fn a_cancelled_search_reports_it() {
        let result = search(0.0, 5.0, |x| Ok(Some(x)), || true);
        assert!(matches!(result, Err(EngineError::Cancelled)));
    }

    #[test]
    fn an_engine_failure_ends_the_search_with_its_error() {
        let result = search(
            0.0,
            5.0,
            |_| Err(EngineError::Rejected("recalculation failed".to_string())),
            || false,
        );
        assert!(matches!(result, Err(EngineError::Rejected(_))));
    }
}

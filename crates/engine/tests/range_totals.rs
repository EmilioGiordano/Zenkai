// SUM, AVERAGE, MIN, MAX, COUNT and COUNTA over a long range keep what they read and share it
// with other formulas. Each one is compared, bit by bit, with the same function over the same
// cells split into arguments too short to be kept, which reads every cell in the same order.
#![allow(clippy::unwrap_used)]

use std::io::Write;

use ironcalc::base::cell::CellValue;
use ironcalc::base::{Recalculation, UserModel};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

const DATA_ROWS: i32 = 1400;
// Holds the values the formulas of column A read, so an edit reaches A through them.
const INPUT_COLUMN: i32 = 3;
const INPUT_ROWS: i32 = 8;
const PAIR_ROWS: i32 = 40;
const LONG_COLUMN: i32 = 4;
const SPLIT_COLUMN: i32 = 5;
const RUNNING_COLUMN: i32 = 6;
const SPLIT_RUNNING_COLUMN: i32 = 7;
const RUNNING_ROWS: std::ops::RangeInclusive<i32> = 990..=1090;
// The longest range split over two columns stays under the 1024 cells a total is kept from.
const PART_ROWS: i32 = 500;

#[derive(Clone, Debug)]
struct Pair {
    function: &'static str,
    before: &'static str,
    after: &'static str,
    columns: (&'static str, &'static str),
    // None is a whole column.
    rows: Option<(i32, i32)>,
}

impl Pair {
    fn long(&self) -> String {
        let (first, last) = self.columns;
        let range = match self.rows {
            Some((top, bottom)) => format!("{first}{top}:{last}{bottom}"),
            None => format!("{first}:{last}"),
        };
        format!("={}({}{range}{})", self.function, self.before, self.after)
    }

    fn split(&self) -> String {
        let (first, last) = self.columns;
        let (top, bottom) = self.rows.unwrap_or((1, DATA_ROWS + 10));
        let parts = split_rows(first, last, top, bottom);
        format!("={}({}{parts}{})", self.function, self.before, self.after)
    }
}

fn split_rows(first: &str, last: &str, top: i32, bottom: i32) -> String {
    let parts: Vec<String> = (top..=bottom)
        .step_by(PART_ROWS as usize)
        .map(|row| {
            let end = (row + PART_ROWS - 1).min(bottom);
            format!("{first}{row}:{last}{end}")
        })
        .collect();
    parts.join(",")
}

fn pair() -> impl Strategy<Value = Pair> {
    let rows = prop_oneof![
        6 => (
            prop::sample::select(vec![1, 2, 7]),
            prop::sample::select(vec![1100, 1101, 1250, 1400, 1405]),
        )
            .prop_map(Some),
        1 => Just(None),
    ];
    (
        prop::sample::select(vec!["SUM", "AVERAGE", "MIN", "MAX", "COUNT", "COUNTA"]),
        prop::sample::select(vec!["", "", "", "C3,", "0,", "-5,"]),
        prop::sample::select(vec!["", "", ",C4"]),
        prop::sample::select(vec![("A", "A"), ("B", "B"), ("A", "B")]),
        rows,
    )
        .prop_map(|(function, before, after, columns, rows)| Pair {
            function,
            before,
            after,
            columns,
            rows,
        })
}

// Decimals whose sums round differently in different orders.
fn number() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => (-9i32..10).prop_map(|n| n.to_string()),
        6 => (-9999i32..9999, 1i32..999).prop_map(|(n, d)| format!("{n}.{d:03}")),
        1 => prop::sample::select(vec!["1E15", "-1E15", "1E-12", "0", "-0"]).prop_map(str::to_string),
    ]
}

fn data() -> impl Strategy<Value = String> {
    prop_oneof![
        12 => number(),
        2 => (1..=INPUT_ROWS).prop_map(|row| format!("=C{row}*0.1")),
        1 => prop::sample::select(vec!["x", "TRUE", "", "=\"\""]).prop_map(str::to_string),
    ]
}

#[derive(Clone, Debug)]
struct Edit {
    row: i32,
    column: i32,
    value: String,
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        3 => (1..=DATA_ROWS, 1..=2, data())
            .prop_map(|(row, column, value)| Edit { row, column, value }),
        1 => (1..=DATA_ROWS, 1..=2)
            .prop_map(|(row, column)| Edit { row, column, value: "=1/0".to_string() }),
        2 => (1..=INPUT_ROWS, number())
            .prop_map(|(row, value)| Edit { row, column: INPUT_COLUMN, value }),
        // How many rows the spill under the data takes, which whole columns read.
        1 => (0..5i32).prop_map(|rows| Edit {
            row: INPUT_ROWS + 1,
            column: INPUT_COLUMN,
            value: rows.to_string(),
        }),
    ]
}

fn workbook(columns: &[Vec<String>; 2], pairs: &[Pair]) -> UserModel<'static> {
    let mut model = UserModel::new_empty("book", "en", "UTC", "en").unwrap();
    model.pause_evaluation();
    let mut set = |row, column, value: &str| model.set_user_input(0, row, column, value).unwrap();
    for (column, values) in (1..).zip(columns) {
        for (row, value) in (1..).zip(values) {
            set(row, column, value);
        }
    }
    for row in 1..=INPUT_ROWS {
        set(row, INPUT_COLUMN, &format!("{row}.7"));
    }
    set(INPUT_ROWS + 1, INPUT_COLUMN, "3");
    let spill = format!("=SEQUENCE(C{})", INPUT_ROWS + 1);
    set(DATA_ROWS + 1, 1, &spill);
    for (row, pair) in (1..).zip(pairs) {
        set(row, LONG_COLUMN, &pair.long());
        set(row, SPLIT_COLUMN, &pair.split());
    }
    for row in RUNNING_ROWS {
        set(row, RUNNING_COLUMN, &format!("=SUM($A$1:B{row})"));
        let split = format!("=SUM({})", split_rows("$A", "B", 1, row));
        set(row, SPLIT_RUNNING_COLUMN, &split);
    }
    model.resume_evaluation();
    model.evaluate();
    model
}

// The bits of a number, so 0 and -0 differ and no tolerance hides a different order.
fn exact(model: &UserModel, row: i32, column: i32) -> String {
    match model
        .get_model()
        .get_cell_value_by_index(0, row, column)
        .unwrap()
    {
        CellValue::Number(number) => format!("{number} ({:x})", number.to_bits()),
        other => format!("{other:?}"),
    }
}

fn different_pairs(model: &UserModel, pairs: &[Pair]) -> Vec<String> {
    let pairs = (1..)
        .zip(pairs)
        .map(|(row, pair)| (row, LONG_COLUMN, SPLIT_COLUMN, pair.long()));
    let running = RUNNING_ROWS.map(|row| {
        let formula = format!("running sum to {row}");
        (row, RUNNING_COLUMN, SPLIT_RUNNING_COLUMN, formula)
    });
    pairs
        .chain(running)
        .filter_map(|(row, long, split, formula)| {
            let (long, split) = (exact(model, row, long), exact(model, row, split));
            (long != split).then(|| format!("{formula}: {long}, cell by cell {split}"))
        })
        .collect()
}

#[test]
fn aggregates_over_long_ranges_match_reading_every_cell() {
    let config = Config {
        cases: 12,
        max_shrink_iters: 200,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    let incremental = std::cell::Cell::new(0u32);
    let full = std::cell::Cell::new(0u32);
    let numbers = std::cell::Cell::new(0u32);
    let column = || prop::collection::vec(data(), DATA_ROWS as usize);
    let cases = (
        [column(), column()],
        prop::collection::vec(pair(), PAIR_ROWS as usize),
        prop::collection::vec(edit(), 1..8),
    );
    let result = runner.run(&cases, |(columns, pairs, edits)| {
        let mut model = workbook(&columns, &pairs);
        prop_assert_eq!(different_pairs(&model, &pairs), Vec::<String>::new());
        for edit in &edits {
            model
                .set_user_input(0, edit.row, edit.column, &edit.value)
                .unwrap();
            let kind = match model.get_model().last_recalculation() {
                Recalculation::Incremental => &incremental,
                _ => &full,
            };
            kind.set(kind.get() + 1);
            let different = different_pairs(&model, &pairs);
            prop_assert_eq!(different, Vec::<String>::new(), "after {:?}", edit);
            let shown = (1..=PAIR_ROWS)
                .filter(|row| {
                    let value = model
                        .get_model()
                        .get_cell_value_by_index(0, *row, LONG_COLUMN);
                    matches!(value, Ok(CellValue::Number(_)))
                })
                .count();
            numbers.set(numbers.get() + u32::try_from(shown).unwrap());
        }
        Ok(())
    });
    if let Err(failure) = result {
        panic!("{failure}");
    }
    writeln!(
        std::io::stderr(),
        "{} incremental and {} full evaluations; {} of {} results were numbers",
        incremental.get(),
        full.get(),
        numbers.get(),
        (incremental.get() + full.get()) * u32::try_from(PAIR_ROWS).unwrap()
    )
    .unwrap();
    assert!(incremental.get() > 0 && full.get() > 0);
}

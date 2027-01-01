#![allow(clippy::unwrap_used)]

use std::cmp::Ordering;

use crate::calc_result::CalcResult;
use crate::cf_types::CfRuleInput;
use crate::expressions::types::CellReferenceIndex;
use crate::functions::util::{compare_lookup_values, compare_neighbours, from_wildcard_to_regex};
use crate::test::util::{cells_passed_by, cells_read_by, new_empty_model};
use crate::types::{Cell, Color, Dxf, Fill};
use crate::{Model, Recalculation, UserModel};

struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % bound
    }

    fn row(&mut self, rows: i32) -> i32 {
        self.below(rows as usize) as i32 + 1
    }

    fn pick<'a>(&mut self, values: &[&'a str]) -> &'a str {
        values[self.below(values.len())]
    }
}

// The search as it was when it read the whole range into a list first, kept here to compare with.
mod whole {
    use super::*;

    // The cells past `read` are blank.
    pub(super) struct List {
        pub(super) read: Vec<CalcResult>,
        pub(super) length: usize,
    }

    #[derive(Clone, Copy, PartialEq)]
    pub(super) enum Found {
        At(usize),
        Nothing,
        Refused,
    }

    impl From<Option<usize>> for Found {
        fn from(found: Option<usize>) -> Found {
            found.map_or(Found::Nothing, Found::At)
        }
    }

    impl List {
        fn get(&self, index: usize) -> &CalcResult {
            self.read.get(index).unwrap_or(&CalcResult::EmptyCell)
        }

        fn find(&self, from_last: bool, matches: impl Fn(&CalcResult) -> bool) -> Option<usize> {
            self.indexes(from_last)
                .into_iter()
                .find(|index| matches(self.get(*index)))
        }

        // In the order of the search. The blank cells past `read` are all alike, so the first one
        // reached stands for them.
        fn indexes(&self, from_last: bool) -> Vec<usize> {
            let mut indexes: Vec<usize> = (0..self.read.len()).collect();
            if self.read.len() < self.length {
                indexes.push(if from_last {
                    self.length - 1
                } else {
                    self.read.len()
                });
            }
            if from_last {
                indexes.reverse();
            }
            indexes
        }

        // The cells of a whole column or row up to the last one used.
        fn cut(&self) -> usize {
            self.length.min(self.read.len())
        }
    }

    fn equals(value: &CalcResult, cell: &CalcResult) -> bool {
        match (value, cell) {
            (CalcResult::Number(value), CalcResult::Number(cell)) => value == cell,
            (CalcResult::String(value), CalcResult::String(cell)) => {
                value.to_lowercase() == cell.to_lowercase()
            }
            (CalcResult::Boolean(value), CalcResult::Boolean(cell)) => value == cell,
            (CalcResult::EmptyCell, CalcResult::EmptyCell) => true,
            _ => false,
        }
    }

    fn exact(value: &CalcResult, list: &List, from_last: bool) -> Option<usize> {
        list.find(from_last, |cell| equals(value, cell))
    }

    fn with_wildcards(value: &CalcResult, list: &List, from_last: bool) -> Option<usize> {
        let CalcResult::String(text) = value else {
            return exact(value, list, from_last);
        };
        let regex = from_wildcard_to_regex(&text.to_lowercase(), true).unwrap();
        list.find(
            from_last,
            |cell| matches!(cell, CalcResult::String(text) if regex.is_match(&text.to_lowercase())),
        )
    }

    // Passes over the values of another type than the one looked up.
    fn sorted(value: &CalcResult, list: &List, descends: bool) -> Option<usize> {
        let zero = CalcResult::Number(0.0);
        let value = match value {
            CalcResult::EmptyCell | CalcResult::EmptyArg => &zero,
            _ => value,
        };
        let is_comparable = |index: &usize| {
            std::mem::discriminant(list.get(*index)) == std::mem::discriminant(value)
        };
        let comparable: Vec<usize> = (0..list.read.len()).filter(is_comparable).collect();
        let (mut found, mut first_equal) = (None, None);
        let (mut l, mut r) = (0_usize, list.length);
        while l < r {
            let m = (l + r) / 2;
            let Some(probed) = comparable
                .iter()
                .copied()
                .find(|index| (m..r).contains(index))
            else {
                r = m;
                continue;
            };
            let order = compare_lookup_values(list.get(probed), value);
            if descends && order == 0 {
                first_equal = Some(probed);
            }
            if (descends && order > 0) || (!descends && order <= 0) {
                found = Some(probed);
                l = probed + 1;
            } else {
                r = m;
            }
        }
        first_equal.or(found)
    }

    // MATCH with 1, and VLOOKUP, HLOOKUP and LOOKUP.
    pub(super) fn ascending(value: &CalcResult, list: &List) -> Found {
        sorted(value, list, false).into()
    }

    pub(super) fn descending(value: &CalcResult, list: &List) -> Found {
        sorted(value, list, true).into()
    }

    // MATCH with 0, and VLOOKUP and HLOOKUP with FALSE.
    pub(super) fn first_equal(value: &CalcResult, list: &List) -> Found {
        if matches!(value, CalcResult::EmptyCell) {
            return Found::Nothing;
        }
        with_wildcards(value, list, false).into()
    }

    fn or_smaller(value: &CalcResult, list: &List, n: usize) -> Option<usize> {
        let (mut l, mut r) = (0_usize, n);
        while l < r {
            let m = (l + r) / 2;
            if list.get(m) < value {
                l = m + 1;
            } else {
                r = m;
            }
        }
        if l < n && list.get(l) == value {
            return Some(l);
        }
        l.checked_sub(1)
    }

    fn or_greater(value: &CalcResult, list: &List, n: usize) -> Option<usize> {
        let (mut l, mut r) = (0_usize, n);
        while l < r {
            let mut m = (l + r) / 2;
            match list.get(m).cmp(value) {
                Ordering::Less => l = m + 1,
                Ordering::Greater => r = m,
                Ordering::Equal => {
                    while m > 1 && list.get(m - 1) == value {
                        m -= 1;
                    }
                    return Some(m);
                }
            }
        }
        (r < n).then_some(r)
    }

    fn descending_from_the_end(
        value: &CalcResult,
        list: &List,
        n: usize,
        is_larger: bool,
    ) -> Option<usize> {
        let (mut l, mut r) = (0_usize, n);
        while l < r {
            let m = (l + r) / 2;
            let mut index = n - m - 1;
            match list.get(index).cmp(value) {
                Ordering::Less => l = m + 1,
                Ordering::Greater => r = m,
                Ordering::Equal => {
                    while index < n - 1 && list.get(index + 1) == value {
                        index += 1;
                    }
                    return Some(index);
                }
            }
        }
        if is_larger {
            (r < n).then(|| n - r - 1)
        } else {
            (l > 0).then(|| n - l)
        }
    }

    // The next smaller item for -1 and the next larger one for 1.
    fn neighbour(value: &CalcResult, list: &List, mode: i32, from_last: bool) -> Option<usize> {
        let mut nearest: Option<usize> = None;
        for index in list.indexes(from_last) {
            let order = compare_neighbours(list.get(index), value);
            if order == 0 {
                return Some(index);
            }
            let is_nearer =
                |nearest: usize| compare_neighbours(list.get(nearest), list.get(index)) == mode;
            if order == mode && nearest.is_none_or(is_nearer) {
                nearest = Some(index);
            }
        }
        nearest
    }

    // XMATCH with 3.
    pub(super) fn by_regex(value: &CalcResult, list: &List, from_last: bool) -> Found {
        let CalcResult::String(pattern) = value else {
            return Found::Nothing;
        };
        let Ok(regex) = regex::Regex::new(pattern) else {
            return Found::Refused;
        };
        list.find(from_last, |cell| match cell {
            CalcResult::String(text) => regex.is_match(text),
            CalcResult::Number(number) => regex.is_match(&number.to_string()),
            CalcResult::Boolean(boolean) => regex.is_match(&boolean.to_string()),
            _ => false,
        })
        .into()
    }

    // XLOOKUP and XMATCH.
    pub(super) fn with_modes(
        value: &CalcResult,
        list: &List,
        match_mode: i32,
        search_mode: i32,
        is_whole: bool,
    ) -> Found {
        let from_last = search_mode == -1;
        if search_mode.abs() == 1 {
            return match match_mode {
                0 => exact(value, list, from_last),
                2 => with_wildcards(value, list, from_last),
                mode => neighbour(value, list, mode, from_last),
            }
            .into();
        }
        let n = if is_whole { list.cut() } else { list.length };
        let found = match (search_mode, match_mode) {
            (2, 1) => or_greater(value, list, n),
            (2, _) => or_smaller(value, list, n),
            (_, mode) => descending_from_the_end(value, list, n, mode == 1),
        };
        match (found, match_mode) {
            (Some(_), 2) => Found::Refused,
            (Some(index), 0) if !equals(value, list.get(index)) => Found::Nothing,
            (found, _) => found.into(),
        }
    }
}

use whole::{Found, List};

// How many rows, or columns, hold data.
const FILLED: i32 = 24;

// Close to the order of a sorted column; what is left out of order is one more case.
const VALUES: [&str; 32] = [
    "-7.25",
    "-1",
    "0",
    "=0*1",
    "0.3",
    "=0.1+0.2",
    "1",
    "1",
    "2",
    "2.5",
    "3",
    "3",
    "3",
    "10",
    "=5*4",
    "1048576",
    "=\"\"",
    "'12",
    "'3",
    "a",
    "A",
    "a*b",
    "apple",
    "=\"ap\"&\"ple\"",
    "b",
    "ß",
    "SS",
    "zebra",
    "FALSE",
    "TRUE",
    "=1/0",
    "#N/A",
];

const LOOKED_UP: [&str; 14] = [
    "-100", "0.5", "4", "2000000", "'0", "a*", "?", "*", "a~*b", "ap?le", "zz", "TRUE", "", "",
];

fn put_blank(model: &mut Model, sheet: usize, row: i32, column: i32) {
    model.workbook.worksheets[sheet]
        .sheet_data
        .insert(row, column, Cell::EmptyCell { s: 0 });
}

// Sheet2 holds the data in column A and Sheet3 in row 1, with the number of each row or column
// beside it. Sheet1, evaluated first, holds what is looked up and the lookups.
fn fill_data(model: &mut Model, random: &mut Random) {
    model.new_sheet();
    model.new_sheet();
    let mut picked: Vec<usize> = (0..FILLED).map(|_| random.below(VALUES.len())).collect();
    match random.below(4) {
        0 => {}
        1 => {
            picked.sort_unstable();
            picked.reverse();
        }
        _ => picked.sort_unstable(),
    }
    let blanks = random.below(3) * 4;
    for (place, index) in (1..).zip(picked) {
        let number = place.to_string();
        model.set_user_input(1, place, 2, number.clone()).unwrap();
        model.set_user_input(2, 2, place, number).unwrap();
        if blanks > 0 && random.below(blanks) == 0 {
            if random.below(2) == 0 {
                put_blank(model, 1, place, 1);
                put_blank(model, 2, 1, place);
            }
            continue;
        }
        let value = VALUES[index].to_string();
        model.set_user_input(1, place, 1, value.clone()).unwrap();
        model.set_user_input(2, 1, place, value).unwrap();
    }
    if random.below(2) == 0 {
        put_blank(model, 1, FILLED + 6, 1);
        put_blank(model, 2, 1, FILLED + 6);
    }
}

#[derive(Clone, Copy)]
struct Range {
    is_column: bool,
    first: i32,
    last: i32,
}

impl Range {
    fn random(random: &mut Random) -> Range {
        let is_column = random.below(3) > 0;
        let end = if is_column { 1_048_576 } else { 16_384 };
        let (first, last) = match random.below(8) {
            0 | 1 => (1, end),
            2 => (random.row(FILLED), 3000),
            3 => {
                let one = random.row(FILLED);
                (one, one)
            }
            4 => (FILLED + 2, FILLED + 9),
            _ => {
                let (one, other) = (random.row(FILLED), random.row(FILLED + 8));
                (one.min(other), one.max(other))
            }
        };
        Range {
            is_column,
            first,
            last,
        }
    }

    fn is_whole(&self) -> bool {
        self.first == 1 && self.last == if self.is_column { 1_048_576 } else { 16_384 }
    }

    // Its lines from `from` to `to`: 1 the data and 2 the numbers.
    fn text(&self, from: i32, to: i32) -> String {
        let Range { first, last, .. } = *self;
        if self.is_column {
            let letter = |line| if line == 1 { "A" } else { "B" };
            format!("Sheet2!${}${first}:${}${last}", letter(from), letter(to))
        } else {
            let name = |column| crate::expressions::utils::number_to_column(column).unwrap();
            format!("Sheet3!${}${from}:${}${to}", name(first), name(last))
        }
    }

    fn list(&self, model: &mut Model) -> List {
        let sheet = if self.is_column { 1 } else { 2 };
        let used = model.workbook.worksheets[sheet as usize].dimension();
        let end = if self.is_column {
            used.max_row
        } else {
            used.max_column
        };
        let read = (self.first..=self.last.min(end))
            .map(|place| {
                let (row, column) = if self.is_column {
                    (place, 1)
                } else {
                    (1, place)
                };
                model.evaluate_cell(CellReferenceIndex { sheet, row, column })
            })
            .collect();
        List {
            read,
            length: (self.last - self.first + 1) as usize,
        }
    }

    // What the lookup shows when it returns the number beside the item found.
    fn number_at(&self, found: Found, nothing: &str) -> String {
        match found {
            Found::At(index) => {
                let place = self.first + index as i32;
                // A blank cell is a 0 as the result of a formula.
                let number = if place <= FILLED { place } else { 0 };
                number.to_string()
            }
            Found::Nothing => nothing.to_string(),
            Found::Refused => "#VALUE!".to_string(),
        }
    }
}

fn position(found: Found) -> String {
    match found {
        Found::At(index) => (index + 1).to_string(),
        Found::Nothing => "#N/A".to_string(),
        Found::Refused => "#VALUE!".to_string(),
    }
}

type Expected = Box<dyn Fn(&CalcResult, &List) -> String>;

#[derive(Default)]
struct Lookups(Vec<(String, Expected)>);

impl Lookups {
    fn add(&mut self, formula: String, expected: Expected) {
        self.0.push((formula, expected));
    }

    // Every lookup of the value in the cell `value`, and what it gives for it and the cells.
    fn of(value: &str, range: Range) -> Lookups {
        let mut lookups = Lookups::default();
        lookups.add_older(value, range);
        lookups.add_with_modes(value, range);
        lookups
    }

    fn add_older(&mut self, value: &str, range: Range) {
        let searched = range.text(1, 1);
        let numbers = range.text(2, 2);
        let table = range.text(1, 2);
        let matches: [(i32, fn(&CalcResult, &List) -> Found); 3] = [
            (1, whole::ascending),
            (0, whole::first_equal),
            (-1, whole::descending),
        ];
        for (match_type, find) in matches {
            self.add(
                format!("=MATCH({value},{searched},{match_type})"),
                Box::new(move |value: &CalcResult, list: &List| {
                    if match_type == 0 && matches!(value, CalcResult::EmptyCell) {
                        position(Found::Nothing)
                    } else {
                        position(find(value, list))
                    }
                }),
            );
        }
        let ascending = move |value: &CalcResult, list: &List| {
            range.number_at(whole::ascending(value, list), "#N/A")
        };
        let first_equal = move |value: &CalcResult, list: &List| {
            range.number_at(whole::first_equal(value, list), "#N/A")
        };
        let by_line = if range.is_column {
            "VLOOKUP"
        } else {
            "HLOOKUP"
        };
        self.add(
            format!("={by_line}({value},{table},2,TRUE)"),
            Box::new(ascending),
        );
        self.add(
            format!("={by_line}({value},{table},2,FALSE)"),
            Box::new(first_equal),
        );
        self.add(
            format!("=LOOKUP({value},{searched},{numbers})"),
            Box::new(ascending),
        );
        // LOOKUP searches the first row of a table that is wider than tall, and the first column
        // of any other.
        if range.last - range.first > 1 {
            self.add(format!("=LOOKUP({value},{table})"), Box::new(ascending));
        }
    }

    fn add_with_modes(&mut self, value: &str, range: Range) {
        let searched = range.text(1, 1);
        let numbers = range.text(2, 2);
        let is_whole = range.is_whole();
        for match_mode in [-1, 0, 1, 2] {
            for search_mode in [1, -1, 2, -2] {
                let find = move |value: &CalcResult, list: &List| {
                    whole::with_modes(value, list, match_mode, search_mode, is_whole)
                };
                let modes = format!("{match_mode},{search_mode}");
                self.add(
                    format!("=XLOOKUP({value},{searched},{numbers},\"none\",{modes})"),
                    Box::new(move |value: &CalcResult, list: &List| {
                        range.number_at(find(value, list), "none")
                    }),
                );
                // XMATCH refuses wildcards in a binary search before it searches.
                let is_refused = match_mode == 2 && search_mode.abs() == 2;
                self.add(
                    format!("=XMATCH({value},{searched},{modes})"),
                    Box::new(move |value: &CalcResult, list: &List| {
                        if is_refused {
                            position(Found::Refused)
                        } else {
                            position(find(value, list))
                        }
                    }),
                );
            }
        }
        for search_mode in [1, -1] {
            self.add(
                format!("=XMATCH({value},{searched},3,{search_mode})"),
                Box::new(move |value: &CalcResult, list: &List| {
                    position(whole::by_regex(value, list, search_mode == -1))
                }),
            );
        }
    }
}

#[test]
fn every_lookup_finds_what_a_search_of_the_whole_range_finds() {
    for seed in 0..80 {
        let mut random = Random(seed);
        let mut model = new_empty_model();
        fill_data(&mut model, &mut random);
        let mut asked = Vec::new();
        for row in 1..=5 {
            let input = if random.below(3) == 0 {
                random.pick(&LOOKED_UP)
            } else {
                random.pick(&VALUES)
            };
            if !input.is_empty() {
                model._set(&format!("A{row}"), input);
            }
            let range = Range::random(&mut random);
            let Lookups(formulas) = Lookups::of(&format!("$A${row}"), range);
            for (column, (formula, _)) in (2..).zip(&formulas) {
                model
                    .set_user_input(0, row, column, formula.clone())
                    .unwrap();
            }
            asked.push((row, range, formulas));
        }
        model.evaluate();
        for (row, range, formulas) in asked {
            let value = model.evaluate_cell(CellReferenceIndex {
                sheet: 0,
                row,
                column: 1,
            });
            let list = range.list(&mut model);
            for (column, (formula, expected)) in (2..).zip(&formulas) {
                let expected = if value.is_error() {
                    model._get_text_at(0, row, 1)
                } else {
                    expected(&value, &list)
                };
                let given = model._get_text_at(0, row, column);
                let looked_up = model._get_text_at(0, row, 1);
                assert_eq!(given, expected, "seed {seed}: {formula} for {looked_up:?}");
            }
        }
    }
}

const ROWS: i32 = 30;
const COLUMNS: i32 = 7;

// Column A is close to sorted and column B is not. Some cells read a lookup, which closes a circle
// or leaves them to be calculated when the lookup reads them, and some spill. None does when
// `is_calm`, so that its edits need no full evaluation.
fn mixed_data(random: &mut Random, is_calm: bool, row: i32, column: i32) -> String {
    let other = random.row(ROWS);
    match random.below(24) {
        0..=3 if is_calm => format!("={other}+0"),
        0 => format!("=C{other}"),
        1 => format!("=IFERROR(D{other},{row})"),
        2 => format!("=G{other}*2"),
        3 => format!("=SEQUENCE({})", random.below(4) + 1),
        4 => "x".to_string(),
        5 => "TRUE".to_string(),
        6 => "=1/0".to_string(),
        7 | 8 => String::new(),
        _ if column == 1 => row.to_string(),
        _ => random.row(ROWS).to_string(),
    }
}

fn mixed_lookup(random: &mut Random, is_calm: bool) -> String {
    let value = match random.below(8) {
        0 => "\"x\"".to_string(),
        1 => "\"*\"".to_string(),
        2 => format!("A{}", random.row(ROWS)),
        3 => "{3,8,30}".to_string(),
        4 => format!("$A$1:$A${}", random.below(3) + 2),
        _ => random.row(ROWS + 2).to_string(),
    };
    let last = [ROWS, ROWS + 20, 1_048_576][random.below(3)];
    let first = [1, 1, random.row(9)][random.below(3)];
    let column = ["A", "B"][random.below(2)];
    let searched = match random.below(5) {
        0 => "data".to_string(),
        _ => format!("${column}${first}:${column}${last}"),
    };
    let returned = format!("$B${first}:$B${last}");
    let modes = format!(
        "{},{}",
        [-1, 0, 1][random.below(3)],
        [1, -1, 2, -2][random.below(4)]
    );
    let lookup = match random.below(10) {
        0 | 1 => format!("MATCH({value},{searched},{})", random.below(3) as i32 - 1),
        2 => format!("VLOOKUP({value},$A${first}:$B${last},2,TRUE)"),
        3 => format!("VLOOKUP({value},$A${first}:$B${last},{{1,2}},FALSE)"),
        4 => format!("LOOKUP({value},{searched},{returned})"),
        5 => format!("LOOKUP({value},{searched})"),
        6 => format!("XLOOKUP({value},{searched},{returned},-1,{modes})"),
        7 => format!("HLOOKUP({value},$A$3:$G$5,2,TRUE)"),
        8 => "IFERROR(found,1)+IFERROR(found,2)".to_string(),
        _ => format!("XMATCH({value},{searched},{modes})"),
    };
    // One value from each, or as many as it finds, which spill.
    if !is_calm && random.below(3) == 0 {
        format!("={lookup}")
    } else {
        format!("=SUM(IFERROR({lookup},0.5))")
    }
}

fn texts(model: &UserModel) -> Vec<String> {
    (1..=ROWS + 6)
        .flat_map(|row| (1..=COLUMNS + 3).map(move |column| (row, column)))
        .map(|(row, column)| {
            let text = model.get_formatted_cell_value(0, row, column).unwrap();
            let fill = model
                .get_extended_cell_style(0, row, column)
                .unwrap()
                .style
                .fill;
            format!("R{row}C{column} {text} {fill:?}")
        })
        .collect()
}

fn assert_same([probing, whole]: &[UserModel; 2], after: &str) {
    for (probing, whole) in texts(probing).iter().zip(texts(whole)) {
        assert_eq!(*probing, whole, "{after}");
    }
    let [probing, whole] = [probing, whole].map(UserModel::get_model);
    assert_eq!(probing.circular_hits, whole.circular_hits, "{after}");
    assert_eq!(probing.circular_cells, whole.circular_cells, "{after}");
    assert_eq!(
        probing.formula_evaluations(),
        whole.formula_evaluations(),
        "{after}"
    );
}

// Refused over part of an array, in both alike.
fn in_both(
    models: &mut [UserModel<'static>; 2],
    edit: impl Fn(&mut UserModel<'static>) -> Result<(), String>,
) {
    let [probing, whole] = models;
    assert_eq!(edit(probing).is_ok(), edit(whole).is_ok());
}

fn set_both(models: &mut [UserModel<'static>; 2], row: i32, column: i32, value: &str) {
    in_both(models, |model| model.set_user_input(0, row, column, value));
}

// In the second one, without what is known of the ranges, a lookup reads the whole of its own first.
fn probing_and_whole() -> [UserModel<'static>; 2] {
    let mut models = [(); 2].map(|_| UserModel::new_empty("model", "en", "UTC", "en").unwrap());
    models[1].model.range_totals.set_enabled(false);
    models
}

// Two names, one that is a range and one that searches it, and a rule that searches it too.
fn add_names_and_rule(models: &mut [UserModel<'static>; 2]) {
    let names = [
        ("data", "=Sheet1!$A$1:$A$40"),
        ("found", "=MATCH(9,Sheet1!$A$1:$A$40,1)"),
    ];
    for (name, formula) in names {
        in_both(models, |model| model.new_defined_name(name, None, formula));
    }
    in_both(models, |model| {
        let format = Dxf {
            font: None,
            fill: Some(Fill {
                color: Color::Rgb("#FF0000".to_string()),
            }),
            border: None,
            num_fmt: None,
            alignment: None,
        };
        let rule = CfRuleInput::Formula {
            formula: "=MATCH($B1,$A$1:$A$40,1)>12".to_string(),
            format,
            stop_if_true: false,
        };
        model.add_conditional_formatting(0, "A1:B30", rule)
    });
}

fn edit_both(random: &mut Random, models: &mut [UserModel<'static>; 2], is_calm: bool) -> String {
    let row = random.row(ROWS);
    match random.below(12) {
        0 | 1 => {
            in_both(models, UserModel::undo);
            "undo".to_string()
        }
        2 => {
            in_both(models, UserModel::redo);
            "redo".to_string()
        }
        3 => {
            in_both(models, |model| model.insert_rows(0, row, 1));
            format!("insert row {row}")
        }
        4 => {
            in_both(models, |model| model.delete_rows(0, row, 1));
            format!("delete row {row}")
        }
        5 if !is_calm => {
            let formula = format!("=IFERROR(MATCH(A{row}:A{},$A$1:$A$50,1),0)", row + 1);
            in_both(models, |model| {
                model.set_user_array_formula(0, row, 5, 1, 2, &formula)
            });
            format!("array in R{row}C5: {formula}")
        }
        _ => {
            let (column, value) = if random.below(4) == 0 {
                (3, mixed_lookup(random, is_calm))
            } else {
                let column = random.below(2) as i32 + 1;
                (column, mixed_data(random, is_calm, row, column))
            };
            set_both(models, row, column, &value);
            format!("R{row}C{column} set to {value}")
        }
    }
}

#[test]
fn circles_spills_and_cells_not_calculated_yet_read_as_when_the_range_is_read_whole() {
    let mut circles = 0;
    let mut incremental = 0;
    for seed in 0..80 {
        let mut random = Random(seed);
        let is_calm = seed % 2 == 1;
        let mut models = probing_and_whole();
        add_names_and_rule(&mut models);
        models.iter_mut().for_each(UserModel::pause_evaluation);
        for row in 1..=ROWS {
            for column in 1..=2 {
                let value = mixed_data(&mut random, is_calm, row, column);
                set_both(&mut models, row, column, &value);
            }
            if row % 3 == 0 {
                for column in [3, 4, 7] {
                    set_both(
                        &mut models,
                        row,
                        column,
                        &mixed_lookup(&mut random, is_calm),
                    );
                }
            }
        }
        for model in &mut models {
            model.resume_evaluation();
            model.evaluate();
        }
        assert_same(&models, &format!("seed {seed}"));
        circles += u32::from(models[0].model.circular_hits > 0);
        for _ in 0..12 {
            let edit = edit_both(&mut random, &mut models, is_calm);
            assert_same(&models, &format!("seed {seed}, {edit}"));
            let how = models[0].get_model().last_recalculation();
            incremental += u32::from(how == Recalculation::Incremental);
        }
    }
    assert!(circles > 10, "{circles}");
    assert!(incremental > 50, "{incremental}");
}

// What each call reads after its first search, or after its range, spills into the range.
#[test]
fn a_spill_into_the_range_between_two_searches_reads_as_when_the_range_is_read_whole() {
    // A search that read the spill too soon would evaluate B5 once more.
    let spill_in_results = [("C1", "1"), ("B3", "=SEQUENCE(1,2,7)"), ("B5", "=5")];
    let spill_in_looked_up = [("E1", "=SEQUENCE(4)"), ("E6", "9"), ("E7", "10")];
    for (cells, formula, expected) in [
        (
            spill_in_results,
            "=XLOOKUP({1;8},C1:C9,B3:B11,0)",
            ["7", "5"],
        ),
        (
            spill_in_results,
            "=XLOOKUP({1;8},C1:C9,B3:B11,\"none\",1)",
            ["7", "5"],
        ),
        (spill_in_results, "=LOOKUP({1;8},C1:C9,B3:B11)", ["7", "5"]),
        (
            spill_in_results,
            "=VLOOKUP({1;8},C1:D9,2,FALSE)",
            ["7", "row 3"],
        ),
        (spill_in_looked_up, "=XMATCH(E3:E4,E3:E9)", ["1", "2"]),
        (spill_in_looked_up, "=XMATCH(E1:E2,E3:E9,1)", ["1", "1"]),
        (spill_in_looked_up, "=MATCH(E3:E4,E3:E9,0)", ["1", "2"]),
    ] {
        // The lookup is evaluated before what spills, and again once it did.
        let mut models = probing_and_whole();
        models.iter_mut().for_each(UserModel::pause_evaluation);
        set_both(&mut models, 1, 1, formula);
        // VLOOKUP reaches the spill through the cell it returns.
        set_both(&mut models, 1, 4, "=B3");
        set_both(&mut models, 3, 4, "row 3");
        for (cell, value) in cells {
            let cell = models[0].model._parse_reference(cell);
            set_both(&mut models, cell.row, cell.column, value);
        }
        for model in &mut models {
            model.resume_evaluation();
            model.evaluate();
        }
        assert_same(&models, formula);
        let given = [1, 2].map(|row| models[0].get_formatted_cell_value(0, row, 1).unwrap());
        assert_eq!(given, expected, "{formula}");
    }
}

#[test]
fn cells_a_lookup_does_not_compare_are_still_calculated() {
    let mut model = new_empty_model();
    model._set("A1", "=MATCH(50,B1:B99,1)");
    for row in 1..=99 {
        model._set(&format!("B{row}"), &format!("=C{row}*1"));
        model._set(&format!("C{row}"), &row.to_string());
    }
    model.evaluate();
    assert_eq!(model._get_text("A1"), "50");
    for row in 1..=99 {
        assert_eq!(model._get_text(&format!("B{row}")), row.to_string());
    }
}

// B2 is not compared, but reads the lookup, so the circle is found at A1 whichever is first.
#[test]
fn a_circle_through_a_cell_that_is_not_compared_is_found() {
    for (lookup, reader) in [("A1", "B2"), ("Z9", "B2")] {
        let mut model = new_empty_model();
        for row in 1..=9 {
            model._set(&format!("B{row}"), &row.to_string());
        }
        model._set(lookup, "=MATCH(5,B1:B9,1)");
        model._set(reader, &format!("={lookup}"));
        model.evaluate();
        assert!(model.circular_hits > 0, "{lookup}");
        assert_eq!(model._get_text(lookup), "5");
    }
}

const TALL: i32 = 5000;

// A1:A5000 holds 2, 4 and so on, and what the formulas in column D look up is in C1.
fn tall_model(formulas: &[&str]) -> UserModel<'static> {
    let even = |row: i32| {
        Some(Cell::NumberCell {
            v: f64::from(row * 2),
            s: 0,
        })
    };
    model_over(even, formulas)
}

fn model_over(column_a: impl Fn(i32) -> Option<Cell>, formulas: &[&str]) -> UserModel<'static> {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    for row in 1..=TALL {
        let sheet_data = &mut model.model.workbook.worksheets[0].sheet_data;
        if let Some(cell) = column_a(row) {
            sheet_data.insert(row, 1, cell);
        }
        let v = f64::from(row);
        sheet_data.insert(row, 2, Cell::NumberCell { v, s: 0 });
    }
    model.pause_evaluation();
    model.set_user_input(0, 1, 3, "41").unwrap();
    for (row, formula) in (1..).zip(formulas) {
        model.set_user_input(0, row, 4, formula).unwrap();
    }
    model.resume_evaluation();
    model.evaluate();
    model
}

#[test]
fn an_edit_of_a_cell_a_lookup_did_not_compare_evaluates_it_again() {
    let formulas = [
        "=VLOOKUP(C1,$A$1:$B$5000,2,TRUE)",
        "=MATCH(C1,$A$1:$A$5000,1)",
        "=XLOOKUP(C1,A:A,B:B,0,-1,2)",
        "=XMATCH(C1,A:A,0)",
    ];
    let mut model = tall_model(&formulas);
    let result_in = |model: &UserModel, row| model.get_formatted_cell_value(0, row, 4).unwrap();
    // The first probe of a list of 5000 is at A2501 and none is at A2 or A4000.
    for (row, value) in [(2, "3"), (4000, "8000.5"), (2, "=1+2"), (4000, "=A3999+1")] {
        model.set_user_input(0, row, 1, value).unwrap();
        let how = model.get_model().last_recalculation();
        assert_eq!(how, Recalculation::Incremental);
        let given = [1, 2, 3, 4].map(|row| result_in(&model, row));
        assert_eq!(given, ["20", "20", "20", "#N/A"], "A{row} set to {value}");
    }
    // An exact match appears where no search ended.
    model.set_user_input(0, 4500, 1, "41").unwrap();
    assert_eq!(result_in(&model, 4), "4500");
    // And the middle of the search moves it to the half above.
    model.set_user_input(0, 2501, 1, "1").unwrap();
    let mut fresh = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    fresh.evaluate();
    for row in 1..=4 {
        assert_eq!(result_in(&model, row), result_in(&fresh, row), "D{row}");
    }
}

fn reads_after_an_edit(formula: &str, value: &str) -> u64 {
    let mut model = tall_model(&[formula]);
    let reads = cells_read_by(|| model.set_user_input(0, 1, 3, value).unwrap());
    let how = model.get_model().last_recalculation();
    assert_eq!(how, Recalculation::Incremental, "{formula}");
    reads
}

#[test]
fn an_approximate_lookup_reads_only_the_cells_it_compares() {
    for formula in [
        "=VLOOKUP(C1,$A$1:$B$5000,2,TRUE)",
        "=VLOOKUP(C1,A:B,2)",
        "=MATCH(C1,A:A,1)",
        "=MATCH(C1,A:A,-1)",
        "=LOOKUP(C1,A:A,B:B)",
        "=LOOKUP(C1,A:B)",
        "=XLOOKUP(C1,A:A,B:B,,-1,2)",
        "=XLOOKUP(C1,A:A,B:B,,1,-2)",
        "=XMATCH(C1,A:A,1,2)",
        "=XMATCH(C1,A:A,-1,-2)",
    ] {
        for value in ["1", "5001", "9999", "20000"] {
            let reads = reads_after_an_edit(formula, value);
            assert!(reads < 60, "{formula} read {reads} cells for {value}");
        }
    }
}

#[test]
fn the_first_exact_lookup_copies_no_cell_it_passes() {
    for formula in [
        "=VLOOKUP(C1,A:B,2,FALSE)",
        "=MATCH(C1,A:A,0)",
        "=XLOOKUP(C1,A:A,B:B)",
        "=XLOOKUP(C1,A:A,B:B,0,0,-1)",
        "=XMATCH(C1,A:A)",
        "=XMATCH(C1,A:A,2,-1)",
    ] {
        for value in ["10000", "7"] {
            let reads = reads_after_an_edit(formula, value);
            assert!(reads < 60, "{formula} read {reads} cells for {value}");
        }
    }
}

// How many cells an edit of E1 makes `formula` copy and how many it makes it look at where they are.
// E1:E20 has odd numbers and A2500 a formula, so that no index answers.
fn reads_for_several_values(formula: &str) -> (u64, u64) {
    let mut model = tall_model(&[formula]);
    model.pause_evaluation();
    model.set_user_input(0, 2500, 1, "=2500*2").unwrap();
    for row in 1..=20 {
        let odd = (row * 401).to_string();
        model.set_user_input(0, row, 5, &odd).unwrap();
    }
    model.resume_evaluation();
    model.evaluate();
    let mut passed = 0;
    let read = cells_read_by(|| {
        passed = cells_passed_by(|| model.set_user_input(0, 1, 5, "77").unwrap());
    });
    let how = model.get_model().last_recalculation();
    assert_eq!(how, Recalculation::Incremental, "{formula}");
    (read, passed)
}

#[test]
fn a_lookup_of_several_values_goes_over_the_column_once_and_copies_it_once() {
    for lookup in [
        "XMATCH(E1:E20,A:A,-1)",
        "XMATCH(E1:E20,A:A,1,-1)",
        "XLOOKUP(E1:E20,A:A,B:B,0,1)",
        "XLOOKUP(E1:E20,A:A,B:B,0,-1,-1)",
        "XMATCH(E1:E20,A:A,0)",
        "XMATCH(E1:E20,A:A,0,-1)",
        "XLOOKUP(E1:E20,A:A,B:B,0,2,-1)",
        "XMATCH(E1:E20&\"x\",A:A,3,-1)",
        "MATCH(E1:E20&\"x*\",A:A,0)",
    ] {
        let formula = format!("=SUM(IFERROR({lookup},0))");
        let (read, passed) = reads_for_several_values(&formula);
        let most = TALL as u64 + 200;
        assert!(read < most, "{formula} copied {read} cells");
        assert!(passed < most, "{formula} passed {passed} cells");
    }
}

#[test]
fn a_sorted_lookup_of_several_values_copies_only_what_it_compares() {
    let (read, passed) = reads_for_several_values("=SUM(IFERROR(MATCH(E1:E20,A:A),0))");
    assert!(read < 400, "{read}");
    assert!(passed < 400, "{passed}");
}

fn number(v: i32) -> Option<Cell> {
    let v = f64::from(v);
    Some(Cell::NumberCell { v, s: 0 })
}

// Numbers up to row 4000 with a cell of another type and a blank between each two, and only B goes on.
#[test]
fn a_sorted_lookup_passes_over_few_cells_among_blanks_and_other_types() {
    let column_a = |row: i32| match row % 3 {
        _ if row > 4000 => None,
        0 => number(row),
        1 => Some(Cell::BooleanCell { v: true, s: 0 }),
        _ => None,
    };
    for formula in ["=MATCH(C1,A:A)", "=VLOOKUP(C1,A:B,2)", "=LOOKUP(C1,A:B)"] {
        for (value, expected) in [
            ("1", "#N/A"),
            ("300", "300"),
            ("2000", "1998"),
            ("9999", "3999"),
        ] {
            let mut model = model_over(column_a, &[formula]);
            let mut passed = 0;
            let read = cells_read_by(|| {
                passed = cells_passed_by(|| model.set_user_input(0, 1, 3, value).unwrap());
            });
            let given = model.get_formatted_cell_value(0, 1, 4).unwrap();
            assert_eq!(given, expected, "{formula} for {value}");
            assert!(read < 60 && passed < 100, "{formula}: {read} and {passed}");
        }
    }
}

// Past a long stretch of another type the positions of each type are read, once for the call.
#[test]
fn a_sorted_lookup_reads_the_column_once_when_it_would_pass_over_much_of_it() {
    let column_a = |row: i32| match row {
        ..=10 | 4990.. => number(row),
        _ if row % 2 == 0 => Some(Cell::BooleanCell { v: true, s: 0 }),
        _ => None,
    };
    let formula = "=SUM(IFERROR(MATCH(E1:E4,A:A),0))";
    let mut model = model_over(column_a, &[formula]);
    for (row, value) in (2..).zip(["10", "4000", "9999"]) {
        model.set_user_input(0, row, 5, value).unwrap();
    }
    let passed = cells_passed_by(|| model.set_user_input(0, 1, 5, "4995.5").unwrap());
    let given = model.get_formatted_cell_value(0, 1, 4).unwrap();
    assert_eq!(given, (4995 + 10 + 10 + 5000).to_string());
    assert!(passed < TALL as u64, "{passed}");
}

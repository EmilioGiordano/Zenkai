#![allow(clippy::unwrap_used)]

// Random sheets, sources and areas filled in one pass, against the longer way to the same
// cells: the formulas entered as text, or the formula and its format filled apart.

use crate::expressions::types::{Area, CellReferenceIndex};
use crate::expressions::utils::number_to_column;
use crate::test::user_model::util::new_empty_user_model;
use crate::types::{Cell, Style};
use crate::UserModel;

const ROWS: i32 = 20;
const COLUMNS: i32 = 6;
const CASES: u64 = 400;
const FORMATS: [&str; 7] = [
    "$#,##0.00",
    "0.0%",
    "d/m/yyyy",
    "#,##0.000",
    "General",
    "0.00",
    "@",
];

struct Random(u64);

impl Random {
    fn up_to(&mut self, last: i32) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % last as u64) as i32 + 1
    }

    fn cell(&mut self) -> String {
        let mut dollar = || if self.up_to(3) == 1 { "$" } else { "" };
        let (a, b) = (dollar(), dollar());
        let (row, column) = (self.up_to(ROWS), self.up_to(COLUMNS));
        format!("{a}{}{b}{row}", number_to_column(column).unwrap())
    }

    fn formula(&mut self) -> String {
        let (a, b, c) = (self.cell(), self.cell(), self.cell());
        match self.up_to(13) {
            1 | 2 => format!("={a}*2"),
            3 => format!("={a}+{b}"),
            4 => format!("={a}*{b}"),
            5 => format!("={a}/{b}-{c}"),
            6 => format!("=SUM({a},{b})"),
            7 => format!("=AVERAGE({a}*{b})"),
            8 => format!("=-({a}+{b})"),
            9 => format!("=IF({a}>3,{b},{c})"),
            10 => "=TODAY()-TODAY()".to_string(),
            11 => format!("=Sheet2!{a}+{b}"),
            // Stored as a dynamic array that gives one value.
            12 => format!("=SUM(ABS({a}:{b}))"),
            _ => format!("={a}&\"x\""),
        }
    }

    fn area(&mut self) -> Area {
        let (row, column) = (self.up_to(ROWS), self.up_to(COLUMNS));
        let (width, height) = if self.up_to(3) == 1 {
            (self.up_to(3), self.up_to(4))
        } else {
            (1, self.up_to(12))
        };
        Area {
            sheet: 0,
            row,
            column,
            width,
            height,
        }
    }

    fn model(&mut self) -> UserModel<'static> {
        let mut model = new_empty_user_model();
        model.pause_evaluation();
        model.new_sheet().unwrap();
        for _ in 0..self.up_to(5) {
            let mut area = self.area();
            match self.up_to(4) {
                1 => (area.row, area.height) = (1, crate::constants::LAST_ROW),
                2 => (area.column, area.width) = (1, crate::constants::LAST_COLUMN),
                _ => {}
            }
            let format = FORMATS[self.up_to(FORMATS.len() as i32) as usize - 1];
            model.update_range_style(&area, "num_fmt", format).unwrap();
            if self.up_to(3) == 1 {
                model.update_range_style(&area, "font.b", "true").unwrap();
            }
        }
        for _ in 0..self.up_to(50) {
            let (row, column) = (self.up_to(ROWS), self.up_to(COLUMNS));
            let input = match self.up_to(6) {
                1 => "'quoted".to_string(),
                2 => "12%".to_string(),
                3 => self.formula(),
                _ => self.up_to(9).to_string(),
            };
            let sheet = u32::from(self.up_to(6) == 1);
            model.set_user_input(sheet, row, column, &input).unwrap();
        }
        if self.up_to(5) == 1 {
            model
                .set_user_input(0, self.up_to(ROWS), self.up_to(COLUMNS), "=SEQUENCE(2,2)")
                .unwrap();
        }
        model.resume_evaluation();
        model.evaluate();
        model
    }
}

type Shown = Vec<(u32, i32, i32, Option<Style>, String, String)>;

// Everything a cell shows and whether it exists; which style index it has can differ, as one
// of the ways goes through styles no cell keeps.
fn shown(model: &UserModel) -> Shown {
    let mut cells = Vec::new();
    for sheet in 0..2 {
        for row in 1..=ROWS + 13 {
            for column in 1..=COLUMNS + 4 {
                cells.push((
                    sheet,
                    row,
                    column,
                    model
                        .model
                        .get_cell_style_or_none(sheet, row, column)
                        .unwrap(),
                    model.get_cell_content(sheet, row, column).unwrap(),
                    model.get_formatted_cell_value(sheet, row, column).unwrap(),
                ));
            }
        }
    }
    cells
}

fn cells(model: &UserModel) -> Vec<(i32, i32, Cell)> {
    let worksheet = model.model.workbook.worksheet(0).unwrap();
    worksheet
        .sheet_data
        .iter()
        .map(|(row, column, cell)| (row, column, cell.clone()))
        .collect()
}

// `one` and `other` fill the same area of the same workbook; every step after it must leave
// both showing the same, and what evaluating every formula gives.
fn assert_same_fills(
    comparable: impl Fn(&UserModel, &Area) -> bool,
    one: impl Fn(&mut UserModel, (i32, i32), &Area),
    other: impl Fn(&mut UserModel, (i32, i32), &Area),
) {
    let mut filled = 0;
    for seed in 1..=CASES {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let state = random.0;
        let mut first = random.model();
        let mut second = Random(state).model();
        for _ in 0..3 {
            let source = (random.up_to(ROWS), random.up_to(COLUMNS));
            let target = random.area();
            let formula = random.formula();
            for model in [&mut first, &mut second] {
                // Refused over the cells of an array, in both.
                let _ = model.set_user_input(0, source.0, source.1, &formula);
            }
            if !first.can_fill_formula(source, &target).unwrap() || !comparable(&first, &target) {
                continue;
            }
            filled += 1;
            let at = format!("seed {seed}, {formula} at {source:?}");
            let (first_before, second_before) = (cells(&first), cells(&second));
            one(&mut first, source, &target);
            other(&mut second, source, &target);
            let after = shown(&first);
            assert_eq!(after, shown(&second), "{at}");
            let mut whole = UserModel::from_bytes(&first.to_bytes(), "en").unwrap();
            whole.evaluate();
            assert_eq!(after, shown(&whole), "{at}, evaluated whole");

            first.undo().unwrap();
            second.undo().unwrap();
            assert_eq!(cells(&first), first_before, "{at}, undone");
            assert_eq!(cells(&second), second_before, "{at}, undone");
            assert_eq!(shown(&first), shown(&second), "{at}, undone");
            if random.up_to(4) > 1 {
                first.redo().unwrap();
                second.redo().unwrap();
                assert_eq!(shown(&first), after, "{at}, redone");
                assert_eq!(shown(&second), after, "{at}, redone");
            }
        }
    }
    assert!(filled as u64 > CASES / 2, "only {filled} fills");
}

fn fill_as_text(model: &mut UserModel, source: (i32, i32), target: &Area) {
    model.begin_edit_group().unwrap();
    for row in target.row..target.row + target.height {
        for column in target.column..target.column + target.width {
            let text = model
                .model
                .extend_to(target.sheet, source.0, source.1, row, column)
                .unwrap();
            model.set_user_input(0, row, column, &text).unwrap();
        }
    }
    model.end_edit_group().unwrap();
}

// A formula typed in a cell with the Text format is text, and one filled there is not.
fn has_no_text_format(model: &UserModel, area: &Area) -> bool {
    (area.row..area.row + area.height).all(|row| {
        (area.column..area.column + area.width)
            .all(|column| model.get_cell_style(0, row, column).unwrap().num_fmt != "@")
    })
}

#[test]
fn a_fill_matches_the_formulas_entered_one_by_one() {
    assert_same_fills(
        has_no_text_format,
        |model, source, target| assert!(model.fill_formula(source, target).unwrap()),
        fill_as_text,
    );
}

#[test]
fn a_fill_with_its_format_matches_filling_the_formula_and_then_the_format() {
    assert_same_fills(
        |_, _| true,
        |model, source, target| {
            assert!(model.fill_formula_and_style(source, target).unwrap());
        },
        |model, source, target| {
            model.begin_edit_group().unwrap();
            assert!(model.fill_formula(source, target).unwrap());
            model.fill_style(source, target).unwrap();
            model.end_edit_group().unwrap();
        },
    );
}

// The formula as typed, then the format each cell had.
fn fill_and_give_back_formats(model: &mut UserModel, source: (i32, i32), target: &Area) {
    let formats: Vec<Vec<Style>> = (target.row..target.row + target.height)
        .map(|row| {
            (target.column..target.column + target.width)
                .map(|column| Style {
                    quote_prefix: false,
                    ..model.get_cell_style(0, row, column).unwrap()
                })
                .collect()
        })
        .collect();
    model.begin_edit_group().unwrap();
    assert!(model.fill_formula(source, target).unwrap());
    model.set_selected_sheet(0).unwrap();
    model.set_selected_cell(target.row, target.column).unwrap();
    model.on_paste_styles(&formats).unwrap();
    model.end_edit_group().unwrap();
}

#[test]
fn a_fill_that_keeps_the_formats_matches_giving_each_cell_its_own_back() {
    assert_same_fills(
        |_, _| true,
        |model, source, target| {
            assert!(model.fill_formula_keeping_styles(source, target).unwrap());
        },
        fill_and_give_back_formats,
    );
}

fn copy_of(model: &mut UserModel, text: &str, source: (i32, i32), target: (i32, i32)) -> String {
    let at = |(row, column)| CellReferenceIndex {
        sheet: 0,
        row,
        column,
    };
    model
        .extend_copied_value(text, &at(source), &at(target))
        .unwrap()
}

#[test]
fn copies_that_share_a_formula_match_each_copy_entered() {
    let mut shared = 0;
    for seed in 1..=CASES {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let state = random.0;
        let mut one = random.model();
        let mut other = Random(state).model();
        let source = (random.up_to(ROWS), random.up_to(COLUMNS));
        let target = random.area();
        let text = match random.up_to(8) {
            1 => "=SEQUENCE(2)".to_string(),
            2 => random.formula().replace('=', "+"),
            _ => random.formula(),
        };
        if !one.can_share_copies(&text, source, &target).unwrap()
            || !has_no_text_format(&one, &target)
        {
            continue;
        }
        shared += 1;
        one.begin_edit_group().unwrap();
        other.begin_edit_group().unwrap();
        for row in target.row..target.row + target.height {
            for column in target.column..target.column + target.width {
                let copy = copy_of(&mut other, &text, source, (row, column));
                other.set_user_input(0, row, column, &copy).unwrap();
            }
        }
        let first = (target.row, target.column);
        let copy = copy_of(&mut one, &text, source, first);
        one.set_user_input(0, first.0, first.1, &copy).unwrap();
        for rest in [
            Area {
                column: target.column + 1,
                width: target.width - 1,
                height: 1,
                ..target
            },
            Area {
                row: target.row + 1,
                height: target.height - 1,
                ..target
            },
        ] {
            if rest.width > 0 && rest.height > 0 {
                assert!(one.fill_formula(first, &rest).unwrap(), "seed {seed}");
            }
        }
        one.end_edit_group().unwrap();
        other.end_edit_group().unwrap();
        assert_eq!(
            shown(&one),
            shown(&other),
            "seed {seed}, {text} at {source:?}"
        );
    }
    assert!(shared as u64 > CASES / 3, "only {shared} shared");
}

#[test]
fn copies_that_are_stored_apart_do_not_share_a_formula() {
    let mut model = new_empty_user_model();
    model.set_user_input(0, 9, 5, "=SEQUENCE(2,2)").unwrap();
    let down = |row, column| Area {
        sheet: 0,
        row,
        column,
        width: 1,
        height: 3,
    };
    assert!(model
        .can_share_copies("=A2*2", (2, 3), &down(2, 3))
        .unwrap());
    for (text, target) in [
        ("12", down(2, 3)),
        ("'=A2", down(2, 3)),
        // The copy at C1 would read A0.
        ("=A1*2", down(1, 3)),
        ("=SEQUENCE(2)", down(2, 3)),
        ("=SUM(A1:A2", down(2, 3)),
        ("=nothing+1", down(2, 3)),
        // On the array, on its spill and past the sheet.
        ("=A2*2", down(7, 5)),
        ("=A2*2", down(10, 6)),
        ("=A2*2", down(crate::constants::LAST_ROW, 3)),
    ] {
        assert!(
            !model.can_share_copies(text, (2, 3), &target).unwrap(),
            "{text} over {target:?}"
        );
    }
}

// Each cell filled on its own from the cell of the block it repeats.
fn repeat_one_by_one(model: &mut UserModel, source: &Area, target: &Area) {
    model.begin_edit_group().unwrap();
    for row in target.row..target.row + target.height {
        let from = source.row + (row - source.row).rem_euclid(source.height);
        let cell = Area {
            sheet: target.sheet,
            row,
            column: target.column,
            width: 1,
            height: 1,
        };
        assert!(model
            .fill_formula_and_style((from, source.column), &cell)
            .unwrap());
    }
    model.end_edit_group().unwrap();
}

#[test]
fn formulas_repeated_from_a_block_match_each_cell_filled_on_its_own() {
    let mut repeated = 0;
    for seed in 1..=CASES {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let state = random.0;
        let mut one = random.model();
        let mut other = Random(state).model();
        let source = Area {
            sheet: 0,
            row: random.up_to(ROWS - 4),
            column: random.up_to(COLUMNS),
            width: 1,
            height: random.up_to(4),
        };
        let height = random.up_to(12);
        let goes_up = random.up_to(3) == 1 && source.row > height;
        let row = if goes_up {
            source.row - height
        } else {
            source.row + source.height
        };
        let target = Area {
            sheet: 0,
            row,
            column: source.column,
            width: 1,
            height,
        };
        for row in source.row..source.row + source.height {
            let formula = random.formula();
            for model in [&mut one, &mut other] {
                // Refused over the cells of an array, in both.
                let _ = model.set_user_input(0, row, source.column, &formula);
            }
        }
        if !one.can_repeat_formulas(&source, &target).unwrap() {
            continue;
        }
        repeated += 1;
        let before = cells(&one);
        assert!(one.repeat_formulas(&source, &target).unwrap());
        repeat_one_by_one(&mut other, &source, &target);
        let after = shown(&one);
        assert_eq!(after, shown(&other), "seed {seed}");
        let mut whole = UserModel::from_bytes(&one.to_bytes(), "en").unwrap();
        whole.evaluate();
        assert_eq!(after, shown(&whole), "seed {seed}, evaluated whole");

        one.undo().unwrap();
        assert_eq!(cells(&one), before, "seed {seed}, undone");
        one.redo().unwrap();
        assert_eq!(shown(&one), after, "seed {seed}, redone");
    }
    assert!(repeated as u64 > CASES / 4, "only {repeated} repeated");
}

#[test]
fn a_block_whose_copies_would_make_a_row_taller_is_not_repeated_as_formulas() {
    let block = |row, height| Area {
        sheet: 0,
        row,
        column: 1,
        width: 1,
        height,
    };
    for (second, height, by_hand, repeats) in [
        ("=B2", None, false, true),
        ("=B2&\"a\nb\"", None, false, false),
        ("=B2&\"a\nb\"", Some(100.0), false, false),
        ("=B2", Some(10.0), false, false),
        ("=B2", Some(10.0), true, true),
    ] {
        let mut model = new_empty_user_model();
        model.set_user_input(0, 1, 1, "=B1").unwrap();
        model.set_user_input(0, 2, 1, second).unwrap();
        match height {
            Some(height) if by_hand => model.set_row_heights(0, &[(4, height)]).unwrap(),
            Some(height) => model.fit_row_heights(0, &[(4, height)]).unwrap(),
            None => {}
        }
        assert_eq!(
            model.can_repeat_formulas(&block(1, 2), &block(3, 4)),
            Ok(repeats),
            "{second:?} {height:?} {by_hand}"
        );
    }
}

#[test]
fn a_block_that_cannot_be_repeated_as_formulas_changes_nothing() {
    let mut model = new_empty_user_model();
    for (row, text) in [(5, "=A5*2"), (6, "=A6+1"), (7, "=A1"), (8, "text")] {
        model.set_user_input(0, row, 3, text).unwrap();
    }
    model.set_user_input(0, 20, 2, "=SEQUENCE(1,2)").unwrap();
    let block = |row, column, height| Area {
        sheet: 0,
        row,
        column,
        width: 1,
        height,
    };
    for (source, target, repeats) in [
        (block(5, 3, 2), block(7, 3, 5), true),
        (block(5, 3, 2), block(1, 3, 4), true),
        (block(5, 3, 0), block(9, 3, 5), false),
        // Beside, over the block, with a text in it, past the top and over a spill.
        (block(5, 3, 2), block(7, 4, 5), false),
        (block(5, 3, 2), block(6, 3, 5), false),
        (block(7, 3, 2), block(9, 3, 5), false),
        (block(7, 3, 1), block(1, 3, 6), false),
        (block(5, 3, 2), block(7, 3, 20), false),
    ] {
        let before = cells(&model);
        let at = format!("{source:?} over {target:?}");
        assert_eq!(
            model.can_repeat_formulas(&source, &target).unwrap(),
            repeats,
            "{at}"
        );
        assert_eq!(cells(&model), before, "{at}");
        assert_eq!(
            model.repeat_formulas(&source, &target).unwrap(),
            repeats,
            "{at}"
        );
        if repeats {
            model.undo().unwrap();
        }
        assert_eq!(cells(&model), before, "{at}");
    }
}

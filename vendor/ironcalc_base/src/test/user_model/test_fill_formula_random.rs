#![allow(clippy::unwrap_used)]

// Random sheets, sources and areas filled in one pass, against the longer way to the same
// cells: the formulas entered as text, or the formula and its format filled apart.

use crate::expressions::types::Area;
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
        match self.up_to(12) {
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

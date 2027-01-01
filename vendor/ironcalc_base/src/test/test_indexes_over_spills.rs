#![allow(clippy::unwrap_used)]

use crate::cell::CellValue;
use crate::test::util::new_empty_model;
use crate::Model;

const SHEETS: usize = 4;
const COLUMNS: usize = 20;
const ROWS: usize = 60;

struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % bound
    }

    fn cell(&mut self, sheet: usize) -> String {
        let column = char::from(b'A' + self.below(COLUMNS) as u8);
        format!("Sheet{sheet}!{column}{}", self.below(ROWS) + 1)
    }

    // A few rows and columns, so that each is searched many times.
    fn vector(&mut self, sheet: usize) -> String {
        let column = ["A", "B", "C"][self.below(3)];
        match self.below(3) {
            0 => format!("Sheet{sheet}!{column}:{column}"),
            1 => format!("Sheet{sheet}!${column}$1:${column}${ROWS}"),
            _ => {
                let row = self.below(3) + 1;
                format!("Sheet{sheet}!$A${row}:$T${row}")
            }
        }
    }

    fn number(&mut self, sheet: usize) -> String {
        let value = self.below(6) + 1;
        let area = ["$A$1:$T$60", "A:T"][self.below(2)];
        match self.below(6) {
            0 | 1 => {
                let vector = self.vector(sheet);
                format!("IFERROR(MATCH({value},{vector},0),1)")
            }
            2 => {
                let vector = self.vector(sheet);
                format!("XLOOKUP({value},{vector},{vector},9,0,-1)")
            }
            3 => format!("COUNTIF(Sheet{sheet}!{area},{value})"),
            4 => format!("SUMIF(Sheet{sheet}!{area},{value})"),
            _ => format!("SUM(Sheet{sheet}!{area})"),
        }
    }

    // Reads only `read`, or nothing.
    fn spill(&mut self, read: Option<usize>) -> String {
        let Some(read) = read else {
            return format!("=SEQUENCE({},{})", self.below(5) + 1, self.below(3) + 1);
        };
        let size = format!("MOD({},4)+1", self.number(read));
        match self.below(6) {
            0 => format!("=SEQUENCE({size})"),
            1 => format!("=SEQUENCE(1,{size})"),
            2 => format!("=SEQUENCE({size},2)"),
            3 => format!("=IF({size}>2,SEQUENCE({size}),7)"),
            4 => {
                let value = self.below(6) + 1;
                format!("=XLOOKUP({value},Sheet{read}!$A$1:$A$60,Sheet{read}!$B$1:$D$60,0)")
            }
            _ => {
                let row = self.below(ROWS - 4) + 1;
                format!("=Sheet{read}!B{row}:C{}", row + 1 + self.below(3))
            }
        }
    }

    // Each sheet reads those before it in `order`, so there is no circle.
    fn input(&mut self, order: &[usize; SHEETS]) -> (String, String) {
        let place = self.below(SHEETS);
        let cell = self.cell(order[place]);
        let read = (place > 0).then(|| order[self.below(place)]);
        let text = match self.below(4) {
            0 => String::new(),
            1 => (self.below(6) + 1).to_string(),
            2 => self.spill(read),
            _ => match read {
                Some(read) => format!("={}", self.number(read)),
                None => "x".to_string(),
            },
        };
        (cell, text)
    }
}

// The same workbook twice. The second one answers from no index and no kept value.
fn pair() -> [Model<'static>; 2] {
    let mut models = [new_empty_model(), new_empty_model()];
    for model in &mut models {
        for _ in 1..SHEETS {
            model.new_sheet();
        }
    }
    let [_, reading] = &mut models;
    reading.lookup_indexes.set_enabled(false);
    reading.criteria_ranges.set_enabled(false);
    reading.range_totals.set_enabled(false);
    models
}

// The value of each cell, the size of its spill and the anchor of the spill it is in. An error
// by its text: where it says it comes from follows which formula read it first.
type Shown = (
    (u32, i32, i32),
    CellValue,
    Option<(i32, i32)>,
    Option<(i32, i32)>,
);

fn cells(model: &Model) -> Vec<Shown> {
    let mut shown = Vec::new();
    for (sheet, worksheet) in (0..).zip(&model.workbook.worksheets) {
        for (row, column, cell) in worksheet.sheet_data.iter() {
            let value = model.get_cell_value_by_index(sheet, row, column).unwrap();
            let at = (sheet, row, column);
            shown.push((at, value, cell.dynamic_range(), cell.spill_anchor()));
        }
    }
    shown
}

fn check([indexed, reading]: &[Model<'static>; 2], when: &str) {
    let (indexed, reading) = (cells(indexed), cells(reading));
    for (one, other) in indexed.iter().zip(&reading) {
        assert_eq!(one, other, "{when}");
    }
    assert_eq!(indexed.len(), reading.len(), "{when}");
}

#[test]
fn spills_that_change_give_what_reading_every_cell_gives() {
    let mut built = (0, 0);
    for seed in 0..6 {
        let mut random = Random(seed);
        let mut models = pair();
        let order = [[1, 2, 3, 4], [4, 3, 2, 1], [2, 4, 1, 3]][seed as usize % 3];
        let mut inputs: Vec<(String, String)> = (0..600)
            .map(|_| {
                let sheet = random.below(SHEETS) + 1;
                (random.cell(sheet), (random.below(6) + 1).to_string())
            })
            .collect();
        for (place, sheet) in order.iter().enumerate() {
            for _ in 0..5 {
                let read = (place > 0).then(|| order[random.below(place)]);
                inputs.push((random.cell(*sheet), random.spill(read)));
                if let Some(read) = read {
                    let number = format!("={}", random.number(read));
                    inputs.push((random.cell(*sheet), number));
                }
            }
        }
        for round in 0..5 {
            for model in &mut models {
                for (cell, text) in &inputs {
                    model._set(cell, text);
                }
                model.evaluate();
            }
            check(&models, &format!("seed {seed}, round {round}"));
            inputs = (0..12).map(|_| random.input(&order)).collect();
        }
        built.0 += models[0].lookup_indexes.built;
        built.1 += models[0].criteria_ranges.built;
    }
    assert!(built.0 > 0 && built.1 > 0, "{built:?}");
}

// E1 spills over E:G, where the whole columns and the areas that Sheet2 searches are.
#[test]
fn each_way_a_spill_writes_or_clears_cells_is_seen() {
    let mut models = pair();
    for model in &mut models {
        model._set("A1", "3");
        model._set("E1", "=SEQUENCE(A1,3)");
        model._set("G30", "5");
        model
            .set_user_array_formula(0, 50, 5, 1, 3, "=SEQUENCE(3)*A1")
            .unwrap();
        for row in 1..=3 {
            for (column, formula) in ('A'..).zip([
                "=MATCH(5,Sheet1!F:F,0)",
                "=MATCH(6,Sheet1!G:G,0)",
                "=XLOOKUP(6,Sheet1!G1:G40,Sheet1!E1:E40,\"none\")",
                "=COUNTIF(Sheet1!E1:G1100,5)",
                "=COUNTIF(Sheet1!E:G,6)",
                "=SUMIF(Sheet1!E1:G1100,\">2\")",
                "=COUNTIF(Sheet1!E50:E1100,6)",
            ]) {
                model._set(&format!("Sheet2!{column}{row}"), formula);
            }
        }
        model.evaluate();
    }
    check(&models, "at first");
    assert_eq!(models[0]._get_text("Sheet2!A3"), "2");
    assert_eq!(models[0]._get_text("Sheet2!B3"), "2");
    for (step, (cell, text, shown)) in [
        // Grows, shrinks, is blocked, stays so, is let go, fails and comes back.
        ("A1", "12", "34"),
        ("A1", "2", "4"),
        ("G2", "x", "#SPILL!"),
        ("A1", "20", "#SPILL!"),
        ("G2", "", "58"),
        ("A1", "-1", "#VALUE!"),
        ("A1", "2", "4"),
    ]
    .into_iter()
    .enumerate()
    {
        for model in &mut models {
            model._set(cell, text);
            model.evaluate();
        }
        check(&models, &format!("step {step}"));
        let last = match shown.parse::<i32>() {
            Ok(first_of_last_row) => format!("E{}", (first_of_last_row - 1) / 3 + 1),
            Err(_) => "E1".to_string(),
        };
        assert_eq!(models[0]._get_text(&last), shown, "step {step}");
    }
}

#[test]
fn spills_that_reach_no_searched_cell_share_one_index() {
    let mut model = new_empty_model();
    for row in 1..=200 {
        for column in ["A", "B", "C", "D"] {
            model._set(&format!("{column}{row}"), &row.to_string());
        }
    }
    for row in 1..=50 {
        let formula = format!("=XLOOKUP({},$A$1:$A$200,$B$1:$D$200)", row * 3);
        model._set(&format!("F{row}"), &formula);
    }
    model.evaluate();
    assert_eq!(model._get_text("H50"), "150");
    assert_eq!(model.lookup_indexes.built, 1);
}

#[test]
fn spills_that_reach_no_criteria_range_share_one_index() {
    let mut model = new_empty_model();
    for row in 1..=1100 {
        model._set(&format!("A{row}"), &(row % 50).to_string());
    }
    for row in 1..=40 {
        let formula = format!("=SEQUENCE(1,COUNTIF($A$1:$A$1100,{row})-20)");
        model._set(&format!("C{row}"), &formula);
    }
    model.evaluate();
    assert_eq!(model._get_text("D40"), "2");
    assert_eq!(model._get_text("E40"), "");
    assert_eq!(model.criteria_ranges.built, 1);
}

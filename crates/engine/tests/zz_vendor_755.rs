#![allow(clippy::unwrap_used)]

use ironcalc::base::UserModel;

// An array that spills over a cell its size depends on takes part in a circular reference. What
// it gives must not depend on what was spilled before: the order the cells were typed in, or how
// many evaluations there were.

const ROWS: i32 = 12;
const COLUMNS: i32 = 8;

fn position(a1: &str) -> (i32, i32) {
    let column = i32::from(a1.as_bytes()[0] - b'A') + 1;
    (a1[1..].parse().unwrap(), column)
}

fn set(model: &mut UserModel, a1: &str, text: &str) {
    let (row, column) = position(a1);
    model.set_user_input(0, row, column, text).unwrap();
}

fn shown(model: &UserModel, a1: &str) -> String {
    let (row, column) = position(a1);
    model.get_formatted_cell_value(0, row, column).unwrap()
}

fn texts(model: &UserModel) -> Vec<String> {
    let mut texts = Vec::new();
    for row in 1..=ROWS {
        for column in 1..=COLUMNS {
            texts.push(model.get_formatted_cell_value(0, row, column).unwrap());
        }
    }
    texts
}

fn typed<'a>(cells: impl Iterator<Item = &'a (String, String)>) -> UserModel<'static> {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    for (a1, text) in cells {
        set(&mut model, a1, text);
    }
    model
}

fn evaluated_again(model: &UserModel) -> UserModel<'static> {
    let mut again = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    again.evaluate();
    again
}

fn owned(cells: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = cells.iter();
    owned
        .map(|(a1, text)| (a1.to_string(), text.to_string()))
        .collect()
}

fn in_every_way(cells: &[(String, String)]) -> Vec<UserModel<'static>> {
    let in_order = typed(cells.iter());
    let mut at_once = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    at_once.pause_evaluation();
    for (a1, text) in cells {
        set(&mut at_once, a1, text);
    }
    at_once.resume_evaluation();
    at_once.evaluate();
    let mut done_again = typed(cells.iter());
    done_again.undo().unwrap();
    done_again.redo().unwrap();
    let half = cells.len() / 2;
    vec![
        evaluated_again(&in_order),
        in_order,
        typed(cells.iter().rev()),
        typed(cells[half..].iter().chain(&cells[..half])),
        at_once,
        done_again,
    ]
}

fn with_one_result(cells: &[(&str, &str)]) -> UserModel<'static> {
    let mut models = in_every_way(&owned(cells));
    let expected = texts(&models[0]);
    for (way, model) in models.iter().enumerate() {
        assert_eq!(texts(model), expected, "{way}: {cells:?}");
    }
    models.swap_remove(0)
}

#[test]
fn zz_an_array_over_a_cell_its_size_depends_on_is_a_circle() {
    let mut cells = owned(&[("B1", "3")]);
    cells.extend((3..=8).map(|row| (format!("C{row}"), format!("=SUM(B$1,E{})", row + 2))));
    for row in 5..=8 {
        cells.push((format!("D{row}"), "=SEQUENCE(B$8)".to_string()));
        cells.push((format!("E{row}"), "=SEQUENCE(C$8)".to_string()));
    }
    for (way, model) in in_every_way(&cells).iter().enumerate() {
        for (a1, expected) in [
            ("C5", "#SPILL!"),
            ("C6", "#CIRC!"),
            ("C7", "3"),
            ("C8", "3"),
            ("D5", "#CALC!"),
            ("E7", "#SPILL!"),
            ("E8", "#CIRC!"),
            ("E9", ""),
            ("E10", ""),
        ] {
            assert_eq!(shown(model, a1), expected, "{a1}, way {way}");
        }
    }
}

#[test]
fn zz_an_array_that_no_other_reads_is_a_circle_too() {
    let model = with_one_result(&[("C8", "=3+E10"), ("E8", "=SEQUENCE(C8)")]);
    assert_eq!(shown(&model, "E8"), "#CIRC!");
    assert_eq!(shown(&model, "C8"), "3");
    assert_eq!(shown(&model, "E10"), "");
}

#[test]
fn zz_arrays_that_size_each_other_give_one_result() {
    for cells in [
        [
            ("A1", "=SEQUENCE(MAX(1,MIN(3,B4)))"),
            ("B3", "=SEQUENCE(IF(A2>1,1,2))"),
        ],
        // Each of these leaves the other as it is once it has spilled first.
        [
            ("C3", "=SEQUENCE(MAX(1,MIN(3,E3)))"),
            ("E2", "=SEQUENCE(IF(C4>1,1,2))"),
        ],
        [
            ("A5", "=SEQUENCE(MAX(1,MIN(3,C6)))"),
            ("C4", "=SEQUENCE(MAX(1,MIN(3,A6)))"),
        ],
        [
            ("B5", "=SEQUENCE(IF(E4>1,1,2))"),
            ("C4", "=SEQUENCE(1,MAX(1,MIN(3,B6)))"),
        ],
        // What its spill was does not stay for hiding the error of the circle.
        [
            ("C3", "=SEQUENCE(1,MAX(1,MIN(3,E6)))"),
            ("E6", "=IFERROR(D3,2)"),
        ],
    ] {
        with_one_result(&cells);
    }
}

#[test]
fn zz_an_array_read_by_one_of_two_that_size_each_other_gives_one_result() {
    with_one_result(&[
        ("C2", "=SEQUENCE(MAX(1,MIN(3,A3)))"),
        ("E5", "=SEQUENCE(MAX(1,MIN(3,C3)))"),
        ("A3", "=SEQUENCE(1,MAX(1,MIN(3,E6)))"),
    ]);
}

#[test]
fn zz_an_array_that_now_reads_a_cell_it_gives_up_is_no_circle() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    set(&mut model, "B1", "1");
    set(&mut model, "A3", "=SEQUENCE(IF(B1=1,3,1+A5))");
    assert_eq!(shown(&model, "A5"), "3");
    set(&mut model, "B1", "0");
    assert_eq!(shown(&model, "A3"), "1");
    assert_eq!(shown(&model, "A5"), "");
    assert_eq!(texts(&evaluated_again(&model)), texts(&model));
}

#[test]
fn zz_an_edit_where_a_circular_array_would_spill_reaches_it() {
    let mut model = with_one_result(&[("C8", "=3+E10"), ("E8", "=SEQUENCE(C8)")]);
    set(&mut model, "E9", "x");
    assert_eq!(shown(&model, "E8"), "#SPILL!");
    set(&mut model, "E9", "");
    assert_eq!(shown(&model, "E8"), "#CIRC!");
}

#[test]
fn zz_without_an_array_in_a_circle_each_formula_is_evaluated_once() {
    let cells = [
        // Before the array it reads.
        ("A1", "=SEQUENCE(E3)"),
        ("E1", "=SEQUENCE(3)"),
        ("H1", "=ROW(H1:H4)"),
        // A circle that an array only reads.
        ("A10", "=B10"),
        ("B10", "=A10"),
        ("D8", "=SEQUENCE(IFERROR(A10,2))"),
    ];
    let model = with_one_result(&cells);
    assert_eq!(evaluations(&evaluated_again(&model)), cells.len() as u64);
}

fn evaluations(model: &UserModel) -> u64 {
    model.get_model().formula_evaluations()
}

fn evaluated_at_once(cells: &[(String, String)]) -> UserModel<'static> {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    model.pause_evaluation();
    for (a1, text) in cells {
        set(&mut model, a1, text);
    }
    model.resume_evaluation();
    model.evaluate();
    model
}

// Each array covers the cell that gives it its size.
fn circles_apart(count: i32) -> Vec<(String, String)> {
    let circles = (0..count).map(|place| 1 + 4 * place);
    circles
        .flat_map(|row| {
            [
                (format!("C{row}"), format!("=3+E{}", row + 2)),
                (format!("E{row}"), format!("=SEQUENCE(C{row})")),
            ]
        })
        .collect()
}

fn assert_all_circular(model: &UserModel, count: i32) {
    for row in (0..count).map(|place| 1 + 4 * place) {
        let found = ["C", "E"].map(|column| shown(model, &format!("{column}{row}")));
        assert_eq!(found, ["3", "#CIRC!"], "row {row}");
        assert_eq!(shown(model, &format!("E{}", row + 2)), "", "row {row}");
    }
}

#[test]
fn zz_circles_apart_from_each_other_are_all_found_whatever_the_order() {
    for count in [5, 20] {
        for model in in_every_way(&circles_apart(count)) {
            assert_all_circular(&model, count);
        }
    }
}

#[test]
fn zz_a_thousand_circles_take_a_few_evaluations_of_each_formula() {
    let cells = circles_apart(1000);
    let model = evaluated_at_once(&cells);
    assert_all_circular(&model, 1000);
    let bound = 6 * cells.len() as u64;
    assert!(evaluations(&model) <= bound, "{}", evaluations(&model));
    let again = evaluated_again(&model);
    assert_all_circular(&again, 1000);
    assert!(evaluations(&again) <= bound, "{}", evaluations(&again));
}

// Each is sized from the second cell of the next one down.
#[test]
fn zz_a_circle_does_not_make_the_arrays_far_from_it_spill_again() {
    let mut cells: Vec<(String, String)> = (0..40)
        .map(|place| 1 + 3 * place)
        .map(|row| (format!("A{row}"), format!("=SEQUENCE(MAX(2,A{}))", row + 4)))
        .collect();
    cells.extend(owned(&[("G8", "=3+H10"), ("H8", "=SEQUENCE(G8)")]));
    let model = evaluated_at_once(&cells);
    assert_eq!(shown(&model, "H8"), "#CIRC!");
    assert_eq!(shown(&model, "A2"), "2");
    let again = evaluated_again(&model);
    assert_eq!(shown(&again, "A2"), "2");
    let bound = 6 * cells.len() as u64;
    assert!(evaluations(&again) <= bound, "{}", evaluations(&again));
}

#[test]
fn zz_a_circle_leaves_a_contested_cell_to_the_array_that_had_it() {
    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    // B3 comes first in the sheet and A5 was there first.
    set(&mut model, "A5", "=SEQUENCE(1,3)");
    set(&mut model, "B3", "=SEQUENCE(3)");
    let contested = |model: &UserModel| ["A5", "B5", "B3"].map(|a1| shown(model, a1));
    assert_eq!(contested(&model), ["1", "2", "#SPILL!"]);
    set(&mut model, "G8", "=3+H10");
    set(&mut model, "H8", "=SEQUENCE(G8)");
    assert_eq!(shown(&model, "H8"), "#CIRC!");
    assert_eq!(contested(&model), ["1", "2", "#SPILL!"]);
    assert_eq!(contested(&evaluated_again(&model)), ["1", "2", "#SPILL!"]);
}

#[test]
fn zz_an_edit_away_from_a_circular_array_evaluates_only_what_reads_it() {
    let mut cells = circles_apart(3);
    cells.extend(owned(&[("G1", "1"), ("H1", "=G1+1")]));
    let mut model = evaluated_at_once(&cells);
    let before = evaluations(&model);
    set(&mut model, "G1", "2");
    assert_eq!(shown(&model, "H1"), "3");
    assert_eq!(evaluations(&model) - before, 1);
    assert_all_circular(&model, 3);
}

// Some functions only measure a range, so covering it is no circle.
#[test]
fn zz_arrays_over_a_range_they_only_measure_take_one_more_round_between_all() {
    for measure in ["COLUMNS", "AREAS"] {
        let cells: Vec<(String, String)> = (1..=300)
            .map(|row| {
                (
                    format!("A{row}"),
                    format!("=SEQUENCE(1,{measure}(A{row}:C{row})+1)"),
                )
            })
            .collect();
        let model = evaluated_at_once(&cells);
        assert_eq!(shown(&model, "B300"), "2");
        assert!(evaluations(&model) <= 2 * cells.len() as u64);
        assert_eq!(evaluations(&evaluated_again(&model)), cells.len() as u64);
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % bound
    }

    fn cell(&mut self) -> String {
        let column = char::from(b'A' + u8::try_from(self.below(5)).unwrap());
        format!("{column}{}", 1 + self.below(6))
    }

    fn input(&mut self) -> String {
        match self.below(14) {
            0..=2 => (1 + self.below(3)).to_string(),
            3 | 4 => format!("={}+{}", self.cell(), self.cell()),
            5 => format!("=IFERROR({},2)", self.cell()),
            6 => format!("=SUM({}:{})", self.cell(), self.cell()),
            7 | 8 => format!("=SEQUENCE(MAX(1,MIN(3,{})))", self.cell()),
            9 | 10 => format!("=SEQUENCE(1,MAX(1,MIN(3,{})))", self.cell()),
            11 => format!("=SEQUENCE(IF({}>1,1,2))", self.cell()),
            12 => format!("=IFERROR(SEQUENCE({}),1)", self.cell()),
            _ => format!("=IF({}>1,{},2)", self.cell(), self.cell()),
        }
    }
}

// Which of two arrays gets a cell that both want is decided by the one that had it, as in Excel,
// so the sheets with a blocked one are left out.
#[test]
fn zz_random_sheets_give_one_result() {
    let (mut compared, mut circular) = (0, 0);
    for seed in 0..1500 {
        let mut random = Random(seed);
        let mut cells: Vec<(String, String)> = Vec::new();
        for _ in 0..3 + random.below(9) {
            let (a1, text) = (random.cell(), random.input());
            if cells.iter().all(|(other, _)| *other != a1) {
                cells.push((a1, text));
            }
        }
        let results: Vec<Vec<String>> = in_every_way(&cells).iter().map(texts).collect();
        let far_circle = owned(&[("G9", "=3+H11"), ("H9", "=SEQUENCE(G9)")]);
        let beside_a_circle = typed(cells.iter().chain(&far_circle));
        let in_order = texts(&beside_a_circle);
        for (place, text) in results[1].iter().enumerate() {
            // Columns A to F.
            if place % 8 < 6 {
                assert_eq!(
                    *text, in_order[place],
                    "seed {seed}, place {place}: {cells:?}"
                );
            }
        }
        if results.iter().flatten().any(|text| text == "#SPILL!") {
            assert_eq!(results[0], results[1], "seed {seed}: {cells:?}");
            continue;
        }
        compared += 1;
        circular += usize::from(results[0].iter().any(|text| text == "#CIRC!"));
        for (way, result) in results.iter().enumerate() {
            assert_eq!(*result, results[0], "seed {seed}, way {way}: {cells:?}");
        }
    }
    assert!(compared > 700, "only {compared} compared");
    assert!(circular > 150, "only {circular} with a circle");
}

// The numbers feed the two arrays only through plain formulas, and nothing but the arrays reads
// what they spill.
#[test]
fn zz_edits_of_what_feeds_two_arrays_give_what_a_full_evaluation_does() {
    let (mut circular, mut apart) = (0, 0);
    for seed in 0..400 {
        let mut random = Random(seed);
        let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        set(&mut model, "H5", "=H4+1");
        for row in 1..=2 {
            let (at, first, second) = (random.cell(), random.cell(), random.cell());
            set(
                &mut model,
                &format!("G{row}"),
                &format!("=IF(H{row}>1,{first},{second}+H3)"),
            );
            let size = format!("MAX(1,MIN(3,G{row}))");
            let array = match random.below(2) {
                0 => format!("=SEQUENCE({size})"),
                _ => format!("=SEQUENCE(1,{size})"),
            };
            set(&mut model, &at, &array);
        }
        for _ in 0..12 {
            let row = 1 + random.below(4);
            let before = evaluations(&model);
            set(&mut model, &format!("H{row}"), &random.below(4).to_string());
            let is_apart = row == 4;
            apart += u32::from(is_apart && evaluations(&model) - before <= 1);
            let shown = texts(&model);
            circular += u32::from(shown.iter().any(|text| text == "#CIRC!"));
            assert_eq!(shown, texts(&evaluated_again(&model)), "seed {seed}");
        }
    }
    assert!(circular > 200, "only {circular} with a circle");
    assert!(apart > 200, "only {apart} incremental");
}

#[test]
fn zz_depth_50() {
    let cells: Vec<(String, String)> = (0..50)
        .map(|place| 1 + 3 * place)
        .map(|row| (format!("A{row}"), format!("=SEQUENCE(MAX(2,A{}))", row + 4)))
        .collect();
    assert_eq!(shown(&evaluated_at_once(&cells), "A2"), "2");
}

#[test]
fn zz_depth_75() {
    let cells: Vec<(String, String)> = (0..75)
        .map(|place| 1 + 3 * place)
        .map(|row| (format!("A{row}"), format!("=SEQUENCE(MAX(2,A{}))", row + 4)))
        .collect();
    assert_eq!(shown(&evaluated_at_once(&cells), "A2"), "2");
}

#[test]
fn zz_depth_100() {
    let cells: Vec<(String, String)> = (0..100)
        .map(|place| 1 + 3 * place)
        .map(|row| (format!("A{row}"), format!("=SEQUENCE(MAX(2,A{}))", row + 4)))
        .collect();
    assert_eq!(shown(&evaluated_at_once(&cells), "A2"), "2");
}

#[test]
fn zz_depth_150() {
    let cells: Vec<(String, String)> = (0..150)
        .map(|place| 1 + 3 * place)
        .map(|row| (format!("A{row}"), format!("=SEQUENCE(MAX(2,A{}))", row + 4)))
        .collect();
    assert_eq!(shown(&evaluated_at_once(&cells), "A2"), "2");
}

#[test]
fn zz_depth_200() {
    let cells: Vec<(String, String)> = (0..200)
        .map(|place| 1 + 3 * place)
        .map(|row| (format!("A{row}"), format!("=SEQUENCE(MAX(2,A{}))", row + 4)))
        .collect();
    assert_eq!(shown(&evaluated_at_once(&cells), "A2"), "2");
}

#[test]
fn zz_depth_250() {
    let cells: Vec<(String, String)> = (0..250)
        .map(|place| 1 + 3 * place)
        .map(|row| (format!("A{row}"), format!("=SEQUENCE(MAX(2,A{}))", row + 4)))
        .collect();
    assert_eq!(shown(&evaluated_at_once(&cells), "A2"), "2");
}

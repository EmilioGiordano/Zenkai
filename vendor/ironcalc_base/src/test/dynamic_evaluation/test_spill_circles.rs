#![allow(clippy::unwrap_used)]

use crate::UserModel;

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
fn an_array_over_a_cell_its_size_depends_on_is_a_circle() {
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
fn an_array_that_no_other_reads_is_a_circle_too() {
    let model = with_one_result(&[("C8", "=3+E10"), ("E8", "=SEQUENCE(C8)")]);
    assert_eq!(shown(&model, "E8"), "#CIRC!");
    assert_eq!(shown(&model, "C8"), "#CIRC!");
    assert_eq!(shown(&model, "E10"), "");
}

#[test]
fn arrays_that_size_each_other_give_one_result() {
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
    ] {
        with_one_result(&cells);
    }
}

#[test]
fn an_array_that_now_reads_a_cell_it_gives_up_is_no_circle() {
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
fn an_edit_where_a_circular_array_would_spill_reaches_it() {
    let mut model = with_one_result(&[("C8", "=3+E10"), ("E8", "=SEQUENCE(C8)")]);
    set(&mut model, "E9", "x");
    assert_eq!(shown(&model, "E8"), "#SPILL!");
    set(&mut model, "E9", "");
    assert_eq!(shown(&model, "E8"), "#CIRC!");
}

#[test]
fn without_an_array_in_a_circle_each_formula_is_evaluated_once() {
    let cells = [
        // Before the array it reads.
        ("A1", "=SEQUENCE(E3)"),
        ("E1", "=SEQUENCE(3)"),
        ("H1", "=ROW(H1:H4)"),
        ("G1", "=SEQUENCE(ROWS(G1:G5))"),
        // A circle that an array only reads.
        ("A10", "=B10"),
        ("B10", "=A10"),
        ("D8", "=SEQUENCE(IFERROR(A10,2))"),
    ];
    let model = with_one_result(&cells);
    let evaluations = |model: &UserModel| model.get_model().formula_evaluations();
    assert_eq!(evaluations(&evaluated_again(&model)), cells.len() as u64);

    let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
    set(&mut model, "H1", "=ROW(H1:H4)");
    assert_eq!(shown(&model, "H4"), "4");
    assert_eq!(evaluations(&model), 1);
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
fn random_sheets_give_one_result() {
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

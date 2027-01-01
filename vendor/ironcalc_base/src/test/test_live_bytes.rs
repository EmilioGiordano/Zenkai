#![allow(clippy::unwrap_used)]

use std::mem::size_of;

use crate::calc_result::CalcResult;
use crate::expressions::parser::ArrayNode;
use crate::expressions::types::{CellReferenceIndex, CellReferenceRC};
use crate::incremental::Recalculation;
use crate::reference_operand::ReadArgument;
use crate::test::util::{edits_of, new_empty_model};
use crate::Model;

const ROW: usize = size_of::<Vec<ArrayNode>>() + 16;

const fn numbers(rows: usize, columns: usize) -> usize {
    rows * (ROW + columns * size_of::<ArrayNode>())
}

fn text_of(expression: &str, limit: Option<usize>) -> String {
    let mut model = new_empty_model();
    if let Some(limit) = limit {
        model.max_array_bytes = limit;
    }
    for row in 1..=4 {
        for (column, name) in (1..).zip(["A", "B", "C"]) {
            model._set(&format!("{name}{row}"), &(row * 3 - column).to_string());
        }
    }
    model._set("H1", &format!("={expression}"));
    model.evaluate();
    model._get_text("H1")
}

// `most` is what the formula holds when it holds the most.
fn check(cases: &[(&str, usize)]) {
    for (expression, most) in cases {
        let value = text_of(expression, None);
        assert!(!value.starts_with('#'), "{expression} gives {value}");
        assert_eq!(text_of(expression, Some(*most)), value, "{expression}");
        let refused = text_of(expression, Some(most - 1));
        assert_eq!(refused, "#VALUE!", "{expression}");
    }
}

#[test]
fn the_variables_of_a_let_are_held_together() {
    let column = numbers(3, 1);
    check(&[
        (
            "LET(a,{1;2;3},b,{4;5;6},SUM(a)+SUM(b))",
            // Both, and the copy that is added.
            3 * column,
        ),
        ("LET(a,{1;2;3},b,{4;5;6},d,{7;8;9},SUM(d))", 4 * column),
        (
            "LET(a,IF(TRUE,{1;2;3}),b,IF(TRUE,{4;5;6}),SUM(a)+SUM(b))",
            3 * column,
        ),
        // The first LET holds nothing once it ends.
        ("LET(a,{1;2;3},SUM(a))+LET(b,{4;5;6},SUM(b))", 2 * column),
    ]);
}

#[test]
fn the_operands_that_wait_are_held_together() {
    let column = numbers(3, 1);
    check(&[
        ("SUM({1;2;3}+({4;5;6}+({7;8;9}+{1;1;1})))", 5 * column),
        ("SUM((({1;2;3}+{4;5;6})+{7;8;9})+{1;1;1})", 3 * column),
        (
            "SUM(HSTACK({1;2;3},{4;5;6},{7;8;9}))",
            3 * column + numbers(3, 3),
        ),
        ("SUM(VSTACK({1;2;3},{4;5;6},{7;8;9}))", numbers(9, 1)),
    ]);
}

// Those that move their rows hold no copy of them, and the others count it.
#[test]
fn an_array_copied_into_the_result_is_held_twice() {
    let column = numbers(3, 1);
    let table = numbers(2, 3);
    check(&[
        ("SUM(SORT({3;1;2}))", column),
        ("SUM(SORT({3,1,2;4,5,6},1,-1,TRUE))", table),
        ("SUM(SORTBY({3;1;2},{1;3;2}))", 2 * column),
        ("SUM(UNIQUE({3;1;3}))", column),
        ("SUM(UNIQUE({3,1,3;4,5,4},TRUE))", table),
        ("SUM(FILTER({3;1;2},{1;0;1}))", 2 * column),
        ("SUM(FILTER({3,1,2;4,5,6},{1,0,1}))", table + numbers(1, 3)),
        ("SUM(TAKE({3,1,2;4,5,6},-1,2))", table),
        ("SUM(DROP({3,1,2;4,5,6},1,-1))", table),
        ("SUM(TRIMRANGE({3;1;2}))", column),
        ("SUM(ABS({3;1;2}))", column),
        ("SUM(INT({3;1;2}))", column),
        ("SUM(-{3;1;2})", column),
        ("SUM(INDEX({3,1,2;4,5,6},0,2))", table + numbers(2, 1)),
        ("SUM(INDEX({3,1,2;4,5,6},2,0))", table + numbers(1, 3)),
        (
            "SUM(XLOOKUP(1,{3,1,2},{3,1,2;4,5,6}))",
            numbers(1, 3) + table + numbers(2, 1),
        ),
    ]);
    for (expression, value) in [
        ("SUM(SORT({3,1,2;4,5,6},1,-1,TRUE)*{100,10,1})", "786"),
        ("SUM(SORTBY({3;1;2},{1;3;2})*{100;10;1})", "321"),
        ("SUM(UNIQUE({3,1,3;4,5,4},TRUE)*{10,1})", "76"),
        ("SUM(FILTER({3,1,2;4,5,6},{1,0,1})*{10,1})", "78"),
        ("SUM(TAKE({3,1,2;4,5,6},-1,2)*{10,1})", "45"),
        ("SUM(DROP({3,1,2;4,5,6},1,-1)*{10,1})", "45"),
        ("SUM(INDEX({3,1,2;4,5,6},0,2)*{10;1})", "15"),
        ("SUM(XLOOKUP(1,{3,1,2},{3,1,2;4,5,6})*{10;1})", "15"),
        ("SUM(XLOOKUP(1,{3;1},{3,1,2;4,5,6})*{100,10,1})", "456"),
    ] {
        assert_eq!(text_of(expression, None), value, "{expression}");
    }
}

#[test]
fn a_lambda_gives_back_what_each_step_takes() {
    // The elements, the value accumulated, and the larger one made of it.
    let steps = numbers(1, 200);
    let sum = numbers(200, 1) + numbers(201, 1);
    check(&[
        (
            "SUM(REDUCE(0,SEQUENCE(1,200),LAMBDA(all,x,VSTACK(all,x))))",
            steps + sum,
        ),
        (
            "SUM(MAP(SEQUENCE(1000),LAMBDA(x,x+SUM({1,2,3}))))",
            2 * numbers(1000, 1) + numbers(1, 3),
        ),
        (
            "SUM(BYROW(SEQUENCE(1000,2),LAMBDA(r,SUM(r)+SUM({1,2,3}))))",
            numbers(1000, 2) + numbers(1000, 1) + numbers(1, 2) + numbers(1, 3),
        ),
        (
            "SUM(BYCOL(SEQUENCE(2,1000),LAMBDA(c,SUM(c)+SUM({1,2,3}))))",
            // The column is held as `c`, and copied to be added.
            numbers(2, 1000) + numbers(1, 1000) + 2 * numbers(2, 1),
        ),
        (
            "SUM(SCAN(0,SEQUENCE(1000),LAMBDA(all,x,all+x+SUM({1,2,3}))))",
            2 * numbers(1000, 1) + numbers(1, 3),
        ),
        (
            "SUM(MAKEARRAY(1000,1,LAMBDA(r,c,r+SUM({1,2,3}))))",
            numbers(1000, 1) + numbers(1, 3),
        ),
        (
            "SUM(CHOOSE(SEQUENCE(1000,1,1,0),SUM({1,2,3}),2))",
            2 * numbers(1000, 1) + numbers(1, 3),
        ),
    ]);
}

// Ten arguments with room for less than three of them.
#[test]
fn a_function_that_reads_its_arguments_one_by_one_holds_one() {
    let array = "{1;2;3;4;5;6;7;8;9;9;9;9;9;9;9;9;9;9;9;9}";
    let list = [array; 10].join(",");
    let kept = 10 * 20 * size_of::<f64>();
    let limit = numbers(20, 1) + kept;
    assert!(limit < 3 * numbers(20, 1));
    for name in [
        "SUM",
        "AVERAGE",
        "AVERAGEA",
        "COUNT",
        "COUNTA",
        "MAX",
        "MAXA",
        "MIN",
        "MINA",
        "PRODUCT",
        "SUMSQ",
        "AND",
        "OR",
        "XOR",
        "GCD",
        "LCM",
        "CONCAT",
        "STDEV.S",
        "STDEV.P",
        "STDEVA",
        "STDEVPA",
        "VAR.S",
        "VAR.P",
        "VARA",
        "VARPA",
        "DEVSQ",
        "AVEDEV",
        "GEOMEAN",
        "HARMEAN",
        "KURT",
        "SKEW",
        "SKEW.P",
        "MEDIAN",
        "MODE.SNGL",
        "MULTINOMIAL",
        "IMSUM",
        "NPV",
        "TEXTJOIN",
    ] {
        let first = match name {
            "NPV" => "0.1,",
            "TEXTJOIN" => "\"-\",TRUE,",
            _ => "",
        };
        let expression = format!("{name}({first}{list})");
        let value = text_of(&expression, None);
        assert_eq!(text_of(&expression, Some(limit)), value, "{name}");
        if name == "MULTINOMIAL" {
            // Of 200 numbers it is larger than any number can be.
            assert_eq!(value, "#NUM!");
        } else {
            assert!(!value.starts_with('#'), "{name} gives {value}");
        }
    }
}

#[test]
fn an_entry_for_each_blank_is_held() {
    let entries = |count: usize| ROW + count * size_of::<f64>();
    check(&[
        ("MULTINOMIAL(F1:F100,2)", entries(100)),
        (
            "MULTINOMIAL({1,2},F1:F100)",
            entries(100) + 2 * size_of::<f64>(),
        ),
        ("MODE.SNGL(A1:C4,2)", entries(12)),
    ]);
    let mut model = new_empty_model();
    let set_up = |model: &mut Model| {
        for (cell, value) in [
            ("A1", "-100"),
            ("A2", "120"),
            ("B1", "45000"),
            ("B2", "45365"),
        ] {
            model._set(cell, value);
        }
        model._set("D1", "=XIRR(A1:A2,B1:B2)");
        model.evaluate();
    };
    model.max_array_bytes = 2 * entries(2);
    set_up(&mut model);
    assert!(!model._get_text("D1").starts_with('#'));
    let mut model = new_empty_model();
    model.max_array_bytes = 2 * entries(2) - 1;
    set_up(&mut model);
    assert_eq!(model._get_text("D1"), "#VALUE!");
}

#[test]
fn the_error_of_what_takes_too_much_can_be_handled() {
    let limit = Some(2 * numbers(3, 1));
    let too_large = "LET(a,{1;2;3},b,{4;5;6},SUM(a)+SUM(b))";
    assert_eq!(text_of(&format!("IFERROR({too_large},1)"), limit), "1");
    // What was refused is not held after it.
    let next = format!("IFERROR({too_large},SUM({{1;2;3}}+1))");
    assert_eq!(text_of(&next, limit), "9");
}

// COUNT skips an error in an element, and would give a smaller number without a word.
#[test]
fn a_step_that_takes_too_much_refuses_the_whole_function() {
    let limit = Some(numbers(10, 1));
    let large = "SUM(SEQUENCE(IF(x=2,99,1)))";
    for steps in [
        format!("MAP({{1;2;3}},LAMBDA(x,{large}))"),
        format!("BYROW({{1;2;3}},LAMBDA(r,LET(x,SUM(r),{large})))"),
        format!("BYCOL({{1,2,3}},LAMBDA(c,LET(x,SUM(c),{large})))"),
        format!("SCAN(0,{{1;2;3}},LAMBDA(all,x,{large}))"),
        format!("MAKEARRAY(3,1,LAMBDA(x,c,{large}))"),
        "CHOOSE({1;2;1},1,SUM(SEQUENCE(99)))".to_string(),
        "LEFT({\"a\";\"b\"},SUM(SEQUENCE(99)))".to_string(),
        "LET(v,SUM(SEQUENCE(99)),MAP({1;2;3},LAMBDA(x,x+v)))".to_string(),
    ] {
        // One -1 for the function, and not one for each element.
        let handled = format!("SUM(IFERROR({steps},-1))");
        assert_ne!(text_of(&handled, None), "-1", "{steps}");
        assert_eq!(text_of(&handled, limit), "-1", "{steps}");
        assert_eq!(
            text_of(&format!("SUM({steps})"), limit),
            "#VALUE!",
            "{steps}"
        );
        for count in ["COUNT", "COUNTA"] {
            let counted = text_of(&format!("{count}({steps})"), limit);
            assert_eq!(counted, "#VALUE!", "{count} of {steps}");
        }
    }
    for (steps, count) in [
        // An error of the data stays in its element.
        ("MAP({1;2;3},LAMBDA(x,IF(x=2,VALUE(\"a\"),x)))", "2"),
        ("CHOOSE({1;2;1},1,VALUE(\"a\"))", "2"),
        // So does what a step gives in place of what it refused.
        (
            "MAP({1;2;3},LAMBDA(x,IFERROR(SUM(SEQUENCE(IF(x=2,99,1))),VALUE(\"a\"))))",
            "2",
        ),
        (
            "MAP({1;2;3},LAMBDA(x,IFERROR(SUM(SEQUENCE(IF(x=2,99,1))),7)))",
            "3",
        ),
    ] {
        assert_eq!(text_of(&format!("COUNT({steps})"), limit), count, "{steps}");
    }
}

// Whatever the functions around it make of the error: some skip it, and some give a value for it.
#[test]
fn a_refused_array_never_gives_another_value() {
    let limit = Some(numbers(10, 1));
    for expression in [
        // Its size is that of the branch refused, though no element is read from it.
        "SUM(IF({TRUE,TRUE},{1,2},SEQUENCE(99)))",
        "SUM(IFERROR({1,2},SEQUENCE(99)))",
        "AVERAGE(IF({TRUE,TRUE},{1,2},SEQUENCE(99)))",
        "AND(IF({TRUE,TRUE},{1,2},SEQUENCE(99)))",
        "OR(CHOOSE(1,ISNUMBER(SUM(SEQUENCE(99)))))",
        "XOR(IFS(ISNUMBER(SUM(SEQUENCE(99))),TRUE,TRUE,FALSE))",
        "COUNT(SUM(SEQUENCE(99)))",
        "COUNTA(SEQUENCE(99))",
        "TYPE(SEQUENCE(99))",
        "ISNUMBER(SUM(SEQUENCE(99)))",
        "IF(ISNUMBER(SUM(SEQUENCE(99))),1,2)",
        "IFNA(SUM(SEQUENCE(99)),1)",
        "SUMPRODUCT(--ISNUMBER(MAP({1;2;3},LAMBDA(x,SUM(SEQUENCE(IF(x=2,99,1)))))))",
        "SUM(MAP({1;2;3},LAMBDA(x,COUNT(SEQUENCE(IF(x=2,99,1))))))",
        "REDUCE(0,{1;2;3},LAMBDA(all,x,all+COUNT(SEQUENCE(IF(x=2,99,1)))))",
        "SUM(SCAN(0,{1;2;3},LAMBDA(all,x,all+COUNT(SEQUENCE(IF(x=2,99,1))))))",
        "LET(v,SEQUENCE(99),COUNT(v))",
        "LET(v,COUNT(SEQUENCE(99)),w,v+1,w*2)",
        "LAMBDA(v,COUNT(v))(SEQUENCE(99))",
    ] {
        let value = text_of(expression, None);
        assert!(!value.starts_with('#'), "{expression} gives {value}");
        assert_eq!(text_of(expression, limit), "#VALUE!", "{expression}");
        for (handled, value) in [
            (format!("IFERROR({expression},-1)"), "-1"),
            (format!("IF(ISERROR({expression}),-1,0)"), "-1"),
            (format!("IF(ISERR({expression}),-1,0)"), "-1"),
            (format!("ERROR.TYPE({expression})"), "3"),
            (format!("LET(z,{expression},IFERROR(z,-1))"), "-1"),
            (format!("LAMBDA(z,IFERROR(z,-1))({expression})"), "-1"),
        ] {
            assert_eq!(text_of(&handled, limit), value, "{handled}");
        }
    }
}

#[test]
fn a_refused_array_that_nothing_reads_changes_nothing() {
    let limit = Some(numbers(10, 1));
    for expression in [
        "IF(FALSE,SUM(SEQUENCE(99)),5)",
        "LET(v,SUM(SEQUENCE(99)),5)",
        "LET(v,SEQUENCE(99),IF(FALSE,SUM(v),5))",
        "LET(v,SEQUENCE(99),w,COUNT(v),5)",
        "LAMBDA(v,5)(SEQUENCE(99))",
    ] {
        assert_eq!(text_of(expression, limit), "5", "{expression}");
    }
}

#[test]
fn a_branch_that_is_refused_does_not_change_the_size_of_the_result() {
    let table = "(A1:C4+0)";
    let expression = format!(
        "IF(MAP({{8,1,6}},LAMBDA(v,v+SUMPRODUCT({table},({table}*2))))>2,\
         ({{1,2,3}}+SUM(BYROW({table},LAMBDA(r,SUM(r)+SUM({{5,6,5;3,8,2;3,4,5;8,9,8}},(A1:C1+0)))))),\
         ({table}+{{8,4,3;7,8,3;3,8,4;4,2,5}}))"
    );
    let stacked = format!("SUM(VSTACK({expression},{expression}))");
    assert_eq!(text_of(&stacked, None), "8256");
    assert_eq!(text_of(&stacked, Some(2016)), "8256");
    assert_eq!(text_of(&stacked, Some(2015)), "#VALUE!");
}

#[test]
fn a_name_whose_array_is_refused_is_refused_each_time() {
    let mut model = new_empty_model();
    model.max_array_bytes = numbers(10, 1);
    model
        .new_defined_name("many", None, "=COUNT(SEQUENCE(99))")
        .unwrap();
    model
        .new_defined_name("both", None, "=IFERROR(many,1)+many")
        .unwrap();
    model._set("A1", "=both");
    model._set("A2", "=IFERROR(many,1)+IFERROR(many,2)");
    model._set("A3", "=IFERROR(both,4)");
    model.evaluate();
    let values = ["A1", "A2", "A3"].map(|cell| model._get_text(cell));
    assert_eq!(values, ["#VALUE!", "3", "4"]);
}

// The cell that is refused is not a step of the formula that reads it: as with any other error of
// a cell, and whichever of the two is calculated first.
#[test]
fn a_refused_cell_is_an_error_of_the_data() {
    let mut model = new_empty_model();
    model.max_array_bytes = 6 * numbers(3, 1);
    let reader = "=COUNT(MAP({1;2;3},LAMBDA(x,IF(x=2,$B$5,x))))";
    model._set("A1", reader);
    model._set("B5", "=SUM(SEQUENCE(99))");
    model._set("A9", reader);
    model.evaluate();
    let values = ["A1", "B5", "A9"].map(|cell| model._get_text(cell));
    assert_eq!(values, ["2", "#VALUE!", "2"]);
}

#[test]
fn an_error_function_over_several_areas_takes_the_refusal() {
    let areas = "OFFSET(A1,IF(SUM(SEQUENCE(99))>0,{0,1,2},0),0)";
    let limit = Some(numbers(10, 1));
    let count = format!("COUNTA(IFERROR({areas},7))");
    assert_eq!(text_of(&count, None), "3");
    assert_eq!(text_of(&count, limit), "1");
    let sum = format!("SUM(IFERROR({areas},7))");
    assert_eq!(text_of(&sum, None), "21");
    assert_eq!(text_of(&sum, limit), "7");
    let passed_on = format!("COUNTA(IFNA({areas},7))");
    assert_eq!(text_of(&passed_on, None), "3");
    assert_eq!(text_of(&passed_on, limit), "#VALUE!");
}

#[test]
fn a_range_too_large_to_spill_refuses_only_its_cell() {
    let mut model = new_empty_model();
    model.max_array_bytes = numbers(10, 1);
    model._set("A1", "=SUM({1;2})+COUNT(E1)");
    model._set("C1", "7");
    model._set("E1", "=$C$1:$C$99");
    model._set("G1", "=SUM({1;2})+COUNT(E1)");
    model._set("I1", "=$C$1:$C$2");
    model.evaluate();
    let values = ["A1", "E1", "E2", "G1", "I1"].map(|cell| model._get_text(cell));
    assert_eq!(values, ["3", "#VALUE!", "", "3", "7"]);
}

#[test]
fn a_refusal_comes_and_goes_as_its_cells_change() {
    let mut model = new_empty_model();
    model.max_array_bytes = 2 * numbers(3, 1);
    // Refused while E1 is not over 1, then what reads it, and one refused while E2 is over 1.
    model._set("B5", "=SUM({1;2;3}+IF(E1>1,0,{4;5;6}))");
    model._set("A1", "=SUM({1;2;3})+IFERROR(B5,100)");
    model._set("C1", "=COUNT(B5)+E2");
    model._set("D5", "=COUNT({1;2;3}+IF(E2>1,{4;5;6},0))");
    model.evaluate_indexed();
    let values = |model: &Model| ["B5", "A1", "C1", "D5"].map(|cell| model._get_text(cell));
    assert_eq!(values(&model), ["#VALUE!", "106", "0", "3"]);
    for (first, second, expected) in [
        ("2", "0", ["6", "12", "1", "3"]),
        ("0", "5", ["#VALUE!", "106", "5", "#VALUE!"]),
        ("2", "5", ["6", "12", "6", "#VALUE!"]),
        ("2", "1", ["6", "12", "2", "3"]),
    ] {
        model._set("E1", first);
        model._set("E2", second);
        model.evaluate_incremental(&edits_of(&[(0, 1, 5), (0, 2, 5)]));
        assert_eq!(model.last_recalculation(), Recalculation::Incremental);
        assert_eq!(values(&model), expected, "after {first} and {second}");
        model.evaluate();
        assert_eq!(values(&model), expected, "in full for {first} and {second}");
        model.evaluate_indexed();
    }
}

// AVERAGE, AND, OR and XOR read the cell that a function gives, and not its value.
#[test]
fn an_argument_read_as_a_cell_holds_what_any_other_does() {
    let column = numbers(3, 1);
    check(&[
        (
            "AVERAGE(IF({TRUE;TRUE;TRUE},{1;2;3}),IF({TRUE;TRUE;TRUE},{4;5;6}))",
            3 * column,
        ),
        (
            "AND(IF({TRUE;TRUE;TRUE},{1;2;3}),IF({TRUE;TRUE;TRUE},{4;5;6}))",
            3 * column,
        ),
        ("AVERAGE(CHOOSE(1,{1;2;3}),CHOOSE(1,{4;5;6}))", column),
        ("OR(CHOOSE(1,{1;2;3}),CHOOSE(1,{4;5;6}))", column),
        (
            "XOR(INDEX({1,2;3,4;5,6},0,1),INDEX({1,2;3,4;5,6},0,2))",
            numbers(3, 2) + column,
        ),
        (
            "AVERAGE(XLOOKUP(2,{1,2,3},{1,2,3;4,5,6}),XLOOKUP(3,{1,2,3},{1,2,3;4,5,6}))",
            numbers(1, 3) + numbers(2, 3) + numbers(2, 1),
        ),
    ]);
}

// Each way a function has to read an argument.
const READINGS: [(&str, ReadArgument<'static>); 5] = [
    ("the value", Model::evaluate_node_in_context),
    ("the noted cell", Model::evaluate_to_noted_cell),
    ("the argument", Model::evaluate_argument),
    ("the operand", Model::evaluate_reference_operand),
    ("the first cells", Model::read_first_cells),
];

fn read_with(
    read: ReadArgument<'static>,
    expression: &str,
    limit: Option<usize>,
) -> (CalcResult, Model<'static>) {
    let mut model = new_empty_model();
    if let Some(limit) = limit {
        model.max_array_bytes = limit;
    }
    model._set("B2", "5");
    model
        .new_defined_name("Several", None, "{1;2;3}+{4;5;6}")
        .unwrap();
    let context = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 9,
        column: 9,
    };
    let node = model.parse_internal_formula(expression, &context);
    let cell = CellReferenceIndex {
        sheet: 0,
        row: 9,
        column: 9,
    };
    let value = read(&mut model, &node, cell);
    (value, model)
}

// What is left counted would be taken from the arguments that follow.
#[test]
fn every_way_to_read_an_argument_leaves_only_its_value() {
    for expression in [
        "{1;2;3}+{4;5;6}",
        "IF({TRUE;FALSE;TRUE},{1;2;3},{4;5;6})",
        "IF(SUM({1;2})=3,{1;2;3}+{4;5;6})",
        "IFS(SUM({1;2})>9,1,TRUE,{1;2;3}+{4;5;6})",
        "SWITCH(SUM({1;2}),3,{1;2;3}+{4;5;6})",
        "CHOOSE({1;2;1},4,5)",
        "CHOOSE(SUM({1;0}),{1;2;3}+{4;5;6})",
        "INDEX({1,2;3,4},0,1)",
        "INDEX({1,2;3,4},2,1)",
        "INDEX(A1:C4,SUM({1;1}),2)",
        "XLOOKUP(2,{1,2,3},{1,2,3;4,5,6})",
        "XLOOKUP(2,{1,2,3},A1:C4)",
        "IFERROR(IF({TRUE;FALSE},{1;2},{3;4}),0)",
        "LET(v,{1;2;3},v+{4;5;6})",
        "Several",
        "IF(TRUE,Several)",
        "IF(TRUE,OFFSET(A1,{0,1,2},0))",
        "OFFSET(A1,{0,1,2},0)",
        "LET(v,{1;2;3},IF(TRUE,v+{4;5;6}))",
        "INDEX(IF(TRUE,{1,2;3,4}),0,1)",
        "@{1;2;3}",
        "@IF(TRUE,{1;2;3}+{4;5;6})",
        "@Several",
        "INDEX(@Several,1)",
    ] {
        for (way, read) in READINGS {
            let (value, model) = read_with(read, expression, None);
            let held = match &value {
                CalcResult::Array(rows) => numbers(rows.len(), rows[0].len()),
                _ => 0,
            };
            assert_eq!(model.live_bytes, held, "{way} of {expression}");
        }
    }
}

#[test]
fn every_way_to_read_an_argument_keeps_a_refusal() {
    let limit = Some(numbers(10, 1));
    for expression in [
        "IF({TRUE,TRUE},{1,2},SEQUENCE(99))",
        "IF(ISNUMBER(SUM(SEQUENCE(99))),A1,B2)",
        "IFS(ISNUMBER(SUM(SEQUENCE(99))),A1,TRUE,B2)",
        "SWITCH(COUNT(SUM(SEQUENCE(99))),1,A1,B2)",
        "CHOOSE(1+COUNT(SUM(SEQUENCE(99))),B2,A1)",
        "INDEX(A1:C4,2,1+COUNT(SEQUENCE(99))/99)",
        "LET(v,SEQUENCE(99),IF(TRUE,SUM(v)))",
        "@SEQUENCE(99)",
        "XLOOKUP(COUNT(SUM(SEQUENCE(99))),{1,0},A2:B2)",
    ] {
        for (way, read) in READINGS {
            let (_, model) = read_with(read, expression, limit);
            assert!(model.is_array_refused, "{way} of {expression}");
            let taken = format!("IFERROR({expression},7)");
            let (value, model) = read_with(read, &taken, limit);
            assert!(!model.is_array_refused, "{way} of {taken}");
            assert!(
                matches!(value, CalcResult::Number(number) if number == 7.0),
                "{way} of {taken}"
            );
        }
    }
}

// Each formula fits, and not the two together: what a cell gives does not depend on which other
// one it is calculated for.
#[test]
fn a_formula_does_not_count_what_the_one_that_reads_it_holds() {
    let heavy = "=SUM({1;2;3}+{4;5;6})";
    let reader = |cell: &str| format!("=SUM({{1;2;3}}*{cell})");
    let mut model = new_empty_model();
    model.max_array_bytes = 3 * numbers(3, 1);
    model._set("A1", &reader("B5"));
    model._set("B5", heavy);
    model._set("A9", &reader("B5"));
    model._set("C5", "=B5+SUM({1;2;3}+{1;1;1})+E1");
    model.evaluate_indexed();
    let values = |model: &Model| ["A1", "B5", "A9", "C5"].map(|cell| model._get_text(cell));
    assert_eq!(values(&model), ["126", "21", "126", "30"]);
    model._set("E1", "1");
    model.evaluate_incremental(&edits_of(&[(0, 1, 5)]));
    assert_eq!(model.last_recalculation(), Recalculation::Incremental);
    assert_eq!(values(&model), ["126", "21", "126", "31"]);
}

// A cell that gives a range makes an array of it, which is not of the formula that reads it.
#[test]
fn the_cells_that_spill_a_range_leave_nothing_behind() {
    let mut model = new_empty_model();
    model.max_array_bytes = 4 * numbers(3, 1);
    model._set("A1", "=LET(v,{1;2;3},SUM(E1:N3)+SUM(v))");
    for (column, value) in [("C1", "1"), ("C2", "2"), ("C3", "3")] {
        model._set(column, value);
    }
    for column in ["E", "F", "G", "H", "I", "J", "K", "L", "M", "N"] {
        model._set(&format!("{column}1"), "=$C$1:$C$3");
    }
    model.evaluate();
    assert_eq!(model._get_text("A1"), "66");
}

struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }
}

// A formula and what it should take: worked out here from its parts, and not from the count.
#[derive(Clone)]
struct Part {
    text: String,
    rows: usize,
    columns: usize,
    // While it is evaluated, its value included.
    most: usize,
}

impl Part {
    fn held(&self) -> usize {
        numbers(self.rows, self.columns)
    }
}

struct Formulas {
    random: Random,
    rows: usize,
    columns: usize,
    variables: Vec<Part>,
    named: usize,
}

impl Formulas {
    fn name(&mut self) -> String {
        self.named += 1;
        format!("v_{}", self.named)
    }

    fn leaf(&mut self) -> Part {
        if !self.variables.is_empty() && self.random.below(2) == 0 {
            let index = self.random.below(self.variables.len());
            return self.variables[index].clone();
        }
        let (rows, columns) = match self.random.below(4) {
            0 => (self.rows, 1),
            1 => (1, self.columns),
            _ => (self.rows, self.columns),
        };
        let text = if self.random.below(3) == 0 {
            let last = ["A", "B", "C"][columns - 1];
            format!("(A1:{last}{rows}+0)")
        } else {
            let row = |random: &mut Random| {
                let cells: Vec<String> = (0..columns)
                    .map(|_| (random.below(9) + 1).to_string())
                    .collect();
                cells.join(",")
            };
            let rows: Vec<String> = (0..rows).map(|_| row(&mut self.random)).collect();
            format!("{{{}}}", rows.join(";"))
        };
        Part {
            text,
            rows,
            columns,
            most: numbers(rows, columns),
        }
    }

    fn array(&mut self, depth: usize) -> Part {
        if depth == 0 {
            return self.leaf();
        }
        let depth = depth - 1;
        match self.random.below(8) {
            0 | 1 => {
                let left = self.array(depth);
                let right = self.array(depth);
                let rows = left.rows.max(right.rows);
                let columns = left.columns.max(right.columns);
                let both = left.held() + right.held();
                let sign = ["+", "-", "*"][self.random.below(3)];
                Part {
                    text: format!("({}{sign}{})", left.text, right.text),
                    rows,
                    columns,
                    most: left
                        .most
                        .max(left.held() + right.most)
                        .max(both + numbers(rows, columns)),
                }
            }
            2 => {
                let array = self.array(depth);
                let (one, one_most) = self.one(depth);
                Part {
                    text: format!("({}+{one})", array.text),
                    most: array.most.max(array.held() + one_most),
                    ..array
                }
            }
            3 => {
                let array = self.array(depth);
                Part {
                    text: format!("(-{})", array.text),
                    ..array
                }
            }
            4 => {
                let condition = self.array(depth);
                let yes = self.array(depth);
                let no = self.array(depth);
                let rows = condition.rows.max(yes.rows).max(no.rows);
                let columns = condition.columns.max(yes.columns).max(no.columns);
                let read = condition.held() + yes.held();
                Part {
                    text: format!("IF({}>2,{},{})", condition.text, yes.text, no.text),
                    rows,
                    columns,
                    most: condition
                        .most
                        .max(condition.held() + yes.most)
                        .max(read + no.most)
                        .max(read + no.held() + numbers(rows, columns)),
                }
            }
            5 => {
                let value = self.array(depth);
                let name = self.name();
                self.variables.push(Part {
                    text: name.clone(),
                    most: value.held(),
                    ..value.clone()
                });
                let body = self.array(depth);
                self.variables.pop();
                Part {
                    text: format!("LET({name},{},{})", value.text, body.text),
                    rows: body.rows,
                    columns: body.columns,
                    most: value.most.max(value.held() + body.most),
                }
            }
            6 => {
                let value = self.array(depth);
                Part {
                    text: format!("IF(TRUE,{},0)", value.text),
                    ..value
                }
            }
            _ => {
                let elements = self.array(depth);
                let (one, one_most) = self.one(depth);
                let name = self.name();
                Part {
                    text: format!("MAP({},LAMBDA({name},{name}+{one}))", elements.text),
                    most: elements.most.max(2 * elements.held() + one_most),
                    ..elements
                }
            }
        }
    }

    // One number, and what is held while it is worked out.
    fn one(&mut self, depth: usize) -> (String, usize) {
        let first = self.array(depth);
        match self.random.below(9) {
            0 => {
                let second = self.array(depth);
                let text = format!("SUM({},{})", first.text, second.text);
                (text, first.most.max(second.most))
            }
            1 => {
                let second = Part {
                    text: format!("({}*2)", first.text),
                    ..first.clone()
                };
                let kept = first.rows * (ROW + first.columns * size_of::<f64>());
                let text = format!("SUMPRODUCT({},{})", first.text, second.text);
                let most = first.most.max(first.held() + kept);
                (text, most.max(kept + most))
            }
            2 => {
                let most = first.most.max(first.held() + first.most);
                let stacked = numbers(first.rows, 2 * first.columns);
                let text = format!("SUM(HSTACK({0},{0}))", first.text);
                (text, most.max(2 * first.held() + stacked))
            }
            3 => {
                let most = first.held() + first.most;
                let stacked = numbers(2 * first.rows, first.columns);
                (
                    format!("SUM(VSTACK({0},{0}))", first.text),
                    most.max(stacked),
                )
            }
            4 => {
                let (all, x) = (self.name(), self.name());
                let elements = first.rows * first.columns;
                let text = format!(
                    "SUM(REDUCE(0,{},LAMBDA({all},{x},VSTACK({all},{x}))))",
                    first.text
                );
                let last = numbers(elements, 1) + numbers(elements + 1, 1);
                (text, first.most.max(first.held() + last))
            }
            5 => {
                let row = self.name();
                let (one, one_most) = self.one(0);
                let text = format!("SUM(BYROW({},LAMBDA({row},SUM({row})+{one})))", first.text);
                let read = numbers(1, first.columns);
                let body = read + read.max(one_most);
                let most = first.held() + numbers(first.rows, 1) + body;
                (text, first.most.max(most))
            }
            // These give a number for an error too.
            6 => (format!("COUNT({})", first.text), first.most),
            7 => (format!("IF(ISNUMBER(SUM({})),2,1)", first.text), first.most),
            _ => (format!("SUM({})", first.text), first.most),
        }
    }
}

// With just the room it takes a formula gives what it gives without a limit: nothing is counted
// after it is let go, which would refuse formulas that fit. With less it never gives another value.
#[test]
fn random_formulas_take_what_their_parts_take() {
    let mut refusals = 0;
    for seed in [0x9E37_79B9_7F4A_7C15, 0x2545_F491_4F6C_DD1D, 7, 810] {
        let mut formulas = Formulas {
            random: Random(seed),
            rows: 0,
            columns: 0,
            variables: Vec::new(),
            named: 0,
        };
        for _ in 0..200 {
            formulas.rows = 2 + formulas.random.below(3);
            formulas.columns = 2 + formulas.random.below(2);
            let (expression, most) = formulas.one(2);
            let value = text_of(&expression, None);
            assert!(!value.starts_with('#'), "{expression} gives {value}");
            assert_eq!(text_of(&expression, Some(most)), value, "{expression}");
            let below = formulas.random.below(most);
            for limit in [most - 1, most * 3 / 4, most / 2, most / 4, below] {
                // The part refused can be a variable that nothing reads.
                let refused = text_of(&expression, Some(limit));
                assert!(
                    refused == "#VALUE!" || refused == value,
                    "{expression} within {limit} gives {refused}"
                );
                let is_refused = refused == "#VALUE!";
                refusals += usize::from(is_refused);
                let taken = text_of(&format!("IFERROR({expression},\"taken\")"), Some(limit));
                let expected = if is_refused { "taken" } else { value.as_str() };
                assert_eq!(taken, expected, "{expression} within {limit}");
            }
        }
    }
    assert!(refusals > 3000, "only {refusals} are refused");
}

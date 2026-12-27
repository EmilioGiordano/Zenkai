#![allow(clippy::unwrap_used)]

use std::mem::size_of;

use crate::cf_types::CfRuleInput;
use crate::expressions::parser::{ArrayNode, NamedVariable, Node};
use crate::expressions::types::Area;
use crate::incremental::Recalculation;
use crate::lambda_use::{Lambda, LambdaUse};
use crate::model::Model;
use crate::test::util::new_empty_model;
use crate::types::Dxf;
use crate::user_model::recalculation::PendingRecalculation;
use crate::UserModel;

const ENDLESS: &str = "=LET(f,LAMBDA(g,g(g)),f(f))";

// Calls itself `n` times after the first, and gives the sum of 1 to `n`.
fn sum_to(n: u32) -> String {
    format!("=LET(f,LAMBDA(g,n,IF(n=0,0,n+g(g,n-1))),f(f,{n}))")
}

fn define(model: &mut Model, names: &[(&str, &str)]) {
    for (name, formula) in names {
        model.new_defined_name(name, None, formula).unwrap();
    }
}

fn text_of(model: &mut Model, formula: &str) -> String {
    model._set("A1", formula);
    model.evaluate();
    model._get_text("A1")
}

#[test]
fn a_recursion_without_end_gives_num() {
    let formulas = [
        ENDLESS,
        "=LET(a,LAMBDA(p,q,q(p,q)),b,LAMBDA(p,q,p(p,q)),a(a,b))",
        "=LET(f,LAMBDA(g,x,g(g,g(g,x))),f(f,1))",
        "=LET(f,LAMBDA(g,x,g(g,x)+g(g,x)),f(f,1))",
        "=LET(f,LAMBDA(g,n,IF(n=0,0,ABS(ROUND(SUM(MAX(1+g(g,n-1),2)),0)))),f(f,-1))",
        "=LAMBDA(g,g(g))(LAMBDA(g,g(g)))",
    ];
    for formula in formulas {
        let mut model = new_empty_model();
        assert_eq!(text_of(&mut model, formula), "#NUM!", "{formula}");
    }
}

#[test]
fn a_name_that_calls_itself_without_end_gives_num() {
    let mut model = new_empty_model();
    define(
        &mut model,
        &[
            ("again", "=LAMBDA(x,again(x))"),
            ("ping", "=LAMBDA(x,pong(x)+1)"),
            ("pong", "=LAMBDA(x,ping(x)+1)"),
        ],
    );
    assert_eq!(text_of(&mut model, "=again(1)"), "#NUM!");
    assert_eq!(text_of(&mut model, "=ping(1)"), "#NUM!");
}

#[test]
fn a_recursion_without_end_through_an_array_function_gives_num() {
    let bodies = [
        "SUM(MAP(SEQUENCE(2),LAMBDA(y,over(y))))",
        "REDUCE(0,SEQUENCE(2),LAMBDA(total,y,over(y)))",
        "SUM(SCAN(0,SEQUENCE(2),LAMBDA(total,y,over(y))))",
        "SUM(BYROW(SEQUENCE(2),LAMBDA(line,over(1))))",
        "SUM(BYCOL(SEQUENCE(1,2),LAMBDA(line,over(1))))",
        "SUM(MAKEARRAY(1,2,LAMBDA(i,j,over(i))))",
    ];
    for body in bodies {
        let mut model = new_empty_model();
        define(&mut model, &[("over", &format!("=LAMBDA(x,{body})"))]);
        assert_eq!(text_of(&mut model, "=over(1)"), "#NUM!", "{body}");
    }
}

#[test]
fn a_recursion_that_ends_gives_its_value() {
    let mut model = new_empty_model();
    assert_eq!(text_of(&mut model, &sum_to(3_000)), "4501500");
    define(
        &mut model,
        &[("sum_down", "=LAMBDA(n,IF(n=0,0,n+sum_down(n-1)))")],
    );
    assert_eq!(text_of(&mut model, "=sum_down(5000)"), "12502500");
}

#[test]
fn a_lambda_with_more_parameters_nests_less() {
    for (parameters, calls) in [(0, 16_380), (1, 8_190), (2, 5_460), (3, 4_095)] {
        let parameter = NamedVariable {
            name: "x".to_string(),
            id: None,
            is_optional: false,
        };
        let lambda = Lambda::new(vec![parameter; parameters], Node::EmptyArgKind);
        let mut lambda_use = LambdaUse::default();
        for call in 1..=calls {
            assert_eq!(lambda_use.start_call(&lambda), None, "call {call}");
        }
        assert!(lambda_use.start_call(&lambda).is_some(), "{parameters}");
    }
}

#[test]
fn the_depth_allowed_is_exact() {
    let mut model = new_empty_model();
    // 50 calls with two parameters, or 75 with one.
    model.lambda_use.limits.depth = 150;
    assert_eq!(text_of(&mut model, &sum_to(49)), "1225");
    assert_eq!(text_of(&mut model, &sum_to(50)), "#NUM!");
    // The arguments of a call are evaluated before it, so they do not nest.
    let in_arguments = format!(
        "=LET(f,LAMBDA(x,x+1),{}1{})",
        "f(".repeat(80),
        ")".repeat(80)
    );
    assert_eq!(text_of(&mut model, &in_arguments), "81");
}

#[test]
fn a_recursion_that_uses_all_of_its_stack_gives_num() {
    let mut model = new_empty_model();
    model.lambda_use.limits.depth = usize::MAX;
    model.lambda_use.limits.stack_bytes = 32 * 1024 * 1024;
    assert_eq!(text_of(&mut model, ENDLESS), "#NUM!");
    assert_eq!(text_of(&mut model, &sum_to(10)), "55");
}

#[test]
fn names_that_call_the_one_before_twice_end() {
    let mut model = new_empty_model();
    model.lambda_use.limits.calls = 1_000;
    model
        .new_defined_name("twice_0", None, "=LAMBDA(x,x)")
        .unwrap();
    for index in 1..=64 {
        let before = index - 1;
        let formula = format!("=LAMBDA(x,twice_{before}(x)+twice_{before}(x))");
        model
            .new_defined_name(&format!("twice_{index}"), None, &formula)
            .unwrap();
    }
    assert_eq!(text_of(&mut model, "=twice_64(1)"), "#NUM!");
    assert_eq!(text_of(&mut model, "=IFERROR(twice_64(1),5)"), "5");
    // 511 calls.
    assert_eq!(text_of(&mut model, "=twice_8(1)"), "256");
}

#[test]
fn an_array_function_may_call_as_many_times_as_allowed() {
    let mut model = new_empty_model();
    model.lambda_use.limits.calls = 1_000;
    let formula = "=MAKEARRAY(20,50,LAMBDA(i,j,1))";
    assert_eq!(text_of(&mut model, formula), "1");
    assert_eq!(model._get_text("AX20"), "1");
    model.lambda_use.limits.calls = 999;
    for formula in [
        formula,
        "=MAP(SEQUENCE(1000),LAMBDA(x,1))",
        "=BYROW(SEQUENCE(1000),LAMBDA(x,1))",
        "=BYCOL(SEQUENCE(1,1000),LAMBDA(x,1))",
        "=SCAN(0,SEQUENCE(1000),LAMBDA(x,y,1))",
        "=REDUCE(0,SEQUENCE(1000),LAMBDA(x,y,1))",
    ] {
        assert_eq!(text_of(&mut model, formula), "#NUM!", "{formula}");
    }
}

#[test]
fn an_error_caught_inside_the_recursion_does_not_hide_it() {
    let mut model = new_empty_model();
    let inside = "=LET(f,LAMBDA(g,IFERROR(g(g),7)),f(f))";
    assert_eq!(text_of(&mut model, inside), "#NUM!");
    let outside = "=LET(f,LAMBDA(g,g(g)),h,LAMBDA(x,x),IFERROR(f(f),h(7)))";
    assert_eq!(text_of(&mut model, outside), "7");
}

#[test]
fn nested_calls_hold_as_much_as_allowed() {
    let recursion =
        |n: u32| format!("=LET(f,LAMBDA(g,a,n,IF(n=0,SUM(a),g(g,a,n-1))),f(f,SEQUENCE(1000),{n}))");
    let mut model = new_empty_model();
    // Four arrays, and half of one for the bodies.
    model.lambda_use.limits.held_bytes = 4_500 * size_of::<ArrayNode>();
    assert_eq!(text_of(&mut model, &recursion(3)), "500500");
    assert_eq!(text_of(&mut model, &recursion(4)), "#NUM!");
    // A call inside no other is given an array of any size.
    let alone = "=LAMBDA(a,SUM(a))(SEQUENCE(10000))";
    assert_eq!(text_of(&mut model, alone), "50005000");
}

// Six arrays of 1,000 numbers, one after the other, where four fit.
#[test]
fn a_call_that_ended_gives_back_what_its_arguments_held() {
    let mut model = new_empty_model();
    model.lambda_use.limits.held_bytes = 4_500 * size_of::<ArrayNode>();
    let calls = ["h(SEQUENCE(1000))"; 6].join("+");
    let formula = format!("=LET(h,LAMBDA(a,ROWS(a)),f,LAMBDA(g,{calls}),f(f))");
    assert_eq!(text_of(&mut model, &formula), "6000");
}

// Evaluated alone, as the next formula would take the same id and remove what is left.
#[test]
fn a_name_repeated_in_a_let_leaves_no_variable() {
    let mut model = new_empty_model();
    assert_eq!(text_of(&mut model, "=LET(a,SEQUENCE(10),a,1,a)"), "#ERROR!");
    assert!(model.variable_stack.is_empty());
}

#[test]
fn nothing_is_left_after_the_error() {
    for formula in [
        ENDLESS,
        "=LET(f,LAMBDA(g,a,g(g,a)),f(f,SEQUENCE(10)))",
        "=LET(a,SEQUENCE(10),a,1,a)",
    ] {
        let mut model = new_empty_model();
        model._set("A2", &sum_to(10));
        model._set("A3", "=A1");
        assert_ne!(text_of(&mut model, formula), "55", "{formula}");
        assert!(model.variable_stack.is_empty(), "{formula}");
        assert!(model.variable_cells.is_empty(), "{formula}");
        assert!(model.lambdas.is_empty(), "{formula}");
        assert_eq!(model.last_variable_id, 0, "{formula}");
        assert_eq!(model._get_text("A2"), "55", "{formula}");
        assert_eq!(model._get_text("A3"), model._get_text("A1"), "{formula}");

        assert_eq!(text_of(&mut model, &sum_to(10)), "55", "{formula}");
        assert_eq!(model._get_text("A3"), "55", "{formula}");
    }
}

// Whichever of the two is evaluated first.
#[test]
fn a_cell_does_not_share_its_calls_with_the_one_that_reads_it() {
    for (reader, read) in [("A1", "B9"), ("B9", "A1")] {
        let mut model = new_empty_model();
        model.lambda_use.limits.depth = 150;
        model.lambda_use.limits.calls = 60;
        let formula = format!("=LET(f,LAMBDA(g,n,IF(n=0,{read},g(g,n-1))),f(f,40))");
        model._set(reader, &formula);
        model._set(read, &sum_to(40));
        model.evaluate();
        assert_eq!(model._get_text(reader), "820", "{reader}");
        assert_eq!(model._get_text(read), "820", "{read}");
    }
}

// 2^30 calls if each `@` evaluated what it has twice.
#[test]
fn an_implicit_intersection_calls_a_lambda_once() {
    let mut model = new_empty_model();
    model.lambda_use.limits.calls = 100;
    let formula = "=LET(f,LAMBDA(g,n,IF(n=0,5,@g(g,n-1))),f(f,30))";
    assert_eq!(text_of(&mut model, formula), "5");
}

#[test]
fn a_formula_outside_the_cells_has_the_same_limits() {
    let mut model = new_empty_model();
    assert_eq!(model.evaluate_formula(ENDLESS, 0), None);
    assert_eq!(model.evaluate_formula(&sum_to(10), 0), Some(55.0));
}

// 60 calls each time.
#[test]
fn each_formula_outside_the_cells_counts_its_own_calls() {
    let mut model = new_empty_model();
    model.lambda_use.limits.calls = 100;
    for _ in 0..2 {
        assert_eq!(model.evaluate_formula(&sum_to(59), 0), Some(1770.0));
    }
}

#[test]
fn an_evaluation_starts_one_thread_when_there_is_a_lambda() {
    let mut model = UserModel::from_model(new_empty_model());
    model.set_user_input(0, 1, 2, "2").unwrap();
    model.set_user_input(0, 1, 3, "=B1*2").unwrap();
    assert_eq!(model.get_model().lambda_use.stacks_made, 0);

    model.pause_evaluation();
    for row in 2..=50 {
        model
            .set_user_input(0, row, 1, "=LAMBDA(x,x*2)(B1)")
            .unwrap();
    }
    model.resume_evaluation();
    model.evaluate();
    assert_eq!(model.get_model().lambda_use.stacks_made, 1);

    model.set_user_input(0, 1, 2, "3").unwrap();
    assert_eq!(model.get_model().lambda_use.stacks_made, 2);
    assert_eq!(
        model.get_formatted_cell_value(0, 50, 1),
        Ok("6".to_string())
    );
}

// An array of 10,000 numbers takes more than the limit, and the calls of the other cell do not.
#[test]
fn a_cell_does_not_pay_for_the_arrays_of_the_one_that_reads_it() {
    for (reader, read) in [("A1", "B9"), ("B9", "A1")] {
        let mut model = new_empty_model();
        model.lambda_use.limits.held_bytes = 100_000;
        let formula = format!("=LET(x,SEQUENCE(10000),{read}+ROWS(x))");
        model._set(reader, &formula);
        model._set(read, &sum_to(10));
        model.evaluate();
        assert_eq!(model._get_text(read), "55", "{read}");
        assert_eq!(model._get_text(reader), "10055", "{reader}");
    }
}

#[test]
fn a_call_pays_for_every_text_of_its_body() {
    let sum = |text: &str| {
        let mut model = new_empty_model();
        model.lambda_use.limits.held_bytes = 1_000_000;
        let formula = format!("=LET(f,LAMBDA(g,n,IF(n=0,0,IF(FALSE,{text},n+g(g,n-1)))),f(f,50))");
        text_of(&mut model, &formula)
    };
    for (before, after) in [("\"", "\""), ("'", "'!A1"), ("'", "'!A1:B2")] {
        let of_length = |length| format!("{before}{}{after}", "z".repeat(length));
        assert_eq!(sum(&of_length(10)), "1275", "{before}{after}");
        assert_eq!(sum(&of_length(50_000)), "#NUM!", "{before}{after}");
    }
    // A name has at most 255 characters.
    let with_parameters = |length| {
        let names: Vec<String> = (0..100)
            .map(|n| format!("{}_{n}", "z".repeat(length)))
            .collect();
        format!("LAMBDA({},1)", names.join(","))
    };
    assert_eq!(sum(&with_parameters(1)), "1275");
    assert_eq!(sum(&with_parameters(250)), "#NUM!");
}

#[test]
fn an_edit_gives_what_a_full_evaluation_does_near_the_limit() {
    let mut model = new_empty_model();
    model.lambda_use.limits.held_bytes = 100_000;
    // Inside a SUM they give one value, so an edit evaluates them alone.
    model._set("A1", "=SUM(LET(x,SEQUENCE(10000),B1+ROWS(x)))");
    model._set(
        "B1",
        "=SUM(LET(f,LAMBDA(g,n,IF(n=0,0,n+g(g,n-1))),f(f,C1)))",
    );
    model._set("C1", "10");
    let mut model = UserModel::from_model(model);
    model.evaluate();
    let shown = |model: &UserModel| {
        [1, 2].map(|column| model.get_formatted_cell_value(0, 1, column).unwrap())
    };
    assert_eq!(shown(&model), ["10055", "55"]);

    model.set_user_input(0, 1, 3, "5").unwrap();
    assert_eq!(
        model.get_model().last_recalculation(),
        Recalculation::Incremental
    );
    assert_eq!(shown(&model), ["10015", "15"]);
}

#[test]
fn a_rule_with_a_lambda_starts_one_thread_for_all_its_cells() {
    let mut model = new_empty_model();
    let rule = CfRuleInput::Formula {
        formula: "LAMBDA(x,x>0)(A1)".to_string(),
        format: Dxf::default(),
        stop_if_true: false,
    };
    model
        .add_conditional_formatting(0, "A1:A1000", rule)
        .unwrap();
    // As opened from a file: no LAMBDA was parsed before the rule is evaluated.
    let mut model = Model::from_workbook(model.workbook, "en").unwrap();
    assert_eq!(model.lambda_use.stacks_made, 1);
    model.evaluate_conditional_formatting();
    assert_eq!(model.lambda_use.stacks_made, 2);
}

// A formula with 2,000 numbers, which as parsed takes 80 KB at least and 400 KB at most.
fn long_sum() -> String {
    format!("SUM({}1)", "1,".repeat(1_999))
}

#[test]
fn nested_calls_pay_for_the_copies_of_their_bodies() {
    let sum = long_sum();
    let mut model = new_empty_model();
    model.lambda_use.limits.held_bytes = 2 * 1024 * 1024;
    let recursion =
        |n: u32| format!("=LET(f,LAMBDA(g,n,IF(n=0,0,IF(n<0,{sum},g(g,n-1)))),f(f,{n}))");
    assert_eq!(text_of(&mut model, &recursion(1)), "0");
    assert_eq!(text_of(&mut model, &recursion(60)), "#NUM!");

    let by_name = format!("=LAMBDA(n,IF(n=0,0,IF(n<0,{sum},long_down(n-1))))");
    define(&mut model, &[("long_down", &by_name)]);
    assert_eq!(text_of(&mut model, "=long_down(1)"), "0");
    assert_eq!(text_of(&mut model, "=long_down(60)"), "#NUM!");
    // One after the other they hold one copy at a time.
    let in_turn = "=SUM(MAP(SEQUENCE(60),LAMBDA(x,long_down(0)+1)))";
    assert_eq!(text_of(&mut model, in_turn), "60");
}

// The five calls hold six copies of the sum, and the LETs of four of them one more each.
#[test]
fn nested_calls_pay_for_the_copies_of_their_lets() {
    let sum = long_sum();
    let mut model = new_empty_model();
    model.lambda_use.limits.held_bytes = 8 * 2_000 * size_of::<Node>();
    let recursion = |step: &str| format!("=LET(f,LAMBDA(g,n,IF(n=0,0,{step})),f(f,4))");
    let without_let = recursion(&format!("IF(n<0,{sum},g(g,n-1))"));
    assert_eq!(text_of(&mut model, &without_let), "0");
    let with_let = recursion(&format!("LET(a,IF(n<0,{sum},0),g(g,n-1))"));
    assert_eq!(text_of(&mut model, &with_let), "#NUM!");
}

#[test]
fn a_formula_pays_for_the_lambdas_its_calls_return() {
    let mut model = new_empty_model();
    model.lambda_use.limits.held_bytes = 2 * 1024 * 1024;
    let formula = format!("=MAP(SEQUENCE(60),LAMBDA(x,LAMBDA(y,{})))", long_sum());
    assert_eq!(text_of(&mut model, &formula), "#VALUE!");
    assert_eq!(model._get_text("A60"), "#NUM!");
}

// Each read of the name `given` copies its LAMBDA, whose body or parameters are long, and no call
// is made. B9 is evaluated in the middle of A1, and fits by itself.
#[test]
fn a_formula_pays_for_the_lambdas_no_one_calls() {
    let numbers = format!("{{{}1}}", "1,".repeat(999));
    let parameters: Vec<String> = (0..100)
        .map(|n| format!("{}_{n}", "z".repeat(240)))
        .collect();
    for given in [
        format!("=IF(TRUE,LAMBDA(x,{numbers}),0)"),
        format!("=IF(RAND()<2,LAMBDA(x,{numbers}),0)"),
        format!("=IF(TRUE,LAMBDA({},1),0)", parameters.join(",")),
    ] {
        let mut model = new_empty_model();
        model.lambda_use.limits.held_bytes = 10_000 * size_of::<ArrayNode>();
        let twenty_times = format!("={}0", "ISERROR(given)+".repeat(20));
        define(&mut model, &[("given", &given), ("many", &twenty_times)]);
        model._set("A1", "=many+many+many+B9");
        model._set("B9", "=ISERROR(given)+1");
        // What a call defines is dropped with it, so the name is read again after the error.
        model._set(
            "A2",
            "=IFERROR(LAMBDA(y,many+many+many)(1),5)+ISERROR(given)",
        );
        model._set("A3", "=LAMBDA(x,x+1)(6)");
        // An argument is evaluated before the call it is for starts.
        model._set("A4", "=IFERROR(LAMBDA(y,1)(many+many+many),5)");
        model.evaluate();
        let start = &given[..20];
        assert_eq!(model._get_text("A1"), "#NUM!", "{start}");
        assert_eq!(model._get_text("A2"), "5", "{start}");
        assert_eq!(model._get_text("B9"), "1", "{start}");
        assert_eq!(model._get_text("A3"), "7", "{start}");
        assert_eq!(model._get_text("A4"), "#NUM!", "{start}");
    }
}

// More than the addresses a process has.
#[cfg(target_pointer_width = "64")]
#[test]
fn a_smaller_stack_is_used_when_the_large_one_cannot_be_made() {
    let mut model = new_empty_model();
    model.lambda_use.limits.stack_bytes = 1 << 47;
    assert_eq!(text_of(&mut model, &sum_to(100)), "5050");
    assert_eq!(text_of(&mut model, ENDLESS), "#NUM!");
}

// Each of the 40 cells recurses 50 calls deep and reads the next at the end.
#[test]
fn a_chain_of_cells_that_recurse_goes_on_in_another_stack() {
    for backwards in [false, true] {
        let mut model = new_empty_model();
        model.lambda_use.limits.stack_bytes = 4 * 1024 * 1024;
        model.lambda_use.limits.stacks = 64;
        for row in 1..=40 {
            let next = if backwards { row - 1 } else { row + 1 };
            let next = if (1..=40).contains(&next) {
                format!("A{next}")
            } else {
                "7".to_string()
            };
            let formula = format!("=LET(f,LAMBDA(g,n,IF(n=0,{next},g(g,n-1))),f(f,50))");
            model._set(&format!("A{row}"), &formula);
        }
        model.evaluate();
        for row in 1..=40 {
            assert_eq!(model._get_text(&format!("A{row}")), "7", "row {row}");
        }
    }
}

#[test]
fn the_stacks_in_use_at_once_are_limited() {
    let mut model = new_empty_model();
    model.lambda_use.limits.depth = usize::MAX;
    model.lambda_use.limits.stack_bytes = 4 * 1024 * 1024;
    model.lambda_use.limits.stacks = 3;
    assert_eq!(text_of(&mut model, ENDLESS), "#NUM!");
    assert_eq!(model.lambda_use.stacks_made, 3);
}

const FILLED_ROWS: i32 = 300;

fn values_of(model: &UserModel) -> Vec<String> {
    (1..=FILLED_ROWS)
        .flat_map(|row| (1..=4).map(move |column| (row, column)))
        .map(|(row, column)| model.get_formatted_cell_value(0, row, column).unwrap())
        .collect()
}

fn assert_as_in_full(model: &UserModel, step: &str) {
    let mut full = UserModel::from_bytes(&model.to_bytes(), "en").unwrap();
    full.model.lambda_use.limits.depth = model.model.lambda_use.limits.depth;
    full.evaluate();
    assert_eq!(full.model.last_recalculation(), Recalculation::Full);
    assert_eq!(values_of(model), values_of(&full), "{step}");
}

// A formula that has a LAMBDA is never filled as one area. One that hands a function the name of
// one is, and so is one that reads the results of either.
#[test]
fn filled_columns_that_recurse_are_calculated_as_in_full() {
    let sum = "=LET(f,LAMBDA(g,n,IF(n=0,0,n+g(g,n-1))),f(f,A1))";
    let sum_by_name = "=SUM(REDUCE(0,A1:A2,total_down))";
    let endless_by_name = "=SUM(REDUCE(0,A1:A2,over))";
    for (ends, endless, is_one_area, first, changed) in [
        (sum, ENDLESS, false, "1", "45"),
        (sum_by_name, endless_by_name, true, "4", "111"),
    ] {
        let mut model = UserModel::new_empty("model", "en", "UTC", "en").unwrap();
        model.model.lambda_use.limits.depth = 150;
        define(
            &mut model.model,
            &[
                (
                    "total_down",
                    "=LAMBDA(total,n,IF(n=0,total,total_down(total+n,n-1)))",
                ),
                ("over", "=LAMBDA(total,n,over(total,n))"),
            ],
        );
        model.pause_evaluation();
        for row in 1..=FILLED_ROWS {
            let input = (row % 20).to_string();
            model.set_user_input(0, row, 1, &input).unwrap();
        }
        let reader = "=IF(ISERROR(B1),-1,B1)+IF(ISERROR(C1),-2,C1)";
        for (column, formula) in (2..).zip([ends, endless, reader]) {
            model.set_user_input(0, 1, column, formula).unwrap();
        }
        model.resume_evaluation();
        model.evaluate();

        model.pause_evaluation();
        for column in 2..=4 {
            let target = Area {
                sheet: 0,
                row: 2,
                column,
                width: 1,
                height: FILLED_ROWS - 1,
            };
            let is_filled = model.fill_formula((1, column), &target).unwrap();
            assert_eq!(is_filled, is_one_area || column == 4, "column {column}");
            if is_filled {
                continue;
            }
            for row in 2..=FILLED_ROWS {
                let text = model.model.extend_to(0, 1, column, row, column).unwrap();
                model.set_user_input(0, row, column, &text).unwrap();
            }
        }
        let PendingRecalculation::Cells(edits) = &model.pending_recalculation else {
            panic!("the whole workbook is pending");
        };
        assert_eq!(edits.areas.len(), if is_one_area { 3 } else { 1 });
        model.resume_evaluation();
        model.evaluate();

        let text = |model: &UserModel, row, column| {
            model.get_formatted_cell_value(0, row, column).unwrap()
        };
        let assert_step = |model: &UserModel, step: &str| {
            if is_one_area {
                let last = model.model.last_recalculation();
                assert_eq!(last, Recalculation::Incremental, "{step}");
            }
            assert_as_in_full(model, step);
            assert_eq!(text(model, FILLED_ROWS, 3), "#NUM!", "{step}");
        };
        assert_step(&model, "fill");
        assert_eq!(text(&model, 1, 2), first);

        model.set_user_input(0, 150, 1, "-1").unwrap();
        assert_step(&model, "a recursion that no longer ends");
        assert_eq!(text(&model, 150, 2), "#NUM!");
        assert_eq!(text(&model, 150, 4), "-3");
        model.undo().unwrap();
        assert_step(&model, "undo of the input");
        assert_ne!(text(&model, 150, 2), "#NUM!");

        model.set_user_input(0, 150, 1, "9").unwrap();
        assert_step(&model, "another input");
        assert_eq!(text(&model, 150, 2), changed);

        for step in ["undo of the input", "undo of the fill of the reader"] {
            model.undo().unwrap();
            assert_step(&model, step);
        }
        assert_eq!(text(&model, 150, 4), "");
        for step in ["redo of the fill of the reader", "redo of the input"] {
            model.redo().unwrap();
            assert_step(&model, step);
        }
        assert_eq!(text(&model, 150, 2), changed);
    }
}

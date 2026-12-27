#![allow(clippy::unwrap_used)]

use crate::arithmetic::MAX_TEXT_WALKED;
use crate::calc_result::CalcResult;
use crate::expressions::parser::static_analysis::add_implicit_intersection;
use crate::expressions::parser::stringify::{to_english_string, to_excel_string};
use crate::expressions::types::CellReferenceRC;
use crate::functions::one_value::MAX_CELLS_READ;
use crate::model::Model;
use crate::test::util::new_empty_model;

fn model_with_cells() -> Model<'static> {
    let mut model = new_empty_model();
    for row in 1..=9 {
        model._set(&format!("A{row}"), &format!("{row}"));
        model._set(&format!("B{row}"), &format!("{}", row * 10));
        let text = if row % 2 == 1 { "x" } else { "y" };
        model._set(&format!("C{row}"), text);
    }
    for (row, value) in (1..).zip(["10", "40", "90", "160"]) {
        model._set(&format!("D{row}"), value);
    }
    for (row, time) in (1..).zip(["6,13,23", "12,14,24", "18,15,25"]) {
        model._set(&format!("G{row}"), &format!("=TIME({time})"));
    }
    model._set("E1", "abcdef");
    model._set("E2", "45000");
    model._set("E3", "45100");
    model._set("F1", "say \"\"hi\"\"");
    model._set("F2", "=NA()");
    model._set("F4", "=1/0");
    model
}

// Every expression is read whole, as ARRAYTOTEXT writes it: shape, types and errors.
fn check(cases: &[(&str, &str)]) {
    let mut model = model_with_cells();
    for (row, (expression, _)) in (1..).zip(cases) {
        model._set(&format!("Z{row}"), &format!("=ARRAYTOTEXT({expression},1)"));
    }
    model.evaluate();
    for (row, (expression, expected)) in (1..).zip(cases) {
        assert_eq!(
            model._get_text(&format!("Z{row}")),
            *expected,
            "{expression}"
        );
    }
}

// Every answer here and in the next four tests is the one Excel 2021 gives.
#[test]
fn a_range_and_an_array_give_one_result_per_element() {
    check(&[
        ("MOD(ROW(A1:A3),2)", "{1;0;1}"),
        ("ROUND(A1:A3/3,1)", "{0.3;0.7;1}"),
        ("ROUND(5.555,A1:A3)", "{5.6;5.56;5.555}"),
        ("POWER(A1:A3,2)", "{1;4;9}"),
        ("CHAR(ROW(65:67))", "{\"A\";\"B\";\"C\"}"),
        ("CODE(C1:C3)", "{120;121;120}"),
        ("REPT(\"a\",A1:A3)", "{\"a\";\"aa\";\"aaa\"}"),
        ("PROPER(C1:C3)", "{\"X\";\"Y\";\"X\"}"),
        ("FIXED(A1:A3,0)", "{\"1\";\"2\";\"3\"}"),
        ("TEXT(A1:A3,\"0\")", "{\"1\";\"2\";\"3\"}"),
        ("ROUND(ATAN2(A1:A3,1),6)", "{0.785398;0.463648;0.321751}"),
        ("COMBIN(5,A1:A3)", "{5;10;10}"),
        ("CEILING(A1:A3,2)", "{2;2;4}"),
        ("ROUND(PMT(0.1,A1:A3,100),6)", "{-110;-57.619048;-40.21148}"),
        (
            "ROUND(NORM.S.DIST(A1:A3,TRUE),6)",
            "{0.841345;0.97725;0.99865}",
        ),
        ("ADDRESS(A1:A3,1)", "{\"$A$1\";\"$A$2\";\"$A$3\"}"),
        ("DAYS(E3,E2-A1:A3)", "{101;102;103}"),
        ("DATEVALUE(\"2024-1-\"&ROW(1:3))", "{45292;45293;45294}"),
        ("HOUR(G1:G3)", "{6;12;18}"),
        ("SUM(MINUTE(G1:G3))", "42"),
        ("SUM(SECOND(G1:G3))", "72"),
        ("SUMPRODUCT(--(HOUR(G1:G3)>=12))", "2"),
        ("HOUR({0.5,-1,\"x\"})", "{12,#NUM!,#VALUE!}"),
        ("RANK(A1:A3,A1:A9)", "{9;8;7}"),
        ("RANK(ROW(1:3),A1:A9)", "{9;8;7}"),
    ]);
}

#[test]
fn the_add_in_functions_take_an_array_and_refuse_a_range() {
    check(&[
        ("EDATE(E2,ROW(1:3)-1)", "{45000;45031;45061}"),
        ("EDATE(E2:E3,1)", "#VALUE!"),
        ("EOMONTH(E2,ROW(1:3)-1)", "{45016;45046;45077}"),
        ("EOMONTH(+E2:E3,0)", "{45016;45107}"),
        ("WEEKNUM(E2:E3)", "#VALUE!"),
        ("WEEKNUM(+E2:E3)", "{11;25}"),
        ("WORKDAY(E2,ROW(1:3))", "{45001;45002;45005}"),
        ("NETWORKDAYS(E2,E2+ROW(1:3))", "{2;3;3}"),
        ("DEC2BIN(ROW(1:3))", "{\"1\";\"10\";\"11\"}"),
        ("DEC2BIN(A1:A3)", "#VALUE!"),
        ("QUOTIENT(A1:A3,2)", "#VALUE!"),
        ("MROUND(A1:A3,2)", "#VALUE!"),
        ("RANDBETWEEN(A1:A3,9)", "#VALUE!"),
        ("GCD(A1:A3,2)", "1"),
        ("ERF.PRECISE(A1:A3)", "#VALUE!"),
        ("IMABS(IMCOSH(A1:A3))", "#VALUE!"),
        ("WORKDAY.INTL(E2:E3,1)", "#VALUE!"),
        ("WORKDAY.INTL(E2:E3*1,1)", "{45001;45103}"),
        ("NETWORKDAYS.INTL(E2:E3,46010)", "#VALUE!"),
        // Newer than the add-in, or no part of it.
        ("SUM(BITAND(A1:A3,1))", "2"),
        ("SUM(BITLSHIFT(A1:A3,1))", "12"),
        ("ISOWEEKNUM(E2:E3)", "{11;25}"),
        // A range of one cell is that cell.
        ("EDATE(E2:E2,0)", "45000"),
    ]);
}

#[test]
fn references_with_several_positions_work_where_excel_reads_one_area_each() {
    check(&[
        ("INDIRECT(\"A\"&ROW(1:3))", "#VALUE!"),
        ("OFFSET(B1,ROW(1:3)-1,0)", "#VALUE!"),
        (
            "SUBTOTAL(103,OFFSET(B1,ROW(B1:B9)-ROW(B1),0))",
            "{1;1;1;1;1;1;1;1;1}",
        ),
        (
            "SUBTOTAL(9,OFFSET(B1,ROW(B1:B9)-ROW(B1),0))",
            "{10;20;30;40;50;60;70;80;90}",
        ),
        (
            "SUBTOTAL(9,INDIRECT(\"B\"&ROW(1:9)))",
            "{10;20;30;40;50;60;70;80;90}",
        ),
        ("N(OFFSET(B1,ROW(1:3)-1,0))", "{10;20;30}"),
        ("T(OFFSET(C1,ROW(1:3)-1,0))", "{\"x\";\"y\";\"x\"}"),
        ("SUMIF(OFFSET(B1,ROW(1:3)-1,0),\">10\")", "{0;20;30}"),
    ]);
}

// The answers of Excel: a total reads the first cell of each area, however large they are.
#[test]
fn a_total_reads_the_first_cell_at_each_position() {
    check(&[
        ("SUMPRODUCT(MAX(OFFSET(B1,ROW(B1:B3),0)))", "40"),
        ("SUMPRODUCT(SUM(OFFSET(B1,ROW(B1:B3),0)))", "90"),
        ("SUM(INDIRECT(\"B\"&ROW(1:3)),1)", "61"),
        ("SUM(OFFSET(B1,ROW(B1:B2),0,2))", "50"),
        ("MAX(OFFSET(B1,ROW(B1:B2),0,2))", "30"),
        ("AVERAGE(OFFSET(B1,ROW(B1:B3),0))", "30"),
        ("AVERAGEA(OFFSET(B1,ROW(B1:B3),0))", "30"),
        ("STDEV(OFFSET(B1,ROW(B1:B3),0))", "10"),
        // COUNT counts none of them and COUNTA one for each.
        ("COUNT(OFFSET(B1,ROW(B1:B3),0))", "0"),
        ("COUNT(OFFSET(B1,ROW(B1:B2),0,2))", "0"),
        ("COUNT(IF(TRUE,OFFSET(B1,ROW(B1:B3),0)))", "0"),
        ("COUNTA(OFFSET(B1,ROW(B1:B3),0))", "3"),
        // COUNTBLANK reads whole areas and answers for each; the last one here is empty.
        ("COUNTBLANK(OFFSET(B1,ROW(B5:B9),0))", "{0;0;0;0;1}"),
        ("SUM(COUNTIF(OFFSET(B1,ROW(B1:B3),0),\">20\"))", "2"),
        ("SUM(SUMIF(OFFSET(B1,ROW(B1:B3),0),\">20\"))", "70"),
        ("SUM(OFFSET(B1,A2-1,0,2))", "50"),
    ]);
}

#[test]
fn the_totals_that_read_an_offset_with_several_positions() {
    check(&[
        ("PRODUCT(OFFSET(B1,ROW(B1:B3),0))", "24000"),
        ("SUMSQ(OFFSET(D1,{0,1,2,3},0))", "35400"),
        ("ROUND(GEOMEAN(OFFSET(D1,{0,1,2,3},0)),6)", "48.989795"),
        ("ROUND(NPV(0.1,OFFSET(B1,ROW(B1:B3),0)),6)", "73.027799"),
        ("MIN(OFFSET(D1,{0,1,2,3},0))", "10"),
        ("MINA(OFFSET(D1,{0,1,2,3},0))", "10"),
        ("MAXA(OFFSET(B1,ROW(B1:B3),0))", "40"),
        ("AVEDEV(OFFSET(D1,{0,1,2,3},0))", "50"),
        ("DEVSQ(OFFSET(D1,{0,1,2,3},0))", "12900"),
        ("VAR(OFFSET(D1,{0,1,2,3},0))", "4300"),
        ("VARA(OFFSET(D1,{0,1,2,3},0))", "4300"),
        ("VARPA(OFFSET(D1,{0,1,2,3},0))", "3225"),
        ("ROUND(VAR.P(OFFSET(B1,ROW(B1:B3),0)),6)", "66.666667"),
        ("ROUND(STDEVA(OFFSET(D1,{0,1,2,3},0)),6)", "65.574385"),
        ("ROUND(STDEV.P(OFFSET(D1,{0,1,2,3},0)),6)", "56.789083"),
    ]);
}

#[test]
fn the_functions_that_refuse_an_offset_with_several_positions() {
    let refused = [
        "MEDIAN(#)",
        "KURT(#)",
        "SKEW(#)",
        "SKEW.P(#)",
        "HARMEAN(#)",
        "MODE(#)",
        "MODE.SNGL(#)",
        "MODE.MULT(#)",
        "LARGE(#,1)",
        "SMALL(#,1)",
        "QUARTILE(#,1)",
        "PERCENTILE(#,0.5)",
        "TRIMMEAN(#,0.5)",
        "GCD(#)",
        "LCM(#)",
        "MULTINOMIAL(#)",
        "IRR(#)",
        "CONCAT(#)",
        "TEXTJOIN(\",\",TRUE,#)",
        "SUM(#*1)",
    ]
    .map(|formula| formula.replace('#', "OFFSET(D1,{0,1,2,3},0)"));
    let cases: Vec<(&str, &str)> = refused
        .iter()
        .map(|formula| (formula.as_str(), "#VALUE!"))
        .collect();
    check(&cases);
    check(&[
        ("AND(OFFSET(B1,ROW(B1:B3),0))", "#N/A"),
        ("OR(OFFSET(B1,ROW(B1:B3),0))", "#N/A"),
        ("XOR(OFFSET(D1,{0,1,2,3},0))", "#N/A"),
        ("SUMPRODUCT(OFFSET(D1,{0,1,2,3},0))", "0"),
    ]);
}

#[test]
fn a_choice_gives_the_several_positions_it_holds() {
    check(&[
        ("SUM(IF(TRUE,OFFSET(B1,ROW(B1:B3),0)))", "90"),
        ("COUNTA(IF(TRUE,OFFSET(B1,ROW(B1:B3),0)))", "3"),
        ("MAX(IF(TRUE,OFFSET(D1,{0,1,2,3},0)))", "160"),
        ("AVERAGE(CHOOSE(1,OFFSET(D1,{0,1,2,3},0)))", "75"),
        ("COUNTA(CHOOSE(1,OFFSET(D1,{0,1,2,3},0)))", "4"),
        ("COUNTA(IFERROR(OFFSET(D1,{0,1,2,3},0),0))", "4"),
        // The other branch is read as it is without the OFFSET.
        ("SUM(IF(FALSE,OFFSET(B1,ROW(B1:B3),0),B1:B2))", "30"),
        ("COUNT(IF(FALSE,OFFSET(B1,ROW(B1:B3),0),{1,2}))", "2"),
        ("SUM(IF(TRUE,IF(TRUE,OFFSET(B1,ROW(B1:B3),0))))", "90"),
        (
            "ROUND(NPV(0.1,IF(TRUE,OFFSET(B1,ROW(B1:B3),0))),6)",
            "73.027799",
        ),
        ("AND(IF(TRUE,OFFSET(B1,ROW(B1:B3),0)))", "#N/A"),
        ("OR(CHOOSE(1,OFFSET(B1,ROW(B1:B3),0)))", "#N/A"),
        ("SUMPRODUCT(IF(TRUE,OFFSET(B1,ROW(B1:B3),0)))", "0"),
        ("SUMPRODUCT(B1:B3,IF(TRUE,OFFSET(B1,ROW(B1:B3),0)))", "0"),
        ("XOR(IF(TRUE,OFFSET(B1,ROW(B1:B3),0)))", "#N/A"),
        // IFERROR finds an error in each position.
        ("AND(IFERROR(OFFSET(B1,ROW(B1:B3),0),0))", "FALSE"),
        ("SUMPRODUCT(IFERROR(OFFSET(B1,ROW(B1:B3),0),1))", "3"),
        ("NPV(0.1,IFERROR(OFFSET(B1,ROW(B1:B3),0),0))", "0"),
        ("COUNT(IFERROR(OFFSET(B1,ROW(B1:B3),0),0))", "3"),
        ("SUM(IFERROR(OFFSET(B1,ROW(B1:B3),0),0))", "0"),
        ("SUM(IFNA(OFFSET(B1,ROW(B1:B3),0),0))", "#VALUE!"),
        ("COUNTA(IFNA(OFFSET(B1,ROW(B1:B3),0),0))", "3"),
    ]);
}

#[test]
fn a_choice_that_gives_no_positions_reads_as_without_them() {
    let mut cases = Vec::new();
    for (total, other) in [
        ("AND(#,TRUE)", "C1"),
        ("AND(#)", "{TRUE,TRUE}"),
        ("OR(#,TRUE)", "C1"),
        ("SUMPRODUCT(#)", "B1:B3"),
        ("SUMPRODUCT(B1:B3,#)", "B1:B3"),
        ("NPV(0.1,#,B1:B3)", "C1"),
        ("NPV(0.1,#,B1:B3)", "INDEX(C1:C3,1)"),
        ("NPV(0.1,#)", "B1:B3"),
        ("SUM(#)", "INDEX(B1:B6,{1;2;3})"),
        ("MAX(#)", "INDEX(B1:B6,ROW(1:3))"),
        ("SUM(#)", "INDEX(A1:B5,{1},0)"),
        ("ROWS(#)", "INDEX(B1:B6,{1;2;3})"),
        ("SUM(#)", "Picked"),
        ("COUNT(#,1)", "C1"),
        ("COUNTA(#)", "B1:B3"),
    ] {
        let with = |argument: &str| total.replace('#', argument);
        cases.push((
            with(&format!("IF(FALSE,OFFSET(B1,ROW(B1:B3),0),{other})")),
            with(&format!("IF(FALSE,B1,{other})")),
        ));
    }
    check(&[
        ("SUM(IF(FALSE,OFFSET(B1,ROW(B1:B3),0),C1),1)", "1"),
        ("AND(IF(FALSE,OFFSET(B1,ROW(B1:B3),0),C1),TRUE)", "TRUE"),
        ("SUMPRODUCT(IF(FALSE,OFFSET(B1,ROW(B1:B3),0),B1:B3))", "60"),
    ]);
    let mut model = model_with_cells();
    model
        .new_defined_name("Picked", None, "INDEX(Sheet1!$B$1:$B$6,{1;2;3})")
        .unwrap();
    for (row, (mixed, plain)) in (1..).zip(&cases) {
        model._set(&format!("K{row}"), &format!("={mixed}"));
        model._set(&format!("L{row}"), &format!("={plain}"));
    }
    model.evaluate();
    for (row, (mixed, _)) in (1..).zip(&cases) {
        let plain = model._get_text(&format!("L{row}"));
        assert_eq!(model._get_text(&format!("K{row}")), plain, "{mixed}");
    }
}

#[test]
fn rows_counts_the_positions_of_an_offset() {
    check(&[
        ("ROWS(OFFSET(B1,ROW(B1:B3),0))", "3"),
        ("ROWS(IF(TRUE,OFFSET(B1,ROW(B1:B3),0)))", "3"),
        ("ROWS(IF(FALSE,OFFSET(B1,ROW(B1:B3),0),B1:B5))", "5"),
        ("ROWS(OFFSET(B1,{1,2},0,2))", "1"),
        ("ROWS(OFFSET(B1,{1},0,2))", "1"),
        ("ROWS(OFFSET(B1,ROW(B1:B3),NA()))", "3"),
        ("ROWS(OFFSET(B1,{1,99999999},0))", "1"),
        ("COLUMNS(OFFSET(B1,ROW(B1:B3),0))", "1"),
        ("COLUMNS(OFFSET(B1,{0,1,2},0))", "3"),
        ("ROWS(OFFSET(B1,1,0,2))", "2"),
        ("COLUMNS(OFFSET(B1,1,0,2,3))", "3"),
        ("ROWS(OFFSET(B1,A2-1,0,2))", "2"),
    ]);
}

// Deliberate Excel quirk: a list of one position is a list.
#[test]
fn a_list_of_one_position_is_a_list() {
    check(&[
        ("SUM(OFFSET(B1,{1},0,2))", "20"),
        ("COUNT(OFFSET(B1,{1},0))", "0"),
        ("COUNTA(OFFSET(B1,{1},0,2))", "1"),
        ("SUM(INDEX(A1:B5,{1},0))", "1"),
        ("SUBTOTAL(9,OFFSET(B1,{1},0,2))", "50"),
        ("OFFSET(B1,{1},0)", "#VALUE!"),
        ("INDIRECT({\"B1\"})", "#VALUE!"),
        ("ABS(OFFSET(B1,{1},0))", "#VALUE!"),
        ("MEDIAN(OFFSET(B1,{1},0))", "#VALUE!"),
        ("MEDIAN(OFFSET(B1,{1},0),1)", "#VALUE!"),
        ("LARGE(OFFSET(B1,{1},0),1)", "#VALUE!"),
        ("CONCAT(OFFSET(B1,{1},0))", "#VALUE!"),
        // What is computed from one cell is no list.
        ("SUM(OFFSET(B1,INDIRECT(\"A2\")-1,0,2))", "50"),
        ("SUM(INDEX(A1:B5,INDIRECT(\"A1\")*1,0))", "11"),
    ]);
}

#[test]
fn index_gives_one_value_per_position() {
    check(&[
        ("INDEX(B1:B9,ROW(1:3))", "{10;20;30}"),
        ("INDEX(B1:B9,N(IF(1,ROW(1:3))))", "{10;20;30}"),
        ("INDEX(ROW(1:3),2)", "2"),
        ("CHOOSE(ROW(1:2),10,20)", "{10;20}"),
        ("CHOOSE(1,ROW(A5:A7))", "{5;6;7}"),
    ]);
}

#[test]
fn the_totals_of_the_issue() {
    check(&[
        ("SUMPRODUCT((MOD(ROW(A1:A9),2)=0)*B1:B9)", "200"),
        ("SUM(IF(MOD(ROW(A1:A9),2)=0,B1:B9))", "200"),
        (
            "SUMPRODUCT(SUBTOTAL(103,OFFSET(B1,ROW(B1:B9)-ROW(B1),0))*(C1:C9=\"x\"))",
            "5",
        ),
        ("SUM(CHOOSE(1,ROW(A5:A7)))", "18"),
        ("SUM(IFERROR(INDEX(A1:A9,ROW(1:3)),0))", "6"),
        ("SUMPRODUCT(LEN(DEC2BIN(ROW(1:3))))", "5"),
        ("SUMPRODUCT(LEN(EDATE(E2:E3,1)))", "#VALUE!"),
    ]);
}

#[test]
fn an_index_with_two_positions_broadcasts_them() {
    check(&[
        ("INDEX(A1:B9,{1;3},{2,1})", "{10,1;30,3}"),
        ("INDEX({1,2;3,4},{2;1},2)", "{4;2}"),
        ("INDEX(B1:B9,{1;10;-1})", "{10;#REF!;#VALUE!}"),
        ("INDEX(B1:B9,{2})", "20"),
        ("INDEX(A1:C1,{2,3})", "{10,\"x\"}"),
        // The first cell of each whole row or column.
        ("SUM(INDEX(A1:B5,{1,2},0))", "3"),
        ("SUM(INDEX(A1:B5,0,{1,2}))", "11"),
        ("INDEX({1,2;3,4},{1;2},0)", "{1;3}"),
        ("SUM(A1:INDEX(A1:A9,3))", "6"),
        ("SUM(A1:INDEX(A1:A9,{3;4}))", "#VALUE!"),
    ]);
}

#[test]
fn errors_blanks_and_texts_stay_in_their_element() {
    check(&[
        ("REPT(\"a\",F2:F4)", "{#N/A;\"\";#DIV/0!}"),
        ("CHAR({65,0,\"x\"})", "{\"A\",#VALUE!,#VALUE!}"),
        (
            "CONCATENATE(A1:A2,\"-\",{\"p\",\"q\"})",
            "{\"1-p\",\"1-q\";\"2-p\",\"2-q\"}",
        ),
        // Shapes that do not fit give #N/A there.
        ("MOD(A1:A3,{2;3})", "{1;2;#N/A}"),
        ("MOD(1/{1;0},1)", "{0;#DIV/0!}"),
        // Two quotes in a cell are two characters, not one written twice.
        ("LEN(REPLACE(F1:F1,1,4,\"\"))", "6"),
        ("LEN(REPLACE(F1&\"\",1,4,\"\"))", "6"),
        ("LEN(CLEAN(F1:F2&\"\"))", "{10;#N/A}"),
    ]);
}

#[test]
fn an_argument_left_out_is_still_left_out() {
    check(&[
        ("FIXED(1234.5+ROW(1:2),,TRUE)", "{\"1236\";\"1237\"}"),
        ("FIXED(1234.5+A1,,TRUE)", "\"1236\""),
        ("ROUND(PMT(A1/10,A2+0,100,,),6)", "-57.619048"),
    ]);
}

#[test]
fn only_the_arguments_that_take_one_value_are_lifted() {
    check(&[
        ("PERCENTILE(A1:A9,{0,0.5,1})", "{1,5,9}"),
        ("PERCENTILE(A1:A9*10,{0,0.5,1})", "{10,50,90}"),
        ("QUARTILE(A1:A9,ROW(1:3))", "{3;5;7}"),
        ("RANK(A1:A3,A:A)", "{9;8;7}"),
        ("NETWORKDAYS(E2,E2+ROW(1:3),E2:E3)", "{1;2;2}"),
        ("SUMIF(OFFSET(C1,{0;1},0,3),{\"x\";\"y\"},B1:B3)", "{40;40}"),
        ("COUNTIF(OFFSET(C1,0,0,ROW(1:4)),\"x\")", "{1;1;2;2}"),
        ("SUMIFS(OFFSET(B1,{0;1},0),A1:A1,1)", "{10;20}"),
        ("SUBTOTAL({9;2},OFFSET(B1,0,0,{2;3}))", "{30;3}"),
        ("SUMPRODUCT(N(OFFSET(B1,MATCH(30,B1:B9,0)-1,0)))", "30"),
    ]);
}

// Each level reads its argument once: twice would make this 2^36 calls.
#[test]
fn nested_calls_over_an_array_read_it_once() {
    let mut expression = "ROW(1:3)".to_string();
    for _ in 0..12 {
        expression = format!("MOD(QUOTIENT(N({expression}),1),7)");
    }
    check(&[(&expression, "{1;2;3}")]);
}

#[test]
fn a_call_that_gives_several_values_is_lifted_whatever_is_around_it() {
    check(&[
        ("ROUND(VLOOKUP(A1,A1:B9,2,FALSE)/3,1)", "3.3"),
        ("ROUND(VLOOKUP(A1:A3,A1:B9,2,FALSE)/3,1)", "{3.3;6.7;10}"),
        ("ROUND(VLOOKUP(A1,A1:B9,{1,2},FALSE)/3,1)", "{0.3,3.3}"),
        ("ROUND(HLOOKUP(A1,A1:B9,{1;2},FALSE)/3,1)", "{0.3;0.7}"),
        ("MOD(MATCH(A1:A3,A1:A9,0),2)", "{1;0;1}"),
        (
            "MOD(IFERROR(VLOOKUP(\"no\",A1:B9,2,FALSE),A1:A3),2)",
            "{1;0;1}",
        ),
        ("MOD(IF(A1=1,A1:A3,0),2)", "{1;0;1}"),
        ("MOD(IF(A1=1,A2,A1:A3),2)", "0"),
        ("MOD(ABS(INT(A1:A3)),2)", "{1;0;1}"),
        ("MOD(ROUND(ABS(INT(ROUND(A1:A3,0))),0),2)", "{1;0;1}"),
        ("MOD(SUMIF(C1:C9,{\"x\",\"y\"},A1:A9),7)", "{4,6}"),
        ("MOD(SUMIF(C1:C9,\"x\",A1:A9),7)", "4"),
        ("MOD(N(+A1:A3),2)", "{1;0;1}"),
        ("MOD(PERCENTILE(A1:A9,{0,1}),2)", "{1,1}"),
        ("ROUND(ROUND(F2,0),0)", "#N/A"),
        ("REPT(LEFT(C1:C2,1),2)", "{\"xx\";\"yy\"}"),
        ("REPT(LEFT(F1,3),2)", "\"saysay\""),
    ]);
}

#[test]
fn a_percentile_gives_the_error_of_its_values() {
    check(&[
        ("PERCENTILE(1/0,0.5)", "#DIV/0!"),
        ("QUARTILE(1/0,1)", "#DIV/0!"),
        ("TRIMMEAN(1/0,0.5)", "#DIV/0!"),
        ("PERCENTILE(\"x\",0.5)", "#VALUE!"),
    ]);
}

#[test]
fn a_total_gives_the_first_error_of_its_arguments() {
    check(&[
        ("SUM(1/0,OFFSET(B1,MATCH(\"zz\",C1:C3,0),0))", "#DIV/0!"),
        ("SUM(OFFSET(B1,MATCH(\"zz\",C1:C3,0),0),1/0)", "#N/A"),
        ("SUM(1/0,OFFSET(B1,{1,99999999},0))", "#DIV/0!"),
        ("SUM(1/0,OFFSET(B1,ROW(1:2),NA()))", "#DIV/0!"),
        ("SUM(1/0,IF(NA(),OFFSET(B1,ROW(1:2),0)))", "#DIV/0!"),
        ("SUM(IF(NA(),OFFSET(B1,ROW(1:2),0)),1/0)", "#N/A"),
        ("SUM(F4,IF(NA(),OFFSET(B1,ROW(1:2),0)))", "#DIV/0!"),
        ("SUM(B1,IF(NA(),OFFSET(B1,ROW(1:2),0)))", "#N/A"),
        ("SUMPRODUCT(1/0,OFFSET(B1,INDEX(F1:F4,2),0))", "#DIV/0!"),
        ("SUMPRODUCT(B1:B3,OFFSET(B1,INDEX(F1:F4,2),0))", "#N/A"),
        ("COUNT(1/0,OFFSET(B1,{1,2},0))", "0"),
    ]);
}

#[test]
fn a_call_with_one_value_keeps_its_error() {
    let mut model = model_with_cells();
    model._set("H1", "=CHAR(LEN(F2)+1)");
    model._set("H2", "=CHAR(F2)");
    model._set("H3", "=MOD(LEN(E1),0)");
    model.evaluate();
    let mut origin = |cell: &str| {
        let reference = model._parse_reference(cell);
        match model.evaluate_cell(reference) {
            CalcResult::Error {
                origin, message, ..
            } => (origin, message),
            _ => panic!("{cell} is not an error"),
        }
    };
    assert_eq!(origin("H1"), origin("H2"));
    assert_eq!(model._get_text("H1"), "#N/A");
    assert_eq!(model._get_text("H3"), "#DIV/0!");
}

#[test]
fn a_typed_call_over_a_range_spills_and_one_over_a_cell_does_not() {
    let mut model = model_with_cells();
    model._set("H1", "=CHAR(A1:A3+64)");
    model._set("I1", "=CHAR(A1+64)");
    model._set("J1", "=INDEX(B1:B9,ROW(2:3))");
    model._set("K1", "=SUBTOTAL(9,OFFSET(B1,ROW(1:2),0))");
    model._set("L1", "=DEC2BIN(+A1:A3)");
    model._set("M1", "=HOUR(G1:G3)");
    model.evaluate();
    assert_eq!(model._get_text("H3"), "C");
    assert_eq!(model._get_text("J2"), "30");
    assert_eq!(model._get_text("K2"), "30");
    assert_eq!(model._get_text("L3"), "11");
    assert_eq!(model._get_text("M3"), "18");
    assert!(model._get_cell("H1").dynamic_range().is_some());
    assert!(model._get_cell("J1").dynamic_range().is_some());
    assert!(model._get_cell("K1").dynamic_range().is_some());
    assert!(model._get_cell("I1").dynamic_range().is_none());
}

// How Excel shows a plain formula of a file, where its `@` go.
#[test]
fn a_plain_formula_keeps_the_arrays_excel_reads_whole() {
    let mut model = new_empty_model();
    let context = CellReferenceRC {
        sheet: "Sheet1".to_string(),
        row: 1,
        column: 8,
    };
    for (formula, expected) in [
        (
            "SUMPRODUCT((MOD(ROW(A1:A9),2)=0)*B1:B9)",
            "SUMPRODUCT((MOD(ROW(A1:A9),2)=0)*B1:B9)",
        ),
        (
            "SUM(IF(MOD(ROW(A1:A9),2)=0,B1:B9))",
            "SUM(IF(MOD(@ROW(A1:A9),2)=0,B1:B9))",
        ),
        (
            "SUMPRODUCT(MAX(OFFSET(B1,ROW(B1:B3),0)))",
            "SUMPRODUCT(MAX(OFFSET(B1,ROW(B1:B3),0)))",
        ),
        (
            "SUMPRODUCT(SUM(INDIRECT(\"B\"&ROW(1:3))))",
            "SUMPRODUCT(SUM(INDIRECT(\"B\"&ROW(1:3))))",
        ),
        (
            "SUMPRODUCT(SUBTOTAL(103,OFFSET(B1,ROW(B1:B9)-ROW(B1),0))*(C1:C9=\"x\"))",
            "SUMPRODUCT(SUBTOTAL(103,OFFSET(B1,ROW(B1:B9)-ROW(B1),0))*(C1:C9=\"x\"))",
        ),
        (
            "SUMPRODUCT(LEN(SUBTOTAL(9,INDIRECT(\"B\"&ROW(1:9)))))",
            "SUMPRODUCT(LEN(SUBTOTAL(9,INDIRECT(\"B\"&ROW(1:9)))))",
        ),
        (
            "SUMPRODUCT(LEN(INDEX(B1:B9,ROW(1:3))))",
            "SUMPRODUCT(LEN(INDEX(B1:B9,@ROW(1:3))))",
        ),
        (
            "SUMPRODUCT(LEN(N(OFFSET(B1,ROW(1:3)-1,0))))",
            "SUMPRODUCT(LEN(N(OFFSET(B1,ROW(1:3)-1,0))))",
        ),
        (
            "COUNT(OFFSET(B1,ROW(B1:B3),0))",
            "COUNT(OFFSET(B1,@ROW(B1:B3),0))",
        ),
        (
            "SUM(COUNTIF(OFFSET(B1,ROW(B1:B3),0),\">20\"))",
            "SUM(COUNTIF(OFFSET(B1,@ROW(B1:B3),0),\">20\"))",
        ),
        ("SUM(INDEX(A1:B5,{1,2},0))", "SUM(INDEX(A1:B5,@{1,2},0))"),
        ("SUM(INDEX(A1:B5,0,{1,2}))", "SUM(INDEX(A1:B5,0,@{1,2}))"),
        ("SUM(INDEX(A1:B5,{1},0))", "SUM(INDEX(A1:B5,@{1},0))"),
        (
            "SUM(INDEX(A1:B5,{1,2}+0,0))",
            "SUM(INDEX(A1:B5,@{1,2}+0,0))",
        ),
        ("SUM(OFFSET(B1,{1},0,2))", "SUM(OFFSET(B1,@{1},0,2))"),
        (
            "KURT(OFFSET(B1,{0,1,2,3},0))",
            "KURT(OFFSET(B1,@{0,1,2,3},0))",
        ),
        (
            "SUM(SUMIF(OFFSET(B1,{0,1},0),\">0\"))",
            "SUM(SUMIF(OFFSET(B1,{0,1},0),\">0\"))",
        ),
        (
            "COUNTA(IF(TRUE,OFFSET(B1,ROW(B1:B3),0)))",
            "COUNTA(IF(TRUE,OFFSET(B1,@ROW(B1:B3),0)))",
        ),
        ("IMSUM(A1:A3)", "IMSUM(A1:A3)"),
        ("IMPRODUCT(A1:A3,B1:B3)", "IMPRODUCT(A1:A3,B1:B3)"),
        ("IMSUM(A1:A3&\"\")", "IMSUM(@A1:A3&\"\")"),
        ("IMSUM(ROW(A1:A3))", "IMSUM(@ROW(A1:A3))"),
        ("IMSUM(OFFSET(B1,{0,1},0))", "IMSUM(OFFSET(B1,@{0,1},0))"),
        (
            "SUMPRODUCT(LEN(IMSUM(A1:A3*1)))",
            "SUMPRODUCT(LEN(IMSUM(A1:A3*1)))",
        ),
        (
            "IMPRODUCT(IF(A1:A3=\"x\",1,2))",
            "IMPRODUCT(IF(@A1:A3=\"x\",1,2))",
        ),
        ("SQRTPI(A1:A3)", "SQRTPI(A1:A3)"),
        // The functions of the old Analysis ToolPak refuse the range, and read one of its cells
        // only where something is computed on it.
        ("SUM(EDATE(C1:C3,1))", "SUM(EDATE(C1:C3,1))"),
        ("SUM(DEC2BIN(A1:A3)*1)", "SUM(DEC2BIN(A1:A3)*1)"),
        ("SUM(ERF.PRECISE(A1:A3))", "SUM(ERF.PRECISE(A1:A3))"),
        ("SUM(IMABS(IMCOSH(A1:A3)))", "SUM(IMABS(IMCOSH(A1:A3)))"),
        (
            "SUM(NETWORKDAYS(C1:C3,46010))",
            "SUM(NETWORKDAYS(C1:C3,46010))",
        ),
        ("SUM(WORKDAY.INTL(C1:C3,1))", "SUM(WORKDAY.INTL(C1:C3,1))"),
        (
            "SUM(WORKDAY.INTL(C1:C3*1,1))",
            "SUM(WORKDAY.INTL(@C1:C3*1,1))",
        ),
        ("EDATE(A1:C3,1)", "EDATE(A1:C3,1)"),
        ("SUM(BITAND(A1:A3,1))", "SUM(BITAND(@A1:A3,1))"),
        ("SUM(BITLSHIFT(A1:A3,1))", "SUM(BITLSHIFT(@A1:A3,1))"),
        ("SUM(ISOWEEKNUM(C1:C3))", "SUM(ISOWEEKNUM(@C1:C3))"),
        ("SUM(HOUR(C1:C3))", "SUM(HOUR(@C1:C3))"),
        ("SUM(MINUTE(C1:C3))", "SUM(MINUTE(@C1:C3))"),
        ("SUM(SECOND(C1:C3))", "SUM(SECOND(@C1:C3))"),
        (
            "SUMPRODUCT(--(HOUR(C1:C3)>=12))",
            "SUMPRODUCT(--(HOUR(C1:C3)>=12))",
        ),
    ] {
        let mut node = model.parser.parse(formula, &context);
        add_implicit_intersection(&mut node, true);
        assert_eq!(to_english_string(&node, &context), expected);
        assert_eq!(to_excel_string(&node, &context), excel_name(formula));
    }
}

// The name a function added after 2007 has in a file.
fn excel_name(formula: &str) -> String {
    ["BITAND", "BITLSHIFT", "ISOWEEKNUM", "ERF.PRECISE", "IMCOSH"]
        .iter()
        .fold(formula.to_string(), |text, name| {
            text.replace(&format!("{name}("), &format!("_xlfn.{name}("))
        })
}

// The text is walked again for every element, so what it adds up to is bounded.
#[test]
fn a_long_text_read_for_every_element_stops_at_a_limit() {
    let length = 32_000;
    let mut model = new_empty_model();
    model._set("A1", &format!("=REPT(\"x\",{length})"));
    model._set(
        "B1",
        &format!(
            "=SUM(FIND(\"x\",A1,SEQUENCE({},1,1,0)))",
            MAX_TEXT_WALKED / length + 1
        ),
    );
    model._set("C1", "=SUM(FIND(\"x\",A1,SEQUENCE(100,1,1,0)))");
    model.evaluate();
    assert_eq!(model._get_text("B1"), "#VALUE!");
    assert_eq!(model._get_text("C1"), "100");
}

// The formulas, each in its row of A, beside a B column with a 1 in as many rows as the limit
// lets 1,024 elements read.
fn check_beside_ones(formulas: &[(String, String)]) {
    let mut model = new_empty_model();
    for row in 1..=MAX_CELLS_READ / 1_024 {
        model._set(&format!("B{row}"), "1");
    }
    for (row, (formula, _)) in (1..).zip(formulas) {
        model._set(&format!("A{row}"), &format!("=SUM({formula})"));
    }
    model.evaluate();
    for (row, (formula, expected)) in (1..).zip(formulas) {
        assert_eq!(model._get_text(&format!("A{row}")), *expected, "{formula}");
    }
}

// RANK reads its whole range, and SUBTOTAL a whole area, for every element.
#[test]
fn the_cells_read_for_every_element_stop_at_a_limit() {
    let rank = |elements: usize| format!("RANK(SEQUENCE({elements},1,1,0),B:B)");
    let subtotal =
        |elements: usize| format!("SUBTOTAL(9,OFFSET(B:B,0,SEQUENCE({elements},1,0,0)))");
    check_beside_ones(&[
        (rank(1_024), "1024".to_string()),
        (rank(1_025), "#VALUE!".to_string()),
        (subtotal(1_024), MAX_CELLS_READ.to_string()),
        (subtotal(1_025), "#VALUE!".to_string()),
    ]);
}

// The areas may be small: what is read again for each of them is the range beside them.
#[test]
fn a_range_beside_several_areas_counts_for_each_of_them() {
    let formulas = [
        "SUBTOTAL(9,B:B,#)",
        "SUBTOTAL(9,#,B:B)",
        "SUMIF(B:B,0,#)",
        "COUNTIFS(#,0,B:B,0)",
        "SUMIFS(B:B,#,0)",
    ]
    .map(|formula| {
        let areas = "OFFSET(C1,SEQUENCE(1025,1,0,0),0)";
        (formula.replace('#', areas), "#VALUE!".to_string())
    });
    check_beside_ones(&formulas);
}

// SUMIF and AVERAGEIF read as many cells of the range to add as the criteria range has.
#[test]
fn a_range_to_add_counts_in_the_shape_of_the_criteria_range() {
    let areas = |cell: &str, count: usize| format!("OFFSET({cell},SEQUENCE({count},1,0,0),0)");
    // Two ranges of 1,024 cells for each area.
    let added = |count: usize| format!("SUMIF(B1:B1024,1,{})", areas("B1", count));
    // The end of the sheet cuts these, which takes a look at each of its 1,024 rows.
    let at_the_end = |count: usize| format!("SUMIF(B1:B5,1,{})", areas("D1048575", count));
    let one_cell = areas("C1", 1_025);
    check_beside_ones(&[
        (format!("SUMIF({one_cell},\"\",B:B)"), "1025".to_string()),
        (
            format!("AVERAGEIF({one_cell},\"\",B:B)"),
            "1025".to_string(),
        ),
        (added(512), (512 * 1_024).to_string()),
        (added(513), "#VALUE!".to_string()),
        (at_the_end(1_024), "0".to_string()),
        (at_the_end(1_025), "#VALUE!".to_string()),
    ]);
}

// A whole column counts for the rows the sheet uses, or two elements would pass the limit.
#[test]
fn a_whole_column_of_a_short_sheet_is_read_for_many_elements() {
    check(&[
        (
            "SUM(SUBTOTAL(9,A:A,OFFSET(B1,SEQUENCE(200,1,0,0),0)))",
            "11000",
        ),
        (
            "SUM(SUBTOTAL(3,A2:A1048576,OFFSET(B1,SEQUENCE(200,1,0,0),0)))",
            "1800",
        ),
        ("SUM(SUBTOTAL(2,OFFSET(A:A,0,SEQUENCE(200,1,0,0))))", "1800"),
        (
            "SUM(SUMIF(C:C,\"x\",OFFSET(A:A,0,SEQUENCE(200,1,0,0))))",
            "5000",
        ),
        (
            "SUM(COUNTIF(OFFSET(C:C,0,SEQUENCE(200,1,0,0)),\"x\"))",
            "1000",
        ),
        // The blanks under the used rows count too.
        ("SUM(COUNTIF(OFFSET(C:C,0,{0;0}),\"\"))", "2097134"),
        ("SUM(N(OFFSET(A:A,0,SEQUENCE(200,1,0,0))))", "200"),
        ("SUM(RANK(SEQUENCE(200,1,9,0),A:A))", "200"),
        ("SUM(RANK(SEQUENCE(200,1,9,0),A2:A1048576))", "200"),
        ("SUM(PERCENTILE(A:A,SEQUENCE(200,1,0.5,0)))", "1000"),
        (
            "ROUND(SUM(FORECAST(SEQUENCE(200,1,10,0),B:B,A:A)),6)",
            "20000",
        ),
        // Cut to the used rows, the two would have the same size.
        ("FORECAST({10;11},B1:B40,A1:A30)", "{#VALUE!;#VALUE!}"),
    ]);
}

#[test]
fn a_series_keeps_the_place_of_its_coefficients() {
    let mut model = new_empty_model();
    model._set("A1", "1");
    model._set("A2", "1");
    // B is past the used area: 1 + 2^2 for each.
    model._set("A20", "=SUM(SERIESSUM({2;2},0,1,A1:B19))");
    model.evaluate();
    assert_eq!(model._get_text("A20"), "10");
}

// A list of delimiters is copied, with its texts, for every element.
#[test]
fn the_text_copied_for_every_element_stops_at_a_limit() {
    let length = 32_000;
    let texts = 100;
    let over_the_limit = MAX_TEXT_WALKED / (length * texts) + 1;
    let count = |elements: usize, delimiter: &str| {
        format!("=SUM(--ISERROR(TEXTAFTER(SEQUENCE({elements}),{delimiter})))")
    };
    let list = format!("REPT(\"x\",SEQUENCE({texts},1,{length},0))");
    let mut model = new_empty_model();
    model._set("A1", &format!("=REPT(\"x\",{length})"));
    model._set("B1", &count(over_the_limit, &list));
    model._set("B2", &count(3, &list));
    model._set("B3", &count(MAX_TEXT_WALKED / length + 1, "A1"));
    model._set("B4", &count(3, "A1"));
    model.evaluate();
    // Past the limit the call gives one error, and not one for each element.
    assert_eq!(model._get_text("B1"), "1");
    assert_eq!(model._get_text("B2"), "3");
    assert_eq!(model._get_text("B3"), "1");
    assert_eq!(model._get_text("B4"), "3");
}

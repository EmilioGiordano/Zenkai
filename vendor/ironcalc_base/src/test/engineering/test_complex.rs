use crate::test::util::new_empty_model;

#[test]
fn fn_complex() {
    let mut model = new_empty_model();
    model._set("A1", r#"=COMPLEX(3, 4.5, "i")"#);
    model._set("A2", r#"=COMPLEX(3, -5)"#);
    model._set("A3", r#"=COMPLEX(0, 42, "j")"#);

    model._set("B1", "=COMPLEX()");
    model._set("B2", r#"=COMPLEX(1,2, "i", 1)"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "3+4.5i");
    assert_eq!(model._get_text("A2"), "3-5i");
    assert_eq!(model._get_text("A3"), "42j");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
}

#[test]
fn fn_imabs() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMABS("3+4i")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "5");
}

#[test]
fn fn_imaginary() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMAGINARY("3+4i")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "4");
}

#[test]
fn fn_imreal() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMREAL("3+4i")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "3");
}

#[test]
fn fn_imargument() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMARGUMENT("4+3i")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "0.643501109");
}

#[test]
fn fn_imconjugate() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMCONJUGATE("3+4i")"#);
    model._set("A2", r#"=IMCONJUGATE("12.7-32j")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "3-4i");
    assert_eq!(model._get_text("A2"), "12.7+32j");
}

#[test]
fn fn_imcos() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMCOS("4+3i")"#);
    // In macos non intel this is "-6.58066304055116+7.58155274274655i"
    model._set("A2", r#"=COMPLEX(-6.58066304055116, 7.58155274274654)"#);
    model._set("A3", r#"=IMABS(IMSUB(A1, A2)) < G1"#);

    // small number
    model._set("G1", "0.0000001");

    model.evaluate();

    assert_eq!(model._get_text("A3"), "TRUE");
}

#[test]
fn fn_imsin() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMSIN("4+3i")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "-7.61923172032141-6.548120040911i");
}

#[test]
fn fn_imaginary_misc() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMAGINARY("3.4i")"#);
    model._set("A2", r#"=IMAGINARY("-3.4")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "3.4");
    assert_eq!(model._get_text("A2"), "0");
}

#[test]
fn fn_imcosh() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMCOSH("4+3i")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "-27.0349456030742+3.85115333481178i");
}

#[test]
fn fn_imcot() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMCOT("4+3i")"#);

    model.evaluate();

    assert_eq!(
        model._get_text("A1"),
        "0.0049011823943045-0.999266927805902i"
    );
}

#[cfg_attr(target_os = "windows", ignore)]
#[test]
fn fn_imtan() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMTAN("4+3i")"#);

    model.evaluate();

    assert_eq!(
        model._get_text("A1"),
        "0.00490825806749608+1.00070953606723i"
    );
}

#[test]
fn fn_power() {
    let mut model = new_empty_model();
    model._set("A2", r#"=IMPOWER("4+3i", 3)"#);
    model._set("A3", r#"=IMABS(IMSUB(IMPOWER("-i", -3), "-1"))<G1"#);
    model._set("A3", r#"=IMABS(IMSUB(IMPOWER("-1", 0.5), "i"))<G1"#);

    model._set("A1", r#"=IMABS(IMSUB(B1, "-1"))<G1"#);
    model._set("B1", r#"=IMPOWER("i", 2)"#);

    // small number
    model._set("G1", "0.0000001");

    model.evaluate();

    assert_eq!(model._get_text("A1"), "TRUE");
    assert_eq!(model._get_text("A2"), "-44+117i");
    assert_eq!(model._get_text("A3"), "TRUE");
    assert_eq!(model._get_text("A3"), "TRUE");
}

#[test]
fn fn_imsum() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMSUM("3+4i","5-3i")"#);
    model._set("A2", r#"=IMSUM("3+6i","5-2i")"#);
    model._set("A3", r#"=IMSUM("3+4j","5-3j")"#);
    model._set("A4", r#"=IMSUM("3+4i",5)"#);
    model._set("A5", r#"=IMSUM("4i","3i")"#);

    model._set("B1", "=IMSUM()");
    model._set("B2", r#"=IMSUM("text","1+i")"#);
    model._set("B3", r#"=IMSUM("1+i","1+j")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "8+i");
    assert_eq!(model._get_text("A2"), "8+4i");
    assert_eq!(model._get_text("A3"), "8+j");
    assert_eq!(model._get_text("A4"), "8+4i");
    assert_eq!(model._get_text("A5"), "7i");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#NUM!");
    assert_eq!(model._get_text("B3"), *"#VALUE!");
}

// The answers here are those of Excel 2021.
fn check_many(cases: &[(&str, &str)]) {
    let mut model = new_empty_model();
    for (cell, value) in [
        ("A1", "3+4i"),
        ("A2", "1+i"),
        ("A3", "2"),
        ("B1", "7"),
        ("B3", "2i"),
        ("C1", "7"),
        ("C2", "TRUE"),
        ("D1", "7"),
        ("D2", "=\"\""),
        ("E1", "1+i"),
        ("E2", "1+j"),
        ("F1", "7"),
        ("F2", "=NA()"),
        ("G1", "x"),
        ("G2", "=1/0"),
        ("H1", "5"),
        ("H2", "1+j"),
    ] {
        model._set(cell, value);
    }
    for (row, (formula, _)) in (1..).zip(cases) {
        model._set(&format!("Z{row}"), &format!("={formula}"));
    }
    model.evaluate();
    for (row, (formula, expected)) in (1..).zip(cases) {
        assert_eq!(model._get_text(&format!("Z{row}")), *expected, "{formula}");
    }
}

#[test]
fn imsum_and_improduct_take_many_values_and_ranges() {
    check_many(&[
        ("IMSUM(A1:A3)", "6+5i"),
        ("IMPRODUCT(A1:A3)", "-2+14i"),
        ("IMSUM(A1)", "3+4i"),
        ("IMPRODUCT(\"3+4i\")", "3+4i"),
        ("IMSUM(\"1+i\",2,\"3i\")", "3+4i"),
        ("IMSUM(A1:A2,A3,\"i\")", "6+6i"),
        ("IMPRODUCT(A1:A2,A3,\"i\")", "-14-2i"),
        ("IMSUM({\"1+i\",2;\"3i\",4})", "7+4i"),
        ("IMPRODUCT({\"1+i\",2;\"3i\",4})", "-24+24i"),
        ("IMSUM({\"1+i\",\"2+i\"},A1)", "6+6i"),
        ("IMSUM(A1:A3&\"\")", "6+5i"),
        ("IMSUM(IF(TRUE,A1:A3))", "6+5i"),
        ("IMSUM(OFFSET(A1,0,0,3))", "6+5i"),
        ("IMSUM(0.1,0.2)", "0.3"),
    ]);
}

#[test]
fn a_blank_cell_is_zero_and_a_missing_argument_is_not_there() {
    check_many(&[
        ("IMSUM(B1:B3)", "7+2i"),
        ("IMPRODUCT(B1:B3)", "0"),
        ("IMPRODUCT(B1,B2)", "0"),
        ("IMPRODUCT(P1:P3)", "0"),
        ("IMSUM(P1:P3)", "0"),
        ("IMSUM(A:A)", "6+5i"),
        ("IMPRODUCT(A:A)", "0"),
        ("IMSUM(7,)", "7"),
        ("IMPRODUCT(7,)", "7"),
        ("IMSUM(,7)", "#N/A"),
        ("IMPRODUCT(,)", "#N/A"),
    ]);
}

#[test]
fn a_real_number_goes_with_either_suffix() {
    check_many(&[
        ("IMSUM(H1:H2)", "6+j"),
        ("IMSUM(H2,H1)", "6+j"),
        ("IMPRODUCT(H1:H2)", "5+5j"),
        ("IMPRODUCT(\"2j\",3)", "6j"),
        ("IMSUM(H2,\"2i\")", "#VALUE!"),
        ("IMSUM(\"0j\",\"2i\")", "#VALUE!"),
        ("IMSUM(E1:E2)", "#VALUE!"),
    ]);
}

#[test]
fn the_first_value_that_is_no_complex_number_gives_the_error() {
    check_many(&[
        ("IMSUM(C1:C2)", "#VALUE!"),
        ("IMSUM(7,TRUE)", "#VALUE!"),
        ("IMSUM({1,TRUE})", "#VALUE!"),
        ("IMSUM(D1:D2)", "#NUM!"),
        ("IMPRODUCT(7,\"\")", "#NUM!"),
        ("IMSUM(F1:F2)", "#N/A"),
        ("IMSUM(G1:G2)", "#NUM!"),
        ("IMSUM(G2,G1)", "#DIV/0!"),
        ("IMSUM(E1:E2,G2)", "#VALUE!"),
    ]);
}

#[test]
fn fn_imsub() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMSUB("13+4i","5+3i")"#);
    model._set("A2", r#"=IMSUB("13+4j","5+3j")"#);
    model._set("A3", r#"=IMSUB("5","3+4i")"#);
    model._set("A4", r#"=IMSUB("3+4i","i")"#);

    model._set("B1", "=IMSUB()");
    model._set("B2", r#"=IMSUB("1+i")"#);
    model._set("B3", r#"=IMSUB("1+i","2+i","3+i")"#);
    model._set("B4", r#"=IMSUB("text","1+i")"#);
    model._set("B5", r#"=IMSUB("1+i","1+j")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "8+i");
    assert_eq!(model._get_text("A2"), "8+j");
    assert_eq!(model._get_text("A3"), "2-4i");
    assert_eq!(model._get_text("A4"), "3+3i");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#ERROR!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
    assert_eq!(model._get_text("B5"), *"#VALUE!");
}

#[test]
fn fn_imdiv() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMDIV("-238+240i","10+24i")"#);
    model._set("A2", r#"=IMDIV("-238+240j","10+24j")"#);
    model._set("A3", r#"=IMDIV("6+8i",2)"#);
    model._set("A4", r#"=IMDIV("3+4i","i")"#);

    model._set("B1", "=IMDIV()");
    model._set("B2", r#"=IMDIV("1+i")"#);
    model._set("B3", r#"=IMDIV("1+i","2+i","3+i")"#);
    model._set("B4", r#"=IMDIV("text","1+i")"#);
    model._set("B5", r#"=IMDIV("1+i","1+j")"#);
    model._set("B6", r#"=IMDIV("1+i","0")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "5+12i");
    assert_eq!(model._get_text("A2"), "5+12j");
    assert_eq!(model._get_text("A3"), "3+4i");
    assert_eq!(model._get_text("A4"), "4-3i");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#ERROR!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
    assert_eq!(model._get_text("B5"), *"#VALUE!");
    assert_eq!(model._get_text("B6"), *"#NUM!");
}

#[test]
fn fn_improduct() {
    let mut model = new_empty_model();
    model._set("A1", r#"=IMPRODUCT("3+4i","5-3i")"#);
    model._set("A2", r#"=IMPRODUCT("1+2i",30)"#);
    model._set("A3", r#"=IMPRODUCT("3+4j","5-3j")"#);
    model._set("A4", r#"=IMPRODUCT("i","4+3i")"#);

    model._set("B1", "=IMPRODUCT()");
    model._set("B2", r#"=IMPRODUCT("text","1+i")"#);
    model._set("B3", r#"=IMPRODUCT("1+i","1+j")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "27+11i");
    assert_eq!(model._get_text("A2"), "30+60i");
    assert_eq!(model._get_text("A3"), "27+11j");
    assert_eq!(model._get_text("A4"), "-3+4i");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#NUM!");
    assert_eq!(model._get_text("B3"), *"#VALUE!");
}

#[test]
fn fn_imexp() {
    let mut model = new_empty_model();
    model._set(
        "A1",
        r#"=IMABS(IMSUB(IMEXP("1+i"), COMPLEX(1.46869393991589, 2.28735528717884)))<G1"#,
    );
    model._set(
        "A2",
        r#"=IMABS(IMSUB(IMEXP("1+j"), COMPLEX(1.46869393991589, 2.28735528717884, "j")))<G1"#,
    );
    model._set(
        "A3",
        r#"=IMABS(IMSUB(IMEXP("1"), COMPLEX(2.71828182845905, 0)))<G1"#,
    );
    model._set(
        "A4",
        r#"=IMABS(IMSUB(IMEXP("i"), COMPLEX(0.54030230586814, 0.841470984807897)))<G1"#,
    );
    model._set("G1", "0.0000001");

    model._set("B1", "=IMEXP()");
    model._set("B2", r#"=IMEXP("1+i","2+i")"#);
    model._set("B3", r#"=IMEXP("text")"#);
    model._set("B4", r#"=IMEXP("1+I")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "TRUE");
    assert_eq!(model._get_text("A2"), "TRUE");
    assert_eq!(model._get_text("A3"), "TRUE");
    assert_eq!(model._get_text("A4"), "TRUE");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
}

#[test]
fn fn_imln() {
    let mut model = new_empty_model();
    model._set(
        "A1",
        r#"=IMABS(IMSUB(IMLN("3+4i"), COMPLEX(1.6094379124341, 0.927295218001612)))<G1"#,
    );
    model._set(
        "A2",
        r#"=IMABS(IMSUB(IMLN("3+4j"), COMPLEX(1.6094379124341, 0.927295218001612, "j")))<G1"#,
    );
    model._set(
        "A3",
        r#"=IMABS(IMSUB(IMLN("3"), COMPLEX(1.09861228866811, 0)))<G1"#,
    );
    model._set(
        "A4",
        r#"=IMABS(IMSUB(IMLN("i"), COMPLEX(0, 1.5707963267949)))<G1"#,
    );
    model._set("G1", "0.0000001");

    model._set("B1", "=IMLN()");
    model._set("B2", r#"=IMLN("1+i","2+i")"#);
    model._set("B3", r#"=IMLN("text")"#);
    model._set("B4", r#"=IMLN("3+4I")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "TRUE");
    assert_eq!(model._get_text("A2"), "TRUE");
    assert_eq!(model._get_text("A3"), "TRUE");
    assert_eq!(model._get_text("A4"), "TRUE");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
}

#[test]
fn fn_imlog10() {
    let mut model = new_empty_model();
    model._set(
        "A1",
        r#"=IMABS(IMSUB(IMLOG10("3+4i"), COMPLEX(0.698970004336019, 0.402719196273373)))<G1"#,
    );
    model._set(
        "A2",
        r#"=IMABS(IMSUB(IMLOG10("3+4j"), COMPLEX(0.698970004336019, 0.402719196273373, "j")))<G1"#,
    );
    model._set(
        "A3",
        r#"=IMABS(IMSUB(IMLOG10("3"), COMPLEX(0.477121254719662, 0)))<G1"#,
    );
    model._set(
        "A4",
        r#"=IMABS(IMSUB(IMLOG10("i"), COMPLEX(0, 0.682188176920921)))<G1"#,
    );
    model._set("G1", "0.0000001");

    model._set("B1", "=IMLOG10()");
    model._set("B2", r#"=IMLOG10("1+i","2+i")"#);
    model._set("B3", r#"=IMLOG10("text")"#);
    model._set("B4", r#"=IMLOG10("3+4I")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "TRUE");
    assert_eq!(model._get_text("A2"), "TRUE");
    assert_eq!(model._get_text("A3"), "TRUE");
    assert_eq!(model._get_text("A4"), "TRUE");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
}

#[test]
fn fn_imlog2() {
    let mut model = new_empty_model();
    model._set(
        "A1",
        r#"=IMABS(IMSUB(IMLOG2("3+4i"), COMPLEX(2.32192809488736, 1.33780421245098)))<G1"#,
    );
    model._set(
        "A2",
        r#"=IMABS(IMSUB(IMLOG2("3+4j"), COMPLEX(2.32192809488736, 1.33780421245098, "j")))<G1"#,
    );
    model._set(
        "A3",
        r#"=IMABS(IMSUB(IMLOG2("3"), COMPLEX(1.58496250072116, 0)))<G1"#,
    );
    model._set(
        "A4",
        r#"=IMABS(IMSUB(IMLOG2("i"), COMPLEX(0, 2.2661800709136)))<G1"#,
    );
    model._set("G1", "0.0000001");

    model._set("B1", "=IMLOG2()");
    model._set("B2", r#"=IMLOG2("1+i","2+i")"#);
    model._set("B3", r#"=IMLOG2("text")"#);
    model._set("B4", r#"=IMLOG2("3+4I")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "TRUE");
    assert_eq!(model._get_text("A2"), "TRUE");
    assert_eq!(model._get_text("A3"), "TRUE");
    assert_eq!(model._get_text("A4"), "TRUE");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
}

#[test]
fn fn_imsqrt() {
    let mut model = new_empty_model();
    model._set(
        "A1",
        r#"=IMABS(IMSUB(IMSQRT("1+i"), COMPLEX(1.09868411346781, 0.455089860562227)))<G1"#,
    );
    model._set(
        "A2",
        r#"=IMABS(IMSUB(IMSQRT("1+j"), COMPLEX(1.09868411346781, 0.455089860562227, "j")))<G1"#,
    );
    model._set(
        "A3",
        r#"=IMABS(IMSUB(IMSQRT("3"), COMPLEX(1.73205080756888, 0)))<G1"#,
    );
    model._set(
        "A4",
        r#"=IMABS(IMSUB(IMSQRT("4i"), COMPLEX(1.4142135623731, 1.4142135623731)))<G1"#,
    );
    model._set("A5", r#"=IMSQRT("3+4i")"#);
    model._set("G1", "0.0000001");

    model._set("B1", "=IMSQRT()");
    model._set("B2", r#"=IMSQRT("1+i","2+i")"#);
    model._set("B3", r#"=IMSQRT("text")"#);
    model._set("B4", r#"=IMSQRT("1+I")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "TRUE");
    assert_eq!(model._get_text("A2"), "TRUE");
    assert_eq!(model._get_text("A3"), "TRUE");
    assert_eq!(model._get_text("A4"), "TRUE");
    assert_eq!(model._get_text("A5"), "2+i");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
}

#[test]
fn fn_imsec() {
    let mut model = new_empty_model();
    model._set(
        "A1",
        r#"=IMABS(IMSUB(IMSEC("4+3i"), COMPLEX(-0.0652940278579471, -0.0752249603027732)))<G1"#,
    );
    model._set("A2", r#"=IMABS(IMSUB(IMSEC("4+3j"), COMPLEX(-0.0652940278579471, -0.0752249603027732, "j")))<G1"#);
    model._set(
        "A3",
        r#"=IMABS(IMSUB(IMSEC("1"), COMPLEX(1.85081571768093, 0)))<G1"#,
    );
    model._set(
        "A4",
        r#"=IMABS(IMSUB(IMSEC("i"), COMPLEX(0.648054273663885, 0)))<G1"#,
    );
    model._set("G1", "0.0000001");

    model._set("B1", "=IMSEC()");
    model._set("B2", r#"=IMSEC("1+i","2+i")"#);
    model._set("B3", r#"=IMSEC("text")"#);
    model._set("B4", r#"=IMSEC("4+3I")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "TRUE");
    assert_eq!(model._get_text("A2"), "TRUE");
    assert_eq!(model._get_text("A3"), "TRUE");
    assert_eq!(model._get_text("A4"), "TRUE");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
}

#[test]
fn fn_imsech() {
    let mut model = new_empty_model();
    model._set(
        "A1",
        r#"=IMABS(IMSUB(IMSECH("4+3i"), COMPLEX(-0.0362534969158689, -0.00516434460775318)))<G1"#,
    );
    model._set("A2", r#"=IMABS(IMSUB(IMSECH("4+3j"), COMPLEX(-0.0362534969158689, -0.00516434460775318, "j")))<G1"#);
    model._set(
        "A3",
        r#"=IMABS(IMSUB(IMSECH("1"), COMPLEX(0.648054273663885, 0)))<G1"#,
    );
    model._set(
        "A4",
        r#"=IMABS(IMSUB(IMSECH("i"), COMPLEX(1.85081571768093, 0)))<G1"#,
    );
    model._set("G1", "0.0000001");

    model._set("B1", "=IMSECH()");
    model._set("B2", r#"=IMSECH("1+i","2+i")"#);
    model._set("B3", r#"=IMSECH("text")"#);
    model._set("B4", r#"=IMSECH("4+3I")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "TRUE");
    assert_eq!(model._get_text("A2"), "TRUE");
    assert_eq!(model._get_text("A3"), "TRUE");
    assert_eq!(model._get_text("A4"), "TRUE");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
}

#[test]
fn fn_imcsc() {
    let mut model = new_empty_model();
    model._set(
        "A1",
        r#"=IMABS(IMSUB(IMCSC("4+3i"), COMPLEX(-0.0754898329158637, 0.0648774713706355)))<G1"#,
    );
    model._set(
        "A2",
        r#"=IMABS(IMSUB(IMCSC("4+3j"), COMPLEX(-0.0754898329158637, 0.0648774713706355, "j")))<G1"#,
    );
    model._set(
        "A3",
        r#"=IMABS(IMSUB(IMCSC("1"), COMPLEX(1.18839510577812, 0)))<G1"#,
    );
    model._set(
        "A4",
        r#"=IMABS(IMSUB(IMCSC("i"), COMPLEX(0, -0.850918128239322)))<G1"#,
    );
    model._set("G1", "0.0000001");

    model._set("B1", "=IMCSC()");
    model._set("B2", r#"=IMCSC("1+i","2+i")"#);
    model._set("B3", r#"=IMCSC("text")"#);
    model._set("B4", r#"=IMCSC("4+3I")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "TRUE");
    assert_eq!(model._get_text("A2"), "TRUE");
    assert_eq!(model._get_text("A3"), "TRUE");
    assert_eq!(model._get_text("A4"), "TRUE");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
}

#[test]
fn fn_imcsch() {
    let mut model = new_empty_model();
    model._set(
        "A1",
        r#"=IMABS(IMSUB(IMCSCH("4+3i"), COMPLEX(-0.036275889628626, -0.0051744731840194)))<G1"#,
    );
    model._set("A2", r#"=IMABS(IMSUB(IMCSCH("4+3j"), COMPLEX(-0.036275889628626, -0.0051744731840194, "j")))<G1"#);
    model._set(
        "A3",
        r#"=IMABS(IMSUB(IMCSCH("1"), COMPLEX(0.850918128239322, 0)))<G1"#,
    );
    model._set(
        "A4",
        r#"=IMABS(IMSUB(IMCSCH("i"), COMPLEX(0, -1.18839510577812)))<G1"#,
    );
    model._set("G1", "0.0000001");

    model._set("B1", "=IMCSCH()");
    model._set("B2", r#"=IMCSCH("1+i","2+i")"#);
    model._set("B3", r#"=IMCSCH("text")"#);
    model._set("B4", r#"=IMCSCH("4+3I")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "TRUE");
    assert_eq!(model._get_text("A2"), "TRUE");
    assert_eq!(model._get_text("A3"), "TRUE");
    assert_eq!(model._get_text("A4"), "TRUE");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
}

#[test]
fn fn_imsinh() {
    let mut model = new_empty_model();
    model._set(
        "A1",
        r#"=IMABS(IMSUB(IMSINH("4+3i"), COMPLEX(-27.0168132580039, 3.85373803791938)))<G1"#,
    );
    model._set(
        "A2",
        r#"=IMABS(IMSUB(IMSINH("4+3j"), COMPLEX(-27.0168132580039, 3.85373803791938, "j")))<G1"#,
    );
    model._set(
        "A3",
        r#"=IMABS(IMSUB(IMSINH("1"), COMPLEX(1.1752011936438, 0)))<G1"#,
    );
    model._set(
        "A4",
        r#"=IMABS(IMSUB(IMSINH("i"), COMPLEX(0, 0.841470984807897)))<G1"#,
    );
    model._set("G1", "0.0000001");

    model._set("B1", "=IMSINH()");
    model._set("B2", r#"=IMSINH("1+i","2+i")"#);
    model._set("B3", r#"=IMSINH("text")"#);
    model._set("B4", r#"=IMSINH("4+3I")"#);

    model.evaluate();

    assert_eq!(model._get_text("A1"), "TRUE");
    assert_eq!(model._get_text("A2"), "TRUE");
    assert_eq!(model._get_text("A3"), "TRUE");
    assert_eq!(model._get_text("A4"), "TRUE");

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#NUM!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
}

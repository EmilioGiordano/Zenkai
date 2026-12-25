use crate::test::util::new_empty_model;

#[test]
fn large_excel_examples() {
    let mut model = new_empty_model();
    // Microsoft Excel LARGE documentation dataset
    model._set("A2", "3");
    model._set("A3", "4");
    model._set("A4", "5");
    model._set("A5", "2");
    model._set("A6", "3");
    model._set("B2", "4");
    model._set("B3", "5");
    model._set("B4", "6");
    model._set("B5", "4");
    model._set("B6", "7");

    model._set("C1", "=LARGE(A2:B6, 3)");
    model._set("C2", "=LARGE(A2:B6, 7)");
    model._set("C3", "=LARGE({1, 2, 3, 4, 5}, 1)");
    model._set("C4", "=LARGE({1, 2, 3, 4, 5}, 5)");

    model.evaluate();

    assert_eq!(model._get_text("C1"), *"5");
    assert_eq!(model._get_text("C2"), *"4");
    assert_eq!(model._get_text("C3"), *"5");
    assert_eq!(model._get_text("C4"), *"1");
}

#[test]
fn large_text_and_booleans_in_range() {
    let mut model = new_empty_model();
    model._set("A1", "5");
    model._set("A2", "text");
    model._set("A3", "TRUE");
    model._set("A4", "8");
    model._set("A5", "1");
    model._set("B1", "=LARGE(A1:A5, 2)");
    model._set("B2", "=LARGE(A1:A5, 4)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"5");
    assert_eq!(model._get_text("B2"), *"#NUM!");
}

#[test]
fn large_errors_and_wrong_arg_counts() {
    let mut model = new_empty_model();
    model._set("A1", "5");
    model._set("A2", "3");

    model._set("B1", "=LARGE()");
    model._set("B2", "=LARGE(A1:A2)");
    model._set("B3", "=LARGE(A1:A2, 1, 2)");
    model._set("B4", "=LARGE(D1:D5, 1)");
    model._set("B5", "=LARGE(A1:A2, 0)");
    model._set("B6", "=LARGE(A1:A2, -1)");
    model._set("B7", "=LARGE(A1:A2, 3)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#ERROR!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
    assert_eq!(model._get_text("B5"), *"#NUM!");
    assert_eq!(model._get_text("B6"), *"#NUM!");
    assert_eq!(model._get_text("B7"), *"#NUM!");
}

#[test]
fn small_excel_examples() {
    let mut model = new_empty_model();
    // Microsoft Excel SMALL documentation datasets
    for (row, val) in ["3", "4", "5", "2", "3", "4", "5", "6", "4", "7"]
        .iter()
        .enumerate()
    {
        model._set(&format!("A{}", row + 2), val);
    }
    for (row, val) in ["1", "4", "8", "3", "7", "12", "54", "8", "23"]
        .iter()
        .enumerate()
    {
        model._set(&format!("B{}", row + 2), val);
    }

    model._set("C1", "=SMALL(A2:A11, 4)");
    model._set("C2", "=SMALL(B2:B10, 2)");
    model._set("C3", "=SMALL({1, 2, 3, 4, 5}, 1)");
    model._set("C4", "=SMALL({1, 2, 3, 4, 5}, 5)");

    model.evaluate();

    assert_eq!(model._get_text("C1"), *"4");
    assert_eq!(model._get_text("C2"), *"3");
    assert_eq!(model._get_text("C3"), *"1");
    assert_eq!(model._get_text("C4"), *"5");
}

#[test]
fn small_text_and_booleans_in_range() {
    let mut model = new_empty_model();
    model._set("A1", "5");
    model._set("A2", "text");
    model._set("A3", "FALSE");
    model._set("A4", "8");
    model._set("A5", "2");
    model._set("B1", "=SMALL(A1:A5, 2)");
    model._set("B2", "=SMALL(A1:A5, 4)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"5");
    assert_eq!(model._get_text("B2"), *"#NUM!");
}

#[test]
fn small_errors_and_wrong_arg_counts() {
    let mut model = new_empty_model();
    model._set("A1", "5");
    model._set("A2", "3");

    model._set("B1", "=SMALL()");
    model._set("B2", "=SMALL(A1:A2)");
    model._set("B3", "=SMALL(A1:A2, 1, 2)");
    model._set("B4", "=SMALL(D1:D5, 1)");
    model._set("B5", "=SMALL(A1:A2, 0)");
    model._set("B6", "=SMALL(A1:A2, -1)");
    model._set("B7", "=SMALL(A1:A2, 3)");

    model.evaluate();

    assert_eq!(model._get_text("B1"), *"#ERROR!");
    assert_eq!(model._get_text("B2"), *"#ERROR!");
    assert_eq!(model._get_text("B3"), *"#ERROR!");
    assert_eq!(model._get_text("B4"), *"#NUM!");
    assert_eq!(model._get_text("B5"), *"#NUM!");
    assert_eq!(model._get_text("B6"), *"#NUM!");
    assert_eq!(model._get_text("B7"), *"#NUM!");
}

#[test]
fn a_name_is_read_once_for_every_position_asked_for() {
    let mut model = new_empty_model();
    model.new_defined_name("draw", None, "=RAND()").unwrap();
    model._set("A1", "=LARGE(draw,{1,1})");
    model._set("A2", "=COUNT(A1:B1)");
    model.evaluate();
    assert_eq!(model._get_text("A2"), "2");
    assert_eq!(model._get_text("A1"), model._get_text("B1"));
}

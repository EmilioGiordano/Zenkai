use crate::test::util::new_empty_model;

#[test]
fn arguments_smoke_test() {
    let mut model = new_empty_model();
    model._set("A1", "=MEDIAN()");
    model._set("A2", "=MEDIAN(1, 2, 3, 4, 5)");
    model._set("A3", "=MEDIAN(1, 2, 3, 4, 5, 6)");
    model._set("A4", "=MEDIAN(1, )");
    model._set("A5", "=MEDIAN(1,   , 3)");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"#ERROR!");
    assert_eq!(model._get_text("A2"), *"3");
    assert_eq!(model._get_text("A3"), *"3.5");
    assert_eq!(model._get_text("A4"), *"1");
    assert_eq!(model._get_text("A5"), *"2");
}

#[test]
fn ranges() {
    let mut model = new_empty_model();
    model._set("A2", "1");
    model._set("A3", "2");
    model._set("A4", "3");
    model._set("A5", "4");
    model._set("A6", "5");
    model._set("A7", "6");
    model._set("B1", "=MEDIAN(A2:A6)");
    model._set("B2", "=MEDIAN(A2:A7)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), *"3");
    assert_eq!(model._get_text("B2"), *"3.5");
}

#[test]
fn arrays() {
    let mut model = new_empty_model();
    model._set("A1", "=MEDIAN({1, 2, 3})");
    model._set("A2", "=MEDIAN({1; 2; 3})");
    model._set("A3", "=MEDIAN({1, 2; 3, 4})");
    model._set("A4", "=MEDIAN({1, 2; 3, 4; 5, 6})");

    model.evaluate();

    assert_eq!(model._get_text("A1"), *"2");
    assert_eq!(model._get_text("A2"), *"2");
    assert_eq!(model._get_text("A3"), *"2.5");
    assert_eq!(model._get_text("A4"), *"3.5");
}

#[test]
fn text_and_booleans_in_range_are_ignored() {
    let mut model = new_empty_model();
    model._set("A1", "3");
    model._set("A2", "5");
    model._set("A3", "Text");
    model._set("A4", "TRUE");
    model._set("A5", "8");
    model._set("A6", "7");
    model._set("B1", "=MEDIAN(A1:A6)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), *"6");
}

#[test]
fn empty_range() {
    let mut model = new_empty_model();
    model._set("B1", "=MEDIAN(A1:A5)");
    model.evaluate();
    assert_eq!(model._get_text("B1"), *"#NUM!");
}

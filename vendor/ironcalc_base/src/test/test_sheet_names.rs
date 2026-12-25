#![allow(clippy::unwrap_used)]

use crate::test::util::new_empty_model;

#[test]
fn sheet_number_name() {
    let mut model = new_empty_model();
    model.new_sheet();
    model._set("A1", "7");
    model._set("A2", "=Sheet2!C3");
    model.evaluate();
    model.rename_sheet("Sheet2", "2024").unwrap();
    model.evaluate();
    assert_eq!(model.workbook.get_worksheet_names(), ["Sheet1", "2024"]);
    assert_eq!(model._get_text("A2"), "0");
}

#[test]
fn a_formula_finds_a_sheet_whatever_the_case_and_shows_its_name_as_the_sheet_does() {
    let mut model = new_empty_model();
    for name in ["Sales", "North Sales", "A\u{f1}o"] {
        model.add_sheet(name).unwrap();
        model._set(&format!("{name}!A1"), "7");
        model._set(&format!("{name}!A2"), "3");
    }
    let cases = [
        ("=sales!A1", "=Sales!A1", "7"),
        ("=SALES!$A$1", "=Sales!$A$1", "7"),
        ("=SUM(sAlEs!A1:A2)", "=SUM(Sales!A1:A2)", "10"),
        ("='north sales'!A2", "='North Sales'!A2", "3"),
        ("=A\u{d1}O!A1", "=A\u{f1}o!A1", "7"),
        ("=sheet1!B1", "=Sheet1!B1", "0"),
        ("=Sales!A1", "=Sales!A1", "7"),
        ("=salez!A1", "=salez!A1", "#REF!"),
    ];
    for (typed, shown, value) in cases {
        model._set("A1", typed);
        model.evaluate();
        assert_eq!(model._get_formula("A1"), shown, "{typed}");
        assert_eq!(model._get_text("A1"), value, "{typed}");
    }
}

#[test]
fn a_sheet_named_in_another_case_is_followed_when_it_is_renamed_deleted_or_added() {
    let mut model = new_empty_model();
    model._set("A1", "=sales!A1");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "#REF!");

    model.add_sheet("Sales").unwrap();
    model._set("Sales!A1", "7");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "7");

    model.rename_sheet("Sales", "Orders").unwrap();
    model.evaluate();
    assert_eq!(model._get_formula("A1"), "=Orders!A1");
    assert_eq!(model._get_text("A1"), "7");

    model._set("A1", "=ORDERS!A1");
    model.delete_sheet_by_name("Orders").unwrap();
    model.evaluate();
    assert_eq!(model._get_formula("A1"), "=#REF!");
    assert_eq!(model._get_text("A1"), "#REF!");
}

#[test]
fn a_defined_name_finds_a_sheet_whatever_the_case() {
    let mut model = new_empty_model();
    model.add_sheet("Sales").unwrap();
    model._set("Sales!A1", "7");
    model.new_defined_name("Rate", None, "sales!$A$1").unwrap();
    model._set("A1", "=Rate*2");
    model.evaluate();
    assert_eq!(model._get_text("A1"), "14");
}

use crate::test::util::new_empty_model;

// Column, lookup value, and the position Excel 2021 finds for the next smaller item from the
// first and from the last, and for the next larger one from the first and from the last.
const MEASURED: [(&str, &str, [&str; 4]); 17] = [
    ("A", "0", ["3", "3", "1", "1"]),
    ("A", "-1", ["3", "3", "1", "1"]),
    ("A", "8", ["1", "1", "2", "2"]),
    ("A", "\"\"", ["1", "1", "2", "2"]),
    ("A", "FALSE", ["1", "1", "2", "2"]),
    ("A", "Z99", ["2", "2", "2", "2"]),
    ("B", "\"\"", ["#N/A", "#N/A", "1", "1"]),
    ("B", "\"a\"", ["#N/A", "#N/A", "1", "1"]),
    ("B", "\"z\"", ["1", "1", "2", "3"]),
    ("B", "Z99", ["2", "3", "2", "3"]),
    ("C", "0", ["#N/A", "#N/A", "1", "3"]),
    ("C", "FALSE", ["#N/A", "#N/A", "1", "3"]),
    ("D", "FALSE", ["#N/A", "#N/A", "1", "1"]),
    ("D", "TRUE", ["1", "1", "1", "1"]),
    ("E", "8", ["1", "1", "2", "2"]),
    ("E", "Z99", ["3", "3", "3", "3"]),
    ("A", "NA()", ["#N/A", "#N/A", "#N/A", "#N/A"]),
];

#[test]
fn a_blank_is_the_largest_item_of_a_search_for_a_neighbour() {
    let mut model = new_empty_model();
    // C1:C3 is blank, and so is the end of the others.
    for (cell, input) in [
        ("A1", "5"),
        ("A3", "-3"),
        ("B1", "b"),
        ("D1", "TRUE"),
        ("E1", "5"),
        ("E2", "=NA()"),
        ("K1", "1"),
        ("K2", "2"),
        ("K3", "3"),
    ] {
        model._set(cell, input);
    }
    let searches = [("-1", "1"), ("-1", "-1"), ("1", "1"), ("1", "-1")];
    for (column, value, expected) in MEASURED {
        for ((mode, search), position) in searches.into_iter().zip(expected) {
            let range = format!("{column}1:{column}3");
            let xmatch = format!("=XMATCH({value},{range},{mode},{search})");
            let xlookup = format!("=XLOOKUP({value},{range},K1:K3,,{mode},{search})");
            model._set("M1", &xmatch);
            model._set("M2", &xlookup);
            model.evaluate();
            assert_eq!(model._get_text("M1"), position, "{xmatch}");
            assert_eq!(model._get_text("M2"), position, "{xlookup}");
        }
    }
}

// The same searches in a whole column or row, whose cells after the data are blank.
const MEASURED_IN_WHOLE: [(&str, &str, [&str; 4]); 12] = [
    ("A:A", "2.5", ["2", "2", "3", "3"]),
    ("A:A", "10", ["3", "3", "4", "1048576"]),
    ("A:A", "Sheet1!Z99", ["4", "1048576", "4", "1048576"]),
    ("C:C", "2.5", ["#N/A", "#N/A", "1", "1"]),
    ("C:C", "10", ["3", "3", "2", "1048576"]),
    ("C:C", "Sheet1!Z99", ["2", "1048576", "2", "1048576"]),
    ("B:B", "2.5", ["#N/A", "#N/A", "1", "1048576"]),
    ("B:B", "10", ["#N/A", "#N/A", "1", "1048576"]),
    ("B:B", "Sheet1!Z99", ["1", "1048576", "1", "1048576"]),
    ("7:7", "2.5", ["#N/A", "#N/A", "5", "5"]),
    ("7:7", "10", ["7", "7", "1", "16384"]),
    ("7:7", "Sheet1!Z99", ["1", "16384", "1", "16384"]),
];

#[test]
fn a_whole_column_or_row_ends_in_blanks_wherever_its_data_ends() {
    let mut model = new_empty_model();
    model.new_sheet();
    for (cell, input) in [
        ("A1", "1"),
        ("A2", "2"),
        ("A3", "3"),
        ("C1", "5"),
        ("C3", "7"),
        ("E7", "5"),
        ("G7", "7"),
    ] {
        model._set(cell, input);
    }
    let searches = [("-1", "1"), ("-1", "-1"), ("1", "1"), ("1", "-1")];
    // A cell elsewhere makes the used area larger, which changes no answer.
    for elsewhere in ["", "1"] {
        model._set("K20", elsewhere);
        for (range, value, expected) in MEASURED_IN_WHOLE {
            let line = if range == "7:7" { "COLUMN" } else { "ROW" };
            for ((mode, search), position) in searches.into_iter().zip(expected) {
                let range = format!("Sheet1!{range}");
                let xmatch = format!("=XMATCH({value},{range},{mode},{search})");
                let xlookup = format!("={line}(XLOOKUP({value},{range},{range},,{mode},{search}))");
                model._set("Sheet2!M1", &xmatch);
                model._set("Sheet2!M2", &xlookup);
                model.evaluate();
                assert_eq!(model._get_text("Sheet2!M1"), position, "{xmatch}");
                assert_eq!(model._get_text("Sheet2!M2"), position, "{xlookup}");
            }
        }
    }
}

#[test]
fn an_error_looked_up_is_the_result() {
    let mut model = new_empty_model();
    model._set("A1", "=1/0");
    model._set("A2", "5");
    for mode in ["0", "-1", "1"] {
        model._set("M1", &format!("=XMATCH(A1,A1:A2,{mode})"));
        model._set("M2", &format!("=XLOOKUP(A1,A1:A2,A1:A2,\"no\",{mode})"));
        model.evaluate();
        assert_eq!(model._get_text("M1"), "#DIV/0!", "{mode}");
        assert_eq!(model._get_text("M2"), "#DIV/0!", "{mode}");
    }
}

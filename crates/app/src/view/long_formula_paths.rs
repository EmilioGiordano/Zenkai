use gpui_kit::TestAppContext;
use zenkai_engine::Workbook;

use super::harness::Harness;

// The longest formula Excel takes, a level for each term.
#[gpui_kit::test]
fn a_formula_of_thousands_of_terms_is_entered_selected_copied_and_pasted(cx: &mut TestAppContext) {
    for formula in [
        format!("=1{}", "+1".repeat(4_095)),
        format!("=1{}", "%".repeat(8_190)),
    ] {
        let mut app = Harness::open(cx, Workbook::new_empty().unwrap());
        app.select("A1:A1");
        app.commit_to_selection(&formula);
        app.select("B2:B2");
        app.select("A1:A1");
        assert!(app.input("A1") == formula);
        app.press("ctrl-c");
        app.select("C3:C3");
        app.press("ctrl-v");
        assert!(app.input("C3") == formula);
        app.undo();
        assert_eq!(app.input("C3"), "");
    }
}

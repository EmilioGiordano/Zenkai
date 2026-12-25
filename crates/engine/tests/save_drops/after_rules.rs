// What a sheet has after its conditional formats. The rule of a data bar holds an extension
// list of its own, and what follows the rules must not go before that one.

use std::path::{Path, PathBuf};

use rust_xlsxwriter::{
    Chart, ChartType, ConditionalFormatDataBar, DataValidation, DataValidationRule, Note, Table,
    Worksheet,
};

use super::{Edit, WORKSHEET_ORDER, assert_sound, children, held_sheet, part, saved_after, source};
use super::{HELD_PART, with_held_sheet_replaced};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const PRINT_SETTINGS: [&str; 4] = ["pageMargins", "pageSetup", "headerFooter", "rowBreaks"];

fn add_bars_and_print_settings(held: &mut Worksheet) {
    held.set_margins(1.25, 0.4, 1.5, 1.0, 0.2, 0.5);
    held.set_landscape();
    held.set_header("&CTitle");
    held.set_page_breaks(&[2]).unwrap();
    for column in 0..2 {
        held.add_conditional_format(0, column, 2, column, &ConditionalFormatDataBar::new())
            .unwrap();
    }
}

const LINKED: [&str; 5] = [
    "dataValidations",
    "hyperlinks",
    "drawing",
    "legacyDrawing",
    "tableParts",
];

fn add_linked(held: &mut Worksheet) {
    let mut chart = Chart::new(ChartType::Column);
    chart.add_series().set_values("Held!$A$1:$A$3");
    held.insert_chart(5, 5, &chart).unwrap();
    held.insert_note(8, 0, &Note::new("Said")).unwrap();
    let rule = DataValidation::new().allow_whole_number(DataValidationRule::Between(1, 10));
    held.add_data_validation(9, 3, 9, 3, &rule).unwrap();
    held.write_url(6, 0, "https://example.com").unwrap();
    held.add_table(10, 0, 13, 1, &Table::new()).unwrap();
}

// Each element of the sheet by its name, and the element it is in. Extension lists are left
// out: a rule has its own.
fn parents(sheet: &str) -> Vec<(String, String)> {
    let document = roxmltree::Document::parse(sheet).unwrap();
    document
        .descendants()
        .filter(|node| node.tag_name().namespace() == Some(MAIN))
        .filter(|node| {
            let name = node.tag_name().name();
            name != "extLst" && WORKSHEET_ORDER.contains(&name)
        })
        .map(|node| {
            let parent = node.parent().unwrap().tag_name().name();
            (node.tag_name().name().to_string(), parent.to_string())
        })
        .collect()
}

fn assert_well_placed(sheet: &str) {
    for (name, parent) in parents(sheet) {
        assert_eq!(parent, "worksheet", "{name} in {sheet}");
    }
    let places: Vec<usize> = children(sheet)
        .iter()
        .map(|name| WORKSHEET_ORDER.iter().position(|n| n == name).unwrap())
        .collect();
    assert!(places.is_sorted(), "{sheet}");
}

// The elements with these names, as they are written.
fn texts(sheet: &str, names: &[&str]) -> Vec<String> {
    let document = roxmltree::Document::parse(sheet).unwrap();
    names
        .iter()
        .map(|name| {
            let node = document
                .descendants()
                .find(|node| node.tag_name().name() == *name)
                .unwrap_or_else(|| panic!("no {name} in {sheet}"));
            sheet[node.range()].to_string()
        })
        .collect()
}

#[test]
fn print_settings_go_after_the_rule_of_a_data_bar() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), add_bars_and_print_settings);
    let before = held_sheet(&std::fs::read(&path).unwrap());
    assert_well_placed(&before);
    for edit in [Edit::SameSheet, Edit::OtherKind] {
        let saved = saved_after(&path, edit);
        let sheet = held_sheet(&saved.bytes);
        assert_well_placed(&sheet);
        for name in PRINT_SETTINGS {
            assert!(
                children(&sheet).iter().any(|n| n == name),
                "{edit:?} {name}"
            );
        }
    }
}

// The save counted them as kept.
#[test]
fn charts_notes_links_and_tables_go_after_the_rule_of_a_data_bar() {
    let dir = tempfile::tempdir().unwrap();
    let path = source(dir.path(), |held| {
        add_bars_and_print_settings(held);
        add_linked(held);
    });
    let original = std::fs::read(&path).unwrap();
    let saved = saved_after(&path, Edit::SameSheet);
    assert_sound(&saved, &original);
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    let sheet = held_sheet(&saved.bytes);
    assert_well_placed(&sheet);
    for name in PRINT_SETTINGS.iter().chain(&LINKED) {
        assert!(children(&sheet).iter().any(|n| n == name), "{name}");
    }
}

// As version 0.1.4 saved it: what follows the rules is in the rule of the first bar.
fn damaged(dir: &Path, add: impl FnOnce(&mut Worksheet)) -> PathBuf {
    let path = source(dir, |held| {
        add_bars_and_print_settings(held);
        add(held);
    });
    let sheet = held_sheet(&std::fs::read(&path).unwrap());
    let in_rule = sheet.find("<extLst").unwrap();
    let last_rule = "</conditionalFormatting>";
    let start = sheet.rfind(last_rule).unwrap() + last_rule.len();
    let end = sheet.rfind("<extLst").unwrap();
    assert!(in_rule < start && start < end);
    let moved = [
        &sheet[..in_rule],
        &sheet[start..end],
        &sheet[in_rule..start],
        &sheet[end..],
    ]
    .concat();
    with_held_sheet_replaced(&path, &[(sheet.as_str(), moved.as_str())]);
    for name in PRINT_SETTINGS {
        let misplaced = (name.to_string(), "cfRule".to_string());
        assert!(parents(&moved).contains(&misplaced), "{name}");
    }
    path
}

#[test]
fn print_settings_an_older_save_left_in_a_rule_go_back_to_the_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let saved = saved_after(&damaged(dir.path(), |_| {}), Edit::SameSheet);
    let sheet = held_sheet(&saved.bytes);
    assert_well_placed(&sheet);

    let sound_dir = tempfile::tempdir().unwrap();
    let sound = source(sound_dir.path(), add_bars_and_print_settings);
    let expected = held_sheet(&saved_after(&sound, Edit::SameSheet).bytes);
    assert_eq!(
        texts(&sheet, &PRINT_SETTINGS),
        texts(&expected, &PRINT_SETTINGS)
    );
}

#[test]
fn a_damaged_sheet_nobody_edited_is_copied_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = damaged(dir.path(), add_linked);
    let before = std::fs::read(&path).unwrap();
    let saved = saved_after(&path, Edit::OtherSheet);
    assert_eq!(part(&saved.bytes, HELD_PART), part(&before, HELD_PART));
}

#[test]
fn a_chart_an_older_save_left_in_a_rule_goes_back_to_the_sheet() {
    let dir = tempfile::tempdir().unwrap();
    let path = damaged(dir.path(), add_linked);
    let original = std::fs::read(&path).unwrap();
    let misplaced = held_sheet(&original);
    let saved = saved_after(&path, Edit::SameSheet);
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    assert_sound(&saved, &original);
    let sheet = held_sheet(&saved.bytes);
    assert_well_placed(&sheet);
    let pointing = ["drawing", "legacyDrawing"];
    assert_eq!(texts(&sheet, &pointing), texts(&misplaced, &pointing));
    for name in PRINT_SETTINGS.iter().chain(&LINKED) {
        assert!(children(&sheet).iter().any(|n| n == name), "{name}");
    }
}

// A save of a small edit in a long sheet copies what is around its rows, damage included.
#[test]
fn a_long_damaged_sheet_is_repaired_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = damaged(dir.path(), |held| {
        for row in 20..6_000 {
            held.write_number(row, 0, f64::from(row)).unwrap();
        }
    });
    let saved = saved_after(&path, Edit::SameSheet);
    assert_well_placed(&held_sheet(&saved.bytes));
}

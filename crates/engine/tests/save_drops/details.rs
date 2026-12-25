// Details of a sheet the grid does not show in full. An edit in the sheet writes its part
// again, and must write them back.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use zenkai_engine::{Engine, open_xlsx};
use zenkai_types::SheetId;

use super::{Edit, held_sheet, save, saved_after, source, with_held_sheet_replaced};

const VIEW_START: &str = "<sheetViews>";
const VIEW_END: &str = "</sheetViews>";

const BAR: &str = concat!(
    r#"</sheetData><conditionalFormatting sqref="A1:A3"><cfRule type="dataBar" priority="1">"#,
    r#"<dataBar><cfvo type="min"/><cfvo type="max"/><color rgb="FF638EC6"/></dataBar><extLst>"#,
    r#"<ext uri="{B025F937-C7B1-47D3-B67F-A62EFF666E3E}" "#,
    r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
    r#"<x14:id>{00000000-0000-0000-0000-000000000001}</x14:id></ext></extLst></cfRule>"#,
    r#"</conditionalFormatting>"#
);

fn with_bar(dir: &Path, attributes: &str, colors: &str) -> PathBuf {
    let path = source(dir, |_| {});
    let extension = format!(
        concat!(
            r#"<extLst><ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" "#,
            r#"xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
            r#"<x14:conditionalFormattings><x14:conditionalFormatting "#,
            r#"xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">"#,
            r#"<x14:cfRule type="dataBar" id="{{00000000-0000-0000-0000-000000000001}}">"#,
            r#"<x14:dataBar{}><x14:cfvo type="autoMin"/><x14:cfvo type="autoMax"/>{}"#,
            r#"</x14:dataBar></x14:cfRule><xm:sqref>A1:A3</xm:sqref>"#,
            r#"</x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>"#,
            r#"</worksheet>"#
        ),
        attributes, colors
    );
    with_held_sheet_replaced(
        &path,
        &[("</sheetData>", BAR), ("</worksheet>", extension.as_str())],
    );
    path
}

// Excel leaves out what has the default of the format, 10 and 90 for the lengths.
#[test]
fn a_data_bar_without_lengths_keeps_the_default_ones() {
    let dir = tempfile::tempdir().unwrap();
    let path = with_bar(
        dir.path(),
        "",
        r#"<x14:negativeFillColor rgb="FF00FF00"/><x14:axisColor rgb="FF000000"/>"#,
    );
    let saved = saved_after(&path, Edit::SameSheet);
    let (attributes, _) = look_of_the_bar(&held_sheet(&saved.bytes));
    let expected = [("maxLength", "90"), ("minLength", "10")];
    let written: Vec<(&str, &str)> = attributes
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    assert_eq!(written, expected);
}

type Look = (BTreeMap<String, String>, Vec<(String, String)>);

// The attributes of the extended bar, and its elements in file order with their colour.
fn look_of_the_bar(sheet: &str) -> Look {
    let document = roxmltree::Document::parse(sheet).unwrap();
    let bar = document
        .descendants()
        .filter(|node| node.tag_name().name() == "dataBar")
        .find(|node| {
            node.children()
                .any(|n| n.attribute("type") == Some("autoMin"))
        })
        .unwrap();
    let attributes = bar
        .attributes()
        .map(|a| (a.name().to_string(), a.value().to_string()))
        .collect();
    let elements = bar
        .children()
        .filter(roxmltree::Node::is_element)
        .map(|node| {
            let color = node.attribute("rgb").unwrap_or_default().to_string();
            (node.tag_name().name().to_string(), color)
        })
        .collect();
    (attributes, elements)
}

#[test]
fn a_data_bar_keeps_its_borders_axis_and_lengths() {
    let looks = [
        (
            concat!(
                r#" minLength="0" maxLength="100" border="1" "#,
                r#"negativeBarBorderColorSameAsPositive="0""#
            ),
            concat!(
                r#"<x14:borderColor rgb="FF638EC6"/><x14:negativeFillColor rgb="FF00FF00"/>"#,
                r#"<x14:negativeBorderColor rgb="FFFF00FF"/><x14:axisColor rgb="FF112233"/>"#
            ),
        ),
        (
            concat!(
                r#" minLength="5" maxLength="80" gradient="0" direction="rightToLeft" "#,
                r#"negativeBarColorSameAsPositive="1" axisPosition="none""#
            ),
            "",
        ),
        (
            r#" minLength="0" maxLength="100" axisPosition="middle""#,
            r#"<x14:negativeFillColor rgb="FF00FF00"/><x14:axisColor rgb="FF000000"/>"#,
        ),
    ];
    for (attributes, colors) in looks {
        let dir = tempfile::tempdir().unwrap();
        let path = with_bar(dir.path(), attributes, colors);
        let before = look_of_the_bar(&held_sheet(&std::fs::read(&path).unwrap()));
        for edit in [Edit::SameSheet, Edit::OtherKind] {
            let saved = saved_after(&path, edit);
            assert_eq!(
                look_of_the_bar(&held_sheet(&saved.bytes)),
                before,
                "{edit:?}"
            );
        }
    }
}

fn icon_sets(sheet: &str) -> Vec<(String, bool)> {
    let document = roxmltree::Document::parse(sheet).unwrap();
    document
        .descendants()
        .filter(|node| node.tag_name().name() == "iconSet")
        .map(|node| {
            let name = node.attribute("iconSet").unwrap_or_default().to_string();
            (name, node.attribute("reverse") == Some("1"))
        })
        .collect()
}

#[test]
fn icons_in_reverse_order_stay_reversed() {
    let sets = [
        ("3TrafficLights1", 3),
        ("3Arrows", 3),
        ("4RedToBlack", 4),
        ("5Arrows", 5),
        ("4Rating", 4),
        ("5Quarters", 5),
    ];
    for (set, count) in sets {
        for (written, reversed) in [
            (r#" reverse="1""#, true),
            (r#" reverse="true""#, true),
            ("", false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = source(dir.path(), |_| {});
            let ends: String = (0..count)
                .map(|i| format!(r#"<cfvo type="percent" val="{}"/>"#, i * 100 / count))
                .collect();
            let rule = format!(
                concat!(
                    r#"</sheetData><conditionalFormatting sqref="A1:A3"><cfRule type="iconSet" "#,
                    r#"priority="1"><iconSet iconSet="{}"{}>{}</iconSet></cfRule>"#,
                    r#"</conditionalFormatting>"#
                ),
                set, written, ends
            );
            with_held_sheet_replaced(&path, &[("</sheetData>", rule.as_str())]);
            for edit in [Edit::SameSheet, Edit::OtherKind] {
                let saved = saved_after(&path, edit);
                assert_eq!(
                    icon_sets(&held_sheet(&saved.bytes)),
                    [(set.to_string(), reversed)],
                    "{written} {edit:?}"
                );
            }
        }
    }
}

fn with_view(dir: &Path, inside: &str) -> PathBuf {
    let path = source(dir, |_| {});
    let sheet = held_sheet(&std::fs::read(&path).unwrap());
    let start = sheet.find(VIEW_START).unwrap();
    let end = sheet.find(VIEW_END).unwrap() + VIEW_END.len();
    let views = format!(
        r#"{VIEW_START}<sheetView tabSelected="1" workbookViewId="0">{inside}</sheetView>{VIEW_END}"#
    );
    with_held_sheet_replaced(&path, &[(&sheet[start..end], views.as_str())]);
    path
}

fn pane(sheet: &str) -> Option<BTreeMap<String, String>> {
    let document = roxmltree::Document::parse(sheet).unwrap();
    let pane = document
        .descendants()
        .find(|node| node.tag_name().name() == "pane")?;
    let attributes = pane
        .attributes()
        .map(|a| (a.name().to_string(), a.value().to_string()));
    Some(attributes.collect())
}

fn selected_panes(sheet: &str) -> Vec<Option<String>> {
    let document = roxmltree::Document::parse(sheet).unwrap();
    document
        .descendants()
        .filter(|node| node.tag_name().name() == "selection")
        .map(|node| node.attribute("pane").map(str::to_string))
        .collect()
}

const SPLIT: &str = concat!(
    r#"<pane xSplit="2400" ySplit="900" topLeftCell="C4" activePane="bottomRight"/>"#,
    r#"<selection pane="topRight"/><selection pane="bottomLeft"/>"#,
    r#"<selection pane="bottomRight" activeCell="C5" sqref="C5"/>"#
);

#[test]
fn a_split_that_is_not_frozen_is_kept() {
    let panes = [
        SPLIT,
        concat!(
            r#"<pane ySplit="900" topLeftCell="A4" activePane="bottomLeft" state="split"/>"#,
            r#"<selection pane="bottomLeft" activeCell="A5" sqref="A5"/>"#
        ),
        concat!(
            r#"<pane xSplit="2" ySplit="3" topLeftCell="C4" activePane="bottomRight" "#,
            r#"state="frozenSplit"/><selection pane="bottomRight" activeCell="C5" sqref="C5"/>"#
        ),
    ];
    for inside in panes {
        let dir = tempfile::tempdir().unwrap();
        let path = with_view(dir.path(), inside);
        let before = pane(&held_sheet(&std::fs::read(&path).unwrap())).unwrap();
        for edit in [Edit::SameSheet, Edit::OtherKind] {
            let saved = saved_after(&path, edit);
            let sheet = held_sheet(&saved.bytes);
            assert_eq!(pane(&sheet), Some(before.clone()), "{edit:?}");
            assert!(sheet.find("<pane ") < sheet.find("<selection"), "{sheet}");
            // The selection the sheet is written with belongs to the pane that has the focus.
            assert_eq!(
                selected_panes(&sheet),
                [before.get("activePane").cloned()],
                "{edit:?}"
            );
        }
    }
}

#[test]
fn rows_frozen_over_a_split_take_its_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = with_view(dir.path(), SPLIT);
    let mut book = open_xlsx(&path).unwrap().workbook;
    book.set_frozen(SheetId(0), 1, 0).unwrap();
    let saved = save(&book, &dir.path().join("frozen.xlsx"));
    let sheet = held_sheet(&saved.bytes);
    assert_eq!(sheet.matches("<pane ").count(), 1, "{sheet}");
    assert_eq!(pane(&sheet).unwrap()["state"], "frozen");
}

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";

// Names only the extension has: Excel refuses them in the main schema.
const EXTENDED_SETS: [(&str, usize); 3] = [("3Stars", 3), ("3Triangles", 3), ("5Boxes", 5)];

#[derive(Debug, PartialEq)]
struct IconRule {
    namespace: String,
    set: String,
    range: String,
    priority: String,
    attributes: [Option<String>; 2],
    thresholds: Vec<(String, String, Option<String>)>,
}

fn owned(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.attribute(name).map(str::to_string)
}

fn icon_rules(sheet: &str) -> Vec<IconRule> {
    let document = roxmltree::Document::parse(sheet).unwrap();
    document
        .descendants()
        .filter(|node| node.tag_name().name() == "iconSet")
        .map(|icons| {
            let rule = icons.parent().unwrap();
            let formatting = rule.parent().unwrap();
            let range = formatting
                .children()
                .find(|node| node.tag_name().name() == "sqref")
                .and_then(|node| node.text())
                .or(formatting.attribute("sqref"));
            let thresholds = icons
                .children()
                .filter(|node| node.tag_name().name() == "cfvo")
                .map(|cfvo| {
                    let formula = cfvo.children().find(|node| node.is_element());
                    let value = formula
                        .and_then(|node| node.text())
                        .or(cfvo.attribute("val"));
                    let kind = cfvo.attribute("type").unwrap_or_default();
                    (
                        kind.to_string(),
                        value.unwrap_or_default().to_string(),
                        owned(cfvo, "gte"),
                    )
                })
                .collect();
            IconRule {
                namespace: icons.tag_name().namespace().unwrap_or_default().to_string(),
                set: owned(icons, "iconSet").unwrap_or_default(),
                range: range.unwrap_or_default().to_string(),
                priority: owned(rule, "priority").unwrap_or_default(),
                attributes: [owned(icons, "reverse"), owned(icons, "showValue")],
                thresholds,
            }
        })
        .collect()
}

fn extended_icons(set: &str, count: usize, attributes: &str) -> String {
    let thresholds: String = (0..count)
        .map(|at| {
            let gte = if at == 1 { r#" gte="0""# } else { "" };
            let value = at * 100 / count;
            format!(r#"<x14:cfvo type="percent"{gte}><xm:f>{value}</xm:f></x14:cfvo>"#)
        })
        .collect();
    format!(
        concat!(
            r#"<extLst><ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" xmlns:x14="{}">"#,
            r#"<x14:conditionalFormattings><x14:conditionalFormatting "#,
            r#"xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">"#,
            r#"<x14:cfRule type="iconSet" priority="1" id="{{00000000-0000-0000-0000-0000000000AA}}">"#,
            r#"<x14:iconSet iconSet="{}"{}>{}</x14:iconSet></x14:cfRule><xm:sqref>A1:A3</xm:sqref>"#,
            r#"</x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst></worksheet>"#
        ),
        X14, set, attributes, thresholds
    )
}

// Issue 954: they were written as rules of the main schema, and the boxes as 5Rating.
#[test]
fn icon_sets_of_the_extension_stay_in_it() {
    for (set, count) in EXTENDED_SETS {
        for attributes in ["", r#" reverse="1""#, r#" showValue="0""#] {
            let dir = tempfile::tempdir().unwrap();
            let path = source(dir.path(), |_| {});
            let extension = extended_icons(set, count, attributes);
            with_held_sheet_replaced(&path, &[("</worksheet>", extension.as_str())]);
            let before = icon_rules(&held_sheet(&std::fs::read(&path).unwrap()));
            assert_eq!(before.len(), 1);
            assert_eq!(before[0].namespace, X14);
            for edit in [Edit::SameSheet, Edit::OtherKind] {
                let saved = saved_after(&path, edit);
                let after = icon_rules(&held_sheet(&saved.bytes));
                assert_eq!(after, before, "{set}{attributes} {edit:?}");
            }
        }
    }
}

// What a save before issue 954 wrote.
#[test]
fn an_icon_set_written_in_the_wrong_place_goes_to_the_extension() {
    for (set, count) in EXTENDED_SETS {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path(), |_| {});
        let thresholds = r#"<cfvo type="percent" val="0"/>"#.repeat(count);
        let rule = format!(
            concat!(
                r#"</sheetData><conditionalFormatting sqref="A1:A3"><cfRule type="iconSet" "#,
                r#"priority="1"><iconSet iconSet="{}">{}</iconSet></cfRule></conditionalFormatting>"#
            ),
            set, thresholds
        );
        with_held_sheet_replaced(&path, &[("</sheetData>", rule.as_str())]);
        let saved = saved_after(&path, Edit::SameSheet);
        let after = icon_rules(&held_sheet(&saved.bytes));
        let written: Vec<(&str, &str)> = after
            .iter()
            .map(|rule| (rule.namespace.as_str(), rule.set.as_str()))
            .collect();
        assert_eq!(written, [(X14, set)]);
    }
}

#[test]
fn icon_sets_of_the_main_schema_stay_in_it() {
    for (set, count) in [
        ("3Arrows", 3),
        ("5Quarters", 5),
        ("4Rating", 4),
        ("5Rating", 5),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = source(dir.path(), |_| {});
        let thresholds = r#"<cfvo type="percent" val="0"/>"#.repeat(count);
        let rule = format!(
            concat!(
                r#"</sheetData><conditionalFormatting sqref="A1:A3"><cfRule type="iconSet" "#,
                r#"priority="1"><iconSet iconSet="{}">{}</iconSet></cfRule></conditionalFormatting>"#
            ),
            set, thresholds
        );
        with_held_sheet_replaced(&path, &[("</sheetData>", rule.as_str())]);
        let before = icon_rules(&held_sheet(&std::fs::read(&path).unwrap()));
        assert_eq!(before[0].namespace, MAIN);
        let saved = saved_after(&path, Edit::SameSheet);
        assert_eq!(icon_rules(&held_sheet(&saved.bytes)), before);
    }
}

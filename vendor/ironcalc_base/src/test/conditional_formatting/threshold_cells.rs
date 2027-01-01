// What Excel 2021 paints over 1 to 10 in A1:A10 when the thresholds are read from C1 and C2.
use crate::cf_types::{
    CfRuleInput, Cfvo, CfvoFormulaType, ColorScaleThreshold, Icon, IconThreshold,
};
use crate::test::util::new_empty_model;
use crate::types::Color;
use crate::Model;

const TYPES: [CfvoFormulaType; 2] = [CfvoFormulaType::Number, CfvoFormulaType::Formula];
const RED: &str = "#FF0000";
const YELLOW: &str = "#FFFF00";
const GREEN: &str = "#00FF00";

fn color(rgb: &str) -> Color {
    Color::Rgb(rgb.to_string())
}

fn cells(kind: CfvoFormulaType) -> [Cfvo; 2] {
    ["=$C$1", "=$C$2"].map(|formula| Cfvo::Formula(kind, formula.to_string()))
}

fn scale(kind: CfvoFormulaType) -> CfRuleInput {
    let thresholds = cells(kind)
        .into_iter()
        .zip([RED, GREEN])
        .map(|(cfvo, rgb)| ColorScaleThreshold {
            cfvo,
            color: color(rgb),
        })
        .collect();
    CfRuleInput::ColorScale { thresholds }
}

fn icons(kind: CfvoFormulaType) -> CfRuleInput {
    let [low, high] = cells(kind);
    let thresholds = [(Cfvo::Percent(0.0), RED), (low, YELLOW), (high, GREEN)]
        .into_iter()
        .map(|(cfvo, rgb)| IconThreshold {
            icon: Icon::Circle,
            cfvo,
            color: color(rgb),
            is_strict: true,
        })
        .collect();
    CfRuleInput::IconSet {
        thresholds,
        show_value: true,
    }
}

fn stars(kind: CfvoFormulaType) -> CfRuleInput {
    CfRuleInput::IconRating {
        icon: Icon::Star,
        color: color(YELLOW),
        thresholds: cells(kind).map(|cfvo| (cfvo, true)).into(),
        show_value: true,
    }
}

fn bar(kind: CfvoFormulaType) -> CfRuleInput {
    let [min, max] = cells(kind);
    CfRuleInput::DataBar {
        min: Some(min),
        max: Some(max),
        positive_color: color(GREEN),
        negative_color: color(RED),
        is_gradient: false,
        show_value: true,
    }
}

fn model_with<'a>(rule: CfRuleInput, [low, high]: [&str; 2]) -> Model<'a> {
    let mut model = new_empty_model();
    for row in 1..=10 {
        model.set_user_input(0, row, 1, row.to_string()).unwrap();
    }
    model.set_user_input(0, 1, 3, low.to_string()).unwrap();
    model.set_user_input(0, 2, 3, high.to_string()).unwrap();
    model.add_conditional_formatting(0, "A1:A10", rule).unwrap();
    model.evaluate();
    model
}

fn fills(model: &Model) -> Vec<Color> {
    (1..=10)
        .map(|row| {
            let style = model.get_extended_style_for_cell(0, row, 1).unwrap();
            style.style.fill.color
        })
        .collect()
}

fn icon_colors(model: &Model) -> Vec<Option<Color>> {
    (1..=10)
        .map(|row| {
            let style = model.get_extended_style_for_cell(0, row, 1).unwrap();
            style.icon.map(|icon| icon.color)
        })
        .collect()
}

fn bar_lengths(model: &Model) -> Vec<Option<f64>> {
    (1..=10)
        .map(|row| {
            let style = model.get_extended_style_for_cell(0, row, 1).unwrap();
            style.data_bar.map(|bar| bar.value)
        })
        .collect()
}

// How many of the ten have each color, in this order.
fn in_order(counts: [(usize, &str); 3]) -> Vec<Option<Color>> {
    counts
        .into_iter()
        .flat_map(|(count, rgb)| vec![Some(color(rgb)); count])
        .collect()
}

fn assert_lengths(model: &Model, expected: [f64; 10], what: &str) {
    let lengths = bar_lengths(model);
    for (length, expected) in lengths.iter().zip(expected) {
        assert!(
            length.is_some_and(|length| (length - expected).abs() < 1e-9),
            "{what}: {lengths:?}"
        );
    }
}

#[test]
fn a_scale_is_painted_between_its_cells_in_any_order() {
    for kind in TYPES {
        let ordered = fills(&model_with(scale(kind), ["3", "8"]));
        assert_eq!(ordered[..3], vec![color(RED); 3]);
        assert_eq!(ordered[7..], vec![color(GREEN); 3]);
        assert!(!ordered[3..7].contains(&color(RED)) && !ordered[3..7].contains(&color(GREEN)));
        assert_eq!(fills(&model_with(scale(kind), ["8", "3"])), ordered);
    }
}

#[test]
fn icons_are_looked_for_from_the_last_one_down() {
    for kind in TYPES {
        for (cells, expected) in [
            (["3", "8"], [(2, RED), (5, YELLOW), (3, GREEN)]),
            (["8", "3"], [(2, RED), (0, YELLOW), (8, GREEN)]),
            (["", "8"], [(0, RED), (7, YELLOW), (3, GREEN)]),
            (["3", ""], [(0, RED), (0, YELLOW), (10, GREEN)]),
        ] {
            let model = model_with(icons(kind), cells);
            assert_eq!(icon_colors(&model), in_order(expected), "{cells:?}");
        }
    }
}

#[test]
fn a_percent_for_icons_is_not_cut_at_0_nor_at_100() {
    for (cells, expected) in [
        (["30", "80"], [(3, RED), (5, YELLOW), (2, GREEN)]),
        (["30", "150"], [(3, RED), (7, YELLOW), (0, GREEN)]),
        (["-20", "80"], [(0, RED), (8, YELLOW), (2, GREEN)]),
        (["-20", "150"], [(0, RED), (10, YELLOW), (0, GREEN)]),
        (["30", "-20"], [(0, RED), (0, YELLOW), (10, GREEN)]),
        (["150", "-20"], [(0, RED), (0, YELLOW), (10, GREEN)]),
        (["150", "80"], [(8, RED), (0, YELLOW), (2, GREEN)]),
        (["0", "100"], [(0, RED), (9, YELLOW), (1, GREEN)]),
        (["100", "0"], [(0, RED), (0, YELLOW), (10, GREEN)]),
    ] {
        let model = model_with(icons(CfvoFormulaType::Percent), cells);
        assert_eq!(icon_colors(&model), in_order(expected), "{cells:?}");
    }
}

#[test]
fn a_formula_that_gives_a_reference_to_a_cell_is_read_from_that_cell() {
    for kind in TYPES {
        for (low, high) in [
            ("=OFFSET($C$1,0,0)", "=OFFSET($C$1,1,0)"),
            ("=INDIRECT(\"C1\")", "=INDIRECT(\"C2\")"),
        ] {
            let thresholds = [(low, RED), (high, GREEN)]
                .map(|(formula, rgb)| ColorScaleThreshold {
                    cfvo: Cfvo::Formula(kind, formula.to_string()),
                    color: color(rgb),
                })
                .into();
            let rule = CfRuleInput::ColorScale { thresholds };
            for cells in [["3", "8"], ["", "8"], ["abc", "8"]] {
                let by_cell = fills(&model_with(scale(kind), cells));
                let model = model_with(rule.clone(), cells);
                assert_eq!(fills(&model), by_cell, "{low}, {cells:?}");
            }
        }
    }
}

#[test]
fn a_bar_is_as_long_as_its_cells_say() {
    for kind in TYPES {
        for (cells, expected) in [
            (
                ["3", "8"],
                [0.0, 0.0, 0.0, 0.2, 0.4, 0.6, 0.8, 1.0, 1.0, 1.0],
            ),
            (
                ["8", "3"],
                [1.0, 1.0, 1.0, 0.8, 0.6, 0.4, 0.2, 0.0, 0.0, 0.0],
            ),
            (
                ["3", ""],
                [2.0 / 3.0, 1.0 / 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ),
        ] {
            let model = model_with(bar(kind), cells);
            assert_lengths(&model, expected, &format!("{cells:?}"));
        }
    }
}

#[test]
fn a_rule_with_a_cell_that_holds_no_number_paints_nothing() {
    let all = [
        CfvoFormulaType::Number,
        CfvoFormulaType::Formula,
        CfvoFormulaType::Percent,
        CfvoFormulaType::Percentile,
    ];
    for kind in all {
        for input in ["abc", "=NA()", "TRUE", "'3"] {
            for cells in [[input, "8"], ["3", input]] {
                let what = format!("{kind:?}, {cells:?}");
                let unpainted = fills(&new_empty_model());
                assert_eq!(fills(&model_with(scale(kind), cells)), unpainted, "{what}");
                let shown = icon_colors(&model_with(icons(kind), cells));
                assert_eq!(shown, vec![None; 10], "{what}");
                let shown = bar_lengths(&model_with(bar(kind), cells));
                assert_eq!(shown, vec![None; 10], "{what}");
                let model = model_with(stars(kind), cells);
                for row in 1..=10 {
                    let style = model.get_extended_style_for_cell(0, row, 1).unwrap();
                    assert!(style.rating.is_none(), "{what}");
                }
            }
        }
    }
}

#[test]
fn a_percentile_read_from_a_cell_is_the_one_written_as_a_number() {
    let typed = CfRuleInput::ColorScale {
        thresholds: [
            (Cfvo::Percentile(20.0), RED),
            (Cfvo::Percentile(70.0), GREEN),
        ]
        .map(|(cfvo, rgb)| ColorScaleThreshold {
            cfvo,
            color: color(rgb),
        })
        .into(),
    };
    let cells = ["20", "70"];
    assert_eq!(
        fills(&model_with(scale(CfvoFormulaType::Percentile), cells)),
        fills(&model_with(typed, cells))
    );
}

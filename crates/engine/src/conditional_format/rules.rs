// Excel's six Highlight Cells Rules and six preset formats, as the rules IronCalc stores.

use ironcalc::base::cf_types::{CfRule, CfRuleInput, TextOperator, ValueOperator};
use ironcalc::base::types::{Border, BorderItem, BorderStyle, Color, Dxf, DxfFont, Fill};
use zenkai_types::CellPos;

// Excel's limit for the formula or the text of a rule.
pub const MAX_VALUE_CHARS: usize = 255;

// The values are what the dialog's fields hold: `=` starts a formula, anything else is a
// number, TRUE or FALSE, or text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HighlightRule {
    GreaterThan(String),
    LessThan(String),
    Between(String, String),
    EqualTo(String),
    TextContains(String),
    Duplicates(Repeats),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeats {
    Duplicate,
    Unique,
}

// In Excel's order; the dialogs open on the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    LightRedFillDarkRedText,
    YellowFillDarkYellowText,
    GreenFillDarkGreenText,
    LightRedFill,
    RedText,
    RedBorder,
}

// The kinds of rule a Highlight Cells Rule cannot make again, which Clear Rules names
// before removing one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OtherRule {
    Formula,
    Top10,
    CustomFormat,
    DataBar,
    IconSet,
    ColorScale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueField {
    First,
    Second,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueProblem {
    Empty,
    TooLong,
    NotAFormula,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValueRefused {
    pub field: ValueField,
    pub problem: ValueProblem,
}

// A rule as IronCalc keeps it, before it has a format.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RuleShape {
    CellIs {
        operator: ValueOperator,
        formula: String,
        formula2: Option<String>,
    },
    Text(String),
    Formula(String),
    Duplicates,
    Unique,
}

const LIGHT_RED: &str = "FFC7CE";
const DARK_RED: &str = "9C0006";

fn rgb(hex: &str) -> Color {
    Color::Rgb(format!("#{hex}"))
}

fn font(hex: &str) -> Option<DxfFont> {
    Some(DxfFont {
        color: rgb(hex),
        ..DxfFont::default()
    })
}

fn fill(hex: &str) -> Option<Fill> {
    Some(Fill { color: rgb(hex) })
}

impl Preset {
    pub const ALL: [Preset; 6] = [
        Preset::LightRedFillDarkRedText,
        Preset::YellowFillDarkYellowText,
        Preset::GreenFillDarkGreenText,
        Preset::LightRedFill,
        Preset::RedText,
        Preset::RedBorder,
    ];

    // The differential format Excel writes for each preset.
    pub(crate) fn format(self) -> Dxf {
        let side = || {
            Some(BorderItem {
                style: BorderStyle::Thin,
                color: rgb(DARK_RED),
            })
        };
        match self {
            Preset::LightRedFillDarkRedText => Dxf {
                font: font(DARK_RED),
                fill: fill(LIGHT_RED),
                ..Dxf::default()
            },
            Preset::YellowFillDarkYellowText => Dxf {
                font: font("9C5700"),
                fill: fill("FFEB9C"),
                ..Dxf::default()
            },
            Preset::GreenFillDarkGreenText => Dxf {
                font: font("006100"),
                fill: fill("C6EFCE"),
                ..Dxf::default()
            },
            Preset::LightRedFill => Dxf {
                fill: fill(LIGHT_RED),
                ..Dxf::default()
            },
            Preset::RedText => Dxf {
                font: font(DARK_RED),
                ..Dxf::default()
            },
            Preset::RedBorder => Dxf {
                border: Some(Border {
                    left: side(),
                    right: side(),
                    top: side(),
                    bottom: side(),
                    ..Border::default()
                }),
                ..Dxf::default()
            },
        }
    }
}

fn checked(typed: &str, field: ValueField) -> Result<&str, ValueRefused> {
    let refused = |problem| ValueRefused { field, problem };
    if typed.trim().is_empty() {
        return Err(refused(ValueProblem::Empty));
    }
    if typed.chars().count() > MAX_VALUE_CHARS {
        return Err(refused(ValueProblem::TooLong));
    }
    Ok(typed)
}

// The formula a typed value is stored as, without Excel's leading `=`: a number, TRUE or
// FALSE stand for themselves and any other text is quoted, as Excel's dialog stores it.
fn value_formula(typed: &str, field: ValueField) -> Result<String, ValueRefused> {
    let typed = checked(typed, field)?;
    if let Some(formula) = typed.trim_start().strip_prefix('=') {
        return checked(formula, field).map(str::to_string);
    }
    let trimmed = typed.trim();
    if let Ok(number) = trimmed.parse::<f64>()
        && number.is_finite()
    {
        return Ok(number.to_string());
    }
    if trimmed.eq_ignore_ascii_case("TRUE") || trimmed.eq_ignore_ascii_case("FALSE") {
        return Ok(trimmed.to_ascii_uppercase());
    }
    Ok(format!("\"{}\"", typed.replace('"', "\"\"")))
}

impl HighlightRule {
    // `anchor` is the top-left cell of the rule's areas, which a formula rule's relative
    // references are read from.
    pub(crate) fn shape(&self, anchor: CellPos) -> Result<RuleShape, ValueRefused> {
        let cell_is = |operator, typed: &str| -> Result<RuleShape, ValueRefused> {
            Ok(RuleShape::CellIs {
                operator,
                formula: value_formula(typed, ValueField::First)?,
                formula2: None,
            })
        };
        match self {
            HighlightRule::GreaterThan(typed) => cell_is(ValueOperator::GreaterThan, typed),
            HighlightRule::LessThan(typed) => cell_is(ValueOperator::LessThan, typed),
            HighlightRule::EqualTo(typed) => cell_is(ValueOperator::Equal, typed),
            HighlightRule::Between(first, second) => Ok(RuleShape::CellIs {
                operator: ValueOperator::Between,
                formula: value_formula(first, ValueField::First)?,
                formula2: Some(value_formula(second, ValueField::Second)?),
            }),
            HighlightRule::TextContains(typed) => {
                let typed = checked(typed, ValueField::First)?;
                match typed.trim_start().strip_prefix('=') {
                    // Excel searches for what the formula gives, which a text rule cannot
                    // hold, so it is the formula Excel writes for the rule.
                    Some(formula) => Ok(RuleShape::Formula(format!(
                        "=NOT(ISERROR(SEARCH({},{anchor})))",
                        checked(formula, ValueField::First)?
                    ))),
                    None => Ok(RuleShape::Text(typed.to_string())),
                }
            }
            HighlightRule::Duplicates(Repeats::Duplicate) => Ok(RuleShape::Duplicates),
            HighlightRule::Duplicates(Repeats::Unique) => Ok(RuleShape::Unique),
        }
    }
}

impl RuleShape {
    pub(crate) fn formulas_mut(&mut self) -> Vec<&mut String> {
        match self {
            RuleShape::CellIs {
                formula, formula2, ..
            } => std::iter::once(formula).chain(formula2.as_mut()).collect(),
            RuleShape::Formula(formula) => vec![formula],
            RuleShape::Text(_) | RuleShape::Duplicates | RuleShape::Unique => Vec::new(),
        }
    }

    pub(crate) fn with_format(&self, dxf_id: u32) -> CfRule {
        let stop_if_true = false;
        match self.clone() {
            RuleShape::CellIs {
                operator,
                formula,
                formula2,
            } => CfRule::CellIs {
                operator,
                formula,
                formula2,
                dxf_id,
                stop_if_true,
            },
            RuleShape::Text(value) => CfRule::Text {
                operator: TextOperator::Contains,
                value,
                dxf_id,
                stop_if_true,
            },
            RuleShape::Formula(formula) => CfRule::Formula {
                formula,
                dxf_id,
                stop_if_true,
            },
            RuleShape::Duplicates => CfRule::DuplicateValues {
                dxf_id,
                stop_if_true,
            },
            RuleShape::Unique => CfRule::UniqueValues {
                dxf_id,
                stop_if_true,
            },
        }
    }

    pub(crate) fn input(self, format: Dxf) -> CfRuleInput {
        let stop_if_true = false;
        match self {
            RuleShape::CellIs {
                operator,
                formula,
                formula2,
            } => CfRuleInput::CellIs {
                operator,
                formula,
                formula2,
                format,
                stop_if_true,
            },
            RuleShape::Text(value) => CfRuleInput::Text {
                operator: TextOperator::Contains,
                value,
                format,
                stop_if_true,
            },
            RuleShape::Formula(formula) => CfRuleInput::Formula {
                formula,
                format,
                stop_if_true,
            },
            RuleShape::Duplicates => CfRuleInput::DuplicateValues {
                format,
                stop_if_true,
            },
            RuleShape::Unique => CfRuleInput::UniqueValues {
                format,
                stop_if_true,
            },
        }
    }
}

// The format of a rule of a kind a `RuleShape` makes.
pub(crate) fn shaped_format(rule: &CfRule) -> Option<u32> {
    match rule {
        CfRule::CellIs { dxf_id, .. }
        | CfRule::Text { dxf_id, .. }
        | CfRule::Formula { dxf_id, .. }
        | CfRule::DuplicateValues { dxf_id, .. }
        | CfRule::UniqueValues { dxf_id, .. } => Some(*dxf_id),
        _ => None,
    }
}

// `None` for one of the six Highlight Cells Rules with one of the six presets, which adding
// the rule again gives back; otherwise what Clear Rules names it. Other cell value and text
// comparisons, dates, blanks and errors are formula rules to Excel's user, and averages are
// top 10 rules.
pub(crate) fn other_kind(rule: &CfRule, dxfs: &[Dxf]) -> Option<OtherRule> {
    let preset = |dxf_id: u32| {
        let format = usize::try_from(dxf_id).ok().and_then(|id| dxfs.get(id));
        if format.is_some_and(|format| Preset::ALL.iter().any(|p| p.format() == *format)) {
            None
        } else {
            Some(OtherRule::CustomFormat)
        }
    };
    match rule {
        CfRule::CellIs {
            operator:
                ValueOperator::GreaterThan
                | ValueOperator::LessThan
                | ValueOperator::Between
                | ValueOperator::Equal,
            dxf_id,
            ..
        }
        | CfRule::Text {
            operator: TextOperator::Contains,
            dxf_id,
            ..
        }
        | CfRule::DuplicateValues { dxf_id, .. }
        | CfRule::UniqueValues { dxf_id, .. } => preset(*dxf_id),
        CfRule::CellIs { .. }
        | CfRule::Text { .. }
        | CfRule::Formula { .. }
        | CfRule::TimePeriod { .. }
        | CfRule::Blanks { .. }
        | CfRule::NotBlanks { .. }
        | CfRule::Errors { .. }
        | CfRule::NoErrors { .. } => Some(OtherRule::Formula),
        CfRule::Top10 { .. }
        | CfRule::Bottom10 { .. }
        | CfRule::AboveAverage { .. }
        | CfRule::BelowAverage { .. } => Some(OtherRule::Top10),
        CfRule::DataBar { .. } => Some(OtherRule::DataBar),
        CfRule::IconSet { .. } | CfRule::IconRating { .. } => Some(OtherRule::IconSet),
        CfRule::ColorScale { .. } => Some(OtherRule::ColorScale),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn formula(typed: &str) -> Result<String, ValueRefused> {
        value_formula(typed, ValueField::First)
    }

    #[test]
    fn typed_values_become_the_formulas_excel_stores() {
        assert_eq!(formula("5").unwrap(), "5");
        assert_eq!(formula(" -2.5 ").unwrap(), "-2.5");
        assert_eq!(formula("1e3").unwrap(), "1000");
        assert_eq!(formula("true").unwrap(), "TRUE");
        assert_eq!(formula("abc").unwrap(), "\"abc\"");
        assert_eq!(formula("say \"hi\"").unwrap(), "\"say \"\"hi\"\"\"");
        assert_eq!(formula("=$A$2").unwrap(), "$A$2");
        assert_eq!(formula("inf").unwrap(), "\"inf\"");
    }

    #[test]
    fn empty_and_long_values_are_refused() {
        let refused = |problem| {
            Err(ValueRefused {
                field: ValueField::First,
                problem,
            })
        };
        assert_eq!(formula(" "), refused(ValueProblem::Empty));
        assert_eq!(formula("="), refused(ValueProblem::Empty));
        assert_eq!(formula(&"x".repeat(256)), refused(ValueProblem::TooLong));
        assert!(formula(&"x".repeat(255)).is_ok());
        let between = HighlightRule::Between("1".to_string(), String::new());
        assert_eq!(
            between.shape(CellPos::default()),
            Err(ValueRefused {
                field: ValueField::Second,
                problem: ValueProblem::Empty
            })
        );
    }

    #[test]
    fn text_with_a_formula_searches_for_what_it_gives() {
        let anchor = CellPos::parse_a1("C2").unwrap();
        let rule = HighlightRule::TextContains("=$A$2".to_string());
        assert_eq!(
            rule.shape(anchor).unwrap(),
            RuleShape::Formula("=NOT(ISERROR(SEARCH($A$2,C2)))".to_string())
        );
        let rule = HighlightRule::TextContains(" a\"b ".to_string());
        assert_eq!(
            rule.shape(anchor).unwrap(),
            RuleShape::Text(" a\"b ".to_string())
        );
    }

    #[test]
    fn rules_the_dialogs_make_are_not_other_kinds() {
        let dxfs: Vec<Dxf> = Preset::ALL.iter().map(|preset| preset.format()).collect();
        for (dxf_id, _) in (0u32..).zip(&dxfs) {
            let made = [
                HighlightRule::GreaterThan("1".to_string()),
                HighlightRule::LessThan("1".to_string()),
                HighlightRule::Between("1".to_string(), "2".to_string()),
                HighlightRule::EqualTo("1".to_string()),
                HighlightRule::TextContains("a".to_string()),
                HighlightRule::Duplicates(Repeats::Duplicate),
                HighlightRule::Duplicates(Repeats::Unique),
            ];
            for rule in made {
                let stored = rule.shape(CellPos::default()).unwrap().with_format(dxf_id);
                assert_eq!(other_kind(&stored, &dxfs), None, "{stored:?}");
            }
        }
        let custom = HighlightRule::GreaterThan("1".to_string())
            .shape(CellPos::default())
            .unwrap()
            .with_format(99);
        assert_eq!(other_kind(&custom, &dxfs), Some(OtherRule::CustomFormat));
        let not_equal = CfRule::CellIs {
            operator: ValueOperator::NotEqual,
            formula: "1".to_string(),
            formula2: None,
            dxf_id: 0,
            stop_if_true: false,
        };
        assert_eq!(other_kind(&not_equal, &dxfs), Some(OtherRule::Formula));
        let average = CfRule::AboveAverage {
            dxf_id: 0,
            stop_if_true: false,
        };
        assert_eq!(other_kind(&average, &dxfs), Some(OtherRule::Top10));
    }
}

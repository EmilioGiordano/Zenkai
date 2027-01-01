// https://c-rex.net/samples/ooxml/e1/Part4/OOXML_P4_DOCX_cfRule_topic_ID0EFKO4.html

use std::collections::HashMap;

use ironcalc_base::cf_types::{
    icon_set_icons, CfRule, Cfvo, CfvoFormulaType, ColorScaleThreshold, ConditionalFormatting,
    DataBarAxisPosition, DataBarDirection, DataBarLook, Icon, IconThreshold, PeriodType,
    TextOperator, ValueOperator,
};
use roxmltree::Node;

use crate::error::XlsxError;

use ironcalc_base::expressions::utils::decode_formula_escapes;
use ironcalc_base::types::{Color, Dxf, Theme};

use super::rule_formats::RuleFormats;
use super::styles::parse_dxf;
use super::util::{get_attribute, get_color};

/// The rules read from a workbook, over all its sheets. Each one costs memory and time at
/// every calculation, and a small part can hold hundreds of thousands.
const MAX_RULES: usize = 262_144;
/// The text those rules hold: ranges, formulas, values and colors. Every rule of a block holds
/// the ranges of the block, and every data bar the thresholds of the extension it names, so
/// many rules grow far past the bytes of their part.
const MAX_TEXT_BYTES: usize = 64 * 1024 * 1024;

/// What a workbook can still hold of its rules.
#[derive(Clone, Copy, Debug)]
pub(super) struct RuleRoom {
    rules: usize,
    text_bytes: usize,
}

impl RuleRoom {
    pub(super) fn workbook() -> RuleRoom {
        RuleRoom {
            rules: MAX_RULES,
            text_bytes: MAX_TEXT_BYTES,
        }
    }

    /// Whether `rule` over `range` fits; it is charged when it does.
    fn take(&mut self, range: &str, rule: &CfRule) -> bool {
        let (Some(rules), Some(text_bytes)) = (
            self.rules.checked_sub(1),
            self.text_bytes
                .checked_sub(range.len() + rule_text_bytes(rule)),
        ) else {
            return false;
        };
        *self = RuleRoom { rules, text_bytes };
        true
    }
}

fn rule_text_bytes(rule: &CfRule) -> usize {
    let cfvo = |cfvo: &Cfvo| cfvo.formula().map_or(0, str::len);
    let color = |color: &Color| match color {
        Color::Rgb(rgb) => rgb.len(),
        Color::Theme(..) | Color::None => 0,
    };
    let text = |text: &Option<String>| text.as_ref().map_or(0, String::len);
    match rule {
        CfRule::ColorScale { thresholds } => thresholds
            .iter()
            .map(|t| cfvo(&t.cfvo) + color(&t.color))
            .sum(),
        CfRule::IconSet { thresholds, .. } => thresholds
            .iter()
            .map(|t| cfvo(&t.cfvo) + color(&t.color))
            .sum(),
        CfRule::IconRating {
            thresholds,
            color: icon_color,
            ..
        } => thresholds.iter().map(|(t, _)| cfvo(t)).sum::<usize>() + color(icon_color),
        CfRule::DataBar {
            min,
            max,
            positive_color,
            negative_color,
            ..
        } => {
            min.iter().chain(max).map(cfvo).sum::<usize>()
                + color(positive_color)
                + color(negative_color)
        }
        CfRule::CellIs {
            formula, formula2, ..
        } => formula.len() + text(formula2),
        CfRule::Formula { formula, .. } => formula.len(),
        CfRule::Text { value, .. } => value.len(),
        CfRule::TimePeriod { date1, date2, .. } => text(date1) + text(date2),
        CfRule::DuplicateValues { .. }
        | CfRule::UniqueValues { .. }
        | CfRule::Blanks { .. }
        | CfRule::NotBlanks { .. }
        | CfRule::Errors { .. }
        | CfRule::NoErrors { .. }
        | CfRule::AboveAverage { .. }
        | CfRule::BelowAverage { .. }
        | CfRule::Top10 { .. }
        | CfRule::Bottom10 { .. } => 0,
    }
}

/// What a sheet's rules are read into.
#[derive(Debug)]
pub(super) struct LoadedRules {
    pub(super) rules: Vec<ConditionalFormatting>,
    /// The sheet holds more rules than `room` had place for.
    pub(super) cut: bool,
}

// What is no number may be a formula, and is kept as the file has it with the type it came with.
fn number_or_formula(value: &str, number: fn(f64) -> Cfvo, formula_type: CfvoFormulaType) -> Cfvo {
    match value.trim().parse::<f64>() {
        Ok(parsed) if parsed.is_finite() => number(parsed),
        _ => Cfvo::Formula(formula_type, decode_formula_escapes(value)),
    }
}

fn threshold(name: &str, value: &str) -> Option<Cfvo> {
    match name {
        "min" => Some(Cfvo::Min),
        "max" => Some(Cfvo::Max),
        "num" => Some(number_or_formula(
            value,
            Cfvo::Number,
            CfvoFormulaType::Number,
        )),
        "percent" => Some(number_or_formula(
            value,
            Cfvo::Percent,
            CfvoFormulaType::Percent,
        )),
        "percentile" => Some(number_or_formula(
            value,
            Cfvo::Percentile,
            CfvoFormulaType::Percentile,
        )),
        "formula" => Some(Cfvo::Formula(
            CfvoFormulaType::Formula,
            decode_formula_escapes(value),
        )),
        _ => None,
    }
}

fn parse_cfvo(node: Node) -> Result<Cfvo, XlsxError> {
    let value = node.attribute("val").unwrap_or("0");
    match node.attribute("type").unwrap_or("num") {
        // autoMin/autoMax are Excel 2010+ extensions; treat as Min/Max
        "autoMin" => Ok(Cfvo::Min),
        "autoMax" => Ok(Cfvo::Max),
        name => threshold(name, value)
            .ok_or_else(|| XlsxError::Xml(format!("Unknown cfvo type: {name}"))),
    }
}

/// Parses an x14-namespace cfvo node where autoMin/autoMax map to `None`
/// (automatic axis) and the value lives in a child `<xm:f>` element.
fn parse_cfvo_x14(node: Node) -> Option<Cfvo> {
    let value = node
        .children()
        .find(|n| n.has_tag_name("f"))
        .and_then(|n| n.text())
        .unwrap_or("0");
    threshold(node.attribute("type").unwrap_or("num"), value)
}

/// Extended data bar properties from the x14:dataBar section.
struct DataBarExt {
    /// `None` = automatic axis (autoMin/autoMax).
    min: Option<Cfvo>,
    max: Option<Cfvo>,
    negative_color: Color,
    is_gradient: bool,
    look: DataBarLook,
}

fn flag(node: Node, name: &str) -> Option<bool> {
    match node.attribute(name)?.trim() {
        "1" | "true" => Some(true),
        "0" | "false" => Some(false),
        _ => None,
    }
}

// An attribute left out has the default of CT_DataBar in [MS-XLSX].
fn data_bar_look(bar: Node, theme: &Theme) -> DataBarLook {
    let length = |name: &str, default: u32| {
        bar.attribute(name)
            .and_then(|text| text.trim().parse::<u32>().ok())
            .filter(|length| *length <= 100)
            .unwrap_or(default)
    };
    let color = |name: &str| {
        bar.children()
            .find(|n| n.has_tag_name(name))
            .and_then(|n| get_color(n, theme).ok())
            .unwrap_or(Color::None)
    };
    DataBarLook {
        min_length: length("minLength", 10),
        max_length: length("maxLength", 90),
        has_border: flag(bar, "border").unwrap_or(false),
        direction: match bar.attribute("direction") {
            Some("leftToRight") => DataBarDirection::LeftToRight,
            Some("rightToLeft") => DataBarDirection::RightToLeft,
            _ => DataBarDirection::Context,
        },
        axis_position: match bar.attribute("axisPosition") {
            Some("middle") => DataBarAxisPosition::Middle,
            Some("none") => DataBarAxisPosition::None,
            _ => DataBarAxisPosition::Automatic,
        },
        is_negative_color_same: flag(bar, "negativeBarColorSameAsPositive").unwrap_or(false),
        is_negative_border_color_same: flag(bar, "negativeBarBorderColorSameAsPositive")
            .unwrap_or(true),
        border_color: color("borderColor"),
        negative_border_color: color("negativeBorderColor"),
        axis_color: color("axisColor"),
    }
}

const BOXES: &str = "5Boxes";

fn is_reversed(icon_set: Node) -> bool {
    flag(icon_set, "reverse") == Some(true)
}

// From the lowest value to the highest, as the rule shows them.
fn icons_of(icon_set: Node, name: &str) -> Option<Vec<(Icon, Color)>> {
    let mut icons = icon_set_icons(name)?;
    if is_reversed(icon_set) {
        icons.reverse();
    }
    Some(icons)
}

/// Pre-parses the worksheet-level `<extLst>` for x14 extended data bar rules.
/// Returns a map keyed by the x14:id GUID (e.g. "{7896903A-...}").
fn parse_x14_data_bars(ws: Node, theme: &Theme) -> HashMap<String, DataBarExt> {
    let mut map = HashMap::new();
    for ext_lst in ws.children().filter(|n| n.has_tag_name("extLst")) {
        for ext in ext_lst.children().filter(|n| n.has_tag_name("ext")) {
            for cfs in ext
                .children()
                .filter(|n| n.has_tag_name("conditionalFormattings"))
            {
                for cf in cfs
                    .children()
                    .filter(|n| n.has_tag_name("conditionalFormatting"))
                {
                    for rule in cf.children().filter(|n| n.has_tag_name("cfRule")) {
                        if rule.attribute("type") != Some("dataBar") {
                            continue;
                        }
                        let id = match rule.attribute("id") {
                            Some(id) => id.to_string(),
                            None => continue,
                        };
                        let db_node = match rule.children().find(|n| n.has_tag_name("dataBar")) {
                            Some(n) => n,
                            None => continue,
                        };
                        let is_gradient = db_node.attribute("gradient") != Some("0");
                        let mut cfvo_iter = db_node.children().filter(|n| n.has_tag_name("cfvo"));
                        let min = cfvo_iter.next().map(parse_cfvo_x14).unwrap_or(None);
                        let max = cfvo_iter.next().map(parse_cfvo_x14).unwrap_or(None);
                        let negative_color = db_node
                            .children()
                            .find(|n| n.has_tag_name("negativeFillColor"))
                            .and_then(|n| get_color(n, theme).ok())
                            .filter(|c| c.is_some())
                            .unwrap_or(Color::Rgb("#FF0000".to_string()));
                        map.insert(
                            id,
                            DataBarExt {
                                min,
                                max,
                                negative_color,
                                is_gradient,
                                look: data_bar_look(db_node, theme),
                            },
                        );
                    }
                }
            }
        }
    }
    map
}

/// Returns the (Icon, color) pair for an Excel (iconSet, iconId) reference.
/// iconId is 0-based from the lowest bucket to the highest.
/// Unrecognized sets (e.g. 5Signal) fall back to Circle.
fn icon_from_excel_id(icon_set: &str, icon_id: u32) -> (Icon, Color) {
    let s = |c: &'static str| Color::Rgb(c.to_string());
    // Standard sets are already in icon_set_icons, indexed from lowest to highest.
    if let Some(icons) = icon_set_icons(icon_set) {
        if let Some((icon, color)) = icons.get(icon_id as usize) {
            return (icon.clone(), color.clone());
        }
    }
    // Rating/extension sets not covered by icon_set_icons.
    match icon_set {
        "3Stars" => match icon_id {
            0 => (Icon::Star, s("#808080")),
            _ => (Icon::Star, s("#FFD700")),
        },
        "3Rating" => match icon_id {
            0 => (Icon::FlatRectangle, s("#808080")),
            1 => (Icon::FlatRectangle, s("#ffeb84")),
            _ => (Icon::FlatRectangle, s("#4472C4")),
        },
        "4Rating" => match icon_id {
            0 => (Icon::FlatRectangle, s("#808080")),
            1 | 2 => (Icon::FlatRectangle, s("#ffeb84")),
            _ => (Icon::FlatRectangle, s("#4472C4")),
        },
        "5Rating" => match icon_id {
            0 => (Icon::FlatRectangle, s("#808080")),
            1..=3 => (Icon::FlatRectangle, s("#ffeb84")),
            _ => (Icon::FlatRectangle, s("#4472C4")),
        },
        "5Quarters" => match icon_id {
            0 => (Icon::Circle, s("#808080")),
            1..=3 => (Icon::Circle, s("#ffeb84")),
            _ => (Icon::Circle, s("#FFD700")),
        },
        "4Boxes" => match icon_id {
            0 => (Icon::FlatRectangle, s("#808080")),
            1 | 2 => (Icon::FlatRectangle, s("#ffeb84")),
            _ => (Icon::FlatRectangle, s("#4472C4")),
        },
        "5Boxes" => match icon_id {
            0 => (Icon::FlatRectangle, s("#808080")),
            1..=3 => (Icon::FlatRectangle, s("#ffeb84")),
            _ => (Icon::FlatRectangle, s("#4472C4")),
        },
        // 5Signal and any unknown set → substitute with Circle
        _ => match icon_id {
            0 => (Icon::Circle, s("#808080")),
            _ => (Icon::Circle, s("#63be7b")),
        },
    }
}

/// Returns the representative (Icon, color) used when displaying a rating type
/// as repeated icons (e.g. ★★☆ for 2 out of 3 stars).
fn rating_icon_color(icon_set_attr: &str) -> (Icon, Color) {
    let s = |c: &'static str| Color::Rgb(c.to_string());
    match icon_set_attr {
        "3Stars" => (Icon::Star, s("#FFD700")),
        "5Quarters" => (Icon::Circle, s("#FFD700")),
        _ => (Icon::FlatRectangle, s("#4472C4")), // 3Rating, 4Rating, 5Rating, 5Boxes, 4Boxes
    }
}

/// Parses standalone x14 conditional-formatting rules from the worksheet's
/// `<extLst>`: extended icon sets and `expression` rules that live only in the
/// x14 extension (e.g. formulas with cross-sheet references). `expression`
/// rules carry an inline `<x14:dxf>` format, which goes into `formats` and is
/// referenced back by index.
///
/// Unlike data bars (see [`parse_x14_data_bars`]), these rules are not merged
/// into a simple counterpart: they own their range (`<xm:sqref>`) and format.
fn parse_x14_standalone_rules(
    ws: Node,
    theme: &Theme,
    formats: &mut RuleFormats,
    room: &mut RuleRoom,
) -> Result<LoadedRules, XlsxError> {
    let mut result = Vec::new();
    for ext_lst in ws.children().filter(|n| n.has_tag_name("extLst")) {
        for ext in ext_lst.children().filter(|n| n.has_tag_name("ext")) {
            for cfs in ext
                .children()
                .filter(|n| n.has_tag_name("conditionalFormattings"))
            {
                for cf in cfs
                    .children()
                    .filter(|n| n.has_tag_name("conditionalFormatting"))
                {
                    // Range lives in <xm:sqref> (local name "sqref")
                    let range = match cf.children().find(|n| n.has_tag_name("sqref")) {
                        Some(n) => match n.text() {
                            Some(t) => t.to_string(),
                            None => continue,
                        },
                        None => continue,
                    };

                    for rule in cf.children().filter(|n| n.has_tag_name("cfRule")) {
                        let priority = rule
                            .attribute("priority")
                            .unwrap_or("0")
                            .parse::<u32>()
                            .unwrap_or(0);

                        let cf_rule = match rule.attribute("type") {
                            Some("iconSet") => match parse_x14_icon_set_rule(rule) {
                                Some(r) => r,
                                None => continue,
                            },
                            Some("expression") => parse_x14_expression_rule(rule, theme, formats)?,
                            _ => continue,
                        };

                        if !room.take(&range, &cf_rule) {
                            return Ok(LoadedRules {
                                rules: result,
                                cut: true,
                            });
                        }
                        result.push(ConditionalFormatting {
                            range: range.clone(),
                            cf_rule,
                            priority,
                        });
                    }
                }
            }
        }
    }
    Ok(LoadedRules {
        rules: result,
        cut: false,
    })
}

/// Builds a [`CfRule`] from an x14 `iconSet` cfRule node, or `None` if the node
/// is malformed / references an unknown icon set.
fn parse_x14_icon_set_rule(rule: Node) -> Option<CfRule> {
    let is_node = rule.children().find(|n| n.has_tag_name("iconSet"))?;

    let icon_set_attr = is_node.attribute("iconSet").unwrap_or("3TrafficLights1");
    let is_custom = is_node.attribute("custom") == Some("1");
    let show_value = is_node.attribute("showValue") != Some("0");

    // cfvo values live in <xm:f> children.
    // is_strict=true → >= (gte="1", default); is_strict=false → > (gte="0")
    let cfvo_with_strict: Vec<(Cfvo, bool)> = is_node
        .children()
        .filter(|n| n.has_tag_name("cfvo"))
        .filter_map(|n| {
            let cfvo = parse_cfvo_x14(n)?;
            let is_strict = n.attribute("gte") != Some("0");
            Some((cfvo, is_strict))
        })
        .collect();

    if cfvo_with_strict.is_empty() {
        return None;
    }

    if is_custom {
        // Explicit per-icon overrides via <x14:cfIcon iconSet="..." iconId="..."/>
        let icon_list: Vec<(Icon, Color)> = is_node
            .children()
            .filter(|n| n.has_tag_name("cfIcon"))
            .map(|n| {
                let set = n.attribute("iconSet").unwrap_or("3TrafficLights1");
                let id = n
                    .attribute("iconId")
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0);
                icon_from_excel_id(set, id)
            })
            .collect();

        if icon_list.is_empty() {
            return None;
        }

        let thresholds: Vec<IconThreshold> = icon_list
            .into_iter()
            .zip(cfvo_with_strict)
            .map(|((icon, color), (cfvo, is_strict))| IconThreshold {
                icon,
                cfvo,
                color,
                is_strict,
            })
            .collect();

        Some(CfRule::IconSet {
            thresholds,
            show_value,
        })
    } else if rating_count(icon_set_attr).is_some() {
        let (icon, color) = rating_icon_color(icon_set_attr);
        Some(CfRule::IconRating {
            icon,
            color,
            thresholds: cfvo_with_strict,
            show_value,
            reversed: is_reversed(is_node),
            is_boxes: icon_set_attr == BOXES,
        })
    } else {
        let icon_colors = icons_of(is_node, icon_set_attr)?;
        let thresholds: Vec<IconThreshold> = icon_colors
            .into_iter()
            .zip(cfvo_with_strict)
            .map(|((icon, color), (cfvo, is_strict))| IconThreshold {
                icon,
                cfvo,
                color,
                is_strict,
            })
            .collect();
        Some(CfRule::IconSet {
            thresholds,
            show_value,
        })
    }
}

/// Builds a [`CfRule::Formula`] from an x14 `expression` cfRule node. The inline
/// `<x14:dxf>` format goes into `formats` and is referenced back by index.
fn parse_x14_expression_rule(
    rule: Node,
    theme: &Theme,
    formats: &mut RuleFormats,
) -> Result<CfRule, XlsxError> {
    // Formula lives in <xm:f> (local name "f").
    let formula = rule
        .children()
        .find(|n| n.has_tag_name("f"))
        .and_then(|n| n.text())
        .map(decode_formula_escapes)
        .unwrap_or_default();
    let stop_if_true = rule.attribute("stopIfTrue") == Some("1");
    let dxf = match rule.children().find(|n| n.has_tag_name("dxf")) {
        Some(dxf_node) => parse_dxf(dxf_node, theme, None)?,
        None => Dxf::default(),
    };
    Ok(CfRule::Formula {
        formula: format!("={formula}"),
        dxf_id: formats.id_of(dxf),
        stop_if_true,
    })
}

fn parse_operator(s: &str) -> Result<ValueOperator, XlsxError> {
    match s {
        "equal" => Ok(ValueOperator::Equal),
        "greaterThan" => Ok(ValueOperator::GreaterThan),
        "greaterThanOrEqual" => Ok(ValueOperator::GreaterThanOrEqual),
        "lessThan" => Ok(ValueOperator::LessThan),
        "lessThanOrEqual" => Ok(ValueOperator::LessThanOrEqual),
        "notEqual" => Ok(ValueOperator::NotEqual),
        "between" => Ok(ValueOperator::Between),
        "notBetween" => Ok(ValueOperator::NotBetween),
        other => Err(XlsxError::Xml(format!("Unknown cellIs operator: {other}"))),
    }
}

fn parse_text_operator(s: &str) -> Option<TextOperator> {
    match s {
        "containsText" => Some(TextOperator::Contains),
        "notContainsText" => Some(TextOperator::DoesNotContain),
        "beginsWith" => Some(TextOperator::BeginsWith),
        "endsWith" => Some(TextOperator::EndsWith),
        _ => None,
    }
}

fn parse_period_type(s: &str) -> Option<PeriodType> {
    match s {
        "yesterday" => Some(PeriodType::Yesterday),
        "today" => Some(PeriodType::Today),
        "tomorrow" => Some(PeriodType::Tomorrow),
        "last7Days" => Some(PeriodType::Last7Days),
        "next7Days" => Some(PeriodType::Next7Days),
        "lastWeek" => Some(PeriodType::LastWeek),
        "thisWeek" => Some(PeriodType::ThisWeek),
        "nextWeek" => Some(PeriodType::NextWeek),
        "lastMonth" => Some(PeriodType::LastMonth),
        "thisMonth" => Some(PeriodType::ThisMonth),
        "nextMonth" => Some(PeriodType::NextMonth),
        "lastYear" => Some(PeriodType::LastYear),
        "thisYear" => Some(PeriodType::ThisYear),
        "nextYear" => Some(PeriodType::NextYear),
        _ => None,
    }
}

fn rating_count(icon_set_attr: &str) -> Option<u32> {
    match icon_set_attr {
        "3Stars" | "3Rating" => Some(3),
        "4Rating" | "4Boxes" => Some(4),
        "5Quarters" | "5Boxes" | "5Rating" => Some(5),
        _ => None,
    }
}

pub(super) fn load_conditional_formatting(
    ws: Node,
    theme: &Theme,
    formats: &mut RuleFormats,
    room: &mut RuleRoom,
) -> Result<LoadedRules, XlsxError> {
    let x14_data_bars = parse_x14_data_bars(ws, theme);
    let mut result = Vec::new();
    let mut cut = false;

    'sheet: for cf in ws
        .children()
        .filter(|n| n.has_tag_name("conditionalFormatting"))
    {
        let range = get_attribute(&cf, "sqref")?.to_string();

        for cf_rule in cf.children().filter(|n| n.has_tag_name("cfRule")) {
            let priority = cf_rule
                .attribute("priority")
                .unwrap_or("0")
                .parse::<u32>()
                .unwrap_or(0);
            let stop_if_true = cf_rule.attribute("stopIfTrue") == Some("1");

            let cf_type = match cf_rule.attribute("type") {
                Some(t) => t,
                None => continue,
            };
            let listed = cf_rule
                .attribute("dxfId")
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|&id| formats.is_listed(id));
            // Called only for a rule that is kept: with no format, it may add an empty one.
            let mut dxf_id = || listed.unwrap_or_else(|| formats.id_of(Dxf::default()));

            let rule = match cf_type {
                "colorScale" => {
                    let cs_nodes: Vec<Node> = cf_rule
                        .children()
                        .filter(|n| n.has_tag_name("colorScale"))
                        .collect();
                    if cs_nodes.is_empty() {
                        continue;
                    }
                    let mut cfvo_list: Vec<Cfvo> = Vec::new();
                    let mut color_list: Vec<Color> = Vec::new();
                    for child in cs_nodes[0].children() {
                        match child.tag_name().name() {
                            "cfvo" => cfvo_list.push(parse_cfvo(child)?),
                            "color" => {
                                let c = get_color(child, theme)?;
                                if c.is_some() {
                                    color_list.push(c);
                                }
                            }
                            _ => {}
                        }
                    }
                    let thresholds = cfvo_list
                        .into_iter()
                        .zip(color_list)
                        .map(|(cfvo, color)| ColorScaleThreshold { cfvo, color })
                        .collect();
                    CfRule::ColorScale { thresholds }
                }
                "cellIs" => {
                    let operator = parse_operator(cf_rule.attribute("operator").unwrap_or(""))?;
                    let formulas: Vec<String> = cf_rule
                        .children()
                        .filter(|n| n.has_tag_name("formula"))
                        .filter_map(|n| n.text().map(decode_formula_escapes))
                        .collect();
                    let formula = formulas.first().cloned().unwrap_or_default();
                    let formula2 = formulas.get(1).cloned();
                    CfRule::CellIs {
                        operator,
                        formula,
                        formula2,
                        dxf_id: dxf_id(),
                        stop_if_true,
                    }
                }
                "duplicateValues" => CfRule::DuplicateValues {
                    dxf_id: dxf_id(),
                    stop_if_true,
                },
                "expression" => {
                    let formula = cf_rule
                        .children()
                        .find(|n| n.has_tag_name("formula"))
                        .and_then(|n| n.text())
                        .map(decode_formula_escapes)
                        .unwrap_or_default();
                    CfRule::Formula {
                        formula: format!("={}", formula),
                        dxf_id: dxf_id(),
                        stop_if_true,
                    }
                }
                "aboveAverage" => {
                    if cf_rule.attribute("aboveAverage") == Some("0") {
                        CfRule::BelowAverage {
                            dxf_id: dxf_id(),
                            stop_if_true,
                        }
                    } else {
                        CfRule::AboveAverage {
                            dxf_id: dxf_id(),
                            stop_if_true,
                        }
                    }
                }
                "top10" => {
                    let rank = cf_rule
                        .attribute("rank")
                        .unwrap_or("10")
                        .parse::<u32>()
                        .unwrap_or(10);
                    let percent = cf_rule.attribute("percent") == Some("1");
                    if cf_rule.attribute("bottom") == Some("1") {
                        CfRule::Bottom10 {
                            rank,
                            percent,
                            dxf_id: dxf_id(),
                            stop_if_true,
                        }
                    } else {
                        CfRule::Top10 {
                            rank,
                            percent,
                            dxf_id: dxf_id(),
                            stop_if_true,
                        }
                    }
                }
                "dataBar" => {
                    let db_nodes: Vec<Node> = cf_rule
                        .children()
                        .filter(|n| n.has_tag_name("dataBar"))
                        .collect();
                    if db_nodes.is_empty() {
                        continue;
                    }
                    let db = db_nodes[0];
                    let show_value = db.attribute("showValue") != Some("0");
                    let mut simple_cfvos: Vec<Cfvo> = Vec::new();
                    let mut positive_color = Color::None;
                    for child in db.children() {
                        match child.tag_name().name() {
                            "cfvo" => simple_cfvos.push(parse_cfvo(child)?),
                            "color" => {
                                let c = get_color(child, theme)?;
                                if c.is_some() {
                                    positive_color = c;
                                }
                            }
                            _ => {}
                        }
                    }
                    // Prefer extended x14 info (negative color, gradient, auto axes).
                    // Fall back to simple cfvo and sensible defaults when absent.
                    let x14_id = cf_rule
                        .children()
                        .find(|n| n.has_tag_name("extLst"))
                        .and_then(|el| el.children().find(|n| n.has_tag_name("ext")))
                        .and_then(|ex| ex.children().find(|n| n.has_tag_name("id")))
                        .and_then(|id| id.text())
                        .map(|s| s.to_string());
                    let (min, max, negative_color, is_gradient, look) =
                        match x14_id.as_deref().and_then(|id| x14_data_bars.get(id)) {
                            Some(ext) => (
                                ext.min.clone(),
                                ext.max.clone(),
                                ext.negative_color.clone(),
                                ext.is_gradient,
                                Some(ext.look.clone()),
                            ),
                            None => (
                                simple_cfvos.first().cloned(),
                                simple_cfvos.get(1).cloned(),
                                Color::Rgb("#FF0000".to_string()),
                                true,
                                None,
                            ),
                        };
                    CfRule::DataBar {
                        min,
                        max,
                        positive_color,
                        negative_color,
                        is_gradient,
                        show_value,
                        look,
                    }
                }
                "iconSet" => {
                    let is_nodes: Vec<Node> = cf_rule
                        .children()
                        .filter(|n| n.has_tag_name("iconSet"))
                        .collect();
                    if is_nodes.is_empty() {
                        continue;
                    }
                    let is_node = is_nodes[0];
                    // Missing iconSet attribute defaults to 3TrafficLights1 per OOXML spec.
                    let icon_set_attr = is_node.attribute("iconSet").unwrap_or("3TrafficLights1");
                    let show_value = is_node.attribute("showValue") != Some("0");

                    // Collect cfvo nodes.
                    // is_strict=true → >= (gte="1", default); is_strict=false → > (gte="0")
                    let cfvo_nodes: Vec<Node> = is_node
                        .children()
                        .filter(|n| n.has_tag_name("cfvo"))
                        .collect();
                    let cfvo_vec: Vec<Cfvo> = cfvo_nodes
                        .iter()
                        .map(|n| parse_cfvo(*n))
                        .collect::<Result<Vec<_>, _>>()?;
                    let is_strict_vec: Vec<bool> = cfvo_nodes
                        .iter()
                        .map(|n| n.attribute("gte") != Some("0"))
                        .collect();

                    if rating_count(icon_set_attr).is_some() {
                        let (icon, color) = rating_icon_color(icon_set_attr);
                        let thresholds = cfvo_vec.into_iter().zip(is_strict_vec).collect();
                        CfRule::IconRating {
                            icon,
                            color,
                            thresholds,
                            show_value,
                            reversed: is_reversed(is_node),
                            is_boxes: icon_set_attr == BOXES,
                        }
                    } else {
                        let icon_colors = match icons_of(is_node, icon_set_attr) {
                            Some(v) => v,
                            None => continue,
                        };
                        let thresholds = icon_colors
                            .into_iter()
                            .zip(cfvo_vec.into_iter().zip(is_strict_vec))
                            .map(|((icon, color), (cfvo, is_strict))| IconThreshold {
                                icon,
                                cfvo,
                                color,
                                is_strict,
                            })
                            .collect();
                        CfRule::IconSet {
                            thresholds,
                            show_value,
                        }
                    }
                }
                "containsBlanks" => CfRule::Blanks {
                    dxf_id: dxf_id(),
                    stop_if_true,
                },
                "notContainsBlanks" => CfRule::NotBlanks {
                    dxf_id: dxf_id(),
                    stop_if_true,
                },
                "containsErrors" => CfRule::Errors {
                    dxf_id: dxf_id(),
                    stop_if_true,
                },
                "notContainsErrors" => CfRule::NoErrors {
                    dxf_id: dxf_id(),
                    stop_if_true,
                },
                "containsText" | "notContainsText" | "beginsWith" | "endsWith" => {
                    let raw_type = cf_rule.attribute("type").unwrap_or("");
                    let operator = match parse_text_operator(raw_type) {
                        Some(op) => op,
                        None => continue,
                    };
                    let formula = cf_rule
                        .children()
                        .find(|n| n.has_tag_name("formula"))
                        .and_then(|n| n.text())
                        .map(decode_formula_escapes);
                    match (cf_rule.attribute("text"), formula) {
                        // An empty text would match every cell, and the formula says the rule.
                        (None, Some(formula)) => CfRule::Formula {
                            formula: format!("={formula}"),
                            dxf_id: dxf_id(),
                            stop_if_true,
                        },
                        (text, _) => CfRule::Text {
                            operator,
                            value: text.unwrap_or_default().to_string(),
                            dxf_id: dxf_id(),
                            stop_if_true,
                        },
                    }
                }
                "uniqueValues" => CfRule::UniqueValues {
                    dxf_id: dxf_id(),
                    stop_if_true,
                },
                "timePeriod" => {
                    let period =
                        match parse_period_type(cf_rule.attribute("timePeriod").unwrap_or("")) {
                            Some(p) => p,
                            None => continue,
                        };
                    CfRule::TimePeriod {
                        time_period: period,
                        date1: None,
                        date2: None,
                        dxf_id: dxf_id(),
                        stop_if_true,
                    }
                }
                // Skip unknown rule types silently
                _ => continue,
            };

            if !room.take(&range, &rule) {
                cut = true;
                break 'sheet;
            }
            result.push(ConditionalFormatting {
                range: range.clone(),
                cf_rule: rule,
                priority,
            });
        }
    }

    let extended = parse_x14_standalone_rules(ws, theme, formats, room)?;
    cut |= extended.cut;
    result.extend(extended.rules);

    // Excel: priority=1 is the most important rule (lowest number wins).
    // IronCalc: the highest priority number wins (new rules get max+1 and override old ones).
    // Reverse all priorities so that the Excel winner (1) maps to the IronCalc winner (max).
    if !result.is_empty() {
        let max_p = result.iter().map(|cf| cf.priority).max().unwrap_or(0);
        for cf in &mut result {
            cf.priority = max_p + 1 - cf.priority;
        }
    }

    Ok(LoadedRules { rules: result, cut })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn parse_ws(xml: &str) -> roxmltree::Document<'_> {
        roxmltree::Document::parse(xml).expect("invalid test XML")
    }

    fn dummy_theme() -> Theme {
        Theme::default()
    }

    #[test]
    fn rules_with_no_format_share_an_empty_one() {
        let xml = r#"<worksheet
            xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"
            xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">
            <conditionalFormatting sqref="A1:A3">
              <cfRule type="expression" priority="1" stopIfTrue="1"><formula>A1=1</formula></cfRule>
              <cfRule type="expression" priority="2" dxfId="0"><formula>A1=2</formula></cfRule>
              <cfRule type="expression" priority="3" dxfId="7"><formula>A1=3</formula></cfRule>
            </conditionalFormatting>
            <extLst><ext><x14:conditionalFormattings><x14:conditionalFormatting>
              <x14:cfRule type="expression" priority="4" id="{B7D9DC0D}"><xm:f>Key!B3</xm:f></x14:cfRule>
              <xm:sqref>C9</xm:sqref>
            </x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>
        </worksheet>"#;
        let doc = parse_ws(xml);
        let first = Dxf {
            font: Some(Default::default()),
            ..Dxf::default()
        };
        let mut dxfs = vec![first.clone()];
        let rules = load_conditional_formatting(
            doc.root_element(),
            &dummy_theme(),
            &mut RuleFormats::new(&mut dxfs, Default::default()),
            &mut RuleRoom::workbook(),
        )
        .unwrap()
        .rules;
        let ids: Vec<Option<u32>> = rules.iter().map(|cf| cf.cf_rule.dxf_id()).collect();
        assert_eq!(ids, [Some(1), Some(0), Some(1), Some(1)]);
        assert_eq!(dxfs, [first, Dxf::default()]);
    }

    // A rule past the end of the list, in a sheet read after one that holds its own format.
    #[test]
    fn a_rule_past_the_list_of_the_file_does_not_take_the_format_of_another_sheet() {
        let mut dxfs = vec![Dxf::default()];
        let mut formats = RuleFormats::new(&mut dxfs, Default::default());
        let mut ids = Vec::new();
        for xml in [
            r#"<worksheet xmlns:x14="urn:x14" xmlns:xm="urn:xm"><extLst><ext>
            <x14:conditionalFormattings><x14:conditionalFormatting>
            <x14:cfRule type="expression" priority="1"><xm:f>A1</xm:f>
            <x14:dxf><font><b/></font></x14:dxf></x14:cfRule><xm:sqref>A1</xm:sqref>
            </x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst></worksheet>"#,
            r#"<worksheet><conditionalFormatting sqref="A1">
            <cfRule type="expression" priority="1" dxfId="1"><formula>A1</formula></cfRule>
            </conditionalFormatting></worksheet>"#,
        ] {
            let doc = parse_ws(xml);
            let loaded = load_conditional_formatting(
                doc.root_element(),
                &dummy_theme(),
                &mut formats,
                &mut RuleRoom::workbook(),
            )
            .unwrap();
            ids.extend(loaded.rules.iter().map(|cf| cf.cf_rule.dxf_id()));
        }
        assert_eq!(ids, [Some(1), Some(2)]);
        assert_eq!(dxfs[2], Dxf::default());
    }

    #[test]
    fn a_format_with_an_empty_font_is_the_empty_one() {
        let doc = parse_ws(
            r#"<worksheet xmlns:x14="urn:x14" xmlns:xm="urn:xm"><extLst><ext>
            <x14:conditionalFormattings><x14:conditionalFormatting>
            <x14:cfRule type="expression" priority="1"><xm:f>A1</xm:f>
            <x14:dxf><font/></x14:dxf></x14:cfRule>
            <x14:cfRule type="expression" priority="2"><xm:f>A2</xm:f></x14:cfRule>
            <xm:sqref>A1</xm:sqref>
            </x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst></worksheet>"#,
        );
        let mut dxfs = Vec::new();
        let rules = load_conditional_formatting(
            doc.root_element(),
            &dummy_theme(),
            &mut RuleFormats::new(&mut dxfs, Default::default()),
            &mut RuleRoom::workbook(),
        )
        .unwrap()
        .rules;
        let ids: Vec<Option<u32>> = rules.iter().map(|cf| cf.cf_rule.dxf_id()).collect();
        assert_eq!(ids, [Some(0), Some(0)]);
        assert_eq!(dxfs, [Dxf::default()]);
    }

    #[test]
    fn a_rule_that_is_not_kept_adds_no_format() {
        let doc = parse_ws(
            r#"<worksheet><conditionalFormatting sqref="A1:A3">
            <cfRule type="unknown" priority="1"/><cfRule type="timePeriod" priority="2" timePeriod="someday"/>
            </conditionalFormatting></worksheet>"#,
        );
        let mut dxfs = Vec::new();
        let rules = load_conditional_formatting(
            doc.root_element(),
            &dummy_theme(),
            &mut RuleFormats::new(&mut dxfs, Default::default()),
            &mut RuleRoom::workbook(),
        )
        .unwrap()
        .rules;
        assert_eq!((rules.len(), dxfs.len()), (0, 0));
    }

    #[test]
    fn a_color_scale_adds_no_format() {
        let doc = parse_ws(
            r#"<worksheet><conditionalFormatting sqref="A1:A3"><cfRule type="colorScale" priority="1"><colorScale>
            <cfvo type="min"/><cfvo type="max"/><color rgb="FFFF0000"/><color rgb="FF00FF00"/>
            </colorScale></cfRule></conditionalFormatting></worksheet>"#,
        );
        let mut dxfs = Vec::new();
        let rules = load_conditional_formatting(
            doc.root_element(),
            &dummy_theme(),
            &mut RuleFormats::new(&mut dxfs, Default::default()),
            &mut RuleRoom::workbook(),
        )
        .unwrap()
        .rules;
        assert_eq!((rules.len(), dxfs.len()), (1, 0));
    }

    #[test]
    fn test_x14_expression_rules_with_inline_dxf() {
        // Two x14 expression rules sharing a non-consecutive sqref, each with an
        // inline <x14:dxf> fill. These live only in the extLst (cross-sheet ref).
        let xml = r#"<worksheet
            xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"
            xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">
            <extLst><ext uri="{78C0D931-6437-407d-A8EE-F0AAD7539E65}">
            <x14:conditionalFormattings>
              <x14:conditionalFormatting>
                <x14:cfRule type="expression" priority="1" id="{B7D9DC0D}">
                  <xm:f>AND(B8&lt;&gt;"",UPPER(B8)=UPPER(Key!B3))</xm:f>
                  <x14:dxf><fill><patternFill patternType="solid">
                    <fgColor indexed="64"/><bgColor rgb="FFC6EFCE"/>
                  </patternFill></fill></x14:dxf>
                </x14:cfRule>
                <xm:sqref>C9:F9 G8:G10 B12:B16</xm:sqref>
              </x14:conditionalFormatting>
              <x14:conditionalFormatting>
                <x14:cfRule type="expression" priority="2" id="{70022BBB}">
                  <xm:f>AND(B8&lt;&gt;"",UPPER(B8)&lt;&gt;UPPER(Key!B3))</xm:f>
                  <x14:dxf><fill><patternFill patternType="solid">
                    <fgColor indexed="64"/><bgColor rgb="FFFFC7CE"/>
                  </patternFill></fill></x14:dxf>
                </x14:cfRule>
                <xm:sqref>C9:F9 G8:G10 B12:B16</xm:sqref>
              </x14:conditionalFormatting>
            </x14:conditionalFormattings>
            </ext></extLst>
        </worksheet>"#;
        let doc = parse_ws(xml);
        let ws = doc.root_element();
        let mut dxfs: Vec<Dxf> = Vec::new();
        let rules = load_conditional_formatting(
            ws,
            &dummy_theme(),
            &mut RuleFormats::new(&mut dxfs, Default::default()),
            &mut RuleRoom::workbook(),
        )
        .unwrap()
        .rules;

        // Both expression rules are imported.
        assert_eq!(rules.len(), 2);
        // Each carries its own inline dxf appended to the shared list.
        assert_eq!(dxfs.len(), 2);

        for cf in &rules {
            // Non-consecutive range is preserved verbatim.
            assert_eq!(cf.range, "C9:F9 G8:G10 B12:B16");
            match &cf.cf_rule {
                CfRule::Formula {
                    formula, dxf_id, ..
                } => {
                    assert!(formula.starts_with("=AND("));
                    // dxf_id indexes into the dxfs list we appended to.
                    assert!((*dxf_id as usize) < dxfs.len());
                }
                other => panic!("expected CfRule::Formula, got {other:?}"),
            }
        }

        // The two rules reference distinct inline formats.
        let ids: Vec<u32> = rules
            .iter()
            .filter_map(|cf| match &cf.cf_rule {
                CfRule::Formula { dxf_id, .. } => Some(*dxf_id),
                _ => None,
            })
            .collect();
        assert_ne!(ids[0], ids[1]);
        // The "matches" rule (priority 1) gets the green fill.
        assert_eq!(
            dxfs[0].fill.as_ref().map(|f| &f.color),
            Some(&Color::Rgb("#C6EFCE".to_string()))
        );
    }

    #[test]
    fn test_priority_reversal_three_rules() {
        let xml = r#"<worksheet>
            <conditionalFormatting sqref="A1:A5">
                <cfRule type="duplicateValues" priority="1" dxfId="0"/>
                <cfRule type="uniqueValues"    priority="2" dxfId="1"/>
                <cfRule type="aboveAverage"    priority="3"/>
            </conditionalFormatting>
        </worksheet>"#;
        let doc = parse_ws(xml);
        let ws = doc.root_element();
        let rules = load_conditional_formatting(
            ws,
            &dummy_theme(),
            &mut RuleFormats::new(&mut Vec::new(), Default::default()),
            &mut RuleRoom::workbook(),
        )
        .unwrap()
        .rules;
        assert_eq!(rules.len(), 3);
        // Excel priority=1 (most important) must map to the highest IronCalc number (3).
        let p: Vec<u32> = rules.iter().map(|r| r.priority).collect();
        assert!(p.contains(&3)); // was Excel priority=1
        assert!(p.contains(&2)); // was Excel priority=2
        assert!(p.contains(&1)); // was Excel priority=3
                                 // The rule that was priority=1 in Excel should now have priority=3.
        let dup = rules
            .iter()
            .find(|r| matches!(r.cf_rule, CfRule::DuplicateValues { .. }))
            .unwrap();
        assert_eq!(dup.priority, 3);
        let unique = rules
            .iter()
            .find(|r| matches!(r.cf_rule, CfRule::UniqueValues { .. }))
            .unwrap();
        assert_eq!(unique.priority, 2);
        let above = rules
            .iter()
            .find(|r| matches!(r.cf_rule, CfRule::AboveAverage { .. }))
            .unwrap();
        assert_eq!(above.priority, 1);
    }

    #[test]
    fn test_priority_reversal_single_rule() {
        let xml = r#"<worksheet>
            <conditionalFormatting sqref="B1:B10">
                <cfRule type="uniqueValues" priority="5" dxfId="0"/>
            </conditionalFormatting>
        </worksheet>"#;
        let doc = parse_ws(xml);
        let ws = doc.root_element();
        let rules = load_conditional_formatting(
            ws,
            &dummy_theme(),
            &mut RuleFormats::new(&mut Vec::new(), Default::default()),
            &mut RuleRoom::workbook(),
        )
        .unwrap()
        .rules;
        assert_eq!(rules.len(), 1);
        // Single rule: max+1-priority = 5+1-5 = 1
        assert_eq!(rules[0].priority, 1);
    }

    #[test]
    fn test_priority_reversal_preserves_relative_order() {
        // After reversal the highest-Excel-priority rule must have the highest IronCalc priority.
        let xml = r#"<worksheet>
            <conditionalFormatting sqref="C1:C3">
                <cfRule type="aboveAverage" priority="1"/>
                <cfRule type="duplicateValues" priority="10" dxfId="0"/>
            </conditionalFormatting>
        </worksheet>"#;
        let doc = parse_ws(xml);
        let ws = doc.root_element();
        let rules = load_conditional_formatting(
            ws,
            &dummy_theme(),
            &mut RuleFormats::new(&mut Vec::new(), Default::default()),
            &mut RuleRoom::workbook(),
        )
        .unwrap()
        .rules;
        assert_eq!(rules.len(), 2);
        let above = rules
            .iter()
            .find(|r| matches!(r.cf_rule, CfRule::AboveAverage { .. }))
            .unwrap();
        let dup = rules
            .iter()
            .find(|r| matches!(r.cf_rule, CfRule::DuplicateValues { .. }))
            .unwrap();
        // Excel priority=1 should be highest in IronCalc.
        assert!(above.priority > dup.priority);
    }

    #[test]
    fn a_text_rule_that_lacks_its_text_is_read_from_its_formula() {
        let doc = parse_ws(
            r#"<worksheet><conditionalFormatting sqref="A1">
            <cfRule type="containsText" priority="3" operator="containsText"><formula>NOT(ISERROR(SEARCH("a",A1)))</formula></cfRule>
            <cfRule type="beginsWith" priority="2" operator="beginsWith" text="b"><formula>LEFT(A1,1)="b"</formula></cfRule>
            <cfRule type="endsWith" priority="1" operator="endsWith"/>
        </conditionalFormatting></worksheet>"#,
        );
        let mut rules = load_conditional_formatting(
            doc.root_element(),
            &dummy_theme(),
            &mut RuleFormats::new(&mut Vec::new(), Default::default()),
            &mut RuleRoom::workbook(),
        )
        .unwrap()
        .rules;
        rules.sort_by_key(|entry| entry.priority);
        let read: Vec<&str> = rules
            .iter()
            .map(|entry| match &entry.cf_rule {
                CfRule::Formula { formula, .. } => formula.as_str(),
                CfRule::Text { value, .. } => value.as_str(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(read, [r#"=NOT(ISERROR(SEARCH("a",A1)))"#, "b", ""]);
    }

    #[test]
    fn rules_past_the_room_left_are_not_read_and_the_sheet_says_so() {
        let rule = |kind: &str| format!(r#"<cfRule type="{kind}" priority="1"/>"#);
        let xml = format!(
            r#"<worksheet xmlns:x14="x" xmlns:xm="y">
            <conditionalFormatting sqref="A1">{}{}</conditionalFormatting>
            <extLst><ext><x14:conditionalFormattings><x14:conditionalFormatting>
              <x14:cfRule type="dataBar" id="1"/>
              <x14:cfRule type="expression" priority="1"><xm:f>TRUE</xm:f></x14:cfRule>
              <xm:sqref>A1</xm:sqref>
            </x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>
        </worksheet>"#,
            rule("containsBlanks"),
            rule("containsErrors")
        );
        let doc = parse_ws(&xml);
        // Each range takes two bytes, and the formula of the last rule, `=TRUE`, five.
        for (rules, text_bytes, read) in [
            (0, 100, 0),
            (1, 100, 1),
            (2, 100, 2),
            (3, 100, 3),
            (100, 0, 0),
            (100, 3, 1),
            (100, 10, 2),
            (100, 11, 3),
        ] {
            let loaded = load_conditional_formatting(
                doc.root_element(),
                &dummy_theme(),
                &mut RuleFormats::new(&mut Vec::new(), Default::default()),
                &mut RuleRoom { rules, text_bytes },
            )
            .unwrap();
            assert_eq!(
                loaded.rules.len(),
                read,
                "{rules} rules, {text_bytes} bytes"
            );
            assert_eq!(loaded.cut, read < 3, "{rules} rules, {text_bytes} bytes");
        }
    }

    #[test]
    fn a_rule_that_is_never_read_past_a_full_room_is_not_told() {
        let doc = parse_ws(
            r#"<worksheet><conditionalFormatting sqref="A1">
            <cfRule type="containsBlanks" priority="1"/><cfRule type="unknown" priority="2"/>
        </conditionalFormatting></worksheet>"#,
        );
        let mut room = RuleRoom {
            rules: 1,
            text_bytes: 100,
        };
        let loaded = load_conditional_formatting(
            doc.root_element(),
            &dummy_theme(),
            &mut RuleFormats::new(&mut Vec::new(), Default::default()),
            &mut room,
        )
        .unwrap();
        assert_eq!(loaded.rules.len(), 1);
        assert!(!loaded.cut);
    }

    #[test]
    fn the_thresholds_data_bars_share_are_charged_to_each_of_them() {
        let bar = r#"<cfRule type="dataBar" priority="1"><dataBar><cfvo type="min"/><cfvo type="max"/><color rgb="FF638EC6"/></dataBar><extLst><ext><x14:id>a</x14:id></ext></extLst></cfRule>"#;
        let xml = |formula: &str| {
            format!(
                r#"<worksheet xmlns:x14="x" xmlns:xm="y">
                <conditionalFormatting sqref="A1">{}</conditionalFormatting>
                <extLst><ext><x14:conditionalFormattings><x14:conditionalFormatting>
                  <x14:cfRule type="dataBar" id="a"><x14:dataBar>
                    <x14:cfvo type="formula"><xm:f>{formula}</xm:f></x14:cfvo>
                    <x14:cfvo type="formula"><xm:f>{formula}</xm:f></x14:cfvo>
                  </x14:dataBar></x14:cfRule>
                </x14:conditionalFormatting></x14:conditionalFormattings></ext></extLst>
            </worksheet>"#,
                bar.repeat(4)
            )
        };
        let load = |formula: &str| {
            let xml = xml(formula);
            let doc = parse_ws(&xml);
            load_conditional_formatting(
                doc.root_element(),
                &dummy_theme(),
                &mut RuleFormats::new(&mut Vec::new(), Default::default()),
                &mut RuleRoom {
                    rules: 100,
                    text_bytes: 5_000,
                },
            )
            .unwrap()
        };
        let short = load("1");
        assert_eq!((short.rules.len(), short.cut), (4, false));
        // Two thresholds of 1,000 bytes for each bar.
        let long = load(&"1".repeat(1_000));
        assert_eq!((long.rules.len(), long.cut), (2, true));
    }

    #[test]
    fn a_sheet_whose_rules_still_fit_after_one_cut_is_read_whole() {
        let mut room = RuleRoom {
            rules: 100,
            text_bytes: 10,
        };
        let mut load = |sqref: &str| {
            let xml = format!(
                r#"<worksheet><conditionalFormatting sqref="{sqref}"><cfRule type="containsBlanks" priority="1"/></conditionalFormatting></worksheet>"#
            );
            let doc = parse_ws(&xml);
            load_conditional_formatting(
                doc.root_element(),
                &dummy_theme(),
                &mut RuleFormats::new(&mut Vec::new(), Default::default()),
                &mut room,
            )
            .unwrap()
        };
        let long = load("A1:A10 C1:C10");
        assert_eq!((long.rules.len(), long.cut), (0, true));
        let short = load("A1");
        assert_eq!((short.rules.len(), short.cut), (1, false));
    }

    #[test]
    fn a_workbook_holds_64_mb_of_the_text_of_its_rules() {
        let mut room = RuleRoom::workbook();
        let megabyte = "A".repeat(1024 * 1024);
        let blanks = CfRule::Blanks {
            dxf_id: 0,
            stop_if_true: false,
        };
        let held = (0..100).filter(|_| room.take(&megabyte, &blanks)).count();
        assert_eq!(held, 64);
    }
}

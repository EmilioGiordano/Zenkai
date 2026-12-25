use super::{escape::escape_xml, number_text::NumberText};
use ironcalc_base::cf_types::{
    icon_set_icons, CfRule, Cfvo, ConditionalFormatting, DataBarAxisPosition, DataBarDirection,
    DataBarLook, Icon, IconThreshold, PeriodType, TextOperator, ValueOperator,
};
use ironcalc_base::expressions::parser::{
    new_parser_english,
    stringify::{to_english_string, to_excel_array_string},
    Parser,
};
use ironcalc_base::expressions::types::CellReferenceRC;
use ironcalc_base::types::{Color, Workbook, Worksheet};

fn cfvo_xml(cfvo: &Cfvo) -> String {
    match cfvo {
        Cfvo::Min => r#"<cfvo type="min"/>"#.to_string(),
        Cfvo::Max => r#"<cfvo type="max"/>"#.to_string(),
        Cfvo::Number(n) => format!(r#"<cfvo type="num" val="{}"/>"#, NumberText(*n)),
        Cfvo::Percent(p) => format!(r#"<cfvo type="percent" val="{}"/>"#, NumberText(*p)),
        Cfvo::Percentile(p) => format!(r#"<cfvo type="percentile" val="{}"/>"#, NumberText(*p)),
        Cfvo::Formula(f) => format!(r#"<cfvo type="formula" val="{}"/>"#, escape_xml(f)),
    }
}

fn cfvo_with_gte_xml(cfvo: &Cfvo, is_strict: bool) -> String {
    let gte = if is_strict { "" } else { r#" gte="0""# };
    match cfvo {
        Cfvo::Min => format!(r#"<cfvo type="min"{gte}/>"#),
        Cfvo::Max => format!(r#"<cfvo type="max"{gte}/>"#),
        Cfvo::Number(n) => format!(r#"<cfvo type="num" val="{}"{gte}/>"#, NumberText(*n)),
        Cfvo::Percent(p) => format!(r#"<cfvo type="percent" val="{}"{gte}/>"#, NumberText(*p)),
        Cfvo::Percentile(p) => {
            format!(r#"<cfvo type="percentile" val="{}"{gte}/>"#, NumberText(*p))
        }
        Cfvo::Formula(f) => format!(r#"<cfvo type="formula" val="{}"{gte}/>"#, escape_xml(f)),
    }
}

fn cfvo_x14_xml(cfvo: &Cfvo) -> String {
    match cfvo {
        Cfvo::Min => r#"<x14:cfvo type="min"/>"#.to_string(),
        Cfvo::Max => r#"<x14:cfvo type="max"/>"#.to_string(),
        Cfvo::Number(n) => format!(
            r#"<x14:cfvo type="num"><xm:f>{}</xm:f></x14:cfvo>"#,
            NumberText(*n)
        ),
        Cfvo::Percent(p) => format!(
            r#"<x14:cfvo type="percent"><xm:f>{}</xm:f></x14:cfvo>"#,
            NumberText(*p)
        ),
        Cfvo::Percentile(p) => {
            format!(
                r#"<x14:cfvo type="percentile"><xm:f>{}</xm:f></x14:cfvo>"#,
                NumberText(*p)
            )
        }
        Cfvo::Formula(f) => format!(
            r#"<x14:cfvo type="formula"><xm:f>{}</xm:f></x14:cfvo>"#,
            escape_xml(f)
        ),
    }
}

fn cfvo_x14_with_gte_xml(cfvo: &Cfvo, is_strict: bool) -> String {
    let xml = cfvo_x14_xml(cfvo);
    if is_strict {
        xml
    } else {
        xml.replacen("<x14:cfvo", r#"<x14:cfvo gte="0""#, 1)
    }
}

fn color_xml(color: &Color) -> String {
    match color {
        Color::Rgb(s) => format!(r#"<color rgb="FF{}"/>"#, s.trim_start_matches('#')),
        Color::Theme(idx, tint) if *tint == 0.0 => format!(r#"<color theme="{idx}"/>"#),
        Color::Theme(idx, tint) => {
            format!(r#"<color theme="{idx}" tint="{}"/>"#, NumberText(*tint))
        }
        Color::None => String::new(),
    }
}

fn color_to_hex(color: &Color) -> String {
    match color {
        Color::Rgb(s) => format!(r#"rgb="FF{}""#, s.trim_start_matches('#')),
        Color::Theme(idx, tint) if *tint == 0.0 => format!(r#"theme="{idx}""#),
        Color::Theme(idx, tint) => format!(r#"theme="{idx}" tint="{}""#, NumberText(*tint)),
        Color::None => String::new(),
    }
}

fn value_operator_to_str(op: &ValueOperator) -> &'static str {
    match op {
        ValueOperator::Equal => "equal",
        ValueOperator::GreaterThan => "greaterThan",
        ValueOperator::GreaterThanOrEqual => "greaterThanOrEqual",
        ValueOperator::LessThan => "lessThan",
        ValueOperator::LessThanOrEqual => "lessThanOrEqual",
        ValueOperator::NotEqual => "notEqual",
        ValueOperator::Between => "between",
        ValueOperator::NotBetween => "notBetween",
    }
}

fn text_operator_to_type(op: &TextOperator) -> &'static str {
    match op {
        TextOperator::Contains => "containsText",
        TextOperator::DoesNotContain => "notContainsText",
        TextOperator::BeginsWith => "beginsWith",
        TextOperator::EndsWith => "endsWith",
        // Equals is handled separately as an "expression" rule
        TextOperator::Equals => "expression",
    }
}

fn period_type_to_str(p: &PeriodType) -> Option<&'static str> {
    match p {
        PeriodType::Yesterday => Some("yesterday"),
        PeriodType::Today => Some("today"),
        PeriodType::Tomorrow => Some("tomorrow"),
        PeriodType::Last7Days => Some("last7Days"),
        PeriodType::Next7Days => Some("next7Days"),
        PeriodType::LastWeek => Some("lastWeek"),
        PeriodType::ThisWeek => Some("thisWeek"),
        PeriodType::NextWeek => Some("nextWeek"),
        PeriodType::LastMonth => Some("lastMonth"),
        PeriodType::ThisMonth => Some("thisMonth"),
        PeriodType::NextMonth => Some("nextMonth"),
        PeriodType::LastYear => Some("lastYear"),
        PeriodType::ThisYear => Some("thisYear"),
        PeriodType::NextYear => Some("nextYear"),
        PeriodType::Between | PeriodType::NotBetween => None,
    }
}

fn anchor_cell_from_sqref(sqref: &str) -> &str {
    sqref
        .split_whitespace()
        .next()
        .unwrap_or("A1")
        .split(':')
        .next()
        .unwrap_or("A1")
}

fn time_period_formula_str(anchor: &str, period: &PeriodType) -> String {
    match period {
        PeriodType::Yesterday => format!("FLOOR({anchor},1)=TODAY()-1"),
        PeriodType::Today => format!("FLOOR({anchor},1)=TODAY()"),
        PeriodType::Tomorrow => format!("FLOOR({anchor},1)=TODAY()+1"),
        PeriodType::Last7Days => {
            format!("AND(TODAY()-7<FLOOR({anchor},1),FLOOR({anchor},1)<=TODAY())")
        }
        PeriodType::Next7Days => {
            format!("AND(FLOOR({anchor},1)>=TODAY(),FLOOR({anchor},1)<=TODAY()+6)")
        }
        PeriodType::LastWeek => format!(
            "AND(FLOOR({anchor},1)>=TODAY()-MOD(WEEKDAY(TODAY(),2)+6,7)-7,\
             FLOOR({anchor},1)<=TODAY()-MOD(WEEKDAY(TODAY(),2)+6,7)-1)"
        ),
        PeriodType::ThisWeek => format!(
            "AND(FLOOR({anchor},1)>=TODAY()-MOD(WEEKDAY(TODAY(),2)+6,7),\
             FLOOR({anchor},1)<=TODAY()-MOD(WEEKDAY(TODAY(),2)+6,7)+6)"
        ),
        PeriodType::NextWeek => format!(
            "AND(FLOOR({anchor},1)>=TODAY()-MOD(WEEKDAY(TODAY(),2)+6,7)+7,\
             FLOOR({anchor},1)<=TODAY()-MOD(WEEKDAY(TODAY(),2)+6,7)+13)"
        ),
        PeriodType::LastMonth => format!(
            "AND(MONTH({anchor})=IF(MONTH(TODAY())=1,12,MONTH(TODAY())-1),\
             YEAR({anchor})=IF(MONTH(TODAY())=1,YEAR(TODAY())-1,YEAR(TODAY())))"
        ),
        PeriodType::ThisMonth => {
            format!("AND(MONTH({anchor})=MONTH(TODAY()),YEAR({anchor})=YEAR(TODAY()))")
        }
        PeriodType::NextMonth => format!(
            "AND(MONTH({anchor})=IF(MONTH(TODAY())=12,1,MONTH(TODAY())+1),\
             YEAR({anchor})=IF(MONTH(TODAY())=12,YEAR(TODAY())+1,YEAR(TODAY())))"
        ),
        PeriodType::LastYear => format!("YEAR({anchor})=YEAR(TODAY())-1"),
        PeriodType::ThisYear => format!("YEAR({anchor})=YEAR(TODAY())"),
        PeriodType::NextYear => format!("YEAR({anchor})=YEAR(TODAY())+1"),
        PeriodType::Between | PeriodType::NotBetween => String::new(),
    }
}

// A `<formula>` holds no leading `=`; a rule added through the API may carry one.
fn formula_body(formula: &str) -> &str {
    let formula = formula.trim();
    formula.strip_prefix('=').unwrap_or(formula)
}

fn text_formula_str(anchor: &str, op: &TextOperator, value: &str) -> String {
    // A quote inside a formula string is doubled, or the formula does not parse and Excel
    // repairs the file.
    let value = value.replace('"', "\"\"");
    match op {
        TextOperator::Contains => {
            format!(r#"NOT(ISERROR(SEARCH("{value}",{anchor})))"#)
        }
        TextOperator::Equals => format!(r#"{anchor}="{value}""#),
        TextOperator::DoesNotContain => format!(r#"ISERROR(SEARCH("{value}",{anchor}))"#),
        TextOperator::BeginsWith => format!(r#"LEFT({anchor},LEN("{value}"))="{value}""#),
        TextOperator::EndsWith => format!(r#"RIGHT({anchor},LEN("{value}"))="{value}""#),
    }
}

// How a bar made here is written.
fn plain_bar() -> DataBarLook {
    DataBarLook {
        min_length: 0,
        max_length: 100,
        has_border: false,
        direction: DataBarDirection::Context,
        axis_position: DataBarAxisPosition::Automatic,
        is_negative_color_same: false,
        is_negative_border_color_same: true,
        border_color: Color::None,
        negative_border_color: Color::None,
        axis_color: Color::Rgb("#000000".to_string()),
    }
}

// An attribute with the default of CT_DataBar is left out, as Excel does, but the lengths.
fn look_attributes(look: &DataBarLook) -> String {
    let mut out = format!(
        r#" minLength="{}" maxLength="{}""#,
        look.min_length, look.max_length
    );
    if look.has_border {
        out.push_str(r#" border="1""#);
    }
    match look.direction {
        DataBarDirection::Context => {}
        DataBarDirection::LeftToRight => out.push_str(r#" direction="leftToRight""#),
        DataBarDirection::RightToLeft => out.push_str(r#" direction="rightToLeft""#),
    }
    if look.is_negative_color_same {
        out.push_str(r#" negativeBarColorSameAsPositive="1""#);
    }
    if !look.is_negative_border_color_same {
        out.push_str(r#" negativeBarBorderColorSameAsPositive="0""#);
    }
    match look.axis_position {
        DataBarAxisPosition::Automatic => {}
        DataBarAxisPosition::Middle => out.push_str(r#" axisPosition="middle""#),
        DataBarAxisPosition::None => out.push_str(r#" axisPosition="none""#),
    }
    out
}

fn x14_color(name: &str, color: &Color) -> String {
    match color {
        Color::None => String::new(),
        color => format!("<x14:{name} {}/>", color_to_hex(color)),
    }
}

const KNOWN_ICON_SETS: &[&str] = &[
    "3Arrows",
    "3ArrowsGray",
    "4Arrows",
    "4ArrowsGray",
    "5Arrows",
    "5ArrowsGray",
    "3Triangles",
    "3TrafficLights1",
    "4TrafficLights",
    "3Signs",
    "4RedToBlack",
    "3Symbols",
    "3Symbols2",
    "3Flags",
];

// Tries to get Excel's built-in icon set name for this set of thresholds.
// we could do better with x14 custom sets. Similarly to what we do for DataBars.
// The second value says whether the icons are in the reverse order of the set.
fn icon_set_name_from_thresholds(thresholds: &[IconThreshold]) -> Option<(&'static str, bool)> {
    // We first try to see if it is one of the standard sets by comparing the (icon, color) pairs of the thresholds to the known sets.
    let mut pairs: Vec<(Icon, Color)> = thresholds
        .iter()
        .map(|t| (t.icon.clone(), t.color.clone()))
        .collect();
    for reversed in [false, true] {
        for &name in KNOWN_ICON_SETS {
            if icon_set_icons(name).is_some_and(|set| set == pairs) {
                return Some((name, reversed));
            }
        }
        pairs.reverse();
    }
    // Then take a wild guess
    match thresholds.len() {
        3 => Some(("3Arrows", false)),
        4 => Some(("4Arrows", false)),
        5 => Some(("5Arrows", false)),
        _ => None,
    }
}

fn icon_rating_set_name(icon: &Icon, count: usize, is_boxes: bool) -> Option<&'static str> {
    match (icon, count) {
        // The only rating of three icons in the format.
        (_, 3) => Some("3Stars"),
        (_, 4) => Some("4Rating"),
        (_, 5) if is_boxes => Some("5Boxes"),
        (Icon::Circle, 5) => Some("5Quarters"),
        (_, 5) => Some("5Rating"),
        _ => None,
    }
}

// `ST_IconSetType` of the main schema does not have these: Excel repairs a file with them there.
const EXTENDED_ICON_SETS: [&str; 3] = ["3Stars", "3Triangles", "5Boxes"];

struct IconSetXml<'a> {
    name: &'static str,
    reversed: bool,
    show_value: bool,
    thresholds: Vec<(&'a Cfvo, bool)>,
}

impl IconSetXml<'_> {
    // The element with its names under `prefix`, and each threshold as `cfvo` writes it.
    fn element(&self, prefix: &str, cfvo: fn(&Cfvo, bool) -> String) -> String {
        let name = self.name;
        let reverse = if self.reversed { r#" reverse="1""# } else { "" };
        let show_value = if self.show_value {
            ""
        } else {
            r#" showValue="0""#
        };
        let thresholds: String = self
            .thresholds
            .iter()
            .map(|(value, is_strict)| cfvo(value, *is_strict))
            .collect();
        format!(
            r#"<{prefix}iconSet iconSet="{name}"{reverse}{show_value}>{thresholds}</{prefix}iconSet>"#
        )
    }

    // The rule for the main part of the sheet, `None` once it went to `x14_parts`.
    fn rule(
        &self,
        range: &str,
        priority: u32,
        x14_parts: &mut Vec<String>,
        guid_idx: &mut usize,
    ) -> Option<String> {
        if !EXTENDED_ICON_SETS.contains(&self.name) {
            let icons = self.element("", cfvo_with_gte_xml);
            return Some(format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="iconSet" priority="{priority}">{icons}</cfRule></conditionalFormatting>"#
            ));
        }
        let guid = make_guid(*guid_idx);
        *guid_idx += 1;
        let icons = self.element("x14:", cfvo_x14_with_gte_xml);
        x14_parts.push(format!(
            r#"<x14:conditionalFormatting xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:cfRule type="iconSet" priority="{priority}" id="{guid}">{icons}</x14:cfRule><xm:sqref>{range}</xm:sqref></x14:conditionalFormatting>"#
        ));
        None
    }
}

fn make_guid(idx: usize) -> String {
    format!("{{{:08X}-0000-0000-0000-000000000000}}", idx + 1)
}

fn stop_if_true_attr(stop: bool) -> &'static str {
    if stop {
        r#" stopIfTrue="1""#
    } else {
        ""
    }
}

fn build_cf_rule_xml(
    cf: &ConditionalFormatting,
    excel_priority: u32,
    x14_parts: &mut Vec<String>,
    guid_idx: &mut usize,
) -> Option<String> {
    // remove $ from range for XML output
    let range = &cf.range.replace('$', "");
    let rule = match &cf.cf_rule {
        CfRule::CellIs {
            operator,
            formula,
            formula2,
            dxf_id,
            stop_if_true,
        } => {
            let op = value_operator_to_str(operator);
            let sif = stop_if_true_attr(*stop_if_true);
            let f1 = format!("<formula>{}</formula>", escape_xml(formula_body(formula)));
            let f2 = formula2
                .as_deref()
                .map(|f| format!("<formula>{}</formula>", escape_xml(formula_body(f))))
                .unwrap_or_default();
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="cellIs" dxfId="{dxf_id}" priority="{excel_priority}"{sif} operator="{op}">{f1}{f2}</cfRule></conditionalFormatting>"#
            )
        }
        CfRule::Formula {
            formula,
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            let body = formula.trim().strip_prefix('=').unwrap_or(formula.trim());
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="expression" dxfId="{dxf_id}" priority="{excel_priority}"{sif}><formula>{}</formula></cfRule></conditionalFormatting>"#,
                escape_xml(body)
            )
        }
        CfRule::DuplicateValues {
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="duplicateValues" dxfId="{dxf_id}" priority="{excel_priority}"{sif}/></conditionalFormatting>"#
            )
        }
        CfRule::UniqueValues {
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="uniqueValues" dxfId="{dxf_id}" priority="{excel_priority}"{sif}/></conditionalFormatting>"#
            )
        }
        CfRule::AboveAverage {
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="aboveAverage" dxfId="{dxf_id}" priority="{excel_priority}"{sif}/></conditionalFormatting>"#
            )
        }
        CfRule::BelowAverage {
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="aboveAverage" dxfId="{dxf_id}" priority="{excel_priority}" aboveAverage="0"{sif}/></conditionalFormatting>"#
            )
        }
        CfRule::Top10 {
            rank,
            percent,
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            let pct = if *percent { r#" percent="1""# } else { "" };
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="top10" dxfId="{dxf_id}" priority="{excel_priority}"{sif}{pct} rank="{rank}"/></conditionalFormatting>"#
            )
        }
        CfRule::Bottom10 {
            rank,
            percent,
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            let pct = if *percent { r#" percent="1""# } else { "" };
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="top10" dxfId="{dxf_id}" priority="{excel_priority}"{sif}{pct} rank="{rank}" bottom="1"/></conditionalFormatting>"#
            )
        }
        CfRule::Text {
            operator,
            value,
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            let anchor = anchor_cell_from_sqref(range);
            let formula = text_formula_str(anchor, operator, value);
            if *operator == TextOperator::Equals {
                // "expression" rules don't use a text= attribute
                format!(
                    r#"<conditionalFormatting sqref="{range}"><cfRule type="expression" dxfId="{dxf_id}" priority="{excel_priority}"{sif}><formula>{}</formula></cfRule></conditionalFormatting>"#,
                    escape_xml(&formula),
                )
            } else {
                let type_str = text_operator_to_type(operator);
                format!(
                    r#"<conditionalFormatting sqref="{range}"><cfRule type="{type_str}" dxfId="{dxf_id}" priority="{excel_priority}"{sif} text="{}"><formula>{}</formula></cfRule></conditionalFormatting>"#,
                    escape_xml(value),
                    escape_xml(&formula),
                )
            }
        }
        CfRule::TimePeriod {
            time_period,
            date1,
            date2,
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            let anchor = anchor_cell_from_sqref(range);
            match time_period {
                PeriodType::Between | PeriodType::NotBetween => {
                    let (d1, d2) = (date1.as_deref()?, date2.as_deref()?);
                    let and_formula =
                        format!(r#"AND({anchor}>=DATEVALUE("{d1}"),{anchor}<=DATEVALUE("{d2}"))"#);
                    let formula = if matches!(time_period, PeriodType::NotBetween) {
                        format!("NOT({and_formula})")
                    } else {
                        and_formula
                    };
                    format!(
                        r#"<conditionalFormatting sqref="{range}"><cfRule type="expression" dxfId="{dxf_id}" priority="{excel_priority}"{sif}><formula>{}</formula></cfRule></conditionalFormatting>"#,
                        escape_xml(&formula),
                    )
                }
                _ => {
                    let period_str = period_type_to_str(time_period)?;
                    let formula = time_period_formula_str(anchor, time_period);
                    format!(
                        r#"<conditionalFormatting sqref="{range}"><cfRule type="timePeriod" dxfId="{dxf_id}" priority="{excel_priority}"{sif} timePeriod="{period_str}"><formula>{}</formula></cfRule></conditionalFormatting>"#,
                        escape_xml(&formula),
                    )
                }
            }
        }
        CfRule::Blanks {
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            let anchor = anchor_cell_from_sqref(range);
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="containsBlanks" dxfId="{dxf_id}" priority="{excel_priority}"{sif}><formula>LEN(TRIM({anchor}))=0</formula></cfRule></conditionalFormatting>"#
            )
        }
        CfRule::NotBlanks {
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            let anchor = anchor_cell_from_sqref(range);
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="notContainsBlanks" dxfId="{dxf_id}" priority="{excel_priority}"{sif}><formula>LEN(TRIM({anchor}))&gt;0</formula></cfRule></conditionalFormatting>"#
            )
        }
        CfRule::Errors {
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            let anchor = anchor_cell_from_sqref(range);
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="containsErrors" dxfId="{dxf_id}" priority="{excel_priority}"{sif}><formula>ISERROR({anchor})</formula></cfRule></conditionalFormatting>"#
            )
        }
        CfRule::NoErrors {
            dxf_id,
            stop_if_true,
        } => {
            let sif = stop_if_true_attr(*stop_if_true);
            let anchor = anchor_cell_from_sqref(range);
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="notContainsErrors" dxfId="{dxf_id}" priority="{excel_priority}"{sif}><formula>NOT(ISERROR({anchor}))</formula></cfRule></conditionalFormatting>"#
            )
        }
        CfRule::ColorScale { thresholds } => {
            let cfvos: String = thresholds.iter().map(|t| cfvo_xml(&t.cfvo)).collect();
            let colors: String = thresholds.iter().map(|t| color_xml(&t.color)).collect();
            format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="colorScale" priority="{excel_priority}"><colorScale>{cfvos}{colors}</colorScale></cfRule></conditionalFormatting>"#
            )
        }
        CfRule::DataBar {
            min,
            max,
            positive_color,
            negative_color,
            is_gradient,
            show_value,
            look,
        } => {
            let guid = make_guid(*guid_idx);
            *guid_idx += 1;

            let min_cfvo = min
                .as_ref()
                .map(cfvo_xml)
                .unwrap_or_else(|| r#"<cfvo type="min"/>"#.to_string());
            let max_cfvo = max
                .as_ref()
                .map(cfvo_xml)
                .unwrap_or_else(|| r#"<cfvo type="max"/>"#.to_string());
            let pos_color = color_xml(positive_color);
            let show_val = if !show_value { r#" showValue="0""# } else { "" };

            let ext_ref = format!(
                r#"<extLst><ext uri="{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:id>{guid}</x14:id></ext></extLst>"#
            );
            let main = format!(
                r#"<conditionalFormatting sqref="{range}"><cfRule type="dataBar" priority="{excel_priority}"><dataBar{show_val}>{min_cfvo}{max_cfvo}{pos_color}</dataBar>{ext_ref}</cfRule></conditionalFormatting>"#
            );

            let gradient_attr = if !is_gradient { r#" gradient="0""# } else { "" };
            let x14_min = min
                .as_ref()
                .map(cfvo_x14_xml)
                .unwrap_or_else(|| r#"<x14:cfvo type="autoMin"/>"#.to_string());
            let x14_max = max
                .as_ref()
                .map(cfvo_x14_xml)
                .unwrap_or_else(|| r#"<x14:cfvo type="autoMax"/>"#.to_string());
            let look = look.clone().unwrap_or_else(plain_bar);
            // The format has this colour only when the attribute does not say it is the same.
            let neg_color_xml = if look.is_negative_color_same {
                String::new()
            } else {
                x14_color("negativeFillColor", negative_color)
            };
            let look_attributes = look_attributes(&look);
            let border = x14_color("borderColor", &look.border_color);
            let negative_border = x14_color("negativeBorderColor", &look.negative_border_color);
            let axis = x14_color("axisColor", &look.axis_color);
            let x14_entry = format!(
                r#"<x14:conditionalFormatting xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:cfRule type="dataBar" id="{guid}"><x14:dataBar{look_attributes}{gradient_attr}>{x14_min}{x14_max}{border}{neg_color_xml}{negative_border}{axis}</x14:dataBar></x14:cfRule><xm:sqref>{range}</xm:sqref></x14:conditionalFormatting>"#
            );
            x14_parts.push(x14_entry);
            main
        }
        CfRule::IconSet {
            thresholds,
            show_value,
        } => {
            let (name, reversed) = icon_set_name_from_thresholds(thresholds)?;
            let icons = IconSetXml {
                name,
                reversed,
                show_value: *show_value,
                thresholds: thresholds.iter().map(|t| (&t.cfvo, t.is_strict)).collect(),
            };
            icons.rule(range, excel_priority, x14_parts, guid_idx)?
        }
        CfRule::IconRating {
            icon,
            thresholds,
            show_value,
            reversed,
            is_boxes,
            ..
        } => {
            let icons = IconSetXml {
                name: icon_rating_set_name(icon, thresholds.len(), *is_boxes)?,
                reversed: *reversed,
                show_value: *show_value,
                thresholds: thresholds.iter().map(|(cfvo, s)| (cfvo, *s)).collect(),
            };
            icons.rule(range, excel_priority, x14_parts, guid_idx)?
        }
    };
    Some(rule)
}

fn threshold_formula(cfvo: &mut Cfvo) -> Option<&mut String> {
    match cfvo {
        Cfvo::Formula(formula) => Some(formula),
        Cfvo::Min | Cfvo::Max | Cfvo::Number(_) | Cfvo::Percent(_) | Cfvo::Percentile(_) => None,
    }
}

fn formulas_mut(rule: &mut CfRule) -> Vec<&mut String> {
    match rule {
        CfRule::CellIs {
            formula, formula2, ..
        } => std::iter::once(formula).chain(formula2).collect(),
        CfRule::Formula { formula, .. } => vec![formula],
        CfRule::ColorScale { thresholds } => thresholds
            .iter_mut()
            .filter_map(|threshold| threshold_formula(&mut threshold.cfvo))
            .collect(),
        CfRule::DataBar { min, max, .. } => [min, max]
            .into_iter()
            .flatten()
            .filter_map(threshold_formula)
            .collect(),
        CfRule::IconSet { thresholds, .. } => thresholds
            .iter_mut()
            .filter_map(|threshold| threshold_formula(&mut threshold.cfvo))
            .collect(),
        CfRule::IconRating { thresholds, .. } => thresholds
            .iter_mut()
            .filter_map(|(cfvo, _)| threshold_formula(cfvo))
            .collect(),
        CfRule::DuplicateValues { .. }
        | CfRule::UniqueValues { .. }
        | CfRule::AboveAverage { .. }
        | CfRule::BelowAverage { .. }
        | CfRule::Top10 { .. }
        | CfRule::Bottom10 { .. }
        | CfRule::Text { .. }
        | CfRule::TimePeriod { .. }
        | CfRule::Blanks { .. }
        | CfRule::NotBlanks { .. }
        | CfRule::Errors { .. }
        | CfRule::NoErrors { .. } => Vec::new(),
    }
}

// The longest formula Excel takes. A file may hold a longer threshold, slow to write again.
const MAX_FORMULA_CHARS: usize = 8192;

// Excel adds no implicit intersection to the formula of a rule, so each `@` in it is written.
// A formula the prefixes do not change, or that does not parse, gives nothing.
fn with_prefixes(formula: &str, parser: &mut Parser, context: &CellReferenceRC) -> Option<String> {
    if formula.chars().nth(MAX_FORMULA_CHARS).is_some() {
        return None;
    }
    let node = parser.parse(formula_body(formula), context);
    let prefixed = to_excel_array_string(&node, context);
    // Excel's form spells a whole table another way too, which is no reason to write it again.
    let has_prefix = prefixed.contains("_xl");
    (has_prefix && prefixed != to_english_string(&node, context)).then_some(prefixed)
}

/// The rules of `worksheet` as [`write_worksheet_xml`](super::write_worksheet_xml) takes them:
/// their formulas carry the prefixes Excel expects (`_xlfn.DAYS(B1,A1)`), which the stored ones
/// lack when they were typed or moved here.
pub fn get_rules_for_excel(
    workbook: &Workbook,
    worksheet: &Worksheet,
) -> Vec<ConditionalFormatting> {
    let mut rules = worksheet.conditional_formatting.clone();
    let mut formulas: Vec<&mut String> = rules
        .iter_mut()
        .flat_map(|entry| formulas_mut(&mut entry.cf_rule))
        .collect();
    if formulas.is_empty() {
        return rules;
    }
    let mut parser = new_parser_english(
        workbook.worksheets.iter().map(|s| s.name.clone()).collect(),
        workbook.get_defined_names_with_scope(),
        workbook.tables.clone(),
    );
    // Read and written from the same cell, so it moves no reference.
    let context = CellReferenceRC {
        sheet: worksheet.name.clone(),
        row: 1,
        column: 1,
    };
    for formula in &mut formulas {
        if let Some(prefixed) = with_prefixes(formula, &mut parser, &context) {
            **formula = prefixed;
        }
    }
    rules
}

/// Returns `(cf_sections_xml, ext_lst_xml)`.
/// `cf_sections_xml` contains all the `<conditionalFormatting>` blocks.
/// `ext_lst_xml` contains the `<extLst>` block for the rules only the x14 extension has (may be empty).
pub(crate) fn get_conditional_formatting_xml(cfs: &[ConditionalFormatting]) -> (String, String) {
    if cfs.is_empty() {
        return (String::new(), String::new());
    }
    let max_p = cfs.iter().map(|cf| cf.priority).max().unwrap_or(1);
    let mut main_parts = Vec::new();
    let mut x14_parts = Vec::new();
    let mut guid_idx: usize = 0;

    for cf in cfs {
        let excel_priority = max_p + 1 - cf.priority;
        if let Some(xml) = build_cf_rule_xml(cf, excel_priority, &mut x14_parts, &mut guid_idx) {
            main_parts.push(xml);
        }
    }

    let main_xml = main_parts.join("");
    let ext_lst_xml = if x14_parts.is_empty() {
        String::new()
    } else {
        let inner = x14_parts.join("");
        format!(
            r#"<extLst><ext uri="{{78C0D931-6437-407d-A8EE-F0AAD7539E65}}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main"><x14:conditionalFormattings>{inner}</x14:conditionalFormattings></ext></extLst>"#
        )
    };
    (main_xml, ext_lst_xml)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{build_cf_rule_xml, text_formula_str};
    use ironcalc_base::cf_types::{CfRule, ConditionalFormatting, TextOperator, ValueOperator};

    #[test]
    fn a_cell_is_formula_is_written_without_its_equals_sign() {
        let cf = ConditionalFormatting {
            range: "A1:A3".to_string(),
            cf_rule: CfRule::CellIs {
                operator: ValueOperator::Between,
                formula: "=$B$1".to_string(),
                formula2: Some(" =2".to_string()),
                dxf_id: 0,
                stop_if_true: false,
            },
            priority: 1,
        };
        let xml = build_cf_rule_xml(&cf, 1, &mut Vec::new(), &mut 0).unwrap();
        assert!(
            xml.contains("<formula>$B$1</formula><formula>2</formula>"),
            "{xml}"
        );
    }

    #[test]
    fn quotes_in_the_text_are_doubled_in_every_text_formula() {
        let text = r#"say "hi""#;
        assert_eq!(
            text_formula_str("A1", &TextOperator::Contains, text),
            r#"NOT(ISERROR(SEARCH("say ""hi""",A1)))"#
        );
        assert_eq!(
            text_formula_str("A1", &TextOperator::DoesNotContain, text),
            r#"ISERROR(SEARCH("say ""hi""",A1))"#
        );
        assert_eq!(
            text_formula_str("B2", &TextOperator::BeginsWith, text),
            r#"LEFT(B2,LEN("say ""hi"""))="say ""hi""""#
        );
        assert_eq!(
            text_formula_str("B2", &TextOperator::EndsWith, text),
            r#"RIGHT(B2,LEN("say ""hi"""))="say ""hi""""#
        );
        assert_eq!(
            text_formula_str("A1", &TextOperator::Equals, text),
            r#"A1="say ""hi""""#
        );
    }
}

use ironcalc::base::cf_types::{CfRule, TextOperator, ValueOperator};
use ironcalc::base::types::Dxf;

use super::rules::Preset;

// Excel reads other cell value and text comparisons, dates, blanks and errors as
// formula rules to its user, and above and below average as top 10 rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum OtherRule {
    Formula,
    Top10,
    CustomFormat,
    DataBar,
    IconSet,
    ColorScale,
}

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
    use crate::conditional_format::rules::{HighlightRule, Repeats};
    use ironcalc::base::cf_types::ValueOperator;
    use zenkai_types::CellPos;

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

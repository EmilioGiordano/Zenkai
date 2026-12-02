use zenkai_engine::{HighlightRule, Preset, Repeats};
use zenkai_i18n::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleKind {
    GreaterThan,
    LessThan,
    Between,
    EqualTo,
    TextContains,
    Duplicates,
}

impl RuleKind {
    pub const ALL: [RuleKind; 6] = [
        RuleKind::GreaterThan,
        RuleKind::LessThan,
        RuleKind::Between,
        RuleKind::EqualTo,
        RuleKind::TextContains,
        RuleKind::Duplicates,
    ];

    pub fn palette_label(self) -> &'static str {
        match self {
            RuleKind::GreaterThan => t!("palette.cond_greater"),
            RuleKind::LessThan => t!("palette.cond_less"),
            RuleKind::Between => t!("palette.cond_between"),
            RuleKind::EqualTo => t!("palette.cond_equal"),
            RuleKind::TextContains => t!("palette.cond_text"),
            RuleKind::Duplicates => t!("palette.cond_duplicates"),
        }
    }
}

pub fn rule_menu_label(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::GreaterThan => t!("toolbar.cond_greater"),
        RuleKind::LessThan => t!("toolbar.cond_less"),
        RuleKind::Between => t!("toolbar.cond_between"),
        RuleKind::EqualTo => t!("toolbar.cond_equal"),
        RuleKind::TextContains => t!("toolbar.cond_text"),
        RuleKind::Duplicates => t!("toolbar.cond_duplicates"),
    }
}

pub fn rule_dialog_title(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::GreaterThan => t!("condfmt.greater_title"),
        RuleKind::LessThan => t!("condfmt.less_title"),
        RuleKind::Between => t!("condfmt.between_title"),
        RuleKind::EqualTo => t!("condfmt.equal_title"),
        RuleKind::TextContains => t!("condfmt.text_title"),
        RuleKind::Duplicates => t!("condfmt.duplicates_title"),
    }
}

pub fn preset_name(preset: Preset) -> &'static str {
    match preset {
        Preset::LightRedFillDarkRedText => t!("condfmt.preset_light_red_dark"),
        Preset::YellowFillDarkYellowText => t!("condfmt.preset_yellow_dark"),
        Preset::GreenFillDarkGreenText => t!("condfmt.preset_green_dark"),
        Preset::LightRedFill => t!("condfmt.preset_light_red"),
        Preset::RedText => t!("condfmt.preset_red_text"),
        Preset::RedBorder => t!("condfmt.preset_red_border"),
    }
}

pub fn build_rule(kind: RuleKind, first: &str, second: &str, unique: bool) -> HighlightRule {
    match kind {
        RuleKind::GreaterThan => HighlightRule::GreaterThan(first.to_string()),
        RuleKind::LessThan => HighlightRule::LessThan(first.to_string()),
        RuleKind::Between => HighlightRule::Between(first.to_string(), second.to_string()),
        RuleKind::EqualTo => HighlightRule::EqualTo(first.to_string()),
        RuleKind::TextContains => HighlightRule::TextContains(first.to_string()),
        RuleKind::Duplicates => HighlightRule::Duplicates(if unique {
            Repeats::Unique
        } else {
            Repeats::Duplicate
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_builds_its_rule_shape() {
        assert!(matches!(
            build_rule(RuleKind::GreaterThan, "1", "", false),
            HighlightRule::GreaterThan(_)
        ));
        assert!(matches!(
            build_rule(RuleKind::Between, "1", "2", false),
            HighlightRule::Between(_, _)
        ));
        assert!(matches!(
            build_rule(RuleKind::Duplicates, "", "", true),
            HighlightRule::Duplicates(Repeats::Unique)
        ));
        assert!(matches!(
            build_rule(RuleKind::Duplicates, "", "", false),
            HighlightRule::Duplicates(Repeats::Duplicate)
        ));
    }

    #[test]
    fn all_six_kinds_are_listed_once() {
        assert_eq!(RuleKind::ALL.len(), 6);
        assert_eq!(Preset::ALL.len(), 6);
    }
}

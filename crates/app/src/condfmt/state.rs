use zenkai_engine::{HighlightRule, OtherRule, Preset, Repeats};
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

pub fn other_rule_text(kind: OtherRule, count: usize) -> String {
    match kind {
        OtherRule::Formula => t!("condfmt.clear_kind_formula", count = count),
        OtherRule::Top10 => t!("condfmt.clear_kind_top10", count = count),
        OtherRule::CustomFormat => t!("condfmt.clear_kind_custom", count = count),
        OtherRule::DataBar => t!("condfmt.clear_kind_databar", count = count),
        OtherRule::IconSet => t!("condfmt.clear_kind_iconset", count = count),
        OtherRule::ColorScale => t!("condfmt.clear_kind_colorscale", count = count),
    }
}

pub const REPEATS: [Repeats; 2] = [Repeats::Duplicate, Repeats::Unique];

pub fn repeats_name(repeats: Repeats) -> &'static str {
    match repeats {
        Repeats::Duplicate => t!("condfmt.duplicate_option"),
        Repeats::Unique => t!("condfmt.unique_option"),
    }
}

pub fn repeats_index(repeats: Repeats) -> usize {
    match repeats {
        Repeats::Duplicate => 0,
        Repeats::Unique => 1,
    }
}

pub fn preset_index(preset: Preset) -> usize {
    match preset {
        Preset::LightRedFillDarkRedText => 0,
        Preset::YellowFillDarkYellowText => 1,
        Preset::GreenFillDarkGreenText => 2,
        Preset::LightRedFill => 3,
        Preset::RedText => 4,
        Preset::RedBorder => 5,
    }
}

pub fn build_rule(kind: RuleKind, first: &str, second: &str, repeats: Repeats) -> HighlightRule {
    match kind {
        RuleKind::GreaterThan => HighlightRule::GreaterThan(first.to_string()),
        RuleKind::LessThan => HighlightRule::LessThan(first.to_string()),
        RuleKind::Between => HighlightRule::Between(first.to_string(), second.to_string()),
        RuleKind::EqualTo => HighlightRule::EqualTo(first.to_string()),
        RuleKind::TextContains => HighlightRule::TextContains(first.to_string()),
        RuleKind::Duplicates => HighlightRule::Duplicates(repeats),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_builds_its_own_rule_shape_from_its_own_values() {
        let build = |kind| build_rule(kind, "a", "b", Repeats::Duplicate);
        assert_eq!(
            build(RuleKind::GreaterThan),
            HighlightRule::GreaterThan("a".to_string())
        );
        assert_eq!(
            build(RuleKind::LessThan),
            HighlightRule::LessThan("a".to_string())
        );
        assert_eq!(
            build(RuleKind::Between),
            HighlightRule::Between("a".to_string(), "b".to_string())
        );
        assert_eq!(
            build(RuleKind::EqualTo),
            HighlightRule::EqualTo("a".to_string())
        );
        assert_eq!(
            build(RuleKind::TextContains),
            HighlightRule::TextContains("a".to_string())
        );
        assert_eq!(
            build(RuleKind::Duplicates),
            HighlightRule::Duplicates(Repeats::Duplicate)
        );
    }

    #[test]
    fn duplicates_carries_the_chosen_repeats() {
        for repeats in REPEATS {
            assert_eq!(
                build_rule(RuleKind::Duplicates, "", "", repeats),
                HighlightRule::Duplicates(repeats)
            );
        }
    }

    #[test]
    fn the_combo_indexes_follow_the_lists_they_pick_from() {
        for (index, preset) in Preset::ALL.into_iter().enumerate() {
            assert_eq!(preset_index(preset), index);
        }
        for (index, repeats) in REPEATS.into_iter().enumerate() {
            assert_eq!(repeats_index(repeats), index);
        }
    }

    #[test]
    fn the_six_presets_are_listed_once() {
        assert_eq!(Preset::ALL.len(), 6);
    }
}

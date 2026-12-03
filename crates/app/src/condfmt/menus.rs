use gpui_kit::component::menu::PopupMenu;
use gpui_kit::*;
use zenkai_i18n::t;

use crate::actions::*;
use crate::condfmt::{RuleKind, rule_menu_label};

type Row = (&'static str, Box<dyn Action>);

fn highlight_entries() -> Vec<Row> {
    vec![
        (
            rule_menu_label(RuleKind::GreaterThan),
            Box::new(CondGreaterThan),
        ),
        (rule_menu_label(RuleKind::LessThan), Box::new(CondLessThan)),
        (rule_menu_label(RuleKind::Between), Box::new(CondBetween)),
        (rule_menu_label(RuleKind::EqualTo), Box::new(CondEqual)),
        (
            rule_menu_label(RuleKind::TextContains),
            Box::new(CondTextContains),
        ),
        (
            rule_menu_label(RuleKind::Duplicates),
            Box::new(CondDuplicates),
        ),
    ]
}

fn clear_entries() -> Vec<Row> {
    vec![(t!("toolbar.clear_selected"), Box::new(ClearCondRules))]
}

fn rows(menu: PopupMenu, entries: Vec<Row>) -> PopupMenu {
    entries
        .into_iter()
        .fold(menu, |menu, (label, action)| menu.menu(label, action))
}

pub fn condfmt_menu(
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    menu.submenu(t!("toolbar.cond_highlight"), window, cx, |menu, _, _| {
        rows(menu, highlight_entries())
    })
    .separator()
    .submenu(t!("toolbar.clear_rules"), window, cx, |menu, _, _| {
        rows(menu, clear_entries())
    })
}

#[cfg(test)]
mod tests {
    use gpui_kit::Action;

    use super::{clear_entries, highlight_entries};
    use crate::actions::{
        ClearCondRules, CondBetween, CondDuplicates, CondEqual, CondGreaterThan, CondLessThan,
        CondTextContains,
    };

    #[test]
    fn highlight_cells_rules_lists_the_six_rules_in_excels_order() {
        let rows: Vec<(&str, &str)> = highlight_entries()
            .iter()
            .map(|(label, action)| (*label, action.name()))
            .collect();
        assert_eq!(
            rows,
            [
                ("Greater Than…", CondGreaterThan.name()),
                ("Less Than…", CondLessThan.name()),
                ("Between…", CondBetween.name()),
                ("Equal To…", CondEqual.name()),
                ("Text that Contains…", CondTextContains.name()),
                ("Duplicate Values…", CondDuplicates.name()),
            ]
        );
    }

    #[test]
    fn clear_rules_holds_the_one_command_that_exists() {
        let rows: Vec<(&str, &str)> = clear_entries()
            .iter()
            .map(|(label, action)| (*label, action.name()))
            .collect();
        assert_eq!(
            rows,
            [(
                "Clear Rules from Selected Cells",
                ClearCondRules.name()
            )]
        );
    }
}

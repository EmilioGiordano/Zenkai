use gpui_kit::base::h_flex;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::*;
use zenkai_i18n::t;

use crate::actions::*;
use crate::condfmt::{RuleKind, rule_menu_label};
use crate::toolbar::menu_items as autosum_items;

fn highlight_rows(menu: DropdownMenu) -> DropdownMenu {
    menu.menu(
        rule_menu_label(RuleKind::GreaterThan),
        Box::new(CondGreaterThan),
    )
    .menu(rule_menu_label(RuleKind::LessThan), Box::new(CondLessThan))
    .menu(rule_menu_label(RuleKind::Between), Box::new(CondBetween))
    .menu(rule_menu_label(RuleKind::EqualTo), Box::new(CondEqual))
    .menu(
        rule_menu_label(RuleKind::TextContains),
        Box::new(CondTextContains),
    )
    .menu(
        rule_menu_label(RuleKind::Duplicates),
        Box::new(CondDuplicates),
    )
}

fn borders_rows(menu: DropdownMenu) -> DropdownMenu {
    menu.menu(t!("toolbar.border_bottom"), Box::new(BorderBottom))
        .menu(t!("toolbar.borders_all"), Box::new(BordersAll))
        .menu(t!("toolbar.borders_outside"), Box::new(BordersOutside))
        .menu(t!("toolbar.borders_none"), Box::new(BordersNone))
}

pub fn condfmt_menu(menu: DropdownMenu, window: &Window, cx: &App) -> DropdownMenu {
    menu.submenu(t!("toolbar.cond_highlight"), window, cx, |menu, _, _| {
        highlight_rows(menu)
    })
    .separator()
    .submenu(t!("toolbar.clear_rules"), window, cx, |menu, _, _| {
        menu.menu(t!("toolbar.clear_selected"), Box::new(ClearCondRules))
    })
}

fn plain_row(icon: IconName, label: &'static str, action: Box<dyn Action>) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        h_flex()
            .gap_2()
            .items_center()
            .child(Icon::new(icon).size_4())
            .child(label)
    })
    .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

fn checked_row(
    icon: IconName,
    label: &'static str,
    checked: bool,
    action: Box<dyn Action>,
) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        h_flex()
            .gap_2()
            .items_center()
            .child(Icon::new(icon).size_4())
            .child(label)
    })
    .checked(checked)
    .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

fn moved_row(id: &str, filtered: bool) -> Option<PopupMenuItem> {
    let row = match id {
        "date" => plain_row(
            IconName::Calendar,
            t!("toolbar.format_date"),
            Box::new(FormatDate),
        ),
        "general" => plain_row(
            IconName::CaseSensitive,
            t!("toolbar.format_general"),
            Box::new(FormatGeneral),
        ),
        "increase" => plain_row(
            IconName::DecimalsArrowRight,
            t!("toolbar.increase_decimal"),
            Box::new(IncreaseDecimal),
        ),
        "decrease" => plain_row(
            IconName::DecimalsArrowLeft,
            t!("toolbar.decrease_decimal"),
            Box::new(DecreaseDecimal),
        ),
        "number" => plain_row(
            IconName::Hash,
            t!("toolbar.format_number"),
            Box::new(FormatNumber),
        ),
        "currency" => plain_row(
            IconName::DollarSign,
            t!("toolbar.format_currency"),
            Box::new(FormatCurrency),
        ),
        "percent" => plain_row(
            IconName::Percent,
            t!("toolbar.format_percent"),
            Box::new(FormatPercent),
        ),
        "filter" => checked_row(
            IconName::Funnel,
            t!("toolbar.filter"),
            filtered,
            Box::new(ToggleAutoFilter),
        ),
        "chart" => plain_row(
            IconName::ChartColumn,
            t!("toolbar.chart"),
            Box::new(InsertChart),
        ),
        "zoom-out" => plain_row(IconName::ZoomOut, t!("toolbar.zoom_out"), Box::new(ZoomOut)),
        "zoom-in" => plain_row(IconName::ZoomIn, t!("toolbar.zoom_in"), Box::new(ZoomIn)),
        "theme" => plain_row(
            IconName::SunMoon,
            t!("toolbar.theme"),
            Box::new(ToggleTheme),
        ),
        "undo" => plain_row(IconName::Undo2, t!("toolbar.undo"), Box::new(Undo)),
        "redo" => plain_row(IconName::Redo2, t!("toolbar.redo"), Box::new(Redo)),
        "bold" => plain_row(IconName::Bold, t!("toolbar.bold"), Box::new(ToggleBold)),
        "italic" => plain_row(
            IconName::Italic,
            t!("toolbar.italic"),
            Box::new(ToggleItalic),
        ),
        "underline" => plain_row(
            IconName::Underline,
            t!("toolbar.underline"),
            Box::new(ToggleUnderline),
        ),
        _ => return None,
    };
    Some(row)
}

pub fn more_menu(
    moved: &[&str],
    filtered: bool,
    menu: DropdownMenu,
    window: &Window,
    cx: &App,
) -> DropdownMenu {
    let mut menu = menu;
    for id in moved {
        match *id {
            "condfmt" => {
                menu = menu.submenu(
                    t!("toolbar.conditional_formatting"),
                    window,
                    cx,
                    |menu, _, _| {
                        highlight_rows(menu)
                            .separator()
                            .menu(t!("toolbar.clear_selected"), Box::new(ClearCondRules))
                    },
                );
            }
            "autosum" | "autosum-menu" => {
                if *id == "autosum-menu" {
                    continue;
                }
                menu = menu.submenu(t!("toolbar.autosum"), window, cx, |menu, _, _| {
                    autosum_items()
                        .into_iter()
                        .fold(menu, |menu, item| menu.item(item))
                });
            }
            "borders" => {
                menu = menu.submenu(t!("toolbar.borders"), window, cx, |menu, _, _| {
                    borders_rows(menu)
                });
            }
            other => {
                if let Some(row) = moved_row(other, filtered) {
                    menu = menu.item(row);
                }
            }
        }
    }
    menu
}

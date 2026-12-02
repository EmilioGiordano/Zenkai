use gpui_kit::assets::IconName;
use gpui_kit::base::h_flex;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Icon, Sizable};
use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::{CellStyle, HAlign, Underline, VAlign};

use crate::actions::*;
use crate::condfmt::{RuleKind, rule_menu_label};
use crate::interface_scale;
use crate::toolbar::menu_items as autosum_items;

const MORE_MENU_HEIGHT: f32 = 450.0;

fn highlight_rows(menu: PopupMenu) -> PopupMenu {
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

pub fn borders_rows(menu: PopupMenu) -> PopupMenu {
    menu.menu(t!("toolbar.border_bottom"), Box::new(BorderBottom))
        .menu(t!("toolbar.borders_all"), Box::new(BordersAll))
        .menu(t!("toolbar.borders_outside"), Box::new(BordersOutside))
        .menu(t!("toolbar.borders_none"), Box::new(BordersNone))
}

pub fn condfmt_menu(
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    menu.submenu(t!("toolbar.cond_highlight"), window, cx, |menu, _, _| {
        highlight_rows(menu)
    })
    .separator()
    .submenu(t!("toolbar.clear_rules"), window, cx, |menu, _, _| {
        menu.menu(t!("toolbar.clear_selected"), Box::new(ClearCondRules))
    })
}

struct MovedRow {
    icon: IconName,
    label: &'static str,
    action: Box<dyn Action>,
    pressed: bool,
}

fn row(icon: IconName, label: &'static str, action: impl Action) -> MovedRow {
    MovedRow {
        icon,
        label,
        action: Box::new(action),
        pressed: false,
    }
}

fn pressed(row: MovedRow, pressed: bool) -> MovedRow {
    MovedRow { pressed, ..row }
}

fn moved_row(id: &str, style: &CellStyle, filtered: bool) -> Option<MovedRow> {
    let moved = match id {
        "new" => row(IconName::FilePlus, t!("toolbar.new"), NewWorkbook),
        "open" => row(IconName::FolderOpen, t!("toolbar.open"), Open),
        "save" => row(IconName::Save, t!("toolbar.save"), Save),
        "undo" => row(IconName::Undo2, t!("toolbar.undo"), Undo),
        "redo" => row(IconName::Redo2, t!("toolbar.redo"), Redo),
        "painter" => row(
            IconName::Paintbrush,
            t!("toolbar.format_painter"),
            FormatPainter,
        ),
        "bold" => pressed(
            row(IconName::Bold, t!("toolbar.bold"), ToggleBold),
            style.bold,
        ),
        "italic" => pressed(
            row(IconName::Italic, t!("toolbar.italic"), ToggleItalic),
            style.italic,
        ),
        "underline" => pressed(
            row(
                IconName::Underline,
                t!("toolbar.underline"),
                ToggleUnderline,
            ),
            style.underline != Underline::None,
        ),
        "align-left" => pressed(
            row(
                IconName::TextAlignStart,
                t!("toolbar.align_left"),
                AlignLeft,
            ),
            style.align == HAlign::Left,
        ),
        "align-center" => pressed(
            row(
                IconName::TextAlignCenter,
                t!("toolbar.align_center"),
                AlignCenter,
            ),
            style.align == HAlign::Center,
        ),
        "align-right" => pressed(
            row(
                IconName::TextAlignEnd,
                t!("toolbar.align_right"),
                AlignRight,
            ),
            style.align == HAlign::Right,
        ),
        "align-center-across-selection" => pressed(
            row(
                IconName::UnfoldHorizontal,
                t!("toolbar.align_center_across_selection"),
                AlignCenterAcrossSelection,
            ),
            style.align == HAlign::CenterContinuous,
        ),
        "align-top" => pressed(
            row(
                IconName::AlignVerticalJustifyStart,
                t!("toolbar.align_top"),
                AlignTop,
            ),
            style.valign == VAlign::Top,
        ),
        "align-middle" => pressed(
            row(
                IconName::AlignVerticalJustifyCenter,
                t!("toolbar.align_middle"),
                AlignMiddle,
            ),
            style.valign == VAlign::Center,
        ),
        "align-bottom" => pressed(
            row(
                IconName::AlignVerticalJustifyEnd,
                t!("toolbar.align_bottom"),
                AlignBottom,
            ),
            style.valign == VAlign::Bottom,
        ),
        "wrap" => pressed(
            row(IconName::TextWrap, t!("toolbar.wrap_text"), ToggleWrapText),
            style.wrap,
        ),
        "shrink-to-fit" => pressed(
            row(
                IconName::Shrink,
                t!("toolbar.shrink_to_fit"),
                ToggleShrinkToFit,
            ),
            style.shrink,
        ),
        "general" => row(
            IconName::CaseSensitive,
            t!("toolbar.format_general"),
            FormatGeneral,
        ),
        "increase" => row(
            IconName::DecimalsArrowRight,
            t!("toolbar.increase_decimal"),
            IncreaseDecimal,
        ),
        "decrease" => row(
            IconName::DecimalsArrowLeft,
            t!("toolbar.decrease_decimal"),
            DecreaseDecimal,
        ),
        "number" => row(IconName::Hash, t!("toolbar.format_number"), FormatNumber),
        "currency" => row(
            IconName::DollarSign,
            t!("toolbar.format_currency"),
            FormatCurrency,
        ),
        "percent" => row(
            IconName::Percent,
            t!("toolbar.format_percent"),
            FormatPercent,
        ),
        "date" => row(IconName::Calendar, t!("toolbar.format_date"), FormatDate),
        "filter" => pressed(
            row(IconName::Funnel, t!("toolbar.filter"), ToggleAutoFilter),
            filtered,
        ),
        "chart" => row(IconName::ChartColumn, t!("toolbar.chart"), InsertChart),
        "zoom-out" => row(IconName::ZoomOut, t!("toolbar.zoom_out"), ZoomOut),
        "zoom-in" => row(IconName::ZoomIn, t!("toolbar.zoom_in"), ZoomIn),
        "theme" => row(IconName::SunMoon, t!("toolbar.theme"), ToggleTheme),
        _ => return None,
    };
    Some(moved)
}

fn menu_row(moved: MovedRow) -> PopupMenuItem {
    let MovedRow {
        icon,
        label,
        action,
        pressed,
    } = moved;
    PopupMenuItem::element(move |_, _| {
        h_flex()
            .gap_2()
            .items_center()
            .child(Icon::new(icon).size_4())
            .child(label)
    })
    .checked(pressed)
    .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

pub fn more_menu(
    moved: &[&str],
    style: &CellStyle,
    filtered: bool,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let half_window = f32::from(window.viewport_size().height) / 2.0;
    let scale = interface_scale::shown(cx).factor();
    let height = half_window.min(MORE_MENU_HEIGHT * scale);
    let mut menu = menu.scrollable(true).max_h(px(height));
    for id in moved {
        menu = match *id {
            "condfmt" => menu.submenu(
                t!("toolbar.conditional_formatting"),
                window,
                cx,
                |menu, window, cx| condfmt_menu(menu, window, cx),
            ),
            "autosum" => menu.submenu(t!("toolbar.autosum"), window, cx, |menu, _, _| {
                autosum_items()
                    .into_iter()
                    .fold(menu, |menu, item| menu.item(item))
            }),
            "borders" => menu.submenu(t!("toolbar.borders"), window, cx, |menu, _, _| {
                borders_rows(menu)
            }),
            other => match moved_row(other, style, filtered) {
                Some(moved) => menu.item(menu_row(moved)),
                None => menu,
            },
        };
    }
    menu
}

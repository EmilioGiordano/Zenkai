use gpui_kit::assets::IconName;
use gpui_kit::base::h_flex;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::*;
use zenkai_i18n::t;
use zenkai_types::{CellStyle, HAlign, Rotation, Underline, VAlign};

use super::{FormatPainterButton, menu_items as autosum_items};
use crate::actions::*;
use crate::condfmt::menus::condfmt_menu;
use crate::document::StepsLeft;
use crate::interface_scale;
use crate::keymap;

const MORE_MENU_HEIGHT: f32 = 450.0;

pub(super) fn borders_rows(menu: PopupMenu) -> PopupMenu {
    menu.menu(t!("toolbar.border_bottom"), Box::new(BorderBottom))
        .menu(t!("toolbar.borders_all"), Box::new(BordersAll))
        .menu(t!("toolbar.borders_outside"), Box::new(BordersOutside))
        .menu(t!("toolbar.borders_none"), Box::new(BordersNone))
}

// What the bar shows of the controls that moved, so a row says the same as the button did.
#[derive(Clone)]
pub(super) struct MoreState {
    pub(super) style: CellStyle,
    pub(super) steps_left: StepsLeft,
    pub(super) filtered: bool,
    pub(super) painter: FormatPainterButton,
}

pub(crate) enum OrientationEntry {
    Row(String, Box<dyn Action>),
    Separator,
}

pub(crate) fn orientation_entries(rotation: Rotation) -> Vec<OrientationEntry> {
    // The check follows the active cell; a mixed selection checks nothing. Rows carry a
    // handler, not an action, so no shortcut hint shows, like the AutoSum menu.
    let label = |text: &'static str, current: Rotation| {
        if rotation == current {
            format!("✓ {text}")
        } else {
            text.to_string()
        }
    };
    vec![
        OrientationEntry::Row(
            label(t!("orientation.ccw"), Rotation::Degrees(45)),
            Box::new(RotateCCW),
        ),
        OrientationEntry::Row(
            label(t!("orientation.cw"), Rotation::Degrees(-45)),
            Box::new(RotateCW),
        ),
        OrientationEntry::Row(
            label(t!("orientation.vertical_text"), Rotation::Stacked),
            Box::new(RotateVerticalText),
        ),
        OrientationEntry::Row(
            label(t!("orientation.up"), Rotation::Degrees(90)),
            Box::new(RotateUp),
        ),
        OrientationEntry::Row(
            label(t!("orientation.down"), Rotation::Degrees(-90)),
            Box::new(RotateDown),
        ),
        OrientationEntry::Separator,
        OrientationEntry::Row(
            t!("orientation.format_alignment").to_string(),
            Box::new(FormatCellsAlignment),
        ),
    ]
}

pub(super) fn orientation_rows(menu: PopupMenu, rotation: Rotation) -> PopupMenu {
    orientation_entries(rotation)
        .into_iter()
        .fold(menu, |menu, entry| match entry {
            OrientationEntry::Row(text, action) => {
                menu.item(PopupMenuItem::new(text).on_click(move |_, window, cx| {
                    window.dispatch_action(action.boxed_clone(), cx)
                }))
            }
            OrientationEntry::Separator => menu.separator(),
        })
}

struct MovedRow {
    icon: IconName,
    label: &'static str,
    action: Box<dyn Action>,
    pressed: bool,
    disabled: bool,
}

fn row(icon: IconName, label: &'static str, action: impl Action) -> MovedRow {
    MovedRow {
        icon,
        label,
        action: Box::new(action),
        pressed: false,
        disabled: false,
    }
}

fn pressed(row: MovedRow, pressed: bool) -> MovedRow {
    MovedRow { pressed, ..row }
}

fn moved_row(id: &str, state: &MoreState) -> Option<MovedRow> {
    let MoreState {
        style,
        steps_left,
        filtered,
        painter,
    } = state;
    let moved = match id {
        "new" => row(IconName::FilePlus, t!("toolbar.new"), NewWorkbook),
        "open" => row(IconName::FolderOpen, t!("toolbar.open"), Open),
        "save" => row(IconName::Save, t!("toolbar.save"), Save),
        "undo" => MovedRow {
            disabled: !steps_left.undo,
            ..row(IconName::Undo2, t!("toolbar.undo"), Undo)
        },
        "redo" => MovedRow {
            disabled: !steps_left.redo,
            ..row(IconName::Redo2, t!("toolbar.redo"), Redo)
        },
        "painter" => MovedRow {
            label: if *painter == FormatPainterButton::Locked {
                t!("toolbar.format_painter_locked")
            } else {
                t!("toolbar.format_painter")
            },
            pressed: matches!(
                painter,
                FormatPainterButton::Armed | FormatPainterButton::Locked
            ),
            disabled: *painter == FormatPainterButton::Disabled,
            ..row(
                IconName::Paintbrush,
                t!("toolbar.format_painter"),
                FormatPainter,
            )
        },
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
            *filtered,
        ),
        "chart" => row(IconName::ChartColumn, t!("toolbar.chart"), InsertChart),
        "zoom-out" => row(IconName::ZoomOut, t!("toolbar.zoom_out"), ZoomOut),
        "zoom-in" => row(IconName::ZoomIn, t!("toolbar.zoom_in"), ZoomIn),
        _ => return None,
    };
    Some(moved)
}

fn menu_row(moved: MovedRow, keys: Option<String>, muted: Hsla) -> PopupMenuItem {
    let MovedRow {
        icon,
        label,
        action,
        pressed,
        disabled,
    } = moved;
    PopupMenuItem::element(move |_, _| {
        h_flex()
            .w_full()
            .gap_3()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(Icon::new(icon).size_4())
                    .child(label),
            )
            .children(keys.clone().map(|keys| div().text_color(muted).child(keys)))
    })
    .checked(pressed)
    .disabled(disabled)
    .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

pub(super) fn more_menu(
    moved: &[&str],
    state: &MoreState,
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
                condfmt_menu,
            ),
            "autosum" => menu.submenu(t!("toolbar.autosum"), window, cx, |menu, _, _| {
                autosum_items()
                    .into_iter()
                    .fold(menu, |menu, item| menu.item(item))
            }),
            "borders" => menu.submenu(t!("toolbar.borders"), window, cx, |menu, _, _| {
                borders_rows(menu)
            }),
            "orientation" => {
                let rotation = state.style.rotation;
                menu.submenu(t!("toolbar.orientation"), window, cx, move |menu, _, _| {
                    orientation_rows(menu, rotation)
                })
            }
            other => match moved_row(other, state) {
                Some(moved) => {
                    let keys = keymap::shortcut(cx, moved.action.as_ref());
                    menu.item(menu_row(moved, keys, cx.theme().muted_foreground))
                }
                None => {
                    tracing::error!(id = other, "a moved toolbar control has no More row");
                    menu
                }
            },
        };
    }
    menu
}

#[cfg(test)]
mod tests {
    use gpui_kit::Action;
    use zenkai_types::{CellStyle, Rotation};

    use super::{FormatPainterButton, MoreState, OrientationEntry, moved_row, orientation_entries};
    use crate::actions::{
        FormatCellsAlignment, RotateCCW, RotateCW, RotateDown, RotateUp, RotateVerticalText,
    };
    use crate::document::StepsLeft;
    use crate::toolbar::overflow;

    fn state(painter: FormatPainterButton) -> MoreState {
        MoreState {
            style: CellStyle::default(),
            steps_left: StepsLeft::default(),
            filtered: false,
            painter,
        }
    }

    #[test]
    fn undo_and_redo_are_disabled_with_no_step_left_to_take() {
        let disabled = |id, undo, redo| {
            let state = MoreState {
                steps_left: StepsLeft { undo, redo },
                ..state(FormatPainterButton::Off)
            };
            moved_row(id, &state).unwrap().disabled
        };
        assert!(disabled("undo", false, true));
        assert!(!disabled("undo", true, false));
        assert!(disabled("redo", true, false));
        assert!(!disabled("redo", false, true));
    }

    #[test]
    fn every_control_that_can_move_has_a_row_or_a_submenu() {
        for id in overflow::movable_ids() {
            let submenu = matches!(id, "condfmt" | "autosum" | "borders" | "orientation");
            assert!(
                submenu || moved_row(id, &state(FormatPainterButton::Off)).is_some(),
                "{id}"
            );
        }
    }

    #[test]
    fn the_painter_row_follows_the_buttons_states() {
        let row = |painter| moved_row("painter", &state(painter)).unwrap();
        assert!(!row(FormatPainterButton::Off).pressed);
        assert!(row(FormatPainterButton::Armed).pressed);
        assert!(row(FormatPainterButton::Locked).pressed);
        assert!(row(FormatPainterButton::Disabled).disabled);
        assert!(!row(FormatPainterButton::Off).disabled);
        assert_ne!(
            row(FormatPainterButton::Locked).label,
            row(FormatPainterButton::Off).label
        );
    }

    // (text, action name) of each row in order; `None` for the separator.
    fn entries(rotation: Rotation) -> Vec<Option<(String, &'static str)>> {
        orientation_entries(rotation)
            .into_iter()
            .map(|entry| match entry {
                OrientationEntry::Row(text, action) => Some((text, action.name())),
                OrientationEntry::Separator => None,
            })
            .collect()
    }

    #[test]
    fn the_orientation_menu_lists_the_five_rotations_then_format_alignment() {
        let actions: Vec<Option<&str>> = entries(Rotation::Off)
            .into_iter()
            .map(|entry| entry.map(|(_, name)| name))
            .collect();
        assert_eq!(
            actions,
            [
                Some(RotateCCW.name()),
                Some(RotateCW.name()),
                Some(RotateVerticalText.name()),
                Some(RotateUp.name()),
                Some(RotateDown.name()),
                None,
                Some(FormatCellsAlignment.name()),
            ]
        );
    }

    #[test]
    fn the_orientation_menu_checks_only_the_current_rotation() {
        let checked = |rotation| -> Vec<usize> {
            entries(rotation)
                .into_iter()
                .enumerate()
                .filter(|(_, entry)| {
                    entry
                        .as_ref()
                        .is_some_and(|(text, _)| text.starts_with("✓ "))
                })
                .map(|(index, _)| index)
                .collect()
        };
        assert_eq!(checked(Rotation::Off), Vec::<usize>::new());
        assert_eq!(checked(Rotation::Degrees(45)), [0]);
        assert_eq!(checked(Rotation::Degrees(-45)), [1]);
        assert_eq!(checked(Rotation::Stacked), [2]);
        assert_eq!(checked(Rotation::Degrees(90)), [3]);
        assert_eq!(checked(Rotation::Degrees(-90)), [4]);
        assert_eq!(checked(Rotation::Degrees(30)), Vec::<usize>::new());
    }

    #[test]
    fn the_dialog_row_keeps_its_text_whatever_the_rotation() {
        let last = entries(Rotation::Stacked).pop().flatten().unwrap();
        assert_eq!(last.0, "Format Cell Alignment…");
    }
}

use gpui_kit::component::menu::PopupMenu;
use gpui_kit::*;
use zenkai_grid::{DeleteForward, MenuTarget};
use zenkai_i18n::t;

use crate::actions;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteEntry {
    #[default]
    None,
    New,
    Edit,
    ShowComment,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoteMenu {
    pub entry: NoteEntry,
    pub delete: bool,
}

pub enum Entry {
    Item(&'static str, Box<dyn Action>),
    Separator,
}

fn item(label: &'static str, action: impl Action) -> Entry {
    Entry::Item(label, Box::new(action))
}

// Excel's context menu, trimmed to what Zenkai supports. A right click on a row or column
// header shows only the insert and delete of its own line and the size and visibility
// commands of the lines. The error rows come after the paste group whenever the tag
// would show: the active cell is flagged or a flagged cell is visible in the selection.
pub fn entries(target: MenuTarget, show_errors: bool, notes: NoteMenu) -> Vec<Entry> {
    let rows = target != MenuTarget::ColumnHeader;
    let columns = target != MenuTarget::RowHeader;
    let mut entries = vec![
        item(t!("menu.cut"), actions::Cut),
        item(t!("menu.copy"), actions::Copy),
        item(t!("menu.paste"), actions::Paste),
        item(t!("menu.paste_values"), actions::PasteValues),
        item(t!("menu.paste_special"), actions::PasteSpecial),
        Entry::Separator,
    ];
    if show_errors {
        entries.extend([
            item(t!("menu.convert_to_number"), actions::ConvertToNumber),
            item(t!("menu.ignore_error"), actions::IgnoreError),
            Entry::Separator,
        ]);
    }
    if rows {
        entries.push(item(t!("menu.insert_rows"), actions::InsertRows));
    }
    if columns {
        entries.push(item(t!("menu.insert_columns"), actions::InsertColumns));
    }
    if rows {
        entries.push(item(t!("menu.delete_rows"), actions::DeleteRows));
    }
    if columns {
        entries.push(item(t!("menu.delete_columns"), actions::DeleteColumns));
    }
    entries.extend([
        Entry::Separator,
        item(t!("menu.clear_contents"), DeleteForward),
        item(t!("menu.clear_formats"), actions::ClearFormats),
        item(t!("menu.clear_all"), actions::ClearAll),
        Entry::Separator,
    ]);
    match target {
        MenuTarget::Cells => {}
        MenuTarget::RowHeader => entries.extend([
            item(t!("menu.format_cells"), actions::FormatCells),
            item(t!("menu.row_height"), actions::RowHeight),
            item(t!("menu.autofit_row_height"), actions::AutoFitRowHeight),
            item(t!("menu.hide_rows"), actions::HideRows),
            item(t!("menu.unhide_rows"), actions::UnhideRows),
            Entry::Separator,
        ]),
        MenuTarget::ColumnHeader => entries.extend([
            item(t!("menu.format_cells"), actions::FormatCells),
            item(t!("menu.column_width"), actions::ColumnWidth),
            item(t!("menu.autofit_column_width"), actions::AutoFitColumnWidth),
            item(t!("menu.hide_columns"), actions::HideColumns),
            item(t!("menu.unhide_columns"), actions::UnhideColumns),
            Entry::Separator,
        ]),
    }
    entries.extend([
        item(t!("menu.sort_ascending"), actions::SortAscending),
        item(t!("menu.sort_descending"), actions::SortDescending),
        Entry::Separator,
    ]);
    if target == MenuTarget::Cells {
        if notes.entry != NoteEntry::None || notes.delete {
            match notes.entry {
                NoteEntry::New => entries.push(item(t!("menu.new_note"), actions::EditNote)),
                NoteEntry::Edit => entries.push(item(t!("menu.edit_note"), actions::EditNote)),
                NoteEntry::ShowComment => {
                    entries.push(item(t!("menu.show_comment"), actions::EditNote))
                }
                NoteEntry::None => {}
            }
            if notes.delete {
                entries.push(item(t!("menu.delete_note"), actions::DeleteNote));
            }
            entries.push(Entry::Separator);
        }
        entries.extend([
            item(t!("menu.format_cells"), actions::FormatCells),
            Entry::Separator,
        ]);
    }
    entries.extend([
        item(t!("menu.remove_duplicates"), actions::RemoveDuplicates),
        item(t!("menu.text_to_columns"), actions::TextToColumns),
        Entry::Separator,
        item(t!("menu.generate_data"), actions::GenerateData),
        Entry::Separator,
        item(t!("menu.insert_chart"), actions::InsertChart),
    ]);
    entries
}

// Actions go to the grid so they act on the selection the right click just set.
// The cell menu is taller than a short window, so every grid menu scrolls instead of
// running past its bottom edge; a menu that fits is not scrolled.
pub fn build(
    menu: PopupMenu,
    grid_focus: FocusHandle,
    target: MenuTarget,
    show_errors: bool,
    notes: NoteMenu,
    window: &Window,
) -> PopupMenu {
    entries(target, show_errors, notes)
        .into_iter()
        .fold(menu.action_context(grid_focus), |menu, entry| match entry {
            Entry::Item(label, action) => menu.menu(label, action),
            Entry::Separator => menu.separator(),
        })
        .scrollable(true)
        .max_h(window.viewport_size().height - px(16.0))
}

#[cfg(test)]
mod tests {
    use zenkai_grid::MenuTarget;

    use super::{Entry, NoteEntry, NoteMenu, entries};

    fn labels(target: MenuTarget) -> Vec<&'static str> {
        labels_with(target, false, NoteMenu::default())
    }

    fn labels_with(target: MenuTarget, show_errors: bool, notes: NoteMenu) -> Vec<&'static str> {
        entries(target, show_errors, notes)
            .iter()
            .map(|entry| match entry {
                Entry::Item(label, _) => *label,
                Entry::Separator => "-",
            })
            .collect()
    }

    fn action_of(target: MenuTarget, label: &str) -> String {
        entries(
            target,
            true,
            NoteMenu {
                entry: NoteEntry::Edit,
                delete: true,
            },
        )
        .into_iter()
        .find_map(|entry| match entry {
            Entry::Item(found, action) if found == label => Some(action.name().to_string()),
            _ => None,
        })
        .unwrap()
    }

    #[test]
    fn the_cell_menu_is_the_one_it_was() {
        assert_eq!(
            labels(MenuTarget::Cells),
            [
                "Cut",
                "Copy",
                "Paste",
                "Paste values",
                "Paste special…",
                "-",
                "Insert rows above",
                "Insert columns to the left",
                "Delete rows",
                "Delete columns",
                "-",
                "Clear contents",
                "Clear formats",
                "Clear all",
                "-",
                "Sort A to Z",
                "Sort Z to A",
                "-",
                "Format cells…",
                "-",
                "Remove duplicates…",
                "Text to columns…",
                "-",
                "Generate data…",
                "-",
                "Insert chart",
            ]
        );
    }

    #[test]
    fn the_column_header_menu_adds_width_and_visibility_between_clear_and_sort() {
        let labels = labels(MenuTarget::ColumnHeader);
        assert_eq!(
            labels[9..21],
            [
                "Clear contents",
                "Clear formats",
                "Clear all",
                "-",
                "Format cells…",
                "Column width…",
                "AutoFit column width",
                "Hide columns",
                "Unhide columns",
                "-",
                "Sort A to Z",
                "Sort Z to A",
            ]
        );
        assert!(labels.contains(&"Insert columns to the left"));
        assert!(labels.contains(&"Delete columns"));
        assert!(!labels.contains(&"Insert rows above"));
        assert!(!labels.contains(&"Delete rows"));
        assert!(!labels.contains(&"Row height…"));
    }

    #[test]
    fn the_row_header_menu_adds_height_and_visibility_between_clear_and_sort() {
        let labels = labels(MenuTarget::RowHeader);
        assert_eq!(
            labels[9..21],
            [
                "Clear contents",
                "Clear formats",
                "Clear all",
                "-",
                "Format cells…",
                "Row height…",
                "AutoFit row height",
                "Hide rows",
                "Unhide rows",
                "-",
                "Sort A to Z",
                "Sort Z to A",
            ]
        );
        assert!(labels.contains(&"Insert rows above"));
        assert!(labels.contains(&"Delete rows"));
        assert!(!labels.contains(&"Insert columns to the left"));
        assert!(!labels.contains(&"Delete columns"));
        assert!(!labels.contains(&"Column width…"));
    }

    #[test]
    fn remove_duplicates_follows_the_sort_entries_in_every_menu_and_runs_its_action() {
        for target in [
            MenuTarget::Cells,
            MenuTarget::RowHeader,
            MenuTarget::ColumnHeader,
        ] {
            let labels = labels(target);
            let at = labels
                .iter()
                .position(|label| *label == "Remove duplicates…")
                .unwrap();
            assert_eq!(
                labels[at - 1..at + 6],
                [
                    "-",
                    "Remove duplicates…",
                    "Text to columns…",
                    "-",
                    "Generate data…",
                    "-",
                    "Insert chart"
                ]
            );
            assert_eq!(
                action_of(target, "Remove duplicates…"),
                "zenkai::RemoveDuplicates"
            );
            assert_eq!(
                action_of(target, "Text to columns…"),
                "zenkai::TextToColumns"
            );
        }
    }

    #[test]
    fn error_rows_follow_the_paste_group_when_the_tag_shows() {
        for target in [
            MenuTarget::Cells,
            MenuTarget::RowHeader,
            MenuTarget::ColumnHeader,
        ] {
            let plain = labels_with(target, false, NoteMenu::default());
            assert!(!plain.contains(&"Convert to number"));
            assert!(!plain.contains(&"Ignore error"));
            let shown = labels_with(target, true, NoteMenu::default());
            let at = shown
                .iter()
                .position(|label| *label == "Convert to number")
                .unwrap();
            assert_eq!(
                shown[at - 2..at + 3],
                [
                    "Paste special…",
                    "-",
                    "Convert to number",
                    "Ignore error",
                    "-"
                ]
            );
            assert_eq!(
                action_of(target, "Convert to number"),
                "zenkai::ConvertToNumber"
            );
            assert_eq!(action_of(target, "Ignore error"), "zenkai::IgnoreError");
        }
    }

    #[test]
    fn format_cells_has_its_own_group_after_sort_in_the_cell_menu() {
        let labels = labels(MenuTarget::Cells);
        let at = labels
            .iter()
            .position(|label| *label == "Format cells…")
            .unwrap();
        assert_eq!(
            labels[at - 2..at + 3],
            [
                "Sort Z to A",
                "-",
                "Format cells…",
                "-",
                "Remove duplicates…"
            ]
        );
        assert_eq!(
            action_of(MenuTarget::Cells, "Format cells…"),
            "zenkai::FormatCells"
        );
    }

    #[test]
    fn every_menu_lists_format_cells_once() {
        for target in [
            MenuTarget::Cells,
            MenuTarget::RowHeader,
            MenuTarget::ColumnHeader,
        ] {
            for error_items in [false, true] {
                let labels = labels_with(target, error_items, NoteMenu::default());
                let count = labels
                    .iter()
                    .filter(|label| **label == "Format cells…")
                    .count();
                assert_eq!(count, 1, "{target:?}");
            }
        }
    }

    #[test]
    fn note_rows_sit_in_their_own_group_between_sort_and_format_cells_only_in_the_cell_menu() {
        let delete_only = NoteMenu {
            entry: NoteEntry::None,
            delete: true,
        };
        let cell = labels_with(MenuTarget::Cells, false, delete_only);
        let at = cell
            .iter()
            .position(|label| *label == "Delete note")
            .unwrap();
        assert_eq!(
            cell[at - 2..at + 3],
            ["Sort Z to A", "-", "Delete note", "-", "Format cells…"]
        );
        assert_eq!(
            action_of(MenuTarget::Cells, "Delete note"),
            "zenkai::DeleteNote"
        );

        let new_only = NoteMenu {
            entry: NoteEntry::New,
            delete: false,
        };
        let cell = labels_with(MenuTarget::Cells, false, new_only);
        let at = cell.iter().position(|label| *label == "New note").unwrap();
        assert_eq!(
            cell[at - 2..at + 3],
            ["Sort Z to A", "-", "New note", "-", "Format cells…"]
        );
        assert!(!cell.contains(&"Edit note"));
        let new_action = entries(MenuTarget::Cells, false, new_only)
            .into_iter()
            .find_map(|entry| match entry {
                Entry::Item("New note", action) => Some(action.name().to_string()),
                _ => None,
            })
            .unwrap();
        assert_eq!(new_action, "zenkai::EditNote");

        let both = NoteMenu {
            entry: NoteEntry::Edit,
            delete: true,
        };
        let cell = labels_with(MenuTarget::Cells, false, both);
        let at = cell.iter().position(|label| *label == "Edit note").unwrap();
        assert_eq!(
            cell[at - 2..at + 4],
            [
                "Sort Z to A",
                "-",
                "Edit note",
                "Delete note",
                "-",
                "Format cells…"
            ]
        );
        assert!(!cell.contains(&"New note"));
        assert_eq!(
            action_of(MenuTarget::Cells, "Edit note"),
            "zenkai::EditNote"
        );

        let show_comment = NoteMenu {
            entry: NoteEntry::ShowComment,
            delete: false,
        };
        let cell = labels_with(MenuTarget::Cells, false, show_comment);
        let at = cell
            .iter()
            .position(|label| *label == "Show comment")
            .unwrap();
        assert_eq!(
            cell[at - 2..at + 3],
            ["Sort Z to A", "-", "Show comment", "-", "Format cells…"]
        );
        let show_action = entries(MenuTarget::Cells, false, show_comment)
            .into_iter()
            .find_map(|entry| match entry {
                Entry::Item("Show comment", action) => Some(action.name().to_string()),
                _ => None,
            })
            .unwrap();
        assert_eq!(show_action, "zenkai::EditNote");

        for target in [MenuTarget::RowHeader, MenuTarget::ColumnHeader] {
            for notes in [new_only, both, show_comment] {
                let labels = labels_with(target, false, notes);
                assert!(!labels.contains(&"New note"));
                assert!(!labels.contains(&"Edit note"));
                assert!(!labels.contains(&"Show comment"));
                assert!(!labels.contains(&"Delete note"));
            }
        }
    }

    #[test]
    fn format_cells_comes_first_in_the_header_size_and_visibility_groups() {
        for target in [MenuTarget::RowHeader, MenuTarget::ColumnHeader] {
            let labels = labels(target);
            let at = labels
                .iter()
                .position(|label| *label == "Format cells…")
                .unwrap();
            assert_eq!(labels[at - 1], "-");
            assert_eq!(action_of(target, "Format cells…"), "zenkai::FormatCells");
        }
        let row = labels(MenuTarget::RowHeader);
        let at = row
            .iter()
            .position(|label| *label == "Format cells…")
            .unwrap();
        assert_eq!(row[at + 1], "Row height…");
        let column = labels(MenuTarget::ColumnHeader);
        let at = column
            .iter()
            .position(|label| *label == "Format cells…")
            .unwrap();
        assert_eq!(column[at + 1], "Column width…");
    }

    #[test]
    fn paste_special_follows_paste_values_in_every_menu_and_runs_its_action() {
        for target in [
            MenuTarget::Cells,
            MenuTarget::RowHeader,
            MenuTarget::ColumnHeader,
        ] {
            let labels = labels(target);
            let at = labels
                .iter()
                .position(|label| *label == "Paste special…")
                .unwrap();
            assert_eq!(labels[at - 1], "Paste values");
            assert_eq!(labels[at + 1], "-");
            assert_eq!(action_of(target, "Paste special…"), "zenkai::PasteSpecial");
        }
    }

    #[test]
    fn the_header_entries_run_the_size_and_visibility_actions() {
        assert_eq!(
            action_of(MenuTarget::RowHeader, "Row height…"),
            "zenkai::RowHeight"
        );
        assert_eq!(
            action_of(MenuTarget::RowHeader, "AutoFit row height"),
            "zenkai::AutoFitRowHeight"
        );
        assert_eq!(
            action_of(MenuTarget::RowHeader, "Hide rows"),
            "zenkai::HideRows"
        );
        assert_eq!(
            action_of(MenuTarget::RowHeader, "Unhide rows"),
            "zenkai::UnhideRows"
        );
        assert_eq!(
            action_of(MenuTarget::ColumnHeader, "Column width…"),
            "zenkai::ColumnWidth"
        );
        assert_eq!(
            action_of(MenuTarget::ColumnHeader, "AutoFit column width"),
            "zenkai::AutoFitColumnWidth"
        );
        assert_eq!(
            action_of(MenuTarget::ColumnHeader, "Hide columns"),
            "zenkai::HideColumns"
        );
        assert_eq!(
            action_of(MenuTarget::ColumnHeader, "Unhide columns"),
            "zenkai::UnhideColumns"
        );
    }
}

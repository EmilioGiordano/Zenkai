use gpui_kit::SharedString;
use zenkai_engine::{Engine, EngineError, Workbook};
use zenkai_i18n::t;
use zenkai_types::{Rgb, SheetId, SheetInfo, SheetVisibility};

pub(crate) use zenkai_engine::SheetChangeCause as Cause;

use crate::tab_colors::{self, Swatch};

const MAX_ORIGINS: usize = 32;

// What an Unhide did: the sheets it showed and the sheet that was active before it, which
// undoing it goes back to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnhideOrigin {
    pub(crate) sheets: Vec<SheetId>,
    pub(crate) active_before: SheetId,
}

pub(crate) fn remember(origins: &mut Vec<UnhideOrigin>, origin: UnhideOrigin) {
    origins.push(origin);
    if origins.len() > MAX_ORIGINS {
        origins.remove(0);
    }
}

// The sheets the tab strip lists: the visible ones. A file with none is shown through its
// first hidden sheet, or its first sheet when every one is very hidden; nothing is edited.
pub(crate) fn shown(sheets: &[SheetInfo]) -> Vec<SheetId> {
    let visible: Vec<SheetId> = sheets
        .iter()
        .filter(|sheet| sheet.visibility == SheetVisibility::Visible)
        .map(|sheet| sheet.id)
        .collect();
    if !visible.is_empty() {
        return visible;
    }
    sheets
        .iter()
        .find(|sheet| sheet.visibility == SheetVisibility::Hidden)
        .or(sheets.first())
        .map(|sheet| vec![sheet.id])
        .unwrap_or_default()
}

pub(crate) fn first_shown(sheets: &[SheetInfo]) -> SheetId {
    shown(sheets).first().copied().unwrap_or(SheetId(0))
}

// The name of the hidden sheet the strip was showing because nothing was visible, when a
// change leaves it out of the strip while the sheet itself is still there.
pub(crate) fn hidden_sheet_left(
    before: &[StripTab],
    sheets: &[SheetInfo],
    after: &[StripTab],
) -> Option<String> {
    let tab = before.iter().find(|tab| tab.tooltip.is_some())?;
    let name: &str = tab.label.as_ref();
    let still_there = sheets
        .get(tab.id.0 as usize)
        .is_some_and(|sheet| sheet.name == name);
    (still_there && !after.iter().any(|shown| shown.id == tab.id)).then(|| name.to_string())
}

pub(crate) fn nothing_visible(sheets: &[SheetInfo]) -> bool {
    !sheets
        .iter()
        .any(|sheet| sheet.visibility == SheetVisibility::Visible)
}

// What the strip draws for one sheet, kept ready so a frame builds none of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StripTab {
    pub(crate) id: SheetId,
    pub(crate) label: SharedString,
    pub(crate) description: SharedString,
    // Set for a sheet the strip shows while it is not visible: its label is italic and the
    // tooltip says so.
    pub(crate) tooltip: Option<SharedString>,
    pub(crate) color: Option<Rgb>,
}

// Sheet ids are positions, so the sheet of an id is at that index.
pub(crate) fn strip(sheets: &[SheetInfo]) -> Vec<StripTab> {
    shown(sheets)
        .into_iter()
        .filter_map(|id| sheets.get(id.0 as usize))
        .map(|sheet| {
            let hidden = sheet.visibility != SheetVisibility::Visible;
            let name = if hidden {
                format!("{} {}", sheet.name, t!("sheet.hidden_mark"))
            } else {
                sheet.name.clone()
            };
            let description = match sheet.color {
                Some(color) => t!(
                    "sheet.tab_color_aria",
                    name = name,
                    color = Swatch::of(color).map_or_else(|| tab_colors::hex(color), Swatch::name)
                ),
                None => name.clone(),
            };
            StripTab {
                id: sheet.id,
                label: sheet.name.clone().into(),
                description: description.into(),
                tooltip: hidden.then(|| name.into()),
                color: sheet.color,
            }
        })
        .collect()
}

pub(crate) fn visible_count(sheets: &[SheetInfo]) -> usize {
    sheets
        .iter()
        .filter(|sheet| sheet.visibility == SheetVisibility::Visible)
        .count()
}

fn is_visible(sheets: &[SheetInfo], id: SheetId) -> bool {
    sheets
        .iter()
        .any(|sheet| sheet.id == id && sheet.visibility == SheetVisibility::Visible)
}

// The sheet is visible and no other one is, so hiding or deleting it would leave none.
pub(crate) fn only_visible(sheets: &[SheetInfo], id: SheetId) -> bool {
    visible_count(sheets) == 1 && is_visible(sheets, id)
}

pub(crate) fn can_hide(sheets: &[SheetInfo], id: SheetId) -> bool {
    can_hide_with(visible_count(sheets), sheets, id)
}

pub(crate) fn can_hide_with(visible: usize, sheets: &[SheetInfo], id: SheetId) -> bool {
    visible > 1 && is_visible(sheets, id)
}

pub(crate) fn sheet_hidden_notice(sheets: &[SheetInfo], sheet: SheetId) -> Option<String> {
    let name = sheets.iter().find(|info| info.id == sheet)?.name.as_str();
    Some(t!("notice.sheet_hidden", name = name))
}

// Resolves the target by name inside the queued edit so an in-flight delete or reorder
// cannot color a different sheet that took over the old position; refuses if the name is gone.
pub(crate) fn set_color_by_name(
    wb: &mut Workbook,
    sheet: SheetId,
    name: &str,
    color: Option<Rgb>,
) -> Result<(), EngineError> {
    let sheets = wb.sheets();
    let target = sheets
        .get(sheet.0 as usize)
        .filter(|info| info.name == name)
        .or_else(|| sheets.iter().find(|info| info.name == name))
        .map(|info| info.id);
    match target {
        Some(id) => wb.set_sheet_color(id, color),
        None => Err(EngineError::Rejected(t!("notice.sheet_gone").to_string())),
    }
}

// Resolves each chosen hidden sheet by name inside the queued edit and skips any whose
// name is gone or that is no longer hidden; refuses when none remain and a target is gone.
pub(crate) fn unhide_by_name(
    wb: &mut Workbook,
    targets: &[(SheetId, String)],
) -> Result<(), EngineError> {
    let sheets = wb.sheets();
    let mut resolved = Vec::new();
    let mut missing = false;
    for (id, name) in targets {
        let found = sheets
            .get(id.0 as usize)
            .filter(|info| info.name == *name)
            .or_else(|| sheets.iter().find(|info| info.name == *name));
        match found {
            Some(info) if info.visibility == SheetVisibility::Hidden => resolved.push(info.id),
            Some(_) => {}
            None => missing = true,
        }
    }
    if resolved.is_empty() {
        return if missing {
            Err(EngineError::Rejected(t!("notice.sheet_gone").to_string()))
        } else {
            Ok(())
        };
    }
    wb.unhide_sheets(&resolved)
}

// Very hidden sheets never count: Excel only lists them through macros.
pub(crate) fn hidden(sheets: &[SheetInfo]) -> Vec<SheetId> {
    sheets
        .iter()
        .filter(|sheet| sheet.visibility == SheetVisibility::Hidden)
        .map(|sheet| sheet.id)
        .collect()
}

// The next sheet of the strip after `from`, or the one before it.
pub(crate) fn neighbour(shown: &[SheetId], from: SheetId, forward: bool) -> Option<SheetId> {
    if forward {
        shown.iter().copied().find(|sheet| *sheet > from)
    } else {
        shown.iter().copied().rev().find(|sheet| *sheet < from)
    }
}

// `from` itself when the strip lists it, else the sheet to its right, else the nearest on
// its left.
pub(crate) fn nearest(shown: &[SheetId], from: SheetId) -> Option<SheetId> {
    if shown.contains(&from) {
        return Some(from);
    }
    neighbour(shown, from, true).or_else(|| neighbour(shown, from, false))
}

// Where the sheet goes when moved past its nearest neighbour in the strip, stepping over
// the hidden sheets between them.
pub(crate) fn move_target(sheets: &[SheetInfo], from: SheetId, left: bool) -> Option<u32> {
    neighbour(&shown(sheets), from, !left).map(|sheet| sheet.0)
}

// Where the moved sheet lands for a row of the Before-sheet list: before the sheet of
// that row, or at the end for the last row. The sheet's own row and the one just after
// it change nothing, so they are no edit; a hidden sheet after the last listed one keeps
// its place. The index is in the full sheet order, past any hidden sheets in between.
pub(crate) fn move_slot(
    listed: &[SheetId],
    from: SheetId,
    sheets: usize,
    row: usize,
) -> Option<u32> {
    let own = listed.iter().position(|id| *id == from)?;
    if row == own || row == own + 1 {
        return None;
    }
    if row >= listed.len() {
        return Some(u32::try_from(sheets.saturating_sub(1)).unwrap_or(0));
    }
    let target = listed[row].0;
    Some(if from.0 < target { target - 1 } else { target })
}

// Where the copy lands: before the sheet of that row, or at the end for the last row.
// A copy is always an edit, even on the sheet's own row, where it lands right after the
// source as Duplicate places it and only moves when another slot was chosen.
pub(crate) fn copy_slot(listed: &[SheetId], sheets: usize, row: usize) -> u32 {
    if row >= listed.len() {
        u32::try_from(sheets).unwrap_or(0)
    } else {
        listed[row].0
    }
}

fn same_layout(before: &[SheetInfo], after: &[SheetInfo]) -> bool {
    before.len() == after.len()
        && before
            .iter()
            .zip(after)
            .all(|(was, is)| was.name == is.name)
}

fn changed(
    before: &[SheetInfo],
    after: &[SheetInfo],
    wanted: impl Fn(SheetVisibility, SheetVisibility) -> bool,
) -> Vec<SheetId> {
    before
        .iter()
        .zip(after)
        .filter(|(was, is)| wanted(was.visibility, is.visibility))
        .map(|(_, is)| is.id)
        .collect()
}

// The sheet to show once the workbook changed from `before` to `after`. Sheets that came
// back make the leftmost of them active (Unhide, undoing a Hide); an active sheet that went
// away makes the next one to its right active, else the nearest on its left, except that
// undoing an Unhide returns to the sheet that was active before it.
pub(crate) fn settled_active(
    before: &[SheetInfo],
    after: &[SheetInfo],
    active: SheetId,
    cause: Cause,
    origins: &[UnhideOrigin],
) -> SheetId {
    let now = shown(after);
    if same_layout(before, after) {
        let shown_again = changed(before, after, |was, is| {
            was != SheetVisibility::Visible && is == SheetVisibility::Visible
        });
        let gone = changed(before, after, |was, is| {
            was == SheetVisibility::Visible && is != SheetVisibility::Visible
        });
        if gone.is_empty()
            && let Some(first) = shown_again.first()
        {
            return *first;
        }
        if cause == Cause::Undo
            && !gone.is_empty()
            && !now.contains(&active)
            && let Some(origin) = origins.iter().rev().find(|origin| origin.sheets == gone)
            && now.contains(&origin.active_before)
        {
            return origin.active_before;
        }
    }
    nearest(&now, active).unwrap_or(active)
}

#[cfg(test)]
mod tests {
    use zenkai_engine::{Engine, Workbook};
    use zenkai_types::{Rgb, SheetId, SheetInfo, SheetVisibility};

    use super::{
        Cause, UnhideOrigin, can_hide, copy_slot, first_shown, hidden, hidden_sheet_left,
        move_slot, move_target, neighbour, nothing_visible, only_visible, remember,
        set_color_by_name, settled_active, sheet_hidden_notice, shown, strip, unhide_by_name,
    };

    const V: SheetVisibility = SheetVisibility::Visible;
    const H: SheetVisibility = SheetVisibility::Hidden;
    const VH: SheetVisibility = SheetVisibility::VeryHidden;

    fn book(sheets: &[(&str, SheetVisibility)]) -> Vec<SheetInfo> {
        sheets
            .iter()
            .enumerate()
            .map(|(index, (name, visibility))| SheetInfo {
                id: SheetId(u32::try_from(index).unwrap()),
                name: (*name).to_string(),
                visibility: *visibility,
                color: None,
            })
            .collect()
    }

    fn ids(sheets: &[u32]) -> Vec<SheetId> {
        sheets.iter().copied().map(SheetId).collect()
    }

    #[test]
    fn the_strip_lists_the_visible_sheets_in_order() {
        let sheets = book(&[("A", V), ("B", H), ("C", V), ("D", VH)]);
        assert_eq!(shown(&sheets), ids(&[0, 2]));
        assert_eq!(hidden(&sheets), ids(&[1]));
        assert!(can_hide(&sheets, SheetId(0)));
        assert!(!can_hide(&sheets, SheetId(1)));
        assert!(!nothing_visible(&sheets));
    }

    #[test]
    fn a_file_with_nothing_visible_shows_its_first_hidden_sheet() {
        let sheets = book(&[("A", VH), ("B", H), ("C", H)]);
        assert_eq!(shown(&sheets), ids(&[1]));
        assert_eq!(first_shown(&sheets), SheetId(1));
        assert!(nothing_visible(&sheets));
        assert!(!can_hide(&sheets, SheetId(1)));
        let tabs = strip(&sheets);
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].label.as_ref(), "B");
        assert_eq!(tabs[0].description.as_ref(), "B (hidden)");
        assert_eq!(
            tabs[0].tooltip.as_ref().map(|text| text.as_ref()),
            Some("B (hidden)")
        );
        assert_eq!(hidden(&sheets), ids(&[1, 2]));
    }

    #[test]
    fn a_file_with_only_very_hidden_sheets_shows_its_first_sheet() {
        let sheets = book(&[("A", VH), ("B", VH)]);
        assert_eq!(shown(&sheets), ids(&[0]));
        assert!(hidden(&sheets).is_empty());
        assert_eq!(
            strip(&sheets)[0].tooltip.as_ref().map(|text| text.as_ref()),
            Some("A (hidden)")
        );
    }

    #[test]
    fn one_visible_sheet_cannot_be_hidden() {
        assert!(!can_hide(&book(&[("A", V), ("B", H)]), SheetId(0)));
        assert!(can_hide(&book(&[("A", V), ("B", V)]), SheetId(0)));
    }

    #[test]
    fn only_the_one_visible_sheet_is_the_only_visible() {
        let sheets = book(&[("A", H), ("B", V), ("C", VH)]);
        assert!(only_visible(&sheets, SheetId(1)));
        assert!(!only_visible(&sheets, SheetId(0)));
        assert!(!only_visible(&book(&[("A", V), ("B", V)]), SheetId(0)));
    }

    #[test]
    fn the_shown_hidden_sheet_is_named_when_a_visible_sheet_pushes_it_out() {
        let before = book(&[("Shown", H), ("Other", H)]);
        let after = book(&[("Shown", H), ("Other", V)]);
        assert_eq!(
            hidden_sheet_left(&strip(&before), &after, &strip(&after)),
            Some("Shown".to_string())
        );
        assert_eq!(
            hidden_sheet_left(&strip(&after), &after, &strip(&after)),
            None
        );
        let deleted = book(&[("Other", V)]);
        assert_eq!(
            hidden_sheet_left(&strip(&before), &deleted, &strip(&deleted)),
            None
        );
        assert_eq!(
            hidden_sheet_left(&strip(&before), &before, &strip(&before)),
            None
        );
    }

    #[test]
    fn a_colored_tab_is_described_by_its_color_name_or_its_hex() {
        let mut sheets = book(&[("A", V), ("B", V), ("C", V)]);
        sheets[0].color = Some(Rgb(0xFFC000));
        sheets[1].color = Some(Rgb(0x123456));
        let tabs = strip(&sheets);
        assert_eq!(tabs[0].description.as_ref(), "A, tab color Gold, Accent 4");
        assert_eq!(tabs[1].description.as_ref(), "B, tab color #123456");
        assert_eq!(tabs[2].description.as_ref(), "C");
        assert_eq!(tabs[0].tooltip, None);
        assert_eq!(tabs[0].color, Some(Rgb(0xFFC000)));
    }

    #[test]
    fn next_and_previous_skip_hidden_sheets_and_stop_at_the_ends() {
        let sheets = book(&[("A", V), ("B", H), ("C", V), ("D", V)]);
        let strip = shown(&sheets);
        assert_eq!(neighbour(&strip, SheetId(0), true), Some(SheetId(2)));
        assert_eq!(neighbour(&strip, SheetId(2), false), Some(SheetId(0)));
        assert_eq!(neighbour(&strip, SheetId(3), true), None);
        assert_eq!(neighbour(&strip, SheetId(0), false), None);
    }

    #[test]
    fn a_sheet_moves_past_its_nearest_visible_neighbour() {
        let sheets = book(&[("Summary", V), ("Inputs", H), ("Q1", V), ("Q2", V)]);
        assert_eq!(move_target(&sheets, SheetId(2), true), Some(0));
        assert_eq!(move_target(&sheets, SheetId(0), false), Some(2));
        assert_eq!(move_target(&sheets, SheetId(0), true), None);
        assert_eq!(move_target(&sheets, SheetId(3), false), None);
    }

    #[test]
    fn a_move_to_its_own_slot_or_the_one_just_after_is_no_edit() {
        let listed = ids(&[0, 2, 3]);
        assert_eq!(move_slot(&listed, SheetId(2), 4, 1), None);
        assert_eq!(move_slot(&listed, SheetId(2), 4, 2), None);
        assert_eq!(move_slot(&listed, SheetId(0), 4, 0), None);
        assert_eq!(move_slot(&listed, SheetId(0), 4, 1), None);
        assert_eq!(move_slot(&listed, SheetId(3), 4, 3), None);
        assert_eq!(move_slot(&listed, SheetId(9), 4, 0), None);
    }

    #[test]
    fn a_move_lands_before_the_chosen_sheet_stepping_over_hidden_ones() {
        let listed = ids(&[0, 2, 3]);
        assert_eq!(move_slot(&listed, SheetId(2), 4, 0), Some(0));
        assert_eq!(move_slot(&listed, SheetId(0), 4, 2), Some(2));
        assert_eq!(move_slot(&listed, SheetId(3), 4, 0), Some(0));
        assert_eq!(move_slot(&listed, SheetId(3), 4, 1), Some(2));
        assert_eq!(move_slot(&listed, SheetId(0), 4, 3), Some(3));
        assert_eq!(move_slot(&listed, SheetId(2), 4, 3), Some(3));
    }

    #[test]
    fn a_copy_lands_before_the_chosen_sheet_or_at_the_end() {
        let listed = ids(&[0, 2, 3]);
        assert_eq!(copy_slot(&listed, 4, 0), 0);
        assert_eq!(copy_slot(&listed, 4, 1), 2);
        assert_eq!(copy_slot(&listed, 4, 2), 3);
        assert_eq!(copy_slot(&listed, 4, 3), 4);
    }

    fn after_hiding(before: &[(&str, SheetVisibility)], hide: &[usize], active: u32) -> SheetId {
        let was = book(before);
        let mut now = before.to_vec();
        for index in hide {
            now[*index].1 = H;
        }
        settled_active(&was, &book(&now), SheetId(active), Cause::Command, &[])
    }

    #[test]
    fn hiding_activates_the_next_visible_sheet_to_the_right() {
        let sheets = [("Summary", V), ("Inputs", V), ("Q1", V), ("Q2", V)];
        assert_eq!(after_hiding(&sheets, &[2], 2), SheetId(3));
    }

    #[test]
    fn hiding_the_last_visible_sheet_activates_the_nearest_on_the_left() {
        let sheets = [("Summary", V), ("Inputs", V), ("Q1", V), ("Q2", V)];
        assert_eq!(after_hiding(&sheets, &[3], 3), SheetId(2));
        let with_hidden = [("A", V), ("B", H), ("C", V)];
        assert_eq!(after_hiding(&with_hidden, &[2], 2), SheetId(0));
    }

    #[test]
    fn hiding_skips_hidden_sheets_on_the_right() {
        let sheets = [("A", V), ("B", V), ("C", H), ("D", V)];
        assert_eq!(after_hiding(&sheets, &[1], 1), SheetId(3));
    }

    #[test]
    fn unhiding_activates_the_leftmost_sheet_that_came_back() {
        let before = book(&[("Summary", V), ("Lookups", H), ("Q1", V), ("Archive", H)]);
        let after = book(&[("Summary", V), ("Lookups", V), ("Q1", V), ("Archive", V)]);
        assert_eq!(
            settled_active(&before, &after, SheetId(0), Cause::Command, &[]),
            SheetId(1)
        );
        let one = book(&[("Summary", V), ("Lookups", H), ("Q1", V), ("Archive", V)]);
        assert_eq!(
            settled_active(&one, &after, SheetId(0), Cause::Command, &[]),
            SheetId(1)
        );
        let last = book(&[("Summary", V), ("Lookups", V), ("Q1", V), ("Archive", H)]);
        assert_eq!(
            settled_active(&before, &last, SheetId(0), Cause::Command, &[]),
            SheetId(1)
        );
        assert_eq!(
            settled_active(&last, &after, SheetId(0), Cause::Command, &[]),
            SheetId(3)
        );
    }

    #[test]
    fn undoing_a_hide_makes_the_restored_sheet_active_again() {
        let hidden_one = book(&[("Summary", V), ("Inputs", V), ("Q1", H), ("Q2", V)]);
        let restored = book(&[("Summary", V), ("Inputs", V), ("Q1", V), ("Q2", V)]);
        assert_eq!(
            settled_active(&hidden_one, &restored, SheetId(3), Cause::Undo, &[]),
            SheetId(2)
        );
    }

    #[test]
    fn undoing_an_unhide_returns_to_the_sheet_that_was_active_before() {
        let shown_all = book(&[("Summary", V), ("Inputs", V), ("Q1", V), ("Archive", V)]);
        let archive_hidden = book(&[("Summary", V), ("Inputs", V), ("Q1", V), ("Archive", H)]);
        let mut origins = Vec::new();
        remember(
            &mut origins,
            UnhideOrigin {
                sheets: ids(&[3]),
                active_before: SheetId(0),
            },
        );
        assert_eq!(
            settled_active(
                &shown_all,
                &archive_hidden,
                SheetId(3),
                Cause::Undo,
                &origins
            ),
            SheetId(0)
        );
    }

    #[test]
    fn hiding_again_a_sheet_that_was_unhidden_still_goes_to_the_right() {
        let shown_all = book(&[("A", V), ("B", V), ("C", V)]);
        let b_hidden = book(&[("A", V), ("B", H), ("C", V)]);
        let origins = [UnhideOrigin {
            sheets: ids(&[1]),
            active_before: SheetId(0),
        }];
        assert_eq!(
            settled_active(&shown_all, &b_hidden, SheetId(1), Cause::Command, &origins),
            SheetId(2)
        );
    }

    #[test]
    fn undoing_an_unhide_of_several_sheets_hides_them_all_and_goes_back() {
        let both = book(&[("A", V), ("B", V), ("C", V), ("D", V)]);
        let again = book(&[("A", V), ("B", H), ("C", H), ("D", V)]);
        let origins = [UnhideOrigin {
            sheets: ids(&[1, 2]),
            active_before: SheetId(3),
        }];
        assert_eq!(
            settled_active(&both, &again, SheetId(1), Cause::Undo, &origins),
            SheetId(3)
        );
    }

    #[test]
    fn a_shown_hidden_sheet_gives_way_to_a_sheet_that_is_unhidden() {
        let before = book(&[("Shown", H), ("Other", H)]);
        let after = book(&[("Shown", H), ("Other", V)]);
        assert_eq!(
            settled_active(&before, &after, SheetId(0), Cause::Command, &[]),
            SheetId(1)
        );
        assert_eq!(shown(&after), ids(&[1]));
    }

    #[test]
    fn the_active_sheet_stays_when_nothing_changes_for_it() {
        let sheets = book(&[("A", V), ("B", H), ("C", V)]);
        assert_eq!(
            settled_active(&sheets, &sheets, SheetId(2), Cause::Command, &[]),
            SheetId(2)
        );
    }

    #[test]
    fn a_deleted_active_sheet_falls_to_its_neighbour_in_the_strip() {
        let before = book(&[("A", V), ("B", V), ("C", H), ("D", V)]);
        let after = book(&[("A", V), ("B", V), ("D", V)]);
        assert_eq!(
            settled_active(&before, &after, SheetId(2), Cause::Command, &[]),
            SheetId(2)
        );
        let tail = book(&[("A", V), ("B", V)]);
        assert_eq!(
            settled_active(&after, &tail, SheetId(2), Cause::Command, &[]),
            SheetId(1)
        );
    }

    #[test]
    fn only_the_latest_origins_are_kept() {
        let mut origins = Vec::new();
        for index in 0..40 {
            remember(
                &mut origins,
                UnhideOrigin {
                    sheets: ids(&[index]),
                    active_before: SheetId(0),
                },
            );
        }
        assert_eq!(origins.len(), 32);
        assert_eq!(origins[0].sheets, ids(&[8]));
    }

    #[test]
    fn hidden_sheet_notice_names_the_sheet_and_skips_unknown_ids() {
        let sheets = book(&[("Summary", V), ("Lookups", H)]);
        let notice = sheet_hidden_notice(&sheets, SheetId(1)).unwrap();
        assert!(notice.contains("Lookups"), "{notice}");
        assert!(notice.contains("Unhide sheet"), "{notice}");
        assert_eq!(sheet_hidden_notice(&sheets, SheetId(99)), None);
    }

    #[test]
    fn set_color_by_name_follows_a_shifted_sheet_and_refuses_a_deleted_or_renamed_one() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.add_sheet().unwrap();
        wb.add_sheet().unwrap();
        let target_name = wb.sheets()[2].name.clone();
        // Deleting sheet 0 shifts what was sheet 2 to index 1.
        wb.delete_sheet(SheetId(0)).unwrap();
        let green = Rgb(0x00_B0_50);
        set_color_by_name(&mut wb, SheetId(2), &target_name, Some(green)).unwrap();
        assert_eq!(wb.sheets()[0].color, None);
        assert_eq!(wb.sheets()[1].color, Some(green));

        // After renaming, the old name matches nothing, touches no sheet, and reports it gone.
        wb.rename_sheet(SheetId(1), "Renamed").unwrap();
        let red = Rgb(0xFF_00_00);
        let error = set_color_by_name(&mut wb, SheetId(1), &target_name, Some(red)).unwrap_err();
        assert_eq!(error.to_string(), zenkai_i18n::t!("notice.sheet_gone"));
        assert_eq!(wb.sheets()[0].color, None);
        assert_eq!(wb.sheets()[1].color, Some(green));
    }

    #[test]
    fn unhide_by_name_follows_shifted_sheets_and_skips_missing_or_visible_ones() {
        let mut wb = Workbook::new_empty().unwrap();
        wb.add_sheet().unwrap();
        wb.add_sheet().unwrap();
        let s1 = wb.sheets()[1].name.clone();
        let s2 = wb.sheets()[2].name.clone();
        wb.hide_sheet(SheetId(2)).unwrap();
        // Moving sheet 2 to index 1 shifts it from its old positional id.
        wb.move_sheet(SheetId(2), 1).unwrap();
        unhide_by_name(
            &mut wb,
            &[
                (SheetId(2), s2.clone()),
                (SheetId(1), s1.clone()),
                (SheetId(0), "Gone".to_string()),
            ],
        )
        .unwrap();
        let after = wb.sheets();
        assert_eq!(after[1].name, s2);
        assert_eq!(after[1].visibility, SheetVisibility::Visible);

        // Asking only for a sheet that is already visible succeeds quietly.
        unhide_by_name(&mut wb, &[(SheetId(2), s1)]).unwrap();
        // Asking only for a deleted or renamed sheet reports it gone.
        let error = unhide_by_name(&mut wb, &[(SheetId(0), "Gone".to_string())]).unwrap_err();
        assert_eq!(error.to_string(), zenkai_i18n::t!("notice.sheet_gone"));
    }
}

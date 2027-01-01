use gpui_kit::*;
use zenkai_types::{CellPos, SheetId, WorkbookId};

use super::Workspace;
use super::fill_series::Session as FillSeriesSession;
use super::goal_seek::Session as GoalSeekSession;
use super::remove_duplicates::Duplicates;
use super::title_bar::BAR_HEIGHT;
use crate::actions::*;
use crate::document::Document;
use crate::interface_scale::rem_px;

macro_rules! refuse_while {
    ($root:expr, $cx:expr, $covered:ident; $($action:ty),+ $(,)?) => {{
        let mut root = $root;
        $(
            root = root.capture_action($cx.listener(|this, action: &$action, window, cx| {
                if this.$covered(action, window, cx) {
                    cx.stop_propagation();
                }
            }));
        )+
        root
    }};
}

// A command given while a note was open, until the note is written: it reads the cells, and a
// workbook that is writing gives none.
pub(super) struct HeldCommand {
    action: Box<dyn Action>,
    place: (WorkbookId, SheetId, CellPos),
}

impl Workspace {
    // Only what is on screen: a job that runs with no dialog leaves the sheet to the user.
    pub(super) fn a_dialog_covers_the_cells(&self) -> bool {
        self.csv_preview.is_some()
            || self.close_dialog.is_some()
            || self.space_panel.is_some()
            || self.format_dialog.is_some()
            || self.size_dialog.is_some()
            || self.unhide.is_some()
            || self.tab_color.is_some()
            || self.move_copy.is_some()
            || self.generate.is_some()
            || self.paste_special.is_some()
            || (self.paste_run.is_some() && !self.paste_special_running())
            || matches!(
                self.duplicates,
                Duplicates::Dialog(_) | Duplicates::Warning(_)
            )
            || self.condfmt_sheet_locked()
            || self.text_columns_open()
            || matches!(
                self.goal_seek,
                GoalSeekSession::Entry(_) | GoalSeekSession::Status(_)
            )
            || matches!(
                self.fill_series,
                FillSeriesSession::Entry(_) | FillSeriesSession::Warning(_)
            )
            || self.note_editor_has_dialog()
    }

    // Drawn under the dialogs, so a press beside one reaches nothing and leaves the focus where it
    // is. It ends at the title bar, whose palette opens over the dialogs.
    pub(super) fn render_dialog_cover(&self) -> Option<Div> {
        self.a_dialog_covers_the_cells().then(|| {
            div()
                .absolute()
                .top(rem_px(BAR_HEIGHT))
                .bottom_0()
                .left_0()
                .right_0()
                .occlude()
        })
    }

    fn the_cells_are_covered(
        &mut self,
        _: &dyn Action,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> bool {
        self.a_dialog_covers_the_cells()
    }

    fn the_cells_or_a_note_wait(
        &mut self,
        action: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.a_dialog_covers_the_cells() || self.a_note_waits(action, window, cx)
    }

    fn the_csv_preview_is_open(
        &mut self,
        _: &dyn Action,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> bool {
        self.csv_preview.is_some()
    }

    fn the_csv_preview_or_a_note_waits(
        &mut self,
        action: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.csv_preview.is_some() || self.a_note_waits(action, window, cx)
    }

    // An open note is written before a command acts on the cells under it, and a comment that is
    // being read gives way to the command.
    fn a_note_waits(
        &mut self,
        action: &dyn Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.close_keyboard_note_card(window, cx);
        if self.note_editor.is_none() {
            return false;
        }
        if !self.close_note_editor(window, cx) {
            return true;
        }
        if !self.documents.active().is_some_and(Document::has_pending) {
            return false;
        }
        self.held_command = self.command_place(cx).map(|place| HeldCommand {
            action: action.boxed_clone(),
            place,
        });
        true
    }

    fn command_place(&self, cx: &App) -> Option<(WorkbookId, SheetId, CellPos)> {
        let document = self.documents.active()?;
        let active = self.grid.read(cx).selection().active;
        Some((document.id, document.sheet, active))
    }

    // Not given when the user went to another cell meanwhile.
    pub(super) fn give_held_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.documents.active().is_some_and(Document::has_pending) {
            return;
        }
        if let Some(held) = self.held_command.take()
            && self.command_place(cx) == Some(held.place)
        {
            window.dispatch_action(held.action, cx);
        }
    }

    // A key the dialog does not use, and a command of the palette, would act on what is
    // behind it. The other dialogs belong to a sheet and leave its commands to the user;
    // the CSV preview has none.
    pub(super) fn keep_commands_in_the_dialog<E: InteractiveElement>(
        root: E,
        cx: &mut Context<Self>,
    ) -> E {
        let root = refuse_while!(
            root, cx, the_cells_are_covered;
            Undo, Redo, Copy, Cut, Paste, EditNote,
        );
        let root = refuse_while!(
            root, cx, a_note_waits;
            Find, Replace, PasteSpecial,
        );
        let root = refuse_while!(
            root, cx, the_cells_or_a_note_wait;
            GoTo, PasteValues, FormatPainter, LockFormatPainter,
            ToggleBold, ToggleItalic, ToggleUnderline, ToggleStrikethrough, GrowFont, ShrinkFont,
            AutomaticFontColor, NoFill, AlignLeft, AlignCenter, AlignRight,
            AlignCenterAcrossSelection, AlignTop, AlignMiddle, AlignBottom, ToggleWrapText,
            ToggleShrinkToFit, RotateCCW, RotateCW, RotateVerticalText, RotateUp, RotateDown,
            FormatGeneral, FormatNumber, FormatCurrency, FormatPercent, FormatDate,
            IncreaseDecimal, DecreaseDecimal, BordersAll, BordersOutside, BorderBottom,
            BordersNone, ClearFormats, ClearAll, DeleteNote,
            InsertRows, DeleteRows, InsertColumns,
            DeleteColumns, InsertSelection, DeleteSelection, HideRows, UnhideRows, HideColumns,
            UnhideColumns, AutoFitRowHeight, AutoFitColumnWidth, FillDown, FillRight,
            FillDownToData, AutoSum, AutoSumAverage, AutoSumCountNumbers, AutoSumMax,
            AutoSumMin, InsertDate, InsertTime, SortAscending, SortDescending, FreezeTopRow,
            FreezeFirstColumn, FreezePanes, ToggleAutoFilter, ClearAllFilters, OpenFilterList,
            ConvertToNumber, ClearCondRules, SelectCurrentRegion, SelectVisibleCells,
            SelectPrecedents, SelectDependents, InsertChart, ToggleFormulas, ToggleGridlines,
            ToggleHeadings, zenkai_grid::CycleReference, PaintFormat, IgnoreError,
            OpenErrorOptions, ShowAgentChange, NextAgentChange, PreviousAgentChange,
            RejectAgentChange, RejectAllAgentChanges,
        );
        // These write the open note themselves, and a save waits for the answer it may ask for.
        let root = refuse_while!(
            root, cx, the_csv_preview_is_open;
            Open, NewWorkbook, Save, SaveAs, NextDocument, PreviousDocument, CloseDocument,
            ReopenClosedDocument, OpenRecent1, OpenRecent2, OpenRecent3, OpenRecent4,
            OpenRecent5,
        );
        refuse_while!(
            root, cx, the_csv_preview_or_a_note_waits;
            NextSheet, PreviousSheet, NewSheet, DuplicateSheet,
            DeleteSheet, RenameSheet, MoveSheetLeft, MoveSheetRight, MoveOrCopySheet, TabColor,
            HideSheet, UnhideSheet, ZoomIn, ZoomOut, ZoomReset, ResetDocumentZoom, FormatCells,
            FormatCellsFont, FormatCellsAlignment, RowHeight, ColumnWidth, FillSeries,
            GenerateData, TextToColumns, RemoveDuplicates, GoalSeek, CondGreaterThan,
            CondLessThan, CondBetween, CondEqual, CondTextContains, CondDuplicates,
            SearchFiles,
            ShowWhatsNew, NewSpace, RenameSpace, DeleteSpace, CustomizeSpace,
        )
    }
}

use gpui_kit::*;

use super::Workspace;
use super::fill_series::Session as FillSeriesSession;
use super::goal_seek::Session as GoalSeekSession;
use super::remove_duplicates::Duplicates;
use crate::actions::*;

macro_rules! refuse_while {
    ($root:expr, $cx:expr, $covered:ident; $($action:ty),+ $(,)?) => {{
        let mut root = $root;
        $(
            root = root.capture_action($cx.listener(|this, _: &$action, window, cx| {
                if this.$covered(window, cx) {
                    cx.stop_propagation();
                }
            }));
        )+
        root
    }};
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

    fn the_cells_are_covered(&mut self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.a_dialog_covers_the_cells()
    }

    // An open note is written before a command acts on the cells under it.
    fn the_cells_or_a_note_wait(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.a_dialog_covers_the_cells() || !self.close_note_editor(window, cx)
    }

    fn the_csv_preview_is_open(&mut self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.csv_preview.is_some()
    }

    fn the_csv_preview_or_a_note_waits(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.csv_preview.is_some() || !self.close_note_editor(window, cx)
    }

    fn a_note_waits(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        !self.close_note_editor(window, cx)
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

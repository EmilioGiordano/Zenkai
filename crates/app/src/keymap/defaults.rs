use gpui_kit::Action;
use zenkai_grid::{
    Cancel, ConfirmDown, ConfirmInSelection, ConfirmLeft, ConfirmRight, ConfirmUp, CycleReference,
    DeleteBackward, DeleteForward, EditCell, EditorLineEnd, InsertLineBreak, JumpDown, JumpLeft,
    JumpRight, JumpSelectDown, JumpSelectLeft, JumpSelectRight, JumpSelectUp, JumpUp, MoveDown,
    MoveLeft, MoveRight, MoveUp, PageDown, PageUp, RowStart, ScrollToActive, SelectAll,
    SelectColumn, SelectDown, SelectLeft, SelectPageDown, SelectPageUp, SelectRight, SelectRow,
    SelectRowStart, SelectSheetEnd, SelectSheetStart, SelectUp, SheetEnd, SheetStart,
};

use super::chord::Chord;
use crate::actions::*;

const CONTEXT: Option<&str> = Some("Workspace");
const GRID: Option<&str> = Some("Grid");

pub struct Binding {
    pub chord: Chord,
    pub action: Box<dyn Action>,
    pub context: Option<&'static str>,
}

fn bind(keys: &'static str, action: impl Action, context: Option<&'static str>) -> Option<Binding> {
    match Chord::parse(keys) {
        Ok(chord) => Some(Binding {
            chord,
            action: Box::new(action),
            context,
        }),
        Err(error) => {
            tracing::error!(?error, keys, "a default shortcut does not parse");
            None
        }
    }
}

pub fn defaults() -> Vec<Binding> {
    let defaults = [
        bind("up", MoveUp, GRID),
        bind("down", MoveDown, GRID),
        bind("left", MoveLeft, GRID),
        bind("right", MoveRight, GRID),
        bind("shift-up", SelectUp, GRID),
        bind("shift-down", SelectDown, GRID),
        bind("shift-left", SelectLeft, GRID),
        bind("shift-right", SelectRight, GRID),
        bind("ctrl-up", JumpUp, GRID),
        bind("ctrl-down", JumpDown, GRID),
        bind("ctrl-left", JumpLeft, GRID),
        bind("ctrl-right", JumpRight, GRID),
        bind("ctrl-shift-up", JumpSelectUp, GRID),
        bind("ctrl-shift-down", JumpSelectDown, GRID),
        bind("ctrl-shift-left", JumpSelectLeft, GRID),
        bind("ctrl-shift-right", JumpSelectRight, GRID),
        bind("home", RowStart, GRID),
        bind("end", EditorLineEnd, GRID),
        bind("ctrl-home", SheetStart, GRID),
        bind("ctrl-end", SheetEnd, GRID),
        bind("pageup", PageUp, GRID),
        bind("pagedown", PageDown, GRID),
        bind("shift-home", SelectRowStart, GRID),
        bind("ctrl-shift-home", SelectSheetStart, GRID),
        bind("ctrl-shift-end", SelectSheetEnd, GRID),
        bind("shift-pageup", SelectPageUp, GRID),
        bind("shift-pagedown", SelectPageDown, GRID),
        bind("ctrl-a", SelectAll, GRID),
        bind("ctrl-space", SelectColumn, GRID),
        bind("shift-space", SelectRow, GRID),
        bind("f2", EditCell, GRID),
        bind("shift-f2", EditNote, GRID),
        bind("escape", CloseNoteEditor, Some("NoteEditor")),
        bind("tab", CloseNoteEditor, Some("NoteEditor")),
        bind("shift-tab", CloseNoteEditor, Some("NoteEditor")),
        bind("shift-tab", FocusPreviousControl, Some("NoteText")),
        bind("tab", FocusNextControl, Some("NoteSignature")),
        bind("shift-f2", EditNote, Some("NoteEditor")),
        bind("escape", CloseNoteCard, Some("NoteCard")),
        bind("tab", CloseNoteCard, Some("NoteCard")),
        bind("shift-tab", CloseNoteCard, Some("NoteCard")),
        bind("shift-f2", EditNote, Some("NoteCard")),
        bind("ctrl-enter", CloseNoteEditor, Some("NoteEditor > Input")),
        bind("escape", CloseNoteDialog, Some("NoteDialog")),
        bind("tab", FocusNextControl, Some("NoteDialog")),
        bind("shift-tab", FocusPreviousControl, Some("NoteDialog")),
        bind("f4", CycleReference, GRID),
        bind("alt-shift-f10", OpenErrorOptions, GRID),
        bind("alt-enter", InsertLineBreak, GRID),
        bind("enter", ConfirmDown, GRID),
        bind("ctrl-enter", ConfirmInSelection, GRID),
        bind("shift-enter", ConfirmUp, GRID),
        bind("tab", ConfirmRight, GRID),
        bind("shift-tab", ConfirmLeft, GRID),
        bind("escape", Cancel, GRID),
        bind("delete", DeleteForward, GRID),
        bind("backspace", DeleteBackward, GRID),
        bind("ctrl-backspace", ScrollToActive, GRID),
        bind("ctrl-n", NewWorkbook, CONTEXT),
        bind("ctrl-o", Open, CONTEXT),
        bind("ctrl-s", Save, CONTEXT),
        bind("f12", SaveAs, CONTEXT),
        bind("ctrl-shift-s", SaveAs, CONTEXT),
        bind("ctrl-alt-.", CancelExport, CONTEXT),
        bind("alt-f4", CloseWindow, CONTEXT),
        bind("ctrl-shift-q", Quit, CONTEXT),
        bind("ctrl-z", Undo, CONTEXT),
        bind("ctrl-y", Redo, CONTEXT),
        bind("ctrl-c", Copy, CONTEXT),
        bind("ctrl-x", Cut, CONTEXT),
        bind("ctrl-v", Paste, CONTEXT),
        bind("ctrl-shift-v", PasteValues, CONTEXT),
        bind("ctrl-alt-v", PasteSpecial, CONTEXT),
        bind("escape", ClosePasteSpecial, Some("PasteSpecialDialog")),
        bind("tab", FocusNextControl, Some("PasteSpecialDialog")),
        bind(
            "shift-tab",
            FocusPreviousControl,
            Some("PasteSpecialDialog"),
        ),
        bind("up", PasteSpecialUp, Some("PasteSpecialGroup")),
        bind("down", PasteSpecialDown, Some("PasteSpecialGroup")),
        bind("enter", ApplyPasteSpecial, Some("PasteSpecialGroup")),
        bind(
            "space",
            TogglePasteSpecialTranspose,
            Some("PasteSpecialTranspose"),
        ),
        bind("enter", ApplyPasteSpecial, Some("PasteSpecialTranspose")),
        bind("up", PasteSpecialOperationUp, Some("PasteSpecialOperation")),
        bind(
            "down",
            PasteSpecialOperationDown,
            Some("PasteSpecialOperation"),
        ),
        bind("enter", ApplyPasteSpecial, Some("PasteSpecialOperation")),
        bind(
            "space",
            TogglePasteSpecialSkipBlanks,
            Some("PasteSpecialSkipBlanks"),
        ),
        bind("enter", ApplyPasteSpecial, Some("PasteSpecialSkipBlanks")),
        bind(
            "escape",
            ClosePasteSpecialWarning,
            Some("PasteSpecialWarning"),
        ),
        bind("tab", FocusNextControl, Some("PasteSpecialWarning")),
        bind(
            "shift-tab",
            FocusPreviousControl,
            Some("PasteSpecialWarning"),
        ),
        bind(
            "escape",
            CancelPasteSpecial,
            Some("Workspace && PastingSpecial"),
        ),
        bind("ctrl-shift-c", FormatPainter, GRID),
        bind("ctrl-alt-shift-c", LockFormatPainter, GRID),
        bind("ctrl-shift-v", PaintFormat, Some("Grid && FormatPainter")),
        bind("enter", PaintFormat, Some("Grid && FormatPainter")),
        bind("ctrl-shift-v", CycleMarkdownView, Some("MarkdownDocument")),
        bind("f5", ReloadMarkdown, Some("MarkdownDocument")),
        bind("alt-k", KeepMarkdownChanges, Some("MarkdownDocument")),
        bind("pageup", PdfPreviousPage, Some("PdfDocument")),
        bind("pagedown", PdfNextPage, Some("PdfDocument")),
        bind("home", PdfFirstPage, Some("PdfDocument")),
        bind("end", PdfLastPage, Some("PdfDocument")),
        bind("ctrl-a", SelectPdfPage, Some("PdfDocument")),
        bind("alt-1", PdfFitPage, Some("PdfDocument")),
        bind("alt-2", PdfFitWidth, Some("PdfDocument")),
        bind("alt-3", PdfActualSize, Some("PdfDocument")),
        bind("ctrl-0", ResetDocumentZoom, Some("MarkdownDocument")),
        bind("ctrl-0", ResetDocumentZoom, Some("WhatsNew")),
        bind("ctrl-0", ResetDocumentZoom, Some("PdfDocument")),
        bind("alt-o", TogglePdfOutline, Some("PdfDocument")),
        bind("ctrl-alt-up", WidenPdfPages, Some("PdfDocument")),
        bind("ctrl-alt-down", NarrowPdfPages, Some("PdfDocument")),
        bind("escape", ClosePdfFind, Some("PdfFindBar")),
        bind("down", PdfOutlineNext, Some("PdfOutline")),
        bind("up", PdfOutlinePrevious, Some("PdfOutline")),
        bind("enter", PdfOutlineOpen, Some("PdfOutline")),
        bind("escape", PdfOutlineClose, Some("PdfOutline")),
        bind("ctrl-b", ToggleBold, CONTEXT),
        bind("ctrl-i", ToggleItalic, CONTEXT),
        bind("ctrl-u", ToggleUnderline, CONTEXT),
        bind("ctrl-5", ToggleStrikethrough, CONTEXT),
        bind("ctrl-1", FormatCells, CONTEXT),
        bind("ctrl-shift-f", FormatCellsFont, CONTEXT),
        bind(
            "enter",
            ApplyNumberFormat,
            Some("FormatDialog && !FormatButton"),
        ),
        bind("escape", CloseFormatDialog, Some("FormatDialog")),
        bind("tab", FocusNextControl, Some("FormatDialog")),
        bind("shift-tab", FocusPreviousControl, Some("FormatDialog")),
        bind("ctrl-tab", NextFormatTab, Some("FormatDialog")),
        bind("ctrl-pagedown", NextFormatTab, Some("FormatDialog")),
        bind("ctrl-shift-tab", PreviousFormatTab, Some("FormatDialog")),
        bind("ctrl-pageup", PreviousFormatTab, Some("FormatDialog")),
        bind("left", FormatListLeft, Some("FormatTabStrip")),
        bind("right", FormatListRight, Some("FormatTabStrip")),
        bind("home", FormatListHome, Some("FormatTabStrip")),
        bind("end", FormatListEnd, Some("FormatTabStrip")),
        bind("up", FormatListUp, Some("FormatStyleList")),
        bind("down", FormatListDown, Some("FormatStyleList")),
        bind("pageup", FormatListPageUp, Some("FormatStyleList")),
        bind("pagedown", FormatListPageDown, Some("FormatStyleList")),
        bind("home", FormatListHome, Some("FormatStyleList")),
        bind("end", FormatListEnd, Some("FormatStyleList")),
        bind("space", ToggleFormatCheck, Some("FormatCheck")),
        bind("space", OpenFormatColor, Some("FormatColorButton")),
        bind("enter", OpenFormatColor, Some("FormatColorButton")),
        bind("down", OpenFormatColor, Some("FormatColorButton")),
        bind("left", FormatListLeft, Some("FormatColorCard")),
        bind("right", FormatListRight, Some("FormatColorCard")),
        bind("up", FormatListUp, Some("FormatColorCard")),
        bind("down", FormatListDown, Some("FormatColorCard")),
        bind("pageup", FormatListPageUp, Some("FormatColorCard")),
        bind("pagedown", FormatListPageDown, Some("FormatColorCard")),
        bind("home", FormatListHome, Some("FormatColorCard")),
        bind("end", FormatListEnd, Some("FormatColorCard")),
        bind("enter", ApplyFormatColor, Some("FormatColorCard")),
        bind("escape", CloseFormatColor, Some("FormatColorCard")),
        bind("tab", CloseFormatColor, Some("FormatColorCard")),
        bind("shift-tab", CloseFormatColor, Some("FormatColorCard")),
        bind("escape", CloseLineSizeDialog, Some("LineSizeDialog")),
        bind("tab", FocusNextControl, Some("LineSizeDialog")),
        bind("shift-tab", FocusPreviousControl, Some("LineSizeDialog")),
        bind(
            "escape",
            CloseRemoveDuplicates,
            Some("RemoveDuplicatesDialog"),
        ),
        bind("tab", FocusNextControl, Some("RemoveDuplicatesDialog")),
        bind(
            "shift-tab",
            FocusPreviousControl,
            Some("RemoveDuplicatesDialog"),
        ),
        bind(
            "ctrl-a",
            SelectAllDuplicateColumns,
            Some("RemoveDuplicatesDialog"),
        ),
        bind("enter", ApplyRemoveDuplicates, Some("RemoveDuplicatesList")),
        bind(
            "enter",
            ApplyRemoveDuplicates,
            Some("RemoveDuplicatesHeaders"),
        ),
        bind(
            "space",
            ToggleDuplicateHeaders,
            Some("RemoveDuplicatesHeaders"),
        ),
        bind("space", ToggleDuplicateColumn, Some("RemoveDuplicatesList")),
        bind("up", DuplicateColumnUp, Some("RemoveDuplicatesList")),
        bind("down", DuplicateColumnDown, Some("RemoveDuplicatesList")),
        bind("home", DuplicateColumnFirst, Some("RemoveDuplicatesList")),
        bind("end", DuplicateColumnLast, Some("RemoveDuplicatesList")),
        bind(
            "pageup",
            DuplicateColumnPageUp,
            Some("RemoveDuplicatesList"),
        ),
        bind(
            "pagedown",
            DuplicateColumnPageDown,
            Some("RemoveDuplicatesList"),
        ),
        bind(
            "escape",
            CloseRemoveDuplicates,
            Some("RemoveDuplicatesWarning"),
        ),
        bind("tab", FocusNextControl, Some("RemoveDuplicatesWarning")),
        bind(
            "shift-tab",
            FocusPreviousControl,
            Some("RemoveDuplicatesWarning"),
        ),
        bind("up", DuplicateChoiceUp, Some("RemoveDuplicatesChoices")),
        bind("down", DuplicateChoiceDown, Some("RemoveDuplicatesChoices")),
        bind(
            "enter",
            ConfirmDuplicateWarning,
            Some("RemoveDuplicatesChoices"),
        ),
        bind("escape", CloseCondFmt, Some("CondFmtDialog")),
        bind("tab", FocusNextControl, Some("CondFmtDialog")),
        bind("shift-tab", FocusPreviousControl, Some("CondFmtDialog")),
        bind("escape", CloseCondFmt, Some("CondFmtAlert")),
        bind("tab", FocusNextControl, Some("CondFmtAlert")),
        bind("shift-tab", FocusPreviousControl, Some("CondFmtAlert")),
        bind("enter", OpenCondFmtList, Some("CondFmtCombo")),
        bind("space", OpenCondFmtList, Some("CondFmtCombo")),
        bind("down", OpenCondFmtList, Some("CondFmtCombo")),
        bind("alt-down", OpenCondFmtList, Some("CondFmtCombo")),
        bind("up", CondFmtListUp, Some("CondFmtComboOpen")),
        bind("down", CondFmtListDown, Some("CondFmtComboOpen")),
        bind("home", CondFmtListFirst, Some("CondFmtComboOpen")),
        bind("end", CondFmtListLast, Some("CondFmtComboOpen")),
        bind("enter", PickCondFmtListItem, Some("CondFmtComboOpen")),
        bind("space", PickCondFmtListItem, Some("CondFmtComboOpen")),
        bind("escape", CloseCondFmtList, Some("CondFmtComboOpen")),
        bind("escape", CloseTextToColumns, Some("TextColumnsWizard")),
        bind("tab", FocusNextControl, Some("TextColumnsWizard")),
        bind("shift-tab", FocusPreviousControl, Some("TextColumnsWizard")),
        bind("enter", TextToColumnsDefault, Some("TextColumnsWizard")),
        bind("left", TextToColumnsRulerLeft, Some("TextColumnsRuler")),
        bind("right", TextToColumnsRulerRight, Some("TextColumnsRuler")),
        bind(
            "shift-left",
            TextToColumnsRulerShiftLeft,
            Some("TextColumnsRuler"),
        ),
        bind(
            "shift-right",
            TextToColumnsRulerShiftRight,
            Some("TextColumnsRuler"),
        ),
        bind("insert", TextToColumnsRulerAdd, Some("TextColumnsRuler")),
        bind("space", TextToColumnsRulerAdd, Some("TextColumnsRuler")),
        bind("delete", TextToColumnsRulerRemove, Some("TextColumnsRuler")),
        bind(
            "backspace",
            TextToColumnsRulerRemove,
            Some("TextColumnsRuler"),
        ),
        bind("left", TextToColumnsPrevColumn, Some("TextColumnsColumns")),
        bind("right", TextToColumnsNextColumn, Some("TextColumnsColumns")),
        bind("home", TextToColumnsFirstColumn, Some("TextColumnsColumns")),
        bind("end", TextToColumnsLastColumn, Some("TextColumnsColumns")),
        bind("up", TextToColumnsRowsUp, Some("TextColumnsColumns")),
        bind("down", TextToColumnsRowsDown, Some("TextColumnsColumns")),
        bind("down", TextToColumnsOpenList, Some("TextColumnsCombo")),
        bind("alt-down", TextToColumnsOpenList, Some("TextColumnsCombo")),
        bind("up", TextToColumnsListUp, Some("TextColumnsComboOpen")),
        bind("down", TextToColumnsListDown, Some("TextColumnsComboOpen")),
        bind("home", TextToColumnsListFirst, Some("TextColumnsComboOpen")),
        bind("end", TextToColumnsListLast, Some("TextColumnsComboOpen")),
        bind(
            "enter",
            TextToColumnsPickListItem,
            Some("TextColumnsComboOpen"),
        ),
        bind(
            "escape",
            TextToColumnsCloseList,
            Some("TextColumnsComboOpen"),
        ),
        bind(
            "left",
            TextToColumnsFocusPrevious,
            Some("TextColumnsDelimiters"),
        ),
        bind(
            "up",
            TextToColumnsFocusPrevious,
            Some("TextColumnsDelimiters"),
        ),
        bind(
            "right",
            TextToColumnsFocusNext,
            Some("TextColumnsDelimiters"),
        ),
        bind(
            "down",
            TextToColumnsFocusNext,
            Some("TextColumnsDelimiters"),
        ),
        bind("escape", CloseTextToColumns, Some("TextColumnsAdvanced")),
        bind("tab", FocusNextControl, Some("TextColumnsAdvanced")),
        bind(
            "shift-tab",
            FocusPreviousControl,
            Some("TextColumnsAdvanced"),
        ),
        bind("escape", CloseTextToColumns, Some("TextColumnsConfirm")),
        bind("tab", FocusNextControl, Some("TextColumnsConfirm")),
        bind(
            "shift-tab",
            FocusPreviousControl,
            Some("TextColumnsConfirm"),
        ),
        bind("escape", CloseGoalSeek, Some("GoalSeekDialog")),
        bind("tab", FocusNextControl, Some("GoalSeekDialog")),
        bind("shift-tab", FocusPreviousControl, Some("GoalSeekDialog")),
        bind("escape", CloseFillSeries, Some("FillSeriesDialog")),
        bind("tab", FocusNextControl, Some("FillSeriesDialog")),
        bind("shift-tab", FocusPreviousControl, Some("FillSeriesDialog")),
        bind("escape", CloseFillSeries, Some("FillSeriesWarning")),
        bind("tab", FocusNextControl, Some("FillSeriesWarning")),
        bind("shift-tab", FocusPreviousControl, Some("FillSeriesWarning")),
        bind("up", FillSeriesAxisPrevious, Some("FillSeriesAxis")),
        bind("down", FillSeriesAxisNext, Some("FillSeriesAxis")),
        bind("left", FillSeriesAxisPrevious, Some("FillSeriesAxis")),
        bind("right", FillSeriesAxisNext, Some("FillSeriesAxis")),
        bind("enter", ApplyFillSeries, Some("FillSeriesAxis")),
        bind("up", FillSeriesKindPrevious, Some("FillSeriesKind")),
        bind("down", FillSeriesKindNext, Some("FillSeriesKind")),
        bind("left", FillSeriesKindPrevious, Some("FillSeriesKind")),
        bind("right", FillSeriesKindNext, Some("FillSeriesKind")),
        bind("enter", ApplyFillSeries, Some("FillSeriesKind")),
        bind("up", FillSeriesUnitPrevious, Some("FillSeriesUnit")),
        bind("down", FillSeriesUnitNext, Some("FillSeriesUnit")),
        bind("left", FillSeriesUnitPrevious, Some("FillSeriesUnit")),
        bind("right", FillSeriesUnitNext, Some("FillSeriesUnit")),
        bind("enter", ApplyFillSeries, Some("FillSeriesUnit")),
        bind(
            "escape",
            CancelFillSeries,
            Some("Workspace && FillingSeries"),
        ),
        bind("escape", CloseGoalSeek, Some("GoalSeekStatus")),
        bind("tab", FocusNextControl, Some("GoalSeekStatus")),
        bind("shift-tab", FocusPreviousControl, Some("GoalSeekStatus")),
        bind("escape", CloseGoalSeek, Some("GoalSeekSolving")),
        bind(
            "enter",
            ConfirmCloseDialog,
            Some("CloseDialog && !CloseButton"),
        ),
        bind("y", ConfirmCloseDialog, Some("CloseDialog")),
        bind("n", DiscardCloseDialog, Some("CloseDialog")),
        bind("c", ConvertToNumber, Some("ErrorMenu")),
        bind("i", IgnoreError, Some("ErrorMenu")),
        bind("o", IgnoreError, Some("ErrorMenu")),
        bind("escape", CloseErrorOptions, Some("ErrorMenu")),
        bind("up", ErrorMenuUp, Some("ErrorMenu")),
        bind("down", ErrorMenuDown, Some("ErrorMenu")),
        bind("home", ErrorMenuHome, Some("ErrorMenu")),
        bind("end", ErrorMenuEnd, Some("ErrorMenu")),
        bind("enter", ActivateErrorItem, Some("ErrorMenu")),
        bind("escape", CancelCloseDialog, Some("CloseDialog")),
        bind("tab", FocusNextControl, Some("CloseDialog")),
        bind("shift-tab", FocusPreviousControl, Some("CloseDialog")),
        bind("ctrl-`", ToggleFormulas, CONTEXT),
        bind("ctrl-*", SelectCurrentRegion, CONTEXT),
        bind("alt-;", SelectVisibleCells, CONTEXT),
        bind("ctrl-[", SelectPrecedents, CONTEXT),
        bind("ctrl-]", SelectDependents, CONTEXT),
        bind("ctrl-&", BordersOutside, CONTEXT),
        bind("ctrl-_", BordersNone, CONTEXT),
        bind("ctrl->", GrowFont, CONTEXT),
        bind("ctrl-<", ShrinkFont, CONTEXT),
        bind("ctrl-~", FormatGeneral, CONTEXT),
        bind("ctrl-!", FormatNumber, CONTEXT),
        bind("ctrl-$", FormatCurrency, CONTEXT),
        bind("ctrl-%", FormatPercent, CONTEXT),
        bind("ctrl-#", FormatDate, CONTEXT),
        bind("ctrl-·", FormatDate, CONTEXT),
        bind("ctrl-=", ZoomIn, CONTEXT),
        bind("ctrl-+", ZoomIn, CONTEXT),
        bind("ctrl--", ZoomOut, CONTEXT),
        bind("ctrl--", DeleteSelection, GRID),
        bind("ctrl-+", InsertSelection, GRID),
        bind("ctrl-shift-=", InsertSelection, GRID),
        bind("ctrl-9", HideRows, CONTEXT),
        bind("ctrl-0", HideColumns, CONTEXT),
        bind("ctrl-(", UnhideRows, CONTEXT),
        bind("ctrl-)", UnhideColumns, CONTEXT),
        bind("ctrl-alt-=", InterfaceLarger, CONTEXT),
        bind("ctrl-alt--", InterfaceSmaller, CONTEXT),
        bind("ctrl-alt-0", InterfaceReset, CONTEXT),
        bind("ctrl-alt-m", ToggleReduceMotion, CONTEXT),
        bind("ctrl-tab", NextDocument, CONTEXT),
        bind("ctrl-shift-tab", PreviousDocument, CONTEXT),
        bind("ctrl-w", CloseDocument, CONTEXT),
        bind("ctrl-shift-t", ReopenClosedDocument, CONTEXT),
        bind("ctrl-alt-b", ToggleSidebar, CONTEXT),
        bind("ctrl-e", SearchFiles, CONTEXT),
        bind("f6", FocusNextPane, CONTEXT),
        bind("shift-f6", FocusPreviousPane, CONTEXT),
        bind("escape", LeavePane, Some("PaneStop")),
        bind("tab", NextPaneControl, Some("PaneStop")),
        bind("shift-tab", PreviousPaneControl, Some("PaneStop")),
        bind("tab", NextPaneControl, Some("Sidebar")),
        bind("shift-tab", PreviousPaneControl, Some("Sidebar")),
        bind("tab", NextPaneControl, Some("AgentChat")),
        bind("shift-tab", PreviousPaneControl, Some("AgentChat")),
        bind("left", PreviousSheet, Some("SheetTabs")),
        bind("right", NextSheet, Some("SheetTabs")),
        bind("ctrl-alt-r", RenameSpace, CONTEXT),
        bind("ctrl-alt-k", CycleSpaceColor, CONTEXT),
        bind("ctrl-alt-shift-k", CustomizeSpace, CONTEXT),
        bind("ctrl-alt-shift-r", ResetSpaceAppearance, CONTEXT),
        bind("escape", CloseSpacePanel, Some("SpacePanel")),
        bind("tab", FocusNextControl, Some("SpacePanel")),
        bind("shift-tab", FocusPreviousControl, Some("SpacePanel")),
        bind(
            "ctrl-shift-delete",
            DeleteFile,
            Some("Sidebar && !SpaceRename"),
        ),
        bind("ctrl-alt-shift-d", DeleteSpace, CONTEXT),
        bind("ctrl-alt-n", NewSpace, CONTEXT),
        bind("ctrl-alt-pageup", MoveToPreviousSpace, CONTEXT),
        bind("ctrl-alt-pagedown", MoveToNextSpace, CONTEXT),
        bind("up", SidebarUp, Some("Sidebar && !SpaceRename")),
        bind("down", SidebarDown, Some("Sidebar && !SpaceRename")),
        bind("home", SidebarFirst, Some("Sidebar && !SpaceRename")),
        bind("end", SidebarLast, Some("Sidebar && !SpaceRename")),
        bind("left", SidebarCollapse, Some("Sidebar && !SpaceRename")),
        bind("right", SidebarExpand, Some("Sidebar && !SpaceRename")),
        bind("enter", SidebarOpen, Some("Sidebar && !SpaceRename")),
        bind("escape", LeaveSidebar, Some("Sidebar && !SpaceRename")),
        bind("f2", RenameSpace, Some("Sidebar && !SpaceRename")),
        bind("delete", SidebarDelete, Some("Sidebar && !SpaceRename")),
        bind(
            "alt-up",
            MoveToPreviousSpace,
            Some("Sidebar && !SpaceRename"),
        ),
        bind("alt-down", MoveToNextSpace, Some("Sidebar && !SpaceRename")),
        bind("escape", CloseSpaceRename, Some("SpaceRename")),
        bind("ctrl-pagedown", NextSheet, CONTEXT),
        bind("ctrl-pageup", PreviousSheet, CONTEXT),
        bind("shift-f11", NewSheet, CONTEXT),
        bind("ctrl-shift-d", ToggleDiagnostics, CONTEXT),
        bind("alt-f1", InsertChart, CONTEXT),
        bind("escape", CloseChart, Some("ChartOpen")),
        bind("ctrl-f", Find, CONTEXT),
        bind("ctrl-h", Replace, CONTEXT),
        bind("ctrl-shift-p", TogglePalette, CONTEXT),
        bind("escape", CloseRename, Some("RenameBar")),
        bind("left", TabColorLeft, Some("TabColorCard")),
        bind("right", TabColorRight, Some("TabColorCard")),
        bind("up", TabColorUp, Some("TabColorCard")),
        bind("down", TabColorDown, Some("TabColorCard")),
        bind("home", TabColorHome, Some("TabColorCard")),
        bind("end", TabColorEnd, Some("TabColorCard")),
        bind("enter", ApplyTabColor, Some("TabColorCard")),
        bind("escape", CloseTabColor, Some("TabColorCard")),
        bind("tab", FocusNextControl, Some("TabColorCard")),
        bind("shift-tab", FocusPreviousControl, Some("TabColorCard")),
        bind("up", UnhideMoveUp, Some("UnhideList")),
        bind("down", UnhideMoveDown, Some("UnhideList")),
        bind("shift-up", UnhideExtendUp, Some("UnhideList")),
        bind("shift-down", UnhideExtendDown, Some("UnhideList")),
        bind("ctrl-up", UnhideFocusUp, Some("UnhideList")),
        bind("ctrl-down", UnhideFocusDown, Some("UnhideList")),
        bind("space", UnhideToggleRow, Some("UnhideList")),
        bind("ctrl-space", UnhideToggleRow, Some("UnhideList")),
        bind("ctrl-a", UnhideSelectAll, Some("UnhideList")),
        bind("home", UnhideFirstRow, Some("UnhideList")),
        bind("end", UnhideLastRow, Some("UnhideList")),
        bind(
            "enter",
            ConfirmUnhide,
            Some("UnhideDialog && !UnhideButton"),
        ),
        bind("escape", CancelUnhide, Some("UnhideDialog")),
        bind("tab", FocusNextControl, Some("UnhideDialog")),
        bind("shift-tab", FocusPreviousControl, Some("UnhideDialog")),
        bind("up", MoveCopyUp, Some("MoveOrCopyList")),
        bind("down", MoveCopyDown, Some("MoveOrCopyList")),
        bind("home", MoveCopyFirst, Some("MoveOrCopyList")),
        bind("end", MoveCopyLast, Some("MoveOrCopyList")),
        bind("pageup", MoveCopyPageUp, Some("MoveOrCopyList")),
        bind("pagedown", MoveCopyPageDown, Some("MoveOrCopyList")),
        bind(
            "enter",
            ConfirmMoveOrCopy,
            Some("MoveOrCopyDialog && !MoveOrCopyButton"),
        ),
        bind("space", ToggleMoveCopy, Some("MoveOrCopyCheck")),
        bind("escape", CloseMoveOrCopy, Some("MoveOrCopyDialog")),
        bind("tab", FocusNextControl, Some("MoveOrCopyDialog")),
        bind("shift-tab", FocusPreviousControl, Some("MoveOrCopyDialog")),
        bind("ctrl-g", GoTo, CONTEXT),
        bind("enter", ConfirmCsvImport, Some("CsvPreview && !CsvControl")),
        bind("escape", CancelCsvImport, Some("CsvPreview")),
        bind("tab", FocusNextControl, Some("CsvPreview")),
        bind("shift-tab", FocusPreviousControl, Some("CsvPreview")),
        bind("left", CsvColumnLeft, Some("CsvPreview && !CsvRadios")),
        bind("right", CsvColumnRight, Some("CsvPreview && !CsvRadios")),
        bind("home", CsvColumnFirst, Some("CsvPreview")),
        bind("end", CsvColumnLast, Some("CsvPreview")),
        bind("pageup", CsvColumnPageBack, Some("CsvPreview")),
        bind("pagedown", CsvColumnPageForward, Some("CsvPreview")),
        bind("up", ScrollCsvPreviewUp, Some("CsvPreview && !CsvRadios")),
        bind(
            "down",
            ScrollCsvPreviewDown,
            Some("CsvPreview && !CsvRadios"),
        ),
        bind(
            "space",
            SwitchColumnFormat,
            Some("CsvPreview && !CsvControl"),
        ),
        bind("left", SwitchColumnFormat, Some("CsvRadios")),
        bind("right", SwitchColumnFormat, Some("CsvRadios")),
        bind("up", SwitchColumnFormat, Some("CsvRadios")),
        bind("down", SwitchColumnFormat, Some("CsvRadios")),
        bind("f5", GoTo, CONTEXT),
        bind("ctrl-d", FillDown, CONTEXT),
        bind("ctrl-r", FillRight, CONTEXT),
        bind("alt-=", AutoSum, CONTEXT),
        bind("ctrl-;", InsertDate, CONTEXT),
        bind("ctrl-shift-;", InsertTime, CONTEXT),
        bind("ctrl-:", InsertTime, CONTEXT),
        bind("escape", CloseGoTo, Some("NameBox")),
        bind("escape", CloseFind, Some("FindBar")),
        bind("tab", FocusNextControl, Some("FindBar")),
        bind("shift-tab", FocusPreviousControl, Some("FindBar")),
        bind("escape", CancelFormulaBar, Some("FormulaBar")),
        bind("escape", ClosePalette, Some("Palette")),
        bind("escape", CancelThemePicker, Some("ThemePicker")),
        // The list clears a typed search on the first Escape; here it always leaves, as the
        // footer of the picker says.
        bind("escape", CancelThemePicker, Some("ThemePicker > Command")),
        bind("ctrl-alt-t", SelectTheme, CONTEXT),
        bind("ctrl-alt-u", CheckForUpdates, CONTEXT),
        bind("ctrl-alt-shift-u", ShowWhatsNew, CONTEXT),
        bind("escape", CloseSearch, Some("SearchOverlay")),
        bind("ctrl-,", OpenSettings, CONTEXT),
        bind("ctrl-,", OpenSettings, Some("SettingsWindow")),
        bind("ctrl-alt-=", InterfaceLarger, Some("SettingsWindow")),
        bind("ctrl-alt--", InterfaceSmaller, Some("SettingsWindow")),
        bind("ctrl-alt-0", InterfaceReset, Some("SettingsWindow")),
        bind("escape", CloseSettings, Some("SettingsWindow")),
        bind("ctrl-f", FocusSettingsSearch, Some("SettingsWindow")),
        bind("ctrl-shift-m", ToggleModifiedOnly, Some("SettingsWindow")),
        bind("ctrl-pagedown", NextSettingsSection, Some("SettingsWindow")),
        bind(
            "ctrl-pageup",
            PreviousSettingsSection,
            Some("SettingsWindow"),
        ),
        bind("f5", DetectAgents, Some("SettingsWindow")),
        bind("alt-c", AddClaudeAgent, Some("SettingsWindow")),
        bind("alt-g", AddGeminiAgent, Some("SettingsWindow")),
        bind("alt-x", AddCodexAgent, Some("SettingsWindow")),
        bind("alt-r", PermissionReadOnly, Some("SettingsWindow")),
        bind("alt-a", PermissionAskBeforeWrite, Some("SettingsWindow")),
        bind("alt-u", PermissionAutomatic, Some("SettingsWindow")),
        bind("alt-e", ToggleExternalAgents, Some("SettingsWindow")),
        bind("tab", FocusNextControl, Some("SettingsWindow")),
        bind("shift-tab", FocusPreviousControl, Some("SettingsWindow")),
        bind("alt-d", CycleDefaultAgent, Some("SettingsWindow")),
        bind("alt-s", SaveSecrets, Some("SettingsWindow")),
        bind("alt-m", CopyClaudeCommand, Some("SettingsWindow")),
        bind(
            "alt-a",
            ApplyHeldSettings,
            Some("SettingsWindow && HeldPending"),
        ),
        bind(
            "alt-k",
            KeepCurrentSettings,
            Some("SettingsWindow && HeldPending"),
        ),
        bind(
            "enter",
            KeepCurrentSettings,
            Some("HeldSettings && !BarButton"),
        ),
        bind("alt-a", ApplyHeldSettings, Some("HeldSettings")),
        bind(
            "enter",
            DenyAgentChange,
            Some("AgentApproval && !BarButton"),
        ),
        bind("alt-y", AllowAgentChange, Some("AgentApproval")),
        bind("escape", DenyAgentChange, Some("AgentApproval")),
        bind("ctrl-shift-e", LetAgentsEdit, CONTEXT),
        bind("ctrl-alt-shift-j", FocusNotice, CONTEXT),
        bind("escape", DismissNotice, CONTEXT),
        bind("escape", CancelOpen, Some("Workspace && Opening")),
        bind("ctrl-c", CopyNotice, Some("NoticeCard")),
        bind("alt-u", UpdateNow, Some("NoticeCard")),
        bind("alt-c", CancelUpdate, Some("NoticeCard")),
        bind("alt-r", RestartToUpdate, Some("NoticeCard")),
        bind("alt-o", OpenReleases, Some("NoticeCard")),
        bind("alt-i", OpenInstallPage, Some("NoticeCard")),
        bind("ctrl-shift-j", ShowMessages, CONTEXT),
        bind("escape", CloseMessages, Some("MessagesPanel")),
        bind("down", NextMessage, Some("MessagesPanel")),
        bind("up", PreviousMessage, Some("MessagesPanel")),
        bind("ctrl-c", CopyNotice, Some("MessagesPanel")),
        bind("alt-a", ApplyHeldSettings, CONTEXT),
        bind("alt-y", AllowAgentChange, CONTEXT),
        bind("alt-w", ShowAgentChange, CONTEXT),
        bind("alt-n", DenyAgentChange, CONTEXT),
        bind("alt-]", NextAgentChange, CONTEXT),
        bind("alt-[", PreviousAgentChange, CONTEXT),
        bind("alt-k", KeepAgentChange, CONTEXT),
        bind("alt-j", RejectAgentChange, CONTEXT),
        bind("alt-shift-k", KeepAllAgentChanges, CONTEXT),
        bind("alt-shift-j", RejectAllAgentChanges, CONTEXT),
        bind("ctrl-alt-g", GenerateData, CONTEXT),
        bind("enter", ConfirmGenerate, Some("GenerateDialog > Input")),
        bind("escape", CancelGenerate, Some("GenerateDialog")),
        bind("alt-h", SaveGenerateHeaders, Some("GenerateDialog")),
        bind("alt-n", AddGenerateColumn, Some("GenerateDialog")),
        bind("tab", FocusNextControl, Some("GenerateDialog")),
        bind("shift-tab", FocusPreviousControl, Some("GenerateDialog")),
        bind("ctrl-j", ToggleAgentChat, CONTEXT),
        bind("ctrl-alt-j", FocusAgentChat, CONTEXT),
        bind("ctrl-shift-l", FocusAgentChat, CONTEXT),
        bind("ctrl-shift-l", ToggleAutoFilter, GRID),
        bind("alt-down", OpenFilterList, GRID),
        bind("escape", CloseFilterList, Some("FilterList")),
        bind("escape", CloseFilterList, Some("FilterList > Input")),
        bind("alt-up", DismissFilterList, Some("FilterList")),
        bind("alt-up", DismissFilterList, Some("FilterList > Input")),
        bind("escape", CancelFilter, Some("Workspace && Filtering")),
        bind("escape", CancelRotation, Some("Workspace && Rotating")),
        bind("up", FormatListUp, Some("FormatDial")),
        bind("down", FormatListDown, Some("FormatDial")),
        bind("pageup", FormatListPageUp, Some("FormatDial")),
        bind("pagedown", FormatListPageDown, Some("FormatDial")),
        bind("left", FormatListLeft, Some("FormatDial")),
        bind("right", FormatListRight, Some("FormatDial")),
        bind("up", FormatListUp, Some("FormatAlignList")),
        bind("down", FormatListDown, Some("FormatAlignList")),
        bind("pageup", FormatListPageUp, Some("FormatAlignList")),
        bind("pagedown", FormatListPageDown, Some("FormatAlignList")),
        bind("home", FormatListHome, Some("FormatAlignList")),
        bind("end", FormatListEnd, Some("FormatAlignList")),
        bind("escape", CancelConvert, Some("Workspace && Converting")),
        bind("up", FilterListUp, Some("FilterList")),
        bind("up", FilterListUp, Some("FilterList > Input")),
        bind("down", FilterListDown, Some("FilterList")),
        bind("down", FilterListDown, Some("FilterList > Input")),
        bind("home", FilterListHome, Some("FilterRows")),
        bind("end", FilterListEnd, Some("FilterRows")),
        bind("pageup", FilterListPageUp, Some("FilterRows")),
        bind("pagedown", FilterListPageDown, Some("FilterRows")),
        bind("space", FilterListToggle, Some("FilterRows")),
        bind("space", FilterListConfirm, Some("FilterButtons")),
        bind("enter", FilterListConfirm, Some("FilterList")),
        bind("enter", FilterListConfirm, Some("FilterList > Input")),
        bind("tab", FilterListNextStop, Some("FilterList")),
        bind("tab", FilterListNextStop, Some("FilterList > Input")),
        bind("shift-tab", FilterListPreviousStop, Some("FilterList")),
        bind(
            "shift-tab",
            FilterListPreviousStop,
            Some("FilterList > Input"),
        ),
        bind("ctrl-alt-w", CycleChatLayout, CONTEXT),
        bind("ctrl-alt-f", ToggleChatFullWindow, CONTEXT),
        bind("ctrl-alt-right", WidenSidebar, CONTEXT),
        bind("ctrl-alt-left", NarrowSidebar, CONTEXT),
        bind("ctrl-alt-shift-left", WidenChat, CONTEXT),
        bind("ctrl-alt-shift-right", NarrowChat, CONTEXT),
        bind("left", MoveEdgeLeft, Some("PanelEdge")),
        bind("right", MoveEdgeRight, Some("PanelEdge")),
        bind("enter", RestorePanelWidth, Some("PanelEdge")),
        bind("escape", LeavePanelEdge, Some("PanelEdge")),
        bind("ctrl-l", AddSelectionToChat, CONTEXT),
        bind("ctrl-shift-n", NewAgentConversation, CONTEXT),
        bind("alt-shift-y", AllowChatPermission, CONTEXT),
        bind("alt-shift-n", DenyChatPermission, CONTEXT),
        bind("ctrl-enter", SendChatMessage, Some("AgentChat")),
        bind("escape", StopAgentTurn, Some("AgentChat && Working")),
        bind("escape", LeaveAgentChat, Some("AgentChat && !Working")),
        bind("alt-g", CycleChatAgent, Some("AgentChat")),
        bind("alt-p", CycleChatPermission, Some("AgentChat")),
        bind("alt-c", CopyLoginCommand, Some("AgentChat")),
        bind("alt-shift-r", RetryAgentTurn, Some("AgentChat")),
        bind("alt-shift-a", RestartAgent, Some("AgentChat")),
        bind("ctrl-shift-h", ShowChatSessions, CONTEXT),
        bind("alt-m", PickChatModel, Some("AgentChat")),
        bind("ctrl-.", PickChatPermission, Some("AgentChat")),
        bind("alt-t", CycleToolCallDisplay, Some("AgentChat")),
        bind("enter", ToggleToolCall, Some("ToolRow")),
        bind("space", ToggleToolCall, Some("ToolRow")),
        bind("ctrl-c", CopyToolResult, Some("ToolRow")),
        bind("down", FocusNextToolCall, Some("ToolRow")),
        bind("up", FocusPreviousToolCall, Some("ToolRow")),
        bind("tab", FocusNextToolCall, Some("ToolRow")),
        bind("shift-tab", FocusPreviousToolCall, Some("ToolRow")),
        bind("alt-r", FocusToolCalls, Some("AgentChat")),
        bind("down", SlashNext, Some("Slash > Input")),
        bind("up", SlashPrevious, Some("Slash > Input")),
        bind("tab", SlashAccept, Some("Slash > Input")),
        bind("escape", SlashClose, Some("Slash > Input")),
        bind("escape", CloseChatMenu, Some("AgentChat && Menu")),
        bind("down", ChatMenuNext, Some("Menu > Input")),
        bind("up", ChatMenuPrevious, Some("Menu > Input")),
        bind("down", SessionsNext, Some("ChatSessions > Input")),
        bind("up", SessionsPrevious, Some("ChatSessions > Input")),
        bind("enter", SessionsAccept, Some("ChatSessions > Input")),
        bind("escape", SessionsEscape, Some("ChatSessions > Input")),
        bind("alt-l", ConfirmAgentLaunch, Some("AgentLaunchGate")),
        bind("escape", DeclineAgentLaunch, Some("AgentLaunchGate")),
        bind("ctrl-k", RecordShortcutKeys, Some("SettingsWindow")),
        bind("ctrl-shift-r", ResetAllShortcuts, Some("SettingsWindow")),
        bind("ctrl-alt-r", RestartToApplyLanguage, Some("SettingsWindow")),
    ]
    .into_iter()
    .flatten()
    .chain(csv_preview_mnemonics());
    // Tooltips and the palette show an action's first chord, so the macOS one goes first.
    macos_defaults().into_iter().chain(defaults).collect()
}

fn macos_defaults() -> Vec<Binding> {
    if cfg!(target_os = "macos") {
        [
            bind("cmd-c", Copy, CONTEXT),
            bind("cmd-x", Cut, CONTEXT),
            bind("cmd-v", Paste, CONTEXT),
            bind("cmd-z", Undo, CONTEXT),
            bind("cmd-y", Redo, CONTEXT),
            bind("cmd-n", NewWorkbook, CONTEXT),
            bind("cmd-o", Open, CONTEXT),
            bind("cmd-s", Save, CONTEXT),
            bind("cmd-shift-s", SaveAs, CONTEXT),
            bind("cmd-a", SelectAll, GRID),
            bind("cmd-f", Find, CONTEXT),
            bind("cmd-b", ToggleBold, CONTEXT),
            bind("cmd-i", ToggleItalic, CONTEXT),
            bind("cmd-u", ToggleUnderline, CONTEXT),
            bind("cmd-shift-f", ToggleAutoFilter, GRID),
        ]
        .into_iter()
        .flatten()
        .collect()
    } else {
        Vec::new()
    }
}

// Excel for Mac has no Alt keys in this dialog, and Option types characters there.
#[cfg(not(target_os = "macos"))]
fn csv_preview_mnemonics() -> Vec<Binding> {
    let preview = Some("CsvPreview");
    [
        bind("alt-g", SetColumnGeneral, preview),
        bind("alt-t", SetColumnText, preview),
        bind("alt-k", ToggleKeepAllAsText, preview),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(target_os = "macos")]
fn csv_preview_mnemonics() -> Vec<Binding> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Action, KeybindingKeystroke, Keystroke, Modifiers};

    use super::*;

    #[test]
    fn every_default_shortcut_parses() {
        // The Alt keys of the CSV preview come after the marker, as only some systems have them.
        let source = include_str!("defaults.rs");
        let before_csv_preview = source
            .split("// Excel for Mac has no Alt keys")
            .next()
            .unwrap_or_default();
        let written = before_csv_preview
            .lines()
            .take_while(|line| !line.starts_with("fn macos_defaults"))
            .filter(|line| line.starts_with("        bind("))
            .count();
        let written_macos = before_csv_preview
            .lines()
            .skip_while(|line| !line.starts_with("fn macos_defaults"))
            .filter(|line| line.starts_with("            bind(\"cmd-"))
            .count();
        let expected_macos = if cfg!(target_os = "macos") {
            written_macos
        } else {
            0
        };
        assert_eq!(
            defaults().len(),
            written + expected_macos + csv_preview_mnemonics().len()
        );
    }

    #[test]
    fn the_macos_shortcuts_parse_and_have_no_duplicate_chord() {
        let source = include_str!("defaults.rs");
        let macos = source
            .split("fn macos_defaults")
            .nth(1)
            .unwrap_or_default()
            .split("// Excel for Mac has no Alt keys")
            .next()
            .unwrap_or_default();
        let mut chords = Vec::new();
        let mut written = Vec::new();
        for line in macos.lines() {
            let Some(rest) = line.trim_start().strip_prefix("bind(\"") else {
                continue;
            };
            let Some(chord) = rest.split('"').next() else {
                continue;
            };
            written.push(chord.to_string());
            let parsed = Chord::parse(chord)
                .or_else(|_| Chord::parse(&chord.replacen("cmd", "platform", 1)));
            let Ok(parsed) = parsed else {
                panic!("{chord} does not parse");
            };
            chords.push(parsed.as_str().to_string());
        }
        let mut sorted = chords.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), chords.len(), "a macOS chord is bound twice");
        assert!(written.iter().any(|chord| chord.as_str() == "cmd-s"));
        assert!(written.iter().any(|chord| chord.as_str() == "cmd-shift-s"));
        if cfg!(target_os = "macos") {
            assert_eq!(macos_defaults().len(), chords.len());
            let mut bound: Vec<String> = macos_defaults()
                .into_iter()
                .map(|binding| binding.chord.as_str().to_string())
                .collect();
            bound.sort();
            assert_eq!(bound, sorted);
        }
    }

    #[test]
    fn the_csv_preview_has_its_alt_keys_where_the_system_has_them() {
        let preview_keys: Vec<(String, &str)> = defaults()
            .into_iter()
            .filter(|binding| binding.context == Some("CsvPreview"))
            .map(|binding| (binding.chord.as_str().to_string(), binding.action.name()))
            .filter(|(chord, _)| chord.starts_with("alt-"))
            .collect();
        if cfg!(target_os = "macos") {
            assert!(preview_keys.is_empty());
        } else {
            assert_eq!(
                preview_keys,
                [
                    (
                        "alt-g".to_string(),
                        <SetColumnGeneral as Action>::name_for_type()
                    ),
                    (
                        "alt-t".to_string(),
                        <SetColumnText as Action>::name_for_type()
                    ),
                    (
                        "alt-k".to_string(),
                        <ToggleKeepAllAsText as Action>::name_for_type()
                    ),
                ]
            );
        }
    }

    #[test]
    fn the_column_keys_of_the_csv_preview_work_from_the_radios_too() {
        for (chord, action) in [
            ("home", <CsvColumnFirst as Action>::name_for_type()),
            ("end", <CsvColumnLast as Action>::name_for_type()),
            ("pageup", <CsvColumnPageBack as Action>::name_for_type()),
            (
                "pagedown",
                <CsvColumnPageForward as Action>::name_for_type(),
            ),
        ] {
            let context = defaults()
                .into_iter()
                .find(|binding| binding.chord.as_str() == chord && binding.action.name() == action)
                .and_then(|binding| binding.context);
            assert_eq!(context, Some("CsvPreview"), "{chord}");
        }
    }
    #[test]
    fn enter_opens_the_csv_preview_only_where_no_control_takes_it() {
        let enter = defaults()
            .into_iter()
            .find(|binding| {
                binding.chord.as_str() == "enter"
                    && binding.action.name() == <ConfirmCsvImport as Action>::name_for_type()
            })
            .and_then(|binding| binding.context);
        assert_eq!(enter, Some("CsvPreview && !CsvControl"));
    }

    #[test]
    fn ctrl_zero_resets_the_zoom_in_a_markdown_or_pdf_tab_and_hides_columns_elsewhere() {
        let action_in = |context: &str| {
            defaults()
                .into_iter()
                .find(|binding| {
                    binding.chord.as_str() == "ctrl-0" && binding.context == Some(context)
                })
                .map(|binding| binding.action.name())
        };
        assert_eq!(
            action_in("MarkdownDocument"),
            Some(<ResetDocumentZoom as Action>::name_for_type())
        );
        assert_eq!(
            action_in("PdfDocument"),
            Some(<ResetDocumentZoom as Action>::name_for_type())
        );
        assert_eq!(
            action_in("Workspace"),
            Some(<HideColumns as Action>::name_for_type())
        );
    }

    #[test]
    fn whats_new_has_its_shortcut_and_resets_its_zoom_with_ctrl_zero() {
        let action_in = |chord: &str, context: &str| {
            defaults()
                .into_iter()
                .find(|binding| binding.chord.as_str() == chord && binding.context == Some(context))
                .map(|binding| binding.action.name())
        };
        assert_eq!(
            action_in("ctrl-alt-shift-u", "Workspace"),
            Some(<ShowWhatsNew as Action>::name_for_type())
        );
        assert_eq!(
            action_in("ctrl-0", "WhatsNew"),
            Some(<ResetDocumentZoom as Action>::name_for_type())
        );
    }

    #[test]
    fn f6_and_shift_f6_cycle_the_panes_and_the_old_sidebar_command_is_gone() {
        assert_eq!(
            bound_to("f6", "Workspace"),
            Some(<FocusNextPane as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("shift-f6", "Workspace"),
            Some(<FocusPreviousPane as Action>::name_for_type())
        );
        assert!(
            defaults()
                .iter()
                .all(|binding| binding.action.name() != "zenkai::FocusSidebar")
        );
    }

    #[test]
    fn the_pane_stops_have_escape_and_tab_and_the_sheet_tabs_have_left_and_right() {
        let pane_stop = [
            ("escape", <LeavePane as Action>::name_for_type()),
            ("tab", <NextPaneControl as Action>::name_for_type()),
            (
                "shift-tab",
                <PreviousPaneControl as Action>::name_for_type(),
            ),
        ];
        for (chord, action) in pane_stop {
            assert_eq!(bound_to(chord, "PaneStop"), Some(action), "{chord}");
        }
        for context in ["Sidebar", "AgentChat"] {
            assert_eq!(
                bound_to("tab", context),
                Some(<NextPaneControl as Action>::name_for_type()),
                "{context}"
            );
            assert_eq!(
                bound_to("shift-tab", context),
                Some(<PreviousPaneControl as Action>::name_for_type()),
                "{context}"
            );
        }
        assert_eq!(
            bound_to("left", "SheetTabs"),
            Some(<PreviousSheet as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("right", "SheetTabs"),
            Some(<NextSheet as Action>::name_for_type())
        );
    }

    #[test]
    fn alt_semicolon_selects_the_visible_cells_only() {
        let binding = defaults()
            .into_iter()
            .find(|binding| binding.chord.as_str() == "alt-;")
            .unwrap();
        assert_eq!(binding.context, Some("Workspace"));
        assert_eq!(
            binding.action.name(),
            <SelectVisibleCells as Action>::name_for_type()
        );
    }

    #[test]
    fn the_zoom_keys_are_bound_for_both_plus_spellings() {
        let action_of = |chord: &str| {
            defaults()
                .into_iter()
                .find(|binding| {
                    binding.chord.as_str() == chord && binding.context == Some("Workspace")
                })
                .map(|binding| binding.action.name())
        };
        let zoom_in = Some(<ZoomIn as Action>::name_for_type());
        assert_eq!(action_of("ctrl-="), zoom_in);
        assert_eq!(action_of("ctrl-+"), zoom_in);
        assert_eq!(
            action_of("ctrl--"),
            Some(<ZoomOut as Action>::name_for_type())
        );
    }

    #[test]
    fn the_grid_keeps_ctrl_minus_and_ctrl_plus_for_deleting_and_inserting() {
        let action_of = |chord: &str, context: &str| {
            defaults()
                .into_iter()
                .find(|binding| binding.chord.as_str() == chord && binding.context == Some(context))
                .map(|binding| binding.action.name())
        };
        let delete = Some(<DeleteSelection as Action>::name_for_type());
        let insert = Some(<InsertSelection as Action>::name_for_type());
        assert_eq!(action_of("ctrl--", "Grid"), delete);
        assert_eq!(action_of("ctrl-+", "Grid"), insert);
        assert_eq!(action_of("ctrl-shift-=", "Grid"), insert);
        assert_eq!(
            action_of("ctrl--", "Workspace"),
            Some(<ZoomOut as Action>::name_for_type())
        );
    }

    #[test]
    fn escape_closes_the_chart_panel_in_the_chart_open_context() {
        let action_in = |context: &str| {
            defaults()
                .into_iter()
                .find(|binding| {
                    binding.chord.as_str() == "escape" && binding.context == Some(context)
                })
                .map(|binding| binding.action.name())
        };
        assert_eq!(
            action_in("ChartOpen"),
            Some(<CloseChart as Action>::name_for_type())
        );
    }

    #[test]
    fn the_grid_keys_are_in_the_defaults_with_the_grid_context() {
        let bound = |chord: &str, action: &dyn Action| {
            defaults().into_iter().any(|binding| {
                binding.chord.as_str() == chord
                    && binding.context == Some("Grid")
                    && binding.action.name() == action.name()
            })
        };
        assert!(bound("ctrl-a", &SelectAll));
        assert!(bound("ctrl-space", &SelectColumn));
        assert!(bound("shift-space", &SelectRow));
        assert!(bound("f2", &EditCell));
        assert!(bound("f4", &CycleReference));
        assert!(bound("alt-enter", &InsertLineBreak));
        assert!(bound("enter", &ConfirmDown));
        assert!(bound("ctrl-end", &SheetEnd));
    }

    fn bound_to(chord: &str, context: &str) -> Option<&'static str> {
        defaults()
            .into_iter()
            .find(|binding| binding.chord.as_str() == chord && binding.context == Some(context))
            .map(|binding| binding.action.name())
    }

    #[test]
    fn ctrl_shift_l_filters_in_the_grid_and_still_focuses_the_chat_elsewhere() {
        assert_eq!(
            bound_to("ctrl-shift-l", "Grid"),
            Some(<ToggleAutoFilter as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("ctrl-shift-l", "Workspace"),
            Some(<FocusAgentChat as Action>::name_for_type())
        );
    }

    #[test]
    fn the_chat_also_answers_to_ctrl_alt_j_in_every_context() {
        assert_eq!(
            bound_to("ctrl-alt-j", "Workspace"),
            Some(<FocusAgentChat as Action>::name_for_type())
        );
    }

    #[test]
    fn the_first_chord_shown_for_the_chat_and_the_filter_is_the_one_to_press_here() {
        let first = |action: &str| {
            defaults()
                .into_iter()
                .find(|binding| binding.action.name() == action)
                .map(|binding| binding.chord.as_str().to_string())
        };
        assert_eq!(
            first(<FocusAgentChat as Action>::name_for_type()).as_deref(),
            Some("ctrl-alt-j")
        );
        let filter = if cfg!(target_os = "macos") {
            "cmd-shift-f"
        } else {
            "ctrl-shift-l"
        };
        assert_eq!(
            first(<ToggleAutoFilter as Action>::name_for_type()).as_deref(),
            Some(filter)
        );
    }

    #[test]
    fn alt_down_opens_the_filter_list_and_alt_up_or_escape_close_it() {
        assert_eq!(
            bound_to("alt-down", "Grid"),
            Some(<OpenFilterList as Action>::name_for_type())
        );
        let close = Some(<CloseFilterList as Action>::name_for_type());
        assert_eq!(
            bound_to("alt-up", "FilterList"),
            Some(<DismissFilterList as Action>::name_for_type())
        );
        assert_eq!(bound_to("escape", "FilterList"), close);
        assert_eq!(bound_to("escape", "FilterList > Input"), close);
    }

    #[test]
    fn escape_cancels_a_filter_being_applied_only_in_the_filtering_context() {
        assert_eq!(
            bound_to("escape", "Workspace && Filtering"),
            Some(<CancelFilter as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("escape", "Workspace"),
            Some(<DismissNotice as Action>::name_for_type())
        );
    }

    #[test]
    fn escape_cancels_a_rotation_only_in_the_rotating_context() {
        assert_eq!(
            bound_to("escape", "Workspace && Rotating"),
            Some(<CancelRotation as Action>::name_for_type())
        );
    }

    #[test]
    fn arrows_and_page_keys_step_the_orientation_dial() {
        assert_eq!(
            bound_to("up", "FormatDial"),
            Some(<FormatListUp as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("down", "FormatDial"),
            Some(<FormatListDown as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("pageup", "FormatDial"),
            Some(<FormatListPageUp as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("pagedown", "FormatDial"),
            Some(<FormatListPageDown as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("left", "FormatDial"),
            Some(<FormatListLeft as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("right", "FormatDial"),
            Some(<FormatListRight as Action>::name_for_type())
        );
    }

    #[test]
    fn arrows_home_end_step_the_alignment_lists() {
        assert_eq!(
            bound_to("up", "FormatAlignList"),
            Some(<FormatListUp as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("down", "FormatAlignList"),
            Some(<FormatListDown as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("pageup", "FormatAlignList"),
            Some(<FormatListPageUp as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("pagedown", "FormatAlignList"),
            Some(<FormatListPageDown as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("home", "FormatAlignList"),
            Some(<FormatListHome as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("end", "FormatAlignList"),
            Some(<FormatListEnd as Action>::name_for_type())
        );
    }

    #[test]
    fn the_filter_list_keys_reach_their_actions_from_the_list_and_from_search() {
        for context in ["FilterList", "FilterList > Input"] {
            assert_eq!(
                bound_to("up", context),
                Some(<FilterListUp as Action>::name_for_type())
            );
            assert_eq!(
                bound_to("down", context),
                Some(<FilterListDown as Action>::name_for_type())
            );
            assert_eq!(
                bound_to("enter", context),
                Some(<FilterListConfirm as Action>::name_for_type())
            );
            assert_eq!(
                bound_to("tab", context),
                Some(<FilterListNextStop as Action>::name_for_type())
            );
            assert_eq!(
                bound_to("shift-tab", context),
                Some(<FilterListPreviousStop as Action>::name_for_type())
            );
        }
        assert_eq!(
            bound_to("space", "FilterRows"),
            Some(<FilterListToggle as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("space", "FilterButtons"),
            Some(<FilterListConfirm as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("home", "FilterRows"),
            Some(<FilterListHome as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("end", "FilterRows"),
            Some(<FilterListEnd as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("pageup", "FilterRows"),
            Some(<FilterListPageUp as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("pagedown", "FilterRows"),
            Some(<FilterListPageDown as Action>::name_for_type())
        );
    }

    #[test]
    fn macos_turns_the_filter_on_with_cmd_shift_f() {
        let expected = if cfg!(target_os = "macos") {
            Some(<ToggleAutoFilter as Action>::name_for_type())
        } else {
            None
        };
        assert_eq!(bound_to("cmd-shift-f", "Grid"), expected);
    }

    #[test]
    fn the_close_dialog_accepts_y_to_save_and_n_to_discard() {
        let dialog_action = |chord: &str| {
            defaults()
                .into_iter()
                .find(|binding| {
                    binding.chord.as_str() == chord
                        && binding
                            .context
                            .is_some_and(|context| context.starts_with("CloseDialog"))
                })
                .map(|binding| binding.action.name())
        };
        assert_eq!(
            dialog_action("y"),
            Some(<ConfirmCloseDialog as Action>::name_for_type())
        );
        assert_eq!(
            dialog_action("n"),
            Some(<DiscardCloseDialog as Action>::name_for_type())
        );
    }

    // Windows reports Shift+digit as the shifted character with no shift flag, so the
    // chord must name that character. The symbols are what each layout types.
    #[test]
    fn every_number_format_has_a_chord_windows_types_on_the_us_and_spanish_layouts() {
        let typed = |key: &str| Keystroke {
            modifiers: Modifiers::control(),
            key: key.to_string(),
            key_char: Some(key.to_string()),
        };
        let matches = |key: &str, action: &str| {
            defaults().into_iter().any(|binding| {
                binding.action.name() == action
                    && Keystroke::parse(binding.chord.as_str()).is_ok_and(|chord| {
                        typed(key).should_match(&KeybindingKeystroke::from_keystroke(chord))
                    })
            })
        };
        let cases = [
            ("~", <FormatGeneral as Action>::name_for_type()),
            ("!", <FormatNumber as Action>::name_for_type()),
            ("$", <FormatCurrency as Action>::name_for_type()),
            ("%", <FormatPercent as Action>::name_for_type()),
            ("#", <FormatDate as Action>::name_for_type()),
            ("·", <FormatDate as Action>::name_for_type()),
        ];
        for (key, action) in cases {
            assert!(matches(key, action), "Ctrl+{key} does not reach {action}");
        }
    }

    #[test]
    fn format_painter_bindings_and_contexts_follow_precedence() {
        let bindings = defaults();
        let action_in = |chord: &str, context: &str| {
            bindings
                .iter()
                .find(|binding| binding.chord.as_str() == chord && binding.context == Some(context))
                .map(|binding| binding.action.name())
        };
        assert_eq!(
            action_in("ctrl-shift-v", "Workspace"),
            Some(<PasteValues as Action>::name_for_type())
        );
        assert_eq!(
            action_in("ctrl-shift-v", "Grid && FormatPainter"),
            Some(<PaintFormat as Action>::name_for_type())
        );
        assert_eq!(
            action_in("enter", "Grid && FormatPainter"),
            Some(<PaintFormat as Action>::name_for_type())
        );
        assert_eq!(
            action_in("ctrl-shift-c", "Grid"),
            Some(<FormatPainter as Action>::name_for_type())
        );
        assert_eq!(
            action_in("ctrl-alt-shift-c", "Grid"),
            Some(<LockFormatPainter as Action>::name_for_type())
        );

        let confirm_pos = bindings
            .iter()
            .position(|binding| {
                binding.chord.as_str() == "enter"
                    && binding.context == Some("Grid")
                    && binding.action.name() == <ConfirmDown as Action>::name_for_type()
            })
            .unwrap();
        let paint_enter_pos = bindings
            .iter()
            .position(|binding| {
                binding.chord.as_str() == "enter"
                    && binding.context == Some("Grid && FormatPainter")
                    && binding.action.name() == <PaintFormat as Action>::name_for_type()
            })
            .unwrap();
        assert!(paint_enter_pos > confirm_pos);

        let first_paint = bindings
            .iter()
            .find(|binding| binding.action.name() == <PaintFormat as Action>::name_for_type())
            .unwrap();
        assert_eq!(first_paint.chord.as_str(), "ctrl-shift-v");
    }

    #[test]
    fn the_tab_commands_have_no_default_shortcut_and_their_dialogs_have_theirs() {
        let names = |context: Option<&str>| -> Vec<&'static str> {
            defaults()
                .into_iter()
                .filter(|binding| binding.context == context)
                .map(|binding| binding.action.name())
                .collect()
        };
        for command in [
            <TabColor as Action>::name_for_type(),
            <FillDownToData as Action>::name_for_type(),
            <HideSheet as Action>::name_for_type(),
            <UnhideSheet as Action>::name_for_type(),
            <MoveOrCopySheet as Action>::name_for_type(),
        ] {
            assert!(
                !defaults()
                    .iter()
                    .any(|binding| binding.action.name() == command),
                "{command} has a default shortcut"
            );
        }
        let card = names(Some("TabColorCard"));
        for action in [
            <TabColorLeft as Action>::name_for_type(),
            <TabColorRight as Action>::name_for_type(),
            <TabColorUp as Action>::name_for_type(),
            <TabColorDown as Action>::name_for_type(),
            <TabColorHome as Action>::name_for_type(),
            <TabColorEnd as Action>::name_for_type(),
            <ApplyTabColor as Action>::name_for_type(),
            <CloseTabColor as Action>::name_for_type(),
            <FocusNextControl as Action>::name_for_type(),
            <FocusPreviousControl as Action>::name_for_type(),
        ] {
            assert!(card.contains(&action), "the card lacks {action}");
        }
        let list = names(Some("UnhideList"));
        for action in [
            <UnhideMoveUp as Action>::name_for_type(),
            <UnhideMoveDown as Action>::name_for_type(),
            <UnhideExtendUp as Action>::name_for_type(),
            <UnhideExtendDown as Action>::name_for_type(),
            <UnhideFocusUp as Action>::name_for_type(),
            <UnhideFocusDown as Action>::name_for_type(),
            <UnhideToggleRow as Action>::name_for_type(),
            <UnhideSelectAll as Action>::name_for_type(),
            <UnhideFirstRow as Action>::name_for_type(),
            <UnhideLastRow as Action>::name_for_type(),
        ] {
            assert!(list.contains(&action), "the list lacks {action}");
        }
        let toggles = defaults()
            .into_iter()
            .filter(|binding| {
                binding.context == Some("UnhideList")
                    && binding.action.name() == <UnhideToggleRow as Action>::name_for_type()
            })
            .map(|binding| binding.chord.as_str().to_string())
            .collect::<Vec<_>>();
        assert_eq!(toggles, ["space", "ctrl-space"]);
        let dialog = names(Some("UnhideDialog"));
        assert!(dialog.contains(&<CancelUnhide as Action>::name_for_type()));
        assert!(dialog.contains(&<FocusNextControl as Action>::name_for_type()));
        assert!(
            names(Some("UnhideDialog && !UnhideButton"))
                .contains(&<ConfirmUnhide as Action>::name_for_type())
        );
        let list = names(Some("MoveOrCopyList"));
        for action in [
            <MoveCopyUp as Action>::name_for_type(),
            <MoveCopyDown as Action>::name_for_type(),
            <MoveCopyFirst as Action>::name_for_type(),
            <MoveCopyLast as Action>::name_for_type(),
            <MoveCopyPageUp as Action>::name_for_type(),
            <MoveCopyPageDown as Action>::name_for_type(),
        ] {
            assert!(list.contains(&action), "the list lacks {action}");
        }
        assert!(
            names(Some("MoveOrCopyCheck")).contains(&<ToggleMoveCopy as Action>::name_for_type())
        );
        let move_copy = names(Some("MoveOrCopyDialog"));
        assert!(move_copy.contains(&<CloseMoveOrCopy as Action>::name_for_type()));
        assert!(move_copy.contains(&<FocusNextControl as Action>::name_for_type()));
        assert!(move_copy.contains(&<FocusPreviousControl as Action>::name_for_type()));
        assert!(
            names(Some("MoveOrCopyDialog && !MoveOrCopyButton"))
                .contains(&<ConfirmMoveOrCopy as Action>::name_for_type())
        );
    }

    #[test]
    fn remove_duplicates_has_no_shortcut_and_its_dialogs_have_the_keys_the_spec_lists() {
        let chords = |context: &str, action: &'static str| -> Vec<String> {
            defaults()
                .into_iter()
                .filter(|binding| {
                    binding.context == Some(context) && binding.action.name() == action
                })
                .map(|binding| binding.chord.as_str().to_string())
                .collect()
        };
        assert!(
            !defaults()
                .iter()
                .any(|binding| binding.action.name()
                    == <RemoveDuplicates as Action>::name_for_type())
        );
        let cases: [(&str, &'static str, &[&str]); 18] = [
            (
                "RemoveDuplicatesDialog",
                <CloseRemoveDuplicates as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "RemoveDuplicatesDialog",
                <FocusNextControl as Action>::name_for_type(),
                &["tab"],
            ),
            (
                "RemoveDuplicatesDialog",
                <FocusPreviousControl as Action>::name_for_type(),
                &["shift-tab"],
            ),
            (
                "RemoveDuplicatesDialog",
                <SelectAllDuplicateColumns as Action>::name_for_type(),
                &["ctrl-a"],
            ),
            (
                "RemoveDuplicatesList",
                <ApplyRemoveDuplicates as Action>::name_for_type(),
                &["enter"],
            ),
            (
                "RemoveDuplicatesHeaders",
                <ApplyRemoveDuplicates as Action>::name_for_type(),
                &["enter"],
            ),
            (
                "RemoveDuplicatesHeaders",
                <ToggleDuplicateHeaders as Action>::name_for_type(),
                &["space"],
            ),
            (
                "RemoveDuplicatesList",
                <ToggleDuplicateColumn as Action>::name_for_type(),
                &["space"],
            ),
            (
                "RemoveDuplicatesList",
                <DuplicateColumnUp as Action>::name_for_type(),
                &["up"],
            ),
            (
                "RemoveDuplicatesList",
                <DuplicateColumnDown as Action>::name_for_type(),
                &["down"],
            ),
            (
                "RemoveDuplicatesList",
                <DuplicateColumnFirst as Action>::name_for_type(),
                &["home"],
            ),
            (
                "RemoveDuplicatesList",
                <DuplicateColumnLast as Action>::name_for_type(),
                &["end"],
            ),
            (
                "RemoveDuplicatesList",
                <DuplicateColumnPageUp as Action>::name_for_type(),
                &["pageup"],
            ),
            (
                "RemoveDuplicatesList",
                <DuplicateColumnPageDown as Action>::name_for_type(),
                &["pagedown"],
            ),
            (
                "RemoveDuplicatesWarning",
                <CloseRemoveDuplicates as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "RemoveDuplicatesChoices",
                <DuplicateChoiceUp as Action>::name_for_type(),
                &["up"],
            ),
            (
                "RemoveDuplicatesChoices",
                <DuplicateChoiceDown as Action>::name_for_type(),
                &["down"],
            ),
            (
                "RemoveDuplicatesChoices",
                <ConfirmDuplicateWarning as Action>::name_for_type(),
                &["enter"],
            ),
        ];
        for (context, action, keys) in cases {
            assert_eq!(chords(context, action), keys, "{action} in {context}");
        }
        for context in ["RemoveDuplicatesDialog", "RemoveDuplicatesWarning"] {
            for action in [
                <FocusNextControl as Action>::name_for_type(),
                <FocusPreviousControl as Action>::name_for_type(),
            ] {
                assert_eq!(chords(context, action).len(), 1, "{action} in {context}");
            }
        }
    }

    #[test]
    fn text_to_columns_has_no_shortcut_and_its_dialogs_have_escape_and_tab() {
        let chords = |context: &str, action: &'static str| -> Vec<String> {
            defaults()
                .into_iter()
                .filter(|binding| {
                    binding.context == Some(context) && binding.action.name() == action
                })
                .map(|binding| binding.chord.as_str().to_string())
                .collect()
        };
        assert!(!defaults().iter().any(|binding| {
            binding.action.name() == <TextToColumns as Action>::name_for_type()
                || binding.action.name() == <CancelTextToColumns as Action>::name_for_type()
        }));
        for context in [
            "TextColumnsWizard",
            "TextColumnsAdvanced",
            "TextColumnsConfirm",
        ] {
            assert_eq!(
                chords(context, <CloseTextToColumns as Action>::name_for_type()),
                ["escape"],
                "CloseTextToColumns in {context}"
            );
            assert_eq!(
                chords(context, <FocusNextControl as Action>::name_for_type()),
                ["tab"],
                "FocusNextControl in {context}"
            );
            assert_eq!(
                chords(context, <FocusPreviousControl as Action>::name_for_type()),
                ["shift-tab"],
                "FocusPreviousControl in {context}"
            );
        }
    }

    #[test]
    fn text_to_columns_keys_follow_the_design() {
        let chords = |context: &str, action: &'static str| -> Vec<String> {
            defaults()
                .into_iter()
                .filter(|binding| {
                    binding.context == Some(context) && binding.action.name() == action
                })
                .map(|binding| binding.chord.as_str().to_string())
                .collect()
        };
        let cases: [(&str, &'static str, &[&str]); 23] = [
            (
                "TextColumnsWizard",
                <TextToColumnsDefault as Action>::name_for_type(),
                &["enter"],
            ),
            (
                "TextColumnsRuler",
                <TextToColumnsRulerLeft as Action>::name_for_type(),
                &["left"],
            ),
            (
                "TextColumnsRuler",
                <TextToColumnsRulerRight as Action>::name_for_type(),
                &["right"],
            ),
            (
                "TextColumnsRuler",
                <TextToColumnsRulerShiftLeft as Action>::name_for_type(),
                &["shift-left"],
            ),
            (
                "TextColumnsRuler",
                <TextToColumnsRulerShiftRight as Action>::name_for_type(),
                &["shift-right"],
            ),
            (
                "TextColumnsRuler",
                <TextToColumnsRulerAdd as Action>::name_for_type(),
                &["insert", "space"],
            ),
            (
                "TextColumnsRuler",
                <TextToColumnsRulerRemove as Action>::name_for_type(),
                &["delete", "backspace"],
            ),
            (
                "TextColumnsColumns",
                <TextToColumnsPrevColumn as Action>::name_for_type(),
                &["left"],
            ),
            (
                "TextColumnsColumns",
                <TextToColumnsNextColumn as Action>::name_for_type(),
                &["right"],
            ),
            (
                "TextColumnsColumns",
                <TextToColumnsFirstColumn as Action>::name_for_type(),
                &["home"],
            ),
            (
                "TextColumnsColumns",
                <TextToColumnsLastColumn as Action>::name_for_type(),
                &["end"],
            ),
            (
                "TextColumnsColumns",
                <TextToColumnsRowsUp as Action>::name_for_type(),
                &["up"],
            ),
            (
                "TextColumnsColumns",
                <TextToColumnsRowsDown as Action>::name_for_type(),
                &["down"],
            ),
            (
                "TextColumnsCombo",
                <TextToColumnsOpenList as Action>::name_for_type(),
                &["down", "alt-down"],
            ),
            (
                "TextColumnsComboOpen",
                <TextToColumnsListUp as Action>::name_for_type(),
                &["up"],
            ),
            (
                "TextColumnsComboOpen",
                <TextToColumnsListDown as Action>::name_for_type(),
                &["down"],
            ),
            (
                "TextColumnsComboOpen",
                <TextToColumnsListFirst as Action>::name_for_type(),
                &["home"],
            ),
            (
                "TextColumnsComboOpen",
                <TextToColumnsListLast as Action>::name_for_type(),
                &["end"],
            ),
            (
                "TextColumnsComboOpen",
                <TextToColumnsPickListItem as Action>::name_for_type(),
                &["enter"],
            ),
            (
                "TextColumnsComboOpen",
                <TextToColumnsCloseList as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "TextColumnsDelimiters",
                <TextToColumnsFocusPrevious as Action>::name_for_type(),
                &["left", "up"],
            ),
            (
                "TextColumnsDelimiters",
                <TextToColumnsFocusNext as Action>::name_for_type(),
                &["right", "down"],
            ),
            (
                "TextColumnsDelimiters",
                <TextToColumnsDefault as Action>::name_for_type(),
                &[],
            ),
        ];
        for (context, action, keys) in cases {
            assert_eq!(chords(context, action), keys, "{action} in {context}");
        }
    }

    #[test]
    fn error_options_open_on_excel_chord_and_convert_without_a_shortcut() {
        let chords = |context: &str, action: &'static str| -> Vec<String> {
            defaults()
                .into_iter()
                .filter(|binding| {
                    binding.context == Some(context) && binding.action.name() == action
                })
                .map(|binding| binding.chord.as_str().to_string())
                .collect()
        };
        assert_eq!(
            chords("Grid", <OpenErrorOptions as Action>::name_for_type()),
            ["alt-shift-f10"]
        );
        assert!(!defaults().iter().any(|binding| binding.action.name()
            == <ConvertToNumber as Action>::name_for_type()
            && binding.context == Some("Workspace")));
        assert!(!defaults().iter().any(|binding| binding.action.name()
            == <IgnoreError as Action>::name_for_type()
            && binding.context == Some("Workspace")));
        for (action, keys) in [
            (
                <ConvertToNumber as Action>::name_for_type(),
                vec!["c".to_string()],
            ),
            (
                <IgnoreError as Action>::name_for_type(),
                vec!["i".to_string(), "o".to_string()],
            ),
            (
                <CloseErrorOptions as Action>::name_for_type(),
                vec!["escape".to_string()],
            ),
            (
                <ErrorMenuUp as Action>::name_for_type(),
                vec!["up".to_string()],
            ),
            (
                <ErrorMenuDown as Action>::name_for_type(),
                vec!["down".to_string()],
            ),
            (
                <ErrorMenuHome as Action>::name_for_type(),
                vec!["home".to_string()],
            ),
            (
                <ErrorMenuEnd as Action>::name_for_type(),
                vec!["end".to_string()],
            ),
            (
                <ActivateErrorItem as Action>::name_for_type(),
                vec!["enter".to_string()],
            ),
        ] {
            assert_eq!(chords("ErrorMenu", action), keys, "{action}");
        }
        let model = crate::keymap::Model::build();
        let command = model
            .command(<OpenErrorOptions as Action>::name_for_type())
            .unwrap();
        assert!(
            command.home().is_some(),
            "the chord can be bound in Settings"
        );
    }

    #[test]
    fn escape_cancels_a_running_conversion_only_in_the_converting_context() {
        assert_eq!(
            bound_to("escape", "Workspace && Converting"),
            Some(<CancelConvert as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("escape", "Workspace"),
            Some(<DismissNotice as Action>::name_for_type())
        );
        let model = crate::keymap::Model::build();
        let command = model
            .command(<CancelConvert as Action>::name_for_type())
            .unwrap();
        assert!(command.home().is_none());
        let keys: Vec<String> = model
            .default_keys(command)
            .iter()
            .map(|chord| chord.as_str().to_string())
            .collect();
        assert_eq!(keys, ["escape"]);
    }

    #[test]
    fn conditional_formatting_has_no_shortcut_and_its_dialogs_have_the_keys_the_design_lists() {
        let chords = |context: &str, action: &'static str| -> Vec<String> {
            defaults()
                .into_iter()
                .filter(|binding| {
                    binding.context == Some(context) && binding.action.name() == action
                })
                .map(|binding| binding.chord.as_str().to_string())
                .collect()
        };
        for action in [
            <CondGreaterThan as Action>::name_for_type(),
            <CondLessThan as Action>::name_for_type(),
            <CondBetween as Action>::name_for_type(),
            <CondEqual as Action>::name_for_type(),
            <CondTextContains as Action>::name_for_type(),
            <CondDuplicates as Action>::name_for_type(),
            <ClearCondRules as Action>::name_for_type(),
        ] {
            assert!(
                !defaults()
                    .iter()
                    .any(|binding| binding.action.name() == action),
                "{action}"
            );
        }
        let cases: [(&str, &'static str, &[&str]); 13] = [
            (
                "CondFmtDialog",
                <CloseCondFmt as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "CondFmtDialog",
                <FocusNextControl as Action>::name_for_type(),
                &["tab"],
            ),
            (
                "CondFmtDialog",
                <FocusPreviousControl as Action>::name_for_type(),
                &["shift-tab"],
            ),
            (
                "CondFmtAlert",
                <CloseCondFmt as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "CondFmtCombo",
                <OpenCondFmtList as Action>::name_for_type(),
                &["enter", "space", "down", "alt-down"],
            ),
            (
                "CondFmtComboOpen",
                <CondFmtListUp as Action>::name_for_type(),
                &["up"],
            ),
            (
                "CondFmtComboOpen",
                <CondFmtListDown as Action>::name_for_type(),
                &["down"],
            ),
            (
                "CondFmtComboOpen",
                <CondFmtListFirst as Action>::name_for_type(),
                &["home"],
            ),
            (
                "CondFmtComboOpen",
                <CondFmtListLast as Action>::name_for_type(),
                &["end"],
            ),
            (
                "CondFmtComboOpen",
                <PickCondFmtListItem as Action>::name_for_type(),
                &["enter", "space"],
            ),
            (
                "CondFmtComboOpen",
                <CloseCondFmtList as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "CondFmtAlert",
                <FocusNextControl as Action>::name_for_type(),
                &["tab"],
            ),
            (
                "CondFmtAlert",
                <FocusPreviousControl as Action>::name_for_type(),
                &["shift-tab"],
            ),
        ];
        for (context, action, keys) in cases {
            assert_eq!(chords(context, action), keys, "{action} in {context}");
        }
    }

    #[test]
    fn ctrl_shift_f_opens_format_cells_on_the_font_tab_and_ctrl_1_keeps_its_command() {
        let bindings = defaults();
        let action_of = |chord: &str, context: &str| {
            let mut found = bindings
                .iter()
                .filter(|binding| {
                    binding.chord.as_str() == chord && binding.context == Some(context)
                })
                .map(|binding| binding.action.name());
            let first = found.next();
            assert_eq!(found.next(), None, "{chord} is bound twice in {context}");
            first
        };
        assert_eq!(
            action_of("ctrl-shift-f", "Workspace"),
            Some(<FormatCellsFont as Action>::name_for_type())
        );
        assert_eq!(
            action_of("ctrl-1", "Workspace"),
            Some(<FormatCells as Action>::name_for_type())
        );
        assert!(
            !bindings
                .iter()
                .any(|binding| binding.chord.as_str() == "ctrl-shift-f"
                    && binding.action.name() != <FormatCellsFont as Action>::name_for_type()),
            "Ctrl+Shift+F is bound to something else too"
        );
    }

    #[test]
    fn the_format_dialog_changes_tab_on_its_own_context_only() {
        let bindings = defaults();
        let chords = |action: &'static str| -> Vec<(String, Option<&'static str>)> {
            bindings
                .iter()
                .filter(|binding| binding.action.name() == action)
                .map(|binding| (binding.chord.as_str().to_string(), binding.context))
                .collect()
        };
        let in_dialog = |keys: &[&str]| -> Vec<(String, Option<&'static str>)> {
            keys.iter()
                .map(|key| (key.to_string(), Some("FormatDialog")))
                .collect()
        };
        let mut next = chords(<NextFormatTab as Action>::name_for_type());
        next.sort();
        let mut expected = in_dialog(&["ctrl-pagedown", "ctrl-tab"]);
        expected.sort();
        assert_eq!(next, expected);
        let mut previous = chords(<PreviousFormatTab as Action>::name_for_type());
        previous.sort();
        let mut expected = in_dialog(&["ctrl-pageup", "ctrl-shift-tab"]);
        expected.sort();
        assert_eq!(previous, expected);
        assert_eq!(
            bound_to("left", "FormatTabStrip"),
            Some(<FormatListLeft as Action>::name_for_type())
        );
        assert_eq!(
            bound_to("right", "FormatTabStrip"),
            Some(<FormatListRight as Action>::name_for_type())
        );
    }

    #[test]
    fn enter_applies_the_format_dialog_except_on_its_buttons_and_the_colour_button() {
        let bindings = defaults();
        let enter = |context: &str| {
            bindings
                .iter()
                .find(|binding| {
                    binding.chord.as_str() == "enter" && binding.context == Some(context)
                })
                .map(|binding| binding.action.name())
        };
        assert_eq!(
            enter("FormatDialog && !FormatButton"),
            Some(<ApplyNumberFormat as Action>::name_for_type())
        );
        assert_eq!(enter("FormatDialog"), None);
        assert_eq!(
            enter("FormatColorButton"),
            Some(<OpenFormatColor as Action>::name_for_type())
        );
        assert_eq!(
            enter("FormatColorCard"),
            Some(<ApplyFormatColor as Action>::name_for_type())
        );
    }

    #[test]
    fn the_format_lists_take_page_keys_where_their_arrows_are_bound() {
        let bindings = defaults();
        let action_in = |chord: &str, context: &str| {
            bindings
                .iter()
                .find(|binding| binding.chord.as_str() == chord && binding.context == Some(context))
                .map(|binding| binding.action.name())
        };
        for context in ["FormatStyleList", "FormatColorCard"] {
            assert_eq!(
                action_in("pageup", context),
                Some(<FormatListPageUp as Action>::name_for_type()),
                "{context}"
            );
            assert_eq!(
                action_in("pagedown", context),
                Some(<FormatListPageDown as Action>::name_for_type()),
                "{context}"
            );
        }
    }

    #[test]
    fn paste_special_opens_on_ctrl_alt_v_and_its_dialog_has_the_keys_the_design_lists() {
        let chords = |context: &str, action: &'static str| -> Vec<String> {
            defaults()
                .into_iter()
                .filter(|binding| {
                    binding.context == Some(context) && binding.action.name() == action
                })
                .map(|binding| binding.chord.as_str().to_string())
                .collect()
        };
        let cases: [(&str, &'static str, &[&str]); 17] = [
            (
                "Workspace",
                <PasteSpecial as Action>::name_for_type(),
                &["ctrl-alt-v"],
            ),
            (
                "PasteSpecialDialog",
                <ClosePasteSpecial as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "PasteSpecialDialog",
                <FocusNextControl as Action>::name_for_type(),
                &["tab"],
            ),
            (
                "PasteSpecialDialog",
                <FocusPreviousControl as Action>::name_for_type(),
                &["shift-tab"],
            ),
            (
                "PasteSpecialGroup",
                <PasteSpecialUp as Action>::name_for_type(),
                &["up"],
            ),
            (
                "PasteSpecialGroup",
                <PasteSpecialDown as Action>::name_for_type(),
                &["down"],
            ),
            (
                "PasteSpecialGroup",
                <ApplyPasteSpecial as Action>::name_for_type(),
                &["enter"],
            ),
            (
                "PasteSpecialTranspose",
                <TogglePasteSpecialTranspose as Action>::name_for_type(),
                &["space"],
            ),
            (
                "PasteSpecialOperation",
                <PasteSpecialOperationUp as Action>::name_for_type(),
                &["up"],
            ),
            (
                "PasteSpecialOperation",
                <PasteSpecialOperationDown as Action>::name_for_type(),
                &["down"],
            ),
            (
                "PasteSpecialOperation",
                <ApplyPasteSpecial as Action>::name_for_type(),
                &["enter"],
            ),
            (
                "PasteSpecialSkipBlanks",
                <TogglePasteSpecialSkipBlanks as Action>::name_for_type(),
                &["space"],
            ),
            (
                "PasteSpecialSkipBlanks",
                <ApplyPasteSpecial as Action>::name_for_type(),
                &["enter"],
            ),
            (
                "PasteSpecialWarning",
                <ClosePasteSpecialWarning as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "PasteSpecialWarning",
                <FocusNextControl as Action>::name_for_type(),
                &["tab"],
            ),
            (
                "PasteSpecialWarning",
                <FocusPreviousControl as Action>::name_for_type(),
                &["shift-tab"],
            ),
            (
                "Workspace && PastingSpecial",
                <CancelPasteSpecial as Action>::name_for_type(),
                &["escape"],
            ),
        ];
        for (context, action, keys) in cases {
            assert_eq!(chords(context, action), keys, "{action} in {context}");
        }
        assert_eq!(
            chords(
                "PasteSpecialTranspose",
                <ApplyPasteSpecial as Action>::name_for_type()
            ),
            ["enter"]
        );
        let on_ctrl_alt_v: Vec<&'static str> = defaults()
            .into_iter()
            .filter(|binding| binding.chord.as_str() == "ctrl-alt-v")
            .map(|binding| binding.action.name())
            .collect();
        assert_eq!(on_ctrl_alt_v, [<PasteSpecial as Action>::name_for_type()]);
    }

    #[test]
    fn goal_seek_has_no_shortcut_and_every_step_of_its_dialogs_is_reachable_from_the_keyboard() {
        let chords = |context: &str, action: &'static str| -> Vec<String> {
            defaults()
                .into_iter()
                .filter(|binding| {
                    binding.context == Some(context) && binding.action.name() == action
                })
                .map(|binding| binding.chord.as_str().to_string())
                .collect()
        };
        assert!(
            !defaults()
                .iter()
                .any(|binding| binding.action.name() == <GoalSeek as Action>::name_for_type())
        );
        let cases: [(&str, &'static str, &[&str]); 7] = [
            (
                "GoalSeekDialog",
                <CloseGoalSeek as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "GoalSeekDialog",
                <FocusNextControl as Action>::name_for_type(),
                &["tab"],
            ),
            (
                "GoalSeekDialog",
                <FocusPreviousControl as Action>::name_for_type(),
                &["shift-tab"],
            ),
            (
                "GoalSeekStatus",
                <CloseGoalSeek as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "GoalSeekStatus",
                <FocusNextControl as Action>::name_for_type(),
                &["tab"],
            ),
            (
                "GoalSeekStatus",
                <FocusPreviousControl as Action>::name_for_type(),
                &["shift-tab"],
            ),
            (
                "GoalSeekSolving",
                <CloseGoalSeek as Action>::name_for_type(),
                &["escape"],
            ),
        ];
        for (context, action, keys) in cases {
            assert_eq!(chords(context, action), keys, "{action} in {context}");
        }
    }

    #[test]
    fn fill_series_has_no_shortcut_and_every_step_of_its_dialog_is_reachable_from_the_keyboard() {
        let chords = |context: &str, action: &'static str| -> Vec<String> {
            defaults()
                .into_iter()
                .filter(|binding| {
                    binding.context == Some(context) && binding.action.name() == action
                })
                .map(|binding| binding.chord.as_str().to_string())
                .collect()
        };
        assert!(
            !defaults()
                .iter()
                .any(|binding| binding.action.name() == <FillSeries as Action>::name_for_type())
        );
        let cases: [(&str, &'static str, &[&str]); 11] = [
            (
                "FillSeriesDialog",
                <CloseFillSeries as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "FillSeriesDialog",
                <FocusNextControl as Action>::name_for_type(),
                &["tab"],
            ),
            (
                "FillSeriesDialog",
                <FocusPreviousControl as Action>::name_for_type(),
                &["shift-tab"],
            ),
            (
                "FillSeriesAxis",
                <ApplyFillSeries as Action>::name_for_type(),
                &["enter"],
            ),
            (
                "FillSeriesUnit",
                <ApplyFillSeries as Action>::name_for_type(),
                &["enter"],
            ),
            (
                "FillSeriesWarning",
                <CloseFillSeries as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "FillSeriesWarning",
                <FocusNextControl as Action>::name_for_type(),
                &["tab"],
            ),
            (
                "FillSeriesWarning",
                <FocusPreviousControl as Action>::name_for_type(),
                &["shift-tab"],
            ),
            (
                "FillSeriesAxis",
                <FillSeriesAxisPrevious as Action>::name_for_type(),
                &["up", "left"],
            ),
            (
                "FillSeriesKind",
                <FillSeriesKindNext as Action>::name_for_type(),
                &["down", "right"],
            ),
            (
                "Workspace && FillingSeries",
                <CancelFillSeries as Action>::name_for_type(),
                &["escape"],
            ),
        ];
        for (context, action, keys) in cases {
            assert_eq!(chords(context, action), keys, "{action} in {context}");
        }
    }

    #[test]
    fn the_find_bar_keeps_its_two_shortcuts_and_adds_only_escape_and_tab() {
        let chords = |context: &str, action: &'static str| -> Vec<String> {
            defaults()
                .into_iter()
                .filter(|binding| {
                    binding.context == Some(context)
                        && binding.action.name() == action
                        && !binding.chord.as_str().starts_with("cmd-")
                })
                .map(|binding| binding.chord.as_str().to_string())
                .collect()
        };
        for action in [
            <FindNext as Action>::name_for_type(),
            <FindPrevious as Action>::name_for_type(),
            <ReplaceMatch as Action>::name_for_type(),
            <ReplaceAllMatches as Action>::name_for_type(),
            <FindAll as Action>::name_for_type(),
            <ToggleFindOptions as Action>::name_for_type(),
            <CancelFind as Action>::name_for_type(),
        ] {
            assert!(
                !defaults()
                    .iter()
                    .any(|binding| binding.action.name() == action),
                "{action}"
            );
        }
        let cases: [(&str, &'static str, &[&str]); 5] = [
            ("Workspace", <Find as Action>::name_for_type(), &["ctrl-f"]),
            (
                "Workspace",
                <Replace as Action>::name_for_type(),
                &["ctrl-h"],
            ),
            (
                "FindBar",
                <CloseFind as Action>::name_for_type(),
                &["escape"],
            ),
            (
                "FindBar",
                <FocusNextControl as Action>::name_for_type(),
                &["tab"],
            ),
            (
                "FindBar",
                <FocusPreviousControl as Action>::name_for_type(),
                &["shift-tab"],
            ),
        ];
        for (context, action, keys) in cases {
            assert_eq!(chords(context, action), keys, "{action} in {context}");
        }
    }

    #[test]
    fn trace_jumps_use_excels_bracket_shortcuts() {
        let chords = |action: &'static str| -> Vec<String> {
            defaults()
                .into_iter()
                .filter(|binding| {
                    binding.context == Some("Workspace") && binding.action.name() == action
                })
                .map(|binding| binding.chord.as_str().to_string())
                .collect()
        };
        assert_eq!(
            chords(<SelectPrecedents as Action>::name_for_type()),
            ["ctrl-["]
        );
        assert_eq!(
            chords(<SelectDependents as Action>::name_for_type()),
            ["ctrl-]"]
        );
    }
}

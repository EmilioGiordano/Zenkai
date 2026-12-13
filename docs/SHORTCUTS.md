# Keyboard Shortcuts

This document lists keyboard shortcuts for Zenkai, organized by the command palette groups:
File, Edit, Format, Insert, and View.

Shortcuts are taken from `crates/app/src/keymap/defaults.rs`. Each row's chord
appears in that file. Shortcuts that work in the grid and workspace are listed
in the tables below; dialog-only shortcuts (Paste Special, Format Cells, and
similar) are in the "Dialog-only shortcuts" table at the bottom.

## macOS note

On macOS, the filter toggle uses **⌘⇧F** instead of **Ctrl⇧L**. All other
shortcuts use the same chords as listed.

## File

| Command | Shortcut | Notes |
| ------- | -------- | ----- |
| New workbook | `ctrl-n` | |
| Open… | `ctrl-o` | |
| Save | `ctrl-s` | |
| Save As… | `f12` | Also `ctrl-shift-s` |
| Save As… | `ctrl-shift-s` | |
| Cancel CSV export | `ctrl-alt-.` | |
| Close window | `alt-f4` | |
| Quit Zenkai | `ctrl-shift-q` | |
| Search files | `ctrl-e` | Replaces Excel's Flash Fill |

## Edit

| Command | Shortcut | Notes |
| ------- | -------- | ----- |
| Undo | `ctrl-z` | |
| Redo | `ctrl-y` | |
| Copy | `ctrl-c` | |
| Cut | `ctrl-x` | |
| Paste | `ctrl-v` | |
| Paste values | `ctrl-shift-v` | |

## Format

| Command | Shortcut | Notes |
| ------- | -------- | ----- |
| Toggle bold | `ctrl-b` | |
| Toggle italic | `ctrl-i` | |
| Toggle underline | `ctrl-u` | |
| Toggle strikethrough | `ctrl-5` | |
| Format general | `ctrl-~` | |
| Format number | `ctrl-!` | |
| Format currency | `ctrl-$` | |
| Format percent | `ctrl-%` | |
| Format date | `ctrl-#` | |
| Grow font | `ctrl-=` | |
| Shrink font | `ctrl--` | Also deletes selection in Grid context |
| Align left | (unassigned in grid) | |
| Align center | (unassigned in grid) | |
| Align right | (unassigned in grid) | |
| Format cells… | `ctrl-1` | Opens format dialog |
| Format cells: Font… | `ctrl-shift-f` | |
| Increase font size | (unassigned) | |
| Decrease font size | (unassigned) | |
| Wrap text | (unassigned in grid) | |
| Shrink to fit | (unassigned in grid) | |
| Border outside | (unassigned in grid) | |
| Automatic font color | (unassigned in grid) | |

## Insert

| Command | Shortcut | Notes |
| ------- | -------- | ----- |
| Insert rows above | (unassigned in grid) | |
| Insert columns to the left | (unassigned in grid) | |
| Hide rows | `ctrl-9` | |
| Hide columns | `ctrl-0` | |
| Unhide rows | `ctrl-(` | |
| Unhide columns | `ctrl-)` | |
| New sheet | `shift-f11` | |
| Move sheet left | (unassigned in grid) | |
| Move sheet right | (unassigned in grid) | |
| Duplicate sheet | (unassigned in grid) | |
| Tab color… | (unassigned in grid) | |

## View

| Command | Shortcut | Notes |
| ------- | -------- | ----- |
| Zoom in | `ctrl-=` / `ctrl-+` | |
| Zoom out | `ctrl--` | |
| Reset zoom | `ctrl-0` | In workbook; `ctrl-0` in Markdown/PDF tabs resets document zoom |
| Toggle formulas | `` ` `` (ctrl-grave) | |
| Gridlines | (unassigned in palette) | Shown/hide via command palette |
| Formula bar | (unassigned in palette) | Shown/hide via command palette |
| Headings | (unassigned in palette) | Shown/hide via command palette |
| Freeze panes | (unassigned in grid) | |
| Freeze top row | (unassigned in grid) | |
| Freeze first column | (unassigned in grid) | |
| Next sheet | `ctrl-pagedown` | |
| Previous sheet | `ctrl-pageup` | |
| Select theme… | `ctrl-alt-t` | |
| Toggle theme | `ctrl-alt-shift-u` | Shows whats new; toggles light/dark/high contrast |
| Toggle diagnostics | `ctrl-shift-d` | |
| Show messages | `ctrl-shift-j` | |

## Dialog-only shortcuts

These shortcuts open dialogs; they are listed here for completeness. Each chord
appears in `crates/app/src/keymap/defaults.rs`.

| Command | Shortcut | Notes |
| ------- | -------- | ----- |
| Paste special… | `ctrl-alt-v` | Opens Paste Special dialog |
| Format cells… | `ctrl-1` | Opens Format Cells dialog |
| Format cells: Font… | `ctrl-shift-f` | Opens Font tab of Format Cells |
| Cancel export | `ctrl-alt-.` | Cancels CSV export dialog |
| Open error options | `alt-shift-f10` | Opens error options dialog |
| Paste values | `ctrl-shift-v` | (also listed in Edit; works in grid) |
| Go to… | `f5` | Jumps to cell reference |
| Insert date | `ctrl-;` | |
| Insert time | `ctrl-shift-;` | |
| Close go to | `escape` | (in NameBox context) |
| Close find | `escape` | (in FindBar context) |
| Cancel formula bar | `escape` | (in FormulaBar context) |
| Close palette | `escape` | (in Palette context) |
| Cancel theme picker | `escape` | (in ThemePicker context) |
| Close search | `escape` | (in SearchOverlay context) |
| Close settings | `escape` | (in SettingsWindow context) |
| Close messages | `escape` | (in MessagesPanel context) |
| Close chart | `escape` | (in ChartOpen context) |
| Cancel open | `escape` | (in Workspace && Opening) |
| Cancel filter | `escape` | (in Workspace && Filtering) |
| Cancel rotation | `escape` | (in Workspace && Rotating) |
| Cancel convert | `escape` | (in Workspace && Converting) |
| Cancel conditional formatting | `escape` | (in CondFmtDialog context) |
| Cancel text to columns | `escape` | (in TextColumnsWizard context) |
| Cancel remove duplicates | `escape` | (in RemoveDuplicatesDialog context) |
| Cancel fill series | `escape` | (in FillSeriesDialog context) |
| Close goal seek | `escape` | (in GoalSeekDialog context) |
| Close remove duplicates warning | `escape` | (in RemoveDuplicatesWarning context) |
| Close conditional formatting alert | `escape` | (in CondFmtAlert context) |
| Close format dialog | `escape` | (in FormatDialog context) |
| Close line size dialog | `escape` | (in LineSizeDialog context) |
| Close remove duplicates dialog | `escape` | (in RemoveDuplicatesDialog context) |
| Close format color | `escape` | (in FormatColorCard context) |
| Close pdf find | `escape` | (in PdfFindBar context) |
| Close pdf outline | `escape` | (in PdfOutline context) |
| Cancel agent change | `escape` | (in AgentApproval context) |
| Deny agent change | `escape` | (in AgentApproval context) |
| Dismiss notice | `escape` | (in NoticeCard context) |
| Cancel update | `alt-c` | (in NoticeCard context) |
| Restart to update | `alt-r` | (in NoticeCard context) |
| Open releases | `alt-o` | (in NoticeCard context) |
| Open install page | `alt-i` | (in NoticeCard context) |
| Deny agent change | `alt-n` | (in AgentApproval context) |
| Close chat menu | `escape` | (in AgentChat && Menu) |
| Close chat menu | `escape` | (in AgentChat && Menu) |
| Slash close | `escape` | (in Slash > Input) |
| Cancel generate | `escape` | (in GenerateDialog) |
| Cancel agent launch | `escape` | (in AgentLaunchGate) |
| Decline agent launch | `escape` | (in AgentLaunchGate) |
| Close remove duplicates warning | `escape` | (in RemoveDuplicatesWarning) |
| Close format color | `escape` | (in FormatColorCard) |
| Close format dialog | `escape` | (in FormatDialog) |
| Close line size dialog | `escape` | (in LineSizeDialog) |
| Close remove duplicates dialog | `escape` | (in RemoveDuplicatesDialog) |
| Close conditional formatting | `escape` | (in CondFmtDialog) |
| Close conditional formatting alert | `escape` | (in CondFmtAlert) |
| Close text to columns | `escape` | (in TextColumnsWizard) |
| Close goal seek | `escape` | (in GoalSeekDialog) |
| Close messages | `escape` | (in MessagesPanel) |
| Close pdf find | `escape` | (in PdfFindBar) |
| Close pdf outline | `escape` | (in PdfOutline) |
| Close settings | `escape` | (in SettingsWindow) |
| Close messages | `escape` | (in MessagesPanel) |
| Close search | `escape` | (in SearchOverlay) |
| Close find | `escape` | (in FindBar) |
| Close formula bar | `escape` | (in FormulaBar) |
| Close palette | `escape` | (in Palette) |
| Close theme picker | `escape` | (in ThemePicker) |
| Cancel open | `escape` | (in Workspace && Opening) |
| Cancel filter | `escape` | (in Workspace && Filtering) |
| Cancel rotation | `escape` | (in Workspace && Rotating) |
| Cancel convert | `escape` | (in Workspace && Converting) |
| Escape close | many | See above |

**Note:** The `escape` key closes many dialogs. Each instance above appears in
`defaults.rs` with a specific context label.

---

*Generated from `crates/app/src/keymap/defaults.rs` and `crates/i18n/locales/en.properties`.*
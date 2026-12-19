# Changelog

All notable changes to Zenkai are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.3]

### Large files

- Filtering a table of a million rows takes under a second instead of about 7, and the grid
  scrolls smoothly over the filtered rows: each wheel step costs about 2 ms instead of up to
  3.7 s. The scrollbar counts the rows the filter shows, OK on a filter list you did not
  change filters nothing, and only SUBTOTAL formulas recalculate when rows are shown or
  hidden ([#460](https://github.com/EmilioGiordano/Zenkai/issues/460)).
- Select Current Region (Ctrl+*), Quick Sort, Remove Duplicates and Generate Data find the
  whole table when it has more than a million rows
  ([#464](https://github.com/EmilioGiordano/Zenkai/issues/464)).

### New in the spreadsheet

- AutoFilter (Ctrl+Shift+L): filter buttons on the header row, each with a searchable list of
  values, Select All, sorting and Clear filter. Editing, filling, copying and the status bar
  totals act on the visible rows only, and a filter made in Excel is kept
  ([#340](https://github.com/EmilioGiordano/Zenkai/issues/340)). The agent chat moves to
  Ctrl+Alt+J while the grid has the focus.
- Conditional formatting, Highlight Cells Rules: Greater Than, Less Than, Between, Equal To,
  Text that Contains and Duplicate Values, with a live preview, and Clear Rules. Rules Zenkai
  does not support are kept in the file
  ([#421](https://github.com/EmilioGiordano/Zenkai/issues/421)).
- Paste Special (Ctrl+Alt+V): All, Formulas, Values or Formats, Transpose, Skip blanks and
  the Add, Subtract, Multiply and Divide operations
  ([#383](https://github.com/EmilioGiordano/Zenkai/issues/383),
  [#419](https://github.com/EmilioGiordano/Zenkai/issues/419)).
- Text to Columns: Excel's three-step wizard, by delimiter or fixed width, with a format for
  each column ([#413](https://github.com/EmilioGiordano/Zenkai/issues/413)).
- Remove Duplicates, Goal Seek and Fill Series (Linear, Growth, Date and AutoFill)
  ([#362](https://github.com/EmilioGiordano/Zenkai/issues/362),
  [#381](https://github.com/EmilioGiordano/Zenkai/issues/381),
  [#420](https://github.com/EmilioGiordano/Zenkai/issues/420)).
- AutoSum split button (Alt+=) with Sum, Average, Count Numbers, Max and Min, filling the
  totals of a whole selection at once
  ([#363](https://github.com/EmilioGiordano/Zenkai/issues/363)).
- Format Painter, single or locked for several ranges
  ([#364](https://github.com/EmilioGiordano/Zenkai/issues/364)).
- Format Cells gains a Font tab (Ctrl+Shift+F) and an Alignment tab with text orientation,
  from 90 degrees up to 90 down or vertical; the same orientations are in the toolbar
  ([#384](https://github.com/EmilioGiordano/Zenkai/issues/384),
  [#418](https://github.com/EmilioGiordano/Zenkai/issues/418)).
- Align top, middle and bottom, Shrink to fit and Center Across Selection
  ([#382](https://github.com/EmilioGiordano/Zenkai/issues/382),
  [#385](https://github.com/EmilioGiordano/Zenkai/issues/385)).
- Row Height, Column Width and AutoFit, also from the row and column header menus, which
  gain Hide and Unhide ([#338](https://github.com/EmilioGiordano/Zenkai/issues/338)).
- Sheet tabs: Tab color, Hide and Unhide
  ([#337](https://github.com/EmilioGiordano/Zenkai/issues/337)).
- Numbers stored as text show a green triangle with Convert to Number and Ignore Error
  ([#422](https://github.com/EmilioGiordano/Zenkai/issues/422)).
- Select Visible Cells Only (Alt+;), so a copy skips hidden rows and columns
  ([#339](https://github.com/EmilioGiordano/Zenkai/issues/339)).
- Ctrl+[ and Ctrl+] select a cell's direct precedents and dependents
  ([#423](https://github.com/EmilioGiordano/Zenkai/issues/423)).
- Double-clicking the fill handle fills down to the end of the neighbouring column, and Ctrl
  while dragging it switches between copying and continuing a series
  ([#386](https://github.com/EmilioGiordano/Zenkai/issues/386)).
- Gridlines, Headings and the Formula Bar can be turned off, and a file saved with them off
  opens that way ([#335](https://github.com/EmilioGiordano/Zenkai/issues/335)).
- Commands work on every area of a multiple selection, and the ones Excel refuses say "This
  action won't work on multiple selections."
  ([#461](https://github.com/EmilioGiordano/Zenkai/issues/461)).
- Opening a CSV, columns can be set to Text, and columns with leading zeros or more than 15
  digits are set to Text by themselves, so IDs stay exactly as written
  ([#333](https://github.com/EmilioGiordano/Zenkai/issues/333)).
- AutoFilter: Ctrl+Shift+L (Cmd+Shift+F on macOS) and Data > Filter in the command palette turn
  filter buttons on the header row of the current region or the selection. Each button opens a
  list of the column's values with search, Select All, Sort A to Z and Z to A, and Clear filter;
  filtered rows hide, row numbers turn blue and the status bar says "N of M records found".
  Typing, Delete, Fill, Copy, Cut, single-value Paste and the status bar totals touch the
  visible rows only, and pasting several rows into hidden ones is refused. A filter made in
  Excel opens filtered and is kept when the file is saved
  ([#340](https://github.com/EmilioGiordano/Zenkai/issues/340)).
- Ctrl+Shift+L now filters while the grid has the focus, so the agent chat also answers to
  the new Ctrl+Alt+J in every context; Ctrl+Shift+L still focuses the chat anywhere outside
  the grid ([#340](https://github.com/EmilioGiordano/Zenkai/issues/340)).
- Remove duplicates… (command palette, cell and header menus) deletes the rows of a table
  that repeat the checked columns, as Excel's Data > Remove Duplicates does: the first row
  is kept, the rows below move up, and the comparison is by the values shown, ignoring case.
  A dialog picks the columns and whether the first row is a header, data next to a
  selection asks first, and it is one undo step that says how many rows went and how many
  remain ([#362](https://github.com/EmilioGiordano/Zenkai/issues/362)).
- Running Row height… or Column width… (and every other dialog-opening command) from the
  command palette closes the palette as the dialog opens, so the dialog keeps the
  focus and Esc or the next click no longer lands on a stale palette
  ([#370](https://github.com/EmilioGiordano/Zenkai/issues/370),
  [#387](https://github.com/EmilioGiordano/Zenkai/issues/387)).
- Every edit's undo step is kept in memory once instead of twice, so a large Format Painter
  paint or Remove Duplicates no longer holds a second copy of its changes for as long as the
  workbook is open ([#376](https://github.com/EmilioGiordano/Zenkai/issues/376)).
- Align top, Align middle and Align bottom join the toolbar next to the horizontal ones,
  and Shrink to fit scales the text down to the cell width instead of overflowing into the
  neighbour or showing `####`. Both save to the file, undo in one step and repeat with F4;
  Wrap and Shrink exclude each other, and vertical Justify and Distributed from a file keep
  working with no button pressed
  ([#382](https://github.com/EmilioGiordano/Zenkai/issues/382)).
- F6 and Shift+F6 move the keyboard focus between the panes of a workbook, as in Excel: the
  grid, the toolbar, the Name Box and formula bar, the sheet tabs, the sidebar and the chat,
  skipping the ones that are closed. Each stop shows a focus ring for keyboard use only, Esc
  returns to the grid, Tab stays inside a pane, and Left and Right on the sheet tabs switch
  sheets. F6 while typing in a cell or the formula bar enters the text first, and it does
  nothing inside a dialog, a menu or another bar. F6 no longer opens a closed sidebar; Ctrl+Alt+B
  does. A keymap entry for the old "Move focus between the grid and the sidebar" command now
  rebinds "Move focus to the next pane"
  ([#218](https://github.com/EmilioGiordano/Zenkai/issues/218)).
- Formula AutoComplete offers every function Zenkai calculates, such as `TEXTBEFORE` and
  `REGEXEXTRACT` ([#336](https://github.com/EmilioGiordano/Zenkai/issues/336)).
- The toolbar moves what does not fit into a More menu instead of cutting it off
  ([#431](https://github.com/EmilioGiordano/Zenkai/issues/431)), and dialogs have a calmer
  look with a focus ring that shows only when you use the keyboard
  ([#466](https://github.com/EmilioGiordano/Zenkai/issues/466),
  [#473](https://github.com/EmilioGiordano/Zenkai/issues/473)).

### Fixes

- Workbooks in the 1904 date system (Excel for Mac) show their dates correctly instead of 4
  years and 1 day early, and keep that system when saved
  ([#379](https://github.com/EmilioGiordano/Zenkai/issues/379)).
- Quick Sort moves each cell's formatting with its row and leaves a header row in place
  ([#424](https://github.com/EmilioGiordano/Zenkai/issues/424)).
- XLOOKUP returning several columns spills the matching row instead of `#VALUE!`
  ([#334](https://github.com/EmilioGiordano/Zenkai/issues/334)), and a formula with `@`
  keeps it when saved.
- Column widths, and the sheet's default row height and column width, are read and saved as
  Excel does.
- A workbook whose protection locks nothing, as openpyxl writes in every file, saves in place
  without a warning ([#368](https://github.com/EmilioGiordano/Zenkai/issues/368)).
- A file whose sheets are all hidden opens on its first sheet, with a notice.
- After Ctrl+S, a Zenkai that closes unexpectedly no longer reopens the file as unsaved work,
  warns that it changed on disk, or offers an older recovery copy
  ([#485](https://github.com/EmilioGiordano/Zenkai/issues/485),
  [#486](https://github.com/EmilioGiordano/Zenkai/issues/486)).
- Each undo step is kept in memory once instead of twice
  ([#376](https://github.com/EmilioGiordano/Zenkai/issues/376)).

### Safety

- Damaged or hostile `.xlsx` files are refused or opened safely instead of opening wrong or
  hanging: broken cell markup ([#348](https://github.com/EmilioGiordano/Zenkai/issues/348)),
  formulas glued to another sheet's reference
  ([#372](https://github.com/EmilioGiordano/Zenkai/issues/372)), colours with multibyte
  characters ([#354](https://github.com/EmilioGiordano/Zenkai/issues/354)), rows outside the
  sheet ([#374](https://github.com/EmilioGiordano/Zenkai/issues/374)), impossible row heights
  and font sizes ([#407](https://github.com/EmilioGiordano/Zenkai/issues/407)) and array
  formulas over huge ranges ([#411](https://github.com/EmilioGiordano/Zenkai/issues/411)).

### Settings

- A setting this version does not know, such as one written by a newer Zenkai, no longer
  locks Settings: the rest load, a warning names it, and it stays in the file
  ([#415](https://github.com/EmilioGiordano/Zenkai/issues/415)).

## [0.1.2]

### Spreadsheet

- Date and time formats with fractional seconds, such as `yyyy-mm-dd hh:mm:ss.000`, show the
  time as Excel does instead of `#VALUE!` ([#316](https://github.com/EmilioGiordano/Zenkai/issues/316)).
- A CSV field that starts with `+` or `-` and is not a number, such as a phone number like
  `+34 600 111 222`, opens as text instead of being read as a formula.

### Updates

- A copy of Zenkai that is not installed, such as a loose `zenkai.exe`, now says it cannot
  update itself and points to getzenkai.com, instead of silently opening the Releases page.

### License

- Zenkai is now licensed under AGPL-3.0-only. Versions 0.1.0 and 0.1.1 stay under Apache-2.0.

## [0.1.1]

### Spreadsheet

- A `.csv` or `.tsv` now opens as the file itself, not as an untitled Book: Save writes back
  to it in its own separator, encoding and line endings, and cells you did not edit are kept
  exactly as the file had them. The options preview still shows when the file opens.
- Before a save would drop something a CSV cannot hold (other sheets, formulas, formatting),
  Zenkai asks once: keep the CSV, or save as `.xlsx`.
- The Windows installer adds Zenkai to "Open with" for `.tsv` files too.

### Security

- Update the `url` dependency for RUSTSEC-2026-0592.

## [0.1.0]

First release. Windows x64; the Linux and macOS (Apple silicon) builds are experimental.

### Spreadsheet

- Open, edit, recalculate and save `.xlsx` with an Excel-compatible formula engine (IronCalc).
- Import `.csv` and `.tsv`; read-only view of `.xls`, `.ods` and `.xlsb`.
- Excel shortcuts, undo and redo, copy and paste with Excel and Google Sheets, fill, sort,
  find and replace, and cell formatting (Ctrl+1).
- Several workbooks open at once, grouped in a sidebar; they come back on the next start.

### Safety

- Saving keeps what Zenkai cannot edit (charts, images, pivot tables and more) and asks
  before a save would drop anything.
- Autosave to a recovery folder, and recovery of your work after a crash.
- Hostile files (zip bombs, huge ranges, over-deep formulas) are rejected before they reach
  the engine.

### AI

- Chat assistant on the open workbook through Claude, Gemini CLI, Codex, opencode or Grok;
  edits ask for approval by default. Zenkai ships no model.
- `zenkai-mcp` lets MCP clients such as Claude Code work on the open workbook. Off by default.

### Install and updates

- Windows installer for your user only, without admin rights, plus a portable zip.
- Signed updates: Zenkai checks GitHub, verifies the signature, installs on restart and goes
  back to the previous version if the new one does not start.

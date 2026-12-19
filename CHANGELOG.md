# Changelog

All notable changes to Zenkai are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Spreadsheet

- The find bar (Ctrl+F, Ctrl+H) has Excel's Find and Replace options: Options >> shows Within
  (Sheet or Workbook), Search (By Rows or By Columns), Look in (Formulas or Values), Match case
  and Match entire cell contents, remembered until Zenkai closes. Look in: Formulas matches
  what the formula bar shows and Values what the cell shows, skipping hidden and filtered rows.
  Replace mode adds Replace All, Replace and Find Next buttons: Replace first selects a match,
  then replaces it and moves on; Replace All works on the sheet, the selected cells or the
  whole workbook (hidden sheets skipped) as one undo step, says how many cells it changed and
  how many it could not, and Esc or Cancel stops a long search or replace with nothing written.
  Enter in Replace with: now finds the next match instead of replacing everything
  ([#146](https://github.com/EmilioGiordano/Zenkai/issues/146)).
- Find All lists every match under the find bar with its book, sheet, defined name, cell, value
  and formula, up to 100,000 cells. Up, Down, Page Up, Page Down, Home and End or a click select
  a match in the grid, Enter or a double click also moves to the grid, and Find Next moves the
  list with it. The list closes when the workbook or an option changes
  ([#146](https://github.com/EmilioGiordano/Zenkai/issues/146)).
- With several areas selected (Ctrl+[ and Ctrl+]), Delete, Ctrl+Enter, Clear Formats, Clear
  All, every formatting command (font, fill, borders, number format, alignment, rotation),
  Format Cells, AutoFit and Hide or Unhide apply to every area in one undo step, and the
  commands Excel refuses on multiple selections (Cut, Copy, Paste, Fill Down and Right, Fill
  Series, Sort, Filter, Remove Duplicates, Text to Columns, Insert and Delete, Paste Special,
  Row Height and Column Width, conditional formatting and a few more) say "This action won't
  work on multiple selections." instead of acting on the first area alone. A right click
  inside any selected area keeps the selection
  ([#461](https://github.com/EmilioGiordano/Zenkai/issues/461)).
- Select Current Region (Ctrl+*), Quick Sort from one cell, Remove Duplicates and Generate Data find the whole current
  region of a table of more than a million rows instead of stopping at 2,000,000 cells. A large
  sheet is read in the background with a "Finding the data" pill; when the data is too scattered
  for its edges to be found, the command says so and does nothing instead of acting on part of
  the table ([#464](https://github.com/EmilioGiordano/Zenkai/issues/464)). Sorting more than
  1,000,000 cells at once is still refused by the engine, with the real count.
- The Text to Columns wizard is laid out as designed: a one-line header with the step on the
  right and a 520 px width, one primary button per step (Next, then Finish) with Back and Next
  dimmed and out of the Tab order when they do nothing, descriptions that wrap inside a group
  box, delimiters in two columns with Other: shown once, the text qualifier and the date order
  as comboboxes (Alt+Down or Down opens, Esc closes only the list), previews as tables with
  real columns, the result columns as one Tab stop (Left, Right, Home and End pick a column, Up
  and Down scroll) with a "Column n of m" line under them, and Advanced at the left of the
  footer. Step 3 now tabs through the data format first, then the result columns
  ([#466](https://github.com/EmilioGiordano/Zenkai/issues/466)).
- The focus ring in dialogs and the toolbar is a thin line, a 1 px gap and a 1 px line in the
  theme's ring colour, and it shows only after a key press, not after a click. A text field
  turns its border to the ring colour while it has focus, 2 px in High Contrast
  ([#466](https://github.com/EmilioGiordano/Zenkai/issues/466)).
- Dialogs have a calmer look: neutral hairline borders on fields, comboboxes and buttons, a
  soft halo instead of a saturated outline on focus, a neutral primary button and neutral
  checked marks, muted secondary text, and sections that sit straight on the dialog with a
  hairline between them, in Text to Columns, Series, Goal Seek, Paste Special, Remove Duplicates
  (the other dialogs get the new buttons for now). The keyboard focus ring on a radio or a checkbox
  is a ring set off by a gap over a washed row, and it still shows only after a key press. The
  keyboard-highlighted row of a list has a bar at its left edge. High Contrast keeps white lines,
  yellow focus and boxed sections
  ([#473](https://github.com/EmilioGiordano/Zenkai/issues/473)).
- The same calm look reaches the agent review bar and its popover, the approval and held-settings
  strips, the notification and update cards, What's new, the sheet rename bar, the error-convert
  menu and the chosen color mode card: hairlines in place of filled boxes, one primary button, and
  only the error icon in color. A click on a button of a strip, card or the review bar no longer
  takes the focus from the grid or the cell being edited, the review
  popover buttons are not Tab stops (Alt+J and Alt+K still act), the focus goes back to the grid
  when a strip or the review bar closes while holding it
  ([#476](https://github.com/EmilioGiordano/Zenkai/issues/476)).
- Choosing the checked Orientation option again (Angle Counterclockwise, Angle Clockwise,
  Vertical Text, Rotate Text Up, Rotate Text Down), from the More menu or the command palette,
  turns the text back to 0 degrees in one undo step, as Excel does
  ([#457](https://github.com/EmilioGiordano/Zenkai/issues/457)).
- Quick Sort moves each cell's formatting (number and date formats, fills, borders, fonts and
  alignment) with its row and restores both values and formats in one undo step, and leaves
  a detected header row in place as Excel's "My data has headers" guess does
  ([#424](https://github.com/EmilioGiordano/Zenkai/issues/424)).
- `Ctrl+[` selects the active cell's direct precedents and `Ctrl+]` selects its direct
  dependents on the active sheet, switching sheets when the first precedent lives on another
  sheet; both commands appear in the Edit group of the command palette. The dependents are
  looked up in the background, and a notice says so when the search stopped at its limit
  ([#423](https://github.com/EmilioGiordano/Zenkai/issues/423)).
- The toolbar moves the controls that do not fit into a More menu, so nothing is clipped
  with the sidebar open at 1280 px or at a larger interface scale
  ([#431](https://github.com/EmilioGiordano/Zenkai/issues/431)).
- Cells show the format their conditional formatting rules give them, with Excel's dark
  red text lifted on a dark sheet
  ([#421](https://github.com/EmilioGiordano/Zenkai/issues/421)).
- The engine splits one column into several as Excel's Convert Text to Columns does: by Tab,
  Semicolon, Comma, Space or another character (consecutive ones as one, `"` or `'` as text
  qualifier) or by fixed widths, each piece General, Text, a date in one of six orders, or
  skipped, with Excel's decimal, thousands and trailing minus options. It counts the cells
  it would overwrite and the formulas it would turn into values over the whole selection,
  writes static values as one undo step and can be cancelled with nothing written; the dialog
  follows ([#413](https://github.com/EmilioGiordano/Zenkai/issues/413)).
- Text orientation: a toolbar Orientation menu after Shrink to fit and command palette
  entries in the Format group set Angle Counterclockwise (45 degrees), Angle Clockwise
  (minus 45), Vertical Text (one upright character per line), Rotate Text Up (90) and Rotate
  Text Down (minus 90), and a new Alignment tab in Format Cells (Ctrl+1) adds an
  Orientation dial, a Degrees field from minus 90 to 90 and Vertical text, next to the
  horizontal and vertical alignment, Wrap text and Shrink to fit. Text at an angle is drawn
  at that angle, clipped to its cell, and wrapped text turns as one block; the rotation
  is read from and written to `.xlsx` (`textRotation`), and values the grid cannot draw are
  kept as they are on save. Ranges over 200,000 cells run in the background and can be
  cancelled with Esc
  ([#418](https://github.com/EmilioGiordano/Zenkai/issues/418)).
- Fill Series (palette, Edit group) fills rows or columns from the cells of the selection as
  Excel's Home, Fill, Series does: Linear, Growth, Date and AutoFill, Date unit, Step
  value and Stop value. It asks before replacing cells, shows the busy pill on large fills,
  which Esc or Cancel filling stops, and is one undo step
  ([#420](https://github.com/EmilioGiordano/Zenkai/issues/420)).
- Numbers stored as text show a green triangle, and Alt+Shift+F10 or the cell's error button
  offers Convert to Number and Ignore Error, also in the palette. Conversion keeps as text
  the numbers that would lose digits, and ignored errors are saved in xlsx as Excel does
  ([#422](https://github.com/EmilioGiordano/Zenkai/issues/422)).
- Conditional Formatting, Highlight Cells Rules: Greater Than, Less Than, Between, Equal To,
  Text that Contains and Duplicate Values, with a live preview of the visible cells, and
  Clear Rules from Selected Cells, from the toolbar and the palette. Rules are
  saved in xlsx and rules Zenkai does not support are kept
  ([#421](https://github.com/EmilioGiordano/Zenkai/issues/421)).
- Center Across Selection paints OOXML `centerContinuous` as Excel does: the text is
  centred over the adjacent empty cells that share the alignment, with a toolbar button
  after Align right and a command palette entry in the Format group (no default chord),
  saved and reopened as itself
  ([#385](https://github.com/EmilioGiordano/Zenkai/issues/385)).
- Format Cells has a Font tab (Ctrl+Shift+F, or Ctrl+1 once it was the last tab used) with
  the installed font names, Regular, Italic, Bold and Bold Italic, sizes from 1 to 409 in
  half points, underline, strikethrough, font colour and a preview. OK applies only what was
  changed, on both tabs, so a selection with mixed fonts or number formats keeps them, and
  one OK is one undo step; a double or accounting underline from the file is kept
  ([#384](https://github.com/EmilioGiordano/Zenkai/issues/384)).
- Goal Seek (palette, Data group) finds the value of one number that brings a formula to a
  target, as Excel's Data, What-If Analysis, Goal Seek does: Set cell, To value and By
  changing cell, then a status with the target and the current value. It tries up to 100
  values with Excel's 0.001 tolerance without touching the workbook, so Cancel leaves it
  as it was and OK writes the value as one undo step
  ([#381](https://github.com/EmilioGiordano/Zenkai/issues/381)).
- Paste Special (Ctrl+Alt+V, also in the command palette and the cell menu) pastes the cells
  copied in Zenkai as All, Formulas, Values or Formats, optionally Transposed, as one undo
  step. Formulas keep the target's formats, Formats keep the target's contents, Values paste
  the computed values only, and a transposed formula reads the cells its original read with
  the row and column offsets swapped. After a Cut only All is offered. A paste past the sheet
  edge or a transposed one over its own source or merged cells is refused with a notice
  ([#383](https://github.com/EmilioGiordano/Zenkai/issues/383)).
- Paste Special also has Operation (None, Add, Subtract, Multiply, Divide) and Skip blanks.
  The operation uses the computed value of each copied cell and rewrites a destination
  formula as Excel does (`=(C2*49)+10`) instead of freezing it; text destinations are left
  alone and counted, blank ones count as 0. A copied cell fills any selection, and a block
  fills a selection that holds it whole times. A paste that would turn cells into errors or
  zeros asks first, Continue checks the sheet again, large pastes show the busy pill and
  Esc or Cancel paste special stops them
  ([#419](https://github.com/EmilioGiordano/Zenkai/issues/419)).
- A workbook whose protection locks nothing, such as the empty one openpyxl writes in every
  file, saves in place with Ctrl+S instead of warning that workbook protection would be lost;
  a protection that locks the structure, the windows or the revisions, or holds a password,
  still warns ([#368](https://github.com/EmilioGiordano/Zenkai/issues/368)).
- Double-clicking the fill handle fills down to the end of the neighbouring column's data
  (the left column, else the right one), stopping above any cell that already holds data
  and skipping rows an AutoFilter hides; the same command is Fill down to the neighbouring
  data in the command palette. Holding Ctrl (Option on macOS) while dragging the handle
  swaps copying and continuing a series, the status bar names the mode and the pointer
  shows the plus cursor. Each fill is one undo step, and a fill over 1,000,000 cells is
  refused with a warning ([#386](https://github.com/EmilioGiordano/Zenkai/issues/386)).
- A workbook in the 1904 date system (saved by Excel for Mac with "Use 1904 date system")
  shows its dates as Excel does instead of 4 years and 1 day early: typed dates, DATE,
  TODAY, YEAR, DATEVALUE and every other date function use that system, and saving keeps it
  ([#379](https://github.com/EmilioGiordano/Zenkai/issues/379)).
- Format Painter copies cell formatting from the selection onto another range (or onto
  several ranges when locked by double-clicking the toolbar button or pressing
  Ctrl+Alt+Shift+C), tiling by Excel's rule as one undo step while leaving values, formulas,
  conditional formatting, data validation and merges untouched; also works from the keyboard
  with Ctrl+Shift+C and Enter or Ctrl+Shift+V
  ([#364](https://github.com/EmilioGiordano/Zenkai/issues/364)).
- XLOOKUP with a return range of several columns (or rows) spills the matching row (or
  column), as Excel does, instead of `#VALUE!` ([#334](https://github.com/EmilioGiordano/Zenkai/issues/334)).
- A spilling formula that uses `@`, such as `=B1:B3+@C1:E1`, keeps the `@` when the file is
  saved instead of reopening without it.
- Select Visible Cells Only (Alt+;) keeps hidden rows and columns out of the next copy, so
  copying `A1:A10` with rows 3 to 5 hidden pastes 7 rows
  ([#339](https://github.com/EmilioGiordano/Zenkai/issues/339)).
- Gridlines and Headings follow each sheet's saved view, so a file saved by Excel with them
  off opens without them, and the View commands Gridlines, Formula Bar and Headings in the
  command palette turn them on and off, saved back to the file (Formula Bar is remembered by
  the app, never in a file) ([#335](https://github.com/EmilioGiordano/Zenkai/issues/335)).
- Row Height… and Column Width… set an exact size for the selected rows or columns, in
  Excel's units (points and characters), as one undo step; zero hides them, and a selection
  of every row or column sets the size of the sheet. AutoFit row height and AutoFit column
  width fit each selected line to its content, from the palette, the row and column header
  menus (which also gain Hide and Unhide) and, for a row, a double click on the bottom
  edge of its header
  ([#338](https://github.com/EmilioGiordano/Zenkai/issues/338)).
- A sheet's default row height and column width are read from the file, drawn and written
  back, so a file that sets them keeps them.
- Column widths follow Excel's own model: a file's `<col width>` draws at Excel's pixels (a
  column Excel shows as 20 characters is 145 px, not 150) and a width set here is saved as
  Excel stores it (`20.7109375`).
- Formula AutoComplete now offers every function Zenkai calculates, such as `TEXTBEFORE`,
  `TEXTAFTER` and `REGEXEXTRACT`, and shows the arguments of the highlighted one
  ([#336](https://github.com/EmilioGiordano/Zenkai/issues/336)).
- The sheet tab menu has Tab color, Hide and Unhide. A tab color is a bar along the bottom
  of the tab, chosen from the Office theme and standard colors or cleared with No color,
  and it is saved in the file. Hide takes the active sheet out of the tab strip, and Unhide
  lists the hidden sheets so several come back at once. Each is one undo step, and Ctrl+Page
  Up, Ctrl+Page Down and Move left or right skip hidden sheets
  ([#337](https://github.com/EmilioGiordano/Zenkai/issues/337)).
- A file whose sheets are all hidden opens showing its first hidden sheet, with a notice,
  and saves without changing any sheet state.
- AutoSum is a split button in the toolbar: the button runs Sum (Alt+=) and its arrow lists
  Sum, Average, Count Numbers, Max and Min, which are also in the command palette. Over a
  selection that has an empty last row and an empty last column, the totals fill both and
  the corner too; a column of text gets no total, and a selection that would need more than
  20,000 totals changes nothing and says so
  ([#363](https://github.com/EmilioGiordano/Zenkai/issues/363)).
- The CSV preview lets each column be set to Text (applying Excel's `@` Text format to the
  column so values typed into it, including new and inserted rows, stay text and the choice
  travels with column edits and undo), and sets by itself the columns with values that start
  with 0 or have more than 15 digits, such as `00123` and long IDs, so they open and save
  exactly as written. Keep everything as text opens every column that way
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

### Safety

- A damaged `.xlsx` whose cell markup breaks XML rules, such as attributes run together
  (`r="A1"t="s"`) or a mismatched `</sheetData>`, is treated like any other damaged file
  instead of opening as if it were whole, which could drop a cell's type or style
  ([#348](https://github.com/EmilioGiordano/Zenkai/issues/348)).
- A column of formulas that starts with another sheet's reference glued to more text, such as
  `'Other Sheet'!D5D5`, opens with each cell's own formula instead of sometimes giving two
  cells the same one ([#372](https://github.com/EmilioGiordano/Zenkai/issues/372)).
- A sheet tab colour or style colour with a multibyte character, such as `rgb="aéaaaaa"`,
  opens with no colour instead of failing the open
  ([#354](https://github.com/EmilioGiordano/Zenkai/issues/354)).
- A damaged `.xlsx` with a row index outside the sheet (`<row r="0">`, `r="-3"` or past
  row 1048576) that holds cells is refused instead of opening with cells outside the sheet,
  and an empty row there is dropped. This covers the fallback reader; the fast reader already
  did both ([#374](https://github.com/EmilioGiordano/Zenkai/issues/374)).
- A row height a file makes up (`ht` of infinity, NaN, a negative number or past 409.5
  points) opens bounded to Excel's tallest row instead of storing what Excel repairs (one
  that is not finite or is negative opens at the default height, the rest at 0 to 409.5
  points), typing a multi-line cell in a huge font grows its row to 409.5 points at most,
  and a font size past 409 points is refused on every path
  ([#407](https://github.com/EmilioGiordano/Zenkai/issues/407)).
- An array formula over a huge range, such as the whole sheet, is refused by the fallback
  reader instead of hanging while it fills one map entry per cell: like the streaming reader,
  a formula past 1,000,000 cells and a sheet past 4,000,000 array cells are refused
  ([#411](https://github.com/EmilioGiordano/Zenkai/issues/411)).
- A save writes the session at once and removes the recovery copy it made obsolete, so a Zenkai
  that is killed right after Ctrl+S no longer restores the tab as unsaved work, warns that the
  file changed on disk when the only change was its own save, or offers that old copy as a
  recovery. Edits made while a save runs get a fresh recovery copy at the next autosave
  ([#485](https://github.com/EmilioGiordano/Zenkai/issues/485),
  [#486](https://github.com/EmilioGiordano/Zenkai/issues/486)).

### Settings

- A setting in `settings.json` that this version does not know, such as one written by a
  newer Zenkai or a mistyped name, no longer locks Settings. The known settings load and
  can be changed, Settings shows a warning naming the unknown one, and it stays in the file
  when Zenkai writes it. A real syntax error still keeps the last valid settings and leaves
  the file untouched ([#415](https://github.com/EmilioGiordano/Zenkai/issues/415)).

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

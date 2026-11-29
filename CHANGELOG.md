# Changelog

All notable changes to Zenkai are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Spreadsheet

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
- Remove duplicates… (command palette, cell and header menus) deletes the rows of a table
  that repeat the checked columns, as Excel's Data > Remove Duplicates does: the first row
  is kept, the rows below move up, and the comparison is by the values shown, ignoring case.
  A dialog picks the columns and whether the first row is a header, data next to a
  selection asks first, and it is one undo step that says how many rows went and how many
  remain ([#362](https://github.com/EmilioGiordano/Zenkai/issues/362)).

### Safety

- A damaged `.xlsx` whose cell markup breaks XML rules, such as attributes run together
  (`r="A1"t="s"`) or a mismatched `</sheetData>`, is treated like any other damaged file
  instead of opening as if it were whole, which could drop a cell's type or style
  ([#348](https://github.com/EmilioGiordano/Zenkai/issues/348)).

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

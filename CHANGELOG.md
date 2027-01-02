# Changelog

All notable changes to Zenkai are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) 

## [Unreleased]

### Formatting

- "Cell value" and "use a formula" rules whose formula gives a reference to one cell, such as `=OFFSET($C$1,0,0)` or `=INDIRECT("C1")`, format the cells as in Excel. Before, they formatted nothing.
  ([#1223](https://github.com/EmilioGiordano/Zenkai/issues/1223)), ([#1237](https://github.com/EmilioGiordano/Zenkai/issues/1237))

## [0.1.6]

### Selection

- The status bar shows the average, count, sum and the other totals of any selection: whole columns, rows and sheets of up to 1,048,576 rows, and several areas. Before, over 500,000 cells it showed none and said that the selection was too large. An edit, a copy, a save or a conditional format given while they are being made does not wait for them.
  ([#1050](https://github.com/EmilioGiordano/Zenkai/issues/1050))

### Files and saving

- A sheet with printer settings from Excel saves in place after an edit and keeps them. Before, Zenkai offered only Save As.
  ([#1221](https://github.com/EmilioGiordano/Zenkai/issues/1221))
- Color scales with limits read from cells are painted as in Excel, and saving keeps the references of color scales, data bars and icon sets. Before, a save wrote those limits as 0.
  ([#1212](https://github.com/EmilioGiordano/Zenkai/issues/1212))
- A workbook with a what-if data table opens for editing. The table keeps its last saved values until Excel calculates it again, and is saved as it was.
  ([#766](https://github.com/EmilioGiordano/Zenkai/issues/766))
- Saving a file made in Excel keeps the values of the formulas that read several sheets at once. After an edit in Zenkai, Excel calculates again, when it opens the file, the formulas that Zenkai cannot calculate.
  ([#1158](https://github.com/EmilioGiordano/Zenkai/issues/1158)), ([#1161](https://github.com/EmilioGiordano/Zenkai/issues/1161))
- Saving a workbook as another kind of file keeps its tables instead of turning them into plain cells, and the settings that Zenkai does not use itself. Hidden names stay hidden and names keep their comments, also after the names change.
  ([#1186](https://github.com/EmilioGiordano/Zenkai/issues/1186)), ([#1172](https://github.com/EmilioGiordano/Zenkai/issues/1172)), ([#1169](https://github.com/EmilioGiordano/Zenkai/issues/1169))
- A CSV or TSV with more than one sheet stays unsaved after a save, so closing asks before the other sheets are lost, and they come back after a crash.
  ([#1187](https://github.com/EmilioGiordano/Zenkai/issues/1187))
- Saving a CSV tells that notes and comments are lost, and counts pasted conditional formatting as formatting.
  ([#1189](https://github.com/EmilioGiordano/Zenkai/issues/1189))
- The question before saving an `.xlsm` lists only what the save would really drop, the same as the notice after it.
  ([#1194](https://github.com/EmilioGiordano/Zenkai/issues/1194))
- Workbooks with Excel 4 macro sheets or dialog sheets say so when they open, and before a save that cannot keep those sheets. Those sheets no longer stay selected together with the one on screen.
  ([#1184](https://github.com/EmilioGiordano/Zenkai/issues/1184))
- A formula with a text such as `_x0041_` keeps it as it was typed after each save and open.
  ([#1174](https://github.com/EmilioGiordano/Zenkai/issues/1174))
- The formulas of color scales, data bars and icon sets have the same limits of length and nesting as the others, and brackets inside a quoted text no longer count as nesting.
  ([#1210](https://github.com/EmilioGiordano/Zenkai/pull/1210)), ([#1214](https://github.com/EmilioGiordano/Zenkai/pull/1214))
- The first save after renaming a long sheet is faster.
  ([#1152](https://github.com/EmilioGiordano/Zenkai/pull/1152))
- After a restart with unsaved work, saving over the file asks only about what the recovered copy really lacks. Before, it said that charts, images and links would be lost although they were kept.
  ([#1122](https://github.com/EmilioGiordano/Zenkai/issues/1122))
- An `.xlsx` without a styles part, as some programs write it, opens for editing instead of read-only.
  ([#1123](https://github.com/EmilioGiordano/Zenkai/issues/1123))
- A damaged sheet made to keep Zenkai busy for minutes now opens, or is refused, at once.
  ([#1107](https://github.com/EmilioGiordano/Zenkai/issues/1107))
- Notes of Excel files are now shown: a red corner on the cell and a card with the text on hover.
  ([#1115](https://github.com/EmilioGiordano/Zenkai/issues/1115))
- A workbook whose notes are written one per line no longer opens read-only, and texts added to files made by other programs are saved where those programs read them.
  ([#769](https://github.com/EmilioGiordano/Zenkai/issues/769))
- Dashed, dotted and the other line styles of a border no longer become a thin line when the workbook is saved.
  ([#1063](https://github.com/EmilioGiordano/Zenkai/issues/1063))
- Saving with another file type no longer warns about charts, pictures or notes that were only on a sheet you deleted.
  ([#640](https://github.com/EmilioGiordano/Zenkai/issues/640))
- A text with a word in bold, or in another font or color, keeps it after an edit and a save, also in files that hold their texts in the cells, as openpyxl writes them, and when Zenkai writes the whole file. The same letters typed in another cell no longer take that font.
  ([#960](https://github.com/EmilioGiordano/Zenkai/issues/960)), ([#971](https://github.com/EmilioGiordano/Zenkai/issues/971))
- Saving names the form controls, embedded objects and other sheet content it cannot keep, instead of dropping them with nothing said.
  ([#244](https://github.com/EmilioGiordano/Zenkai/issues/244))
- Deleting a sheet that a chart or a linked text box reads keeps every chart of the workbook. What they read there becomes `#REF!`, as in Excel.
  ([#822](https://github.com/EmilioGiordano/Zenkai/issues/822))
- After you delete a sheet, duplicating a new one no longer warns about charts it never had, and Excel can open the saved file on a sheet you have just shown.
  ([#892](https://github.com/EmilioGiordano/Zenkai/issues/892))
- Data validation lists and links that name another sheet stay when rows or columns are inserted or deleted on a sheet they do not name.
  ([#246](https://github.com/EmilioGiordano/Zenkai/issues/246))
- When a deleted row or column drops a table, or a save leaves one out, the column and total formulas of other tables that read it are saved with its cells instead of a name the file no longer has.
  ([#968](https://github.com/EmilioGiordano/Zenkai/issues/968))
- Saving a workbook as another kind of file, such as an `.xlsm` as `.xlsx`, keeps the fonts of its theme, its title and other properties, and its custom properties.
  ([#762](https://github.com/EmilioGiordano/Zenkai/issues/762))
- A workbook made in a newer Excel shows its `#SPILL!` and `#CALC!` errors as they are, instead of one in place of the other, and a save that would lose a newer error or a picture placed in a cell asks first.
  ([#771](https://github.com/EmilioGiordano/Zenkai/issues/771))
- A workbook that rested to free memory keeps its undo history and is no longer said to have changed on disk when its file is the same, also for files a save cannot copy from.
  ([#105](https://github.com/EmilioGiordano/Zenkai/issues/105))
- A save cut short by a crash no longer leaves its temporary file beside the workbook for ever: the next save of the same file removes it once it is a day old.
  ([#208](https://github.com/EmilioGiordano/Zenkai/issues/208))
- Bold, italic, underline and strikethrough that a file writes as off are no longer shown as on.
  ([#550](https://github.com/EmilioGiordano/Zenkai/issues/550))
- A date with a time in a csv, such as 8/10/2026 10:30, opens as a date with its time, and 26:15 as a duration, instead of text.
  ([#811](https://github.com/EmilioGiordano/Zenkai/issues/811))
- Hiding or deleting a sheet of a workbook with two windows, or with a chart sheet selected along with others, no longer leaves the wrong tabs selected when Excel opens the file.
  ([#880](https://github.com/EmilioGiordano/Zenkai/issues/880))
- Deleting a sheet no longer drops the charts whose data labels take their text from it.
  ([#822](https://github.com/EmilioGiordano/Zenkai/issues/822))
- When a workbook has more links to other workbooks than Zenkai can keep, the message of the save says how many it has and how many fit.
  ([#779](https://github.com/EmilioGiordano/Zenkai/issues/779))
- A copy saved in another folder keeps its relative links to other files working, as in Excel. Before, they pointed next to the copy.
  ([#771](https://github.com/EmilioGiordano/Zenkai/issues/771))
- No more warning that data validations are lost after a duplicated sheet was saved and then undone.
  ([#739](https://github.com/EmilioGiordano/Zenkai/issues/739))
- Text deleted or replaced in a cell no longer stays inside the saved `.xlsx`, where anyone who unzips it could read it.
  ([#752](https://github.com/EmilioGiordano/Zenkai/issues/752))
- A whole column made bold, bordered or given a number format keeps the default width of its sheet in the saved file, and a format on a row no longer brings back a style the file does not apply.
  ([#685](https://github.com/EmilioGiordano/Zenkai/issues/685))
- Adding conditional formats in several sessions no longer makes the list of their formats in the file grow with copies, and a rule with a broken format number no longer takes the format of another sheet.
  ([#918](https://github.com/EmilioGiordano/Zenkai/issues/918))
- A conditional format that sets only some sides of a border keeps the other sides of the cell, as in Excel.
  ([#550](https://github.com/EmilioGiordano/Zenkai/issues/550))
- A crafted PDF can no longer fill the memory of the machine: the process that reads PDFs stops when it goes over a limit.
  ([#453](https://github.com/EmilioGiordano/Zenkai/issues/453))
- Clearing the formats of a whole sheet no longer fills every formatted row with empty cells, which made the file much larger.
  ([#685](https://github.com/EmilioGiordano/Zenkai/issues/685))
- Opening a file with formulas Zenkai cannot read tells how many there are and that their last saved values are kept.
  ([#605](https://github.com/EmilioGiordano/Zenkai/issues/605))
- Each cell of a shared formula that Zenkai cannot read shows its own references. Before, all of them showed those of the first cell, and a save could write them.
  ([#1055](https://github.com/EmilioGiordano/Zenkai/issues/1055))
- Saving warns when a copy of a copied sheet lacks the charts of the original, also after the first copy is deleted.
  ([#1005](https://github.com/EmilioGiordano/Zenkai/issues/1005))
- Zenkai warns of another program's data in a sheet that a save would drop, also when the file has to be read by its slower reader.
  ([#1041](https://github.com/EmilioGiordano/Zenkai/issues/1041))
- A workbook with unsaved work that comes back after a restart keeps its charts, images and links when it is saved.
  ([#1026](https://github.com/EmilioGiordano/Zenkai/issues/1026))
- A workbook opens on the sheet it was saved on, and a save keeps the sheet on screen as the one it opens on, in Zenkai and in Excel.
  ([#1013](https://github.com/EmilioGiordano/Zenkai/issues/1013))
- A workbook that rested to free memory no longer shows its open warnings again when you come back to it.
  ([#1073](https://github.com/EmilioGiordano/Zenkai/issues/1073))

### Editing

- The comments of Excel 365 can be read: hover over the cell or press `Shift+F2` to see the comment and its replies, with the name of each person.
  ([#1115](https://github.com/EmilioGiordano/Zenkai/issues/1115))
- The blank cells of a copy clear the cells they are pasted over, as in Excel, also those past the data of the sheet and those of whole rows and columns.
  ([#1211](https://github.com/EmilioGiordano/Zenkai/issues/1211))
- `Ctrl+R`, a sideways drag of the fill handle, and dragging several rows of formulas down store each formula once, so over many rows they take less memory and a smaller undo step.
  ([#1155](https://github.com/EmilioGiordano/Zenkai/pull/1155))
- A click beside an open window, such as the CSV import, Format Cells, Row Height or Column Width, no longer reaches the sheet behind it.
  ([#1198](https://github.com/EmilioGiordano/Zenkai/issues/1198))
- New notes on cells, with `Shift+F2`, `New note` in the cell menu or the command palette. Settings has a name and a switch to sign them; a signed note can still be left without the name, and the notes that exist never change.
  ([#1115](https://github.com/EmilioGiordano/Zenkai/issues/1115))
- Notes on cells can be deleted from the cell menu, the command palette or Clear all, with undo, redo and saving back to the file; Excel 365 threaded comments are kept.
  ([#1115](https://github.com/EmilioGiordano/Zenkai/issues/1115))
- Notes on cells can be edited in their card with `Shift+F2`, the cell menu or the command palette, with undo, redo and saving back to the file. Opening a workbook no longer lists them among the content Zenkai cannot show.
  ([#1115](https://github.com/EmilioGiordano/Zenkai/issues/1115))
- Cutting a whole column or row takes with it the formulas and names that read all of it: after cutting column A to D, `=SUM(A:A)` becomes `=SUM(D:D)`, as in Excel. Before, it stayed on the empty column and gave 0.
  ([#721](https://github.com/EmilioGiordano/Zenkai/issues/721))
- Paste Special closes when another sheet is shown, so it no longer pastes into a sheet it was not opened on.
  ([#1007](https://github.com/EmilioGiordano/Zenkai/issues/1007))
- Editing a cell with thousands of lines stays fast, and the line of the caret is always in view.
  ([#609](https://github.com/EmilioGiordano/Zenkai/issues/609))
- Paste Special with Formulas, or with Skip blanks, of one cell with a formula over many rows stores the formula once instead of writing every cell, so it takes less time and memory, as the plain paste already did.
  ([#757](https://github.com/EmilioGiordano/Zenkai/issues/757))
- While a large copy of several areas runs, the sheet keeps its frozen panes, sizes, hidden rows, merged cells and filter, and cells scrolled into view show at once. Before, they could vanish until the copy ended, and stay wrong after it. An edit made meanwhile ends the copy instead of waiting for it, and a filtered selection with too many separate areas to copy is refused without first listing them all.
  ([#347](https://github.com/EmilioGiordano/Zenkai/issues/347))
- A large copy or cut of one area no longer stops the window. A paste pressed before a copy ends waits for it and pastes the new cells where it was pressed, instead of what the clipboard held before. When an edit cancels a copy, a message says so, and closing the app waits for the copy.
  ([#346](https://github.com/EmilioGiordano/Zenkai/issues/346))
- Text entered or a command given while a sheet is being moved or deleted no longer goes to another sheet, and neither does a change of an agent approved after its sheet moved.
  ([#969](https://github.com/EmilioGiordano/Zenkai/issues/969))
- The visible cells of a whole column or row paste at any place, not only near the edge of the sheet.
  ([#510](https://github.com/EmilioGiordano/Zenkai/issues/510))
- Paste Special with Add, Subtract, Multiply or Divide over cells that an array formula fills is refused, as in Excel, instead of breaking the formula.
  ([#796](https://github.com/EmilioGiordano/Zenkai/issues/796))
- A value pasted from another program over filtered rows and part of an array formula no longer changes some of the rows when it is refused, and a refused date no longer leaves its format in the cell.
  ([#725](https://github.com/EmilioGiordano/Zenkai/issues/725))
- In Paste Special a letter picks an option, as in Excel: Ctrl+Alt+V, V, Enter pastes values. In Spanish only V works for now.
  ([#987](https://github.com/EmilioGiordano/Zenkai/issues/987))
- A click on the formula bar puts the cursor where the click falls, not before the text.
  ([#959](https://github.com/EmilioGiordano/Zenkai/issues/959))
- Shortcuts and palette commands no longer act on the cells behind an open dialog, such as Ctrl+G over the dialog that opens a CSV. The palette and the file search say in the language of the interface that nothing matches.
  ([#985](https://github.com/EmilioGiordano/Zenkai/issues/985))
- Cells that are cut take their conditional formatting with them, also to another sheet, and its formulas read what they read in Excel.
  ([#721](https://github.com/EmilioGiordano/Zenkai/issues/721))
- A text that cannot be entered, such as one over part of an array formula, stays in the editor instead of being lost.
  ([#981](https://github.com/EmilioGiordano/Zenkai/issues/981))
- The toolbar shows clearly which button has the keyboard focus in every theme, the two color buttons included, and the grey text of Ayu Light is easier to read.
  ([#356](https://github.com/EmilioGiordano/Zenkai/issues/356))
- Filling a series is faster on a sheet with a great many tall merged areas and hidden rows.
  ([#527](https://github.com/EmilioGiordano/Zenkai/issues/527))
- The size of a row or column shows as soon as its border is pressed, and a click on the border of a very narrow one no longer changes its size.
  ([#514](https://github.com/EmilioGiordano/Zenkai/issues/514))
- Pressing Esc just after a conditional format was added or cleared no longer takes it back.
  ([#539](https://github.com/EmilioGiordano/Zenkai/issues/539))
- On Windows, a link of a Markdown document that hides a drive or a system path behind escapes is refused, like the same link written plainly.
  ([#242](https://github.com/EmilioGiordano/Zenkai/issues/242))
- Delete or Insert rows, refused because they would change part of an array formula, no longer mark the workbook as modified.
  ([#638](https://github.com/EmilioGiordano/Zenkai/issues/638))

### Formulas

- LEN, MID, FIND, SEARCH, REPLACE and LENB give another result for texts with an emoji: it counts as 2, as in Excel, unless the file says Version 2, where only LENB counts 2. Zenkai 0.1.5 always counted 1.
  ([#764](https://github.com/EmilioGiordano/Zenkai/issues/764))
- Renaming, deleting or moving a sheet updates the formulas that read several sheets at once, such as `=SUM(Sheet1:Sheet3!A1)`, as Excel does.
  ([#1158](https://github.com/EmilioGiordano/Zenkai/issues/1158))
- XMATCH and XLOOKUP give Excel's answer with blanks between the data, whole columns or rows, repeated values and an empty argument, and MATCH, VLOOKUP, HLOOKUP and LOOKUP do with values out of order.
  ([#1093](https://github.com/EmilioGiordano/Zenkai/issues/1093))
- VALUE reads times, dates with a time and spaces before them, and NUMBERVALUE reads dates and times. REPT, TEXTBEFORE and TEXTAFTER no longer refuse texts with accents that are within the limit, and a negative instance finds a delimiter at the start of the text.
  ([#764](https://github.com/EmilioGiordano/Zenkai/issues/764))
- A formula that a sort, a paste or a fill takes to where it reads past the last row gives `#REF!` instead of `#NAME?`.
  ([#1133](https://github.com/EmilioGiordano/Zenkai/issues/1133))
- PROB pairs its ranges by row when they hold blanks or texts, as Excel does.
  ([#1064](https://github.com/EmilioGiordano/Zenkai/issues/1064))
- Formulas as long as Excel allows, with thousands of operations, can be opened, edited, copied and saved.
  ([#1213](https://github.com/EmilioGiordano/Zenkai/pull/1213))
- Formulas that spill, such as XLOOKUP returning several columns, no longer make the other lookups, SUMIF and COUNTIF read their whole table again. An edit under such results went from 50 s to 0.07 s in our test.
  ([#1145](https://github.com/EmilioGiordano/Zenkai/pull/1145))
- Many RANK, MEDIAN, LARGE, SMALL, PERCENTILE, QUARTILE or PERCENTRANK formulas over the same range read and order it once instead of once per formula.
  ([#1148](https://github.com/EmilioGiordano/Zenkai/pull/1148))
- A formula that builds or holds more than 1 GB of arrays at the same time now gives `#VALUE!` instead of using up the memory of the computer. The limit is the same on every computer, about 40 whole columns of numbers.
  ([#233](https://github.com/EmilioGiordano/Zenkai/issues/233)), ([#810](https://github.com/EmilioGiordano/Zenkai/issues/810))
- Array formulas over whole columns are faster and use less memory: `SUMPRODUCT` takes a third less time, and `LARGE` over almost empty columns is instant.
  ([#810](https://github.com/EmilioGiordano/Zenkai/issues/810))
- MATCH, VLOOKUP and HLOOKUP with an exact match find the 0 when the value searched is blank or left out, as in Excel.
  ([#632](https://github.com/EmilioGiordano/Zenkai/issues/632))
- An `@` inside a function reads one cell or one value, as in Excel, and FORMULATEXT, ISFORMULA and ISREF follow the cell that LET or an `@` gives.
  ([#592](https://github.com/EmilioGiordano/Zenkai/issues/592))
- `VLOOKUP`, `HLOOKUP`, `LOOKUP` and `MATCH` with an approximate match give the row that Excel gives when the range has blanks, a header, errors or repeated values, as a whole column does. Many gave 0, the last row of the range or `#N/A`, and a save kept that value: calculate the workbooks that use them again and save them.
  ([#1089](https://github.com/EmilioGiordano/Zenkai/issues/1089))
- LEFTB, RIGHTB, MIDB, FORMULATEXT, MUNIT, INFO, CELL and the field of DSUM and the other database functions answer every value of a range or a list.
  ([#743](https://github.com/EmilioGiordano/Zenkai/issues/743))
- AND, OR, XOR, NPV, SUMPRODUCT, ROWS and COLUMNS read an OFFSET or INDIRECT with several positions as Excel does, also through IF, CHOOSE and IFERROR.
  ([#742](https://github.com/EmilioGiordano/Zenkai/issues/742))
- Fraction formats such as `# ?/?` and `# ?/8` show the fraction Excel shows. Before, 0.375 showed `/` and 44731 showed `447 3/1`.
  ([#765](https://github.com/EmilioGiordano/Zenkai/issues/765))
- AVERAGE, AND, OR and XOR leave out the text of a cell that IF, CHOOSE, INDEX or a name gives, as Excel does: `=AVERAGE(IF(TRUE,C1),3)` with a text in C1 is 3.
  ([#731](https://github.com/EmilioGiordano/Zenkai/issues/731))

### Agents

- Links in the answers of the agent chat are checked before they open, as in a Markdown document: the web asks first, a workbook opens in Zenkai and anything else is refused. The chat no longer draws the pictures of an answer.
  ([#1078](https://github.com/EmilioGiordano/Zenkai/pull/1078))
- Keeping or rejecting an agent's formula also keeps or rejects the cells it fills, so the old values no longer turn it into `#SPILL!`.
  ([#800](https://github.com/EmilioGiordano/Zenkai/issues/800))
- The connection for agents takes at most 32 clients and lets go the silent ones, folders are checked before an agent's workbook creates them, and only the exact names of known agents get their usual name.
  ([#88](https://github.com/EmilioGiordano/Zenkai/issues/88))
- Keys you were already pressing when an agent asks to change the workbook no longer land on Allow.
  ([#540](https://github.com/EmilioGiordano/Zenkai/issues/540))

### Undo and redo

- Undoing the insertion of several columns beside a very long formatted column gives back the memory their cells took. Before, Zenkai kept it until the workbook was closed.
  ([#925](https://github.com/EmilioGiordano/Zenkai/issues/925))
- Redo no longer stops with "Cannot fill the formula again" and part of the step done when an array formula such as SEQUENCE has taken back cells the step wrote a formula in, as could happen after Ctrl+Enter over several areas.
  ([#983](https://github.com/EmilioGiordano/Zenkai/issues/983))
- A workbook with a very large undo history keeps all its steps after it rested in the background.
  ([#702](https://github.com/EmilioGiordano/Zenkai/issues/702))

### Rows, columns and sheets

- Zenkai no longer stops for a moment after each edit on a sheet where a great many rows have their own height or are hidden: the sizes of the sheet are laid out again only when an edit changes one. Going back to a sheet already seen is faster too.
  ([#358](https://github.com/EmilioGiordano/Zenkai/issues/358))
- A zoom chosen while the workbook is busy is kept by a copy of the sheet, and by the sheet when Undo brings it back.
  ([#706](https://github.com/EmilioGiordano/Zenkai/issues/706))
- Duplicate, New sheet, Delete and Move show the right tab, also when another change of the sheets was still waiting.
  ([#1034](https://github.com/EmilioGiordano/Zenkai/issues/1034))

### Window and appearance

- What's New uses the width of the window, up to a comfortable reading width, and its text follows the interface size.
  ([#1113](https://github.com/EmilioGiordano/Zenkai/issues/1113))
- An edit that Zenkai refuses, such as typing over part of an array, is explained in Spanish when the interface is in Spanish.
  ([#1057](https://github.com/EmilioGiordano/Zenkai/issues/1057))
- What's New shows the notes of the installed version and the earlier ones when Zenkai is up to date, also without a connection. Before, it was empty after an update.
  ([#1111](https://github.com/EmilioGiordano/Zenkai/issues/1111))
- Muted text can be read on highlighted rows and on the status bar in every theme, and the buttons of the title bar keep their focus line when the mouse moves.
  ([#1033](https://github.com/EmilioGiordano/Zenkai/issues/1033))

### Sorting and filtering

- Sort A to Z and Z to A ask before sorting one selected column or row with more data around it: expand the selection, so each row stays whole, or continue with the current selection.
  ([#424](https://github.com/EmilioGiordano/Zenkai/issues/424))
- Whole columns can be sorted: a sort takes the rows down to the last one with contents, up to 1,000,000 used cells.
  ([#482](https://github.com/EmilioGiordano/Zenkai/issues/482))
- A sort leaves the rows hidden by hand and the rows of height 0 in place, guesses the titles as Excel does, and is refused when hidden rows hold an array formula of several cells.
  ([#1142](https://github.com/EmilioGiordano/Zenkai/issues/1142))
- A sort from one cell leaves that cell selected and the sheet where it was, so a second sort goes by the same column.
  ([#1201](https://github.com/EmilioGiordano/Zenkai/issues/1201))
- A sort keeps the part of a range that is left on the sheet, and the address of references that name a sheet, as Excel does.
  ([#1140](https://github.com/EmilioGiordano/Zenkai/issues/1140))
- Sorting and Remove Duplicates keep notes, threaded comments and links beside their records, and say so when a sheet's notes or links cannot be moved.
  ([#1100](https://github.com/EmilioGiordano/Zenkai/issues/1100))
- In Spanish, the list of a filter shows and searches dates with the month names the cells show, such as `ene` instead of `Jan`.
  ([#637](https://github.com/EmilioGiordano/Zenkai/issues/637))

### Excel tables

- Writing over the header of a table names its column as Excel does, and the saved file keeps the table: typing, clearing it (`Column1`), paste, also skipping blanks, cut, fill, generated data, Clear All, Replace, Text to Columns, a line break, an at sign or a formula. The formulas that read the column follow the new name. Before, the save dropped the table.
  ([#1075](https://github.com/EmilioGiordano/Zenkai/issues/1075)), ([#1173](https://github.com/EmilioGiordano/Zenkai/issues/1173))
- A file whose table has a line break in a header keeps the table when it is saved, and the formulas that read that column are calculated again.
  ([#1163](https://github.com/EmilioGiordano/Zenkai/issues/1163))
- A table that a save left out because a header did not name its column goes back into the file once the header is right again.
  ([#1164](https://github.com/EmilioGiordano/Zenkai/issues/1164))

### Formatting

- Sheets with very many conditional formatting rules over the same cells draw much faster.
  ([#1153](https://github.com/EmilioGiordano/Zenkai/pull/1153))
- Conditional formatting that would take too much memory no longer exhausts it: the rules of lowest priority are not shown, a notice says so, and all rules are still saved.
  ([#1156](https://github.com/EmilioGiordano/Zenkai/pull/1156))
- Scrolling sheets with whole rows set to Center Across Selection is faster.
  ([#1154](https://github.com/EmilioGiordano/Zenkai/pull/1154))
- A border that a conditional format takes away is no longer drawn on screen.
  ([#1082](https://github.com/EmilioGiordano/Zenkai/issues/1082))
- Vertical text with line breaks shows each line in a column of its own, as Excel does.
  ([#609](https://github.com/EmilioGiordano/Zenkai/issues/609))

## [0.1.5]

### Files and saving

- Excel opens the files Zenkai saves with a conditional format that sets a fill and a number format, or a border and an alignment, or with a rule that has no format. Before, it said that the file had a problem. A rule with no format no longer shows the format of another one.
  ([#911](https://github.com/EmilioGiordano/Zenkai/issues/911))
- Saving after adding a highlight rule keeps the charts, images, comments, tables and pivot tables of the workbook, which were dropped with a warning. The same for any save of a workbook that has a conditional format reading another sheet.
  ([#907](https://github.com/EmilioGiordano/Zenkai/issues/907))
- A workbook with an exclamation mark in a sheet name, such as `hey!`, opens and saves as in Excel, with the formulas and names that read that sheet. Before, Zenkai could not open such a file as a workbook, and saving failed after giving a sheet that name.
  ([#711](https://github.com/EmilioGiordano/Zenkai/issues/711))
- A save that cannot write the new file, for example because the disk is full, gives that reason. Before, it could say that the file had changed on disk and offer to replace it.
  ([#809](https://github.com/EmilioGiordano/Zenkai/issues/809))
- Saving after changing the first formula of a filled column no longer says that the file changed on disk when nothing else changed it. The same goes for files of other programs that hold rows Zenkai cannot copy as they are. The warning stays for a file that did change.
  ([#781](https://github.com/EmilioGiordano/Zenkai/issues/781))
- Excel opens every workbook with a formula that reads another sheet filled down a column. Before, Zenkai saved those cells as one shared formula, which Excel refuses. A file saved that way by an earlier version is put in order the next time it is saved.
  ([#758](https://github.com/EmilioGiordano/Zenkai/issues/758))
- Excel opens workbooks where a formula shows `#SPILL!`, `#CALC!`, `#CIRC!`, `#N/IMPL!` or `#ERROR!`. They are saved as `#VALUE!`, the code Excel itself stores, and Zenkai shows its own code again when it opens the file.
  ([#758](https://github.com/EmilioGiordano/Zenkai/issues/758))
- Zenkai warns before a save changes an error value that is not the result of a formula, such as a `#SPILL!` pasted as a value or one Excel saved that way, which is saved as `#VALUE!`.
  ([#758](https://github.com/EmilioGiordano/Zenkai/issues/758))
- Cells that read another workbook, as `='[Prices.xlsx]January 2026'!A1` or through a name, keep the value the file holds, as Excel does while its links are not updated, and the cells that read them calculate with it. Before, opening and saving such a file could replace those values with `#REF!`. Zenkai does not read the other workbook: a formula that also reads cells of this one keeps its last value when they change, and a new one typed in Zenkai is saved for Excel to calculate.
  ([#759](https://github.com/EmilioGiordano/Zenkai/issues/759))
- Cells in a circular reference keep the last number the file holds, as Excel does, and the cells that read them calculate with it. Before, opening and saving such a file replaced those numbers with `#VALUE!`. The number is lost when an edit reaches the circle, by changing something its cells read: they show `#CIRC!`, as a circular formula typed in Zenkai does. Undo gives the number back. A circle that only an `OFFSET` or an `INDIRECT` closes, or that reads one without numbers in the file, still opens as `#CIRC!`.
  ([#777](https://github.com/EmilioGiordano/Zenkai/issues/777))
- A circular reference that goes through a range ending in INDEX, such as `=SUM(A1:INDEX(C1:C3,1))`, keeps the numbers of the file when a cell the range does not reach holds an error. Before, its cells opened as `#CIRC!`.
  ([#834](https://github.com/EmilioGiordano/Zenkai/issues/834))
- A large workbook with a circular reference opens almost as fast as one without: only the cells that read the circle are calculated a second time, not the whole workbook. A workbook with a formula that spills into other cells is still calculated twice.
  ([#836](https://github.com/EmilioGiordano/Zenkai/issues/836))
- Very large and very small numbers, such as `1E-307` or `9.99E+307`, are saved with an exponent, as Excel does, instead of hundreds of digits that Excel refuses.
  ([#758](https://github.com/EmilioGiordano/Zenkai/issues/758))
- A workbook with no creation date is saved without one instead of with an empty date that Excel refuses, and one whose author has an `&` in the name can be saved under another name.
  ([#758](https://github.com/EmilioGiordano/Zenkai/issues/758))
- A workbook with links to other workbooks keeps them however it is saved. Before, some saves left out the links while the formulas still named them, and Excel refused the copy. A link that cannot be read is lost alone, with a warning, and so are all of them in a workbook with more than 1,024. A save stops and says which link when a formula names one past that limit that the file does not have.
  ([#758](https://github.com/EmilioGiordano/Zenkai/issues/758))
- A save that writes the whole workbook, for example after adding a sheet, keeps the calculation options of the file, such as iterative calculation with its limits, manual calculation and precision as displayed. Before, they were lost, and Excel then warned about the circular references of a workbook that iterates and stopped calculating them. Zenkai still calculates in its own way.
  ([#813](https://github.com/EmilioGiordano/Zenkai/issues/813))
- Cells that show `#CIRC!` are saved as 0 and Excel calculates the workbook when it opens it: it shows 0 and warns of the circular reference, or gives the right numbers if the workbook iterates. Before, they were saved as `#VALUE!`, which stayed in Excel. A circular reference that still shows the numbers of the file is saved with them, as before.
  ([#814](https://github.com/EmilioGiordano/Zenkai/issues/814))
- A workbook with more than 64 MB of text opens. Before, Zenkai saved it without a word and then refused to open it, recovery copies included. A save that would write a file past Zenkai's size limits stops with an error and leaves the one on disk as it was.
  ([#772](https://github.com/EmilioGiordano/Zenkai/issues/772))
- Spaces at the start and end of a text are kept in Excel however much text the workbook holds. Before, a save left out what keeps them when the texts passed 64 MB, and Excel removed those spaces.
  ([#819](https://github.com/EmilioGiordano/Zenkai/issues/819))
- After a save refused for the size of the texts, deleting or shortening them lets the workbook be saved. Before, texts deleted since the workbook was opened still counted, and every later save was refused too. Undo still brings them back.
  ([#821](https://github.com/EmilioGiordano/Zenkai/issues/821))
- Zenkai checks every part of a workbook that it parses before opening it, whatever the part is called.
- A workbook with hundreds of grouped rows always opens. Before, if it also held something the fast reader does not support, Zenkai refused it as a file that could harm it.
- Workbooks that store their theme, or a sheet, in a folder such as `xl/media/` open with their own colors, and formulas over the tables of that sheet work.
  ([#573](https://github.com/EmilioGiordano/Zenkai/issues/573))
- Putting an idle workbook to rest on disk no longer deletes a file it did not create that has the name of its temp file.
  ([#207](https://github.com/EmilioGiordano/Zenkai/issues/207))
- Saved workbooks spell `DAYS`, `FORECAST.LINEAR`, `GAMMA.DIST`, `GAUSS`, `IMSECH`, `PERCENTOF`, `CEILING`, `GAMMALN` and `ISO.CEILING` as Excel expects, instead of in a form it shows as `#NAME?`.
  ([#718](https://github.com/EmilioGiordano/Zenkai/issues/718))
- Saving stops, and says which link is the problem, when a defined name uses a link to another workbook that the saved file would not have. Before, Excel refused or repaired that file.
  ([#779](https://github.com/EmilioGiordano/Zenkai/issues/779))
- A file can no longer hide a formula that is too long or too deeply nested by splitting it with an XML comment; it is refused on opening.
  ([#738](https://github.com/EmilioGiordano/Zenkai/issues/738))
- A workbook with an empty comment, or saved with a text that holds U+FFFE or U+FFFF, opens as usual instead of read-only without formulas or formatting.
  ([#769](https://github.com/EmilioGiordano/Zenkai/issues/769))
- A defined name whose formula holds an XML comment opens with its whole formula, instead of cut at the comment.
  ([#692](https://github.com/EmilioGiordano/Zenkai/issues/692))
- A sheet with a comment that holds the text of a sheet tag no longer loses its zoom, groups and print settings.
  ([#851](https://github.com/EmilioGiordano/Zenkai/issues/851))
- Saving an edited workbook whose texts are written in the cells, as some programs such as openpyxl do, keeps its notes, pictures, charts and tables. The saved file is larger than before: 17 to 30% in three test files.
  ([#521](https://github.com/EmilioGiordano/Zenkai/issues/521), [#546](https://github.com/EmilioGiordano/Zenkai/issues/546))
- When a save has to leave out extension data of a sheet that Zenkai does not know, the warning names it.
  ([#852](https://github.com/EmilioGiordano/Zenkai/issues/852))
- Saving now also warns about data validations lost from a sheet whose settings could not be read, when other sheets could be, and from a copy of such a sheet.
  ([#739](https://github.com/EmilioGiordano/Zenkai/issues/739))
- Spaces, tabs and line breaks at the start or end of a text are no longer lost when the saved file is opened in Excel, in typed texts, in the text results of formulas, and in a header or footer the file marks as keeping them. The typed texts of a file saved by an earlier version are repaired the next time an edit of it is saved; the text results of its formulas are not.
  ([#761](https://github.com/EmilioGiordano/Zenkai/issues/761))
- Editing a sheet with a data bar and saving no longer writes its charts, pictures, notes, tables, links and page settings inside the rule of the bar, where Excel may call the file damaged. A file already saved that way opens with all of it, and goes back in order when that sheet is edited and saved.
  ([#977](https://github.com/EmilioGiordano/Zenkai/issues/977))
- Editing a sheet and saving keeps a split that is not frozen, icons shown in reverse order, and the borders, lengths, axis and direction of data bars, which were dropped without a word.
  ([#762](https://github.com/EmilioGiordano/Zenkai/issues/762))
- Star, triangle and box icons are saved where the file format allows them. Before, Excel could repair the file.
  ([#954](https://github.com/EmilioGiordano/Zenkai/issues/954))
- A conditional format that calls a newer function, such as `=DAYS(B1,A1)>5`, is saved the way Excel expects. Before, Excel no longer applied the rule.
  ([#849](https://github.com/EmilioGiordano/Zenkai/issues/849))
- After a sheet is deleted, or when Zenkai writes the whole file, deleted texts no longer stay readable inside the saved file, except in a copy of a file with macro or dialog sheets. Other saves can still keep the text of a deleted cell that the file already had.
  ([#752](https://github.com/EmilioGiordano/Zenkai/issues/752))
- Deleting the header row of a table no longer loses the notes of its sheet when saving.
  ([#556](https://github.com/EmilioGiordano/Zenkai/issues/556))
- When a save left out charts, images, sparklines or other content, and an undo brings it back, the next save warns before losing it. Before, it went without a word.
  ([#558](https://github.com/EmilioGiordano/Zenkai/issues/558), [#932](https://github.com/EmilioGiordano/Zenkai/issues/932))
- A save that waits for another one no longer writes the solution Goal Seek is only showing.
  ([#515](https://github.com/EmilioGiordano/Zenkai/issues/515))
- A workbook whose notes or table link points outside the file opens for editing without that part, instead of read-only with its values alone.
  ([#535](https://github.com/EmilioGiordano/Zenkai/issues/535))
- A file with more than 262,144 conditional formatting rules opens with the first ones, and Zenkai says that the rest was left out.
  ([#525](https://github.com/EmilioGiordano/Zenkai/issues/525))
- A text of several lines written inside its cell, as openpyxl does, has the length Excel gives it.
  ([#935](https://github.com/EmilioGiordano/Zenkai/issues/935))
- A small `.ods` or `.xls` made to fill the memory of the computer is stopped at a limit.
  ([#914](https://github.com/EmilioGiordano/Zenkai/pull/914))

### Editing and fill

- A time typed in a cell is a number with a time format, as in Excel, so it can be added, compared and sorted: `10:30`, `10:30:15`, `10:30 PM`, `25:30`, or a date with its time. A cell that already has a format keeps it, and one formatted as Text keeps the text. Before, all of them were stored as text.
  ([#747](https://github.com/EmilioGiordano/Zenkai/issues/747))
- COUNTIF, SUMIF and the functions like them read a time in a criterion, such as `">10:30"`. One that asks for an equal number, date or time also finds the cells that hold it as text, as in Excel. A date held as text whose day and month could be swapped, such as `5/3/2026`, is found only by the same text.
  ([#747](https://github.com/EmilioGiordano/Zenkai/issues/747))
- Editing a date or a time and pressing Enter without a change keeps its exact value, with the seconds the cell does not show.
  ([#747](https://github.com/EmilioGiordano/Zenkai/issues/747))
- Saving over a CSV or TSV writes an edited time as a time, and a date with its time as both, instead of a number.
  ([#747](https://github.com/EmilioGiordano/Zenkai/issues/747))
- A time in a CSV or TSV column left as General, such as `9:00` or `9:00:30 PM`, opens as a time that can be added and sorted, instead of as text. A save writes the fields you did not edit exactly as the file had them.
  ([#799](https://github.com/EmilioGiordano/Zenkai/issues/799))
- The formula bar and F2 show the whole date and time of a cell, as in Excel and as Find reads it: the short date in the interface language and the time with its seconds, or only the time under one day, such as `6/18/2022  11:49:00 PM` in a cell that shows `23:49`. Editing one part of it no longer swaps the day and the month in a cell that shows them in the other order. Find reads the first day of a workbook with the 1904 date system as `1/1/1904` instead of a time.
  ([#748](https://github.com/EmilioGiordano/Zenkai/issues/748))
- The fill handle, and a double click on it, continue a time by the hour, two or more times by what separates them, and a date with a time by the day, as in Excel, keeping the format. A date or a time repeated beside other cells keeps its format too. A time filled back past midnight goes on from `23:30`. Before, `10:30` gave the texts `10:31` and `10:32`, and a date lost its time.
  ([#786](https://github.com/EmilioGiordano/Zenkai/issues/786))
- The fill handle, and a double click on it, copy the whole format of the cells they fill from, as in Excel: percents, currencies, fonts, fills and borders. `10%` and `20%` continue as `30%` and `40%`, and `$10` alone continues as `$11` and `$12`. Before, only dates, times and text kept theirs, so `10%` was filled as `0.1`.
  ([#797](https://github.com/EmilioGiordano/Zenkai/issues/797))
- Filling a percent, a currency or a text with an apostrophe over many empty cells, and undoing and redoing it, is faster.
  ([#835](https://github.com/EmilioGiordano/Zenkai/issues/835))
- A time after a sign, such as `-10:30` or `+10:30`, stays text when it is pasted, written by an agent or typed. Before, it could become a formula over the rows 10 to 30. Write `=-10:30` for that formula.
  ([#786](https://github.com/EmilioGiordano/Zenkai/issues/786))
- F2 and then Enter, with nothing changed, on a cell that an array formula fills no longer writes over it and breaks the formula with `#SPILL!`.
  ([#857](https://github.com/EmilioGiordano/Zenkai/pull/857))
- Filling or pasting a very long formula is refused when a copy would pass the 8,192 characters Excel allows, and no cell changes. Before, the saved workbook could not be opened again.
  ([#827](https://github.com/EmilioGiordano/Zenkai/issues/827), [#842](https://github.com/EmilioGiordano/Zenkai/issues/842))
- While a range on another sheet, such as `Sheet2!B2:C3`, is edited, no cell of the current sheet is framed for its second half.
  ([#850](https://github.com/EmilioGiordano/Zenkai/issues/850))
- F4 with the caret inside a quoted sheet name no longer changes the name, and cells named inside the quotes are no longer framed on the grid.
  ([#841](https://github.com/EmilioGiordano/Zenkai/issues/841))
- While a cell is edited, Home and End go to the ends of the line, and cells with Windows line ends no longer show a stray character.
  ([#609](https://github.com/EmilioGiordano/Zenkai/issues/609))
- Pasting many different formulas no longer takes a time that grows with the square of their number.
  ([#798](https://github.com/EmilioGiordano/Zenkai/issues/798))
- Filling a formula down or right with Ctrl+D, Ctrl+R or the fill handle is faster on large sheets and uses less memory: each cell is written once, and undo keeps nothing for cells that were empty. Entering a formula in a whole selection with Ctrl+Enter and pasting one copied formula over a range take the same path. Pasting many values into cells that formulas read is faster too.
  ([#744](https://github.com/EmilioGiordano/Zenkai/issues/744))
- Redo of Ctrl+Enter over several areas, or of a paste in several pieces, no longer loses a cell written over the results of an array formula such as SEQUENCE.
  ([#744](https://github.com/EmilioGiordano/Zenkai/issues/744))
- Cutting and pasting any cell no longer rewrites the formulas that do not read it. A formula with an array constant such as `{1,2}` was broken, `=2*50%` gained parentheses, a formula in a cell formatted as Text became text, and an array formula that read the cut cells could leave the cut half done and without undo.
  ([#704](https://github.com/EmilioGiordano/Zenkai/issues/704))
- Cells cut to another sheet are followed by the formulas and names that read them, and the formulas cut with them keep reading the sheet they came from, as in Excel. A cut that lands on part of itself no longer makes a formula read itself.
  ([#704](https://github.com/EmilioGiordano/Zenkai/issues/704))
- An array formula that is cut moves whole, with its size, also onto part of itself, with the cells it reads or to another sheet, as in Excel. Before, the paste failed with the cut left half done. Cutting part of an array formula, or pasting over part of one, is refused before anything changes, and redoing a paste over a whole one works.
  ([#720](https://github.com/EmilioGiordano/Zenkai/issues/720))
- A paste that repeats a block, skips blanks or comes from cells with hidden rows between them changes nothing when part of it is refused, for example over part of an array formula or over rows a filter hides. Before, what came first stayed pasted.
  ([#720](https://github.com/EmilioGiordano/Zenkai/issues/720))
- Undoing the paste of a formula that spills, such as `=SEQUENCE(1,3)`, over several cells at once no longer leaves numbers behind in cells that were empty. Undoing a paste that includes the cells such a formula fills also gives them back the format of their row or column.
  ([#750](https://github.com/EmilioGiordano/Zenkai/issues/750))
- Formulas and names that read only cells a cut is pasted over show `#REF!`, as in Excel, instead of reading the pasted cells. A range that loses cells past one of its edges gets shorter, and one whose whole first or last rows or columns are cut follows them: after cutting A3:A5 onto A7, `=SUM(A1:A5)` is `=SUM(A1:A9)`. When they are cut to another sheet the range keeps the rest.
  ([#713](https://github.com/EmilioGiordano/Zenkai/issues/713))
- Text being typed in a cell is kept when you go to another sheet, add, delete, copy, move or hide one, press Ctrl+Z or save, and while a change of the sheets runs. Before, it was lost without a word.
  ([#904](https://github.com/EmilioGiordano/Zenkai/issues/904), [#930](https://github.com/EmilioGiordano/Zenkai/issues/930), [#947](https://github.com/EmilioGiordano/Zenkai/issues/947), [#949](https://github.com/EmilioGiordano/Zenkai/issues/949))
- Using the formula bar on a cell with several lines keeps the lines, as in Excel. Before, typing in it, or only opening and leaving it, joined them into one.
  ([#903](https://github.com/EmilioGiordano/Zenkai/issues/903), [#936](https://github.com/EmilioGiordano/Zenkai/issues/936))
- A text such as `00123`, `+5`, `TRUE` or `=1+1` stays text when it is copied and pasted, also with Paste Values, over filtered rows or in another workbook, instead of becoming a number, a logical value or a formula.
  ([#937](https://github.com/EmilioGiordano/Zenkai/issues/937), [#950](https://github.com/EmilioGiordano/Zenkai/issues/950))
- A copy that starts with blank cells keeps its place when pasted in another workbook or another program. Before, the first value moved to the first cell.
  ([#950](https://github.com/EmilioGiordano/Zenkai/issues/950))
- Pasting over a whole column or row fills it as far as the sheet is in use, and one value copied in another program fills every selected cell. Before, the paste landed once.
  ([#544](https://github.com/EmilioGiordano/Zenkai/issues/544))
- In a read-only workbook, Ctrl+- and Ctrl+Shift+= say so before asking for whole rows or columns. A Paste Special that is refused keeps what was cut.
  ([#510](https://github.com/EmilioGiordano/Zenkai/issues/510))

### Undo and redo

- The undo history of a workbook holds up to about 1 GB, and past that the oldest steps are dropped, so repeating very large edits no longer uses up the memory. The last edit can always be undone, whatever its size.
  ([#679](https://github.com/EmilioGiordano/Zenkai/issues/679))
- Undo and Redo show as disabled when there is nothing to undo or redo, and pressing Ctrl+Z then no longer marks a saved workbook as changed.
  ([#679](https://github.com/EmilioGiordano/Zenkai/issues/679))
- Undoing the rename of a sheet no longer changes formulas that already named a missing sheet by the new name.
  ([#714](https://github.com/EmilioGiordano/Zenkai/issues/714))
- Undoing every step after hiding a row, showing it again and formatting the whole row no longer leaves the row hidden.
  ([#657](https://github.com/EmilioGiordano/Zenkai/issues/657))
- Undoing a format on a whole hidden column, or clearing its formats, no longer shows the column. Its width and the columns grouped with it stay as they were.
  ([#665](https://github.com/EmilioGiordano/Zenkai/issues/665))
- Undoing the deletion of rows or columns gives back every formula, range and conditional format that lost a cell, instead of leaving `#REF!`.
  ([#653](https://github.com/EmilioGiordano/Zenkai/issues/653))
- Undoing the insertion of rows or columns no longer takes the end off a conditional format, or off the widths and formats of columns, that reaches the last row or column of the sheet.
  ([#690](https://github.com/EmilioGiordano/Zenkai/pull/690))
- After undoing past a new or duplicated sheet and redoing it, undoing a later delete, clear or overwrite on that sheet gives back the formulas it held, instead of another formula or none.
  ([#669](https://github.com/EmilioGiordano/Zenkai/pull/669))
- Undoing the deletion of a sheet gives back its conditional formats, and saving afterwards keeps them in the file.
  ([#671](https://github.com/EmilioGiordano/Zenkai/issues/671))

### Rows, columns and sheets

- An inserted column takes the format and the width of the column on its left, and an inserted row the format and the height of the row above, as in Excel. A row inserted right under the header of a table takes the format of the first data row instead of the header's. Before, the new cells had no format, so `007` typed in a column inserted beside a Text one lost its zeros.
  ([#778](https://github.com/EmilioGiordano/Zenkai/issues/778))
- Each sheet opens at the zoom its file holds and keeps its own while the workbook is open, instead of one zoom for the whole window. Saving writes the zooms that changed and leaves the other sheets as they were. A zoom alone does not mark the workbook as modified. Zoom now goes up to 400%; a sheet saved below 50% is shown at 50% and its file keeps the zoom it had.
  ([#680](https://github.com/EmilioGiordano/Zenkai/issues/680))
- Inserting or deleting rows and columns, and undoing it, is faster on large sheets: only the formulas the change can affect are calculated again, instead of all of them.
  ([#651](https://github.com/EmilioGiordano/Zenkai/issues/651))
- Deleting a sheet turns every reference to it into `#REF!`, as in Excel, in formulas, names and conditional formats and in the saved file. Before, a sheet later added or renamed with the old name was read in its place, with no error. Undo gives everything back.
  ([#673](https://github.com/EmilioGiordano/Zenkai/issues/673))
- `#REF!A1` and `#REF!$A$1`, in a formula or a name of a file, read as `#REF!` instead of a formula that cannot be read or `#NAME?`.
  ([#673](https://github.com/EmilioGiordano/Zenkai/issues/673))
- Renaming a sheet renames it in the conditional formats and data validations that read it, as in Excel, and deleting it turns them into `#REF!`. Before, conditional formats kept the old name and stopped working. Undo gives them back.
  ([#728](https://github.com/EmilioGiordano/Zenkai/issues/728))
- Saving after renaming, adding, duplicating or moving a sheet keeps the charts, images, comments, tables, pivot tables and links of the workbook, which were dropped with a warning, and those that read a renamed sheet follow its new name. A duplicated sheet still does not get those of its source, and the first save says which. When a part of the file cannot follow with certainty, and after deleting a sheet, the save still warns and writes the whole file.
  ([#735](https://github.com/EmilioGiordano/Zenkai/issues/735))
- Saving after hiding or showing a sheet keeps the charts, images, comments, tables, pivot tables and links of the workbook, which were dropped with a warning. A workbook saved with its active sheet hidden opens on a visible one.
  ([#822](https://github.com/EmilioGiordano/Zenkai/issues/822))
- Saving after deleting a sheet keeps the charts, images, comments, tables, pivot tables and links of the other sheets, which were dropped with a warning. That still happens when a chart, a data validation or a conditional format the file keeps apart reads the deleted sheet.
  ([#822](https://github.com/EmilioGiordano/Zenkai/issues/822))
- Saving after adding, deleting, moving or renaming a sheet keeps data validations, which were dropped with a warning. Editing a sheet no longer drops the validations that Excel stores apart because they read another sheet.
  ([#728](https://github.com/EmilioGiordano/Zenkai/issues/728))
- Duplicating a sheet copies its data validations, as in Excel, and its page setup, zoom and outline. A validation that reads its own sheet by name reads the copy.
  ([#736](https://github.com/EmilioGiordano/Zenkai/issues/736))
- Renaming or copying a sheet no longer changes formulas that read a range of a deleted sheet. Before, `=SUM(Sales!A1:A2)` started to read the renamed sheet, with no error.
  ([#707](https://github.com/EmilioGiordano/Zenkai/issues/707))
- Inserting, deleting or moving rows and columns no longer changes the cells it moves. Numbers of more than 15 digits were rounded, and in cells formatted as Text numbers and formulas became text, and undo did not bring them back.
  ([#652](https://github.com/EmilioGiordano/Zenkai/issues/652))
- Deleting the first or last row or column of a range shrinks the range, as in Excel: with row 2 deleted, `=SUM(A2:A5)` becomes `=SUM(A2:A4)` instead of an error. Conditional formats shrink the same way, and one that loses all its cells is removed.
  ([#654](https://github.com/EmilioGiordano/Zenkai/issues/654))
- Merged cells move, grow and shrink with the rows and columns you insert or delete, as in Excel, and the saved file agrees. Before, the merge stayed in place while its value moved away. A merge left with one cell stops being merged, and undo gives every merge back.
  ([#642](https://github.com/EmilioGiordano/Zenkai/issues/642))
- Defined names, print areas and print titles follow the rows and columns you insert or delete, as in Excel, so a formula such as `=SUM(Sales)` keeps reading the same data. Before, a name stayed on the old cells and gave a wrong value with no error. A name whose cells are all deleted gives `#REF!`, and undo gives it back.
  ([#655](https://github.com/EmilioGiordano/Zenkai/issues/655))
- Saving after deleting a sheet that has names of its own, a print area or print titles no longer closes Zenkai. Those names go with the sheet, as in Excel, undo gives them back, and a new sheet never takes them. A formula that uses a workbook name of the deleted sheet shows `#REF!` instead of `#NAME?`.
  ([#672](https://github.com/EmilioGiordano/Zenkai/issues/672))
- A column or row with a fill or borders shows them past the last used cell, as in Excel.
  ([#756](https://github.com/EmilioGiordano/Zenkai/issues/756))
- The answer to Delete sheet deletes the sheet it named, in its workbook. Before, if another workbook finished opening with the question on screen, a sheet of that one was deleted.
  ([#980](https://github.com/EmilioGiordano/Zenkai/issues/980))
- After adding a sheet with the "+" button, typing goes to the new sheet.
  ([#455](https://github.com/EmilioGiordano/Zenkai/issues/455))
- Deleting a sheet also turns into `#REF!` what read it or its tables in the column formulas of other tables, in defined names and in formulas Zenkai cannot read. Before, the saved file could name a table it did not have.
  ([#887](https://github.com/EmilioGiordano/Zenkai/issues/887), [#892](https://github.com/EmilioGiordano/Zenkai/issues/892), [#957](https://github.com/EmilioGiordano/Zenkai/issues/957))

### Sorting and filtering

- Applying, changing and clearing a filter is much faster on a sheet with a million rows, and so is opening the list of a column's values.
  ([#460](https://github.com/EmilioGiordano/Zenkai/issues/460))
- A row hidden by hand shows again when a filter that matches it is applied or cleared, as in Excel.
  ([#749](https://github.com/EmilioGiordano/Zenkai/issues/749))
- Sorting more than 1,000,000 cells is refused with a notice in the language of the app that says the limit.
  ([#464](https://github.com/EmilioGiordano/Zenkai/issues/464))
- With a filter on, SUBTOTAL with the functions 1 to 11 leaves out the rows hidden by hand too, as in Excel.
  ([#884](https://github.com/EmilioGiordano/Zenkai/issues/884))

### Find and replace

- Replace All changes every match, however many, with one undo step, instead of refusing more than 100,000 cells. Cancel stops it while it writes a large sheet and leaves the workbook, its undo and its redo as they were. A replacement too large for memory is refused before anything changes.
  ([#677](https://github.com/EmilioGiordano/Zenkai/issues/677))
- In Find and Replace, Tab goes from Find what to Replace with, as in Excel, and Shift+Tab goes back the same way. Before, Tab went to Options and Replace All could replace every match with nothing.
  ([#649](https://github.com/EmilioGiordano/Zenkai/issues/649))
- Replace All reads only the cells it searches, on several threads, and writes and recalculates them together, so it no longer takes many seconds on a sheet with a million rows. Find and Find All in formulas are faster too.
  ([#662](https://github.com/EmilioGiordano/Zenkai/issues/662))
- Find and Replace read a cell as Excel does: a date as the short date in the interface language with its time after it, a percentage as `10%`, and text behind an apostrophe without the apostrophe. Replacing part of a date keeps the date, its time and its format instead of swapping day and month or leaving text.
  ([#662](https://github.com/EmilioGiordano/Zenkai/issues/662))
- Replace leaves alone the rows a filter hides and the cells an array formula fills, and skips and counts a cell whose formula, date or time it would break. A rewritten formula keeps its number format, and an array formula of one cell stays an array formula.
  ([#662](https://github.com/EmilioGiordano/Zenkai/issues/662))

### Formulas and functions

- An edit that changes many cells no longer takes up to a minute in a workbook with thousands of conditional formats.
  ([#878](https://github.com/EmilioGiordano/Zenkai/issues/878))
- A range that starts with a cell written with its sheet or with `$` and ends in a function or a name, such as `=SUM(Sheet1!B1:INDEX(Sheet1!B:B,3))`, `=SUM($A$1:INDEX(A:A,5))` or a name like `=Data!$A$1:INDEX(Data!$A:$A,COUNTA(Data!$A:$A))`, is calculated, as in Excel. Before, typing one gave `#ERROR!`, and one from a file kept its old value and did not follow edits.
  ([#776](https://github.com/EmilioGiordano/Zenkai/issues/776), [#788](https://github.com/EmilioGiordano/Zenkai/issues/788))
- An edit no longer recalculates every formula with a range that ends in INDEX, such as `=SUM(A1:INDEX(A:A,ROW()))`, only those that can read the edited cell. Ranges that end in OFFSET, INDIRECT or a name are still recalculated after each edit.
  ([#788](https://github.com/EmilioGiordano/Zenkai/issues/788))
- Formulas and names that read a sheet called `R&D`, `100%` or `Item#1` keep the quotes around its name. Before, `='R&D'!A1` was written as `=R&D!A1`, another formula, in the formula bar and in the saved file.
  ([#699](https://github.com/EmilioGiordano/Zenkai/issues/699))
- ROUND, ROUNDUP, ROUNDDOWN and TRUNC round the decimal number you see, as Excel does: `=ROUND(1.005,2)` gives 1.01 instead of 1.
  ([#646](https://github.com/EmilioGiordano/Zenkai/issues/646))
- ROWS and COLUMNS accept the array another function returns, such as `=ROWS(UNIQUE(C2:C41))`, and single values, instead of giving `#VALUE!`.
  ([#647](https://github.com/EmilioGiordano/Zenkai/issues/647))
- DATEDIF with `"md"` matches Excel at month ends, including its zero and negative results: `=DATEDIF(DATE(2000,5,31),DATE(2026,3,1),"md")` gives -2.
  ([#648](https://github.com/EmilioGiordano/Zenkai/issues/648))
- DATEDIF with `"yd"` matches Excel across leap years and month ends: `=DATEDIF(DATE(2000,1,31),DATE(2026,3,31),"yd")` gives 60 instead of 59.
  ([#659](https://github.com/EmilioGiordano/Zenkai/issues/659))
- INT rounds down the decimal number you see, as Excel does: `=INT(2.3*100)` gives 230 instead of 229.
  ([#661](https://github.com/EmilioGiordano/Zenkai/issues/661))
- MROUND rounds ties the way Excel does: `=MROUND(0.285,0.01)` gives 0.29 instead of 0.28.
  ([#660](https://github.com/EmilioGiordano/Zenkai/issues/660))
- FIXED and DOLLAR round the decimal number you see, as Excel does: `=FIXED(1.005,2)` gives 1.01 instead of 1.00, and FIXED shows no minus sign when the result is zero. Very large numbers show 15 digits followed by zeros, and a text longer than 255 characters is `#VALUE!`.
  ([#660](https://github.com/EmilioGiordano/Zenkai/issues/660))
- Numbers very close to zero are no longer taken as zero: `=1E-20=0` gives FALSE and COUNTIF, SUMIF and sorting tell small numbers apart, comparing the first 15 digits as Excel does. `=0.1+0.2=0.3` is still TRUE, and with `=0.1+0.2` in A1 `=COUNTIF(A1,"<=0.3")` gives 1 instead of 0.
  ([#712](https://github.com/EmilioGiordano/Zenkai/issues/712))
- MATCH, VLOOKUP, HLOOKUP, LOOKUP, XLOOKUP and XMATCH compare the exact number, as Excel does: with `=0.1+0.2` in A1, `=MATCH(0.3,A1:A1,0)` gives `#N/A` even though `=A1=0.3` is TRUE.
  ([#724](https://github.com/EmilioGiordano/Zenkai/issues/724))
- A time is rounded to the nearest second before it is shown, as Excel does, so one that falls just short of a full minute no longer shows a minute early: `44730.9923611111` as `h:mm` is 23:49 instead of 23:48. HOUR, MINUTE and SECOND round the same way, and a time that rounds to midnight belongs to the next day in date formats, in DAY, MONTH, YEAR and WEEKDAY, and in a date series filled from it.
  ([#670](https://github.com/EmilioGiordano/Zenkai/issues/670), [#681](https://github.com/EmilioGiordano/Zenkai/issues/681))
- A range can end where INDEX or a name points, as in `=SUM(C1:INDEX(C:C,4))`, a minus sign or `%` works on a whole range, as in `=SUM(-C1:C4)`, and ROWS and COLUMNS measure a name or an INDEX whose cell holds an error.
  ([#660](https://github.com/EmilioGiordano/Zenkai/issues/660))
- Two minus signs in a row work as in Excel: `=SUMPRODUCT(--(A1:A3>0))` counts the matches instead of giving 0, and saving no longer drops them from the formula. Text such as `5%` or `1,000` counts as a number inside an array too.
  ([#693](https://github.com/EmilioGiordano/Zenkai/issues/693))
- COUNT counts the numbers of a computed list, as Excel does: `=COUNT(A1:A3*1)` and `=COUNT({1,2,3})` give 3 instead of 0.
  ([#693](https://github.com/EmilioGiordano/Zenkai/issues/693))
- Functions that read one value work on whole ranges and lists, as in Excel: `=SUMPRODUCT(--ISNUMBER(SEARCH("x",A1:A9)))` counts the texts that hold an x instead of giving 0. This covers the IS functions, SEARCH, FIND, LEN, TRIM, VALUE, EXACT, SUBSTITUTE, UNICODE, NOT and ERROR.TYPE, and ISODD and ISEVEN over lists: over a range they give `#VALUE!`, as in Excel, unless it has a plus sign, as in `=SUMPRODUCT(--ISODD(+A1:A9))`.
  ([#696](https://github.com/EmilioGiordano/Zenkai/issues/696))
- N and T of a range read its first cell, as in Excel, and TYPE of a computed list gives 64.
  ([#696](https://github.com/EmilioGiordano/Zenkai/issues/696))
- COUNTIF, COUNTIFS, SUMIFS, AVERAGEIF, AVERAGEIFS, MAXIFS and MINIFS accept a list or a range of criteria and give one answer for each, as in Excel: `=SUM(COUNTIF(A1:A9,{"yes","no"}))` counts both instead of giving 0.
  ([#696](https://github.com/EmilioGiordano/Zenkai/issues/696))
- A formula of a file that gives a list in one cell, such as `=ISNUMBER(SEARCH({"a","b"},A1))`, shows its first element, as in Excel, instead of `#VALUE!`.
  ([#696](https://github.com/EmilioGiordano/Zenkai/issues/696))
- MATCH, XMATCH, XLOOKUP, VLOOKUP, HLOOKUP and LOOKUP look for every value of a list or a range and give one answer for each, as in Excel: `=XLOOKUP(A1:A9,D1:D50,E1:E50)` fills nine cells. XLOOKUP also searches lists that a formula computes.
  ([#696](https://github.com/EmilioGiordano/Zenkai/issues/696))
- PRODUCT, NPV, CONCAT, TEXTJOIN and AVERAGEA read lists that a formula computes, LARGE and SMALL take a list of positions, and SWITCH, IFS and ISFORMULA answer for each cell of a range, as in Excel.
  ([#696](https://github.com/EmilioGiordano/Zenkai/issues/696))
- AVERAGE, MEDIAN, MAXA, MINA and the functions like them skip the TRUE and FALSE inside a list, COUNTIFS and SUMIFS refuse ranges of different sizes, and `ISBLANK(IF(TRUE,))` is TRUE, as in Excel.
  ([#696](https://github.com/EmilioGiordano/Zenkai/issues/696))
- ROW and COLUMN number every row or column of a range, as in Excel: `=SUM(LARGE(A1:A9,ROW(1:3)))` adds the three largest values instead of only the largest, also with `ROW(INDIRECT("1:3"))`.
  ([#696](https://github.com/EmilioGiordano/Zenkai/issues/696))
- Many SUM, AVERAGE, MIN, MAX, COUNT or COUNTA formulas over the same long range read it once per recalculation instead of once per formula, so `=A2/SUM(A:A)` filled down a large sheet finishes. A running sum such as `=SUM($A$2:A2)` adds only the new row, and conditional formats that compare with a total of a long range share it too.
  ([#733](https://github.com/EmilioGiordano/Zenkai/issues/733))
- NPV ignores the text or TRUE of a cell reached through INDEX, XLOOKUP, a name or a function that picks one, such as IF or CHOOSE, as in Excel: `=NPV(0.1,INDEX(C1:C6,1),B1:B3)` no longer gives `#VALUE!` when C1 holds a text.
  ([#696](https://github.com/EmilioGiordano/Zenkai/issues/696))
- More than 250 other functions work on whole ranges and lists instead of giving `#N/IMPL!`, as in Excel: `=SUMPRODUCT((MOD(ROW(A1:A9),2)=0)*B1:B9)` adds every other row. This covers MOD, ROUND, CHAR, PMT, RANK, ADDRESS and the text, date, time, loan and distribution functions. EDATE, WEEKNUM, DEC2BIN and the others of their family take a computed list and, as in Excel, give `#VALUE!` for a range.
  ([#719](https://github.com/EmilioGiordano/Zenkai/issues/719))
- INDEX with a list of positions gives one value for each, and SUBTOTAL, SUMIF, COUNTIF, COUNTBLANK, N, T, SUM, MAX and STDEV read an OFFSET or INDIRECT with several positions, as in Excel: `=SUMPRODUCT(SUBTOTAL(103,OFFSET(B2,ROW(B2:B100)-ROW(B2),0))*(C2:C100="x"))` counts the rows a filter shows.
  ([#719](https://github.com/EmilioGiordano/Zenkai/issues/719))
- COUNTIF, COUNTIFS, SUMIF, SUMIFS, AVERAGEIF, AVERAGEIFS, MAXIFS and MINIFS accept a single cell as their range, as in Excel: `=COUNTIF(A1,"*urgent*")` gives 1 or 0 instead of `#VALUE!`.
  ([#737](https://github.com/EmilioGiordano/Zenkai/issues/737))
- SUMIF and AVERAGEIF add as many cells as the range of the criterion has, as in Excel: `=SUMIF(A1:A3,2,B1)` adds from B1:B3.
  ([#737](https://github.com/EmilioGiordano/Zenkai/issues/737))
- A typed number keeps its first 15 digits, as in Excel, also inside a formula: `=ROUND(1.004999999999999,2)` gives 1 before and after saving. Numbers read from a file keep all their digits.
  ([#660](https://github.com/EmilioGiordano/Zenkai/issues/660))
- Formulas in opened files that work on a whole range inside SUMPRODUCT give the value Excel gives: `=SUMPRODUCT(ABS(A1:A3))` adds the three cells instead of reading one. The same goes for LOOKUP, INDEX, MMULT, ROWS, CORREL and the other functions that take arrays. Where Excel takes only the cell in line with the formula, as in a plain `=SUM(A1:A3*B1:B3)`, Zenkai does too and shows the `@`. IF, IFS, SWITCH, CHOOSE, IFERROR and IFNA decide with that cell and keep the whole range they give, and WORKDAY reads every holiday. Saving keeps the formulas as they were.
  ([#697](https://github.com/EmilioGiordano/Zenkai/issues/697))
- Typing a formula that works on a whole range, such as `=SUM(ABS(A1:A3))` or `=SUM(A1:A3*B1:B3)`, saves it as the dynamic array Excel saves, so it gives the same value when the file is opened again. Before, it came back with an `@` and read one cell. A formula an earlier version already saved that way has to be typed again.
  ([#343](https://github.com/EmilioGiordano/Zenkai/issues/343))
- A formula that reads a spilled range through another formula shows the new values at once when the spill appears or grows, instead of the old ones until the next full recalculation.
  ([#343](https://github.com/EmilioGiordano/Zenkai/issues/343))
- When a name that pointed at one cell is changed to a range, the formulas already using it take the cell of their own row or column, or give `#VALUE!` outside of them, as in Excel. The value stays the same when the file is opened again.
  ([#730](https://github.com/EmilioGiordano/Zenkai/issues/730))
- A name that holds a constant or a formula, such as `=0.21` or `=SUM(Sheet1!$A$1:$A$5)*2`, gives its value in the cells that use it, as in Excel, and follows the cells it reads. Before, those cells showed `#NAME?` and saved it.
  ([#760](https://github.com/EmilioGiordano/Zenkai/issues/760))
- An edit recalculates only the cells whose names read what changed. Before, every cell that used a name was recalculated after each edit, which was slow with a name used down a long column. A name of several cells is still recalculated at every edit in SUMIF and functions like it, and in formulas with LET or LAMBDA.
  ([#760](https://github.com/EmilioGiordano/Zenkai/issues/760))
- A variable of LET or LAMBDA called like a name hides it, as in Excel: with a name `rate`, `=LET(rate,2,rate+1)` gives 3 instead of `#VALUE!`.
  ([#760](https://github.com/EmilioGiordano/Zenkai/issues/760))
- A formula that shows `#CIRC!`, `#N/IMPL!` or `#ERROR!` because of a name it uses shows it again when the saved file is opened, instead of keeping `#VALUE!` for good.
  ([#760](https://github.com/EmilioGiordano/Zenkai/issues/760))
- A name that reads a table, such as `=Sales[Price]`, keeps its text while the file holds the table, and is saved as the cells it reads once a save drops it, instead of naming a table the file lacks.
  ([#760](https://github.com/EmilioGiordano/Zenkai/issues/760))
- A LAMBDA that calls itself without end, or too many times, gives `#NUM!` in its cell, as in Excel, instead of closing the app, whether it is typed, pasted or comes in a file. One that ends can call itself thousands of times. Names that each call the one before twice also end with `#NUM!` instead of calculating forever.
  ([#784](https://github.com/EmilioGiordano/Zenkai/issues/784))
- `SUBTOTAL(110,...)` and `SUBTOTAL(111,...)`, the variances, leave out the rows hidden by hand, as 101 to 109 already did and as in Excel. Before, they counted them and gave another number.
  ([#794](https://github.com/EmilioGiordano/Zenkai/issues/794))
- Array formulas in files made by libraries such as openpyxl show all their values, instead of only the first.
  ([#746](https://github.com/EmilioGiordano/Zenkai/issues/746))
- A formula finds a sheet whatever the case its name is typed in, so `=sales!A1` reads the sheet Sales instead of giving `#REF!`.
  ([#715](https://github.com/EmilioGiordano/Zenkai/issues/715))
- A number read as text has at most 15 digits, as in Excel: `LEN(0.1+0.2)` is 3 and `(0.1+0.2)&"x"` is `0.3x`. TYPE of a range of one cell gives the type of the cell.
  ([#731](https://github.com/EmilioGiordano/Zenkai/issues/731))
- A number under the Text format is shown with its decimals, and formats with a currency code such as `[$ARS]` or the year `e` no longer show `#VALUE!`. A currency written after the number is shown after it.
  ([#765](https://github.com/EmilioGiordano/Zenkai/issues/765))
- Renaming a name that holds a LAMBDA now renames its calls too, which gave `#NAME?` after it.
  ([#870](https://github.com/EmilioGiordano/Zenkai/pull/870))
- A time held as text, such as `12:30`, works as a number in a formula, as in Excel, instead of giving `#VALUE!`.
  ([#764](https://github.com/EmilioGiordano/Zenkai/issues/764))
- A LET or LAMBDA variable set to a cell through IF, IFS, SWITCH, INDEX or XLOOKUP works as that cell in COUNTIF, SUMIF, NPV and the like, as in Excel.
  ([#876](https://github.com/EmilioGiordano/Zenkai/pull/876))
- A plain LET formula over a range takes the cell of its row, as Excel does, instead of the first cell.
  ([#730](https://github.com/EmilioGiordano/Zenkai/issues/730))
- A formula that gives several cells fills them at once when the list that blocked it gets smaller, instead of showing `#SPILL!` until the next edit.
  ([#767](https://github.com/EmilioGiordano/Zenkai/issues/767))
- XLOOKUP and XMATCH no longer take a blank cell for 0 or an empty text when they look for the next smaller or larger item, as in Excel.
  ([#632](https://github.com/EmilioGiordano/Zenkai/issues/632))
- IMSUM and IMPRODUCT take many values and ranges, as in Excel.
  ([#743](https://github.com/EmilioGiordano/Zenkai/issues/743))
- ISFORMULA and SHEET of a name give the errors Excel gives instead of `#ERROR!`.
  ([#592](https://github.com/EmilioGiordano/Zenkai/issues/592))
- Cells in a circle that also read a broken reference show the same error after an edit and after a full calculation.
  ([#923](https://github.com/EmilioGiordano/Zenkai/issues/923))

### Excel tables

- Deleting a column that a table reference names at either end, such as `Price` in `=SUM(Sales[[Quantity]:[Price]])`, gives `#REF!`, as in Excel. Before, the formula went on adding the columns that were left, with no warning. Deleting a column in between only takes it out of the total, and undo gives the formula and the table back.
  ([#763](https://github.com/EmilioGiordano/Zenkai/issues/763))
- Deleting a column of a table keeps the table, in the workbook and in the saved file, with its other columns, and the formulas that name them keep their text. Deleting another column later still gives `#REF!` in the formulas that name it, as in Excel. Before, the first delete turned the table into plain cells and its references into ranges, so a later one left a number.
  ([#785](https://github.com/EmilioGiordano/Zenkai/issues/785))
- Inserting columns inside a table makes them part of it, in the workbook and in the saved file, with the headers `Column1`, `Column2` and so on, as in Excel (`Columna1` in Spanish). The formulas that name the table keep their text, and a span such as `Sales[[Quantity]:[Price]]` also reads the columns inserted between its ends. Before, the table was turned into plain cells.
  ([#785](https://github.com/EmilioGiordano/Zenkai/issues/785))
- SUBTOTAL leaves out the rows the filter of a table hides also after inserting or deleting rows or columns moves the table, as in Excel. Before, it could count some of them, with no error, until the file was opened again. Goal Seek also reads a moved table where it is now.
  ([#793](https://github.com/EmilioGiordano/Zenkai/issues/793))
- SUBTOTAL over a filtered table is about 4.5 times faster: 10 formulas over 200,000 rows take 0.15 s instead of 0.7 s after an edit.
  ([#793](https://github.com/EmilioGiordano/Zenkai/issues/793))
- A table name with empty brackets or alone, as in `=ROWS(Sales[])` or `=VLOOKUP("b",Sales,2,FALSE)`, reads the data of the table in every function, as in Excel, instead of giving `#NAME?`.
  ([#763](https://github.com/EmilioGiordano/Zenkai/issues/763))
- A damaged file whose table gives a range that cannot be read opens and keeps the formulas naming that table, instead of closing the app.
  ([#763](https://github.com/EmilioGiordano/Zenkai/issues/763))
- When a save loses a table and an undo brings it back in Zenkai, the formulas that read it are saved with its cells instead of with a name the file does not have.
  ([#955](https://github.com/EmilioGiordano/Zenkai/issues/955))

### Agents

- Rejecting a change of an agent gives a cell back its exact value, type and number format, and a formula that fills several cells fills them again. A format you gave the cell after the change stays. Before, a time came back as text, and a date could come back with its day and month swapped.
  ([#786](https://github.com/EmilioGiordano/Zenkai/issues/786))
- Changes an agent wrote and you have not decided on follow their cells when rows, columns or sheets are inserted, deleted, moved, copied, renamed or undone, so Reject puts the old contents back in the right cells. Before, it could write them in other cells. A deleted cell leaves the review.
  ([#795](https://github.com/EmilioGiordano/Zenkai/issues/795))
- Reject keeps the pending agent changes when it cannot run, such as during a Goal Seek preview or while a command is running, and says why. Before, they left the review without being put back.
  ([#795](https://github.com/EmilioGiordano/Zenkai/issues/795))
- The buttons and shortcuts of the agent review work while Find and Replace is open, and say why when a cell is being edited. Before, they did nothing.
  ([#795](https://github.com/EmilioGiordano/Zenkai/issues/795))
- A notice tells how many agent changes can no longer be rejected one by one, because a sort, a cut or an edit made it unsafe or because the review is full. They stay as the agent left them.
  ([#795](https://github.com/EmilioGiordano/Zenkai/issues/795))
- While the workbook is calculating, Keep, Keep all and the Reject of one cell say so and change nothing, as the marks may be about to move. Reject all waits its turn. Before, a change shown as kept could still be put back by an earlier Reject.
  ([#795](https://github.com/EmilioGiordano/Zenkai/issues/795))
- Pasting after an agent changed the workbook no longer clears what the agent wrote or brings back the old formulas.
  ([#725](https://github.com/EmilioGiordano/Zenkai/issues/725))
- Rejecting an agent's change gives back array formulas written over more than once, and the values a file stored for formulas Zenkai cannot calculate.
  ([#800](https://github.com/EmilioGiordano/Zenkai/issues/800))
- With a filter on, deleting, pasting or filling over filtered rows no longer takes the agent changes in the hidden rows out of the review; they can still be rejected.
  ([#804](https://github.com/EmilioGiordano/Zenkai/issues/804))
- Rejecting an agent's change over an array formula, or a redo that writes one again, gives the right value at once to the formulas above it that read its other cells. Before, they could show `#VALUE!`, and be saved with it, until the next calculation.
  ([#972](https://github.com/EmilioGiordano/Zenkai/issues/972))

### Window and appearance

- The title bar has a "Type a command" field, with its shortcut, that opens the command palette. The palette opens where the file search does while the rest of the window dims, fits narrow windows instead of being cut off, and the field becomes a search button under 720 px. The workbook name moves to the left of the title bar, and F6 reaches the title bar after the other panes (Shift+F6 from the sheet goes straight to it).
  ([#643](https://github.com/EmilioGiordano/Zenkai/issues/643))
- The theme button is now in the title bar and opens a theme picker under it: a swatch of every theme, dark and light headings, a search, and a footer that says what Enter and Esc do. The whole window takes the theme of the highlighted row at once, with the pointer or the arrow keys, and Esc puts yours back. "Follow the system" is the first row, so picking a theme can be undone. "Select theme" in the palette is also found by "dark mode", and the command that steps through the themes is called "Next theme".
  ([#643](https://github.com/EmilioGiordano/Zenkai/issues/643))
- The file search (Ctrl+E) fits narrow and short windows instead of being cut off, as the command palette does.
  ([#663](https://github.com/EmilioGiordano/Zenkai/issues/663))
- In the command palette, a name too long for its row ends in an ellipsis before its shortcut instead of pushing it out of sight.
  ([#663](https://github.com/EmilioGiordano/Zenkai/issues/663))
- The tooltip of the Cancel button no longer stays on screen when a file finishes opening.
  ([#634](https://github.com/EmilioGiordano/Zenkai/issues/634))

### Linux

- The Linux app starts on Ubuntu 22.04 and later, and on other systems with glibc 2.35 or later. The 0.1.4 one asked for a newer C library than most of them have, and closed at once.
  ([#978](https://github.com/EmilioGiordano/Zenkai/issues/978))

## [0.1.4]

### Selection and navigation

- Several whole columns or rows can be selected with the mouse, as in Excel: drag across the headers, Shift+click to extend from the active cell, Ctrl+click (Cmd+click on macOS) to add an area. Ctrl+Space and Shift+Space turn every area into whole columns or rows, and Shift+arrows then keep one. Copy takes every area in sheet order as one clip that pastes side by side or stacked, with one dashed frame per area; Insert and Delete rows or columns act on every area in one undo step, and after an insert the new blank lines stay selected; the status bar totals cover every area; a right click on a header inside any selected line keeps the selection; and in a read-only workbook every editing command says so and Copy still works.
  ([#272](https://github.com/EmilioGiordano/Zenkai/issues/272))
  <img src="docs/changelog/0.1.4/multi-column-selection.png" alt="Several whole columns selected, dark theme" width="49%"> <img src="docs/changelog/0.1.4/multi-column-selection-light.png" alt="Several whole columns selected, light theme" width="49%">
- With several whole columns or rows selected, dragging the border of one of them resizes it live with a tip that reads its size as Excel does (`Width: 13.00 (96 pixels)`), and on release every selected line takes that size in one undo step. Double-clicking the border, AutoFit, Column Width and Row Height act on every selected line, and the dialogs list the selected runs (`B:C, F, +3 more`).
  ([#272](https://github.com/EmilioGiordano/Zenkai/issues/272))
- With several areas selected (Ctrl+[ and Ctrl+]), Delete, Ctrl+Enter, Clear Formats, Clear All, every formatting command (font, fill, borders, number format, alignment, rotation), Format Cells, AutoFit and Hide or Unhide apply to every area in one undo step, and the commands Excel refuses on multiple selections (Cut, Copy, Paste, Fill Down and Right, Fill Series, Sort, Filter, Remove Duplicates, Text to Columns, Insert and Delete, Paste Special, Row Height and Column Width, conditional formatting and a few more) say "This action won't work on multiple selections." instead of acting on the first area alone. A right click inside any selected area keeps the selection.
  ([#461](https://github.com/EmilioGiordano/Zenkai/issues/461))
- The Name Box takes several areas separated by the list separator of the language (a semicolon in Spanish) or a comma, such as `C3;E5:F6`, and selects all of them; a part that is not a reference shows the usual notice instead of being dropped.
  ([#491](https://github.com/EmilioGiordano/Zenkai/issues/491))
- `Ctrl+[` selects the active cell's direct precedents and `Ctrl+]` selects its direct dependents on the active sheet, switching sheets when the first precedent lives on another sheet; both commands appear in the Edit group of the command palette. The dependents are looked up in the background, and a notice says so when the search stopped at its limit.
  ([#423](https://github.com/EmilioGiordano/Zenkai/issues/423))
- Select Visible Cells Only (Alt+;) keeps hidden rows and columns out of the next copy, so copying `A1:A10` with rows 3 to 5 hidden pastes 7 rows.
  ([#339](https://github.com/EmilioGiordano/Zenkai/issues/339))
- Undoing an insert of several column or row areas selects the original areas again.
  ([#523](https://github.com/EmilioGiordano/Zenkai/issues/523))

### Editing and fill

- Ctrl+V of cells copied in Zenkai fills a selection as Excel does: one copied cell goes into every selected cell, a block repeats across a selection that holds it a whole number of times in both directions, and any other selection takes the block once. A cut and a whole row or column are pasted once. The fill is one undo step.
  ([#522](https://github.com/EmilioGiordano/Zenkai/issues/522))
- Fill Series (palette, Edit group) fills rows or columns from the cells of the selection as Excel's Home, Fill, Series does: Linear, Growth, Date and AutoFill, Date unit, Step value and Stop value. It asks before replacing cells, shows the busy pill on large fills, which Esc or Cancel filling stops, and is one undo step.
  ([#420](https://github.com/EmilioGiordano/Zenkai/issues/420))
  <img src="docs/changelog/0.1.4/fill-series.png" alt="Fill Series dialog, dark theme" width="49%"> <img src="docs/changelog/0.1.4/fill-series-light.png" alt="Fill Series dialog, light theme" width="49%">
- Paste Special (Ctrl+Alt+V, also in the command palette and the cell menu) pastes the cells copied in Zenkai as All, Formulas, Values or Formats, optionally Transposed, as one undo step. Formulas keep the target's formats, Formats keep the target's contents, Values paste the computed values only, and a transposed formula reads the cells its original read with the row and column offsets swapped. After a Cut only All is offered. A paste past the sheet edge or a transposed one over its own source or merged cells is refused with a notice.
  ([#383](https://github.com/EmilioGiordano/Zenkai/issues/383))
  <img src="docs/changelog/0.1.4/paste-special.png" alt="Paste Special dialog, dark theme" width="49%"> <img src="docs/changelog/0.1.4/paste-special-light.png" alt="Paste Special dialog, light theme" width="49%">
- Paste Special also has Operation (None, Add, Subtract, Multiply, Divide) and Skip blanks. The operation uses the computed value of each copied cell and rewrites a destination formula as Excel does (`=(C2*49)+10`) instead of freezing it; text destinations are left alone and counted, blank ones count as 0. A copied cell fills any selection, and a block fills a selection that holds it whole times. A paste that would turn cells into errors or zeros asks first, Continue checks the sheet again, large pastes show the busy pill and Esc or Cancel paste special stops them.
  ([#419](https://github.com/EmilioGiordano/Zenkai/issues/419))
- Double-clicking the fill handle fills down to the end of the neighbouring column's data (the left column, else the right one), stopping above any cell that already holds data and skipping rows an AutoFilter hides; the same command is Fill down to the neighbouring data in the command palette. Holding Ctrl (Option on macOS) while dragging the handle swaps copying and continuing a series, the status bar names the mode and the pointer shows the plus cursor. Each fill is one undo step, and a fill over 1,000,000 cells is refused with a warning.
  ([#386](https://github.com/EmilioGiordano/Zenkai/issues/386))
- A cell emptied by an empty fill (Ctrl+Enter with nothing typed) over a text cell that had been extended with the fill handle reads back empty, as in Excel, instead of a lone apostrophe in the formula bar, Find and Go To.
  ([#622](https://github.com/EmilioGiordano/Zenkai/issues/622))
- Under the Spanish interface a typed date such as `1/2/2026` reads day first and dates show Spanish month names, as in Excel; `1/2` typed into a fraction cell is one half.
  ([#531](https://github.com/EmilioGiordano/Zenkai/issues/531))
- AutoSum is a split button in the toolbar: the button runs Sum (Alt+=) and its arrow lists Sum, Average, Count Numbers, Max and Min, which are also in the command palette. Over a selection that has an empty last row and an empty last column, the totals fill both and the corner too; a column of text gets no total, and a selection that would need more than 20,000 totals changes nothing and says so.

### Formatting

- Conditional Formatting, Highlight Cells Rules: Greater Than, Less Than, Between, Equal To, Text that Contains and Duplicate Values, with a live preview of the visible cells, and Clear Rules from Selected Cells, from the toolbar and the palette. Rules are saved in xlsx and rules Zenkai does not support are kept.
  ([#421](https://github.com/EmilioGiordano/Zenkai/issues/421))
  <img src="docs/changelog/0.1.4/highlight-cells-rules.png" alt="Greater Than rule with live preview, dark theme" width="49%"> <img src="docs/changelog/0.1.4/highlight-cells-rules-light.png" alt="Greater Than rule with live preview, light theme" width="49%">
- Cells show the format their conditional formatting rules give them, with Excel's dark red text lifted on a dark sheet.
  ([#421](https://github.com/EmilioGiordano/Zenkai/issues/421))
- Cell borders are drawn in the colour the file gives them, one per side, and the Red Border preset of conditional formatting draws a red border instead of one in the text colour; a border without a colour keeps following the theme.
  ([#443](https://github.com/EmilioGiordano/Zenkai/issues/443))
- Format Cells has a Font tab (Ctrl+Shift+F, or Ctrl+1 once it was the last tab used) with the installed font names, Regular, Italic, Bold and Bold Italic, sizes from 1 to 409 in half points, underline, strikethrough, font colour and a preview. OK applies only what was changed, on both tabs, so a selection with mixed fonts or number formats keeps them, and one OK is one undo step; a double or accounting underline from the file is kept.
  ([#384](https://github.com/EmilioGiordano/Zenkai/issues/384))
- Text orientation: a toolbar Orientation menu after Shrink to fit and command palette entries in the Format group set Angle Counterclockwise (45 degrees), Angle Clockwise (minus 45), Vertical Text (one upright character per line), Rotate Text Up (90) and Rotate Text Down (minus 90), and a new Alignment tab in Format Cells (Ctrl+1) adds an Orientation dial, a Degrees field from minus 90 to 90 and Vertical text, next to the horizontal and vertical alignment, Wrap text and Shrink to fit. Text at an angle is drawn at that angle, clipped to its cell, and wrapped text turns as one block; the rotation is read from and written to `.xlsx` (`textRotation`), and values the grid cannot draw are kept as they are on save. Ranges over 200,000 cells run in the background and can be cancelled with Esc.
  ([#418](https://github.com/EmilioGiordano/Zenkai/issues/418))
- Choosing the checked Orientation option again (Angle Counterclockwise, Angle Clockwise, Vertical Text, Rotate Text Up, Rotate Text Down), from the More menu or the command palette, turns the text back to 0 degrees in one undo step, as Excel does.
  ([#457](https://github.com/EmilioGiordano/Zenkai/issues/457))
- Align top, Align middle and Align bottom join the toolbar next to the horizontal ones, and Shrink to fit scales the text down to the cell width instead of overflowing into the neighbour or showing `####`. Both save to the file, undo in one step and repeat with F4; Wrap and Shrink exclude each other, and vertical Justify and Distributed from a file keep working with no button pressed.
  ([#382](https://github.com/EmilioGiordano/Zenkai/issues/382))
- Center Across Selection paints OOXML `centerContinuous` as Excel does: the text is centred over the adjacent empty cells that share the alignment, with a toolbar button after Align right and a command palette entry in the Format group (no default chord), saved and reopened as itself.
  ([#385](https://github.com/EmilioGiordano/Zenkai/issues/385))
- Format Painter copies cell formatting from the selection onto another range (or onto several ranges when locked by double-clicking the toolbar button or pressing Ctrl+Alt+Shift+C), tiling by Excel's rule as one undo step while leaving values, formulas, conditional formatting, data validation and merges untouched; also works from the keyboard with Ctrl+Shift+C and Enter or Ctrl+Shift+V.
  ([#364](https://github.com/EmilioGiordano/Zenkai/issues/364))

### Data tools

- AutoFilter: Ctrl+Shift+L (Cmd+Shift+F on macOS) and Data > Filter in the command palette turn filter buttons on the header row of the current region or the selection. Each button opens a list of the column's values with search, Select All, Sort A to Z and Z to A, and Clear filter; filtered rows hide, row numbers turn blue and the status bar says "N of M records found". Typing, Delete, Fill, Copy, Cut, single-value Paste and the status bar totals touch the visible rows only, and pasting several rows into hidden ones is refused. A filter made in Excel opens filtered and is kept when the file is saved.
  ([#340](https://github.com/EmilioGiordano/Zenkai/issues/340))
- Ctrl+Shift+L now filters while the grid has the focus, so the agent chat also answers to the new Ctrl+Alt+J in every context; Ctrl+Shift+L still focuses the chat anywhere outside the grid.
  ([#340](https://github.com/EmilioGiordano/Zenkai/issues/340))
- Remove duplicates… (command palette, cell and header menus) deletes the rows of a table that repeat the checked columns, as Excel's Data > Remove Duplicates does: the first row is kept, the rows below move up, and the comparison is by the values shown, ignoring case. A dialog picks the columns and whether the first row is a header, data next to a selection asks first, and it is one undo step that says how many rows went and how many remain.
  ([#362](https://github.com/EmilioGiordano/Zenkai/issues/362))
- Quick Sort moves each cell's formatting (number and date formats, fills, borders, fonts and alignment) with its row and restores both values and formats in one undo step, and leaves a detected header row in place as Excel's "My data has headers" guess does.
  ([#424](https://github.com/EmilioGiordano/Zenkai/issues/424))
- The engine splits one column into several as Excel's Convert Text to Columns does: by Tab, Semicolon, Comma, Space or another character (consecutive ones as one, `"` or `'` as text qualifier) or by fixed widths, each piece General, Text, a date in one of six orders, or skipped, with Excel's decimal, thousands and trailing minus options. It counts the cells it would overwrite and the formulas it would turn into values over the whole selection, writes static values as one undo step and can be cancelled with nothing written.
  ([#413](https://github.com/EmilioGiordano/Zenkai/issues/413))
- Numbers stored as text show a green triangle, and Alt+Shift+F10 or the cell's error button offers Convert to Number and Ignore Error, also in the palette. Conversion keeps as text the numbers that would lose digits, and ignored errors are saved in xlsx as Excel does.
  ([#422](https://github.com/EmilioGiordano/Zenkai/issues/422))
- Goal Seek (palette, Data group) finds the value of one number that brings a formula to a target, as Excel's Data, What-If Analysis, Goal Seek does: Set cell, To value and By changing cell, then a status with the target and the current value. It tries up to 100 values with Excel's 0.001 tolerance on a copy, then the sheet shows the solution behind the status, which is modal: edits, undo, redo, Save and Save As wait until OK keeps the values as one undo step or Cancel puts the old ones back and leaves nothing in the history.
  ([#381](https://github.com/EmilioGiordano/Zenkai/issues/381), [#491](https://github.com/EmilioGiordano/Zenkai/issues/491))
  <img src="docs/changelog/0.1.4/goal-seek.png" alt="Goal Seek result, dark theme" width="49%"> <img src="docs/changelog/0.1.4/goal-seek-light.png" alt="Goal Seek result, light theme" width="49%">
- The find bar (Ctrl+F, Ctrl+H) has Excel's Find and Replace options: Options >> shows Within (Sheet or Workbook), Search (By Rows or By Columns), Look in (Formulas or Values), Match case and Match entire cell contents, remembered until Zenkai closes. Look in: Formulas matches what the formula bar shows and Values what the cell shows, skipping hidden and filtered rows. Replace mode adds Replace All, Replace and Find Next buttons: Replace first selects a match, then replaces it and moves on; Replace All works on the sheet, the selected cells or the whole workbook (hidden sheets skipped) as one undo step, says how many cells it changed and how many it could not, and Esc or Cancel stops a long search or replace with nothing written. Enter in Replace with: now finds the next match instead of replacing everything.
  ([#146](https://github.com/EmilioGiordano/Zenkai/issues/146))
  <img src="docs/changelog/0.1.4/find-and-replace.png" alt="Find and Replace options and Find All, dark theme" width="49%"> <img src="docs/changelog/0.1.4/find-and-replace-light.png" alt="Find and Replace options and Find All, light theme" width="49%">
- Find All lists every match under the find bar with its book, sheet, defined name, cell, value and formula, up to 100,000 cells. Up, Down, Page Up, Page Down, Home and End or a click select a match in the grid, Enter or a double click also moves to the grid, and Find Next moves the list with it. The list closes when the workbook or an option changes.
  ([#146](https://github.com/EmilioGiordano/Zenkai/issues/146))

### Formulas and functions

- A formula keeps the parentheses it was typed with, as in Excel: `=(A1*2)+1` no longer reads back as `=A1*2+1`, and Paste Special with an operation writes `=(C2*49)+10`.
  ([#432](https://github.com/EmilioGiordano/Zenkai/issues/432))
- VLOOKUP, HLOOKUP, MATCH, XLOOKUP and XMATCH find exact matches by one rule, as in Excel: a blank cell no longer matches FALSE, 0 or "", and case and number rounding agree across them.
  ([#213](https://github.com/EmilioGiordano/Zenkai/issues/213))
- XLOOKUP with a return range of several columns (or rows) spills the matching row (or column), as Excel does, instead of `#VALUE!`.
  ([#334](https://github.com/EmilioGiordano/Zenkai/issues/334))
- A spilling formula that uses `@`, such as `=B1:B3+@C1:E1`, keeps the `@` when the file is saved instead of reopening without it.
- Formula AutoComplete now offers every function Zenkai calculates, such as `TEXTBEFORE`, `TEXTAFTER` and `REGEXEXTRACT`, and shows the arguments of the highlighted one.
  ([#336](https://github.com/EmilioGiordano/Zenkai/issues/336))
- A workbook in the 1904 date system (saved by Excel for Mac with "Use 1904 date system") shows its dates as Excel does instead of 4 years and 1 day early: typed dates, DATE, TODAY, YEAR, DATEVALUE and every other date function use that system, and saving keeps it.
  ([#379](https://github.com/EmilioGiordano/Zenkai/issues/379))

### Rows, columns and sheets

- Row Height… and Column Width… set an exact size for the selected rows or columns, in Excel's units (points and characters), as one undo step; zero hides them, and a selection of every row or column sets the size of the sheet. AutoFit row height and AutoFit column width fit each selected line to its content, from the palette, the row and column header menus (which also gain Hide and Unhide) and, for a row, a double click on the bottom edge of its header.
  ([#338](https://github.com/EmilioGiordano/Zenkai/issues/338))
- AutoFit Row Height fits every row of the selection, as in Excel, however many rows hold wrapped text beside merged cells, and a selection too large to fit says so instead of leaving rows at their old height.
  ([#619](https://github.com/EmilioGiordano/Zenkai/issues/619))
- A sheet's default row height and column width are read from the file, drawn and written back, so a file that sets them keeps them.
- Column widths follow Excel's own model: a file's `<col width>` draws at Excel's pixels (a column Excel shows as 20 characters is 145 px, not 150) and a width set here is saved as Excel stores it (`20.7109375`).
- The sheet tab menu has Tab color, Hide and Unhide. A tab color is a bar along the bottom of the tab, chosen from the Office theme and standard colors or cleared with No color, and it is saved in the file. Hide takes the active sheet out of the tab strip, and Unhide lists the hidden sheets so several come back at once. Each is one undo step, and Ctrl+Page Up, Ctrl+Page Down and Move left or right skip hidden sheets.
  ([#337](https://github.com/EmilioGiordano/Zenkai/issues/337))
- A file whose sheets are all hidden opens showing its first hidden sheet, with a notice, and saves without changing any sheet state.
- Gridlines and Headings follow each sheet's saved view, so a file saved by Excel with them off opens without them, and the View commands Gridlines, Formula Bar and Headings in the command palette turn them on and off, saved back to the file (Formula Bar is remembered by the app, never in a file).
  ([#335](https://github.com/EmilioGiordano/Zenkai/issues/335))

### Excel tables and notes

- Rows inserted inside an Excel table take the formula of each calculated column, as in Excel, so a total such as `SUM(Table1[@[Jan]:[Dec]])` reaches the new rows; one undo takes back the rows and their formulas.
  ([#624](https://github.com/EmilioGiordano/Zenkai/issues/624))
- Inserting or deleting rows or columns on a sheet whose relationships hold only notes keeps them: each note, with its threaded comment and replies, moves with its cell as in Excel instead of being dropped on the next save. A note whose cell is deleted goes with it, with no warning, and Undo brings it back. A moved note shows at Excel's default size and position. Notes beside pictures, charts or links, or in parts Zenkai cannot read with certainty, are still dropped and reported.
  ([#247](https://github.com/EmilioGiordano/Zenkai/issues/247))
- On a sheet with both an Excel table and notes, inserting or deleting rows or columns moves the notes and the table together, Undo and Redo bring both back, and the save keeps both without a warning, as in Excel. A move that drops the table, such as a column inserted inside it, still drops the notes with it and the save says so.
  ([#517](https://github.com/EmilioGiordano/Zenkai/issues/517))
- Saving after an edit that unlinks an Excel table, such as renaming one of its headers, no longer leaves another sheet naming that table, which Excel had to repair: those formulas are written as the ranges they read.
  ([#611](https://github.com/EmilioGiordano/Zenkai/issues/611))

### Files, saving and large files

- The warning shown when a workbook opens with content Zenkai cannot edit no longer stays on screen over the next workbook after switching tabs, and saving after deleting a sheet that holds an Excel table no longer warns that Excel tables will be lost: as in Excel, the table goes with its sheet.
  ([#547](https://github.com/EmilioGiordano/Zenkai/issues/547))
- A workbook whose protection locks nothing, such as the empty one openpyxl writes in every file, saves in place with Ctrl+S instead of warning that workbook protection would be lost; a protection that locks the structure, the windows or the revisions, or holds a password, still warns.
  ([#368](https://github.com/EmilioGiordano/Zenkai/issues/368))
- Select Current Region (Ctrl+*), Quick Sort from one cell, Remove Duplicates and Generate Data find the whole current region of a table of more than a million rows instead of stopping at 2,000,000 cells. A large sheet is read in the background with a "Finding the data" pill; when the data is too scattered for its edges to be found, the command says so and does nothing instead of acting on part of the table. Sorting more than 1,000,000 cells at once is still refused by the engine, with the real count.
  ([#464](https://github.com/EmilioGiordano/Zenkai/issues/464))
- Every edit's undo step is kept in memory once instead of twice, so a large Format Painter paint or Remove Duplicates no longer holds a second copy of its changes for as long as the workbook is open.
  ([#376](https://github.com/EmilioGiordano/Zenkai/issues/376))

### Interface and accessibility

- F6 and Shift+F6 move the keyboard focus between the panes of a workbook, as in Excel: the grid, the toolbar, the Name Box and formula bar, the sheet tabs, the sidebar and the chat, skipping the ones that are closed. Each stop shows a focus ring for keyboard use only, Esc returns to the grid, Tab stays inside a pane, and Left and Right on the sheet tabs switch sheets. F6 while typing in a cell or the formula bar enters the text first, and it does nothing inside a dialog, a menu or another bar. F6 no longer opens a closed sidebar; Ctrl+Alt+B does. A keymap entry for the old "Move focus between the grid and the sidebar" command now rebinds "Move focus to the next pane".
  ([#218](https://github.com/EmilioGiordano/Zenkai/issues/218))
- The toolbar moves the controls that do not fit into a More menu, so nothing is clipped with the sidebar open at 1280 px or at a larger interface scale.
  ([#431](https://github.com/EmilioGiordano/Zenkai/issues/431))
- Running Row height… or Column width… (and every other dialog-opening command) from the command palette closes the palette as the dialog opens, so the dialog keeps the focus and Esc or the next click no longer lands on a stale palette.
  ([#370](https://github.com/EmilioGiordano/Zenkai/issues/370), [#387](https://github.com/EmilioGiordano/Zenkai/issues/387))
- The context menus gain Excel's entries: Format cells… (Ctrl+1) in the cell, row header and column header menus, and Move or copy… in the sheet tab menu with a Move or Copy dialog. The dialog moves the active sheet before a chosen sheet or to the end, or copies it there in one undo step named like Duplicate, and grid menus scroll instead of running past a short window.
  ([#144](https://github.com/EmilioGiordano/Zenkai/issues/144))
- The CSV Open dialog no longer cuts or overlaps its texts: no block that holds wrapping text has a fixed height any more, so a long label, hint, note or warning grows its block instead of spilling over the next one, and the warning that tells you to choose Text is never clipped. The dialog can be resized with its left, right and bottom edges and both bottom corners (a grip marks the bottom-right one) between 760 x 640 and the window, and the preview shows more rows and columns as it grows, up to 40 rows. The size is kept while the dialog is open and Esc during a drag puts it back.
  ([#490](https://github.com/EmilioGiordano/Zenkai/issues/490))
- The Text to Columns wizard is laid out as designed: a one-line header with the step on the right and a 520 px width, one primary button per step (Next, then Finish) with Back and Next dimmed and out of the Tab order when they do nothing, descriptions that wrap inside a group box, delimiters in two columns with Other: shown once, the text qualifier and the date order as comboboxes (Alt+Down or Down opens, Esc closes only the list), previews as tables with real columns, the result columns as one Tab stop (Left, Right, Home and End pick a column, Up and Down scroll) with a "Column n of m" line under them, and Advanced at the left of the footer. Step 3 now tabs through the data format first, then the result columns.
  ([#466](https://github.com/EmilioGiordano/Zenkai/issues/466))
- The focus ring in dialogs and the toolbar is a thin line, a 1 px gap and a 1 px line in the theme's ring colour, and it shows only after a key press, not after a click. A text field turns its border to the ring colour while it has focus, 2 px in High Contrast.
  ([#466](https://github.com/EmilioGiordano/Zenkai/issues/466))
- Dialogs have a calmer look: neutral hairline borders on fields, comboboxes and buttons, a soft halo instead of a saturated outline on focus, a neutral primary button and neutral checked marks, muted secondary text, and sections that sit straight on the dialog with a hairline between them, in Text to Columns, Series, Goal Seek, Paste Special, Remove Duplicates (the other dialogs get the new buttons for now). The keyboard focus ring on a radio or a checkbox is a ring set off by a gap over a washed row, and it still shows only after a key press. The keyboard-highlighted row of a list has a bar at its left edge. High Contrast keeps white lines, yellow focus and boxed sections.
  ([#473](https://github.com/EmilioGiordano/Zenkai/issues/473))
- The same calm look reaches the agent review bar and its popover, the approval and held-settings strips, the notification and update cards, What's new, the sheet rename bar, the error-convert menu and the chosen color mode card: hairlines in place of filled boxes, one primary button, and only the error icon in color. A click on a button of a strip, card or the review bar no longer takes the focus from the grid or the cell being edited, the review popover buttons are not Tab stops (Alt+J and Alt+K still act), the focus goes back to the grid when a strip or the review bar closes while holding it.
  ([#476](https://github.com/EmilioGiordano/Zenkai/issues/476))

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

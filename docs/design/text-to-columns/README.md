# Text to Columns — design (issue #413)

Self-contained HTML boards (no scripts, no network; fonts only, like the approved
mockups). Tokens copy `remove-duplicates` / `paste-special`
(`t-dark`, `t-light`, `t-hc`). Excel's wording goes on every label; Spanish labels
follow Excel's Spanish UI.

Files: `Entry.html` (palette Data group and context menu placement, whole-column
start drawn on Steps 1, 2 and 3 with the step and range in the title, dark), `Step1.html` (Delimited or Fixed width with preview, Original
data type heading on both boards, cells that are not text marked (left as it is), dark),
`Step2-delimited.html` (checkboxes, Other as two stops, consecutive delimiters,
text qualifier, split lines, dark),
`Step2-fixedwidth.html` (ruler, break lines with min/max, selected-line keyboard
pick, caption above the box, dark),
`Step3.html` (per-column format; six states: Text with the extra-columns warning on
A1:A250, General with its note, Date enabled, Date with the six orders open, skip,
and every column skipped refused in place; no counts before Finish, dark),
`Destination.html` (the real step 3 with the field in each state: default, invalid,
other sheet, valid $B$1 with no count, and past XFD, overlap and past the last
row after the Finish scan; focus ring on every refusal; Finish enabled; the same
three refusals found by Finish from Step 1 or 2, which move the wizard to Step 3, dark),
`Advanced.html` (Advanced as its own modal dialog with the
Separators / Separadores group; OK stays enabled and refuses in place, dark),
`Overwrite.html` (Finish-scan alertdialog over the inert wizard with Cancel focused:
overwrite and formula, formulas alone, General losses alone from Step 1, all
together, unparsed dates alone, text General turns into a date alone, {range} for
scattered cells, the wide-rows line once on an A1:A250 selection, the too-large
Warning card; plural count templates; array-formula and
merged refusals as Warning cards, never focused, over the live wizard, also from
Step 1 and 2 where they move the wizard to Step 3, dark),
`Refusals.html` (Warning cards in sentence case, status-bar Info, whole-row and
hidden-in-column boards, dark), `Busy.html` (top-centre busy pill with spinner and
label only — no button, never focused; palette Cancel plus Esc — no modal;
the static reduce-motion ring in Dark, Light and High Contrast),
`Result.html` (before and after, result and no-data refusal as status bar text,
row and column counts both plural, the cells that were not text counted in one and
other forms, skipped columns packed before and after, dark),
`Keyboard.html` (no Alt mnemonics anywhere; the Finish-scan alertdialog as 2 stops;
Step 3 with focus on Destination after a refusal jump; Tab order with Step 1 stops,
two-stop Other with the bare Other: checkbox, clear-unchecks, 6-stop fixed
width with the selected line, 7-stop Step 3 and 8-stop Step 3 with Date chosen, ←/→ for
step-3 columns, Enter in a list),
`Light.html` (Steps 1, 2 and the five Step 3 states, destination error,
alertdialog over the inert wizard (with the date-like line), Warning card (also the
Step 1 jump), busy pill, status text and Advanced error, light theme),
`HighContrast.html` (the same boards in high contrast, with default and focus
rings),
`Spanish.html` (Step 3 in its six states opening on DMA, Step 2 with the tick and the
default ring, the Finish-scan alertdialog in six variants (adding text General turns into a date, and {range} past 3 areas), the array refusal found from Step 1 that moves the wizard to Step 3, two refusal cards, the
result and the cancelled status line in Spanish, no Alt underlines, dark).

## Decisions (maintainer's, stated as facts)

- Entry points: the command palette's Data group, right after Remove duplicates…
  (`palette.rs`: Filter toggle, Clear all filters, Open filter list, Cancel filter,
  Remove duplicates…, Text to Columns…, Goal Seek); the right-click selection menu,
  right after Remove duplicates… (`selection_menu.rs`: Sort A to Z, Sort Z to A,
  separator, Remove duplicates…, Text to Columns…, separator, Generate data…).
  Zenkai has no ribbon, so it has no Data tab.
- There is no Alt, A, E key-tip sequence: palette and menu only. The keymap holds
  single chords only — a chord containing whitespace is rejected as a sequence
  (`crates/app/src/keymap/chord.rs`) — so Excel's ribbon key tips cannot be bound.
- Zenkai does NOT remember the last delimiters for later pastes, unlike Excel.
  Every paste stays as it is today.
- The overwrite warning names how many cells with data will be replaced. Cancel
  changes nothing. The whole conversion is one undo step.
- Large columns split in the background with progress (Busy.html); the preview in
  Steps 1–3 reads only the first 100 rows.

## Decisions (Excel read where the record is silent)

- `Finish` is enabled from Step 1, so the defaults (Delimited with Tab, General)
  can be accepted at once — the common trick that turns numbers stored as text
  into numbers is select-the-column then Finish. Tab is the default exactly as in
  Excel, so Finish from step 1 never splits on a guessed delimiter. The sniffer
  (reused from the CSV preview guess, `crates/app/src/csv_preview.rs`) only
  preselects the step 2 checkboxes when `Next` is pressed, and never re-runs
  after `Back` then `Next`; when the guess is ambiguous step 2 opens as Excel
  does (Tab checked). Several boxes may be checked at once. Step 1's preview
  shows exactly what Finish would write. `Finish` is
  never dimmed: with Fixed width picked and no break lines it writes each row
  unsplit, as Excel does. `Enter` is the default button
  (`Next` steps 1–2, `Finish` step 3, ring drawn); inside the Other box `Enter`
  does nothing. `Tab` moves between checkbox groups, arrows move focus only,
  `Space` toggles. `Other` is two stops — its checkbox, then its field: typing
  checks it, clearing unchecks it, and `Space` in the field types a space.
- `General` strips leading zeros, rounds digits past 15 and turns date-like text into
  dates; only `Text` keeps a value as written (Result.html shows `007` kept under
  Text). Step 3 names example preview values General would change and gives no
  count; the count comes from the Finish scan (see the next decision).
- The wizard writes static values, never formulas, into the existing cells to the
  right; no column is inserted. Destination defaults to the first cell of the
  selection on the same sheet. It is a typed reference: type it or click the grid
  while the field is focused. There is no range-picker button: neither
  paste-special nor goal-seek has one. A destination is refused only when the
  cells the split writes intersect the source cells, except the default at the
  first source cell: beside the source (for example $B$1 for A1:A5) is valid
  and leaves the source untouched, and only an overlap like $A$2 is refused —
  as are invalid references, pieces past column XFD or the last row, destinations
  that would cut an array formula or touch merged cells (same shape as
  dedupe.array and dedupe.merged, worded for Text to columns), and, in v1,
  destinations on another sheet. The Destination field validates the address
  only (syntax and sheet), on blur or Finish, and shows no count; everything
  that needs a count (past XFD, overlap, rows, overwrite) comes from the Finish
  scan (Destination.html, Overwrite.html). Skipped columns are removed and the
  kept pieces pack together from the destination, as Excel does (Result.html).
- `Advanced…` opens its own modal dialog with OK and Cancel (Advanced.html),
  like Excel. Tab order is Decimal, Thousands, Trailing minus, Cancel, OK; closing
  either way returns focus to the Advanced button. Separators default from the
  workbook locale; OK stays enabled and focusable on equal or empty
  separators — pressing it refuses in place with role=alert, announced once,
  and moves focus to the Decimal separator. A field is validated when it loses
  focus or on OK, never on every keystroke.
  Spanish trailing-minus reads Signo menos final, as in Excel's Spanish UI.
- The Finish-scan warning counts overwritten cells with data, formulas in the
  source that would become values, values General would change (leading zeros
  dropped, digits past 15 rounded), text General turns into a date as the engine
  reads it (1/2/2026; not 1-2 or MAR1, which stay text) and Date values that do not parse (they stay text), in one alertdialog with Cancel focused, whichever step Finish was pressed
  from and whenever one count is not zero: losses alone, formulas alone or all
  together (Overwrite.html). Dropping data is data loss under AGENTS.md
  priority 1, and this outranks Excel parity here. Text and skipped columns
  never count; cells that already hold a date or a number are never counted as
  becoming a date; the wide-rows line is shown only on a selection past 100 rows that
  holds more fields there.
  {range} in the overwrite line is the bounding range of the cells with data up to 3
  separate areas, and past 3 areas the first area plus "and N more". The
  head reads "There's already data here." only when cells are overwritten,
  otherwise "The split will change some values."; the ask is "Do you want to
  continue?". When every column is set to skip, Finish refuses in place with
  role=alert on the column list and focus on it (Step3.html).
- A selection of several areas (Ctrl+click) is refused with a Warning card before
  the wizard opens (ttc.refuse.multi_area, Refusals.html).
- Escape or Cancel (palette command) during the scan or the split ends with the Info
  status line "Text to columns cancelled. Nothing was written." (ttc.cancelled,
  the shape of notice.save_cancelled), never a card (Busy.html).
- Cards and keys say "Text to columns" in sentence case, like the menu and palette
  rows; dedupe.merged and dedupe.array keep Remove Duplicates, Excel's own name for
  that command.
- Refusals never open the wizard (except a whole-column selection, which opens
  it at once). Warnings and Errors are the non-modal bottom-right notice cards
  remove-duplicates uses (`role="alert"`, Warning header with Copy and close,
  no OK button), not modal dialogs: multi-column, whole row, merged cells,
  read-only workbook (reuses the existing notice.read_only_refused string,
  unchanged), filtered range, hidden rows inside a whole column, stale sheet
  (Refusals.html). Info goes to the status bar only (`notices.rs`: Info never
  gets a card), so the empty-selection refusal and the success result are
  status bar text (Refusals.html, Result.html). Whole-column has no notice:
  the wizard title keeps Excel's wording and the step and adds the clipped range on
  every step (Convert Text to Columns Wizard - Step 1 of 3 (A1:A52310)).
- The preview in Steps 1 to 3 reads only the first 100 rows and every preview
  says so. Before Finish there are no counts anywhere. Every count (cells overwritten,
  formulas that become values, values General would change, Date values that do not
  parse) comes from a scan of the whole selection, run when Finish is pressed,
  before anything is written.
- Busy: pressing Finish runs the full-selection scan on a background thread
  (UI thread never blocks). If the scan finds an overwrite, array or merged
  conflict, an overwrite opens a real alertdialog (Cancel focused) over the inert
  wizard, and Esc or Cancel on it returns focus to Finish on every step, with one ring; an array or merged conflict
  is a Warning card as in notice_card.rs (never focused, no Cancel) with the wizard
  live behind and focus on Destination. When Finish was pressed from Step 1 or 2,
  a refused destination (array, merged, overlap, past XFD, past the last row) moves
  the wizard to Step 3 with the focus ring on Destination, every choice kept. Only
  OK closes the wizard and runs the
  split. Both phases show the busy pill, like busy.removing_duplicates (top
  centre, after 300 ms, spinner and label; no button, never focused; no modal
  dialog, no progress card). While the scan runs the wizard is inert and Esc
  cancels the scan (the wizard is live again, choices kept); the palette command
  palette.cancel_text_to_columns does the same. After OK, Esc in the grid or that
  command rolls the split back with the sheet untouched and no undo step; the
  grid is locked meanwhile (Busy.html, Overwrite.html).
  After Finish the status bar carries the result counts with Ctrl+Z to undo
  (no trailing period, like remove-duplicates; plural one/other templates);
  the result block is selected and focus lands on its first cell. A column
  that appears only past row 100 takes General; when the selection runs past the
  preview, step 3 says so without a number (ttc.format.extra_columns).
- Menu and palette labels use sentence case like their neighbours:
  "Text to columns…" (palette.remove_duplicates and menu.remove_duplicates
  read "Remove duplicates…"). Dialog and wizard titles keep Excel's wording.
  Every new string is a real key with EN and ES values, plural one/other
  templates where a count appears, and no design notes inside values.
- No Alt mnemonics anywhere in this wizard: Zenkai dialogs use none, and
  alt-n and alt-a are already bound in the keymap, so no letter is underlined
  and no tooltip names one. Keyboard access is Tab, arrows, Space, Enter and
  Esc only. The default button (`Next` steps 1–2, `Finish` step 3) draws
  the ring; `Enter` on it activates it. `Finish` and `OK` are never dimmed: on
  invalid input they refuse in place with role=alert, announced once, and move
  focus to the cause. Dimmed buttons are never tab stops.
  After Next or Back, focus lands on the first control of the new step. Step
  changes, previews and step 3 columns have screen reader names (Keyboard.html).
- Fixed-width keyboard: arrows move a caret, `Insert` or `Space` adds a break at
  the caret, `Delete` removes the selected break, `Shift`+arrows move it. `Enter`
  always means the default button, never adds a break. The ruler uses the same
  mono cell as the preview text; break lines are a 2 px visual with a 14 px hit
  area, exposed as separators with their column and name.
- Step 3 keeps a dimmed Next so Back and Finish keep their places. A dimmed Back or
  Next carries aria-disabled and is never a Tab stop. The date order is a list of
  Excel's six orders in Excel's order (MDY, DMY, YMD, MYD, DYM, YDM; MDA, DMA, AMD,
  MAD, DAM, ADM in Spanish) that opens on the order of the workbook locale (MDY in
  English, DMA in Spanish): disabled and not a Tab stop unless Date is chosen, then
  enabled and a Tab stop (Step3.html, Keyboard.html: 7 or 8 stops). A Date value
  that does not fit the order is marked (text) in the preview and stays text. The
  preview header of each column names its format, and skip reads Skip column with
  the values struck through. Preview columns
  scroll sideways with listbox roles.
- Spanish follows the informal register of es.properties and Excel's Spanish
  names: De ancho fijo, Formato de los datos en columnas, DMA MDA AMD MAD DAM
  ADM, Signo menos final, the single … character, celda and celdas. The
  read-only refusal reuses notice.read_only_refused verbatim.

## Decisions (round 9, the maintainer's, final)

- Only text cells are split. Numbers, dates, booleans and errors in the source are left
  exactly as they are, never split and never moved. The result Info line counts them: "N
  cells were not text and were left as they are", one and other forms, EN and ES
  (ttc.result.not_text.one/other). Splitting by the text a cell shows, and the 007 loss for a
  number shown by its format, are gone everywhere.
- Skipped columns are removed and the kept pieces pack together from the destination, as
  Excel does (Result.html, before and after).
- The wide-rows line shows only on a selection past 100 rows that holds more fields there. It
  is drawn once, on the A1:A250 board of Overwrite.html.
- Button order follows Excel: the wizard footer is Cancel, Back, Next, Finish; Advanced is
  Cancel, OK. Tab stops are renumbered in Keyboard.html.
- Large results are refused with a Warning card when the split would pass the engine's budget
  (SPLIT_BUDGET_BYTES, refusal TooLarge in crates/engine/src/text_to_columns.rs), in the
  wording style of dedupe.too_large (ttc.refuse.too_large, EN and ES). Nothing is written,
  the wizard stays live with every choice kept and focus is on Finish.
- After Cancel or Esc on the alertdialog, focus returns to Finish on every step, with one
  ring. The inert wizard behind it draws that ring only, no default-button ring.
- Spanish: Tipo de los datos originales; the palette command is Cancelar la división en
  columnas.

## To confirm (in a real Excel before implementation)

- The exact wording of the refusal messages. The boards use Zenkai-phrased
  notices as placeholders.
- How the target columns' cell formats change (kept, or set from the chosen column
  data format).
- The exact Advanced dialog strings for the decimal separator, the thousands
  separator and the trailing-minus option.
- That Excel's date order list reads MDY, DMY, YMD, MYD, DYM, YDM (from memory) and
  opens on the order of the system locale.
- That Excel leaves a Date-column value that does not fit the order as text.
- Whether Excel warns about dropped leading zeros or rounded digits (it does not,
  from memory; Zenkai warns because it is data loss).
- The wording of the multi-area refusal (Excel says it cannot run on a multiple
  selection).
- That Excel turns text such as 1-2 or MAR1 into a date under General (from memory).
  The engine keeps them as text, so the Finish scan does not count them; the boards that
  draw them counted are superseded by this line.
- That Excel leaves a cell that is not text (number, date, logical, error) as it is. It is
  the maintainer's decision for Zenkai; if Excel splits such cells by the text they show,
  only this rule would differ.
- That Excel packs the kept pieces together when a column is skipped: with piece 1 of
  a;b;c skipped at $A$1, b lands in A1 and c in B1 (from memory).
- That Excel orders the wizard buttons Cancel, Back, Next, Finish and Advanced Cancel, OK
  (from memory of the Windows dialogs).
- That Excel, with Fixed width picked and no break lines, writes each row unsplit when
  Finish is pressed on Step 1 (from memory).
- That Excel's Spanish step 1 heading reads Tipo de los datos originales (from memory).
- That Excel refuses a very large result at all; the budget is Zenkai's, in the engine.

## Round 2 (this pass: every finding of the strict review, High to Low)

- Step 1 default Tab, sniffer only in step 2, preview shows what Finish writes:
  Step1.html, Step2-delimited.html, Light.html.
- Destination states (invalid, past XFD, overlap, other sheet refused in v1) and
  no range-picker (paste-special and goal-seek have none): Step3.html,
  Destination.html (new).
- Advanced as its own modal (OK/Cancel, tab order, focus return, locale
  defaults): Advanced.html (new); inline panel removed from Step3.html.
- Keyboard for steps 2 and 3, ruler caret model, Enter resolved, focus after
  Next/Back, screen reader names: Keyboard.html, Step2-fixedwidth.html.
- Full-column scan, 100-row preview labels, wider-rows warning: Step1.html,
  Step2-delimited.html, Step2-fixedwidth.html, Step3.html, Overwrite.html,
  Busy.html.
- Formulas warning with Cancel focused: Overwrite.html.
- Refusals as notice cards plus merged, read-only, filtered, whole-column
  (clipped, title shows it), stale: Refusals.html, Entry.html.
- Fixed-width ruler scale, caret, instruction text, hit area, roles:
  Step2-fixedwidth.html.
- Qualifier list, quote stripping, Other checks on typing, tick contrast:
  Step2-delimited.html, HighContrast.html.
- General conversion note, date order list with disabled state, preview label,
  scroll, roles: Step3.html.
- Dimmed Next on step 3: Step3.html, Spanish.html.
- Overwrite singular, range, skipped columns: Overwrite.html.
- Busy rollback, grid lock, progressbar role, Esc: Busy.html.
- Result notice, selection and focus after Finish: Result.html.
- Tab-stop contradictions fixed, Alt keys listed not drawn: Keyboard.html.
- Spanish informal register, DMA letters, De ancho fijo, Formato de los datos en
  columnas, single … char, celda/celdas: Spanish.html and every strings table.
- Light focus ring contrast (#525252): Light.html.
- High-contrast fixed-width break states: HighContrast.html.

## Round 3 (this pass: every finding of the round 2 strict review, drawn on boards)

- Checkbox lists: Tab moves between groups, arrows move focus only, Space
  toggles; focused Semicolon drawn: Keyboard.html, Step2-delimited.html.
- Enter is the default button (Next steps 1–2, Finish step 3, ring drawn on
  every board; tooltips on Next/Finish); Other box Enter does nothing:
  Step1.html, Step2-delimited.html, Step2-fixedwidth.html, Step3.html,
  Keyboard.html, Destination.html, Spanish.html.
- Fixed width at step 1: Finish dimmed until step 2 seen, second state drawn:
  Step1.html.
- Full-selection scan runs when Finish is pressed; Checking N rows card with
  Cancel drawn, focus on Cancel: Busy.html (progress Cancel focus ring too).
- Valid default Destination enables Finish (was dimmed); aria-invalid with the
  alert as description on every invalid board: Destination.html.
- General note drawn under the format radios (007 to 7, date-like text to
  dates): Step3.html.
- Column past row 100 takes General, warning names it ("2 more columns appear
  below row 100 and will use General"): Step3.html.
- Whole column: title shows the clipped range (Text to Columns: A1:A52310),
  no notice; Info card removed: Entry.html, Step3.html, Refusals.html.
- Overwrite: A3 drawn with the fx badge; singular 1-cell, 1-formula and
  formulas-only strings in EN and ES: Overwrite.html.
- Result notice drawn as an Info card; 5 rows for A1:A5; no trailing period:
  Result.html.
- Esc: wizard/progress cancels and closes, warning Esc is its Cancel back to
  the wizard: Keyboard.html, Overwrite.html, Busy.html.
- Sniffer never re-runs after Back then Next; tick prose fixed (white box dark
  tick, green is split lines only): Step2-delimited.html.
- Ruler runs to 25; 14 px hit area drawn shaded: Step2-fixedwidth.html.
- Advanced equal/empty separators drawn as inline error with OK disabled;
  Spanish Signo menos final: Advanced.html.
- HighContrast preview label and qualifier drop-down mark; Busy Cancel focus:
  HighContrast.html, Busy.html.
- Read-only Spanish reuses notice.read_only_refused verbatim:
  Refusals.html (whole-column Info row deleted).
- Spanish accelerators Alt+S/A/F underlined on the buttons: Spanish.html,
  Keyboard.html.

## Round 4 (this pass: every finding of the round 3 strict review, drawn on boards)

- Overlap rule fixed: a destination is refused only when the written cells
  intersect the source (except the default at the first source cell). $B$1 for
  A1:A5 drawn valid with Finish enabled and its overwrite count; $A$2 drawn
  refused: Destination.html.
- Destination cells inside an array formula or a merged range refused as
  Warning cards (same shape as dedupe.array and dedupe.merged, worded for Text
  to columns, EN and ES): Overwrite.html.
- Info is status bar text, never a card: success result and no-data refusal
  drawn as status bar text: Result.html, Refusals.html.
- Refusals: whole-row selection and hidden rows inside a whole column drawn:
  Refusals.html.
- Busy is a status bar pill with Cancel (spinner, label, Cancel; Cancel rolls
  back), like busy.removing_duplicates — no modal dialog, no Checking card,
  no status.working: Busy.html.
- Other is two stops with the clear-unchecks rule, Enter in a list, Step 1
  stops board, visible Alt tooltips, ←/→ for step-3 columns: Keyboard.html,
  Step2-delimited.html.
- Fixed width: Tab reaches the selected break line (←/→ picks another),
  separators carry min 0 and max 25, caption above the preview box:
  Step2-fixedwidth.html, Keyboard.html, HighContrast.html.
- Step 3: General note names its drawn count, preview matches the other
  boards, both notes keyed one/other: Step3.html.
- Entry: whole-column start drawn; sentence case "Text to columns…";
  ttc.title.clipped holds only the title: Entry.html.
- Step 1 gains the Original data type heading: Step1.html, Keyboard.html.
- High contrast draws default and focus rings and covers step 3; light covers
  step 3 too: HighContrast.html, Light.html.
- Counts are plural one/other templates (no fixed examples); Spanish date
  order disabled until Date, Separadores group, step 2 in Spanish, no design
  notes in values: Overwrite.html, Step3.html, Result.html, Spanish.html,
  Advanced.html.

## Round 5 (this pass: every finding of the round 4 strict review, drawn on boards)

- Busy pill has no button and never takes focus; Cancel is the palette command
  plus Esc in the grid, rollback leaves no undo step: Busy.html.
- Finish and OK are never dimmed: Destination and Advanced keep them enabled,
  refuse in place with role=alert announced once, and move focus to the field;
  validation on focus loss or Finish/OK, never per keystroke: Destination.html,
  Advanced.html, Keyboard.html.
- No Alt+letter mnemonics anywhere in the wizard (alt-n and alt-a are bound):
  no underlines, no tooltips; removed from every board and the decisions above:
  Keyboard.html, Step2-delimited.html, Step2-fixedwidth.html, Step3.html,
  Destination.html, Light.html, HighContrast.html, Spanish.html.
- The wizard stays open behind every Finish warning and refusal card with all
  choices kept; Cancel or Esc on the card returns focus to the wizard; only
  Continue closes it, then the pill shows if the work runs long: Overwrite.html,
  Busy.html.
- Overwrite cards draw the wizard behind them; the head, ask and wide-rows
  strings are keyed (EN/ES) and the wide-rows line is drawn: Overwrite.html.
- Other is the bare `Other:` checkbox with an aria-labelled field; the
  duplicating `ttc.delim.other_field` key is gone: Step2-delimited.html,
  Keyboard.html.
- Step 3 draws both states: column 3 Text with the General note absent, column
  3 General with it present (counts cover General columns only): Step3.html.
- Keyboard stops match the boards: 6-stop fixed width (preview, then the
  selected line), 7-stop Step 3 (disabled date order dropped): Keyboard.html,
  Step2-fixedwidth.html.
- Entry draws the whole-column wizard dialog with the clipped range title and
  52,310 with its thousands separator: Entry.html.
- Spanish Step 2 uses checkboxes with the split preview; the extra-columns
  warning is drawn in Spanish: Spanish.html.
- Light and High Contrast cover full Step 3 plus the destination error, the
  overwrite warning and the Advanced error in their own colours: Light.html,
  HighContrast.html.
- Result counts rows and columns with one/other templates (EN/ES) and draws
  the 1-column headline: Result.html.
- Destination overlap uses the A2:C6 range, past-row-limit destinations are
  drawn, and the Default text is keyed: Destination.html.
- Cards and keys use sentence case `Text to columns`: Refusals.html.

## Round 6 (this pass: every finding of the round 5 strict review, drawn on boards)

- Date and Do not import column (skip) drawn as chosen formats, EN and ES: the
  date order list enabled, a Tab stop, and open with its six orders; the preview
  header text for both, with keys (ttc.preview.header.general / text / date /
  skip); Step 3 now has 7 stops, or 8 with Date chosen: Step3.html, Spanish.html,
  Keyboard.html.
- Finish is never dimmed: Fixed width on Step 1 and a Step 2 with every break
  line deleted draw Finish enabled and say it writes each row unsplit, as Excel
  does; rule removed from README and Keyboard.html: Step1.html,
  Step2-fixedwidth.html.
- Overwrite is a real alertdialog with Cancel focused over the real wizard, inert
  behind a scrim; Esc on it returns focus to the wizard. Array and merged
  refusals are Warning cards as in notice_card.rs (never focused, no Cancel)
  over the live wizard with focus on Destination: Overwrite.html. The Cancel
  claim for cards is dropped everywhere.
- Busy draws the wizard behind the scan, inert; Esc cancels the scan and the
  wizard is live again; the pill is the real top-centre job pill after 300 ms,
  not a status bar pill; the command is palette.cancel_text_to_columns: Busy.html.
- Counts come only from the Finish scan: the Destination field validates the
  address only and shows no count (ttc.dest.valid); past XFD, overlap and past
  the last row are refused after the scan, all with the focus ring on the
  field: Destination.html.
- The General note also counts digits past 15, which General would round (a
  16-digit ID), and no longer says "en el lugar": Step3.html, Spanish.html.
- Light and High Contrast Step 3 are full copies of Step3.html (all five
  states); both gain Step 2 delimited and fixed width, a Warning card, the busy
  pill, the status bar result and the alertdialog over the wizard, with the
  darker warning icon on white: Light.html, HighContrast.html.
- Fixed-width break lines use a roving tabindex (only the selected line is a
  stop), the preview carries the focus ring, and the selected line wears a
  marker: Step2-fixedwidth.html.
- Spanish: Step 2 draws the tick and the Siguiente ring, and the overwrite, a
  refusal and the result are drawn, not just listed; Warning reads Aviso, as in
  notice.title.warning: Spanish.html.
- The alertdialog name and visible title are one key (ttc.replace.title, sentence
  case); the wide-rows line is in every theme; Keyboard.html names the Step 1
  group, the Advanced fields, the alertdialog, the pill and the date order list;
  the whole-column start draws the real Step 1 dialog with its buttons:
  Overwrite.html, Keyboard.html, Entry.html.

## Round 7 (this pass: every finding of the round 6 strict review, drawn on boards)

- No count before Finish: the extra-columns warning gives no number and shows only
  when the selection runs past the preview (A1:A250 board); the General note names
  examples, no count; one key each, no one/other templates: Step3.html,
  Light.html, HighContrast.html, Spanish.html.
- Finish scan counts General losses (leading zeros, digits past 15) and unparsed Date
  values with the overwrites and formulas, in one alertdialog with Cancel focused,
  from Step 1, 2 or 3: losses-only (drawn from Step 1), combined, formulas-only and
  dates-only, in EN and ES, with losses-only and combined also in Light and High
  Contrast: Overwrite.html, Spanish.html, Light.html, HighContrast.html. The overwrite
  boards use $A$1, so B2:B4 plus A3 is 3 plus 1; ask is "Do you want to continue?"
  (ES "¿Quieres continuar?"), which also fixes the Spanish gender.
- Every column set to skip: Finish refuses in place with role=alert on the column
  list, aria-invalid and focus on it, in all four themes and languages: Step3.html,
  Light.html, HighContrast.html, Spanish.html.
- Date values that do not parse are marked (text) in the preview, stay text and are
  counted in the Finish alertdialog: Step3.html, Overwrite.html, Spanish.html.
- Several areas selected: Warning card before the wizard opens, EN and ES:
  Refusals.html, Spanish.html.
- Cancel during the scan or the split: Info status line "Nothing was written", the
  pill spinner static under reduced motion, EN, ES, Light and High Contrast:
  Busy.html, Spanish.html, Light.html, HighContrast.html.
- Date order: Excel's order (MDY first) and the default from the workbook locale,
  DMA for Spanish; Excel's list is under To confirm: Step3.html, Spanish.html,
  Keyboard.html.
- Low findings: ttc.dest.default shortened and past_end says "from $XFD$1"
  (Destination.html); Step 2 delimited draws Tab checked, Other: checked and the
  qualifier list open, and its preview shows all six rows of A1:A6 (Step2-delimited.html,
  Light.html, HighContrast.html, Spanish.html); Result.html shows three rows for A1:A3;
  the qualifier is a combobox with a listbox popup like the date order, fixed width
  with every line deleted has 5 stops, and a dimmed Back or Next is aria-disabled and
  not a stop, everywhere (Keyboard.html); the sentence case of Text to columns is
  recorded under Decisions.


## Round 8 (this pass: every finding of the round 7 strict review, drawn on boards)

- Text that General would turn into a date (1-2, MAR1) is counted in the same Finish-scan
  alertdialog, Cancel focused, EN and ES, alone from Step 2 and in the combined board:
  Overwrite.html, Spanish.html, Light.html, HighContrast.html. Step 3's General note keeps
  its promise that Finish counts the values: Step3.html.
- A destination refused by Finish from Step 1 or 2 (array, merged, overlap, past XFD,
  past the last row) moves the wizard to Step 3 with the focus ring on Destination:
  Overwrite.html (array from Step 1, merged from Step 2), Destination.html (past XFD,
  overlap, past the last row), Spanish.html, Light.html, HighContrast.html,
  Keyboard.html.
- The whole-column title keeps the step: Convert Text to Columns Wizard - Step 1 of 3
  (A1:A52310), with Steps 2 and 3 drawn; the key is ttc.title.step_range and the dialog
  name is the same text: Entry.html, Refusals.html.
- {range} in the overwrite count is the bounding range of the cells (up to 3 areas),
  and past 3 areas the first area plus "and N more" (ttc.replace.range.more):
  Overwrite.html, Spanish.html.
- (Superseded in Round 9: only text is split.) Source cells that are not text split the text they show, as the engine does; an
  error cell is left as it is and never counted: Step1.html, Overwrite.html.
- ttc.busy.cancel_rollback is deleted and the static reduce-motion ring is drawn in
  three themes: Busy.html.
- Low findings: every preview region carries its aria-label and every Delimiters group
  its name; every card closes with notice.close (Close notification, Cerrar la
  notificación); the Finish-scan alertdialog has its own numbered stops board:
  Step1.html, Step2-delimited.html, Overwrite.html, Spanish.html, Light.html,
  HighContrast.html, Keyboard.html.

## Round 9 (this pass: every finding of the round 8 strict review, drawn on boards)

- High, non-text cells: only text is split; numbers, dates, logicals and errors are left
  as they are, marked (left as it is) in the preview and counted in the result Info line,
  one and other forms, EN and ES; the 007-by-format loss and "split by the text they show"
  are gone: Step1.html, Overwrite.html (non-text alertdialog board removed), Result.html,
  Spanish.html, Light.html, HighContrast.html.
- Medium, skipped columns: before and after drawn, kept pieces pack from the destination,
  listed under To confirm: Result.html, Step3.html, Overwrite.html.
- Medium, wide-rows line: dropped from every A1:A5 board in every theme and language, drawn
  once on an A1:A250 selection that holds more fields past row 100: Overwrite.html,
  Spanish.html, Light.html, HighContrast.html.
- Medium, button order: wizard footer Cancel, Back, Next, Finish and Advanced Cancel, OK in
  EN, ES, Light and High Contrast, Tab stops renumbered: every board, Advanced.html,
  Keyboard.html.
- Medium, large results: Warning card in the style of dedupe.too_large, EN and ES, Light and
  High Contrast, plus the pill and focus rule: Overwrite.html, Spanish.html, Light.html,
  HighContrast.html, Busy.html.
- Low, fixed-width result: the Text format keeps 042 and the dates as written: Result.html.
- Low, one ring: Esc or Cancel on the alertdialog returns focus to Finish on every step and
  the inert wizard draws that single ring: Overwrite.html, Spanish.html, Light.html,
  HighContrast.html, Keyboard.html.
- Low, Step 1 fixed width board has the Original data type heading and radiogroup, and the
  assumptions that were undrawn are listed under To confirm: Step1.html, README.md.
- Low, Spanish: Tipo de los datos originales and Cancelar la división en columnas:
  Step1.html, Spanish.html, Busy.html.

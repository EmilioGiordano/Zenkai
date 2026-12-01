# Text to Columns — design (issue #413)

Self-contained HTML boards (no scripts, no network; fonts only, like the approved
mockups). Tokens copy `remove-duplicates` / `paste-special`
(`t-dark`, `t-light`, `t-hc`). Excel's wording goes on every label; Spanish labels
follow Excel's Spanish UI.

Files: `Entry.html` (palette Data group and context menu placement, dark),
`Step1.html` (Delimited or Fixed width with preview, dark),
`Step2-delimited.html` (checkboxes, consecutive delimiters, text qualifier, split
lines, dark), `Step2-fixedwidth.html` (ruler, break lines, mouse and keyboard, dark),
`Step3.html` (per-column format, Destination, Advanced button, dark),
`Destination.html` (destination validation states, dark),
`Advanced.html` (Advanced as its own modal dialog, dark),
`Overwrite.html` (warning with the count of cells, dark),
`Refusals.html` (notice cards for every refusal state, dark),
`Busy.html` (background progress for a large column, dark),
`Result.html` (before and after: `a;b;c`, fixed-width records, numbers stored as
text, IDs with leading zeros kept as Text, dark),
`Keyboard.html` (Tab order, shortcuts), `Light.html` (Step 1, light theme),
`HighContrast.html` (Step 2 delimited, high contrast tokens),
`Spanish.html` (Step 3 in Spanish, dark).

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
  preselects the step 2 checkboxes when `Next` is pressed; when the guess is
  ambiguous step 2 opens as Excel does (Tab checked). Several boxes may be checked
  at once. Step 1's preview shows exactly what Finish would write.
- `General` strips leading zeros and turns date-like text into dates; only `Text`
  keeps a value as written (Result.html shows `007` kept under Text). Step 3
  names how many preview values General would change.
- The wizard writes static values, never formulas, into the existing cells to the
  right; no column is inserted. Destination defaults to the first cell of the
  selection on the same sheet. It is a typed reference: type it or click the grid
  while the field is focused. There is no range-picker button: neither
  paste-special nor goal-seek has one. Only the default overlap (the first source
  cell) is allowed; any other overlap with the source rows is refused, as are
  invalid references, pieces past column XFD, and, in v1, destinations on another
  sheet (Destination.html). Skipped columns leave their destination cells alone.
- `Advanced…` opens its own modal dialog with OK and Cancel (Advanced.html),
  like Excel. Tab order is Decimal, Thousands, Trailing minus, OK, Cancel; closing
  either way returns focus to the Advanced button. Separators default from the
  workbook locale.
- The overwrite warning counts overwritten cells with data AND formulas in the
  source that would become values, in one warning with Cancel focused — replacing
  a formula is data loss under AGENTS.md priority 1, and this outranks Excel
  parity here. Skipped columns never count; rows past the first 100 are named when
  they hold more fields.
- Refusals never open the wizard and use the non-modal bottom-right notice cards
  remove-duplicates uses (`role="alert"`, Warning or Info header, no OK button),
  not modal dialogs: multi-column, empty, merged cells, read-only workbook,
  filtered range, whole-column (clipped to the used range, title shows the clipped
  range), stale sheet (Refusals.html).
- The preview in Steps 1 to 3 reads only the first 100 rows and every preview
  says so. The overwrite count, the step 3 column count and the formula count all
  come from a scan of the whole selection, run before Finish writes anything.
- Busy: Cancel (or Esc) rolls the split back with the sheet untouched and no undo
  step; the grid is locked meanwhile; the bar is a progressbar with its value.
  After Finish an Info notice card gives the row and column counts with Ctrl+Z to
  undo; the result block is selected and focus lands on its first cell.
- No Alt mnemonics are drawn on the dialog, like the other Zenkai dialogs; Tab and
  arrows cover every control. `Alt+N` (Next), `Alt+B` (Back) and `Alt+F` (Finish)
  still work as in Excel and are listed in Keyboard.html, not on the buttons.
  Dimmed buttons are never tab stops. After Next or Back, focus lands on the first
  control of the new step. Step changes, previews and step 3 columns have screen
  reader names (Keyboard.html).
- Fixed-width keyboard: arrows move a caret, `Insert` or `Space` adds a break at
  the caret, `Delete` removes the selected break, `Shift`+arrows move it. `Enter`
  always means the default button, never adds a break. The ruler uses the same
  mono cell as the preview text; break lines are a 2 px visual with a 14 px hit
  area, exposed as separators with their column and name.
- Step 3 keeps a dimmed Next so Back and Finish keep their places. The date order
  is a list of all six orders, disabled unless Date is chosen. Preview columns
  scroll sideways with listbox roles.
- Spanish follows the informal register of es.properties and Excel's Spanish
  names: De ancho fijo, Formato de los datos en columnas, DMA MDA AMD MAD DAM
  ADM, the single … character, celda and celdas.

## To confirm (in a real Excel before implementation)

- The exact wording of the refusal messages. The boards use Zenkai-phrased
  notices as placeholders.
- How the target columns' cell formats change (kept, or set from the chosen column
  data format).
- The exact Advanced dialog strings for the decimal separator, the thousands
  separator and the trailing-minus option.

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

# Fill handle part 2: drag up and left, and the Fill Series dialog (issue #420)

Mockups are self-contained HTML (open in a browser). Dark is the default; every flow that
shows layout also has a Light and a High Contrast render. Tokens are the ones of
`docs/design/fill-handle` and `docs/design/paste-special`. The boards were generated from one
script so the three themes cannot drift; the HTML is the deliverable.

| File | Shows |
| --- | --- |
| `Entry.html` | Where the command lives: command palette, Edit group, `Fill series…`, three themes |
| `Main.html`, `Light.html`, `HighContrast.html` | The Series dialog: default for numbers, for a date seed, one cell with a Stop value, a wide selection |
| `Types.html` | Every type on the same seed cells (Linear, Growth, Date day/weekday/month/year, AutoFill), before and after, plus the reference table of expected values |
| `Selections.html` | Which cells it works on: Stop inside or past the selection, several rows or columns, whole column, whole row, filtered rows, rows hidden by hand, several areas refused, columns that end at different rows |
| `Validation.html`, `ValidationLight.html`, `ValidationHighContrast.html` | Every inline message, the blank Step value, the dimmed Date unit, the dimmed Step and Stop under AutoFill, three themes |
| `Confirm.html`, `ConfirmLight.html`, `ConfirmHighContrast.html` | The replace warning with counts, Cancel focused, several columns, and where Cancel and Esc go |
| `Drag.html`, `DragLight.html`, `DragHighContrast.html` | Drag up and left: status text, Ctrl toggle, formulas and `#REF!`, the map of which way the pointer decides, result per source kind, and the decision of no prompt |
| `Busy.html` | A large fill in the background: progress strip without a button, keys while it runs, palette entry, cancelled and finished notices, three themes |
| `Notices.html` | Refusal cards and result notices, three themes |
| `Keyboard.html` | Tab order with numbers, default button, focus after each step, shortcuts, screen reader names and roles |
| `Spanish.html` | The same flows with Excel's Spanish names and the informal register of `es.properties`, plus the full string table |

## Round 2: the first UX review, finding by finding

| Finding | Answered on |
| --- | --- |
| High: no refusal for several Ctrl+click areas | `Notices.html` card in three themes (also `Spanish.html`), and `Selections.html` figure i |
| Medium: Tab order zigzags against the layout | The dialog now has Series in and Type on the left, Date unit, Step value and Stop value on the right, so the order 1 to 7 reads down the left column then the right; every dialog board is redrawn, numbers on `Keyboard.html` |
| Medium: blank Step value not drawn | `Validation.html` section Blank Step value (Linear and Growth, with the sheet), order of checks, `Keyboard.html` field row |
| Medium: Spanish decimal comma not drawn | `Spanish.html` section Validación (1,5 accepted, 1.5 refused, message now teaches the comma) |
| Medium: validation, Not used and dimmed only in Dark; Not used about 2.7:1 | `ValidationLight.html` and `ValidationHighContrast.html`; the Not used text is no longer faded (muted token at full opacity, 4.7:1 on Light) |
| Medium: drag up and left overwrites with no prompt | `Drag.html` (and Light, High Contrast) section Decision: no confirmation, before and after, with the table of paths; moved out of To confirm |
| Medium: empty first cell sent focus to Type and AutoFill is no way out; error seed reused the text message | `Validation.html` empty first cell (focus on Series in, new wording) and a new error-value figure; `Spanish.html` has both |
| Low: busy strip Cancel not a Tab stop | `Busy.html` strip without a button in three themes, keys table; `Keyboard.html` rows; `Spanish.html` strip |
| Low: Cancel on the replace warning only returns to the dialog | `Confirm.html` flow figure (Cancel, Esc, Enter go back to the dialog with fields intact, a second Esc leaves); button renamed Replace |
| Low: Spanish title Serie, serie versus series, Ready in English | `Spanish.html`: title Series, plural on everything new, Listo, note Serie y series |
| Low: several columns ending at different rows, replace count range | `Selections.html` figure j, `Notices.html` status lines in three themes, `Confirm.html` several columns figure |

## Decisions where Excel had to be interpreted

- **Entry point.** `FillSeries` action, command palette Edit group, label `Fill series…`,
  placed after Fill right. No default shortcut: Excel's only route is the key chain
  Alt+H, F, I, S and Zenkai has no chains, so none is invented; it can be bound in the keymap
  editor, like `FillDownToData` and `GoalSeek`. The label starts with Fill so a search for
  Fill finds it. No context-menu entry (Excel has none).
- **Dialog contents.** Excel's: Series in (Rows, Columns), Type (Linear, Growth, Date,
  AutoFill), Date unit (Day, Weekday, Month, Year), Step value, Stop value, Cancel then OK in
  Zenkai order. Layout: Series in and Type on the left, Date unit, Step value and Stop value on
  the right, so Tab reads Series in, Type, Date unit, Step value, Stop value. Trend is left out (the issue does not list it; it needs a regression). AutoFill
  stays because it is the existing drag behaviour and costs no new engine logic.
- **Defaults.** Rows when the selection is one row of two or more cells, else Columns. Type
  is Date when the first cell holds a date, else Linear. Date unit Day, Step value 1, Stop
  value empty. Settings are not remembered between openings.
- **Dimming.** Date unit is dimmed unless Type is Date. Step and Stop are dimmed under
  AutoFill. A dimmed control is skipped by Tab, says why in text ("Available when Type is
  Date.", "Not used") and carries `aria-disabled`; dimming is never the only cue.
- **Series semantics.** Seeds are the first cell of each row or column; other selected cells
  are replaced (no Trend). Stop value ends the series inclusively; with one cell selected the
  series runs past the selection to the Stop value. Month and Year keep the seed's day and
  clamp it at the end of a short month. Weekday skips Saturday and Sunday. Number formats of
  the seed are kept. Rows hidden by a filter are skipped and do not consume a step; rows hidden
  by hand are filled (same as part 1).
- **Replace warning.** Excel asks "Do you want to replace the contents of the destination
  cells?" only for a drag with "Alert before overwriting cells". Zenkai asks from the dialog
  whenever a cell that will change, other than the first cell of a row or column, is not
  empty, and states the count (AGENTS.md, priority 1). The confirm button says Replace
  (`button.replace`), like Zenkai's other replace confirmations. Cancel is focused; Enter, Esc
  or Cancel return to the dialog with every field intact, a second Esc leaves. The count is of
  non-empty cells the fill will change, and the range is the bounding rectangle of the cells it
  writes, seed row excluded.
- **No prompt for the fill handle.** Dragging up or left overwrites without confirmation,
  as down and right do and as Excel's fill handle does (its overwrite alert is for dragging
  and dropping cells). It is a decision, not an open question: the dashed outline shows the
  cells before release and the fill is one undo step.
- **Several areas.** A selection with several Ctrl+click areas is refused with a Warning card
  before the dialog opens, as Excel does (`series.multiple_areas`).
- **Blank values.** A blank Step value is 1, as in Excel; a blank Stop value is no limit.
  Numbers are read like a typed cell in the interface language (1,5 in Spanish).
- **Several series, different ends.** When the columns (or rows) end at different places the
  notice counts them and names the longest: "Filled 3 columns, the longest down to row 5."
- **Inline validation instead of silent no-ops.** Excel does nothing when the series cannot
  run (one cell without a Stop value, a Stop value the step never reaches). The dialog stays
  open and says why, in the 36 px slot used by Goal Seek, with an icon and `role="alert"`.
  First failure wins; order is listed in `Validation.html`. A Stop value equal to the first
  value changes nothing and is silent, with no undo step.
- **Refusals.** Merged cells or part of an array formula inside the selection, and a
  read-only workbook, are Warning cards before the dialog opens. The same problems ahead of the
  series (reached only through the Stop value), the 1,000,000 cell limit and the sheet edge are
  inline messages, since the Stop value fixes them. Sheet protection is not enforced by
  Zenkai (it is listed as unsupported), so no protected state is drawn beyond read-only.
- **Result.** The selection becomes the union of the old selection and the filled range, the
  active cell does not move, one undo step. An Info notice says where it ended ("Filled down to
  row 100."), with a variant when the Stop value ended it. A drag shows no notice, as today.
- **Background work.** A fill that outlasts the 300 ms job delay shows a progress strip
  ("Filling… 412,000 of 800,000 cells") and "Esc cancels.", with no button and no focus, as
  the busy pill of every other job. Esc and the palette entry `Cancel filling` cancel. The fill is computed off to the side and written as
  one edit, so Cancel writes nothing: nothing to roll back, no undo step, Info notice "Fill
  cancelled. Nothing was changed." Applies to the dialog, the drag and the double-click fill.
- **Drag up and left.** Same gesture, outline, status text and Ctrl/Option toggle as part 1.
  The series continues backwards with the same step; a single number copies, and with the
  modifier counts down in the direction of the fill. Formulas shift references backwards and a
  reference that would pass row 1 or column A shows `#REF!`. The drag target is the union with
  the source, and the selection becomes it.
- **Which axis wins.** The larger overshoot, measured in cells, decides; a tie goes to
  vertical. Today the code always picks down before right; this changes the diagonal case for
  down and right too.
- **Dragging back into the source** stays "no change". Excel clears cells there; that is a
  separate feature.
- **Keyboard.** Series dialog is fully keyboard-driven: one Tab stop per radio group (arrows
  move and select together), Enter applies, Esc cancels. No access keys are drawn (house rule).
  The drag has no keyboard form, as in Excel; the dialog is its twin, and a negative Step
  value counts down.

## Out of scope

- Trend, Fill Up, Fill Left, Fill Across Worksheets, Justify, Flash Fill, Auto Fill Options
  button, drag value tooltip, autoscroll while dragging, clearing by dragging back, custom lists.
- Remembering the dialog's last settings.

## To confirm

- Excel on a blank first cell and on a formula first cell: Zenkai refuses both with a message;
  Excel's behaviour was not verified.
- Whether Excel disables Step and Stop under AutoFill, and the default Series in for a two
  dimensional selection (Zenkai: Columns).
- Month and Year from the 31st or 29 February clamp as EDATE does; verify on Excel.
- A fractional step for Weekday, Month and Year: Zenkai drops the fraction (1.9 weekdays is
  one, 0.5 never moves); check whether Excel truncates, rounds or refuses it.
- Overshoot in cells versus in pixels for diagonal drags.
- Spanish `Rellenar serie` in the existing drag texts (`fill.mode_*`, Excel's Auto Fill Options
  label) against the plural of the dialog and palette; the existing keys are left unchanged.
- Excel's underlined letters for the dialog, if access keys are ever added.
- Whether the missing keyboard shortcut is acceptable; AGENTS.md asks every command to have one
  and Excel offers only a key chain.

## Open points for the engine (not drawn, for the implementer)

- `Engine::extend` fills only down and right: it needs the four directions, and a series entry
  point taking type, unit, step, stop and direction (`FillMode` today has no such arguments).
- The replace warning needs the count of non-empty destination cells without copying them, and
  a typed reason for over-limit and past-the-edge instead of free text.
- A fill that can be cancelled needs cooperative cancellation in the engine call and a progress
  count the app can read.
- Seed classification (empty, text, error, formula, number, date) per row or column, and the
  date check for the default Type, can come from `document::contents_of`.

## Strings

English and Spanish are listed at the foot of `Spanish.html` and of each board. Keys:
`series.title`, `series.series_in`, `series.rows`, `series.columns`, `series.type`,
`series.linear`, `series.growth`, `series.date`, `series.autofill`, `series.date_unit`,
`series.day`, `series.weekday`, `series.month`, `series.year`, `series.step`, `series.stop`,
`series.hint_unit`, `series.not_used`, the `series.e_*` validation messages, `series.c_*` for
the replace warning, `series.multiple_areas`, `series.done_columns`, `series.done_rows`,
`series.e_seed_error`, `series.n_*` for notices, `busy.progress`, `palette.fill_series`,
`palette.cancel_fill`. Existing keys reused unchanged: `fill.mode_*`, `fill.done_down`,
`notice.fill_too_many_cells`, `notice.read_only_refused`.

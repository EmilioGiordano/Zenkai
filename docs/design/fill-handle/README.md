# Fill handle: double-click fill down and Ctrl copy/series (issue #386, part 1)

Mockups are self-contained HTML (open in a browser). Dark is the default; every flow that
shows layout also has a Light and a High Contrast render. The window crops omit the toolbar
and sheet tabs, which do not change.

| File | Shows |
| --- | --- |
| `Main.html`, `Light.html`, `HighContrast.html` | Double-click on a formula next to a 500-row column: before, after, bottom of the fill |
| `Spanish.html` | The same flow with the Spanish strings (summary reads Recuento) |
| `Rules.html`, `RulesLight.html`, `RulesHighContrast.html` | Seven cases: left or right neighbour, a gap, data below, several columns, filtered rows, nothing to fill |
| `Drag.html`, `DragLight.html`, `DragHighContrast.html` | Modifier while dragging: status text, plus cursor, macOS variant, result matrix per source kind |
| `Notices.html` | Hint, busy, Info results, Warning card and read-only refusal, three themes |
| `Keyboard.html` | The keyboard path, shortcuts and focus order |

## Decisions where Excel had to be interpreted

- **Neighbour column.** The column left of the selection when its cell on the selection's
  bottom row has data, else the column right of it. The run is the unbroken data from that
  row down; the first empty cell ends it.
- **The fill never overwrites existing data (lead decision).** It stops at the row above the
  next filled cell in the fill column, and the status bar says where it stopped. A drag
  keeps overwriting, as today. This follows Reliability, priority 1 in AGENTS.md: a
  double-click is a guess at the range, and a guess must not destroy data the user did not
  select. Whether Excel overwrites here is not verified; if it does, this is a deliberate
  difference, not parity.
- **After a double-click the selection grows to the filled range and the active cell stays
  where it was; the view does not scroll.** The result can be off screen, so the status bar
  states the last row ("Filled down to row 501.").
- **A fill that changes nothing is silent.** No neighbour data, or the cell below already
  filled: no notice and no undo step, as in Excel.
- **Rows.** Rows hidden by an active filter are skipped, as the engine fill does; rows
  hidden by hand are filled, as in Excel.
- **The modifier state at mouse release decides the result.** It may be pressed or released
  during the drag. A single number copies by default and counts up (step 1) with the
  modifier; two or more numbers, dates and text ending in a number continue the series by
  default and copy with it; formulas shift references and plain text copies in both modes.
  Judged per source column (down) or row (right).
- **The modifier is Ctrl on Windows and Linux and Option on macOS**, where Control-click is
  a right click. The status strings carry a `{key}` placeholder filled with "Ctrl" or
  "Option".
- **Feedback for the toggle.** The status bar always names the mode while dragging. The
  pointer gains Excel's small plus while the modifier changes the result. No text badge at
  the pointer, and nothing relies on colour.
- **Keyboard way to the double-click.** Excel has none, so no chord is invented:
  `FillDownToData` is a command-palette action with no default shortcut, bindable in the
  keymap editor.
- **Limit.** The existing 1,000,000 cell fill limit applies. Over it, nothing is changed
  and a Warning card says so. A double-click run is measured and filled in the one
  background edit, so the scan never blocks the UI.

## Out of scope (part 2 and later)

- Drag up and left, Fill Series dialog (Alt+H, F, I, S), autoscroll while dragging.
- Auto Fill Options button after a fill, Flash Fill (Ctrl+E is file search in Zenkai).
- Double-click to fill right, drag value tooltip, overwrite confirmation, Ctrl+Enter fill.
- Custom lists (months, weekdays) and growth series, which are the engine's business.

## Open questions

- Engine: `Engine::extend` has no mode argument, so the toggle needs one (a `FillMode` of
  Auto or Copy or Series) in `crates/engine`. Double-click also needs the end of the
  neighbour's data, which can be past the visible range, so the engine (or one background
  edit) must find it; the grid cannot from its visible-range cache.
- Engine: a fill over the limit returns free text, not a typed error, so the localized
  Warning needs a typed reason or an app-side count before the call.
- Status text needs to know whether the source can make a series; the app can read it from
  `document::contents_of` when the drag starts.

## Strings

English and Spanish side by side are listed at the foot of each page. Keys:
`status.fill_handle_hint`, `fill.mode_series`, `fill.mode_copy`, `fill.mode_copy_only`,
`fill.mode_series_ctrl`, `fill.mode_copy_ctrl`, `fill.done_down`, `fill.done_down_stopped`,
`notice.fill_too_many_cells`, `busy.filling`, `palette.fill_down_to_data`.

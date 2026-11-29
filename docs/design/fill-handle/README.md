# Fill handle: double-click fill down and Ctrl copy/series (issue #386, part 1)

Mockups are self-contained HTML (open in a browser). Dark is the default; Light and
HighContrast show the same double-click flow, Notices.html shows every status state in all
three themes. The window crops omit the toolbar and sheet tabs, which do not change.

| File | Shows |
| --- | --- |
| `Main.html`, `Light.html`, `HighContrast.html` | Double-click on a formula next to a 500-row column: before, after, bottom of the fill |
| `Spanish.html` | The same flow with the Spanish strings |
| `Rules.html` | Six cases: left or right neighbour, a gap, data below, several columns, nothing to fill |
| `Drag.html` | Ctrl while dragging: status text, pointer badge, result matrix per source kind |
| `Notices.html` | Hint, busy, Info results, Warning card and read-only refusal, three themes |
| `Keyboard.html` | The keyboard path, shortcuts and focus order |

## Decisions where Excel had to be interpreted

- **Neighbour column.** The column left of the selection when its cell on the selection's
  bottom row has data, else the column right of it. The run is the unbroken data from that
  row down; the first empty cell ends it.
- **Existing data below stops the fill, it is never overwritten.** Excel's double-click
  stops at non-empty destination cells (recalled from use, not verified against a
  reference). This keeps the double-click non-destructive, which matters more than a
  drag (reliability first). A drag keeps overwriting, as today. The status bar names the
  row where it stopped.
- **After a double-click the selection grows to the filled range and the active cell stays
  where it was; the view does not scroll.** The result can be off screen, so the status bar
  states the last row ("Filled down to row 501.").
- **Nothing to fill is an Info notice, not silence.** Excel does nothing; Zenkai says why,
  with icon and text, and adds no undo step.
- **Ctrl state at mouse release decides the result.** Ctrl may be pressed or released
  during the drag. A single number copies by default and counts up (step 1) with Ctrl; two
  or more numbers, dates and text ending in a number continue the series by default and
  copy with Ctrl; formulas shift references and plain text copies in both modes. Judged
  per source column (down) or row (right).
- **Feedback for the toggle is text.** The status bar always names the mode while dragging;
  a small pointer badge ("Copy" or "Series") appears only while Ctrl changes the result.
  Nothing relies on colour.
- **A keyboard way to the double-click.** Excel has none, but every Zenkai command needs an
  action and a shortcut: `FillDownToData`, `Ctrl+Alt+D`, also in the command palette. The
  chord is unbound today.
- **Limit.** The existing 1,000,000 cell fill limit applies. Over it, nothing is changed
  and a Warning card says so. A double-click run is measured and filled in the one
  background edit, so the scan never blocks the UI.

## Out of scope (part 2 and later)

- Drag up and left, Fill Series dialog (Alt+H, F, I, S), autoscroll while dragging.
- Auto Fill Options button after a fill, Flash Fill (Ctrl+E is file search in Zenkai).
- Double-click to fill right, drag value tooltip, overwrite confirmation, Ctrl+Enter fill.
- Custom lists (months, weekdays) and growth series, which are the engine's business.

## Open questions

- macOS: Excel for Mac drags with Option to copy, while Control-click is a right click.
  The mockups say "Ctrl"; the proposal is Option on macOS (shown as such in the status
  text) and Ctrl elsewhere. Needs the maintainer's confirmation.
- Engine: `Engine::extend` has no mode argument, so the toggle needs one (a
  `FillMode` of Auto or Copy or Series) in `crates/engine`. Double-click also needs the
  engine, or a read of the cache, to find the end of the neighbour's data past the visible
  range. The grid cannot do it from its visible-range cache.
- Engine: a fill over the limit returns free text, not a typed error, so the localized
  Warning needs a typed reason or an app-side count before the call.
- Status text needs to know whether the source can make a series; the app can read it from
  `document::contents_of` when the drag starts.

## Strings

English and Spanish side by side are listed at the foot of each page. Keys:
`status.fill_handle_hint`, `fill.mode_series`, `fill.mode_copy`, `fill.mode_copy_only`,
`fill.mode_series_ctrl`, `fill.mode_copy_ctrl`, `fill.badge_series`, `fill.badge_copy`,
`fill.done_down`, `fill.done_down_stopped`, `notice.fill_nothing_to_fill`,
`notice.fill_blocked`, `notice.fill_too_many_cells`, `busy.filling`,
`palette.fill_down_to_data`.

# Wizard and Fill Series look (issue #466)

Look only: no new feature, no new step, no change to what Finish or OK writes. Layouts of
`docs/design/text-to-columns` and `docs/design/fill-series` stand; this fixes how they look.
HTML is self-contained; boards share one source, so the themes cannot drift.

| File | Shows |
| --- | --- |
| `Wizard.html`, `WizardLight.html`, `WizardHighContrast.html` | Steps 1, 2 (delimited, Other: typed, fixed width), 3 (Date not picked, Date picked, Destination refused), Advanced (focused, refused) |
| `FillSeries.html`, `FillSeriesLight.html`, `FillSeriesHighContrast.html` | Numbers, Date seed, AutoFill, refused Step value, the fallback without examples |
| `Wide.html` | Step 3 result columns and the Step 2 preview with 24 columns and 100 rows: ellipsis, scrollbars, one Tab stop, Dark and HC |
| `Combos.html` | Text qualifier and Date order with the list open: tick, highlight, keys, Dark and HC |
| `CsvImport.html` | The CSV import dialog with the new ring, three themes, English and Spanish |
| `Focus.html` | The one focus indicator: today versus after, mouse versus keyboard for every control, three themes, other accents |
| `Spanish.html` | Steps 1 to 3, Advanced and Series in Spanish, table of new and changed strings |

## What changes, tied to Excel

- **Focus ring.** Excel draws a thin dotted rectangle around the label of the focused control,
  only after keyboard input. Today the ring is 5 px (gap, ring, foreground line) around the whole
  row and shows after a click. After: 1 px gap and 1 px line in the theme accent (`theme.ring`;
  HC yellow), around the label of a radio or checkbox and around a button, a combobox, the ruler
  or a result-column header; drawn only in keyboard mode (next point). It is solid, not dotted:
  the ring is a box shadow and GPUI cannot dash a shadow (`border_dashed` needs an overlay child
  at each of ~27 call sites).
- **Keyboard mode.** The app keeps its own flag, not `Window::last_input_was_keyboard()` (which
  a mouse move resets). It is a GPUI `Global`, `InputMode { Keyboard, Pointer }`, in `focus_ring.rs`,
  starting as Pointer. Keys are caught with `cx.intercept_keystrokes` in `focus_ring::init`: any
  key sets Keyboard, except modifier-only keys (shift, control, alt, platform, function), so
  releasing Ctrl after a Ctrl+click does not turn the ring on. It is not a `capture_key_down` on
  the Workspace root: key-down listeners run after bound actions, and Tab, Enter and the arrows
  are actions, so the ring would never show. Mouse presses are caught by a window-level
  capture-phase `MouseDownEvent` listener, registered by a hitbox-less canvas that
  `focus_ring::pointer_listener()` puts on the Workspace root (a button press sets Pointer; moves
  and wheel do nothing). It is not a `capture_any_mouse_down` on the root `div`: that one is gated
  by the root's hitbox, which an occluding dialog panel blocks, so a click inside a dialog would
  not hide the ring. Both set the value only when it changes and then call `window.refresh()`
  (every view reads it, so a `cx.notify()` on one view is not enough). `window.refresh()` redraws
  only the window the event came from: a second window open at the same time keeps the old look until
  its next redraw. Rings are drawn in the Workspace window only, so this is a known limit and not a
  visible one today.
  The ring reads it through `keyboard_focus(handle, window, cx: &App)` =
  `handle.is_focused(window) && *cx.global::<InputMode>() == Keyboard`, which replaces
  `is_focused(window)` at every call site. A dialog opened by shortcut starts in Keyboard (its key
  press set it); one opened by a click shows no ring until the first key. Windows other than the
  Workspace (settings) are not covered.
- **Text fields** (Other, Destination, Decimal, Step value) keep Excel and Windows behaviour: the
  1 px border turns accent while focused, mouse or keyboard, same size so the layout is stable and
  never louder than the ring. In High Contrast it is 2 px (1 px border plus a 1 px inset line; the
  inset shadow is measured from the outer edge and the border paints over it, so its spread is 2 px),
  because white to yellow at 1 px is only a change of hue. Invalid is a danger border plus an icon
  message, never a ring.
- **Contrast.** A line that thin must be seen on every palette: the ring colour goes through
  `contrast::readable(ring, popover, foreground, 3.0)`, falling back to the foreground colour, and then
  the same guard against `background`, because Format Cells fields and the toolbar sit on the sheet
  background and not on `popover`.
  The gap is `popover` everywhere, not `background`, including Format Cells.
- **One primary button per step** (Excel highlights the default): Next on steps 1 and 2, Finish
  on 3, Enter does the same. Every other button is plain, in every step and theme. Next on step 3
  and Back on step 1 are plain and dimmed. Advanced and the other dialogs follow the same rule:
  OK primary, Cancel plain. No extra ring on the default button; the fill says it.
- **Header.** One line: title left, "Step 2 of 3" (with the range when there is one) right. The
  full Excel string stays as the accessible name. Width 520 px (was 420), so Spanish does not wrap.
- **Step 1.** Delimited and Fixed width in a group box, descriptions wrap inside it (the cut text
  was a missing `min_w_0`). Preview: caption plus raw lines; fixed width adds one short line.
- **Step 2.** Delimiters in two columns, as in Excel. `Other:` is the checkbox label, once; its
  field has no visible label (accessible name `Other:`). Text qualifier is a combobox, as in Excel
  and in the approved Step 2 mockup. Preview is a small table with real columns. Fixed width: the
  ruler draws the real characters (`ana,10`), the break after the comma; the selected break is a
  thick accent line with a down triangle, the caret an up triangle under its character.
- **Step 3.** Date order is a combobox next to `Date:`, enabled only while Date is chosen (as in
  Excel), dimmed and out of the Tab order otherwise. Result columns are a table: header per column
  shows its format, the selected column has a bold header, a 2px underline and a tinted body, a
  skipped column says Skip column and is struck through. A line under it, "Column 2 of 3:
  General" (live region, key `ttc.step3.column_of`), is shown always, at any column count and
  with the same text for a single column, and names the selected column in full, so a truncated
  header is never the only place its format shows. It is on every Step 3 board. With Date chosen, Spanish writes the order in parentheses, "Columna 2 de 3: Fecha (DMA)", not "Fecha: DMA", so the line does not carry two colons. Destination keeps one helper line
  (default note, valid note or error with icon). Advanced... moves to the footer's left edge, with
  the Tab order unchanged.
- **Fill Series.** Excel's names stay (Linear, Growth, Date, AutoFill; Lineal, Geométrica,
  Cronológica, Autorrellenar). Under each Type a one-line example with a verb: "Adds: 1, 2, 3...",
  "Multiplies: 1, 2, 4, 8...", "Dates: days, months...", "Pattern: Q1, Q2, Q3...". The verb is
  added because the confusion was the word, not the numbers. Width 480 px (was 468).
  Fallback if a line crowds at a large UI scale: drop the examples (figure e).

## Wide results (`Wide.html`)

Columns are 72 px; headers and cells truncate with an ellipsis; the rows have a maximum height
(six rows) and scroll; both axes show an always-visible thumb (`scroll_thumb::overlay`). The
Step 3 table is **one roving Tab stop**: Left and Right pick the previous or next column, Home and
End the first and last, Up and Down scroll the rows, the picked column scrolls into view. Fifty
columns cost one Tab. The Step 2 preview is one stop too and only scrolls (existing behaviour).

## Comboboxes (`Combos.html`)

One widget for the qualifier and the date order. Alt+Down or Down opens; Up and Down move the
highlight; Home and End jump; Enter picks and closes; Esc closes only the list, a second Esc
closes the wizard. The selected item has a tick and bold weight, the highlighted one an outline.
The closed fields are 120 px (qualifier, so `none` and `ninguno` are not cut) and 96 px (order).
A click outside the list closes it and is swallowed (it does not reach what is under it). The list
opens below the field and flips above it when there is no room below. The date-order list opens to
the right of its field, so the radios it belongs to stay visible. The qualifier glyphs `"` and `'`
are drawn at 18 px, with accessible names (double quote, single quote); `none` keeps its text.

## Tab order (focus follows the visual order; dimmed controls are skipped)

- Step 1: Original data type (one stop, arrows pick), preview, Cancel, Next, Finish.
- Step 2 delimited: Delimiters (one stop, arrows move, Space toggles), Other checkbox, Other field,
  Treat consecutive, Text qualifier, preview, Cancel, Back, Next, Finish.
- Step 2 fixed width: ruler, preview, Cancel, Back, Next, Finish.
- Step 3: Column data format (one stop, arrows pick), Date order (only when Date is chosen),
  Result columns, Destination, Advanced, Cancel, Back, Finish. This changes today's order, which
  put Result columns first, on purpose, so that focus follows the layout. It goes into the PR's
  Decisions section and gets a test: the order of `stops()` and of the focus handles for Step 3,
  with and without Date chosen.
- Advanced: Decimal, Thousands, Trailing minus, Cancel, OK. Fill Series: Series in, Type, Date
  unit (only for Date), Step value, Stop value, Cancel, OK.

## Accessibility notes

Accessible names are translated (`Orden de fecha`, `Calificador de texto`). In Fill Series each
example is the description of its radio (`aria_description`, `aria-describedby` in the mockup)
and is drawn in the full foreground colour, not muted.

## Dialogs that share the ring

`focus_ring()` is one function, so its geometry changes for all of these at once: Text to Columns
(steps, Advanced, replace alert), Fill Series (and its replace warning), Goal Seek, Paste Special
(and warning), Remove Duplicates (and warning), Row height and Column width, Format Cells (font,
alignment, dial, tabs), Conditional Formatting, Unhide, Tab color, Error-check convert, the
filter list and the toolbar (inset ring, same thickness). `csv_preview` has its own overlay ring
and is part of this design (`CsvImport.html`): same geometry and mode, still an overlay `Div`,
reach 2 px instead of 5 px. `dialog_button` is shared by 13 dialogs, so gating it fixes every button.

## Rust the implementation touches

`crates/app/src/focus_ring.rs` (thin geometry, contrast guard, the `InputMode` global,
`keyboard_focus(handle, window, cx)`, tests); `view.rs` or the Workspace root where the two capture
listeners go; `dialog_button` and the shared rows gain a `&App` argument for the flag. `view/size_dialog.rs` (`dialog_button`). Text to Columns:
`text_columns_widgets.rs` (check, radio, field row), `text_columns_dialog.rs` (header, footer,
width), `_step_one.rs`, `_step_two.rs` (groups, qualifier, ruler), `_preview.rs` (table),
`_step_three.rs`, `_format_group.rs`, `_modals.rs`, a new `text_columns_combo.rs` modelled on
`view/condfmt_combo.rs`, plus `text_columns.rs` and `_actions.rs` for the open list, the Step 3 stop order (`stops`, focus
handles) and the table keys (Left, Right, Home, End). Fill Series:
`fill_series_dialog.rs`, `fill_series_fields.rs`. CSV import: `csv_preview/controls.rs` (`focus_ring`
thin, `RING_REACH` 5 to 2), `csv_preview/render.rs` (`RING_ROOM` 6 to 3, gate), `csv_preview/details.rs`
and `csv_preview/table.rs` (`strip_ring`), all gated by `keyboard_focus`. Strings (outside `app`): `en.properties` and
`es.properties`, keys `ttc.title`, `ttc.step_of`, `ttc.step_of_range`, `ttc.preview.fixed_hint`
(replaces `ttc.preview.fixed_no_breaks`), `ttc.step3.column_of`, `ttc.qualifier.double.name`,
`ttc.qualifier.single.name`, `series.ex_*`. Remaining call sites of the sweep: the
files in the list above, mechanical (`is_focused(window)` becomes `keyboard_focus(.., cx)`).

## Decisions

- Solid ring, not dotted. Fields get a 1 px accent border, comboboxes get the ring.
- Step 3 Tab order changes on purpose: format first, then the table (see Tab order; needs a test).
- "Column n of m: format" is always shown on Step 3, at any column count.
- Disabled date order shows no hint text, as Excel. Destination drops the "valid" line on the
  default. Title split from step, wizard 520 px.

## Open points

- The qualifier combobox is the largest new piece; if it slips, three horizontal radios keep the
  rest of the design.

## Strings (new or changed; Spanish in `Spanish.html`)

| Key | English | Spanish |
| --- | --- | --- |
| `ttc.step3.column_of` | Column {n} of {total}: {format} | Columna {n} de {total}: {format} |
| `ttc.title` | Convert Text to Columns Wizard | Asistente para convertir texto en columnas |
| `ttc.step_of`, `ttc.step_of_range` | Step {n} of 3, Step {n} of 3 ({range}) | Paso {n} de 3, Paso {n} de 3 ({range}) |
| `ttc.preview.fixed_hint` | No break lines yet: Finish keeps each row whole. | Aún sin líneas de corte: Finalizar deja cada fila entera. |
| `ttc.qualifier.double.name`, `.single.name` | double quote, single quote | comillas dobles, comilla simple |
| `series.ex_linear`, `_growth`, `_date`, `_autofill` | Adds: 1, 2, 3... and the other three | Suma: 1, 2, 3... y las otras tres |

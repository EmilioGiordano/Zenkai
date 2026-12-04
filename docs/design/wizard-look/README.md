# Wizard and Fill Series look (issue #466)

Look only: no new feature, no new step, no change to what Finish or OK writes. Layouts of
`docs/design/text-to-columns` and `docs/design/fill-series` stand; this fixes how they look.
HTML is self-contained; boards share one source, so the themes cannot drift.

| File | Shows |
| --- | --- |
| `Wizard.html`, `WizardLight.html`, `WizardHighContrast.html` | Steps 1, 2 (delimited, Other: typed, fixed width), 3 (Date not picked, Date picked, Destination refused), Advanced (focused, refused) |
| `FillSeries.html`, `FillSeriesLight.html`, `FillSeriesHighContrast.html` | Numbers, Date seed, AutoFill, refused Step value, the fallback without examples |
| `Focus.html` | The one focus indicator: today versus after, mouse versus keyboard for every control, three themes, other accents |
| `Spanish.html` | Steps 1 to 3, Advanced and Series in Spanish, table of new and changed strings |

## What changes, tied to Excel

- **Focus ring.** Excel draws a thin dotted rectangle around the label of the focused control,
  only after keyboard input. Today the ring is 5 px (gap, ring, foreground line) around the whole
  row and shows after a click. After: 1 px gap and 1 px line in the theme accent (`theme.ring`;
  HC yellow), around the label of a radio or checkbox and around a button, a combobox or a
  result-column header; drawn only when `Window::last_input_was_keyboard()` is true. It is
  solid, not dotted: the ring is a box shadow and GPUI cannot dash a shadow (`border_dashed`
  needs an overlay child at each of ~27 call sites).
- **Text fields** (Other, Destination, Decimal, Step value) keep Excel and Windows behaviour: a
  2px accent border while focused, mouse or keyboard, because a caret alone is easy to lose.
  Invalid is a danger border plus an icon message, never a ring.
- **Contrast.** A line that thin must be seen on every palette: the ring colour goes through
  `contrast::readable(ring, popover, foreground, 3.0)`, falling back to the foreground colour.
- **One primary button per step** (Excel highlights the default): Next on steps 1 and 2, Finish
  on 3, Enter does the same. Every other button is plain, in every step and theme. Next on step 3
  and Back on step 1 are plain and dimmed. Advanced and the other dialogs follow the same rule:
  OK primary, Cancel plain. No extra ring on the default button; the fill says it.
- **Header.** One line: title left, "Step 2 of 3" (with the range when there is one) right. The
  full Excel string stays as the accessible name. Width 520 px (was 420), so Spanish does not wrap.
- **Step 1.** Delimited and Fixed width in a group box, descriptions wrap inside it (the cut text
  was a missing `min_w_0`). Preview: caption plus raw lines; fixed width adds one short line.
- **Step 2.** Delimiters in two columns, as in Excel. `Other:` is the checkbox label, once; its
  field has no visible label (accessible name unchanged). Text qualifier is a combobox, as in
  Excel and in the approved Step 2 mockup. Preview is a small table with real columns.
- **Step 3.** Date order is a combobox next to `Date:`, enabled only while Date is chosen (as in
  Excel), dimmed and out of the Tab order otherwise. Result columns are a table: header per column
  shows its format, the selected column has a bold header, a 2px underline and a tinted body, a
  skipped column says Skip column and is struck through. Destination keeps one helper line
  (default note, valid note or error with icon). Advanced... moves to the footer's left edge, with
  the Tab order unchanged.
- **Fill Series.** Excel's names stay (Linear, Growth, Date, AutoFill; Lineal, Geométrica,
  Cronológica, Autorrellenar). Under each Type a one-line example with a verb: "Adds: 1, 2, 3...",
  "Multiplies: 1, 2, 4, 8...", "Dates: days, months...", "Pattern: Q1, Q2, Q3...". The verb is
  added because the confusion was the word, not the numbers. Width 480 px (was 468).
  Fallback if a line crowds at a large UI scale: drop the examples (figure e).

## Dialogs that share the ring

`focus_ring()` is one function, so its geometry changes for all of these at once: Text to Columns
(steps, Advanced, replace alert), Fill Series (and its replace warning), Goal Seek, Paste Special
(and warning), Remove Duplicates (and warning), Row height and Column width, Format Cells (font,
alignment, dial, tabs), Conditional Formatting, Unhide, Tab color, Error-check convert, the
filter list and the toolbar (inset ring, same thickness). Not shared: `csv_preview` has its own
ring (follow-up). `dialog_button` is shared by 13 dialogs, so gating it fixes every button.

## Rust the implementation touches

`crates/app/src/focus_ring.rs` (thin geometry, contrast guard, `keyboard_focus(handle, window)`,
inset field ring, tests). `view/size_dialog.rs` (`dialog_button`). Text to Columns:
`text_columns_widgets.rs` (check, radio, field row), `text_columns_dialog.rs` (header, footer,
width), `_step_one.rs`, `_step_two.rs` (groups, qualifier, ruler), `_preview.rs` (table),
`_step_three.rs`, `_format_group.rs`, `_modals.rs`, a new `text_columns_combo.rs` modelled on
`view/condfmt_combo.rs`, plus `text_columns.rs` and `_actions.rs` for the open list. Fill Series:
`fill_series_dialog.rs`, `fill_series_fields.rs`. Strings (outside `app`): `en.properties` and
`es.properties`, keys `ttc.title`, `ttc.step_of`, `ttc.step_of_range`, `ttc.preview.fixed_hint`
(replaces `ttc.preview.fixed_no_breaks`), `series.ex_*`. Remaining call sites of the sweep: the
files in the list above, mechanical (`is_focused(window)` becomes `keyboard_focus(..)`).

## Decisions

- Solid ring, not dotted. Fields get a border, comboboxes get the ring.
- Disabled date order shows no hint text, as Excel. Destination drops the "valid" line on the
  default. Title split from step, wizard 520 px.

## Open points

- The pinned GPUI counts a mouse move as mouse input, so the ring vanishes if the pointer is
  nudged after Tab. Excel keeps it until the next click. Start with `last_input_was_keyboard`;
  if staging shows it hurts, the app keeps its own flag set on key down and cleared on mouse down.
- The qualifier combobox is the largest new piece; if it slips, three horizontal radios keep the
  rest of the design.

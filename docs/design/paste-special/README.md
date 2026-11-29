# Paste Special — design (part 1, issue #383)

Files: `Main.html` (dialog, All, dark), `Keyboard.html` (focus order, Excel
shortcuts), `Result.html` (All / Formulas / Values / Formats / All+Transpose),
`Error.html` (empty, cut, edge, filtered, transpose overlap), `Light.html`
(light theme). No external scripts; fonts only, like the approved mockups.
Tokens copy `remove-duplicates` / `format-painter` (`t-dark`, `t-light`).

## Decisions (Excel read where the record is silent)

- `Ctrl+Alt+V` opens the dialog; `Ctrl+Shift+V` stays Paste Values in Zenkai.
  Focus starts on All; Tab order All, Formulas, Values, Formats, Transpose, OK,
  Cancel. Alt letters: A / F / V / M / T (Excel's M for Formats). Esc cancels,
  Enter confirms, focus returns to the grid.
- Engine clipboard only. Text from another app uses plain Paste; with no
  internal copy the dialog never opens (empty notice instead).
- One undo step for the whole paste; Ctrl+Z restores the target exactly.
- Values pastes computed values plus source number formats ($, date), but no
  formulas, fonts, fills or borders. Formats pastes styles only and keeps
  target contents. Formulas pastes formulas with references shifted as a
  normal paste; target keeps its own styles. All is the combination.
- Transpose swaps rows/columns and shifts references the same way. It is
  refused when the transposed block would overlap the source, exceed the sheet
  edge, or break merged cells.
- Cut source offers only All; the other radios are disabled and skipped by Tab
  (Excel also restricts special paste after a cut).
- Edge, filtered-range and too-large cases reuse the existing notices
  (`notice.paste_past_sheet_edge`, `filter.paste_refused`); conditional
  formatting is not pasted separately in part 1.

## Out of scope (later parts, named in the task)

- Part 2: Operation (Add, Subtract, Multiply, Divide) and Skip Blanks. The
  dialog shows no Operation group and no Skip Blanks checkbox yet.
- Part 3: Column Widths and Paste Link. No such options; no link formulas.
- Comments, validation, and conditional-formatting payloads stay unpasted.

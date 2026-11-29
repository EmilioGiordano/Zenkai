# Paste Special — design (part 1, issue #383)

Files: `Main.html` (dialog, All, dark, palette + context menu entry),
`Keyboard.html` (focus order, Excel shortcuts), `Result.html`
(All / Formulas / Values / Formats / All+Transpose), `Error.html` (empty, cut,
edge, filtered, transpose overlap), `Light.html` (light theme),
`HighContrast.html` (same dialog, high contrast tokens),
`Spanish.html` (Spanish render, dark). No external scripts; fonts only, like the
approved mockups. Tokens copy `remove-duplicates` / `format-painter`
(`t-dark`, `t-light`, `t-hc`).

## Decisions (Excel read where the record is silent)

- `Ctrl+Alt+V` opens the dialog; it is free in `crates/app/src/keymap/defaults.rs`.
  `Ctrl+Shift+V` stays Paste Values in Zenkai. Scope is All, Formulas, Values,
  Formats, Transpose; no part 2 or 3 options.
- No Alt mnemonics drawn. Zenkai dialogs draw no access keys and Tab covers them
  (remove-duplicates/Keyboard.html); if mnemonics are ever added, use Excel's
  letters (Formats=T, Transpose=E).
- The palette and menu entry read `Paste special…` with the ellipsis character,
  as the other entries that open a dialog (`Remove duplicates…`); the Spanish
  strings use the informal form of the existing catalog (Copia, Elige).
- Engine clipboard only. Text from another app uses plain Paste; with no
  internal copy the dialog never opens (empty notice instead).
- One undo step for the whole paste; Ctrl+Z restores the target exactly.
- Values pastes computed values only, in the target's own format (588, 570):
  no number formats, no formulas, fonts, fills or borders.
- Formulas pastes formulas with references shifted as a normal paste; target
  keeps its own styles. Formats pastes styles only and keeps target contents.
  All is the combination.
- Transpose swaps rows/columns and swaps relative-reference offsets: =B2*49 at
  C2 (one column left, same row) becomes =E2*49 at E3 (one row up, same column).
  It is refused when the transposed block would overlap the source, exceed the
  sheet edge, or break merged cells.
- After a Cut only All is offered; the other radios and Transpose are dimmed and
  skipped by Tab, and a line under the title says why (the dimming is never the
  only cue). GPUI has no aria-disabled, so a dimmed option carries the same text
  as its accessible description. This is a recorded Zenkai restriction, not
  Excel parity: the engine moves a cut whole.
- No success notice and no status text after OK, like Excel and in every file:
  the status bar stays Ready. The `notice.paste_special_pasted` string is gone.
- Focus opens on the Paste group with All selected, and the focus ring is drawn
  on the selected option (Main, Light, HighContrast, Spanish). OK is the default
  button, so Enter pastes from the Paste group and from Transpose.
- Tab stops: 1 Paste group (one stop, arrows move and select together), 2
  Transpose, 3 Cancel, 4 OK in Zenkai order. Enter on a focused button activates
  that button. The dialog also lives in the command palette Edit group and the
  cell context menu as Paste special... (`palette.rs`, `selection_menu.rs`;
  es: Pegado especial...). There is no ribbon and no Paste toolbar control, so
  no Paste dropdown opens the dialog.
- All with Transpose does not carry conditional formatting; Formulas and
  Transpose never do. All without Transpose pastes it, as plain Paste does.
- Formats pastes the styles of the copy as it was made, and keeps each target
  cell's own text prefix, so a text cell that looks like a number stays text.
- Edge, filtered-range and too-large cases reuse the existing notices
  (`notice.paste_past_sheet_edge`, `filter.paste_refused`); conditional
  formatting is not pasted separately in part 1.

## Out of scope (later parts, named in the task)

- Part 2: Operation (Add, Subtract, Multiply, Divide) and Skip Blanks. The
  dialog shows no Operation group and no Skip Blanks checkbox yet.
- Part 3: Column Widths and Paste Link. No such options; no link formulas.
- Comments, validation, and conditional-formatting payloads stay unpasted.

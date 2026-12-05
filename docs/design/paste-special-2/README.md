# Paste Special: design (part 2, issue #419), round 2

Files: `Main.html` (Dark: dialog with Operation and Skip blanks, checked, Formats and cut
states, warning, busy pill, refusal card, Info line), `Light.html` and
`HighContrast.html` (the same set in the other themes), `Spanish.html` (the same set in
Spanish, with every string), `Result.html` (what each operation does), `Blanks.html`
(Skip blanks on and off), `Warning.html` (every lossy-paste variant), `Error.html`
(refusals and Info lines), `Progress.html` (busy pill, cancel), `Keyboard.html` (stops,
focus after every step, roles). No external scripts; fonts only. Tokens and components copy
`remove-duplicates` (`t-dark`, `t-light`, `t-hc`); the dialog is 440 px wide everywhere.
Every dialog, group, checkbox, button, card and pill in every file is drawn from the same
component, so the Paste group order (All, Formulas, Values, Formats) cannot differ.

## Decisions (Excel read where the record is silent)

- Entry points unchanged from part 1: `Ctrl+Alt+V`, command palette Edit group, cell
  context menu `Paste special…`. New palette command `Cancel paste special` (Esc).
- Operation combines with All, Formulas and Values. Excel's words and order. The operand is
  the computed value of the copied cell. All also pastes source formats.
- Destination formula: rewritten as Excel does, never turned into a value. `=C2*49` with
  Add 10 becomes `=(C2*49)+10`; the same wrapping for the other three operations.
- Destination text: left unchanged, no error, counted in an Info status bar line.
  Destination blank: counts as 0 (Add 10 writes 10, Multiply writes 0). Destination error:
  kept as is.
- Source text: numeric and formula destinations become `#VALUE!`. Source error: those
  destinations take the same error. Both are lossy and go through the warning.
- Formats: the Operation group is disabled (dimmed, aria-disabled, skipped by Tab, a line
  says why) and shows None; a remembered operation returns when Paste leaves Formats. Skip
  blanks and Transpose stay enabled.
- Skip blanks (es: Saltar blancos): off, a blank source is 0 in math and clears on a plain
  paste; on, the target is untouched. Add or Subtract a blank never loses anything.
- Warning (AGENTS.md priority 1): Divide by 0 or a blank, Multiply by a blank (becomes 0),
  text source, error source. Counts per cause, first four cells named then "and N more",
  Cancel focused, Continue never default. Cancel or Esc returns to the dialog with choices
  kept and focus on OK. Role alertdialog. Not a loss, no warning: Add or Subtract a blank,
  text or error or blank destinations, Formats.
- Notices follow Zenkai's real code: Warning cards with header, Copy and close for
  refusals (merged, filtered, read-only, edge, shape); Info (empty clipboard, text cells
  left unchanged, cancelled) goes to the status bar only; success is silent.
- Background work uses the existing busy pill: no button, no focus, editing blocked, Esc
  and `Cancel paste special` cancel and roll back with no undo step. One verb string per
  operation, plus `Checking the paste…` while the scan counts lossy cells. No modal
  progress dialog.
- Selection shape: a single-cell source tiles over any selection; a multi-cell source needs
  rows and columns that are multiples of its size (whole rows and columns count with the
  sheet size), otherwise `notice.paste_special_shape` refuses.
- Transpose with an operation transposes first, then operates element by element.
- After a Cut only All with None is offered; the rest dims with the part-1 line.
- Tab order: 1 Paste, 2 Operation, 3 Skip blanks, 4 Transpose, 5 Cancel, 6 OK (Formats:
  1, 3, 4, 5, 6; cut: Paste, Cancel, OK). Enter in a group is OK.

## To confirm in a real Excel (all drawn as chosen)

- Formula rewrite with parentheses, `=(A1)+10`.
- Blank destination counts as 0 for Multiply and Divide too.
- Skip blanks stays enabled with Formats; a remembered operation returning after Formats.
- Text source gives `#VALUE!` in numeric destinations; text destinations stay.
- Multi-cell source into a selection that is not a multiple is refused (Excel's "not the
  same size and shape"); a whole row or column target tiles when its size is a multiple.
- Spanish error codes are drawn as the grid shows them (`#DIV/0!`), not `#¡DIV/0!`.
- Light theme only: the warning icon uses `#a16207` (5:1 on white) instead of the token
  `#eab308` (about 2:1). If tokens may not change, the title and sentence already carry it.
- New keys are marked proposed in each board's table, including `button.continue`.

## Round 2 map: finding to board

| Finding (first UX review) | Answer, drawn in |
| --- | --- |
| High: warning drawn only in dark, only #DIV/0!, HC says it draws it | `Main.html`, `Light.html`, `HighContrast.html`, `Spanish.html`: short and long warning in every theme; `Warning.html` A to H |
| High: formulas materialized, reverse of Excel | `Result.html` C and D (formula bar shows `=(C2*49)+10`); decisions above |
| High: four open Excel questions | Formats: `Main.html` Formats state, `Keyboard.html` 2; Saltar blancos: `Spanish.html`; tiling: `Result.html` N, `Error.html` shape; errors: `Result.html` I and K; the rest listed under To confirm |
| Medium: Formats + Multiply does nothing, no cue | Disabled Operation group with its line in `Main.html`, `Light.html`, `HighContrast.html`, `Spanish.html`; stops in `Keyboard.html` 2; `Result.html` E |
| Medium: text rules reversed, text-skipped notice undrawn | `Result.html` F (Info status line), J; `Warning.html` C; es text in `Spanish.html` |
| Medium: only #DIV/0! warning drawn; scope line without key | `Warning.html` A to G (#VALUE!, 0, mixed, over 4 cells, error source, blank divisor); four `warn_scope_*` keys with EN and ES |
| Medium: focus after warning Cancel, Continue, progress cancel; alertdialog vs dialog | `Keyboard.html` 4, 5, 6 and the focus table; alertdialog everywhere |
| Medium: pill with focused Cancel; only a Multiply string; scan undrawn | `Progress.html`: pill without a button, Esc and palette command, one string per verb, `Checking the paste…` scan |
| Medium: Paste group order differs by theme | One component for every file, order All, Formulas, Values, Formats |
| Medium: checked checkbox only in light | Checked state in `Main.html`, `Light.html`, `HighContrast.html` (primary fill, on-primary mark) |
| Medium: refusals as prose, shape mismatch undrawn | `Error.html`: merged (range drawn), filtered, read-only, edge, shape (copy and selection drawn), empty as status line |
| Medium: Omitir blancos left open | Saltar blancos in every board; `Spanish.html` draws dialog, Formats state, warnings, pill, card, Info with Spanish numbers (1.204) |
| Low: cut state drawn with glyphs, 380 vs 440 px, `button.continue` unmarked | Cut state uses the live components in every theme; 440 px everywhere; marked proposed |
| Low: in-dialog "OK would open the warning" line | Removed; the flow is described outside the dialog |

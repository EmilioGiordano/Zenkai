# Text to Columns — design (issue #413)

Self-contained HTML boards (no scripts, no network; fonts only, like the approved
mockups). Tokens copy `remove-duplicates` / `paste-special`
(`t-dark`, `t-light`, `t-hc`). Excel's wording goes on every label; Spanish labels
follow Excel's Spanish UI.

Files: `Entry.html` (palette Data group and context menu placement, dark),
`Step1.html` (Delimited or Fixed width with preview, dark),
`Step2-delimited.html` (checkboxes, consecutive delimiters, text qualifier, split
lines, dark), `Step2-fixedwidth.html` (ruler, break lines, mouse and keyboard, dark),
`Step3.html` (per-column format, Destination, Advanced options, dark),
`Overwrite.html` (warning with the count of cells, dark),
`Refusals.html` (more than one column selected; nothing to convert, dark),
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

- `Finish` is enabled from Step 1, so the defaults (Delimited, sniffed delimiter,
  General) can be accepted at once — the common trick that turns numbers stored as
  text into numbers is select-the-column then Finish.
- The delimiter checkboxes preselect the sniffed delimiter, reused from the CSV
  preview guess (`crates/app/src/csv_preview.rs`); when the guess is ambiguous the
  boxes open as Excel does (Tab checked). Several boxes may be checked at once.
- `General` strips leading zeros and turns date-like text into dates; only `Text`
  keeps a value as written (Result.html shows `007` kept under Text).
- The wizard writes static values, never formulas, into the existing cells to the
  right; no column is inserted. Destination defaults to the first cell of the
  selection on the same sheet.
- Overwrite OK/Cancel wording keeps Excel's sentence with Zenkai's count added:
  `There's already data here. 3 cells with data will be replaced. Do you want to
  replace them?`
- No Alt mnemonics are drawn on the dialog, like the other Zenkai dialogs; Tab and
  arrows cover every control. `Alt+N` (Next), `Alt+B` (Back) and `Alt+F` (Finish)
  still work as in Excel and are listed in Keyboard.html, not on the buttons.
- Refusal cards reuse the notice-card shape; the wizard never opens in those states
  and the selection is untouched.

## To confirm (in a real Excel before implementation)

- The exact wording of the two refusal messages (multi-column selection; empty
  selection). The boards use Zenkai-phrased notices as placeholders.
- Whether the Destination may point at another sheet.
- What Excel writes when a source cell holds a formula (kept, converted to its
  value, or refused).
- How the target columns' cell formats change (kept, or set from the chosen column
  data format) and what happens to a skipped column's destination cells.
- The exact Advanced dialog strings for the decimal separator, the thousands
  separator and the trailing-minus option.

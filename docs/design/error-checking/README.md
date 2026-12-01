# Error checking, part 1 — design (issue #422)

Part 1 only: the green-triangle flag for numbers stored as text, the smart tag
with Convert to Number and Ignore Error, and batch Convert in one undo step.
The Error Checking dialog and every other rule are part 2 and are not drawn.

Files: `Flag.html` (flag, smart tag + open menu, entry points, dark),
`Convert.html` (bulk result, partial counts, one undo, dark),
`Refusals.html` (empty, merged, protected/read-only, filtered, whole row or
column, dark), `Progress.html` (background Convert over 100,000 cells with
Cancel that rolls back, dark), `Keyboard.html` (Tab order, accelerators,
default focus, focus after every step, screen reader names and roles),
`Themes.html` (same frame in Light and HighContrast), `Spanish.html`
(Spanish render, dark). No external scripts; fonts only, like the approved
mockups. Tokens copy `paste-special` / `remove-duplicates`
(`t-dark`, `t-light`, `t-hc`).

## Decisions (Excel read where the record is silent)

- Scope is one rule: numbers stored as text. The flag is Excel's green corner
  triangle; no other anomaly gets a triangle in part 1. The menu holds exactly
  Convert to Number and Ignore Error, in Excel's order.
- Entry points: the smart tag beside the active flagged cell, the cell context
  menu and the command palette Edit group (`selection_menu.rs`, `palette.rs`;
  es: Convertir en número, Omitir error). Zenkai has no ribbon, so there is no
  Formulas tab path, and the part 2 dialog is not offered anywhere.
- `Alt+Down` opens the error menu on a flagged cell, like the autofilter list;
  plain `Tab` keeps its grid meaning (ConfirmRight). No Alt mnemonics are
  drawn: Zenkai dialogs draw no access keys and arrows + Tab cover the menu
  (remove-duplicates/Keyboard.html). OK/Convert has no shortcut, like Excel.
- Convert parses what it can and leaves the rest as text, reporting both
  counts, as Excel does. Ignored cells keep their values and lose the flag.
- No confirm before Convert. A leading-zero loss is reversible with one
  `Ctrl+Z`, so, like Paste Special, the result is a non-modal Info notice
  with the count, not a warning. Cancel is focused nowhere because no dialog
  opens; the notice never takes focus (AGENTS.md priority 1 is met by the
  exact-undo, not by a modal).
- One undo step for the whole Convert, whatever the range size; a refused or
  empty run pushes no undo step and never marks the document modified.
- Over 10,000 flagged cells Convert runs in the background with a centred
  pill, a real progress bar and Cancel; Cancel rolls everything back. A second
  Convert while one runs is refused with the existing still-calculating
  notice.
- Filtered rows are included in the Convert, like Excel; the notice says how
  many converted cells were hidden so nothing converts silently.
- Merged cells refuse before anything is written, with the range address, as
  Remove Duplicates does. Read-only and protected sheets reuse the existing
  read-only notice. Whole rows and columns convert only flagged cells that
  parse; headers and blanks are skipped.
- The triangle reuses the grid selection accent per theme (dark `#4caf7a`,
  light `#217346`, high contrast `#ffff00`); no new token. The tag is Excel's
  yellow diamond with a dark edge (black diamond with a yellow edge in high
  contrast).
- Status bar names the flag on the active cell (`Number Stored as Text`);
  after a Convert it stays Ready and every end state is a non-modal card in
  the usual bottom-right place, never a modal box.

## Out of scope (part 2, named in the record)

- The Error Checking dialog and all other rules (formula errors, dates,
  validation, Error Checking Options). The menu shows no such entries.

## To confirm

- Is the 10,000-cell background threshold acceptable, or should small files
  ever block the grid during Convert?
- Should Ignore Error persist per cell in the file (as Excel stores it), or
  reset on save and reopen in part 1?

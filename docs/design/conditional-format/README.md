# Conditional Formatting, Highlight Cells Rules — design (issue #421, part 1 of 3)

Self-contained HTML boards (no scripts, no network; fonts only, like the approved
mockups). Tokens copy `remove-duplicates` / `paste-special` / `text-to-columns`
(`t-dark`, `t-light`, `t-hc`). Excel's wording goes on every label; Spanish labels
follow Excel's Spanish UI and the informal register of `es.properties`.

Files: `Entry.html` (palette Format group, context menu unchanged, dark),
`Main.html` (Greater Than with live preview, dark), `Reference.html` (value taken from a
clicked cell, dark), `Rules.html` (Between, Less Than, Equal To, Text that Contains,
Duplicate Values duplicate and unique, dark), `Presets.html` (the six presets, list open,
dark), `Validation.html` (empty, incomplete, invalid formula, over 255 characters,
reversed Between, valid formula, dark), `Result.html` (what each rule highlights, two
overlapping rules, undo, save and reopen, dark), `States.html` (merged, filtered, whole
column, whole row, several areas, empty, dark), `Refusals.html` (notice cards for every
refusal and the success status line, dark), `Busy.html` (Duplicate Values over a large
range: preview off, progress, cancelled, dark), `Keyboard.html` (Tab order for the three
dialog shapes, focus on OK, screen reader names, key table), `Light.html` (Greater Than and
invalid state, light), `HighContrast.html` (preset list, invalid state, notice, high
contrast), `Spanish.html` (every rule and the palette entries in Spanish, dark).

## Scope

Part 1 only: Home > Conditional Formatting > Highlight Cells Rules with Greater Than, Less
Than, Between, Equal To, Text that Contains and Duplicate Values (duplicate or unique), each
with a preset format, added to the selection. Not drawn, by the issue: A Date Occurring, More
Rules, Top/Bottom, data bars, colour scales, icon sets, Clear Rules and the Rules Manager.

## Decisions (maintainer's, stated as facts)

- Entry points: six commands in the command palette Format group, right after
  `Format cells: Font…` (`palette.rs`), labelled `Conditional formatting: Greater than…`,
  `Less than…`, `Between…`, `Equal to…`, `Text that contains…`, `Duplicate values…`, with the
  keywords `highlight cells rules`. Zenkai has no ribbon, so no Home tab.
- No default shortcut, as in Excel (Excel has none for these). Alt, H, L key tips cannot be
  bound: the keymap holds single chords only (`crates/app/src/keymap/chord.rs`). Each command
  is still an action reachable from the palette (`Ctrl+Shift+P`).
- No context-menu entry: Excel's right-click menu has none, and the existing menu tests stay
  as they are.
- The rule is added as an engine conditional-formatting rule on the selection and saved to
  xlsx; one undo step removes it. Only presets, never a custom format, in part 1.
- Nothing is lost by adding a rule, so no confirmation precedes it; Cancel and `Esc` change
  nothing.

## Decisions (Excel read where the record is silent)

- The dialog is one shell per rule: title, the Excel sentence, the value field or fields, the
  `with` preset list, Cancel then OK (Zenkai order), OK is the default button. Excel's labels:
  `Format cells that are GREATER THAN:`, `LESS THAN:`, `BETWEEN:` with `and`, `EQUAL TO:`,
  `Format cells that contain the text:`, `Format cells that contain:` with `duplicate`/`unique`
  and `values with`. Duplicate Values stacks `values with` and the preset on two rows to keep
  the 440 px dialog width.
- Presets, in Excel's order, default the first: Light Red Fill with Dark Red Text, Yellow Fill
  with Dark Yellow Text, Green Fill with Dark Green Text, Light Red Fill, Red Text, Red Border.
  Colours as Excel's own (`#FFC7CE/#9C0006`, `#FFEB9C/#9C5700`, `#C6EFCE/#006100`).
- Focus opens on the first field, the active cell's value selected, so typing replaces it.
  An empty active cell opens an empty field.
- Live preview while the dialog is open: the rule is evaluated for the visible cells only,
  never stored, and dropped by Cancel or `Esc`. Past a large range (Duplicate Values over
  more than 100,000 used cells) the preview is off and the dialog says so (Busy.html).
- Strictness as Excel: Greater Than and Less Than are strict, Between includes both ends,
  Equal To and Text that Contains ignore case, duplicates ignore case, blank cells are neither
  duplicate nor unique. Between with the first value above the second is allowed and matches
  nothing; the dialog says so in a hint.
- Rule priority: the rule added last goes on top, as in Excel; overlapping rules both apply
  and the higher one wins on a property both set (Result.html). Part 1 draws no list; the
  Rules Manager is part 3.
- Selection states follow Excel and are never refused: merged cells (judged by the top-left
  value), filtered rows (the rule covers hidden rows too), whole column and whole row (applies
  to `A:A`, `3:3`, not clipped), several areas (one rule on all of them), empty cells
  (States.html). Only a read-only workbook refuses, with the existing notice. Zenkai has no
  sheet protection to draw (`unsupported.sheet_protection`).
- Value field: a number, text, or a formula starting with `=`. While focused and empty or
  starting with `=`, a click on a cell of the same sheet inserts it as an absolute reference
  (`=$D$2`), as the Text to Columns destination does. No range-picker button.
- Validation is inline, not modal: OK is dimmed and is not a Tab stop while the entry cannot
  make a rule, and the line under the field says why with an icon and words. Invalid formulas
  show `There's a problem with this formula.` (Excel's own phrase).
- Large work: only Duplicate Values over a large range needs a pass over the whole range. OK
  closes the dialog and the check runs in the background with a progress card (progressbar,
  value, Cancel focused). Cancel or `Esc` rolls the rule back with no undo step. The other
  five rules judge each cell alone and never show progress.
- Refusals and results use the non-modal bottom-right notice cards of remove-duplicates
  (`role="alert"`): read-only, stale sheet, same rule again, engine refusal, cancelled.
  Success is one status bar line (`role="status"`), not a card.
- Screen readers: the dialog is named by its title and described by `Applies to A2:A9`;
  fields, combos, the preset options, the progress bar and the status line have names and
  roles (Keyboard.html). Every preset is named in words, and no state rests on colour alone.
- Dark theme legibility: Excel's `#9C0006` text and border are unreadable on a near-black
  sheet, so the boards draw Red Text and Red Border lifted at paint time (`#d65a5a`, `#ff8080`
  in high contrast); the file keeps Excel's colour. Presets with a fill draw black text on it,
  as the grid does today for filled cells (`paint.rs`).
- No Alt access keys are drawn, like the other Zenkai dialogs; Tab covers every control.
- Spanish: Excel's names (`Es mayor que`, `Es menor que`, `Entre`, `Es igual a`, `Texto que
  contiene`, `Valores duplicados`), `Dar formato a las celdas que…`, `con`, `Aceptar`,
  `Cancelar`, and the informal `Escribe`, `Abre` for Zenkai's own lines.

## Decisions that differ from Excel (recorded as Zenkai restrictions)

- An exact duplicate of an existing rule (same kind, values, preset and range) is not added;
  an Info notice says so. This guards against the micro-rule pile-up named in the research.
- The `Applies to {range}` line, the status line after OK, and the 255-character message are
  Zenkai's additions for keyboard and screen reader users.
- `Custom Format…` is not in the preset list, and `More Rules…` is not offered: Zenkai's
  Format Cells has Number and Font tabs only.

## To confirm (in a real Excel before implementation)

- The exact wording of Excel's dialog sentences and of the Spanish ones (`Dar formato a las
  celdas que…`), and the exact border colour of Red Border (the boards use `#9C0006`).
- Engine parity: blank cells treated as zero by Less Than, text compared with numbers by
  Greater Than, Duplicate Values across several areas counted together, and a formula that
  refers to another sheet. None is drawn; each needs a test against Excel-computed results.
- Engine surface: `crates/engine` does not expose conditional-formatting add through the
  `Engine` trait yet (only `vendor/ironcalc_base` has `add_conditional_formatting`), and a
  live preview needs a way to evaluate a rule without storing it. The preview falls back to
  the preset sample in the combo if that is not possible.
- The 255-character limit and the 100,000 used-cell threshold for background work.
- Whether a Clear Rules command must ship with part 1 (undo is the only way to remove a rule
  until the Rules Manager), or waits for part 3 as drawn.
- Whether the dark-theme lift of Red Text and Red Border belongs in this task or in a grid
  task of its own.

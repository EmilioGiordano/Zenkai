# Conditional Formatting, Highlight Cells Rules — design (issue #421, part 1 of 3)

Self-contained HTML boards (no scripts, no network; fonts only, like the approved
mockups). Tokens copy `remove-duplicates` / `paste-special` / `text-to-columns`
(`t-dark`, `t-light`, `t-hc`). Excel's wording goes on every label; Spanish labels
follow Excel's Spanish UI and the informal register of `es.properties`.

Files:

- `Toolbar.html`: the Conditional Formatting button on the toolbar, its states, the menu with Highlight Cells Rules and Clear Rules, the keyboard path through it, measurements (dark).
- `Entry.html`: palette Format group and the unchanged cell menu (dark).
- `Open.html`: how every dialog opens, with the absolute reference to the active cell selected (dark).
- `Main.html`: Greater Than with live preview (dark). `Rules.html`: Between, Less Than, Equal To, Text That Contains, Duplicate Values, the duplicate or unique list open (dark). `Presets.html`: the six presets, list open (dark).
- `Reference.html`: the hint, a click on the grid, a plain value, another sheet, a merged cell (dark).
- `Validation.html`: OK enabled and refusing in place, eleven states (dark).
- `Preview.html`: the dialog when no live preview is possible (dark).
- `Result.html`: what each rule highlights, overlap, undo, save and reopen (dark). `States.html`: merged, filtered, whole column (Greater Than and Less Than), whole row, several areas, empty (dark).
- `ClearRules.html`: Clear Rules from Selected Cells, before and after, nothing to clear, the question when a rule of an unsupported kind is touched, read-only (dark).
- `Refusals.html`: Warning cards, Info in the status bar, silent success (dark). `Busy.html`: the busy pill, a dropped keystroke, Cancel, finished (dark).
- `Keyboard.html`: Tab order for the three dialog shapes, closed and open combos, refusal focus, screen reader names, key table (dark).
- `Light.html`, `HighContrast.html`: every state that changes with the theme. `Spanish.html`: every rule, the toolbar menu, the notices and the status lines in Spanish (dark).

## Scope

Part 1 only: Home > Conditional Formatting > Highlight Cells Rules with Greater Than, Less
Than, Between, Equal To, Text that Contains and Duplicate Values (duplicate or unique), each
with a preset format, added to the selection, plus Clear Rules from Selected Cells so a rule
can be removed once undo is gone. Not drawn, by the issue: A Date Occurring, More Rules,
Top/Bottom, data bars, colour scales, icon sets, Clear Rules from Entire Sheet and the Rules
Manager.

## Round 2 map (first UX review, FAIL, every finding)

| Finding | Severity | Answered on |
| --- | --- | --- |
| OK dimmed and not a Tab stop, against Remove Duplicates | High | `Validation.html` (OK enabled; refusal in place, `role=alert`, focus to the cause), `Keyboard.html` (4 and 5 stops, OK always a stop, focus-return board), `Light.html`, `HighContrast.html` (no dimmed OK left) |
| Only the palette reaches the commands; no toolbar control | High | `Toolbar.html` (button, states, menu, submenus, keyboard path, measurements), `Entry.html`, `Light.html`, `HighContrast.html`, `Spanish.html` |
| No way to remove a rule once undo is gone | High | `ClearRules.html` (before, after, nothing to clear, confirmation for unsupported kinds, read-only), `Toolbar.html` (menu row), `Entry.html` (palette), `Light.html`, `HighContrast.html`, `Spanish.html` |
| Info drawn as cards, success line breaks silent dialogs | Medium | `Refusals.html` (Info in the status bar, success silent), `Busy.html` (cancelled), `Light.html`, `HighContrast.html`, `Spanish.html` |
| Modal progress dialog with Cancel instead of the busy pill; typing during the check | Medium | `Busy.html` (pill, dropped keystroke, Esc and palette Cancel, rollback), `Light.html`, `HighContrast.html`, `Spanish.html` |
| Opening state undrawn; Excel opens with `=$A$2` | Medium | `Open.html` (number, text, formula, empty, Between, merged, Duplicate Values, typing replaces), `Main.html` (retitled as the typed state), `Spanish.html` |
| Live preview fallback undrawn, Duplicate Values with preview off | Medium | `Preview.html` (engine cannot preview; large range), `Light.html`, `HighContrast.html`, `Spanish.html` |
| Formula alert on every keystroke; 255 limit without focus ring; Equal To and Text over 255 | Medium | `Validation.html` (cards 1 to 3 timing; cards 7 to 9 for a formula, Equal To and Text That Contains, with the focus ring) |
| Whole column draws the opposite of Excel for text and blanks | Medium | `States.html` (Greater Than highlights the header text; new Less Than board highlights every blank down the column) |
| Stale-sheet text names no real command; English reason in Spanish; read-only differs from es.properties | Medium | `Refusals.html` (names the palette command; a string per cause, no inserted English reason; read-only verbatim), `Spanish.html` |
| Missing: Enter or Space on a closed combo, the open duplicate or unique list, Tab order without dimmed OK; accessible names do not contain visible labels | Low | `Keyboard.html`, `Rules.html` (list open), `Presets.html` (closed list note); names now start with the visible label (README, Decisions) |
| Spanish: `Ctrl+Mayús`, `=SUMA(`, `Text that Contains` title, decimal comma | Low | `Spanish.html` (`Ctrl+Shift+P`, `=SUM(` as in the rest of Zenkai, comma board `40,5`), title kept as Excel's `Text That Contains` on every board (To confirm) |
| Light covers one state, high contrast no Duplicate Values, busy or Between; long Applies to line | Low | `Light.html` (list, Duplicate Values, preview notes, long truncated Applies to, pill, menu, clear), `HighContrast.html` (list, refusal, Duplicate Values, Between, pill, menu, clear, notice) |
| `cf.reference.hint` never drawn; click on another sheet or a merged cell | Low | `Reference.html` (hint, click, plain value, inert sheet tabs with a typed cross-sheet reference, merged block) |

## Decisions (maintainer's, stated as facts)

- Entry points: Zenkai's toolbar is its Home tab, so Excel's Conditional Formatting dropdown
  sits on it, between the number formats and Filter, with Highlight Cells Rules (six entries)
  and Clear Rules (Clear Rules from Selected Cells). The same actions are seven commands in the
  command palette Format group, right after `Format cells: Font…`, with the keywords
  `highlight cells rules`, plus `Cancel conditional formatting` while a rule is being added.
- No default shortcut, as in Excel (Excel has none for these). Alt, H, L key tips cannot be
  bound: the keymap holds single chords only. Each command is an action reachable from the
  toolbar menu and the palette (`Ctrl+Shift+P`).
- No context-menu entry: Excel's right-click menu has none, and the existing menu tests stay
  as they are.
- The rule is added as an engine conditional-formatting rule on the selection and saved to
  xlsx; one undo step removes it. Only presets, never a custom format, in part 1.
- Nothing is lost by adding a rule, so no confirmation precedes it; Cancel and `Esc` change
  nothing. Success is silent, like Paste Special and Format Font.
- Clear Rules from Selected Cells is immediate, like Clear formats and Clear all, when every
  rule it touches is of a kind part 1 creates; it asks first, with the count and Cancel
  focused, when any is of a kind Zenkai cannot create or edit yet (data bars, icon sets).
  Rules that reach beyond the selection are trimmed, not deleted.
- Background work uses the stock busy pill after 300 ms, with no button and no focus; editing
  is blocked and keystrokes are dropped; Cancel is `Esc` in the grid and the palette command,
  and rolls the rule back with no undo step.
- Notices: Warning cards, Info as status bar text, success silent. Invalid input: OK stays
  enabled and refuses in place with `role=alert`, announced once, focus to the cause; fields
  are checked on losing focus and on OK, never on every keystroke.

## Decisions (Excel read where the record is silent)

- The dialog is one shell per rule: title, the Excel sentence, the value field or fields, the
  `with` preset list, Cancel then OK (Zenkai order), OK is the default button. The title of
  the text rule is Excel's `Text That Contains`; its menu row is `Text that Contains…`.
- Presets, in Excel's order, default the first: Light Red Fill with Dark Red Text, Yellow Fill
  with Dark Yellow Text, Green Fill with Dark Green Text, Light Red Fill, Red Text, Red Border.
- Opening state: every value rule opens with an absolute reference to the active cell
  (`=$A$2`, a merged block's top-left cell, even for text, formula or empty cells) selected in
  the first field, so typing replaces it; Between's second field is empty; Duplicate Values
  opens on its duplicate or unique list. No range-picker button: a click on a cell of the same
  sheet inserts its reference while the field is empty or starts with `=`, and the hint says so.
  Sheet tabs are inert while the dialog is open; another sheet is typed.
- Live preview: the rule is evaluated for the visible cells only, never stored, dropped by
  Cancel or `Esc`. Without engine support, or for Duplicate Values over 100,000 used cells, the
  dialog says so in its own line above the buttons and the grid changes at OK.
- Strictness as Excel: Greater Than and Less Than are strict, Between includes both ends,
  Equal To and Text That Contains ignore case, duplicates ignore case, blank cells are neither
  duplicate nor unique. Between with the first value above the second is allowed, matches
  nothing, and says so once.
- Whole column as Excel: text is greater than any number, so Greater Than highlights text
  headers; a blank counts as 0, so Less Than highlights every empty cell of the column.
- Rule priority: the rule added last goes on top; overlapping rules both apply and the higher
  one wins on a property both set. Selection states are never refused: merged cells, filtered
  rows, whole column and row (not clipped), several areas, empty cells. Only a read-only
  workbook refuses.
- Accessible names start with the visible label without its colon (`Format cells that are
  GREATER THAN`), so voice control can target them; the preset list is `with preset`.
- Dark theme legibility: Red Text and Red Border are lifted at paint time (`#d65a5a`,
  `#ff8080` in high contrast); the file keeps Excel's colour. Presets with a fill draw black
  text on it.
- Spanish: Excel's names (`Es mayor que`, `Es menor que`, `Entre`, `Es igual a`, `Texto que
  contiene`, `Valores duplicados`, `Formato condicional`, `Resaltar reglas de celdas`, `Borrar
  reglas`), `Dar formato a las celdas que…`, `con`, `Aceptar`, `Cancelar`, the informal
  `Escribe`, `Abre`, `Haz clic`, Ctrl+Shift, the decimal comma. Existing keys are reused
  verbatim (`notice.read_only_refused`).

## Decisions that differ from Excel (recorded as Zenkai restrictions)

- An exact duplicate of an existing rule (same kind, values, preset and range) is not added;
  an Info line in the status bar says so. This guards against the micro-rule pile-up named in
  the research.
- The `Applies to {range}` line and the preview lines are Zenkai's additions for keyboard and
  screen reader users.
- `Custom Format…` is not in the preset list, and `More Rules…` is not offered: Zenkai's
  Format Cells has Number and Font tabs only.
- Clear Rules asks first for unsupported kinds; Excel never asks.

## To confirm (in a real Excel before implementation)

- Excel's exact dialog sentences and titles (`Text That Contains` against `Text that
  Contains`), the Spanish ones, the border colour of Red Border, that Between opens with
  `=$A$2` in the first field and an empty second one, and that an empty or text active cell
  also opens with its reference.
- Engine parity, each needing a test against Excel-computed results: blank cells as zero in
  Less Than and Equal To 0, text greater than numbers, Duplicate Values across several areas
  counted together, a formula or a reference to another sheet inside a rule, and the 255
  character limit for formulas and for text.
- Whether Clear Rules from Selected Cells in Excel trims a rule's range (drawn) rather than
  deleting the whole rule.
- The 100,000 used-cell threshold for background work.
- Whether the dark-theme lift of Red Text and Red Border belongs in this task or in a grid
  task of its own.

## Open points (engine and toolbar)

- `crates/engine` does not expose conditional-formatting add, trim and remove through the
  `Engine` trait yet (only `vendor/ironcalc_base` has `add_conditional_formatting`). A live
  preview needs a way to evaluate a rule without storing it; `Preview.html` is the drawn
  fallback.
- Clear Rules needs the engine to list the rules on a range, say which are of a kind part 1
  creates, trim a rule's range and remove a rule, all as one undo step.
- The toolbar is already at its limit at 1280 px with the sidebar open (1010 px of 1016); the
  new button adds 34 px, so the last button (theme) clips by 28 px. The toolbar has no overflow
  handling; this is for the maintainer to settle before or with the implementation.
- The button icon is a stand-in: the implementer picks the closest icon of the pinned set or
  adds one SVG asset.

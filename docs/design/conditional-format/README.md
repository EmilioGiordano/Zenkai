# Conditional Formatting, Highlight Cells Rules — design (issue #421, part 1 of 3)

Self-contained HTML boards (no scripts, no network; fonts only, like the approved
mockups). Tokens copy `remove-duplicates` / `paste-special` / `text-to-columns`
(`t-dark`, `t-light`, `t-hc`). Excel's wording goes on every label; Spanish labels
follow Excel's Spanish UI and the informal register of `es.properties`.

Files:

- `Toolbar.html`: the Conditional Formatting button on the toolbar, its states, the menu with Highlight Cells Rules and Clear Rules, why the toolbar has no keyboard route, the More button (») computed from the scaled widths of `toolbar.rs` at 100%, 110%, 150% and 200% (every size, sidebar open and hidden, in a table), its menu holding Conditional Formatting and the pressed Filter with their submenus, measurements (dark).
- `Entry.html`: palette Format group and the unchanged cell menu (dark).
- `Open.html`: how every dialog opens, with the absolute reference to the active cell selected (dark).
- `Main.html`: Greater Than with live preview (dark). `Rules.html`: Between, Less Than, Equal To, Text That Contains, Duplicate Values, the duplicate or unique list open (dark). `Presets.html`: the six presets, list open (dark).
- `Reference.html`: the hint, a click on the grid, a plain value, another sheet, a merged cell (dark).
- `Validation.html`: OK enabled and refusing in place, eleven states (dark).
- `Preview.html`: the dialog when no live preview is possible (dark).
- `Result.html`: what each rule highlights, overlap, undo, save and reopen (dark). `States.html`: merged, filtered, whole column (Greater Than and Less Than), whole row, several areas, empty (dark).
- `ClearRules.html`: Clear Rules from Selected Cells, before and after, nothing to clear, the test for rules Zenkai cannot create, the alert dialog counting rules removed and rules trimmed separately (mixed, single, custom format, a whole column, several areas), read-only (dark).
- `Refusals.html`: Warning cards, Info in the status bar, silent success (dark). `Busy.html`: the busy pill, a dropped keystroke, Cancel, finished with its polite announcement, a second trigger while the pill shows (dark).
- `Keyboard.html`: Tab order for the three dialog shapes and the Clear rules alert dialog, closed and open combos, refusal focus, screen reader names, key table (dark).
- `Light.html`, `HighContrast.html`: every state that changes with the theme, including the opening state, the click reference with inert tabs, the toolbar button and More states, the More menu at 200% with Conditional Formatting and the pressed Filter, the alert dialogs, the nothing-to-clear and Cancelled lines. `Spanish.html`: every rule, the toolbar menu, the More menu, the notices (`Aviso`) and the status lines in Spanish (dark).

## Scope

Part 1 only: Home > Conditional Formatting > Highlight Cells Rules with Greater Than, Less
Than, Between, Equal To, Text that Contains and Duplicate Values (duplicate or unique), each
with a preset format, added to the selection, plus Clear Rules from Selected Cells so a rule
can be removed once undo is gone. Not drawn, by the issue: A Date Occurring, More Rules,
Top/Bottom, data bars, colour scales, icon sets, Clear Rules from Entire Sheet and the Rules
Manager.

## Round 4 map (third UX review, FAIL, every finding)

| Finding | Severity | Answered on |
| --- | --- | --- |
| More arithmetic ignored the interface scale (110% bar about 1.1x wider; Conditional Formatting itself in More undrawn) | High | `Toolbar.html` section 5 (the model from `toolbar.rs` and `interface_scale::apply`, a table for 100%, 110%, 125%, 150%, 175% and 200% with the sidebar open and hidden, one board per size at 100%, 110%, 150% and 200%) and section 6 (every measurement and where it comes from) |
| Conditional Formatting and Filter never drawn inside More; Filter's check mark only described | Medium | `Toolbar.html` section 5 (More menu at 100%, 110%, 150%; at 200% scrolled to Conditional Formatting, its first submenu and the Highlight Cells Rules level, Filter pressed with its check mark and `aria-checked`), `Light.html` and `HighContrast.html` (100% menu and the 200% menu with its submenu), `Spanish.html` (110% bar, 100% and 200% menus) |
| Spanish submenu name was a calque | Medium | `Reglas para resaltar celdas` on every Spanish board, in the strings tables and in the decision below |
| Spanish cards said Warning; Spanish toolbar aria-label was English | Low | `Spanish.html` (`Aviso`, `Copiar`, close label, `Formato condicional`, `Barra lateral`, `Más`) |
| Light and HighContrast gaps: Cancelled, nothing to clear, single-rule and custom-format alert dialogs | Low | `Light.html`, `HighContrast.html` |
| Alert dialog said removes for trimmed rules; no whole-column or several-area range | Low | `ClearRules.html` (removed and trimmed on their own lines, whole column `A:A`, areas `A2:A9, C2:C9`; the Info line after clearing counts both), `Keyboard.html`, `Light.html`, `HighContrast.html`, `Spanish.html` |

Two findings of the round changed the picture beyond the review: the real bar needs 1299 px at 100% (1265 px without Conditional Formatting, 33 icon buttons, 9 separators), not the 1044 px of the earlier stand-in, so even with the sidebar hidden at 1280 px two controls are in More; and with the sidebar open at 1280 px today's bar already clips Theme before this task (1032 px against 1265 px).

## Round 3 map (second UX review, FAIL, every finding)

| Finding | Severity | Answered on |
| --- | --- | --- |
| Toolbar width left open: the new button clips Theme at 1280 px with the sidebar, the pill widens it | High | `Toolbar.html` section 5 (More button at 1280 px with the sidebar open, with and without the interface-size pill, the open menu with each count of moved controls, the button states, the arithmetic), `Light.html` and `HighContrast.html` (both widths and the open menu), `Spanish.html` (pill and menu, `Más`) |
| Tab from the grid claimed to reach the toolbar button (Toolbar.html) | High | `Toolbar.html` sections 2 and 4 (no focus state, no Tab stop, the palette is the door, a board of Tab in the grid) |
| Same claim in the keyboard boards and key table | High | `Keyboard.html` (entry step rewritten, Tab row now says it confirms and moves right, menu keys only for a mouse-opened menu, More button and alert dialog names), `Entry.html` |
| Clear Rules unsupported-kind test undefined for imported rules | Medium | `ClearRules.html` (the test, a table of every kind, three alert dialogs: mixed, single, custom format; counts and kinds named), `Keyboard.html` (alertdialog Tab order, Cancel focused), `Light.html`, `HighContrast.html`, `Spanish.html` |
| `Open.html` shows non-default presets | Medium | `Open.html` (all six dialogs on Light Red Fill with Dark Red Text; stated that the last preset is not remembered), `Rules.html` (note that its presets were picked) |
| Light and HighContrast miss states | Medium | `Light.html` and `HighContrast.html`: opening state with selected text, Reference click border and inert tabs, toolbar button and More states; HighContrast also Preview unavailable, long Applies to, Clear Info line, Cancelled |
| Finish is silent for a screen reader; toolbar menu and palette commands while the pill shows | Low | `Busy.html` (announcement drawn as an annotation, toolbar menu open under the pill, Info line for the ignored trigger), `Light.html`, `HighContrast.html`, `Spanish.html` |
| Spanish mixes moods | Low | `Spanish.html`, `Main.html`, `Rules.html` (que sean, que estén, que contengan); listed under To confirm |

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
  rule it touches is one of the six Highlight Cells Rules with exactly one of the six presets.
  It asks first when any is not: a formula rule, Top 10, a custom format (including a Greater
  Than imported from Excel with its own format), a data bar, an icon set or a colour scale. The
  card is an alert dialog with Cancel focused; it counts the rules touched, then the rules removed
  and the rules trimmed on separate lines, and names each unsupported kind with its count. Rules that
  reach beyond the selection are trimmed, not deleted, and the Info line after clearing counts both.
- The toolbar has no keyboard route (Tab in the grid is Confirm and move right; see
  `docs/design/center-across/README.md`). The Conditional Formatting button and the More
  button are mouse only; the keyboard door is the six palette commands plus Clear rules. A menu
  opened with the mouse answers Up, Down, Left, Right, Enter and Esc, and Esc on its last level
  returns focus to the grid.
- Toolbar width: a More button (») at the right end holds the controls that do not fit, taken
  from the right end in toolbar order with the same labels and icons. The interface-size pill is
  state and never moves. Widths are the rem-based sizes of `toolbar.rs` times the interface percent
  (the sidebar too: 248 px times the percent), so what moves depends on the percent: at 1280 px with
  the sidebar open Conditional Formatting and Filter are already in More at 100%. The menu is always
  scrollable (at most half the window or 450 px), a pressed toggle shows a check mark
  (`menuitemcheckbox`), and rows that open something keep their arrow.
- Every dialog opens on the first preset, Light Red Fill with Dark Red Text; the last one used
  is not remembered.
- Finish after a background check is announced as a polite status message with no visible
  card. While the pill shows, a second trigger runs nothing and says so in the status bar.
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
  Cancel or `Esc`. Without engine support, or for Duplicate Values over 100,000 cells of the
  selection inside the sheet's used range (the cells it reads), the dialog says so in its own
  line above the buttons and the grid changes at OK.
- Strictness as Excel: Greater Than and Less Than are strict, Between includes both ends,
  Equal To and Text That Contains ignore case, duplicates ignore case, blank cells are neither
  duplicate nor unique. Between with the first value above the second is allowed and matches
  the values between the two, as the engine reads a cellIs between rule from a file Excel wrote.
- Whole column as Excel: text is greater than any number, so Greater Than highlights text
  headers; a blank counts as 0, so Less Than highlights every empty cell of the column.
- Rule priority: the rule added last goes on top; overlapping rules both apply and the higher
  one wins on a property both set. Selection states are never refused: merged cells, filtered
  rows, whole column and row (not clipped), several areas, empty cells. Only a read-only
  workbook refuses.
- Accessible names start with the visible label without its colon (`Format cells that are
  GREATER THAN`), so voice control can target them; the preset list is `with preset`. The
  Spanish labels use the subjunctive throughout.
- Dark theme legibility: Red Text and Red Border are lifted at paint time (`#d65a5a`,
  `#ff8080` in high contrast); the file keeps Excel's colour. Presets with a fill draw black
  text on it.
- Spanish: Excel's names (`Es mayor que`, `Es menor que`, `Entre`, `Es igual a`, `Texto que
  contiene`, `Valores duplicados`, `Formato condicional`, `Reglas para resaltar celdas`, `Borrar
  reglas`), `Dar formato a las celdas que sean MAYORES QUE`, `que estén ENTRE`, `que contengan`, `con`, `Aceptar`, `Cancelar`, the informal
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
- Clear Rules asks first when the selection touches rules Zenkai cannot create (alert dialog with counts and kinds); Excel never asks.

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
- That Between with the first value above the second (`=5` and `=3`) formats 3, 4 and 5, as
  the engine does, and not nothing.
- The Spanish wording in the subjunctive (`que sean MAYORES QUE`, `que sean MENORES QUE`, `que
  estén ENTRE`, `que sean IGUALES A`, `que contengan el texto`) against a Spanish Excel.
- Rules of other Excel types (begins with, ends with, a date occurring, blanks, errors) are
  named on the Clear rules card as formula rules, and above and below average as Top 10.
- That the stock popup menu answers the keyboard once opened with the mouse and returns focus
  to the grid on Esc.
- The widths the More arithmetic rests on, measured in the staging exe against the table of
  `Toolbar.html` (1299 px at 100%): the interface-size pill (about 112 px times the percent), the two
  colour pickers (assumed 16 px bare icons) and the sidebar (248 px default). The implementer computes
  the overflow from the laid-out widths at run time, so an error here moves a control, not the rule.
- Where gpui-component places a submenu level that fits neither side of the parent (drawn flipping to
  the left, over the More menu, at 200%), and that `PopupMenu::scrollable(true)` keeps Up and Down
  scrolling the highlighted row into view.
- Whether the dark-theme lift of Red Text and Red Border belongs in this task or in a grid
  task of its own.

## Open points (engine and toolbar)

- `crates/engine` does not expose conditional-formatting add, trim and remove through the
  `Engine` trait yet (only `vendor/ironcalc_base` has `add_conditional_formatting`). A live
  preview needs a way to evaluate a rule without storing it; `Preview.html` is the drawn
  fallback.
- Clear Rules needs the engine to list the rules on a range, say which are of a kind part 1
  creates, trim a rule's range and remove a rule, all as one undo step.
- The toolbar has no overflow handling yet, and today it already clips at 1280 px with the sidebar
  open (1265 px of controls in 1032 px). The More button is new work: measure the controls, move
  those that do not fit from the right end, and rebuild its menu (scrollable, check marks for
  pressed toggles, submenus for Borders, AutoSum, colour pickers and Conditional Formatting) from the
  same actions on every resize and every interface-size change. The interface-size pill is never moved.
- A polite live-region announcement needs a hook in the app; if gpui-component has none, report
  it before implementation.
- The button icon is a stand-in: the implementer picks the closest icon of the pinned set or
  adds one SVG asset.

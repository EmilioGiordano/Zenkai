# Error checking, part 1 - design (issue #422), round 2

Part 1 only: the green-triangle flag for numbers stored as text, the smart tag with
Convert to number and Ignore error, and batch Convert in one undo step. The Error Checking
dialog and every other rule are part 2 and are not drawn.

Boards (HTML, no scripts, tokens copied from `paste-special` and `remove-duplicates`):
`Flag.html` (flag, tag, menu, tooltip, selections), `Placement.html` (first column, bottom,
frozen panes, edit mode), `Entry.html` (right-click menu, palette, actions),
`Convert.html` (results, kept as text, undo, filtered), `Criteria.html` (what is flagged),
`Ignore.html` (result, undo, saved and reopened), `Refusals.html`, `Progress.html`,
`Keyboard.html`, `Themes.html` (Light and High Contrast, every state), `Spanish.html`
(every state, full key table). Every board draws real UI only; each lists its string keys,
marking the ones that already exist in the `.properties` files.

## Decisions

- Scope is one rule: numbers stored as text. Exactly two items in the menu, in Excel's
  order, under Excel's disabled header line `Number stored as text`. Excel's Help,
  Edit in Formula Bar and Error Checking Options are not drawn (no help system, F2 exists,
  part 2).
- Opening: `Alt+Shift+F10` (Excel's chord, free in the keymap), the tag with the mouse, the
  palette command. `Alt+Down` keeps OpenFilterList. Convert and Ignore have no default
  shortcut, like Excel. Accelerators C and I (es: C and O) work inside the open menu.
- The tag is a mouse affordance with no tab stop; the cell description carries the chord.
- The tag, the context menu entries and the chord share one condition: a flagged cell is
  the active cell, or the first flagged cell on screen of the selection.
- Entries: right-click menu after the paste group, palette Edit group after AutoSum.
- Info results are status bar text; Warning and Error are cards with Copy and close. A
  conversion that kept cells as text is a Warning card.
- Convert skips flagged cells that would lose information (leading zeros, more than 15
  significant digits), keeps their flag and counts them in the card. Hidden rows are
  converted and counted, like Remove Duplicates.
- Over 10,000 selected cells Convert is a background job with the stock pill: Searching…
  then Converting to numbers…, no button, editing blocked, Esc or a palette command cancels,
  the result is applied as one edit at the end so a cancel leaves no trace and no undo step.
- Ignore Error is one undo step, marks the document modified, and is saved in the sheet's
  `ignoredErrors` element (`numberStoredAsText`), kept on reopen. Entries for other rules
  in a file are preserved as read. Editing an ignored cell re-flags it.
- High Contrast flag colour is the one new token (`#00ff00`).

## Round 2 map: finding to board

| Finding (round 1) | Answered on |
|---|---|
| High: shortcut is not Excel's, Alt+Down collides with OpenFilterList | `Keyboard.html` (Alt+Shift+F10, the autofilter header conflict drawn both ways), `Entry.html` action table |
| High: Convert silently loses leading zeros and digits past 15 | `Convert.html` (kept-as-text Warning card with counts, nothing-converted card), `Criteria.html` |
| High: flag criteria undecided, confusing partial example | `Criteria.html` (table, es locale, before/after with matching counts 6 flagged, 4 converted, 2 kept), `Convert.html` |
| High: progress pill has Cancel and contradicts Tab and the stock pill | `Progress.html` (stock pill, Esc and palette cancel, edits blocked, Tab unchanged), `Keyboard.html` focus table |
| Medium: progress figures disagree, stray cell text | `Progress.html` (no figures; one text per state) |
| High: context menu and palette entries only prose | `Entry.html` (menu with and without the group, palette, action table), `Spanish.html` (both in Spanish) |
| High: Ignore Error result, undo, persistence | `Ignore.html` (result, status text for ignored cells, undo, saved XML, reopened, file rules) |
| Medium: tag covers A3, column A, top rows, frozen panes, edit mode | `Placement.html`, `Keyboard.html` (filter header placement) |
| Medium: menu lacks Excel's header line, tooltip, accelerators | `Flag.html` (header, underlined accelerators, tooltip), `Spanish.html` |
| Medium: B7 shows `=SUM`, multi-cell tag state | `Flag.html` (B8 = 0 before, selection states), `Convert.html` (120 after) |
| Medium: Light tag contrast, High Contrast flag equals selection | `Themes.html` (computed contrast table, new HC flag colour, every state in both themes) |
| Medium: filtered row drawn as strikethrough, differs from Paste Special | `Convert.html` (hidden row drawn as a skipped row number, reason given) |
| Medium: protected sheet and read-only prose only, whole-column variant | `Refusals.html` (read-only and values-only card, protected sheet, whole column; the "in column A" variant is dropped) |
| Medium: no dismiss X, Copy key mismatch, singular and plural | every card has Copy and close; `notice.copy`, `.one` and `.other` keys in all string tables |
| Medium: Spanish covers only the happy path | `Spanish.html` (all states and the full EN/ES key table) |
| Medium: whole-sheet scan, second Convert refusal | `Progress.html` (Searching… phase), `Refusals.html` (still-calculating card) |
| Low: tag not focusable, menu name differs | `Keyboard.html` (screen reader table, one menu name everywhere), `Themes.html` |

## Out of scope (part 2)

- The Error Checking dialog and all other rules (formula errors, dates, validation, options).

## To confirm

- Hidden rows are converted and counted (Excel behaviour believed; Paste Special refuses).
- Text with a currency or percent sign converts to the plain number (Excel may also apply a
  number format).
- Convert resets a Text (`@`) format to General.
- Editing an ignored cell re-flags it (Excel behaviour believed).
- Accelerator letters inside the menu need support in the menu widget; arrows and Enter
  already work without them.
- Zenkai does not enforce sheet protection, so there is no protected-sheet refusal.

# Cell, header and sheet tab context menus (issue #144), round 3

Two additions, nothing else:

1. `Format cells…` in the cell, row header and column header menus, where Excel puts it.
2. `Move or copy…` in the sheet tab menu, with its **Move or Copy** dialog in the calm dialog style (`docs/design/calm-style/README.md`).

Tab color, Hide and Unhide are already in the tab menu, and Row height, Column width, Hide and Unhide already
are in the header menus. Every existing item stays, in its order. No row is newly disabled, and the menus are
drawn exactly as the stock gpui-component 0.7.1 `PopupMenu` draws them.

Code the work touches: `crates/app/src/selection_menu.rs` (`entries`), `crates/app/src/view.rs` (`sheet_menu`,
`switch_sheet`, the action handlers), `crates/app/src/view/sheet_commands.rs` (`close_sheet_dialogs_gone_stale`),
`crates/app/src/actions.rs`, `crates/app/src/palette.rs`, `crates/i18n/locales/{en,es}.properties`, and a new
dialog module following `crates/app/src/view/unhide.rs` and `crates/app/src/unhide_dialog.rs`.

## Files

| File | Contents |
| --- | --- |
| `README.md` | Menu order, dialog spec, one rule per state, strings, keyboard, contrast audit, Decisions, Open points |
| `Main.html` | Dark, English: the three grid menus with `Format cells…`, the sheet tab menu with `Move or copy…`, the dialog |
| `Light.html` | Same in Light |
| `HighContrast.html` | Same in High Contrast, drawn with the stock colours (selection `#333333`, disabled text white) |
| `Spanish.html` | Dark, Spanish: widest strings in the menus and the dialog |
| `Keyboard.html` | Menu keys, dialog tab stops and focus rings, key table, "menus open by mouse only" |
| `DisabledStates.html` | The only greyed rows, the two the tab menu greys today (Hide, Unhide…), in three workbooks |
| `ReadOnly.html` | A read-only workbook: no greyed row, the existing refusal notice |
| `MoveOrCopyStates.html` | Dialog states, copy naming table, the closing and failure rules, the engine error card |

The NEW tag on the boards marks the added rows. It is annotation, not part of the UI.

## Menus

The menus are built with `PopupMenu` and `.action_context(grid_focus)`, as today. A row passed to `.menu(label,
action)` prints the key bound to its action at the right, with the stock `Kbd`: 12 px `muted_foreground` text
with no chip, 12 px after the label. The boards print the bound chords as they are in `keymap/defaults.rs`, on
Windows and Linux: `Ctrl+(` and `Ctrl+)` for Unhide rows and columns (not `Ctrl+Shift+9`), `Ctrl+9`, `Ctrl+0`,
`Ctrl+1`. macOS prints the same chords as glyphs, which the stock `Kbd` does.

### Stock look (not restyled)

| Part | Stock value |
| --- | --- |
| Row | 26 px high, 8 px side padding, 14 px label, radius `theme.radius` (6 px), 2 px gap between rows |
| Hovered or keyboard-selected row | fill `accent`, text `accent_foreground` |
| Separator | 2 px `border` line across the full menu width, 2 px margin above and below |
| Surface | `popover`, 1 px popover ring, popover shadow, 4 px padding, minimum width 8 rem, width from the content |
| Disabled row | text `muted_foreground`, nothing else |

### 1. Cell menu (`MenuTarget::Cells`)

Today's menu plus one row. The error rows after the paste group (`Convert to number`, `Ignore error`) stay as they are.

| Group | Rows |
| --- | --- |
| Clipboard | Cut `Ctrl+X`, Copy `Ctrl+C`, Paste `Ctrl+V`, Paste values `Ctrl+Shift+V`, Paste special… `Ctrl+Alt+V` |
| Insert and delete | Insert rows above, Insert columns to the left, Delete rows, Delete columns |
| Clear | Clear contents `Delete`, Clear formats, Clear all |
| Sort | Sort A to Z, Sort Z to A |
| **Format (new)** | **Format cells… `Ctrl+1`** (`actions::FormatCells`) |
| Data | Remove duplicates…, Text to columns… |
| Generate | Generate data… `Ctrl+Alt+G` |
| Chart | Insert chart `Alt+F1` |

### 2. Row header and column header menus

Today's menus plus one row, as the first row of the size and visibility group, above `Row height…` and
`Column width…`. That is Excel's order (Clear contents, Format Cells, Row Height or Column Width, Hide, Unhide).

| Group | Row header | Column header |
| --- | --- | --- |
| Clipboard | as in the cell menu | as in the cell menu |
| Insert and delete | Insert rows above, Delete rows | Insert columns to the left, Delete columns |
| Clear | Clear contents, Clear formats, Clear all | same |
| **Size and visibility** | **Format cells… `Ctrl+1` (new)**, Row height…, AutoFit row height, Hide rows `Ctrl+9`, Unhide rows `Ctrl+(` | **Format cells… `Ctrl+1` (new)**, Column width…, AutoFit column width, Hide columns `Ctrl+0`, Unhide columns `Ctrl+)` |
| Sort, Data, Generate, Chart | as in the cell menu | same |

`Format cells…` runs the action `Ctrl+1` runs (`open_format_dialog`, last used tab). It does nothing the shortcut
does not do, including in a read-only workbook (Apply is refused with the existing notice).

### 3. Sheet tab menu (`sheet_menu`)

Today's order, with one row added right after `Rename`, where Excel has it. Right-clicking a tab activates it first
(`render_tabs`), so every row acts on the clicked sheet.

| Order | Row | Action | Hint | Disabled when (today) |
| --- | --- | --- | --- | --- |
| 1 | Insert sheet | `NewSheet` | `Shift+F11` | never |
| 2 | Rename | `RenameSheet` | none | never |
| 3 | **Move or copy… (new)** | **`MoveOrCopySheet`** | none | **never** |
| 4 | Duplicate | `DuplicateSheet` | none | never |
| 5 | Delete | `DeleteSheet` | none | never (refuses with a notice on the last visible sheet) |
| sep | | | | |
| 6 | Move left | `MoveSheetLeft` | none | never |
| 7 | Move right | `MoveSheetRight` | none | never |
| sep | | | | |
| 8 | Tab color… | `TabColor` | none | never |
| sep | | | | |
| 9 | Hide | `HideSheet` | none | `!can_hide` (last visible sheet), as today |
| 10 | Unhide… | `UnhideSheet` | none | `!can_unhide` (no hidden sheet), as today |

Those two are the only greyed rows in the four menus. `DisabledStates.html` draws them.

### How the menus open and move

The menus open by right click only. There is no menu key or Shift+F10 today and this issue does not add one.
Every command except Clear contents (the `Delete` key) is in the command palette (`Ctrl+Shift+P`): Format cells under
Format with its existing label `Format cells (number format)…`, and the new `Move or copy sheet…` under Insert. Inside an open menu the stock keys apply: Up and Down move over rows that
can be chosen (separators and disabled rows are skipped; the first Down lands on the first row and Down past the
last wraps to it), Enter runs the selected row, Esc closes it.

A menu taller than the window scrolls with the stock vertical scrollbar, and the keyboard selection scrolls into
view. Stock `PopupMenu` scrolls only when `scrollable(true)` is set, and then caps the menu at half the window
height (450 px at most). The cell menu is about 600 px tall, so the implementer sets `scrollable(true)` and
`max_h` to the window height minus 16 px, which is the stock API with a larger cap. A menu that fits is not scrolled.

## Move or Copy dialog

- **Opens from:** the sheet tab menu (`Move or copy…`) and the palette (`Insert` group, `Move or copy sheet…`).
  Action `MoveOrCopySheet`, no shortcut (Excel has none). It acts on the active sheet.
- **Shell:** the same as Unhide: `dialog_panel(&calm, 400.0)` at `top 96 px` over a full-window occluding scrim; a
  click outside, left or right, cancels.
- **Content, top to bottom:** title `Move or Copy` (`text_lg`, semibold, `ink`); `Move selected sheet: {name}`
  (`text_sm`, `muted_text`, one line, ellipsis); `Before sheet:` (`text_sm`, `muted_text`); the list; the
  `Create a copy` checkbox row; the footer with `Cancel` and `OK`. There is no hint line and no `To book:` field.
- **List:** `Role::ListBox`, rows `Role::ListBoxOption` with `aria_selected`, 28 px rows (`ROW_HEIGHT` of Unhide), at
  most 7 rows and no fewer than 3 on a short window (`rows_shown`), overlay scrollbar with a 12 px right gutter.
  Rows are the visible sheets in tab order (hidden and very hidden sheets are not listed, as in Excel), then
  `(move to end)`. When every sheet is hidden, the rows are `sheet_tabs::shown` (the first hidden sheet the tab strip
  shows as active, `notice.all_sheets_hidden`), so the active sheet is always in the list. One row is selected: it has the `secondary_active` fill and a check. Resting frame: 1 px
  **`control_border`** (3.16:1 on `field_bg` in Dark, 3.36:1 in Light), not the hairline Unhide draws. Keyboard focus:
  `keyboard_border` plus `flush_focus`, and a 2 px `inset_focus` line on the selected row.
- **Default selection:** the active sheet, scrolled into view. Double click on a row selects it and presses OK.
- **Create a copy:** the calm `check_row`, unchecked.
- **Footer:** `Cancel` (secondary) left, `OK` (primary) right. `OK` is always enabled because one row is always selected.
- **Mnemonics:** none. Unhide and Goal Seek, the dialogs this one follows, have no Alt letters, and only the CSV
  preview has them. Excel's `T`, `B`, `C` are not added.
- **Move** (copy unchecked): moves the active sheet before the chosen sheet, or to the end. Choosing the sheet's own
  slot, or the slot just after it, closes the dialog with no edit, no undo step and the workbook not dirty. The
  moved sheet stays active.
- **Copy** (checked): one undo step that duplicates the active sheet and places the copy at the chosen slot; the
  copy becomes the active sheet. **The copy is named by the Duplicate command's rule** (the engine's
  `duplicate_sheet`): `{source} ({n})` with the smallest free `n` from 1, names compared without case, and the source
  name cut by characters to keep the whole within 31. `MoveOrCopyStates.html` has the table. The dialog does not
  ask for or preview a name.
- **After OK:** the dialog closes and focus returns to the grid, then the change goes through `edit()`.

## States, one rule each

| State | Rule |
| --- | --- |
| Sheet switch while the dialog is open | The dialog closes with no change, as Tab color and Unhide do: `switch_sheet` clears it with `tab_color` and `unhide` (`view.rs:3235-3236`). |
| The sheet list changes while it is open | Closes with no change and focus returns to the grid: add the dialog to `close_sheet_dialogs_gone_stale`, keyed on `(generation, sheets_version)` as the other two are. |
| `editing_blocked()` is true | The command opens nothing and does nothing, as every `edit()` caller and the sort menu (`Verdict::Quiet`) do today. No new notice: the running job already shows in the status bar. If the block starts while the dialog is open, OK closes the dialog and `edit()` does nothing. |
| Fill Series open or a conditional-format job holding the sheet | The same early return as Tab color and Unhide (`fill_series_is_open() \|\| condfmt_sheet_locked()`). |
| Tab color or Unhide is open and Move or copy is chosen (the palette is live under a dialog), or the other way round | The one chosen last wins and the other closes, as Tab color and Unhide do to each other (`unhide.rs:58` clears `tab_color`, `tab_color.rs:73` clears `unhide`). Sheet dialogs never stack. |
| Another modal dialog is open (Move or Copy itself, Format cells, Row height or Column width, Paste special) and Move or copy is chosen from the palette | Refused: nothing opens and the open dialog keeps its state, with a guard like the one Format cells and Row height use, covering every modal dialog (`format_cells.rs:92-94`, `size_dialog.rs:72-79`). |
| A cell is being edited and Move or copy is chosen from the palette | The edit is committed first, as on the tab right-click. If the commit is refused, the edit stays open and the dialog does not open. |
| Read-only workbook | Choosing `Move or copy…` posts `notice.read_only_refused` (Warning card) and the dialog does not open. No menu row is greyed. Every other command keeps today's refusal. |
| A cell is being edited when a tab is right-clicked | The edit is committed first, as clicking another cell commits it (and as Excel does), then the menu opens. If the commit is refused, the edit stays open and the menu does not open. |
| The engine rejects the move or copy | The dialog is already closed. The failure reaches the user through `edit()` and `notify_edit_error` as the existing card (Error, circled X icon and the word Error, the engine's own message). The workbook and the active sheet stay as they were. |
| A menu taller than the window | Scrolls, see "How the menus open and move". |

## Strings

New keys (English and Spanish, sentence case with a Unicode ellipsis like the other `menu.*` keys; the dialog
title is Title Case like `Paste Special`):

| Key | English | Español |
| --- | --- | --- |
| `menu.format_cells` | `Format cells…` | `Formato de celdas…` |
| `menu.move_or_copy` | `Move or copy…` | `Mover o copiar…` |
| `palette.move_or_copy_sheet` | `Move or copy sheet…` | `Mover o copiar hoja…` |
| `move_copy.title` | `Move or Copy` | `Mover o copiar` |
| `move_copy.selected_sheet` | `Move selected sheet: {name}` | `Mover hoja seleccionada: {name}` |
| `move_copy.before_sheet` | `Before sheet:` | `Antes de la hoja:` |
| `move_copy.move_to_end` | `(move to end)` | `(mover al final)` |
| `move_copy.create_copy` | `Create a copy` | `Crear una copia` |

Reused as they are: every existing `menu.*` key, `button.ok`, `button.cancel`, `notice.read_only_refused`,
`notice.title.warning`, `notice.title.error`. The list's accessible name reuses `move_copy.before_sheet`.
Nothing else is added: no hint, no `To book:` strings.

## Keyboard and accessibility

- **Dialog contexts** (as Unhide): `MoveOrCopyDialog` (Esc cancels; Tab and Shift+Tab cycle the four stops and wrap),
  `MoveOrCopyList` (Up, Down, Home, End, PageUp, PageDown move the one selected row), the checkbox (Space toggles),
  `MoveOrCopyButton` (Enter or Space presses). Enter confirms from the list and the checkbox, and not on a button.
- **Tab order:** 1 list (initial focus), 2 `Create a copy`, 3 `Cancel`, 4 `OK`.
- **Focus** is drawn only for keyboard input (`keyboard_focus`), with the calm rings; a click draws none.
- **Not colour alone:** the selected row has a check as well as the fill; the checkbox has a check mark; the
  notice cards carry an icon and a word (Warning, Error); a greyed row keeps today's stock look (muted text); the
  stock row sets no disabled flag for assistive technology, Open point 3.
- **Motion:** no animation in the menus or the dialog.
- **Palette and keys:** `Format cells…` is `Ctrl+1` (existing; palette label `Format cells (number format)…`). `Move or copy sheet…` is palette only.

## Contrast audit (WCAG 2.2 AA)

Computed from the stock tokens (`default-theme.json` for Dark and Light, `apply_high_contrast` for High Contrast)
and the calm tokens (`calm-style/README.md`).

| Pair | Dark | Light | High Contrast | Needs |
| --- | --- | --- | --- | --- |
| Menu text on `popover` | 18.97:1 | 19.80:1 | 21.00:1 | 4.5 |
| `accent_foreground` on the `accent` row | 14.50:1 | 16.44:1 | 12.63:1 | 4.5 |
| Key hint on `popover` | 7.85:1 | 4.74:1 | 21.00:1 | 4.5 |
| Key hint on the `accent` row | 6.00:1 | **4.35:1** | 12.63:1 | 4.5 |
| Disabled text (Hide, Unhide…) on `popover` | 7.85:1 | 4.74:1 | 21.00:1 (same as enabled) | 4.5 |
| `accent` row fill against `popover` | 1.31:1 | 1.09:1 | 1.66:1 | 3 for a state mark, not met (stock) |
| Dialog `ink` on `dialog_bg` | 18.97:1 | 19.80:1 | 21.00:1 | 4.5 |
| `muted_text` on `dialog_bg` | 7.85:1 | 5.33:1 | 21.00:1 | 4.5 |
| List frame `control_border` on `field_bg` | 3.16:1 | 3.36:1 | 21.00:1 | 3 |
| (Unhide's frame today, `hairline`, on `field_bg`) | 1.16:1 | 1.25:1 | 21.00:1 | not used here |
| Focus ring `focus_border` on `field_bg` | 7.30:1 | 7.69:1 | 19.56:1 | 3 |
| Focus line on the selected row (`secondary_active`) | 6.31:1 | 6.45:1 | 11.77:1 | 3 |
| Primary button `primary_fg` on `primary_bg` | 17.84:1 | 17.58:1 | 19.56:1 | 4.5 |

The stock-menu shortfalls (the Light key hint on a selected row, the fill-only selection, High Contrast disabled
text that equals enabled text) are not introduced here and not fixed here: Open point 3.

## Decisions

1. **Scope is #144 only.** `Format cells…` in three menus, `Move or copy…` and its dialog in one. No new
   disabled row, no restyle of any menu, no reordering. Round 1's reordering of the tab menu, its disabled states
   for read-only, Delete and Move left or right, its High Contrast disabled colour and its 28 px menu rows are gone.
2. **`Move or copy…` goes after `Rename`.** Excel's order is Insert, Delete, Rename, Move or Copy. Zenkai's order
   is Insert sheet, Rename, Duplicate, Delete; the new row follows Rename and no existing row moves relative to another.
3. **Format cells… position.** In the cell menu in its own group after Sort, in the header menus first in the
   size and visibility group, which is where Excel has it.
4. **`To book:` is left out.** The engine moves or copies inside one workbook only, and a greyed field with a
   note would be a new disabled state. If cross-workbook transfer comes, the field comes with it.
5. **No Alt mnemonics and no hint line.** Checked: `unhide.rs` and `goal_seek_dialog.rs` use none; only
   `csv_preview` has Alt letters. Excel's dialog has no hint line.
6. **Read-only refuses at the command, not at OK.** `Format cells…`, Tab color and Rename open and refuse at
   Apply. For this dialog there is nothing a read-only workbook could do in it, so the notice comes when the
   command is chosen (palette or menu).
7. **Resting list frame is `control_border`.** `unhide.rs` uses the hairline today; it is not touched here.
8. **Copy naming and engine rule are the Duplicate command's**, so a user sees one naming rule.
9. **Before sheet lists visible sheets only**, as Excel, so a hidden sheet is never a target.
10. **A no-op move is not an edit**: no dirty flag, no undo step.
11. **The dialog title is Title Case, the menu rows sentence case**, as the existing keys and dialogs do.
12. **`Cancel` left, `OK` right**, as every Zenkai dialog.
13. **A cell being edited is committed when a tab is right-clicked, or when Move or copy is chosen from the
    palette.** If that commit is refused, the edit stays open and the menu or dialog does not open; the commit
    path is the existing one.
14. **Sheet dialogs never stack.** Opening Move or copy closes an open Tab color or Unhide, and they close it, as
    they already do to each other. From the palette it is refused while any other modal dialog is open, as Format
    cells and Row height guard today.
15. **All sheets hidden:** the Before sheet list falls back to `sheet_tabs::shown`.

## Open points

1. **Engine: copy to a chosen slot in one undo step.** `Workbook::duplicate_sheet` (`workbook.rs:3709`) places the
   copy right after the source. `Move or Copy` needs the copy at any slot as one undo step: either
   `duplicate_sheet` then `move_sheet` inside `as_one_undo_step`, or a new `copy_sheet_to` on `Engine`. A frontend
   implementer who finds neither stops and reports. A visible slot in the list also has to be mapped to a position
   in the full sheet order when hidden sheets sit between visible ones.
2. **`editing_blocked()` is quiet today.** The brief asked for "the existing notice"; the code has none for this
   case (`edit()` returns false, the sort menu returns `Verdict::Quiet`). This design keeps it quiet. Confirm, or name a notice.
3. **Stock menu shortcomings, left as they are.** (a) In High Contrast `muted_foreground` is white, so the disabled
   Hide and Unhide… read as enabled, and the stock row sets no disabled flag for assistive technology. (b) The
   selected row is a fill only (1.09 to 1.66:1 against the menu). (c) In Light the key hint on the selected row is
   4.35:1. (d) A disabled row under the pointer can be chosen with Enter; Hide and Unhide refuse themselves with
   `notice.last_visible_sheet` and `notice.no_hidden_sheets`, so it is harmless today. A theme change for menus
   belongs to its own issue; it would go to `docs/IDEAS.md`.
4. **No keyboard way to open the menus** (Shift+F10, menu key). The palette covers every command except Clear contents, which has the Delete key. An IDEAS entry.
5. **Menu scroll cap.** The scroll rule above sets `max_h` larger than the stock default. If the maintainer wants
   the stock cap, the 600 px cell menu scrolls in every window.

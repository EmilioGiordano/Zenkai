# Notes on cells (issue #1115)

**Chosen by the maintainer on 2026-12-31: direction 1, Tarjeta, with its red triangle.** Directions 2 and 3 stay in the
page only as a record.

`Main.html` is one interactive page: no network, Spanish strings, colours from `calm.rs`, `paint.rs` and the
stock theme. The switch above the window changes direction and theme (also `Alt+1` to `Alt+3` and `Alt+T`, which
keep an open note open, and `?dir=2&theme=light`). Other menu rows do nothing.
Not in the page, rules only: ranges, scrolling, frozen panes, hidden rows, read-only workbooks, the palette.

## Three directions
| | Card | Mark, top right corner | For and against |
| --- | --- | --- | --- |
| **1 Tarjeta (recommended)** | Zenkai's popover: `dialog_bg`, `hairline_strong`, radius 8, lift, 6 px from the cell; a thin outline on the cell ties them | 7 px triangle in `danger_text`, the mirror of the green error flag | Excel's place, shape and red, so nothing to learn; no new colour, works in all 15 palettes; clears the digits. Red also means error elsewhere |
| 2 Margen | Joined to the cell by one 3 px violet line, square on that side, no shadow | 3 by 11 px violet bar | Clearest link to its cell. A new colour in every palette; hides the cell's right border; unknown shape |
| 3 Globo | Inverted like a tooltip, under the cell, with a notch | 5 px dot in the text colour | Lightest to read. Strongest block on the sheet, hides the rows below; the dot touches digits and the filter arrow |

No direction has a title bar, buttons, resize handles or an arrow line. Card: 280 px wide at most (250 in 3), text
13 px, grows to 12 lines (228 px), then scrolls.

## The mark
- Painted after the selection border, with 1 px of sheet colour around it, so it reads on any cell fill. It scales
  with the zoom and is cut to the cell.
- Top left stays for the green error flag and the left edge for the agent review stripe; bottom right for the fill
  handle and the filter button. In a 20 px header row triangle 1 cuts the button's empty corner, never its arrow.

## Rules
| Case | Rule |
| --- | --- |
| Menu | Cell menu only, own group between Sort and `Format cells…`. No note: `New note`. Note: `Edit note`, `Delete note`. Excel's exact rows with a note: to be measured in Excel |
| Open to write | Menu or `Shift+F2`: creates or edits the note of the active cell, cursor at the end. Enter is a new line |
| Close | Esc, Tab, or a click elsewhere, which also does its normal work. **Closing always saves; text is never thrown away.** The hint says so because Esc cancels in a cell. Excel's Esc: to be measured in Excel |
| Take it back | `Ctrl+Z` on the grid: create, edit and delete are one undo step each |
| Empty | A new note left empty is not created. A note emptied is deleted, with the status text. Excel: to be measured in Excel |
| Delete | No question; status bar text with `Ctrl+Z`. On a range, every note in it. `Clear all` deletes notes, `Clear contents` and `Clear formats` do not |
| Hover | Shows after 300 ms, hides 150 ms after leaving. Esc hides it. The pointer can rest on the card and the wheel scrolls it; a click on it goes to the cell under it. Never while editing, dragging, scrolling or with a menu open. Excel's delay: to be measured in Excel |
| Place | Right of the cell, else left; moved up to stay 8 px inside the window (3: below, else above). Never over its own cell |
| Keyboard, screen reader | `Shift+F2` is also the way to read. The cell's description carries the note; the editor is named by its cell; Esc returns the focus to the grid. Moving with the arrows opens nothing. Delete is in the palette |
| Hidden row or column | No mark, no card; the note stays with its cell. `Shift+F2` on a hidden active cell: to be measured in Excel |
| Merged cell | The note is of the top left cell; mark and hover use the whole merged area |
| Frozen pane | The card may cross the divider. A cell scrolled under the pane shows no mark. An open editor stays at the edge if its cell scrolls away |
| Read-only workbook | Hover works. `Shift+F2` on a note opens it to read. New, edit and delete give `notice.read_only_refused`; no row is greyed |
| Motion | 90 ms fade in, none with reduced motion |

## Strings
| Key | English | Español |
| --- | --- | --- |
| `menu.new_note` / `menu.edit_note` | `New note` / `Edit note` | `Nueva nota` / `Editar nota` |
| `menu.delete_note` / `menu.show_comment` | `Delete note` / `Show comment` | `Eliminar nota` / `Ver comentario` |
| `palette.edit_note` | `New note or edit note` | `Nueva nota o editar nota` |
| `palette.delete_note` | `Delete the notes of the selected cells` | `Eliminar las notas de las celdas seleccionadas` |
| `note.placeholder` / `note.close_hint` | `Write a note…` / `Esc to save and close` | `Escribe una nota…` / `Esc para guardar y cerrar` |
| `note.editor_label` | `Note of cell {cell}` | `Nota de la celda {cell}` |
| `note.cell_description` / `note.cell_description_by` | `Note: {text}` / `Note by {author}: {text}` | `Nota: {text}` / `Nota de {author}: {text}` |
| `note.deleted.one` | `Deleted the note of {cell}. Ctrl+Z to undo` | `Se eliminó la nota de {cell}. Ctrl+Z para deshacer` |
| `note.deleted.other` | `Deleted {count} notes. Ctrl+Z to undo` | `Se eliminaron {count} notas. Ctrl+Z para deshacer` |
| `note.comment_description` / `note.threaded` | `Comment: {text}` / `Excel 365 comment, read-only` | `Comentario: {text}` / `Comentario de Excel 365, solo lectura` |

## Notes from Excel
- **Author:** when the text starts with the note's own author and a colon, that line is drawn small and grey, not as
  text. It is not editable and is written back as it was. Other notes show no author line.
- **Size and colours:** ignored on screen; every note looks the same. The file keeps them while the note is untouched.
  Today a row or column move already resets size and place (`sheet_notes.rs`). Bold or colour inside the text shows plain.
- **Threaded comments (proposal):** shown with the same mark and card, every author and reply, read-only; the menu has
  only `Show comment`. The placeholder text Excel leaves for old versions is never shown. The file keeps the thread.

## Contrast (computed, WCAG 2.1)
| Pair | Dark | Light | High contrast | Needs |
| --- | --- | --- | --- | --- |
| Text on card, 1 / 2 / 3 | 18.97 / 17.65 / 17.84 | 19.80 / 19.80 / 17.58 | 21 / 21 / 21 | 4.5 |
| Author, hint, placeholder, 1 / 2 / 3 | 7.85 / 7.30 / 6.03 | 5.33 / 5.33 / 8.86 | 21 / 21 / 21 | 4.5 |
| Mark on the sheet, and on any fill (its 1 px edge), 1 / 2 / 3 | 7.16 / 7.27 / 18.97 | 6.47 / 6.40 / 19.80 | 7.57 / 10.73 / 21 | 3 |
| Mark on a selected range, 1 / 2 / 3 | 6.02 / 6.12 / 15.97 | 5.29 / 5.24 / 16.20 | 3.23 / 4.58 / 8.97 | 3 |
| Editor line; outline of the hovered cell | 7.85; 7.85 | 7.69; 7.69 | 19.56; 21 | 3 |

The resting card line (`hairline_strong`, 1.61 dark, 1.66 light) is under 3, as in every calm popover: decoration only.
Not colour alone: note and error differ by corner; the mark is also said in the cell's description.

## Decided with the direction
- Esc, Tab and a click elsewhere save; `Ctrl+Z` takes it back.
- A new note has no author. The author of a note that comes from Excel is shown small and grey.
- Threaded comments of Excel 365 are shown read-only.
- Notes that Excel keeps always visible show on hover only, and the file keeps the flag.
- Before editing a note with bold or coloured text, Zenkai warns that it becomes plain.

## Not drawn, for later
`Show/Hide note`, a list of notes, Notes in Paste special, a click on a card to edit it, replying to comments.

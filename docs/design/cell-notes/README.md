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
| Menu | Cell menu only, own group between Sort and `Format cells…`. No note: `New note`. Note: `Edit note`, `Delete note`. Threaded comment: `Show comment` |
| Open to write | Menu or `Shift+F2`: creates or edits the note of the active cell, cursor at the end. Enter is a new line |
| Close | Esc, Tab, or a click elsewhere, which also does its normal work. **Closing always saves; text is never thrown away.** The hint says so because Esc cancels in a cell. Closed without a change, it writes nothing and the workbook is not marked as modified |
| Take it back | `Ctrl+Z` on the grid: create, edit and delete are one undo step each |
| Signature | Only on a new note: the name with a ✕ that leaves it unsigned, as Backspace at the start does; then `Sign as {name}` takes it back. The height does not change. No name or switch off: no line |
| Empty | A new note left empty is not created. A note emptied is deleted, with the status text. Excel keeps empty notes; Zenkai shows one that a file brings and leaves it in the file |
| Delete | No question; status bar text with `Ctrl+Z`. On a range, every note in it. `Clear all` deletes notes, `Clear contents` and `Clear formats` do not, as in Excel |
| Hover | Shows after 300 ms, hides 150 ms after leaving. Esc hides it. The pointer can rest on the card and the wheel scrolls it; a click on it goes to the cell under it. Never while editing, dragging, scrolling or with a menu open. |
| Place | Right of the cell, else left, else below, else above; kept 8 px inside the grid, which also caps its width and height. Never over its own cell |
| Keyboard, screen reader | `Shift+F2` is also the way to read: on a plain note it opens the editor, and on a threaded comment it opens the card with focus so Up, Down, Page Up, Page Down, Home and End scroll it while the selection stays. The cell's description and the focused comment card carry the note; the editor is named by its cell; Esc or `Shift+F2` returns the focus to the grid. Moving with the arrows opens nothing. Delete is in the palette |
| Hidden row or column | No mark, no card; the note stays with its cell. `Shift+F2` on a hidden active cell does nothing |
| Merged cell | The note is of the top left cell; mark and hover use the whole merged area |
| Frozen pane | The card may cross the divider. A cell scrolled under the pane shows no mark. An open editor stays at the edge if its cell scrolls away |
| Read-only workbook | Hover works. `Shift+F2` on a note or threaded comment opens it to read. New, edit and delete give `notice.read_only_refused`; no row is greyed |
| Motion | 90 ms fade in, none with reduced motion |

## Strings
| Key | English | Español |
| --- | --- | --- |
| `menu.new_note` / `menu.edit_note` | `New note` / `Edit note` | `Nueva nota` / `Editar nota` |
| `note.do_not_sign` / `note.sign_as` | `Do not sign this note` / `Sign as {name}` | `No firmar esta nota` / `Firmar como {name}` |
| `menu.delete_note` / `menu.show_comment` | `Delete note` / `Show comment` | `Eliminar nota` / `Ver comentario` |
| `palette.edit_note` | `New or edit note` | `Crear o editar nota` |
| `palette.delete_note` | `Delete notes of the selected cells` | `Eliminar notas de las celdas seleccionadas` |
| `note.placeholder` / `note.close_hint` | `Write a note…` / `Esc to save and close` | `Escribe una nota…` / `Esc para guardar y cerrar` |
| `note.editor_label` | `Note of cell {cell}` | `Nota de la celda {cell}` |
| `note.cell_description` / `note.cell_description_by` | `Note: {text}` / `Note by {author}: {text}` | `Nota: {text}` / `Nota de {author}: {text}` |
| `note.deleted.one` | `Deleted the note of {cell}. Ctrl+Z to undo` | `Se eliminó la nota de {cell}. Ctrl+Z para deshacer` |
| `note.deleted.other` | `Deleted {count} notes. Ctrl+Z to undo` | `Se eliminaron {count} notas. Ctrl+Z para deshacer` |
| `note.unreadable` | `Zenkai cannot read the notes of this sheet, so it leaves them as they are.` | `Zenkai no puede leer las notas de esta hoja y las deja como están.` |
| `note.cell_gone` | `The cell of this note was deleted. Copy its text to keep it.` | `Se eliminó la celda de esta nota. Copia el texto para conservarlo.` |
| `note.changed_meanwhile` | `An agent changed this note while you were writing. Replace it with yours?` | `Un agente cambió esta nota mientras escribías. ¿Reemplazarla por la tuya?` |
| `note.keep_mine` / `note.keep_theirs` | `Replace` / `Keep theirs and copy mine` | `Reemplazar` / `Conservar la suya y copiar la mía` |
| `note.copy_text` / `note.discard_text` | `Copy the text` / `Discard it` | `Copiar el texto` / `Descartarlo` |
| `note.cut_to_limit` | `A note holds {max} characters; the rest was left out.` | `Una nota admite {max} caracteres; el resto quedó fuera.` |
| `note.threads_kept.one` / `.other` | `1 Excel 365 comment was kept` / `{count} Excel 365 comments were kept` | `Se conservó 1 comentario de Excel 365` / `Se conservaron {count} comentarios de Excel 365` |
| `note.style_title` / `note.style_body` | `This note has styled text` / `If you change it, its text becomes plain.` | `Esta nota tiene texto con formato` / `Si la cambias, el texto quedará sin formato.` |
| `note.style_go_on` | `Edit anyway` | `Editar igualmente` |
| `note.comment_description` / `note.threaded` | `Comment: {text}` / `Excel 365 comment, read-only` | `Comentario: {text}` / `Comentario de Excel 365, solo lectura` |

## An open editor
| Case | Rule |
| --- | --- |
| Any other command | Save, close, quit, an update, another sheet or workbook, the palette and a rest first write the open note, through the same path that commits a cell being typed |
| The workbook is busy | The editor does not open and `notice.still_calculating` shows. If it cannot be written when it closes, the editor stays open with its text, and the switch or the close stops |
| The cell moves | An agent, a sort or inserted rows can move it: the editor follows its cell. If the cell or the sheet is gone, or an agent changed that note, a dialog says so (`note.cell_gone`, `note.changed_meanwhile`). A save, a close, a quit or a switch waits for the answer. Esc goes back to the editor with its text; the focus starts on the button that copies, so no answer loses the text |
| Keys | The editor has its own key context: undo, redo, copy, cut, paste, select all, arrows, Home, End, Enter and Delete act on its text only. `Shift+Tab` closes as Tab. `Shift+F2` and `Ctrl+Enter` close and save. Other shortcuts of the app write the note and then run |
| Composing text (IME) | Esc and Tab belong to the composition first. A click elsewhere ends it and then saves |
| Recovery copy | It has the notes already written, not the text still in the editor, as with a cell being typed |
| Length | 32,767 characters, as in Excel. A longer paste is cut and a notice says so |

## Notes and other commands
| Case | Rule |
| --- | --- |
| Cut, copy, sort | As in Excel: cut moves the note, copy copies it over the one of the target and a cell without a note removes it, sort and Remove Duplicates move it with its row, fill does not copy it. One undo step with the command. Copy does so only in a full paste of cells copied in Zenkai: Paste values, Paste formats and text from another program leave the notes of the target. A threaded comment moves with a cut and a sort, is not copied, and a paste over it keeps it |
| Merge | Only the note of the first cell stays, as in Excel; it is written on the merged area's first cell |
| Protected sheet | As the cells: Zenkai warns that it does not apply the protection, and lets notes be written. Excel refuses; notes follow when the cells do |
| Notes Zenkai cannot read | The sheet has a comments part that was not understood: no marks, and `New note`, `Edit note` and `Delete note` are refused with `note.unreadable`. The file keeps them |
| CSV and TSV | The warning before a save that loses content names the notes |
| Threaded comments | `Shift+F2` and `Show comment` open their card to read from the keyboard (an empty thread shows `note.threaded`). `Delete note` leaves them. A `Delete note` on a range says how many it kept. `Clear all` keeps them too until Excel is measured; deleting their row or sheet removes them |
| Zoom | The card and its text do not change with the zoom, only the mark |

## Notes from Excel
- **Author:** when the text starts with the note's own author and a colon, that line is drawn small and grey, not as
  text. It is not editable and is written back as it was. Other notes show no author line.
- **Size and colours:** ignored on screen; every note looks the same. The file keeps them while the note is untouched.
  Today a row or column move already resets size and place (`sheet_notes.rs`). Bold or colour inside the text shows plain.
- **Threaded comments:** shown with the same mark and card, every author and reply, read-only; the menu has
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
- A new note carries the name in Settings > General > Notes when `Sign my new notes` is on, off by default. Notes that
  exist never change. The drawing is `Signature.html`; signing or unsigning a whole workbook is #1139.
- The author of a note that comes from Excel is shown small and grey.
- Threaded comments of Excel 365 are shown read-only.
- Notes that Excel keeps always visible show on hover only, and the file keeps the flag.
- A note with styled text warns that it becomes plain, at the first change and not when it opens. Cancel keeps the original
  and gives the focus back. The usual style of Excel (the author in bold, one font for the rest) does not count as styled.

## Not drawn, for later
`Show/Hide note`, a list of notes, Notes in Paste special, a click on a card to edit it, replying to comments.

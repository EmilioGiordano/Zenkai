# Format Cells, Font tab (issue #384, part 1 of 2)

Self-contained HTML boards (no scripts, no network), built on the tokens of the Remove Duplicates
boards: dark, light and high contrast, the existing focus ring, notice cards and status bar.

| File | State |
| --- | --- |
| `Main.html`, `Light.html`, `HighContrast.html` | Font tab on open, one board per theme |
| `Spanish.html` | The same board in Spanish, to check string lengths |
| `Edited.html` | Every setting changed, focus on OK, preview updated |
| `FontList.html` | Type-ahead in the Font field |
| `Color.html` | Color card open (flips above the button) |
| `NotInstalled.html` | Font from the file is not installed here |
| `NoFonts.html` | The system gave no font list |
| `InvalidSize.html` | Size is not a number from 1 to 409 |
| `Number.html` | The existing Number tab with the new tab strip |
| `Keyboard.html` | Numbered Tab stops and the key table |
| `Applied.html` | The grid before and after OK |
| `Notices.html` | Notice cards, status bar, and the full string table (English and Spanish) |

Every board lists the strings it shows with their keys and the Spanish next to them.

## Decisions where Excel had to be interpreted

- **Tabs.** The dialog gets a tab strip, `Number` then `Font`; `Border` (part 2) goes after Font,
  as in Excel. Alignment, Fill and Protection are not shown, not even disabled. Width stays 560 px,
  top stays 96 px, and both tabs share a 408 px body so switching never resizes the dialog.
- **Layout.** Excel's: Font, Font style, Size lists with a field above Font and Size; Effects,
  Color and Preview below. Title is `Format Cells: Font` (the Number tab keeps today's title).
- **Bold and italic are the Font style list** (Regular, Italic, Bold, Bold Italic), as in Excel; they
  set the same flags as the toolbar buttons. Preview text is `AaBbCcYyZz`, drawn on the grid
  background, with the drawn size clamped to 36 px.
- **Underline and strikethrough are two checkboxes** under Effects. Excel's Underline is a list
  (Single, Double, accounting variants); the model has one underline flag, so the list would offer
  choices that cannot be stored. Superscript and subscript are not in the task and are left out.
- **Only changed settings are applied.** Fields start from the active cell, and OK writes only what
  the user touched, so a mixed selection is never flattened. This is also how Excel treats a
  field it shows blank. It needs no scan of the selection. The Number tab follows the same rule:
  its code is applied only if it was edited (today OK always rewrites it). OK with nothing
  changed closes without an undo step. A hint line says so for selections of more than one cell.
- **One undo step** for everything changed in one OK, across both tabs.
- **Font names** come from the system font list, read once when the dialog opens and cached for
  the session, never during paint. The list shows names in the UI font; only the preview uses the
  chosen typeface. A name typed by hand that is not in the list is accepted (Excel does), and
  gets the same warning line as a font from the file that is not installed. The saved name is
  never replaced silently.
- **Size** is a field plus the standard list (8 to 72). Valid values are 1 to 409. Invalid input
  keeps the dialog open with a Warning card, and the field shows a warning icon, not only a color.
- **Color** reuses the Tab color palette (theme columns with tints, standard colors) with
  `Automatic` first, which clears the color. A color already in the file and outside the palette is
  shown as `Custom #RRGGBB` and kept unless changed. No `More Colors` in this part.
- **Shortcuts.** Ctrl+1 opens on the tab used last in the session; Ctrl+Shift+F opens on Font (Excel);
  Ctrl+Tab, Ctrl+PageDown and Ctrl+Shift+Tab, Ctrl+PageUp change tab inside the dialog and take
  priority there over next document and next sheet. Enter is OK, Esc is Cancel, as in Excel. Alt
  mnemonics are not used, as in the other Zenkai dialogs.
- **Feedback.** Success is silent (status bar `Ready`). Errors are Warning cards; the stale-sheet
  case reuses `notice.sheet_changed_reopen_format`.

## Out of scope

- The Border tab (weights, colors, presets), part 2.
- Fill tab, Alignment, Protection, fill patterns and gradients, diagonal borders.
- Superscript, subscript, double and accounting underline, `Normal font`, `More Colors`.
- Themed font (`+Body`, `+Headings`) names.

## Open questions

- Engine: `CellStyle` has no font name, and `StyleChange` has no `FontName`; `FontSize` is `u16`, so
  half points (10.5, which Excel allows) cannot be stored. The boards assume both exist.
- Size decimal separator: accept `.` and `,` in the field, shown with the locale's separator?
- English spelling: the toolbar says `Font colour`, Tab color says `color`. These boards use `Color`
  (Excel US); the toolbar string may want the same.
- Ctrl+Shift+F is not in the spec's shortcut table; drop it if it should not ship with this task.

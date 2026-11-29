# Format Cells, Font tab (issue #384, part 1 of 2)

Self-contained HTML boards (no scripts, no network), built on the tokens of the Remove Duplicates
boards: dark, light and high contrast, the existing focus ring, notice cards and status bar.

| File | State |
| --- | --- |
| `Main.html`, `Light.html`, `HighContrast.html` | Font tab on open, one board per theme |
| `Spanish.html` | The same board in Spanish, to check string lengths |
| `Edited.html` | Every setting changed, focus on OK, preview updated |
| `Mixed.html` | Selection whose cells differ: blank fields, dash in Underline |
| `DoubleUnderline.html` | Cell with a double underline from the file, kept |
| `FontList.html` | Type-ahead in the Font field |
| `Color.html` | Colour card open (flips above the button) |
| `NotInstalled.html` | Font from the file is not installed here |
| `NoFonts.html` | The system gave no font list |
| `InvalidSize.html` | Size is not a valid number |
| `Number.html` | The existing Number tab with the new tab strip |
| `Keyboard.html` | Numbered Tab stops and the key table |
| `Palette.html` | Command palette entries |
| `Applied.html` | The grid before and after OK |
| `Notices.html` | Notice cards, status bar, and the full string table (English and Spanish) |

Every board lists the strings it shows with their keys and the Spanish next to them.

## Prerequisite for the implementation

The engine cannot store what this dialog edits yet. Before the dialog, `crates/engine` (and the
vendored `ironcalc_base` where the model lives) must gain:

- a font name on `CellStyle` and a `FontName` variant of `StyleChange`, written to and read from
  the xlsx font record;
- font sizes in half points (`CellStyle.font_size` is already `f32`, `StyleChange::FontSize` is
  `u16`);
- the underline kind (single, double, single accounting, double accounting) kept through load and
  save, so a file's double underline survives OK;
- one summary per font setting (same in the whole selection, or mixed) for a range, read once when
  the dialog opens and capped like the status bar summary.

The boards are the target; this list is not a design defect.

## Decisions where Excel had to be interpreted

- **Tabs.** The dialog gets a tab strip, `Number` then `Font`; `Border` (part 2) goes after Font,
  as in Excel. Alignment, Fill and Protection are not shown, not even disabled. Width stays 560 px,
  top stays 96 px, and both tabs share a 408 px body so switching never resizes the dialog.
- **Layout.** Excel's: Font, Font style, Size lists with a field above Font and Size; Effects,
  Colour and Preview below. Title is `Format Cells: Font` (the Number tab keeps today's title).
- **Bold and italic are the Font style list** (Regular, Italic, Bold, Bold Italic), as in Excel; they
  set the same flags as the toolbar buttons. Preview text is `AaBbCcYyZz`, drawn on the grid
  background, with the drawn size clamped to 36 px.
- **Mixed selections show blank, as in Excel.** A setting that differs across the selection opens
  with an empty Font or Size field, no Font style row checked, a dash in the Underline or
  Strikethrough check, an empty Colour name beside a hatched swatch, and an empty Preview. If the
  selection is too large to summarise, every setting opens blank. **Only settings the user
  touches are applied**; a blank one is untouched. Space on a dash cycles mixed, checked, unchecked,
  mixed, so a touch can be undone. A hint line says so for selections of more than one cell.
- **Every tab applies only what was touched (lead decision).** OK writes the Number tab's code only
  when the user changed it, as Excel applies only the properties edited in Format Cells. Otherwise
  pressing OK after editing only the font would write one number format over the whole selection
  and flatten mixed formats, which loses data (Reliability, priority 1).
- **Underline** is a check under Effects, with the variants of a file preserved. If the cell has a
  double or accounting underline, the check shows checked, the preview draws it, and a line in
  the dialog says it stays unless Underline is changed (`DoubleUnderline`). The first Space
  unchecks it, the next sets single. Offering double or accounting underline as a choice is not
  part of this task. Superscript and subscript are left out.
- **One undo step** for everything changed in one OK.
- **Font names** come from the system font list (`all_font_names` in the pinned GPUI), read once
  when the dialog opens and cached for the session, never during paint. The list shows names in the
  UI font; only the preview uses the chosen typeface. A name typed by hand that is not in the list is
  accepted (Excel does) and gets the same warning line as a font from the file that is not
  installed. The saved name is never replaced silently.
- **Size** is a field plus the standard list (8 to 72). Valid values are 1 to 409 in steps of 0.5.
  Both `.` and `,` are accepted as the decimal separator and the field shows the locale's. Anything
  else keeps the dialog open with a Warning card whose text states the rule, and the field shows a
  warning icon, not only a colour.
- **Colour** reuses the Tab color palette (theme columns with tints, standard colours) with
  `Automatic` first, which clears the colour. Spelling follows the shipped toolbar and palette
  (`Font colour`, `Automatic font colour`), so the new keys say `Colour`, `Theme colours` and
  `Standard colours`; the existing Tab color strings keep their spelling. A colour already in the
  file and outside the palette is shown as `Custom #RRGGBB` and kept unless changed. No
  `More Colours` in this part.
- **Shortcuts.** Ctrl+1 opens on the tab used last in the session. Ctrl+Shift+F opens on Font, as in
  Excel; it is free in the keymap. Ctrl+Tab, Ctrl+PageDown, Ctrl+Shift+Tab and Ctrl+PageUp change
  tab only in the `FormatDialog` key context, so next document and next sheet are unchanged
  elsewhere. Enter is OK, Esc is Cancel, as in Excel. Alt mnemonics are not used, as in the other
  Zenkai dialogs.
- **Palette.** `Format cells: Font…` (`FormatCellsFont`, Ctrl+Shift+F) is added beside the existing
  `Format cells (number format)…`. The tab-switch actions have no entry: the palette cannot open
  over the modal dialog.
- **Feedback.** Success is silent (status bar `Ready`). Errors are Warning cards; the stale-sheet
  case reuses `notice.sheet_changed_reopen_format`. The dialog's hint line shows one message at a
  time, in this order: font not installed, kept underline, mixed or only-changes hint.

## Out of scope

- The Border tab (weights, colours, presets), part 2.
- Fill tab, Alignment, Protection, fill patterns and gradients, diagonal borders.
- Superscript, subscript, choosing double or accounting underline, `Normal font`, `More Colours`.
- Themed font (`+Body`, `+Headings`) names.

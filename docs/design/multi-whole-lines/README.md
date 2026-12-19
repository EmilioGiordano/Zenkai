# Several whole columns or rows (issue #272)

Selecting several whole columns or rows with the mouse (drag across headers, Shift+click, Ctrl+click) and having Copy, Cut, Paste, Delete, Insert, Delete rows or columns, Hide, Column Width, Row Height and AutoFit act on all of them together, as Excel does. Mostly behaviour: the visible changes are the header and grid highlight of several areas, a size tip while dragging a header border, the copy frames around several areas, and the scope line of the size dialog. Everything else reuses what the grid and the dialogs already draw.

## Files

| File | Shows |
| --- | --- |
| `Main.html` | Dark, English. 1 drag across headers B:E. 2 Ctrl+click, B:C plus F. 3 rows by drag. 4 rows by Ctrl+click. 5 resize drag (only C moves live) with the size tip. 6 the result after release (B, C and F all resize). 6b the same for row heights. 7 copy frames around two areas. 8 Column Width on the selection |
| `Light.html`, `HighContrast.html` | The theme-sensitive figures (two areas, rows, tip, copy frames, dialog) in Light and in High Contrast, with contrast ratios |
| `Spanish.html` | Every new string in Spanish, the widest and narrowest tips, the widest scope line and fixed zero notes with the EyeOff icon, Spanish notices, and the key table with both languages |
| `Dialog.html` | Column Width and Row Height over several areas: uniform, widths differ, rows, a column plus a row, five areas hiding, zero over every column |
| `Messages.html` | The warning cards a command can show on several areas or in read-only mode, and a table of which selection shows which |
| `Edge.html` | A hidden column inside a drag, a column plus a row, Shift+click with two areas, and the rules that need no figure |
| `Keyboard.html` | Ctrl+Space then Shift+Right, the dialog's focus order, and every mouse gesture and key with its result |

## Today

What the code does now, found by reading `crates/grid/src/grid.rs`, `crates/grid/src/paint.rs`, `crates/app/src/view.rs`, `view/areas.rs`, `view/multi_area_paths.rs`, `view/size_dialog.rs`, `autofit.rs`, `line_size.rs` and `internal_clip.rs`.

- **Header click.** `on_mouse_down` selects the clicked line and replaces the selection. Shift is read only while the Format Painter is armed; Ctrl is not read at all, on headers or on cells. A plain drag over headers does nothing: `dragging` is set for headers only in painter mode. So B:E can only be reached today by Ctrl+Space then Shift+Right, or by typing B:E in the name box.
- **Selection model.** `Selection { active, corner }` plus `extra_ranges`. Extra areas come only from `select_ranges`, which Ctrl+], Ctrl+[ and the trace commands call. Every other way of selecting (click, arrows, Shift+arrows, Enter, Tab, Ctrl+Space, Shift+Space, a drag) clears them.
- **Painting.** Extra areas already draw the selection fill and border, and their headers highlight (`extra_areas.rs`, one pass per frame). The copy marquee is one `Range`.
- **Ctrl+Space, Shift+Space.** Act on the active area only and move the active cell to the first row or column. Shift+Right or Shift+Left afterwards already grows the selection one whole column.
- **Right-click on a header** keeps the selection only when the header is in the first area (`right_click_selection`); in any other area it replaces the selection.
- **Resize.** `edge_at` finds one border (4 px grip); the drag resizes that one line live and emits `ColumnResized` or `RowResized` for one line; a double-click emits `AutoFitRequested` for one line. There is no size tip and no way to cancel a drag.
- **Commands that act on every area, in one undo step** (tested in `multi_area_paths.rs`): Delete, Clear formats, Clear all, every style command and Format Cells, Ctrl+Enter, Hide and Unhide rows or columns (a union of the lines), AutoFit column width and row height from the palette and the menu (a union of the lines).
- **Commands that refuse two or more areas** with `notice.multiple_selections`, through `single_area`: Copy, Cut, Paste, Paste values, Paste special, Insert and Delete rows or columns, Sort, Remove duplicates, AutoFilter, Text to columns, Fill down, Fill series, arming the Format Painter, and the Row Height and Column Width dialogs.
- **Copy** already builds several blocks with offsets (`InternalClip`, used for rows a filter hides) and pastes them side by side in one undo step. Both Copy and Cut over several areas are currently refused with `notice.multiple_selections` (`multi_area_paths.rs`).
- **Size dialog.** `Lines::of(single_area)`, one span, one prefill. `Lines::union_of` already merges several areas into ordered runs.
- **Status bar** totals read the active area only.

## What the boards show

- **Selection (Main 1 to 4).** A drag from header B to header E gives one area, B:E, active cell B1. Ctrl+click adds areas: B:C and F, active cell F1 (the first cell of the area added last). Headers of every selected line take the selected fill and the accent letter; the grid draws every area with the same tint and 2 px border. Rows work the same on the other axis.
- **Resize (Main 5, 6, 6b).** Dragging the border of C while B, C and F are selected moves only C live on screen with a tip beside the pointer, keeping the dragged border under the pointer as Excel does; on release, B, C and F all take the new width in one edit and one undo step.
- **Copy (Main 7).** One static dashed frame per copied area, over the selection border.
- **Dialog (Main 8, Dialog).** The scope line lists every target; when entering 0 over several runs, a fixed zero note with the EyeOff icon replaces the per-target run list.
- **Messages.** The existing warning cards a refused command shows; no new card.

## Strings

English as shown, Spanish beside it. New keys are marked; the others exist.

| Key | English | Español |
| --- | --- | --- |
| `grid.size_tip.width.one` (new) | Width: {value} (1 pixel) | Ancho: {value} (1 píxel) |
| `grid.size_tip.width.other` (new) | Width: {value} ({count} pixels) | Ancho: {value} ({count} píxeles) |
| `grid.size_tip.height.one` (new) | Height: {value} (1 pixel) | Alto: {value} (1 píxel) |
| `grid.size_tip.height.other` (new) | Height: {value} ({count} pixels) | Alto: {value} ({count} píxeles) |
| `linesize.more` (new) | +{count} more | +{count} más |
| `linesize.column.scope.other`, `.one` | Applies to columns {target} | Se aplica a las columnas {target} |
| `linesize.row.scope.other`, `.one` | Applies to rows {target} | Se aplica a las filas {target} |
| `linesize.column.scope_all`, `linesize.row.scope_all` | Applies to all columns / rows | Se aplica a todas las columnas / filas |
| `linesize.column.differs`, `linesize.row.differs` | Widths differ. / Heights differ. | Los anchos son distintos. / Los altos son distintos. |
| `linesize.column.zero.other` | Hides columns {target}. To see them again, use Unhide columns. | Oculta las columnas {target}. Para verlas otra vez, usa Mostrar columnas. |
| `linesize.row.zero.other` | Hides rows {target}. To see them again, use Unhide rows. | Oculta las filas {target}. Para verlas otra vez, usa Mostrar filas. |
| `linesize.column.zero_many` (new) | Hides the selected columns. To see them again, use Unhide columns. | Oculta las columnas seleccionadas. Para verlas otra vez, usa Mostrar columnas. |
| `linesize.row.zero_many` (new) | Hides the selected rows. To see them again, use Unhide rows. | Oculta las filas seleccionadas. Para verlas otra vez, usa Mostrar filas. |
| `notice.multiple_selections` | This action won't work on multiple selections. | Este comando no se puede usar con selecciones múltiples. |
| `notice.select_rows_or_columns` | Select whole rows or columns to insert or delete. | Selecciona filas o columnas completas para insertar o eliminar. |
| `notice.cannot_hide_everything` | Hiding every row or column is not supported. | No se pueden ocultar todas las filas o columnas. |
| `notice.read_only_refused` | This workbook is read-only. Use Save As to keep a copy you can edit. | Este libro es de solo lectura. Usa Guardar como para conservar una copia que puedas editar. |

`{target}` is the list of merged runs (`Lines::union_of`) in sheet order, joined with a comma and a space: `B:C, F`, `2:3, 6`. More than two runs: the first two, then `+N more` where N counts the remaining runs: `B:C, F, +3 more`. For the zero note (when typing `0` in the size dialog), a single run keeps `linesize.*.zero.one/.other`; two or more runs use the fixed `linesize.*.zero_many` sentence without repeating the run list (the scope line directly above already names the targets), keeping the `EyeOff` icon. The widest multi-area zero note (`linesize.column.zero_many` in Spanish) is 78 characters and fits comfortably inside the two-line 36 px slot beside the 14 px icon + 7 px gap (319 px text width, well inside the 100-character budget in `line_size_text.rs`). The tip value has two decimals with the interface's decimal mark: width in characters (`(pixels - 5) / 7`), height in points (`pixels * 0.75`), as Excel. The `.one` tip keys are kept for catalogue plural completeness, although dragging stops at the existing 8 px / 4 px minimums.

## Keyboard behaviour

Full table in `Keyboard.html`. In short:

- **Ctrl+Space, Shift+Space** (existing) turn each area into the whole columns or rows it touches. **Shift+Right, Shift+Left, Shift+Up, Shift+Down** drop any other areas and extend the active area from the active cell one whole line at a time, as Excel does.
- **Copy, Cut, Paste, Delete, Insert, Delete rows or columns, Hide, Unhide** keep their shortcuts (`Ctrl+C`, `Ctrl+X`, `Ctrl+V`, `Delete`, `Ctrl+Shift+=`, `Ctrl+-`, `Ctrl+9`, `Ctrl+0`, `Ctrl+(`, `Ctrl+)`) and act as the table below says.
- **Column Width, Row Height, AutoFit** have no default shortcut today; they stay in the palette and the header menu. The dialog's Tab order is the field, Cancel, OK; Enter applies, Esc cancels.
- **Adding an area has no key in #272.** Ctrl+click (Cmd+click on macOS) is the mouse gesture; Excel's Shift+F8 Add to Selection mode is out of scope for this issue.

## Decisions

### Selection

1. **Gestures** (Excel's). Click a header: that line alone. Drag across headers: the range from the pressed line to the one under the pointer, live, including when the pointer has moved down or right into the grid. Shift+click: drops any other areas and extends the active area from its active cell to the clicked header. Ctrl+click (Cmd on macOS): adds the line as a new area. Ctrl+drag: adds the dragged range as a new area. A press within the 4 px resize grip of a border is a resize and never a selection.
2. **Active cell and active area.** The area added last holds the active cell, at the first cell of the line (row 1 or column A, as a header click does today). Because that area stays separate in the selection, `Selection { active, corner }` in `crates/grid/src/grid.rs` stays valid (`Range::new(active, corner)` is always that exact area). `selected_areas` keeps returning it first.
3. **Ctrl-added areas stay separate; commands merge runs.** Matching Excel, Ctrl+click and Ctrl+drag always append a new area without merging touching or overlapping areas in the selection. Ctrl+click on a header that is already inside a selected area adds it again as a new area (Excel 2016 behaviour; deselecting with Ctrl+click as in Microsoft 365 is out of scope for #272). Commands that act on lines merge touching and overlapping runs when they run (`Lines::union_of` for Hide, Unhide, Column Width, Row Height, AutoFit and resize drag; sorted merged runs for Insert and Delete lines).
4. **Shift+click and Shift+arrows match Excel.** They drop any other areas and extend only the active area from the active cell (matching Zenkai's `Shift+arrows` today).
5. **Ctrl+Space, Shift+Space with several areas** act on every area, not only the active one (Excel selects the entire columns or rows of the whole selection). The active cell keeps going to row 1 or column A as today (leaving the existing row-1 / column-A behaviour untouched is out of scope for #272).
6. **A column and a row may be selected together** (Ctrl+click a row header after a column header). Allowed, as in Excel; Copy, Cut, Insert, Delete and Hide refuse it, and the size dialogs show `Applies to all columns` / `Applies to all rows`.
7. **Header highlight** is unchanged in Dark, Light and High Contrast; multi-area selection reuses the existing header painting in `paint.rs` / `extra_areas.rs`. Fixing the existing High Contrast selected-header contrast defect (`theme.border` white fill under yellow text) is a separate fix, out of scope for #272.
8. **No hard limit on areas in the selection; existing command limits apply.** Because each Ctrl-added area is a manual user action, the selection imposes no area count cap and `VisibleExtras` scans visible areas in one pass per frame. Commands enforce their existing huge-sheet limits across multiple areas: status bar totals scan up to `MAX_SCANNED = 500,000` cells summed over clipped areas (showing `Selection too large to summarize` above); Copy caps at `MAX_COPY_BLOCKS = 2,000` blocks (`notice.copy_too_many_areas`) and the existing copy cell cap (`notice.selection_too_large_to_copy`); AutoFit scans up to `MAX_AUTOFIT_CELLS = 100,000` cells across the union; styling exempts whole lines from the 1,000,000-cell limit (`Budget::Styled`), whereas `Ctrl+Enter` counts every cell in every area (`Budget::Filled`, `notice.fill_too_many_cells`).
9. **Right-click on a header inside any whole-line area of that axis keeps the whole selection**; outside every whole-line area of that axis it selects that line alone (matching `right_click_selection` in `crates/grid/src/grid.rs`, so right-clicking column header B while row 3 is selected does not treat row 3 as selecting column B). Today only the first area counts.
10. **Status bar totals** (Average, Count, Sum, and the chosen others) cover every area, counting a cell once per area that contains it, as Excel does (for example, Column B + Row 3 counts cell B3 twice). Today they read the active area only.
11. **Modal dialog open, Format Painter armed, and edit mode.** While a Column Width or Row Height dialog is open, clicks, drags, resize drags and double-clicks on headers behind it do not reach the grid (a full-sheet backdrop absorbs pointer events so the selection cannot drift from the dialog's scope line). While Format Painter is armed or locked, clicking or dragging headers ignores Ctrl and paints one range of whole lines, matching Excel (arming Format Painter while several areas are selected stays refused with Card A). Typing into the active cell does not collapse the selection so `Ctrl+Enter` can fill every area; `Enter` and `Tab` commit and cycle inside the active area (`after_commit_move`); clicking a header while editing commits the edit and selects that line.

### Resize

12. **Which lines.** The whole-line areas of the dragged axis, when the dragged line is inside one of them; otherwise only the dragged line, and the selection does not change. A selection of plain cells does not count: Excel resizes one column then. Double-click on the border follows the same rule and autofits the union (`Lines::union_of`) in one undo step.
13. **Dragged line live, all selected lines on release.** As Excel does, only the dragged line resizes live while the button is down, keeping its border directly under the pointer alongside the size tip. On release, the new size applies to every selected whole line of that axis (merged via `Lines::union_of`), through the same code as the size dialogs (`line_size_apply::apply` per run, inside one undo step), so a size above zero shows any hidden line in the set and a set of all lines sets the sheet's own size. A click without movement is still not an edit. Esc does not cancel a drag, as today.
14. **The tip** is new: Zenkai draws none today. It reads `Width: 13.00 (96 pixels)` or `Height: 30.00 (40 pixels)` as Excel does, sits 12 px right and 14 px below the pointer, flips to the other side near the grid's edge, and lives only while the button is down. It uses the popover surface, a 1 px `control_border` and the dialog shadow (none in High Contrast). It is not announced; the size dialog is the accessible way to set a size, and it shows the same numbers.
15. **Minimum size** is the existing one (`MIN_COLUMN_WIDTH = 8` px, `MIN_ROW_HEIGHT = 4` px in `grid.rs`): dragging narrower stops at that minimum; hiding is done with the dialog or Hide.

### Read-only workbook

16. **Selection, status totals and Copy work; edits refuse and revert live drag.** In a read-only workbook, selecting several whole lines, status bar totals and Copy work as usual. Every editing command (Cut, Paste, Delete/Clear, Insert/Delete lines, Hide/Unhide, formatting, Ctrl+Enter, Column Width / Row Height Apply, resize drag, double-click AutoFit and palette/menu AutoFit) refuses with the existing `notice.read_only_refused`. When a resize drag is refused on release, the grid restores the dragged line's visual layout so the sheet never stays visually resized.

### Commands, as Excel does

Kinds of selection: **L1** one area that is several whole lines (B:E). **LN** several areas, all whole columns or all whole rows. **CN** several areas of cells. **MX** a whole column with a whole row, or lines with cells.

| Command | L1 | LN | CN | MX |
| --- | --- | --- | --- | --- |
| Copy | Copies the used part | Copies every area, in sheet order, as one clip (up to 2,000 blocks) | Card A | Card A |
| Cut | Works | Card A | Card A | Card A |
| Paste, Paste values, Paste special | At the active cell; a clip of several areas lands side by side or stacked, without the gaps, and the selection ends on what was pasted | Card A when the target is several areas | Card A | Card A |
| Delete key (clear contents), Clear formats, Clear all | All areas, one undo step | Same | Same | Same |
| Insert rows or columns | As many as the area holds; Whole-lines card if axis mismatches | Before each merged run, last first, one undo step; Whole-lines card if axis mismatches | Card A | Card A |
| Delete rows or columns | The lines; Whole-lines card if axis mismatches | Every merged run, last first, one undo step; Whole-lines card if axis mismatches | Card A | Card A |
| Hide | All areas, one undo step; Hide-all card if every line would hide | Same | The rows or columns each area touches; Hide-all card if every line would hide | Same (a column + a row hides every line on either axis, so Hide-all card) |
| Unhide | The hidden lines inside the areas | Same | Same | Same |
| Column Width, Row Height | Dialog on the union of lines | Same | Same (the columns or rows the areas touch) | Same; a row area touches all columns and a column area touches all rows |
| AutoFit width or height | The union, one undo step (up to 100,000 cells scanned) | Same | Same | Same |
| Sort, Remove duplicates, Text to columns, AutoFilter, Fill down, Fill series, arming Format Painter | As today | Card A | Card A | Card A |
| Format (Ctrl+B, number formats, fill, borders, Format Cells) | All areas, one undo step; whole lines cost no cells against the 1,000,000 limit | Same | Same | Same |
| Ctrl+Enter | Fills every cell in one undo step; counts all cells against the 1,000,000 limit (`notice.fill_too_many_cells`), so whole columns are refused | Same | Same | Same |
| Freeze panes | Active area | Active area | Active area | Active area |

Notes on the table:

- **Copy and Cut over several areas.** Multi-area Copy works only when every area is whole columns or every area is whole rows; every other multi-area Copy (including aligned cell areas) and every multi-area Cut stay refused with Card A (`notice.multiple_selections`). The existing refusal tests in `multi_area_paths.rs` stay unchanged.
- **Paste with several areas as the target** stays refused with Card A.
- **Insert and Delete over LN** merge touching/overlapping runs (`Lines::union_of`) and apply from the last run to the first so earlier indices hold.
  - **Selection after Insert (as Excel):** later areas shift right/down by the total lines inserted before them so the newly inserted blank lines stay selected. For example, inserting before `B:C, F` (widths 2 and 1) leaves **`B:C, H`** selected (active cell on the shifted active area, e.g. `H1`); inserting before rows `2:3, 6` leaves **`2:3, 8`** selected.
  - **Selection after Delete (as Excel and single-area Delete):** each area keeps its address and width (clamped at the sheet edge if needed), with the active cell unchanged — for example, deleting `B:C, F` leaves **`B:C, F`** selected (matching single-area Delete, which leaves `B:C` selected).
- **Unhide** needs the areas to include the hidden lines, as Excel; the existing command is unchanged.

### Copy frames

17. One static dashed frame per copied area, each drawn as a background-coloured line under foreground dashes (`paint.rs`), so it reads over the selection border in every theme. The frames stay until Esc, a new copy or a paste that moves them, as today. `marquee` becomes a list of areas.
18. The clip pastes areas sorted by position (left to right for columns, top to bottom for rows), not in click order, as Excel does.

### Spanish

19. The strings use the catalogue's own terms (`Se aplica a las columnas`, `Ancho`, `Alto`, `píxeles`). `+N más` counts runs, not individual lines. The multi-area zero note uses a fixed sentence (`linesize.*.zero_many`, at most 78 characters) with the `EyeOff` icon, verified alongside the widest million-row scope line on `Spanish.html`.

## Out of scope

- Ctrl+click and Ctrl+drag on **cells** (headers only in #272).
- Keyboard route to add an area: Excel's `Shift+F8` Add to Selection mode and `F8` Extend mode.
- Deselecting one line or area with Ctrl+click (Microsoft 365 behaviour).
- Pasting one value or one block into every area of a multi-area target (stays refused with Card A).
- Keeping the active cell's row or column on `Ctrl+Space` / `Shift+Space` (today's behaviour of moving to row 1 / column A is left untouched).
- Fixing the existing High Contrast selected-header contrast defect (`theme.border` white fill under yellow text, 1.07:1) and the existing Light unselected header text contrast (`#737373` on `#f4f4f5`, 4.32:1) — tracked as separate theme fixes.
- Autoscroll while dragging past the edge of the grid, as for every drag today.
- Esc to cancel a resize drag; clicking a header while typing a formula to insert a column/row reference; the whole-line underline Excel draws under selected headers.
- A name box that shows several areas.

## Review round 2, settled by the maintainer

These rules override any board that says otherwise.

- Copy of several whole-line areas merges overlapping and touching areas first, as `Lines::union_of` does for the other commands, so each line is copied once. A header added twice with Ctrl+click is copied once.
- Enter and Tab drop the other areas and move only inside the active area, as today. Excel cycles through every area; cycling across areas is out of scope for #272.
- No new backdrop behind the Column Width and Row Height dialogs. They stay as today, with only the panel occluded. Header clicks behind them are not part of this design.
- The widest scope line is two million-row runs plus `+N more` and the different-heights note, about 88 characters. It wraps to two or three lines and the dialog grows, so nothing is clipped. The Spanish board shows a shorter case.
- The Column Width value on the Main and Spanish boards follows figure 6, after the drag. Columns still at 64 px show 8.43, as `Dialog.html` figure 1 does.
- The `grid.size_tip.*.one` keys exist only because the catalogue needs both plural forms. Drags stop at 8 px and 4 px, so the singular form is never shown.

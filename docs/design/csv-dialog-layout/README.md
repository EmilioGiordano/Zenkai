# CSV Open dialog layout and resize (issue #490)

The CSV Open dialog (`crates/app/src/csv_preview/`) cuts and overlaps its texts, and cannot be resized. In a Spanish UI the panel label `Formato de datos de la columna` wraps to two lines and its second line is drawn over the `General` option. The cause is not one wrong number: the dialog is built from fixed-height boxes, and any text that needs one more line than its box has either spills over the next block or is cut.

This design removes the cause (no block that holds wrapping text has a fixed height), widens the one column that is too narrow, and lets the dialog be resized with the mouse. Copy, shortcuts, focus order, tokens and the look of every control stay as they are (`docs/design/calm-style/README.md`, `docs/design/wizard-look/`). No string is added or changed.

## Files

| File | Shows |
| --- | --- |
| `Before.html` | Today, Dark, Spanish, with the real fixed sizes: the overlap of the issue, the clamped warning, the cut hints at a 700 px dialog; the list of every fixed size found |
| `Main.html` | After, Dark, English: default size 920 x 734 and enlarged 1240 x 820 (17 sample rows) |
| `Spanish.html` | After, Dark, Spanish, the longest strings: minimum size 760 x 640 (worst case) and default size 920 x 734; table of the widest labels |
| `Large.html` | After, Dark: 1480 x 900 on a file with 26 columns, 21 sample rows, scrollbar |
| `Light.html` | After, Light, Spanish: default and minimum size |
| `HighContrast.html` | After, High Contrast, Spanish: default and minimum size |
| `Resize.html` | Handles with exact hit boxes and a zoom of the corner, cursors, where the dialog stays while it grows, drag formulas, limits per axis, what is kept |
| `Keyboard.html` | Tab order (up to 16 stops), every key and its action, the resize grip being outside the order |
| `Edge.html` | Keep everything as text on, empty file, a very long column name, a window shorter than the minimum (both axes locked) |

All boards are standalone static HTML with inline CSS, tokens from the calm style README, sizes in px at 100% interface scale. Marks on a figure are numbers inside a ring, never colour alone. Text widths in a browser differ by a few percent from the app's font; the sizes of boxes are exact.

## What was found (Before.html)

Every fixed size in the dialog, all in `crates/app/src/csv_preview/` unless noted:

| Block | Today | Why it breaks |
| --- | --- | --- |
| Dialog | `w(920)` with `max_w_full`, `h(734)` (`fit::DIALOG_HEIGHT`), shrunk only by the window | cannot be resized; all content below is sized to this |
| Title | `h(28)`, truncated | a file name is data, so an ellipsis is right (kept) |
| Settings row | `min_h(30)`, wrap; the three groups sit in a nested wrapping row, the summary is a sibling that never shares a line with a wrapped group | at 760 px or in Spanish the summary falls to a third row |
| Keep-all row | `h(30)`, hint `truncate` | the hint is cut at a narrow dialog or a long translation |
| Note | `h(54)`, intro `h(18)` truncate, entries `h(18)` `overflow: hidden`, entries joined by a vertical rule | the second and third entries and the `+N more` Tab stop can be clipped away |
| Preview | `h(48 + 22 x rows + 12)`, rows 4 to 12 (`columns::SAMPLE_ROWS`) | rows depend only on the window, never on a chosen size |
| Panel | `h(90)`; option column `w(200)` with the label `h(18)`, no clip; title `h(36)` `line_clamp(2)`; reason `h(36)` `line_clamp(2)` | Spanish label is about 215 px, wraps, overflows its 18 px box over `General` (the bug). With both warnings the reason needs three lines and the clamp cuts the call to action `Elige Texto para conservar...` |
| Footer | `h(34)`, hint `truncate` | the shortcut list is cut at a narrow dialog |

The English label `Column data format` fits 200 px, so only Spanish showed it.

## The layout after

Rule for the implementer: **a box that holds text which can wrap has a minimum height and grows; a fixed height is allowed only on one-line data (cells, headers, buttons, choice buttons).** The only block that is allowed to be cut is user data: the file name in the title, a cell, and a column name cut at 20 characters in the note (as today).

| Block | After |
| --- | --- |
| Dialog | width and height are state, default 920 x 734, minimum 760 x 640, maximum the window less its margins (see Resize). Shell padding 16 px, block gap 12 px, border 1 px: unchanged |
| Title | one line, `min-height 28`, ellipsis (unchanged) |
| Settings | one wrapping row of four siblings: the Separator group, the Decimal group, the Dates group and the summary. Each group is atomic (label and its buttons never split) and the summary has `margin-left: auto`, so it sits at the right end of the last line. `min-height 30`, row gap 8 px, column gap 12 px |
| Keep everything as text | `min-height 30`; the checkbox row stays 30 px and centred; the hint is beside it, may wrap to any number of lines, its first line aligned to the checkbox label (6 px top padding) |
| Note | `min-height 54`; the intro wraps; the entries are a wrapping row with a 16 px gap and no vertical rules (a rule would be left dangling at the start of a wrapped line); each entry is still underlined, weight 500, ink, and a Tab stop. A note that is a plain sentence draws no entries row at all (today `render_note` draws an empty 18 px row), so a wrapped sentence has no blank line under it |
| Preview | the only flexible block: it takes the free height. Rows shown = `floor((free height - (58 x scale + 2)) / (22 x scale))`, clamped to 4..=40 (see Decisions). In `table.rs` the header (48), the row (22) and the scrollbar row (10) scale with the interface scale and the 1 px frame (2 px in all) does not, hence the formula. The leftover below one row stays as empty space under the panel. An empty file's frame has the same height and shows `Nothing to show.` centred in it. Width = dialog width; the strip is a virtual list as today, so more columns are laid out only when the dialog is wider |
| Panel | `min-height 90`, grows. Option column `w(240)`, fixed, `flex: none`: label (no fixed height, `line_height` 18, wraps in flow if a language ever needs it), then the two radios, 24 px rows. Text column: title (weight 600, wraps at any character, no clamp), then the reason with its icon (no clamp, no fixed height) |
| Footer | `min-height 34`; the hint is 12 px / 16 px, wraps to two lines (32 px) inside the 34 px, more lines grow the footer; the two buttons keep `min-width 80` and never shrink |

### Text size

The dialog container sets `text_sm` (14 px at 100%, a rem size, so it follows the interface scale). Today only `render_settings` does; the keep-all row, the note and the panel inherit GPUI's default of 1 rem = 16 px, which is wider than every budget in these boards. After: `text_sm` on the dialog container, and an explicit `line_height(rem_px(18.0))` on every text box that wraps (panel label, panel title, reason, keep-all hint, note intro and entries), so a box is as tall as its lines times 18 px. The children that set their own size keep it: the title `text_lg` (18 px on a 28 px line), the footer hint (12 px on a 16 px line), the second line of a column header (12 px) and the buttons. No budget here needs 16 px. If a child ever inherited 16 px, `Formato de datos de la columna` (about 235 to 260 px) would not fit its 240 px column on one line and the keep-all hint would wrap even at 920 px, which is why the size is set on the container and not left to inheritance.

### Free height is measured

`fit::fit` is a static function of the window height, so it cannot know how many lines a text takes. The free height of the preview and `section_scrolls` come from the layout instead: the bounds of `section_scroll` (the viewport of the middle part) and of the four blocks around the preview (settings, keep-all, note, panel), plus four 12 px gaps, as the previous frame laid them out. Free height = viewport height less those blocks and gaps. `section_scrolls` is true when the content at four rows is taller than the viewport. `h_virtual_list` needs the row count before it lays out, so the count follows the measurement by one frame; it cannot loop, because the row count changes only the preview's own height and no other block's height depends on it.

Heights at 100% scale, Spanish worst case at the minimum width 760 (Spanish.html): settings 68 (two rows), keep-all 42 (hint on two lines), note 90, preview 148 (4 rows), panel 108 (4 lines), gaps 48: 504 px, in the 520 px the 640 px dialog leaves for the middle part. So at the minimum size the longest strings we ship fit without scrolling. At a higher interface scale, in a window shorter than the dialog, or in a language longer than Spanish, the middle part scrolls exactly as it does today (`section_scroll`, Up and Down, reveal on focus).

At the default size the layout is the one of today for the same content: Spanish with the longest warning is 68 + 30 + 54 + 324 + 90 + 48 = 614 px in the 614 px the 734 px dialog leaves (`DIALOG_HEIGHT` was derived from exactly this case), 12 rows. Content that needs less height shows more rows instead of empty space: English with a one-line settings row has a free height of 362 px and shows 13.

## Resize

Details, exact hit boxes and diagrams in `Resize.html`.

- **Handles:** left and right edges, bottom edge, both bottom corners. The side bands are 8 px wide (4 px inside the border, 4 outside) and run from the top edge of the dialog down to the top of the corner boxes. The bottom band is 8 px high between the corner boxes. Each bottom corner is one box of 20 x 20 px, 16 px inside and 4 px outside; the bottom-right box covers the visible grip entirely. No handle on the top edge or the top corners: the top stays where it is. The cursor changes to the platform resize cursor of that direction; no highlight is drawn on the band.
- **Visible cue:** a grip of three diagonal strokes, 12 x 12 px, 4 px in from the bottom-right corner (inside the corner box, which is its hit box), in the control border colour (`#656565` 3.40:1 Dark, `#8c8c8c` 3.36:1 Light, `#ffffff` 21.00:1 High Contrast). It is clear of the Open button (the shell padding is 16 px). Not a Tab stop, `aria-hidden`. It is hidden only when both axes are locked (see Limits).
- **Anchoring:** the dialog stays horizontally centred and 48 px from the top (24 px in a window under 768 px tall), as today. Dragging a side edge moves both sides, so the edge under the pointer stays under the pointer; dragging the bottom changes only the height.
- **Drag math:** relative to the press, so nothing jumps whichever pixel of the hit box was grabbed. With `(x0, y0)` the pointer at the press and `(w0, h0)` the size on screen at the press: right edge `w = clamp(w0 + 2 (x - x0))`, left edge `w = clamp(w0 - 2 (x - x0))`, bottom edge `h = clamp(h0 + (y - y0))`. The bottom-right corner applies the right-edge and bottom-edge rules, the bottom-left corner the left-edge and bottom-edge rules. The formula keeps no state, so after the pointer passes a limit and comes back, the size changes again only where the pointer crosses the limit position.
- **Limits, per axis:** width minimum 760 px, maximum the window width less 24 px on each side; height minimum 640 px, maximum the window height less the top margin less 24 px. All four are multiplied by the interface scale first. An axis is free when its minimum is smaller than its maximum. An axis whose minimum does not fit the window is locked: the dialog takes the window size on that axis, the handles of that axis do nothing and show no resize cursor. A corner box with one axis locked resizes the free axis only and shows that axis's cursor. The grip is hidden only when both axes are locked, for example in a window under 808 x 688 (Edge.html, figure 4); a window of 1600 x 900 at 150% leaves the width free (minimum 1140, maximum 1552) and locks the height (minimum 960, maximum 828), so the grip stays (Resize.html, diagram 3).
- **Kept size:** the chosen size is stored in logical px (not multiplied by the scale) for as long as the dialog is open, a separator change that reads the file again included. Every layout draws the stored size times the scale, clamped to the window; the clamp never overwrites the stored size, so a window that grows back gives the chosen size back. A change of interface scale drops the stored size and the dialog returns to the default size at the new scale. Not kept across opens or sessions, no setting.
- **Live:** the dialog is laid out at the new size each frame (the preview shows more or fewer rows and columns, text re-wraps); no ghost outline. Release outside the window ends the drag.
- **Press:** a mouse press on a handle shows no ring (`InputMode::Pointer`). If keyboard focus is outside the `CsvPreview` key context when the handle is pressed (the dialog has no scrim, so it can be), the dialog takes focus (`self.focus`) so that Esc reaches it; focus already inside, on a control, stays where it is.
- **Esc during a drag** cancels the drag and restores the size at the press; the dialog stays open. Esc with no drag cancels the import as today.

## Keyboard

Unchanged. Tab order (at most 16 stops, 4 + 2 + 2 + 1 + 3 + 1 + 1 + 2, as `tab_stops` counts them; 15 in the figure of `Keyboard.html`, which has two note entries): four separators, two decimal marks, two date orders, Keep everything as text, up to three note entries, the column strip (one stop), the format radios (one stop), Cancel, Open. Decimal, dates and radios are skipped while Keep everything as text is on. Keys: Left and Right (column), Home and End, Page Up and Page Down (a page is the number of columns that fit, now following the width), Up and Down (scroll the middle part when it scrolls), Space (switch Text and General), Enter (Open, when no control is focused), Esc (cancel), Alt+G, Alt+T, Alt+K (not on macOS). **Resize has no key, no action and no shortcut**: it is pointer only, like in Windows and macOS windows, and Excel's wizard has no resize at all. See Decisions.

Focus is always visible: the dialog's existing keyboard rings are untouched. A mouse press on a handle shows no ring (`InputMode::Pointer`) and moves focus only when it is outside the dialog (see Resize, Press).

## Strings

No string is added, removed or changed. The ones the layout has to hold (from `crates/i18n/locales/`):

| Key | English | Spanish |
| --- | --- | --- |
| `csv.title` | Open {name} | Abrir {name} |
| `csv.separator` | Separator | Separador |
| `csv.delimiter.*` | comma, semicolon, tab, pipe | coma, punto y coma, tabulación, barra vertical |
| `csv.decimal` | Decimal | Decimal |
| `csv.dates` | Dates | Fechas |
| `csv.date_day_first`, `csv.date_month_first` | d/m/y, m/d/y | d/m/a, m/d/a |
| `csv.summary` | {encoding}, {rows}, {columns} | {encoding}, {rows}, {columns} |
| `csv.keep_all` | Keep everything as text | Mantener todo como texto |
| `csv.mnemonic.keep_all` | K | K (not in the Spanish label, so Windows and Linux draw `(K)` after it) |
| `csv.keep_all.hint` | Every value opens exactly as written, like Do not detect data types in Excel. | Cada valor se abre exactamente como está escrito, como No detectar tipos de datos en Excel. |
| `csv.keep_all.hint_on` | Every value opens exactly as written. Decimal and Dates are not used. | Cada valor se abre exactamente como está escrito. Decimal y Fechas no se usan. |
| `csv.note.intro` | These columns were set to Text so their values stay exactly as written: | Estas columnas se pusieron como Texto para que sus valores queden exactamente como están escritos: |
| `csv.note.entry` | {letter} {name} ({reason}) | {letter} {name} ({reason}) |
| `csv.note.reason_zero`, `reason_long` | starts with 0, more than 15 digits | empieza con 0, más de 15 dígitos |
| `csv.note.now_general` | {reason}, now General | {reason}, ahora General |
| `csv.note.more` | +{number} more | +{number} más |
| `csv.note.none` | No column needed Text: none has values that start with 0 or have more than 15 digits. | Ninguna columna necesitó Texto: ninguna tiene valores que empiecen con 0 o tengan más de 15 dígitos. |
| `csv.note.empty` | This file is empty, so there are no columns to set. | Este archivo está vacío, así que no hay columnas para ajustar. |
| `csv.note.keep_all` | Every column opens as text. The format of each column, Decimal and Dates are not used. | Todas las columnas se abren como texto. El formato de cada columna, Decimal y Fechas no se usan. |
| `csv.auto` | auto | auto |
| `csv.nothing` | Nothing to show. | No hay nada que mostrar. |
| `csv.format.group` | Column data format | Formato de datos de la columna |
| `csv.format.general`, `csv.format.text` | General, Text | General, Texto |
| `csv.panel.title`, `title_unnamed`, `none` | Column {letter}: {name}, Column {letter}, No column | Columna {letter}: {name}, Columna {letter}, Sin columna |
| `csv.reason.auto` | Set to Text automatically because {reasons}. | Se puso como Texto automáticamente porque {reasons}. |
| `csv.reason.auto_zero` | values start with 0, for example {example} (row {row}) | hay valores que empiezan con 0, por ejemplo {example} (fila {row}) |
| `csv.reason.auto_long` | values have more than 15 digits, for example {example} (row {row}) | hay valores de más de 15 dígitos, por ejemplo {example} (fila {row}) |
| `csv.reason.and` | {first}, and {second} | {first}, y {second} |
| `csv.reason.text_chosen` | Every value in this column stays exactly as written. Numbers in it will not add up, sort or filter as numbers. | Todos los valores de esta columna quedan exactamente como están escritos. Los números no se sumarán, ordenarán ni filtrarán como números. |
| `csv.reason.general` | Numbers, dates and percentages are converted when the file opens, as Excel does. | Los números, fechas y porcentajes se convierten al abrir el archivo, como hace Excel. |
| `csv.reason.keep_all` | Keep everything as text is on, so this column opens exactly as written. Clear it to choose a format for each column. | Mantener todo como texto está activado, así que esta columna se abre exactamente como está escrita. Desactívalo para elegir un formato por columna. |
| `csv.reason.empty` | Open the file to get an empty workbook, or cancel. | Abre el archivo para obtener un libro vacío, o cancela. |
| `csv.warning` | Warning: {what} Choose Text to keep the values exactly as written. | Aviso: {what} Elige Texto para conservar los valores exactamente como están escritos. |
| `csv.warning.zero` | General turns {example} into {converted} and drops every leading zero. | General convierte {example} en {converted} y quita todos los ceros iniciales. |
| `csv.warning.long` | General rounds {example} to 15 digits. | General redondea {example} a 15 dígitos. |
| `csv.hint` | Left and Right: choose a column. Space: switch Text and General. Enter: Open. Esc: Cancel. | Izquierda y Derecha: elegir columna. Espacio: cambiar entre Texto y General. Enter: Abrir. Esc: Cancelar. |
| `csv.hint.keep_all` | Left and Right: choose a column. Enter: Open. Esc: Cancel. | Izquierda y Derecha: elegir columna. Enter: Abrir. Esc: Cancelar. |
| `csv.hint.empty` | Enter: Open. Esc: Cancel. | Enter: Abrir. Esc: Cancelar. |
| `button.cancel`, `csv.import` | Cancel, Open | Cancelar, Abrir |

Widest strings and where they fit, at the 14 px the dialog sets (see Text size): `Formato de datos de la columna` is about 215 px and the option column is 240 px; `Mantener todo como texto (K)` is about 195 px, no wrap, with its hint wrapping beside it; the longest warning (both risks) is about 200 characters: 3 lines at 920 px, 4 at 760 px.

## Accessibility

- Contrast: nothing new. The grip is a non-text control boundary at 3.40:1 (Dark), 3.36:1 (Light), 21.00:1 (High Contrast), over the 3:1 minimum. Body and muted text keep the calm style ratios (`ink` 18.97:1 Dark, `muted_text` 7.85:1 Dark and 5.33:1 Light on `dialog_bg`).
- Not by colour alone: the grip is a shape; the warning is the icon plus the word `Aviso:` or `Warning:`; the chosen delimiter has a check mark; the selected column has a 2 px ink outline and a bold letter; a disabled group is dimmed and the note and the panel say why.
- Screen readers: the dialog's existing roles and names are untouched; the grip and the edge bands are not exposed. The size is not announced.
- Motion: nothing animates; resizing is direct manipulation with no easing, so reduce-motion needs no special case.

## Decisions

Each place where Excel or the existing code did not settle it.

1. **Resize, against Excel.** Excel's Text Import Wizard (the legacy wizard; opening a .csv directly in Excel shows no dialog at all) is a fixed-size dialog, and so is Zenkai's today. This issue asks for resizing, so Zenkai differs on purpose. I did not verify whether Excel's newer Power Query "From Text/CSV" preview dialog is resizable (my recollection is that it is); flagged for the maintainer.
2. **Size is not remembered across opens.** The wizard of Excel is the same size every time, a stored size can open larger than a smaller screen on the next run, and a setting is one more thing to keep. Every open starts at 920 x 734 (limited by the window); the chosen size is kept only while the dialog is open.
3. **No keyboard resize, no action, no shortcut.** Excel has none. Resizing is window chrome, not an app command in the sense of `AGENTS.md` ("every app command is an action with a shortcut"): nothing the user can do in the dialog depends on its size, because the whole content is reachable from the keyboard at every size (the middle part scrolls and follows focus). Flagged because the rule reads strictly.
4. **Centred, top fixed, side edges mirror.** The dialog is centred today, so a side drag changes both sides; this keeps the edge under the pointer. The top stays at 48 px (24 px in a short window) as today; no top handles.
5. **Minimum 760 x 640.** Smallest size at which the longest Spanish content (Spanish.html, worst case) fits with no scrolling and the preview still has four rows. It needs a window of at least 808 x 688 (24 px margins). On an axis where the window is smaller, the window wins and the middle part scrolls as today, and only that axis is locked (decision 18).
6. **Maximum: the window less its margins, no hard cap.** Text wraps and the preview is virtualised, so a bigger dialog costs nothing more per frame than a bigger set of visible cells.
7. **Default stays 920 x 734.** So no block moves for a user who does not resize, and `DIALOG_HEIGHT` keeps its meaning (Spanish, two settings rows, 12 rows, 3-line warning). The one visible change: with the cap at 40 rows, content that needs less height shows more rows (13 in English with a one-line settings row) instead of leaving the height empty.
8. **Option column 240 px (was 200).** The label fits on one line in Spanish. It is also allowed to wrap in flow, so a longer language never overlaps; the fix does not rely on the width alone.
9. **Panel text has no clamp.** The warning tells the user what to do to avoid losing data (leading zeros, more than 15 digits); cutting it is the worst place to cut (priority 1, reliability). The panel grows; a one-line change of the selected column can therefore change the panel height by a line, and the preview gives it back (one row is 22 px and a line 18 px, so a line costs a row only when the leftover is smaller). The panel keeps its 90 px minimum, which holds three lines.
10. **More sample rows when the dialog is taller, up to 40.** "The preview grows" means more rows as well as more columns. Today `columns::SAMPLE_ROWS` is 12, used both to size the columns and to cap the rows. The implementer splits it: the widths of the columns keep coming from the first 12 rows (so a column never changes width when the dialog is resized), the rows kept for display go up to 40. The risk scan (`find_at_risk`) already reads every row and is unchanged. If 40 rows of sample are not wanted, the alternative is to keep 12 and leave the extra height empty (flagged below).
11. **Settings row is one flat wrapping row.** The summary (`UTF-8, 1.203 filas, 5 columnas`) joins the last line of the groups instead of dropping to a row of its own in Spanish. This changes the look of `docs/design/wizard-look/CsvImport.html`, which put it on its own line in Spanish at 900 px.
12. **Note entries lose their vertical rules.** With wrapping, a rule would sit at the start of a line. A 16 px gap and the underline separate them.
13. **Footer hint is 12 px / 16 px line height** (was 18 px) so two lines fit the 34 px footer; three lines grow the footer.
14. **File name in the title stays truncated at the end.** It is user data; an ellipsis in the middle (so the extension stays visible) is a better idea but a separate change.
15. **Esc during a drag cancels only the drag**, as in Windows window resizing, so a stray Esc never closes the dialog and loses the choices made (a column set to Text). It needs the existing `CancelCsvImport` handler to look at the drag state first; no new key. Because the dialog has no scrim, focus can be outside it when a handle is pressed; the press then focuses the dialog (without a ring) so Esc has a target.
16. **Sizes are not measured in the mockups.** Browser fonts differ from the app's by a few percent. The implementer should add one layout test: at 100% and 150% scale, in Spanish and English, no child of the panel, the note, the keep-all row, the settings row and the footer has bounds that intersect a sibling's, and the Spanish `csv.format.group` label fits its column on one line at 100%. Property test the same invariant over the longest warning at widths from 760 to 1600, and the row count `clamp(floor((free - (58 s + 2)) / (22 s)), 4, 40)` at scales 1.0 and 1.5.
17. **Text size is set on the dialog container.** `text_sm` (14 px) on the container and an 18 px line height on every wrapping text box, instead of relying on GPUI's 16 px default for the blocks that do not set one. Every width and height budget in these boards is for 14 px. The title (18 px), the footer hint (12 px on a 16 px line), a column header's second line (12 px) and the buttons keep their own sizes; none needs 16 px.
18. **Locks are per axis.** A window can leave the width free and lock the height (1600 x 900 at 150%), so each axis decides on its own whether its handles show a cursor and act. The grip hides only when both are locked; a corner with one free axis resizes that axis only.
19. **The chosen size is stored in logical px and clamped on every layout.** Not overwritten by the clamp, so a larger window gives the chosen size back; an interface scale change resets it to the default, because a size chosen at one scale says nothing about what the user wants at another.
20. **Rows come from the measured free height.** `fit::fit` (a function of the window height) cannot know how many lines the wrapping blocks take; the free height and `section_scrolls` are derived from the measured bounds of `section_scroll` and the blocks around the preview, and the formula is in scaled units because `table.rs` scales the header, the rows and the scrollbar row but not the 1 px frame.
21. **One exact hit box per bottom corner.** 20 x 20 px, 16 inside and 4 outside, covering the grip; side bands from the top edge to the corner boxes, so there is no dead gap and no overlap between handles.
22. **A plain-sentence note draws no entries row.** `render_note` draws an empty 18 px row for `Note::Sentence` today; it is omitted so wrapped sentences have no phantom padding.

## Open points for the maintainer

- **Remember the size?** Recommended no (Decision 2). If yes: store it in `settings.json` (a new field to parse and fuzz) and clamp it on every open.
- **Sample cap 40 rows or keep 12?** Recommended 40 (Decision 10); it changes `crates/app/src/csv_preview/columns.rs`, not the engine or the CSV reader.
- **Excel Power Query "From Text/CSV" resizing**: not verified (Decision 1).
- **Strict reading of "every command is an action"** for resize (Decision 3).
- **Minimum 760 x 640 needs a 808 x 688 window** for the full content; below that the middle scrolls as today.
- **The 4 px of each band outside the border** need the dialog not to clip its children and GPUI to hit-test them. If it does not, the bands move to 8 px inside the border and nothing else changes.
- **English default shows 13 rows**, one more than today, when the settings row fits on one line (Decision 7). If the maintainer wants the default to look identical, the alternative is to cap the default size at 12 rows and let only a resized dialog show more.

## Review round 2

Every finding of the strict UX review was checked against the code first; all of them were right.

1. Text size: confirmed (`render_settings` alone calls `text_sm`; the panel label has no line height). Fixed in Text size and Decision 17.
2. Boards: marks now sit outside the dialog on a `.sec` that no longer clips (Spanish, Main), on the panel corner (Before, Main), inside the header (Keyboard 12); Resize diagram 2 draws the ghost above the new outline at true scale and the text wraps; Keyboard `nx` is under the corner; Edge scrollbar is in the right padding.
3. Drag math and hit boxes: relative to the press; one 20 x 20 px corner box covering the grip; side bands from the top edge; Diagram 1 and its zoom match the table (Resize, Decision 21).
4. Row formula in scaled units from the measured free height (Text size, Free height is measured, Decision 20).
5. Per-axis limits, grip rule, kept size across window and scale changes, empty preview at the same height (Resize, Decisions 18 and 19, Edge.html figure 2).
6. Missing table rows added, thumbs removed where the columns fit (98% where they do not), `5 columnas`, Large stage padding 40 px.
7. 16 stops, the long-name claim (2 to 4 rows, down to the minimum), focus on a handle press, the entries row omitted for a sentence note (Decision 22).

## Out of scope

- Remembering the size across opens or sessions.
- Resizing by keyboard, a maximize or restore button, double-click on the title, moving the dialog by its title.
- Resizing other dialogs (Text to Columns, Fill Series and the rest stay fixed).
- Resizing the panel split, the strip's column widths, or a preview of more than 40 rows or of the whole file.
- A middle ellipsis for the file name, new strings, new settings, a different default size.
- Changing what the import does (Text and General, Keep everything as text, detection of leading zeros and long numbers).

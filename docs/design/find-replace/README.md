# Find and Replace: Design (issue #146), round 2

Excel's Find and Replace options on Zenkai's existing **docked find bar**: **Options >>** (Within, Search, Look in, Match case, Match entire cell contents), **Replace with:** with **Replace** and **Replace All**, and **Find All** with a results list docked under the bar.

Static HTML boards (inline CSS, no scripts, no external assets) in the calm dialog tokens of `docs/design/calm-style/README.md` (`#a3a3a3` Dark, `#535353` Light, `#ffff00` High Contrast focus). The bar sits where today's `render_find` sits (`crates/app/src/view.rs`): between the formula bar and the grid. Round 1's floating dialog is gone; what still fitted (option set, Replace two-phase rule, Look in rule, messages, busy rule, results columns) is kept.

## Boards

| File | States shown |
| --- | --- |
| `Main.html` | Dark: Find just opened, after Enter (`1 of 3`), Replace mode, and today's 36 px bar for comparison. |
| `Options.html` | Dark: Look in list open, Replace mode with Look in locked and a checkbox focused, collapsed with non-default options (no summary), 760 px narrow window. |
| `FindAll.html` | Dark: results list docked and focused, 142 matches scrolled, 100,000+ cap, short window (list shrinks), window too short (list hidden). |
| `ReplaceOne.html` | Dark: Replace before, first click (select only), second click (replace, advance), invalid formula (notice, skip to next). |
| `Messages.html` | Dark: nothing found (both variants), nothing to replace, Replace All done (plural, singular, with skipped cells), too many cells, focus after a job. |
| `WorkbookScope.html` | Dark: Within Workbook crossing sheets on Find Next, Find All across three sheets. |
| `ReadOnly.html` | Dark: read-only workbook in Replace mode. |
| `Busy.html` | Dark: Find All running, Replace All running, reduce motion, cancelled, Replace All cancelled. |
| `Light.html`, `HighContrast.html` | Replace mode with options and the focused list; focus rings per control type; messages, busy, read-only. High Contrast: boxed Options group, yellow ring on the list, `#333333` selected row, `#a0a0a0` disabled. |
| `Spanish.html` | Dark, Spanish: widest layout, messages, read-only, busy, accessible names. |
| `Keyboard.html` | Dark: numbered Tab stops, focus on each kind of stop, shortcuts, Esc and focus rules, roles and names. |

## Layout

- The bar is a column of rows, full width of the workbook pane, `dialog_bg`, `1 px hairline_strong` bottom rule. It is docked and pushes the grid down. **Deliberate difference from Excel's floating dialog: Zenkai's bar is docked and never covers a match.**
- Rows: `Find what:` field with the `Options >>` toggle at its right; `Replace with:` field (Replace mode only); the options row (when expanded); the button row. Heights: 87 px Find, 125 px Replace, +39 px options (+26 px with the Replace-mode Look in note). Today's bar is 36 px.
- Button row: the message on the left, then `Replace All`, `Replace` (Replace mode), `Find All`, `Find Next` (primary), `Close`. This is the left-to-right order of Excel's Find and Replace buttons as remembered (Replace All, Replace, Find All, Find Next, Close), not verified. While a job shows as busy, `Cancel` takes the place of `Close`.
- Results list: docked under the bar, columns `Book`, `Sheet`, `Name`, `Cell`, `Value`, `Formula`, header 26 px and rows 24 px. Height = its content, at most 8 rows (218 px), then it scrolls inside. Only visible rows are drawn. No sorting, no header actions.
- Short windows: the list takes the smaller of its content, 218 px, and what is left after the bar while the grid keeps at least 5 rows (118 px). Minimum 74 px (header and 2 rows). If even that would leave the grid under 5 rows the list is not shown; the message still gives the count and Find Next still works.
- The grid scrolls the active cell into view whenever the bar's height changes (Replace mode, Options, results list).
- Narrow windows: the options row wraps (each label stays with its control); below about 900 px the message takes its own line above the buttons. No horizontal scrolling.
- The message row always exists (no layout shift) and is a status region; warnings and errors carry an icon and text, never colour alone.

## Strings (English and Spanish)

Checked against `crates/i18n/locales/en.properties` and `es.properties`. **E** = existing key with its text unchanged, **C** = existing key, text changed, **N** = new key. Excel's Spanish uses `Buscar:` for both the search field and the search-order combobox; that is kept, with distinct accessible names.

| Key | English | Español | |
| --- | --- | --- | --- |
| `palette.find` | Find | Buscar | E |
| `palette.replace` | Replace… | Reemplazar… | E |
| `find.region` | Find and Replace | Buscar y reemplazar | N (bar's accessible name) |
| `find.what` | Find what: | Buscar: | N |
| `find.what_name` | Find what | Texto que se busca | N (accessible name) |
| `find.replace_with` | Replace with: | Reemplazar con: | N |
| `find.replace_name` | Replace with | Texto de reemplazo | N (accessible name) |
| `find.options_more` | Options >> | Opciones >> | N |
| `find.options_less` | Options << | Opciones << | N |
| `find.options_name` | Search options | Opciones de búsqueda | N (group name) |
| `find.within` | Within: | Dentro de: | N |
| `find.within.sheet` | Sheet | Hoja | N |
| `find.within.workbook` | Workbook | Libro | N |
| `find.search` | Search: | Buscar: | N |
| `find.search_name` | Search order | Orden de búsqueda | N (accessible name) |
| `find.search.by_rows` | By Rows | Por filas | N |
| `find.search.by_columns` | By Columns | Por columnas | N |
| `find.look_in` | Look in: | Buscar en: | N |
| `find.look_in.formulas` | Formulas | Fórmulas | N |
| `find.look_in.values` | Values | Valores | N |
| `find.look_in.replace_note` | Replace looks in formulas only. | Reemplazar busca solo en fórmulas. | N |
| `find.match_case` | Match case | Coincidir mayúsculas y minúsculas | N |
| `find.match_entire` | Match entire cell contents | Coincidir con el contenido de toda la celda | N |
| `find.replace_all` | Replace All | Reemplazar todo | C (was `Replace all`, Excel's capital A) |
| `find.replace_one` | Replace | Reemplazar | N (`button.replace` has the same text but belongs to the save prompt) |
| `find.find_all` | Find All | Buscar todo | N |
| `find.find_next` | Find Next | Buscar siguiente | N |
| `find.close` | Close | Cerrar | N |
| `button.cancel` | Cancel | Cancelar | E |
| `find.col.book` | Book | Libro | N |
| `find.col.sheet` | Sheet | Hoja | N |
| `find.col.name` | Name | Nombre | N |
| `find.col.cell` | Cell | Celda | N |
| `find.col.value` | Value | Valor | N |
| `find.col.formula` | Formula | Fórmula | N |
| `find.results_name` | Find All results | Resultados de Buscar todo | N (list name) |
| `find.status_empty` | Type and press Enter | Escribe y pulsa Enter | E |
| `find.status_of` | {current} of {total} | {current} de {total} | E |
| `find.results.one` | 1 cell found | 1 celda encontrada | N |
| `find.results.other` | {count} cells found | {count} celdas encontradas | N |
| `find.results.capped` | {limit}+ cells found (showing first {limit}) | {limit}+ celdas encontradas (mostrando las primeras {limit}) | N |
| `find.not_found_options` | We couldn't find what you were looking for. Click Options for more ways to search. | No encontramos lo que estabas buscando. Haz clic en Opciones para ver más formas de buscar. | N (Options collapsed) |
| `find.not_found` | We couldn't find what you were looking for. | No encontramos lo que estabas buscando. | N (Options expanded) |
| `find.replace_not_found_options` | We couldn't find anything to replace. Click Options for more ways to search. | No encontramos nada para reemplazar. Haz clic en Opciones para ver más formas de buscar. | N |
| `find.replace_not_found` | We couldn't find anything to replace. | No encontramos nada para reemplazar. | N |
| `find.replaced.one` | All done. We made 1 replacement. | Ya está. Hemos hecho 1 reemplazo. | N |
| `find.replaced.other` | All done. We made {count} replacements. | Ya está. Hemos hecho {count} reemplazos. | N |
| `find.skipped.one` | 1 cell could not be replaced. | No se pudo reemplazar 1 celda. | N (appended after the sentence above) |
| `find.skipped.other` | {count} cells could not be replaced. | No se pudieron reemplazar {count} celdas. | N |
| `find.too_large` | {count} cells match, more than memory allows in one replace. Nothing was changed; replace in a smaller selection. | {count} celdas coinciden, más de las que la memoria permite en un reemplazo. No se cambió nada; reemplaza en una selección más pequeña. | N |
| `busy.searching` | Searching… | Buscando… | E |
| `busy.replacing` | Replacing… | Reemplazando… | N |
| `find.search_cancelled` | Search cancelled. | Búsqueda cancelada. | N |
| `find.replace_cancelled` | Replace cancelled. Nothing was changed. | Reemplazo cancelado. No se cambió nada. | N |
| `notice.read_only_refused` | (existing text) | (existing text) | E |

Keys that become unused and go: `find.placeholder`, `find.replace_placeholder` (labels replace placeholders), `find.no_match` (the in-bar not-found messages replace the rejected-edit notice), `find.status_none`. A replace that would make an invalid formula uses the engine's existing error text, with no new key.

## Keyboard behaviour

- `Ctrl+F` opens Find, `Ctrl+H` opens Replace (adds `Replace with:`). Both focus `Find what:` with the old query selected. Both are the app's existing bindings (`ctrl-f`, `ctrl-h` in `crates/app/src/keymap/defaults.rs`); the design adds no macOS-specific chord, so macOS gets whatever the app's global keymap gives these two today.
- `Enter` in either field is Find Next, `Shift+Enter` is Find Previous (today's behaviour). `Enter` in `Replace with:` never replaces (today it runs Replace All; this changes, see Decisions). `Esc` closes the bar (`CloseFind`, `FindBar` context, today).
- No new shortcuts: Shift+F4, F3 and Ctrl+Shift+F4 do not exist in the app today and are not added. Find All, Replace and Replace All are widget controls reached with `Tab` like the buttons of every other dialog.
- **Alt mnemonics: none.** The app's Alt letters live in specific contexts (settings window, notice card, Generate dialog, CSV preview, agent chat) and `alt-a`, `alt-y`, `alt-w`, `alt-n`, `alt-k`, `alt-j` are bound workspace-wide (`defaults.rs`). The other Excel-style dialogs (Format Cells, Goal Seek, Fill Series, Text to Columns) have none, so the Find bar adds none. Excel's Windows access keys (Alt+F, Alt+I, Alt+R...) are not reproduced.
- Tab order is reading order: `Find what:`, `Options`, `Replace with:`, `Within`, `Search`, `Look in` (skipped in Replace mode), `Match case`, `Match entire cell contents`, `Replace All`, `Replace`, `Find All`, `Find Next`, `Close`, results list. `Tab` and `Shift+Tab` wrap inside the bar. Disabled controls are skipped and announced as disabled.
- Comboboxes: `Space`, `Enter` or `Down` opens; `Up`, `Down`, `Home`, `End` move; `Enter` selects; `Esc` closes the list only (same as the app's other comboboxes).
- Results list: `Up`, `Down`, `PageUp`, `PageDown`, `Home`, `End` change the row and select its cell (switching sheet in Workbook scope). `Enter` or double click selects the cell and moves focus to the grid; the bar and list stay open.
- `Esc` precedence: open combobox list, then a running job, then the bar. With focus on the grid (after `Enter` on a result) `Esc` does what the grid does today and the bar stays; `Ctrl+F` returns to `Find what:`.

## States, one rule each

| State | Rule |
| --- | --- |
| `Ctrl+F` or `Ctrl+H` while a cell is edited | As today (`open_find` has no editing guard): the bar opens and takes focus; the edit is neither committed nor cancelled. |
| A modal dialog is open | Nothing happens; the bar does not open. A bar already open is inert behind the modal like the rest of the window. |
| A job ends (done, cancelled, refused, Replace All) | Focus returns to `Find what:`. |
| Replace would make an invalid formula | **Replace All** skips that cell and counts it: `... N cells could not be replaced.` after the replaced count. **Replace** leaves the cell, shows the engine's existing formula error notice, and moves to the next match. |
| Empty `Find what:` | Find All, Find Next, Replace, Replace All are disabled; the message reads `Type and press Enter`. |
| Read-only workbook | Replace controls disabled; the message shows `notice.read_only_refused`; Find works. |
| The workbook changes (any edit, Replace, Replace All) | The results list closes and the match position resets; the message shows the new result. |
| Switching sheet or workbook tab | The bar stays open and keeps its own state per workbook (as `Document::find` today). |

## Decisions

- Tab and Shift+Tab wrap inside the find bar, as they wrap inside Excel's modeless Find and Replace dialog. The ways out are Esc (closes the bar and returns to the grid), Enter on a Find All result (selects the cell and focuses the grid) and a click in the grid.
- With the results list open, Find Next and Find Previous move the list highlight with the grid selection, so both always show the same cell. Find All with the list open runs the search again and replaces the list.

Settled by the maintainer (round 2):

- **Surface:** today's docked find bar grows (Options row, Replace row, results list docked below) instead of a floating dialog. Deliberate difference from Excel: Zenkai's bar is docked and never covers a match. Markdown and PDF tabs keep their own find bars.
- **Wildcards:** search text is literal. Excel treats `*`, `?` and `~` as wildcards; Zenkai does not (Out of scope).
- **No collapsed options summary:** the collapsed row shows nothing about the options.
- **No results sorting**, no `Ctrl+A` select-all-matches, no Shift+F4 (or F3) from a closed bar.
- **Mnemonics:** as the app's dialogs do today: none.
- **Messages in the bar only:** Excel's two follow-up message boxes become the message row of the bar; no status-bar copy, no undo hint line.
- **Single undo step:** Replace All and each Replace (one) are one undo step.

Taken in this design (record in `DECISIONS.md`):

- **Within: Workbook skips hidden sheets.** Believed to match Excel; not verified. Sheets are visited in tab order from the active one, wrapping.
- **Look in changes meaning.** `Formulas` matches the cell input (what the formula bar shows), `Values` matches the displayed value. Today's search matches either, so results for a plain query can change.
- **Defaults and memory:** Within Sheet, Search By Rows, Look in Formulas, both boxes off; kept for the session across close and reopen.
- **Look in on Replace:** locked to Formulas and disabled, explanation beside it at full opacity; Find mode's earlier choice returns when switching back.
- **Replace (one) is two-phase (Excel):** a non-matching active cell is only selected; a matching one has every occurrence replaced in one undo step, then the next match is selected. With a multi-cell selection and Within Sheet, Find and Replace act inside the selection only.
- **Counts:** the Replace All message counts cells changed, Excel counts occurrences (deliberate).
- **Messages:** one-line, singular and plural by the app's `.one`/`.other` rules (Excel writes `cell(s)`). The not-found sentences end with Excel's Options hint only while Options is collapsed.
- **Busy:** under 300 ms nothing shows; after that the controls lock, a spinner (static text under reduce motion) and `Searching…` or `Replacing…` appear in the message row, and `Cancel` replaces `Close` and takes focus. The bar is the only busy indicator for Find. A cancelled Replace All writes nothing and adds no undo step.
- **Enter in `Replace with:`** runs Find Next, not Replace All (a change from today, safer and Excel's).
- **Close button** replaces today's `✕`; the bar is taller by the Find label row, buttons and message row.
- **Hidden and filtered rows:** rows a filter hides are never searched or replaced. Rows hidden by hand are, except that `Look in: Values` skips them. Checked in Excel 16.
- **Formula column** is filled only for cells that hold a formula. Believed Excel's behaviour, not verified.
- **No Comments or Notes in Look in** (Zenkai v0.1 has none).

## Out of scope

- Wildcards. Search text is literal; Excel treats `*`, `?` and `~` as wildcards.
- Format search and Format replace (`Format…`), Look in Comments or Notes, regular expressions.
- Sorting the results list; selecting all matches with `Ctrl+A`; Shift+F4, F3 or Ctrl+Shift+F4 with the bar closed (none exist today).
- Alt access keys.
- A mouse control that switches the bar between Find and Replace (today only `Ctrl+H` and the command palette open Replace).
- Dragging or resizing the bar.

## Open points

- **Multi-sheet undo for Replace All:** `crates/engine` exposes `set_scattered_inputs(sheet, ...)` for one sheet. One `Ctrl+Z` for `Within: Workbook` needs a multi-sheet engine call. If the engine cannot do it, Replace All in Workbook scope needs a decision (one undo per sheet or Sheet scope only).
- **Defined names for the `Name` column:** `Engine::defined_names()` exists; the background scan maps single-cell names.
- **Cancellable search:** `find::search` has no cancel flag today; `Esc` cancel needs one, with periodic checks over a sparse scan (`filled_cells`) instead of every cell of the used range.
- **Replace while a cell is edited:** `Replace` and `Replace All` go through `edit()`, which does not look at the open cell editor. Whether a replace may write the cell under edit is unspecified today; confirm in the staging exe.
- **One busy indicator:** the edit batch may raise its own job pill during Replace All; the implementer should confirm only the bar's message shows.
- **Engine error notice text** for an invalid formula comes from the engine unchanged; the board draws it as a placeholder because its text is not Zenkai copy.
- **Hidden sheets, Values vs hidden rows, Formula column** are unverified against Excel (see Decisions).
- **Replace, Replace All and Find All have no shortcut** (Excel's are Alt keys, which the app does not use). The maintainer should confirm that Tab access is enough.
- **macOS:** the chords are the app's existing ones; if Cmd+F and Cmd+H are wanted they are a keymap change, not part of this design.
